// Modelo de vista unificado (Claude + Gemini + Antigravity 3P) y comando --dump (puerto de Model en TokensWidget.cs).
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io;
use std::path::Path;

use serde_json::Value;

use crate::claude::Claude;
use crate::config::{Consent, Paths};
use crate::gemini::{Gemini, GeminiBucket};
use crate::lang;
use crate::plan::{NeedsSession, Plan, PlanWindow};
use crate::tr;
use crate::usage::{self, Usage};
use crate::util::{fmt_tokens, new_tokens, now_ms, parse_iso_ms, LocalTz, Rec};

const FIVE_H_MS: i64 = 5 * 3_600_000;
const SEVEN_D_MS: i64 = 7 * 86_400_000;
const DAY_MS: i64 = 86_400_000;
const FRESH_MIN: i64 = 10;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Level {
    None,
    Ok,
    Warn,
    Bad,
}

#[derive(Clone, Debug)]
pub struct Row {
    pub label: String,
    pub short: &'static str,
    pub pct: Option<f64>,
    pub level: Level,
    /// Tiempo restante ("4h 28m", "7 d"); vacío no aplica.
    pub right: String,
    /// Tokens que quedan estimados ("quedan ~73M"); vacío si no se puede estimar.
    pub left: String,
    /// Hora de reinicio ("07:00" hoy, "mié 19:25" otro día); vacío si se desconoce.
    pub at: String,
    pub hint: String,
}

#[derive(Clone, Debug)]
pub struct Provider {
    pub name: String,
    pub today: Option<String>,
    pub rows: Vec<Row>,
    pub note: Option<String>,
    pub warn: bool,
    pub action: Option<NeedsSession>,
    pub hint: Option<String>,
}

#[derive(Clone, Debug)]
pub struct LocalRow {
    pub label: String,
    pub total: String,
    pub avg: String,
    pub pct: String,
    pub level: Level,
    pub output: String,
    pub avg_output: String,
    pub hint: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StripCell {
    pub label: String,
    pub text: String,
    pub level: Level,
    /// Porcentaje para la mini barra; None en totales de tokens o "–".
    pub pct: Option<f64>,
}

/// Qué IA se consulta y se muestra; una oculta no se pide ni aparece en ningún lado.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Show {
    pub claude: bool,
    pub gemini: bool,
}

#[derive(Clone, Debug)]
pub struct Strip {
    pub name: String,
    /// Tiempo hasta el reinicio de la ventana de 5 h; vacío si no hay.
    pub time: String,
    pub cells: Vec<StripCell>,
}

/// Muestra reciente de una ventana de cupo para los avisos; las de datos viejos o con error no se incluyen.
#[derive(Clone, Debug)]
pub struct Quota {
    pub id: &'static str,      // "claude-5h", "claude-sem", "gemini-5h", "gemini-sem"
    pub name: &'static str,    // "Claude · 5 horas", "Claude · Semana", "Gemini · 5 horas", "Gemini · Semana"
    pub pct: f64,
    pub reset_at: Option<i64>, // ms UTC
    pub at: String,            // clock_at(...) o vacío si reset_at es None
    pub sampled_at: i64,       // ms UTC en que se consultó el porcentaje
}

#[derive(Clone, Debug)]
pub struct View {
    pub providers: Vec<Provider>,
    pub local: Vec<LocalRow>,
    pub context: Option<String>,
    pub footer: String,
    pub mini: String,
    pub mini_pct: String,
    pub mini_level: Level,
    pub tray: String,
    pub strip: Vec<Strip>,
    pub quotas: Vec<Quota>,
    pub usage: Option<Usage>,
}

impl View {
    /// Quita las IA ocultas de una vista armada antes de cambiar los ajustes. Falso si no queda ninguna visible.
    pub fn keep(&mut self, show: Show) -> bool {
        let visible = |name: &str| if name == "Claude" { show.claude } else { show.gemini };
        // Si no queda ninguna, se deja como está hasta que llegue la vista nueva.
        if !self.providers.iter().any(|p| visible(&p.name)) {
            return false;
        }
        if self.providers.iter().all(|p| visible(&p.name)) {
            return true;
        }
        self.providers.retain(|p| visible(&p.name));
        self.strip.retain(|s| visible(&s.name));
        if !show.claude {
            self.local.clear();
            self.context = None;
        }
        // El texto minimizado y el de la bandeja también nombran a las IA.
        let five: Vec<(String, Level)> = self
            .providers
            .iter()
            .filter(|p| matches!(p.name.as_str(), "Claude" | "Gemini"))
            .filter_map(|p| {
                let r = p.rows.iter().find(|r| r.short == "5h")?;
                Some((format!("{} {}", p.name, fmt_pct(r.pct)), r.level))
            })
            .collect();
        if !five.is_empty() {
            self.mini = five.iter().map(|(s, _)| s.as_str()).collect::<Vec<_>>().join(" · ");
            self.mini_pct.clear();
            self.mini_level = five.iter().map(|(_, l)| *l).max().unwrap_or(Level::None);
            self.tray = self.mini.clone();
        }
        true
    }
}

fn limit_level(pct: f64) -> Level {
    if pct < 60.0 {
        Level::Ok
    } else if pct < 85.0 {
        Level::Warn
    } else {
        Level::Bad
    }
}

fn local_level(pct: f64) -> Level {
    if pct < 80.0 {
        Level::Ok
    } else if pct <= 100.0 {
        Level::Warn
    } else {
        Level::Bad
    }
}

fn add_to_map(m: &mut HashMap<String, [i64; 4]>, k: String, u: &[i64; 4]) {
    let entry = m.entry(k).or_insert([0; 4]);
    for i in 0..4 {
        entry[i] += u[i];
    }
}

fn add_to_btree(m: &mut BTreeMap<String, [i64; 4]>, k: String, u: &[i64; 4]) {
    let entry = m.entry(k).or_insert([0; 4]);
    for i in 0..4 {
        entry[i] += u[i];
    }
}

/// Promedio de periodos cerrados: el periodo en curso queda fuera y se exigen al menos 3 cerrados.
fn avg_closed(m: &HashMap<String, [i64; 4]>, current: &str) -> Option<[f64; 4]> {
    let mut sum = [0.0f64; 4];
    let mut count = 0usize;
    for (k, v) in m {
        if k == current {
            continue;
        }
        for i in 0..4 {
            sum[i] += v[i] as f64;
        }
        count += 1;
    }
    if count < 3 {
        return None;
    }
    let c = count as f64;
    Some([sum[0] / c, sum[1] / c, sum[2] / c, sum[3] / c])
}

/// Avanza una ventana vencida: semanal en ciclos fijos de 7 d; 5 h encadenadas desde el primer mensaje tras cada reinicio.
fn advance_window(
    recs: &[Rec],
    reset_at: Option<i64>,
    dur_ms: i64,
    fixed_cycle: bool,
    now: i64,
) -> (i64, bool, bool) {
    let mut reset = match reset_at {
        Some(r) => r,
        None => return (now, false, true),
    };
    let estimated = reset <= now;
    let mut idle = false;
    if estimated {
        if fixed_cycle {
            let steps = (now - reset) / dur_ms + 1;
            reset += steps * dur_ms;
        } else {
            while reset <= now {
                let pos = recs.partition_point(|r| r.t < reset);
                match recs.get(pos) {
                    Some(r) if r.t <= now => reset = r.t + dur_ms,
                    _ => {
                        idle = true;
                        break;
                    }
                }
            }
        }
    }
    (reset, estimated, idle)
}

/// Inicio de lo que mide el porcentaje: el de la ventana, o el de la devolución anticipada del cupo si la hubo.
fn window_from(reset: i64, dur_ms: i64, since: Option<i64>) -> i64 {
    (reset - dur_ms).max(since.unwrap_or(i64::MIN))
}

fn sum_in_range(recs: &[Rec], from: i64, to: i64) -> i64 {
    if from > to {
        return 0;
    }
    let start = recs.partition_point(|r| r.t < from);
    let end = recs.partition_point(|r| r.t <= to);
    if start >= end {
        return 0;
    }
    recs[start..end].iter().map(|r| new_tokens(&r.u)).sum()
}

fn today_new_tokens(recs: &[Rec], today_key: &str, tz: &LocalTz) -> i64 {
    let mut sum = 0i64;
    for r in recs {
        if tz.utc_ms_to_local(r.t).day_key() == today_key {
            sum = sum.saturating_add(new_tokens(&r.u));
        }
    }
    sum
}

pub(crate) fn fmt_pct(pct: Option<f64>) -> String {
    match pct {
        Some(p) => format!("{}%", p.round() as i64),
        None => "–".to_string(),
    }
}

fn est_tokens_left(used: i64, pct: f64) -> f64 {
    (used as f64 * (100.0 - pct) / pct).max(0.0)
}

fn empty_gemini_strip() -> Strip {
    Strip {
        name: "Gemini".to_string(),
        time: String::new(),
        cells: vec![StripCell {
            label: String::new(),
            text: "–".to_string(),
            level: Level::None,
            pct: None,
        }],
    }
}

/// Antigüedad del dato: minutos, horas desde 60 min y días desde 24 h.
fn age_note(mins: i64) -> String {
    match mins {
        ..=59 => tr!("act. hace {} min", "updated {} min ago", mins),
        60..=1439 => tr!("act. hace {} h", "updated {} h ago", mins / 60),
        _ => tr!("act. hace {} d", "updated {} d ago", mins / 1440),
    }
}

fn age_error_note(mins: i64, err: &str) -> String {
    match mins {
        ..=59 => tr!("de hace {} min · {}", "{} min ago · {}", mins, err),
        60..=1439 => tr!("de hace {} h · {}", "{} h ago · {}", mins / 60, err),
        _ => tr!("de hace {} d · {}", "{} d ago · {}", mins / 1440, err),
    }
}

fn idle_label() -> &'static str {
    lang::t("sin uso", "no usage")
}

fn provider_strip_and_mini(name: &str, rows: &[Row]) -> (Strip, Option<(String, Level)>) {
    let cells = rows
        .iter()
        .map(|row| StripCell {
            label: row.short.to_string(),
            text: fmt_pct(row.pct),
            level: row.level,
            pct: row.pct,
        })
        .collect();
    let five = rows.iter().find(|r| r.short == "5h");
    let idle = idle_label();
    let time = five
        .filter(|r| r.right != idle)
        .map(|r| r.right.clone())
        .unwrap_or_default();
    let mini = five.map(|r| (format!("{} {}", name, fmt_pct(r.pct)), r.level));
    (
        Strip {
            name: name.to_string(),
            time,
            cells,
        },
        mini,
    )
}

fn format_reset_right(left_ms: i64, estimated: bool, idle: bool) -> String {
    if idle {
        return idle_label().to_string();
    }
    let left = left_ms.max(0);
    let tilde = if estimated { "~" } else { "" };
    if left < DAY_MS {
        let mins = left / 60_000;
        format!("{}{}h {:02}m", tilde, mins / 60, mins % 60)
    } else {
        // Días redondeados hacia abajo: 6 d 17 h se muestra como "6 d".
        format!("{}{} d", tilde, left / DAY_MS)
    }
}

/// Hora de reinicio: "07:00" si cae hoy, con día de la semana si no.
fn clock_at(tz: &LocalTz, reset: i64, now: i64) -> String {
    let local = tz.utc_ms_to_local(reset);
    if local.day_key() == tz.utc_ms_to_local(now).day_key() {
        format!("{:02}:{:02}", local.hour, local.minute)
    } else {
        local.ddd_hhmm()
    }
}

/// "quedan ~X" con los tokens estimados; vacío si no hay uso o porcentaje para estimar.
fn quedan_text(used: i64, pct: f64) -> String {
    if pct > 0.0 && used > 0 {
        tr!("quedan ~{}", "~{} left", fmt_tokens(est_tokens_left(used, pct)))
    } else {
        String::new()
    }
}

fn build_local_rows(
    sessions: &HashMap<String, [i64; 4]>,
    days: &HashMap<String, [i64; 4]>,
    weeks: &HashMap<String, [i64; 4]>,
    sid: &str,
    today: &str,
    week: &str,
) -> Vec<LocalRow> {
    let periods = [
        (lang::t("Sesión", "Session"), sessions, sid),
        (lang::t("Hoy", "Today"), days, today),
        (lang::t("Semana", "Week"), weeks, week),
    ];
    let mut out = Vec::with_capacity(3);
    for (label, map, cur_key) in periods {
        let cur = map.get(cur_key).copied().unwrap_or([0; 4]);
        let cur_total = new_tokens(&cur);
        let avg = avg_closed(map, cur_key);
        let avg_total = avg.map(|a| a[0] + a[1] + a[2]);
        let (pct_str, level) = match avg_total {
            Some(at) if at > 0.0 => {
                let p = (100.0 * cur_total as f64 / at).round();
                let s = if p > 999.0 {
                    ">999%".to_string()
                } else {
                    format!("{}%", p as i64)
                };
                (s, local_level(p))
            }
            _ => ("-".to_string(), Level::None),
        };
        let avg_str = avg_total.map(fmt_tokens).unwrap_or_else(|| "-".to_string());
        let avg_out_str = avg.map(|a| fmt_tokens(a[1])).unwrap_or_else(|| "-".to_string());
        let out_str = fmt_tokens(cur[1] as f64);
        let hint = tr!(
            "Output {} · prom {}",
            "Output {} · avg {}",
            out_str,
            avg_out_str
        );
        out.push(LocalRow {
            label: label.to_string(),
            total: fmt_tokens(cur_total as f64),
            avg: avg_str,
            pct: pct_str,
            level,
            output: out_str,
            avg_output: avg_out_str,
            hint,
        });
    }
    out
}

fn read_claude_account_email(paths: &Paths) -> Option<String> {
    let text = fs::read_to_string(&paths.claude_json).ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    v.get("oauthAccount")?
        .get("emailAddress")?
        .as_str()
        .map(|s| s.to_string())
}

fn build_claude_row(
    label: &str,
    short: &'static str,
    win: &PlanWindow,
    dur_ms: i64,
    fixed_cycle: bool,
    recs: &[Rec],
    now: i64,
    tz: &LocalTz,
) -> Option<Row> {
    let raw_pct = win.utilization?;
    if !raw_pct.is_finite() {
        return None;
    }
    let Some(reset_at) = win.resets_at.as_deref().and_then(parse_iso_ms) else {
        // Sin resets_at la ventana no ha empezado: se mantiene el porcentaje sin fecha de reinicio.
        return Some(Row {
            label: label.to_string(),
            short,
            pct: Some(raw_pct),
            level: limit_level(raw_pct),
            right: idle_label().to_string(),
            left: String::new(),
            at: String::new(),
            hint: lang::t("Sin uso en la ventana", "No usage in this window").to_string(),
        });
    };
    let (reset, estimated, idle) = advance_window(recs, Some(reset_at), dur_ms, fixed_cycle, now);
    let used = if idle {
        0
    } else {
        sum_in_range(recs, window_from(reset, dur_ms, win.since), now)
    };
    let right = format_reset_right(reset - now, estimated, idle);
    let at = if idle { String::new() } else { clock_at(tz, reset, now) };
    if estimated {
        // El porcentaje cacheado pertenece a la ventana anterior ya vencida.
        let hint = if idle {
            lang::t("Sin uso en la ventana", "No usage in this window").to_string()
        } else {
            tr!(
                "reinicio estimado con tus registros · usados en este PC {}",
                "reset estimated from your logs · used on this PC {}",
                fmt_tokens(used as f64)
            )
        };
        return Some(Row {
            label: label.to_string(),
            short,
            pct: None,
            level: Level::None,
            right,
            left: String::new(),
            at,
            hint,
        });
    }
    Some(Row {
        label: label.to_string(),
        short,
        pct: Some(raw_pct),
        level: limit_level(raw_pct),
        right,
        left: quedan_text(used, raw_pct),
        at,
        hint: tr!(
            "usados en este PC {}",
            "used on this PC {}",
            fmt_tokens(used as f64)
        ),
    })
}

fn build_gemini_row(
    label: &str,
    short: &'static str,
    bucket: &GeminiBucket,
    dur_ms: i64,
    recs: Option<&[Rec]>,
    now: i64,
    tz: &LocalTz,
) -> Row {
    let eff = bucket.effective(now);
    let pct = eff.used_pct;
    let level = limit_level(pct);
    let (right, at, left, hint) = match eff.reset_at {
        Some(r) => {
            let right = format_reset_right(r - now, false, false);
            let at = clock_at(tz, r, now);
            match recs {
                Some(list) => {
                    let used = sum_in_range(list, window_from(r, dur_ms, eff.since), now);
                    (
                        right,
                        at,
                        quedan_text(used, pct),
                        tr!(
                            "usados en este PC {}",
                            "used on this PC {}",
                            fmt_tokens(used as f64)
                        ),
                    )
                }
                None => (right, at, String::new(), String::new()),
            }
        }
        None => (
            idle_label().to_string(),
            String::new(),
            String::new(),
            lang::t("Sin uso en la ventana", "No usage in this window").to_string(),
        ),
    };
    Row {
        label: label.to_string(),
        short,
        pct: Some(pct),
        level,
        right,
        left,
        at,
        hint,
    }
}

/// Arma la vista inicial solo con archivos en caché (sin red ni `agy`), para pintar rápido al arrancar.
pub fn build_cached(
    paths: &Paths,
    claude: &mut Claude,
    plan: &mut Plan,
    gemini: &mut Gemini,
    consent: &Consent,
    show: Show,
) -> View {
    if consent.plan && show.claude {
        plan.load_cached(consent.account);
    }
    if consent.gemini && show.gemini {
        gemini.load_cached();
    }
    build_from_state(paths, claude, plan, gemini, consent, show)
}

/// Arma la vista completa del widget a partir de los estados de Claude, Plan y Gemini.
pub fn build(
    paths: &Paths,
    claude: &mut Claude,
    plan: &mut Plan,
    gemini: &mut Gemini,
    consent: &Consent,
    show: Show,
    fresh: bool,
) -> View {
    if consent.plan && show.claude {
        plan.fetch(fresh, consent.account);
    }
    if consent.gemini && show.gemini {
        gemini.fetch_limits(fresh);
    }
    build_from_state(paths, claude, plan, gemini, consent, show)
}

/// Contexto (input + caché) de la última respuesta útil de la sesión; ignora respuestas sintéticas en 0.
fn session_context(recs: &[Rec], sid: &str) -> Option<i64> {
    recs.iter().rev().find_map(|r| {
        if r.s.as_deref().unwrap_or("") != sid {
            return None;
        }
        let ctx = r.u[0].saturating_add(r.u[2]).saturating_add(r.u[3]);
        (ctx > 0).then_some(ctx)
    })
}

fn is_fresh(error: Option<&str>, age_min: i64) -> bool {
    error.is_none() && age_min < FRESH_MIN
}

/// Agrega una muestra para avisos; descarta porcentajes faltantes, reinicios inválidos o ventanas ya vencidas.
fn push_quota(
    out: &mut Vec<Quota>,
    id: &'static str,
    name: &'static str,
    pct: Option<f64>,
    reset: Result<Option<i64>, ()>,
    sampled_at: i64,
    now: i64,
    tz: &LocalTz,
) {
    let Some(pct) = pct.filter(|p| p.is_finite()) else {
        return;
    };
    let Ok(reset_at) = reset else {
        return;
    };
    if reset_at.is_some_and(|r| r <= now) {
        return;
    }
    let at = reset_at.map(|r| clock_at(tz, r, now)).unwrap_or_default();
    out.push(Quota {
        id,
        name,
        pct,
        reset_at,
        at,
        sampled_at,
    });
}

fn build_from_state(
    paths: &Paths,
    claude: &mut Claude,
    plan: &Plan,
    gemini: &mut Gemini,
    consent: &Consent,
    show: Show,
) -> View {

    // Se toma `now` tras red y `agy` para que edades, ventanas y hora de actualización sean consistentes.
    let now = now_ms();
    let tz = LocalTz::current();
    let local_now = tz.utc_ms_to_local(now);
    let today_key = local_now.day_key();
    let week_key = local_now.week_key();

    claude.set_names(consent.names);
    gemini.set_names(consent.names);

    // Sin Claude visible o sin permiso no se leen sus registros locales.
    let recs = if show.claude && consent.usage {
        claude.load_records()
    } else {
        Vec::new()
    };
    let sid = recs
        .last()
        .and_then(|r| r.s.as_deref())
        .unwrap_or("");

    let mut days = HashMap::new();
    let mut weeks = HashMap::new();
    let mut sessions = HashMap::new();
    for r in &recs {
        let local = tz.utc_ms_to_local(r.t);
        add_to_map(&mut days, local.day_key(), &r.u);
        add_to_map(&mut weeks, local.week_key(), &r.u);
        add_to_map(&mut sessions, r.s.clone().unwrap_or_default(), &r.u);
    }

    let local_rows = if show.claude {
        build_local_rows(&sessions, &days, &weeks, sid, &today_key, &week_key)
    } else {
        Vec::new()
    };
    let claude_today_total = days.get(&today_key).map(new_tokens).unwrap_or(0);

    // Contexto de la última respuesta útil de la sesión actual (input + caché > 0).
    let context = session_context(&recs, sid)
        .map(|ctx| tr!("Contexto {}", "Context {}", fmt_tokens(ctx as f64)));

    let mut providers = Vec::new();
    let mut strip = Vec::new();
    let mut mini_parts: Vec<(String, Level)> = Vec::new();
    let mut quotas = Vec::new();

    let lbl_5h = lang::t("5 horas", "5 hours");
    let lbl_week = lang::t("Semana", "Week");
    let short_wk = lang::t("Sem", "Wk");

    // --- Proveedor Claude ---
    let mut claude_rows = Vec::new();
    let mut claude_note = None;
    let mut claude_warn = false;
    let mut claude_action = None;
    let mut email: Option<String> = None;

    if show.claude && consent.plan {
        claude_action = plan.needs_session();
        let plan_err = plan.display_error();
        match plan.usage() {
            None => {
                let reason = plan_err
                    .as_deref()
                    .unwrap_or_else(|| lang::t("todavía no se consulta", "not queried yet"));
                claude_note = Some(tr!(
                    "Sin datos del plan: {}.",
                    "No plan data: {}.",
                    reason
                ));
                claude_warn = true;
            }
            Some(u) => {
                let age = plan.age_minutes(now);
                if let Some(ref err) = plan_err {
                    claude_note = Some(age_error_note(age, err));
                    claude_warn = true;
                } else if age >= 4 {
                    claude_note = Some(age_note(age));
                }
                if consent.account {
                    email = plan.email().map(|s| s.to_string());
                }
                if let Some(ref w) = u.five_hour {
                    if let Some(row) =
                        build_claude_row(lbl_5h, "5h", w, FIVE_H_MS, false, &recs, now, &tz)
                    {
                        claude_rows.push(row);
                    }
                }
                if let Some(ref w) = u.seven_day {
                    if let Some(row) =
                        build_claude_row(lbl_week, short_wk, w, SEVEN_D_MS, true, &recs, now, &tz)
                    {
                        claude_rows.push(row);
                    }
                }
                if is_fresh(plan.error(), age) {
                    for (id, name, win) in [
                        (
                            "claude-5h",
                            lang::t("Claude · 5 horas", "Claude · 5 hours"),
                            u.five_hour.as_ref(),
                        ),
                        (
                            "claude-sem",
                            lang::t("Claude · Semana", "Claude · Week"),
                            u.seven_day.as_ref(),
                        ),
                    ] {
                        if let Some(w) = win {
                            let reset = match w.resets_at.as_deref() {
                                Some(s) => parse_iso_ms(s).map(Some).ok_or(()),
                                None => Ok(None),
                            };
                            push_quota(
                                &mut quotas,
                                id,
                                name,
                                w.utilization,
                                reset,
                                plan.fetched_at(),
                                now,
                                &tz,
                            );
                        }
                    }
                }
            }
        }
    }
    if show.claude && consent.account && email.is_none() {
        email = read_claude_account_email(paths);
    }

    // Claude oculto: ni tira, ni tarjeta, ni mini.
    if show.claude && !claude_rows.is_empty() {
        let (st, mini) = provider_strip_and_mini("Claude", &claude_rows);
        strip.push(st);
        if let Some(m) = mini {
            mini_parts.push(m);
        }
    } else if show.claude {
        strip.push(Strip {
            name: "Claude".to_string(),
            time: String::new(),
            cells: vec![
                StripCell {
                    label: lang::t("Hoy", "Today").to_string(),
                    text: local_rows[1].total.clone(),
                    level: local_rows[1].level,
                    pct: None,
                },
                StripCell {
                    label: short_wk.to_string(),
                    text: local_rows[2].total.clone(),
                    level: local_rows[2].level,
                    pct: None,
                },
            ],
        });
    }

    if show.claude {
        providers.push(Provider {
            name: "Claude".to_string(),
            today: Some(tr!("hoy {}", "today {}", fmt_tokens(claude_today_total as f64))),
            rows: claude_rows,
            note: claude_note,
            warn: claude_warn,
            action: claude_action,
            hint: email,
        });
    }

    // --- Proveedores Gemini y Claude y GPT (Antigravity) ---
    if show.gemini && !consent.gemini && !show.claude {
        // Única IA visible y sin permiso: la tarjeta lo explica y la tira muestra "Gemini –".
        providers.push(Provider {
            name: "Gemini".to_string(),
            today: None,
            rows: Vec::new(),
            note: Some(
                lang::t(
                    "Gemini necesita permiso: Ajustes › Permisos",
                    "Gemini needs permission: Settings › Permissions",
                )
                .to_string(),
            ),
            warn: true,
            action: None,
            hint: None,
        });
        strip.push(empty_gemini_strip());
    }
    let gemini_recs = if show.gemini && consent.gemini {
        gemini.load_tokens(false, now)
    } else {
        None
    };
    if show.gemini && consent.gemini {
        let gemini_today = gemini_recs.as_ref().map(|list| {
            let sum = today_new_tokens(list, &today_key, &tz);
            tr!("hoy {}", "today {}", fmt_tokens(sum as f64))
        });

        let mut gemini_rows = Vec::new();
        let mut gemini_note = None;
        let mut gemini_warn = false;
        let mut tp_rows = Vec::new();

        let gemini_err = gemini.display_error();
        match gemini.limits() {
            None => {
                let reason = gemini_err
                    .as_deref()
                    .unwrap_or_else(|| lang::t("todavía no se consulta", "not queried yet"));
                gemini_note = Some(tr!(
                    "Sin datos de Gemini: {}.",
                    "No Gemini data: {}.",
                    reason
                ));
                gemini_warn = true;
            }
            Some(lim) => {
                let age = gemini.age_minutes(now);
                if let Some(ref err) = gemini_err {
                    gemini_note = Some(age_error_note(age, err));
                    gemini_warn = true;
                } else if age >= 6 {
                    gemini_note = Some(age_note(age));
                }

                if let Some(ref b) = lim.gemini_5h {
                    gemini_rows.push(build_gemini_row(
                        lbl_5h,
                        "5h",
                        b,
                        FIVE_H_MS,
                        gemini_recs.as_deref(),
                        now,
                        &tz,
                    ));
                }
                if let Some(ref b) = lim.gemini_weekly {
                    gemini_rows.push(build_gemini_row(
                        lbl_week,
                        short_wk,
                        b,
                        SEVEN_D_MS,
                        gemini_recs.as_deref(),
                        now,
                        &tz,
                    ));
                }
                if is_fresh(gemini.error(), age) {
                    for (id, name, bucket) in [
                        (
                            "gemini-5h",
                            lang::t("Gemini · 5 horas", "Gemini · 5 hours"),
                            lim.gemini_5h.as_ref(),
                        ),
                        (
                            "gemini-sem",
                            lang::t("Gemini · Semana", "Gemini · Week"),
                            lim.gemini_weekly.as_ref(),
                        ),
                    ] {
                        if let Some(b) = bucket {
                            push_quota(
                                &mut quotas,
                                id,
                                name,
                                Some(b.used_pct),
                                Ok(b.reset_at),
                                gemini.fetched_at(),
                                now,
                                &tz,
                            );
                        }
                    }
                }

                let tp_5h = lim.third_party_5h.as_ref().map(|b| b.effective(now));
                let tp_wk = lim.third_party_weekly.as_ref().map(|b| b.effective(now));
                let show_tp = tp_5h.as_ref().is_some_and(|b| b.used_pct >= 0.5)
                    || tp_wk.as_ref().is_some_and(|b| b.used_pct >= 0.5);
                if show_tp {
                    if let Some(ref b) = tp_5h {
                        tp_rows.push(build_gemini_row(
                            lbl_5h, "5h", b, FIVE_H_MS, None, now, &tz,
                        ));
                    }
                    if let Some(ref b) = tp_wk {
                        tp_rows.push(build_gemini_row(
                            lbl_week, short_wk, b, SEVEN_D_MS, None, now, &tz,
                        ));
                    }
                }
            }
        }

        if !gemini_rows.is_empty() {
            let (st, mini) = provider_strip_and_mini("Gemini", &gemini_rows);
            strip.push(st);
            if let Some(m) = mini {
                mini_parts.push(m);
            }
        } else if !show.claude {
            // Única IA visible y sin límites: sin esta línea la tira quedaría en su estado de carga.
            strip.push(empty_gemini_strip());
        }

        providers.push(Provider {
            name: "Gemini".to_string(),
            today: gemini_today,
            rows: gemini_rows,
            note: gemini_note,
            warn: gemini_warn,
            action: None,
            hint: None,
        });

        if !tp_rows.is_empty() {
            providers.push(Provider {
                name: lang::t("Claude y GPT (Antigravity)", "Claude & GPT (Antigravity)")
                    .to_string(),
                today: None,
                rows: tp_rows,
                note: None,
                warn: false,
                action: None,
                hint: None,
            });
        }
    }

    let hhmm = format!("{:02}:{:02}", local_now.hour, local_now.minute);
    let footer = tr!("act. {}", "upd. {}", hhmm);

    let (mini, mini_pct, mini_level, tray) = if !mini_parts.is_empty() {
        let text = mini_parts
            .iter()
            .map(|(s, _)| s.as_str())
            .collect::<Vec<_>>()
            .join(" · ");
        let worst = mini_parts
            .iter()
            .map(|(_, l)| *l)
            .max()
            .unwrap_or(Level::None);
        (text.clone(), String::new(), worst, text)
    } else if show.claude {
        let m = tr!("Hoy {}", "Today {}", local_rows[1].total);
        let t = if local_rows[1].pct == "-" {
            m.clone()
        } else {
            tr!(
                "Hoy {} · {} vs prom",
                "Today {} · {} vs avg",
                local_rows[1].total,
                local_rows[1].pct
            )
        };
        (m, local_rows[1].pct.clone(), local_rows[1].level, t)
    } else {
        ("Gemini –".to_string(), String::new(), Level::None, "Gemini –".to_string())
    };

    let claude_usage_recs = if show.claude && consent.usage {
        recs.as_slice()
    } else {
        &[]
    };
    let gemini_usage_recs = if show.gemini && consent.gemini {
        gemini_recs.as_deref().unwrap_or(&[])
    } else {
        &[]
    };
    let usage = Some(usage::build(
        claude_usage_recs,
        gemini_usage_recs,
        consent.names,
        now,
        &tz,
    ));

    View {
        providers,
        local: local_rows,
        context,
        footer,
        mini,
        mini_pct,
        mini_level,
        tray,
        strip,
        quotas,
        usage,
    }
}

/// Validación (--dump archivo): mismo formato que C# para Claude, más líneas de Gemini si tiene permiso.
pub fn dump(
    claude: &mut Claude,
    gemini: &mut Gemini,
    consent: &Consent,
    out_file: &Path,
) -> io::Result<()> {
    let tz = LocalTz::current();
    let recs = claude.load_records();

    let mut days: BTreeMap<String, [i64; 4]> = BTreeMap::new();
    let mut weeks: BTreeMap<String, [i64; 4]> = BTreeMap::new();
    for r in &recs {
        let local = tz.utc_ms_to_local(r.t);
        add_to_btree(&mut days, local.day_key(), &r.u);
        add_to_btree(&mut weeks, local.week_key(), &r.u);
    }

    let mut out = String::new();
    out.push_str(&format!("respuestas={}\n", recs.len()));
    for (k, v) in &days {
        out.push_str(&format!("dia {} {} {} {} {}\n", k, v[0], v[1], v[2], v[3]));
    }
    for (k, v) in &weeks {
        out.push_str(&format!(
            "semana {} {} {} {} {}\n",
            k, v[0], v[1], v[2], v[3]
        ));
    }
    if let Some(last) = recs.last() {
        let ctx = last.u[0].saturating_add(last.u[2]).saturating_add(last.u[3]);
        out.push_str(&format!(
            "contexto {} {}\n",
            last.s.as_deref().unwrap_or(""),
            ctx
        ));
    }

    if consent.gemini {
        let g_recs = gemini.load_tokens(true, now_ms()).unwrap_or_default();
        let mut g_days: BTreeMap<String, [i64; 4]> = BTreeMap::new();
        for r in &g_recs {
            let local = tz.utc_ms_to_local(r.t);
            add_to_btree(&mut g_days, local.day_key(), &r.u);
        }
        out.push_str(&format!("gemini respuestas={}\n", g_recs.len()));
        for (k, v) in &g_days {
            out.push_str(&format!("gemini-dia {} {} {} 0 {}\n", k, v[0], v[1], v[3]));
        }
    }

    if let Some(parent) = out_file.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    fs::write(out_file, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keep_drops_hidden_ai_but_never_all() {
        let p = |n: &str| Provider {
            name: n.to_string(),
            today: None,
            rows: vec![Row {
                label: "5 horas".to_string(),
                short: "5h",
                pct: Some(7.0),
                level: Level::Ok,
                right: String::new(),
                left: String::new(),
                at: String::new(),
                hint: String::new(),
            }],
            note: None,
            warn: false,
            action: None,
            hint: None,
        };
        let s = |n: &str| Strip { name: n.to_string(), time: String::new(), cells: Vec::new() };
        let mut v = View {
            providers: vec![p("Claude"), p("Gemini"), p("Claude y GPT (Antigravity)")],
            local: Vec::new(),
            context: Some("Contexto 1K".to_string()),
            footer: String::new(),
            mini: "Claude 7% · Gemini 7%".to_string(),
            mini_pct: String::new(),
            mini_level: Level::None,
            tray: String::new(),
            strip: vec![s("Claude"), s("Gemini")],
            quotas: Vec::new(),
            usage: None,
        };
        assert!(v.keep(Show { claude: false, gemini: true }));
        assert_eq!(v.mini, "Gemini 7%");
        assert_eq!(v.tray, "Gemini 7%");
        assert_eq!(v.providers.len(), 2);
        assert_eq!(v.strip[0].name, "Gemini");
        assert!(v.context.is_none());
        // Pedir solo Claude cuando la vista ya no lo tiene no la vacía.
        assert!(!v.keep(Show { claude: true, gemini: false }));
        assert_eq!(v.providers.len(), 2);
    }

    #[test]
    fn averages_require_at_least_three_closed_periods() {
        let mut days = HashMap::new();
        days.insert("2026-12-20".to_string(), [100, 0, 0, 0]);
        days.insert("2026-12-21".to_string(), [200, 0, 0, 0]);
        days.insert("2026-12-24".to_string(), [300, 0, 0, 0]); // hoy (en curso)
        // Solo 2 periodos cerrados -> None y '-'
        assert!(avg_closed(&days, "2026-12-24").is_none());
        let rows = build_local_rows(&HashMap::new(), &days, &HashMap::new(), "", "2026-12-24", "");
        assert_eq!(rows[1].pct, "-");
        assert_eq!(rows[1].level, Level::None);

        // Con 3 periodos cerrados ya calcula porcentaje (media = 200, hoy = 300 -> 150%, Bad)
        days.insert("2026-12-22".to_string(), [300, 0, 0, 0]);
        let rows = build_local_rows(&HashMap::new(), &days, &HashMap::new(), "", "2026-12-24", "");
        assert_eq!(rows[1].pct, "150%");
        assert_eq!(rows[1].level, Level::Bad);

        // Sobre 999 muestra ">999%"
        days.insert("2026-12-24".to_string(), [500_000, 0, 0, 0]);
        let rows = build_local_rows(&HashMap::new(), &days, &HashMap::new(), "", "2026-12-24", "");
        assert_eq!(rows[1].pct, ">999%");
    }

    #[test]
    fn chained_five_hour_window() {
        let t0 = 1_700_000_000_000i64;
        let recs = vec![
            Rec { t: t0 + 1_000_000, s: None, k: None, u: [10, 0, 0, 0], p: None, m: None, h: 0 },
            // Segunda ventana empieza 1 h después del fin de la primera (t0 + 1_000_000 + 5h + 1h)
            Rec { t: t0 + 1_000_000 + FIVE_H_MS + 3_600_000, s: None, k: None, u: [20, 0, 0, 0], p: None, m: None, h: 0 },
        ];
        // Ahora estamos 2 h dentro de la segunda ventana
        let now = recs[1].t + 2 * 3_600_000;
        let (reset, est, idle) = advance_window(&recs, Some(t0), FIVE_H_MS, false, now);
        assert!(est);
        assert!(!idle);
        assert_eq!(reset, recs[1].t + FIVE_H_MS);

        // Si ya pasó el fin de la segunda ventana sin más mensajes -> idle ("sin uso")
        let later = reset + 60_000;
        let (_, est2, idle2) = advance_window(&recs, Some(t0), FIVE_H_MS, false, later);
        assert!(est2);
        assert!(idle2);
    }

    #[test]
    fn sum_in_range_inverted_bounds_returns_zero() {
        let recs = vec![
            Rec { t: 100, s: None, k: None, u: [10, 5, 0, 0], p: None, m: None, h: 0 },
            Rec { t: 200, s: None, k: None, u: [20, 0, 0, 0], p: None, m: None, h: 0 },
        ];
        assert_eq!(sum_in_range(&recs, 250, 150), 0);
        assert_eq!(sum_in_range(&recs, 100, 200), 35);
    }

    #[test]
    fn expired_claude_row_clears_pct_and_formats_dash() {
        let tz = LocalTz::current();
        let t0 = parse_iso_ms("2026-12-20T10:00:00Z").unwrap();
        let win = PlanWindow {
            utilization: Some(72.0),
            resets_at: Some("2026-12-20T10:00:00Z".to_string()),
            since: None,
        };
        let recs = vec![Rec {
            t: t0 + 600_000,
            s: None,
            k: None,
            u: [500, 100, 0, 0],
            p: None,
            m: None,
            h: 0,
        }];
        let now = recs[0].t + 3 * 3_600_000 + 40 * 60_000;
        let row = build_claude_row("5 horas", "5h", &win, FIVE_H_MS, false, &recs, now, &tz)
            .unwrap();
        assert!(row.pct.is_none());
        assert_eq!(row.level, Level::None);
        assert_eq!(row.right, "~1h 20m");
        assert!(row.left.is_empty());
        assert!(!row.hint.contains("quedan"));

        let (st, mini) = provider_strip_and_mini("Claude", &[row]);
        assert_eq!(
            st.cells[0],
            StripCell {
                label: "5h".to_string(),
                text: "–".to_string(),
                level: Level::None,
                pct: None,
            }
        );
        assert_eq!(st.time, "~1h 20m");
        assert_eq!(mini, Some(("Claude –".to_string(), Level::None)));

        // Ventana vencida sin uso posterior -> "sin uso" y sin porcentaje
        let later = recs[0].t + FIVE_H_MS + 60_000;
        let idle_row = build_claude_row("5 horas", "5h", &win, FIVE_H_MS, false, &recs, later, &tz)
            .unwrap();
        assert!(idle_row.pct.is_none());
        assert_eq!(idle_row.level, Level::None);
        assert_eq!(idle_row.right, "sin uso");
        assert!(!idle_row.hint.contains("quedan"));
    }

    #[test]
    fn strip_uses_short_and_mini_requires_5h() {
        let sem_only = vec![Row {
            label: "Semana".to_string(),
            short: "Sem",
            pct: Some(40.0),
            level: Level::Ok,
            right: "3 d".to_string(),
            left: String::new(),
            at: String::new(),
            hint: String::new(),
        }];
        let (st, mini) = provider_strip_and_mini("Claude", &sem_only);
        assert_eq!(
            st.cells,
            vec![StripCell {
                label: "Sem".to_string(),
                text: "40%".to_string(),
                level: Level::Ok,
                pct: Some(40.0),
            }]
        );
        assert!(st.time.is_empty());
        assert!(mini.is_none());

        let both = vec![
            sem_only[0].clone(),
            Row {
                label: "5 horas".to_string(),
                short: "5h",
                pct: Some(15.0),
                level: Level::Ok,
                right: "2h 00m".to_string(),
                left: String::new(),
                at: String::new(),
                hint: String::new(),
            },
        ];
        let (st2, mini2) = provider_strip_and_mini("Gemini", &both);
        assert_eq!(st2.cells[0].label, "Sem");
        assert_eq!(st2.cells[1].label, "5h");
        assert_eq!(st2.time, "2h 00m");
        assert_eq!(mini2, Some(("Gemini 15%".to_string(), Level::Ok)));
    }

    #[test]
    fn reset_text_rounds_days_down_and_drops_prefix() {
        assert_eq!(format_reset_right(4 * 3_600_000 + 28 * 60_000, false, false), "4h 28m");
        assert_eq!(format_reset_right(80 * 60_000, true, false), "~1h 20m");
        assert_eq!(format_reset_right(6 * DAY_MS + 17 * 3_600_000, false, false), "6 d");
        assert_eq!(format_reset_right(0, false, true), "sin uso");

        assert_eq!(age_note(59), "act. hace 59 min");
        assert_eq!(age_note(60), "act. hace 1 h");
        assert_eq!(age_error_note(726, "x"), "de hace 12 h · x");
        assert_eq!(age_error_note(1439, "x"), "de hace 23 h · x");
        assert_eq!(age_error_note(1440, "x"), "de hace 1 d · x");
    }

    #[test]
    fn session_context_skips_synthetic_zero_replies() {
        let recs = vec![
            Rec { t: 1, s: Some("s1".into()), k: None, u: [5_000, 100, 0, 0], p: None, m: None, h: 0 },
            Rec { t: 2, s: Some("s2".into()), k: None, u: [1_000, 200, 500, 48_500], p: None, m: None, h: 0 },
            Rec { t: 3, s: Some("s2".into()), k: None, u: [0, 0, 0, 0], p: None, m: None, h: 0 },
        ];
        assert_eq!(session_context(&recs, "s2"), Some(50_000));

        // Sesión donde todas las respuestas son sintéticas en 0: no cae a otra sesión ni muestra "Contexto 0".
        let zero_only = vec![
            Rec { t: 1, s: Some("s1".into()), k: None, u: [5_000, 100, 0, 0], p: None, m: None, h: 0 },
            Rec { t: 2, s: Some("s3".into()), k: None, u: [0, 50, 0, 0], p: None, m: None, h: 0 },
            Rec { t: 3, s: Some("s3".into()), k: None, u: [0, 0, 0, 0], p: None, m: None, h: 0 },
        ];
        assert_eq!(session_context(&zero_only, "s3"), None);
    }

    #[test]
    fn quedan_only_when_estimable() {
        assert_eq!(quedan_text(0, 50.0), "");
        assert_eq!(quedan_text(100, 0.0), "");
        assert!(quedan_text(100, 50.0).starts_with("quedan ~"));
    }

    #[test]
    fn is_fresh_requires_no_error_and_recent_sample() {
        assert!(is_fresh(None, 0));
        assert!(is_fresh(None, 9));
        assert!(!is_fresh(None, 10));
        assert!(!is_fresh(Some("error"), 0));
    }

    #[test]
    fn push_quota_drops_invalid_or_finished_windows() {
        let tz = LocalTz::current();
        let now = 1_700_000_000_000i64;
        let sampled = now - 30_000;
        let mut out = Vec::new();

        // Falta porcentaje o no es finito.
        push_quota(&mut out, "claude-5h", "Claude · 5 horas", None, Ok(Some(now + 60_000)), sampled, now, &tz);
        push_quota(&mut out, "claude-5h", "Claude · 5 horas", Some(f64::NAN), Ok(Some(now + 60_000)), sampled, now, &tz);
        push_quota(&mut out, "claude-5h", "Claude · 5 horas", Some(f64::INFINITY), Ok(Some(now + 60_000)), sampled, now, &tz);
        // resets_at presente pero inválido.
        push_quota(&mut out, "claude-5h", "Claude · 5 horas", Some(85.0), Err(()), sampled, now, &tz);
        // Ventana ya vencida (r <= now).
        push_quota(&mut out, "claude-5h", "Claude · 5 horas", Some(85.0), Ok(Some(now)), sampled, now, &tz);
        push_quota(&mut out, "claude-5h", "Claude · 5 horas", Some(85.0), Ok(Some(now - 1)), sampled, now, &tz);
        assert!(out.is_empty());

        // Ventana futura y ventana sin reset_at sí entran.
        push_quota(&mut out, "claude-5h", "Claude · 5 horas", Some(82.0), Ok(Some(now + 3_600_000)), sampled, now, &tz);
        push_quota(&mut out, "gemini-5h", "Gemini · 5 horas", Some(0.0), Ok(None), sampled, now, &tz);
        assert_eq!(out.len(), 2);
        assert!(!out[0].at.is_empty());
        assert_eq!(out[0].sampled_at, sampled);
        assert!(out[1].at.is_empty());
        assert_eq!(out[1].sampled_at, sampled);
    }

    #[test]
    fn new_tokens_ignore_cache_read_in_today_local_and_left() {
        let tz = LocalTz::current();
        let now = parse_iso_ms("2026-12-26T15:00:00Z").unwrap();
        let today_key = tz.utc_ms_to_local(now).day_key();

        // "hoy" y "quedan ~X" excluyen cache_read.
        let recs = vec![Rec {
            t: now - 600_000,
            s: Some("s1".into()),
            k: None,
            u: [600, 300, 100, 99_000],
            p: None,
            m: None,
            h: 0,
        }];
        assert_eq!(today_new_tokens(&recs, &today_key, &tz), 1_000);
        assert_eq!(sum_in_range(&recs, now - FIVE_H_MS, now), 1_000);

        let win = PlanWindow {
            utilization: Some(50.0),
            resets_at: Some(crate::util::format_iso_utc(now + 3_600_000)),
            since: None,
        };
        let row = build_claude_row("5 horas", "5h", &win, FIVE_H_MS, false, &recs, now, &tz)
            .unwrap();
        assert_eq!(row.left, "quedan ~1K");
        assert!(row.hint.contains("1K"));

        let g_bucket = GeminiBucket {
            used_pct: 50.0,
            reset_at: Some(now + 3_600_000),
            since: None,
        };
        let g_row = build_gemini_row("5 horas", "5h", &g_bucket, FIVE_H_MS, Some(&recs), now, &tz);
        assert_eq!(g_row.left, "quedan ~1K");

        // Cupo devuelto antes de tiempo: lo gastado antes no entra en la estimación.
        let mut recs = recs;
        recs.insert(0, Rec { t: now - 7_200_000, u: [9_000, 0, 0, 0], ..recs[0].clone() });
        let since = Some(now - 3_600_000);
        let win = PlanWindow { since, ..win };
        let row = build_claude_row("5 horas", "5h", &win, FIVE_H_MS, false, &recs, now, &tz)
            .unwrap();
        assert_eq!(row.left, "quedan ~1K");
        let g_bucket = GeminiBucket { since, ..g_bucket };
        let g_row = build_gemini_row("5 horas", "5h", &g_bucket, FIVE_H_MS, Some(&recs), now, &tz);
        assert_eq!(g_row.left, "quedan ~1K");

        // Tabla clásica: total, promedio y porcentaje sobre la misma base sin cache_read.
        let mut days = HashMap::new();
        days.insert("2026-12-20".to_string(), [100, 50, 50, 50_000]);
        days.insert("2026-12-21".to_string(), [100, 50, 50, 80_000]);
        days.insert("2026-12-22".to_string(), [100, 50, 50, 20_000]);
        days.insert("2026-12-26".to_string(), [200, 100, 100, 900_000]);
        let rows = build_local_rows(&HashMap::new(), &days, &HashMap::new(), "", "2026-12-26", "");
        assert_eq!(rows[1].total, "400");
        assert_eq!(rows[1].avg, "200");
        assert_eq!(rows[1].pct, "200%");
    }

    // Datos reales de este equipo (red y agy incluidos): cargo test --release vista_real -- --ignored --nocapture
    #[test]
    #[ignore]
    fn vista_real() {
        let paths = Paths::resolve();
        let consent = Consent::load(&paths);
        let (mut c, mut p, mut g) = (Claude::new(&paths), Plan::new(&paths), Gemini::new(&paths));
        let show = Show { claude: true, gemini: true };
        println!("{:#?}", build(&paths, &mut c, &mut p, &mut g, &consent, show, false));
    }
}
