// Agregación de uso de los últimos 7 días (por día, proyecto y modelo) y estimación de costo a precios de API.
use std::collections::HashMap;

use crate::lang;
use crate::tr;
use crate::util::{civil_from_days, days_from_civil, new_tokens, LocalDateTime, LocalTz, Rec};

pub const TEMP_PROJECT: &str = "*temp*";

#[derive(Clone, Debug, PartialEq)]
pub struct Usage {
    pub days: Vec<Day>,
    pub projects: Vec<Item>,
    pub models: Vec<Item>,
    pub claude: i64,
    pub gemini: i64,
    pub cache_read: i64,
    pub cost: Option<f64>,
    pub unpriced: bool,
    pub names: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Day {
    pub label: String,
    pub claude: i64,
    pub gemini: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub label: String,
    pub claude: i64,
    pub gemini: i64,
    pub cost: Option<f64>,
    pub claude_cost: f64,
    pub gemini_cost: f64,
}

/// Extrae el nombre corto del proyecto a partir de una ruta; descarta rutas de worktrees y agrupa temporales.
pub fn project_name(path: &str) -> String {
    let norm = path.trim().replace('/', "\\");
    let lower = norm.to_ascii_lowercase();
    let wt = "\\.claude\\worktrees\\";
    let wt_end = "\\.claude\\worktrees";
    let cut = if let Some(pos) = lower.find(wt) {
        &norm[..pos]
    } else if let Some(pos) = lower.rfind(wt_end) {
        if pos + wt_end.len() == lower.len() {
            &norm[..pos]
        } else {
            norm.as_str()
        }
    } else {
        norm.as_str()
    };

    let cut_lower = cut.to_ascii_lowercase();
    if cut_lower.contains("\\appdata\\local\\")
        || cut_lower.ends_with("\\appdata\\local")
        || cut_lower.contains("\\temp\\")
        || cut_lower.ends_with("\\temp")
    {
        return TEMP_PROJECT.to_string();
    }

    cut.split('\\')
        .rev()
        .find(|s| !s.is_empty())
        .unwrap_or("")
        .to_string()
}

/// Quita sufijos `-YYYYMMDD` y `[1m]` al final de un identificador de Claude.
fn strip_claude_suffixes(mut s: &str) -> &str {
    if let Some(rest) = s.strip_suffix("[1m]") {
        s = rest;
    }
    if let Some((head, tail)) = s.rsplit_once('-') {
        if tail.len() == 8 && tail.bytes().all(|b| b.is_ascii_digit()) {
            s = head;
        }
    }
    if let Some(rest) = s.strip_suffix("[1m]") {
        s = rest;
    }
    s
}

/// Nombre legible de un modelo: formatea ids `claude-*` y devuelve el resto sin cambios.
pub fn model_label(m: &str) -> String {
    if !m.starts_with("claude-") {
        return m.to_string();
    }
    let clean = strip_claude_suffixes(m);
    let mut out = String::with_capacity(clean.len() + 4);
    let mut prev_digits = false;

    for (i, part) in clean.split('-').enumerate() {
        if part.is_empty() {
            continue;
        }
        let is_digits = part.bytes().all(|b| b.is_ascii_digit());
        if i > 0 && !out.is_empty() {
            out.push(if prev_digits && is_digits { '.' } else { ' ' });
        }
        if is_digits {
            out.push_str(part);
        } else {
            let mut chars = part.chars();
            if let Some(first) = chars.next() {
                for up in first.to_uppercase() {
                    out.push(up);
                }
                out.push_str(chars.as_str());
            }
        }
        prev_digits = is_digits;
    }
    out
}

/// Costo estimado en USD a precios de API (2026-12-26).
/// Claude: https://platform.claude.com/docs/en/about-claude/pricing
/// Gemini: https://ai.google.dev/gemini-api/docs/pricing
pub fn cost(r: &Rec) -> Option<f64> {
    let m = r.m.as_deref()?;
    let [input, output, cache_w, cache_r] = r.u;
    let prompt = input.saturating_add(cache_w).saturating_add(cache_r);

    if m.starts_with("claude-") {
        let base = strip_claude_suffixes(m).strip_prefix("claude-")?;
        let (i, o, c) = match base {
            "fable-5-2" | "mythos-5-2" => (8.0, 40.0, 0.20),
            "fable-5-1" | "mythos-5-1" => (10.0, 50.0, 0.25),
            "fable-5" | "mythos-5" => (10.0, 50.0, 1.0),
            "opus-5-6" | "opus-5-5" => (4.0, 20.0, 0.20),
            "opus-5" | "opus-4-8" | "opus-4-7" | "opus-4-6" | "opus-4-5" => (5.0, 25.0, 0.50),
            "opus-4-1" | "opus-4" => (15.0, 75.0, 1.50),
            "sonnet-5-6" | "sonnet-5-5" => (2.0, 10.0, 0.10),
            "sonnet-5" => (2.0, 10.0, 0.20),
            "sonnet-4-6" | "sonnet-4-5" | "sonnet-4" => (3.0, 15.0, 0.30),
            "haiku-5-5" => {
                if prompt > 100_000 {
                    (0.50, 2.50, 0.05)
                } else {
                    (0.10, 0.50, 0.01)
                }
            }
            "haiku-4-5" => (1.0, 5.0, 0.10),
            _ => return None,
        };
        let cw = cache_w.max(0);
        let h = r.h.clamp(0, cw);
        let c5m = cw - h;
        let usd = (input as f64 * i
            + output as f64 * o
            + c5m as f64 * 1.25 * i
            + h as f64 * 2.0 * i
            + cache_r as f64 * c)
            / 1_000_000.0;
        return Some(usd.max(0.0));
    }

    let low = m.to_ascii_lowercase();
    if low.starts_with("gemini") {
        let jan_2027_ms = days_from_civil(2027, 1, 1) * 86_400_000;
        let (i, o, c) = if low.contains("carbon") {
            (4.0, 20.0, 0.20)
        } else if low.contains("neon") {
            (3.0, 15.0, 0.15)
        } else if low.contains("hydrogen") || low.contains("helium") {
            (1.50, 7.50, 0.075)
        } else if low.contains("3.8 flash") || low.contains("3.6 flash") {
            if r.t < jan_2027_ms {
                (0.75, 3.75, 0.075)
            } else {
                (1.50, 7.50, 0.15)
            }
        } else if low.contains("3.5 flash-lite") {
            (0.30, 2.50, 0.03)
        } else if low.contains("3.1 flash-lite") {
            (0.25, 1.50, 0.025)
        } else if low.contains("3.1 pro") {
            if prompt > 200_000 {
                (4.0, 18.0, 0.40)
            } else {
                (2.0, 12.0, 0.20)
            }
        } else {
            return None;
        };
        let usd = (input as f64 * i + output as f64 * o + cache_r as f64 * c) / 1_000_000.0;
        return Some(usd.max(0.0));
    }

    None
}

fn add_opt_cost(slot: &mut Option<f64>, v: Option<f64>) {
    if let Some(c) = v {
        *slot = Some(slot.unwrap_or(0.0) + c);
    }
}

#[derive(Default)]
struct Acc {
    claude: i64,
    gemini: i64,
    claude_cost: f64,
    gemini_cost: f64,
    has_cost: bool,
}

impl Acc {
    fn add(&mut self, is_claude: bool, toks: i64, rec_cost: Option<f64>) {
        if is_claude {
            self.claude = self.claude.saturating_add(toks);
            if let Some(c) = rec_cost {
                self.claude_cost += c;
                self.has_cost = true;
            }
        } else {
            self.gemini = self.gemini.saturating_add(toks);
            if let Some(c) = rec_cost {
                self.gemini_cost += c;
                self.has_cost = true;
            }
        }
    }
}

fn finish_items(map: HashMap<String, Acc>) -> Vec<Item> {
    let mut items: Vec<Item> = map
        .into_iter()
        .map(|(label, a)| Item {
            label,
            claude: a.claude,
            gemini: a.gemini,
            cost: a.has_cost.then_some(a.claude_cost + a.gemini_cost),
            claude_cost: a.claude_cost,
            gemini_cost: a.gemini_cost,
        })
        .collect();
    // Orden por costo descendente; sin precio al final por tokens y luego por etiqueta.
    items.sort_by(|a, b| {
        let cost_ord = match (a.cost, b.cost) {
            (Some(ca), Some(cb)) => cb.total_cmp(&ca),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        };
        cost_ord
            .then_with(|| {
                b.claude
                    .saturating_add(b.gemini)
                    .cmp(&a.claude.saturating_add(a.gemini))
            })
            .then_with(|| a.label.cmp(&b.label))
    });
    if items.len() > 6 {
        let rest = items.split_off(5);
        let n = rest.len();
        let mut rc = 0i64;
        let mut rg = 0i64;
        let mut rc_cost = 0.0f64;
        let mut rg_cost = 0.0f64;
        let mut has_cost = false;
        for it in rest {
            rc = rc.saturating_add(it.claude);
            rg = rg.saturating_add(it.gemini);
            rc_cost += it.claude_cost;
            rg_cost += it.gemini_cost;
            if it.cost.is_some() {
                has_cost = true;
            }
        }
        items.push(Item {
            label: tr!("Otros ({})", "Others ({})", n),
            claude: rc,
            gemini: rg,
            cost: has_cost.then_some(rc_cost + rg_cost),
            claude_cost: rc_cost,
            gemini_cost: rg_cost,
        });
    }
    items
}

/// Construye el resumen de los últimos 7 días calendario locales (hoy al final).
pub fn build(claude: &[Rec], gemini: &[Rec], names: bool, now: i64, tz: &LocalTz) -> Usage {
    let local_now = tz.utc_ms_to_local(now);
    let today_day = days_from_civil(local_now.year as i64, local_now.month, local_now.day);
    let first_day = today_day - 6;
    let cur_lang = lang::current();

    let mut days = Vec::with_capacity(7);
    for i in 0..7i64 {
        let label = if i == 6 {
            lang::t("hoy", "today").to_string()
        } else {
            let dnum = first_day + i;
            let (_, _, d) = civil_from_days(dnum);
            // 1970-01-01 fue jueves (4).
            let dow = (dnum + 4).rem_euclid(7) as u32;
            format!("{} {}", LocalDateTime::weekday_short_for(dow, cur_lang), d)
        };
        days.push(Day {
            label,
            claude: 0,
            gemini: 0,
        });
    }

    let mut total_claude = 0i64;
    let mut total_gemini = 0i64;
    let mut total_cache_read = 0i64;
    let mut total_cost: Option<f64> = None;
    let mut unpriced = false;
    let mut proj_map: HashMap<String, Acc> = HashMap::new();
    let mut model_map: HashMap<String, Acc> = HashMap::new();

    for (is_claude, recs) in [(true, claude), (false, gemini)] {
        for r in recs {
            let toks = new_tokens(&r.u).max(0);
            let cr = r.u[3].max(0);
            if toks == 0 && cr == 0 {
                continue;
            }
            let loc = tz.utc_ms_to_local(r.t);
            let dnum = days_from_civil(loc.year as i64, loc.month, loc.day);
            let idx = dnum - first_day;
            if !(0..7).contains(&idx) {
                continue;
            }
            total_cache_read = total_cache_read.saturating_add(cr);
            if toks > 0 {
                let day = &mut days[idx as usize];
                if is_claude {
                    day.claude = day.claude.saturating_add(toks);
                    total_claude = total_claude.saturating_add(toks);
                } else {
                    day.gemini = day.gemini.saturating_add(toks);
                    total_gemini = total_gemini.saturating_add(toks);
                }
            }

            if names {
                let rec_cost = cost(r);
                if rec_cost.is_some() {
                    add_opt_cost(&mut total_cost, rec_cost);
                } else {
                    unpriced = true;
                }

                let p_key = match r.p.as_deref().filter(|s| !s.is_empty()) {
                    Some(TEMP_PROJECT) => {
                        lang::t("Carpetas temporales", "Temporary folders").to_string()
                    }
                    Some(s) => s.to_string(),
                    None => lang::t("Sin carpeta", "No folder").to_string(),
                };
                proj_map
                    .entry(p_key)
                    .or_default()
                    .add(is_claude, toks, rec_cost);

                let m_key = match r.m.as_deref().filter(|s| !s.is_empty()) {
                    Some(m) => model_label(m),
                    None => lang::t("Otro modelo", "Other model").to_string(),
                };
                model_map
                    .entry(m_key)
                    .or_default()
                    .add(is_claude, toks, rec_cost);
            }
        }
    }

    let (projects, models) = if names {
        (finish_items(proj_map), finish_items(model_map))
    } else {
        (Vec::new(), Vec::new())
    };

    Usage {
        days,
        projects,
        models,
        claude: total_claude,
        gemini: total_gemini,
        cache_read: total_cache_read,
        cost: if names { total_cost } else { None },
        unpriced: if names { unpriced } else { false },
        names,
    }
}

/// Formatea un costo en dólares ("US$ 0", "<US$ 0.01", "US$ 1.23", "US$ 160").
pub fn fmt_cost(v: f64) -> String {
    if !v.is_finite() || v <= 0.0 {
        "US$ 0".to_string()
    } else if v < 0.01 {
        "<US$ 0.01".to_string()
    } else if v < 99.995 {
        format!("US$ {:.2}", v)
    } else {
        format!("US$ {:.0}", v)
    }
}

/// Datos ficticios de ejemplo para `--demo` y las capturas de Ajustes.
pub fn demo() -> Usage {
    let cur = lang::current();
    let day_lbl = |dow: u32, d: u32| format!("{} {}", LocalDateTime::weekday_short_for(dow, cur), d);
    let days = vec![
        Day { label: day_lbl(0, 20), claude: 2_400_000, gemini: 600_000 },
        Day { label: day_lbl(1, 21), claude: 3_600_000, gemini: 900_000 },
        Day { label: day_lbl(2, 22), claude: 5_500_000, gemini: 1_250_000 },
        Day { label: day_lbl(3, 23), claude: 2_700_000, gemini: 400_000 },
        Day { label: day_lbl(4, 24), claude: 4_750_000, gemini: 1_100_000 },
        Day { label: day_lbl(5, 25), claude: 3_100_000, gemini: 700_000 },
        Day { label: lang::t("hoy", "today").to_string(), claude: 4_050_000, gemini: 950_000 },
    ];
    let claude: i64 = days.iter().map(|d| d.claude).sum();
    let gemini: i64 = days.iter().map(|d| d.gemini).sum();
    let projects = vec![
        Item { label: "tienda-web".to_string(), claude: 10_500_000, gemini: 2_100_000, cost: Some(245.0), claude_cost: 207.0, gemini_cost: 38.0 },
        Item { label: "api-pagos".to_string(), claude: 7_250_000, gemini: 1_400_000, cost: Some(168.0), claude_cost: 143.0, gemini_cost: 25.0 },
        Item { label: "app-movil".to_string(), claude: 4_200_000, gemini: 1_300_000, cost: Some(112.0), claude_cost: 86.0, gemini_cost: 26.0 },
        Item { label: "blog".to_string(), claude: 2_100_000, gemini: 500_000, cost: Some(54.0), claude_cost: 45.0, gemini_cost: 9.0 },
        Item { label: "scripts".to_string(), claude: 1_250_000, gemini: 350_000, cost: Some(36.0), claude_cost: 29.0, gemini_cost: 7.0 },
        Item { label: tr!("Otros ({})", "Others ({})", 2), claude: 800_000, gemini: 250_000, cost: Some(25.0), claude_cost: 20.0, gemini_cost: 5.0 },
    ];
    let models = vec![
        Item { label: "Claude Opus 5.6".to_string(), claude: 15_600_000, gemini: 0, cost: Some(390.0), claude_cost: 390.0, gemini_cost: 0.0 },
        Item { label: "Claude Sonnet 5.5".to_string(), claude: 8_750_000, gemini: 0, cost: Some(128.0), claude_cost: 128.0, gemini_cost: 0.0 },
        Item { label: "Gemini Neon (High)".to_string(), claude: 0, gemini: 4_100_000, cost: Some(86.0), claude_cost: 0.0, gemini_cost: 86.0 },
        Item { label: "Gemini 3.8 Flash".to_string(), claude: 0, gemini: 1_800_000, cost: Some(24.0), claude_cost: 0.0, gemini_cost: 24.0 },
        Item { label: "Claude Haiku 5.5".to_string(), claude: 1_750_000, gemini: 0, cost: Some(12.0), claude_cost: 12.0, gemini_cost: 0.0 },
    ];
    Usage {
        days,
        projects,
        models,
        claude,
        gemini,
        cache_read: 1_638_000_000,
        cost: Some(640.0),
        unpriced: false,
        names: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use crate::util::parse_iso_ms;

    fn rec(t: i64, u: [i64; 4], p: Option<&str>, m: Option<&str>, h: i64) -> Rec {
        Rec {
            t,
            s: None,
            k: None,
            u,
            p: p.map(Arc::from),
            m: m.map(Arc::from),
            h,
        }
    }

    #[test]
    fn project_name_handles_paths_worktrees_temp_and_roots() {
        assert_eq!(project_name(r"C:\Users\demo\GitHub\mi-repo"), "mi-repo");
        assert_eq!(
            project_name(r"C:\Users\demo\mi-repo\.claude\worktrees\feat-1"),
            "mi-repo"
        );
        assert_eq!(
            project_name(r"C:/Users/demo/mi-repo/.CLAUDE/Worktrees/sub/dir"),
            "mi-repo"
        );
        assert_eq!(
            project_name(r"C:\Users\demo\AppData\Local\Temp\scratch"),
            TEMP_PROJECT
        );
        assert_eq!(
            project_name(r"C:\Users\demo\AppData\Local\algo"),
            TEMP_PROJECT
        );
        assert_eq!(project_name(r"D:\Temp\prueba"), TEMP_PROJECT);
        assert_eq!(project_name("C:/Users/demo/proyecto"), "proyecto");
        assert_eq!(project_name(r"C:\Users\demo\proyecto\"), "proyecto");
        assert_eq!(project_name("C:/Users/demo/proyecto/"), "proyecto");
        assert_eq!(project_name(r"C:\"), "C:");
        assert_eq!(project_name("C:/"), "C:");
    }

    #[test]
    fn model_label_formats_claude_and_keeps_others() {
        assert_eq!(model_label("claude-opus-5-6"), "Claude Opus 5.6");
        assert_eq!(model_label("claude-opus-5-6[1m]"), "Claude Opus 5.6");
        assert_eq!(
            model_label("claude-3-5-sonnet-20241022"),
            "Claude 3.5 Sonnet"
        );
        assert_eq!(model_label("claude-opus-5"), "Claude Opus 5");
        assert_eq!(
            model_label("claude-sonnet-4-5-20250929[1m]"),
            "Claude Sonnet 4.5"
        );
        assert_eq!(model_label("Gemini Neon (High)"), "Gemini Neon (High)");
        assert_eq!(model_label("gpt-5"), "gpt-5");
    }

    #[test]
    fn cost_matches_pricing_rules() {
        let t_2026 = parse_iso_ms("2026-12-26T12:00:00Z").unwrap();
        let t_2027 = parse_iso_ms("2027-01-01T00:00:00Z").unwrap();

        // opus-5-6: (4, 20, 0.20) con escrituras de 5m (1.25x) y 1h (2x)
        let r_opus = rec(
            t_2026,
            [1_000_000, 100_000, 1_000_000, 2_000_000],
            None,
            Some("claude-opus-5-6"),
            400_000,
        );
        // 4 + 2 + 0.6*5 + 0.4*8 + 0.4 = 12.6
        let c_opus = cost(&r_opus).unwrap();
        assert!((c_opus - 12.6).abs() < 1e-9, "got {c_opus}");

        // Id con fecha y [1m] usa la misma tarifa
        let r_dated = rec(
            t_2026,
            [1_000_000, 0, 0, 0],
            None,
            Some("claude-sonnet-4-5-20250929[1m]"),
            0,
        );
        assert!((cost(&r_dated).unwrap() - 3.0).abs() < 1e-9);

        // haiku-5-5 a ambos lados de 100_000 tokens de prompt
        let r_h_low = rec(t_2026, [50_000, 10_000, 0, 50_000], None, Some("claude-haiku-5-5"), 0);
        // prompt = 100_000 -> tarifa baja (0.10, 0.50, 0.01): 0.005 + 0.005 + 0.0005 = 0.0105
        assert!((cost(&r_h_low).unwrap() - 0.0105).abs() < 1e-9);
        let r_h_high = rec(t_2026, [50_001, 10_000, 0, 50_000], None, Some("claude-haiku-5-5"), 0);
        // prompt = 100_001 -> tarifa alta (0.50, 2.50, 0.05): 0.0250005 + 0.025 + 0.0025 = 0.0525005
        assert!((cost(&r_h_high).unwrap() - 0.0525005).abs() < 1e-9);

        // Gemini 3.8 Flash antes y desde 2027-01-01 UTC
        let r_f_pre = rec(t_2026, [1_000_000, 1_000_000, 0, 1_000_000], None, Some("Gemini 3.8 Flash"), 0);
        assert!((cost(&r_f_pre).unwrap() - (0.75 + 3.75 + 0.075)).abs() < 1e-9);
        let r_f_post = rec(t_2027, [1_000_000, 1_000_000, 0, 1_000_000], None, Some("Gemini 3.8 Flash"), 0);
        assert!((cost(&r_f_post).unwrap() - (1.50 + 7.50 + 0.15)).abs() < 1e-9);

        // Desconocido -> None
        let r_unk = rec(t_2026, [1000, 1000, 0, 0], None, Some("claude-desconocido-9"), 0);
        assert_eq!(cost(&r_unk), None);
        let r_other = rec(t_2026, [1000, 1000, 0, 0], None, Some("Neon sin prefijo"), 0);
        assert_eq!(cost(&r_other), None);
    }

    #[test]
    fn fmt_cost_formats_ranges() {
        assert_eq!(fmt_cost(0.0), "US$ 0");
        assert_eq!(fmt_cost(0.005), "<US$ 0.01");
        assert_eq!(fmt_cost(1.234), "US$ 1.23");
        assert_eq!(fmt_cost(99.99), "US$ 99.99");
        assert_eq!(fmt_cost(100.0), "US$ 100");
        assert_eq!(fmt_cost(160.4), "US$ 160");
    }

    #[test]
    fn build_aggregates_seven_days_order_others_and_names_off() {
        let tz = LocalTz::current();
        let now = parse_iso_ms("2026-12-26T15:00:00Z").unwrap();
        let day_ms = 86_400_000i64;

        // Encuentra un instante en la frontera local entre hoy y ayer para probar el cambio de día.
        let loc_now = tz.utc_ms_to_local(now);
        let today_num = days_from_civil(loc_now.year as i64, loc_now.month, loc_now.day);
        let mut boundary = now;
        while {
            let l = tz.utc_ms_to_local(boundary - 60_000);
            days_from_civil(l.year as i64, l.month, l.day) == today_num
        } {
            boundary -= 60_000;
        }
        let just_after_midnight = boundary;
        let just_before_midnight = boundary - 60_000;

        // 7 proyectos distintos para verificar agrupación en "Otros (2)" y orden descendente.
        let claude = vec![
            rec(just_after_midnight, [700, 0, 0, 0], Some("p1"), Some("claude-opus-5-6"), 0),
            rec(just_before_midnight, [600, 0, 0, 0], Some("p2"), Some("claude-opus-5-6"), 0),
            rec(now - 2 * day_ms, [500, 0, 0, 0], Some("p3"), Some("claude-sonnet-5-5"), 0),
            rec(now - 3 * day_ms, [400, 0, 0, 0], Some("p4"), Some("claude-haiku-5-5"), 0),
            rec(now - 4 * day_ms, [300, 0, 0, 0], Some("p5"), Some("claude-opus-5"), 0),
            rec(now - 5 * day_ms, [200, 0, 0, 0], Some("p6"), Some("claude-sonnet-5"), 0),
            rec(now - 6 * day_ms, [100, 0, 0, 0], Some("p7"), Some("desconocido"), 0),
            // Fuera de la ventana de 7 días y registro con 0 tokens: deben ignorarse.
            rec(now - 8 * day_ms, [9999, 0, 0, 0], Some("viejo"), Some("claude-opus-5-6"), 0),
            rec(now, [0, 0, 0, 0], Some("cero"), Some("claude-opus-5-6"), 0),
        ];
        let gemini = vec![
            rec(just_after_midnight, [50, 0, 0, 0], Some("p1"), Some("Gemini Neon (High)"), 0),
        ];

        let u = build(&claude, &gemini, true, now, &tz);
        assert_eq!(u.days.len(), 7);
        assert_eq!(u.days[6].label, "hoy");
        assert_eq!(u.days[6].claude, 700);
        assert_eq!(u.days[6].gemini, 50);
        assert_eq!(u.days[5].claude, 600);
        assert_eq!(u.claude, 2800);
        assert_eq!(u.gemini, 50);
        assert!(u.cost.is_some());
        assert!(u.unpriced);
        assert!(u.names);

        // 7 proyectos -> 5 más caros + "Otros (2)" (p4 con haiku + p7 sin precio = 400 + 100)
        assert_eq!(u.projects.len(), 6);
        assert_eq!(u.projects[0].label, "p1");
        assert_eq!(u.projects[0].claude + u.projects[0].gemini, 750);
        assert_eq!(u.projects[1].label, "p2");
        assert_eq!(u.projects[2].label, "p5");
        assert_eq!(u.projects[5].label, "Otros (2)");
        assert_eq!(u.projects[5].claude, 500);
        // El reparto Claude/Gemini cuadra con el costo de cada ítem y con el total, «Otros» incluido.
        for it in u.projects.iter().chain(&u.models) {
            assert!((it.claude_cost + it.gemini_cost - it.cost.unwrap_or(0.0)).abs() < 1e-9);
        }
        let by_project: f64 = u.projects.iter().filter_map(|it| it.cost).sum();
        assert!((by_project - u.cost.unwrap()).abs() < 1e-9);

        // Exactamente 6 proyectos: muestra los seis sin agrupar (p4 es el más barato).
        let u6 = build(&claude[..6], &[], true, now, &tz);
        assert_eq!(u6.projects.len(), 6);
        assert_eq!(u6.projects[5].label, "p4");

        // Sin permiso de nombres: listas vacías y sin costo, pero conserva totales diarios.
        let off = build(&claude, &gemini, false, now, &tz);
        assert_eq!(off.days.len(), 7);
        assert_eq!(off.claude, 2800);
        assert_eq!(off.gemini, 50);
        assert!(off.projects.is_empty());
        assert!(off.models.is_empty());
        assert_eq!(off.cost, None);
        assert!(!off.unpriced);
        assert!(!off.names);
    }

    #[test]
    fn new_tokens_cache_read_cache_only_and_cost_order() {
        let tz = LocalTz::current();
        let now = parse_iso_ms("2026-12-26T15:00:00Z").unwrap();

        let claude = vec![
            // Mezcla con cache_read grande: días e ítems excluyen cache_read.
            rec(now, [1_000, 500, 200, 500_000], Some("mix"), Some("claude-opus-5-6"), 0),
            // Solo cache_read: no suma tokens nuevos, pero sí cache_read y costo.
            rec(now, [0, 0, 0, 1_000_000], Some("solo-cache"), Some("claude-opus-5-6"), 0),
            // Sin precio, muchos tokens: debe quedar después de los que tienen precio.
            rec(now, [90_000, 0, 0, 0], Some("sin-precio-a"), Some("desconocido"), 0),
            rec(now, [20_000, 0, 0, 0], Some("sin-precio-b"), Some("desconocido"), 0),
        ];
        let gemini = vec![
            rec(now, [2_000, 1_000, 0, 300_000], Some("mix"), Some("Gemini Neon (High)"), 0),
        ];

        let u = build(&claude, &gemini, true, now, &tz);
        // Totales diarios y globales sin cache_read.
        assert_eq!(u.days[6].claude, 1_700 + 90_000 + 20_000);
        assert_eq!(u.days[6].gemini, 3_000);
        assert_eq!(u.claude, 111_700);
        assert_eq!(u.gemini, 3_000);
        // cache_read suma ambas IA (500k + 1M + 300k).
        assert_eq!(u.cache_read, 1_800_000);

        // solo-cache cuesta 0.20 (1M * 0.20 / 1M), más que mix (0.181); sin precio al final por tokens.
        let labels: Vec<&str> = u.projects.iter().map(|p| p.label.as_str()).collect();
        assert_eq!(labels, vec!["solo-cache", "mix", "sin-precio-a", "sin-precio-b"]);

        let sc = &u.projects[0];
        assert_eq!(sc.claude, 0);
        assert_eq!(sc.gemini, 0);
        assert!((sc.cost.unwrap() - 0.20).abs() < 1e-9);
        assert!((sc.claude_cost - 0.20).abs() < 1e-9);
        assert_eq!(sc.gemini_cost, 0.0);

        // En todos los ítems, claude_cost + gemini_cost suma el costo total.
        for it in u.projects.iter().chain(u.models.iter()) {
            match it.cost {
                Some(c) => assert!(((it.claude_cost + it.gemini_cost) - c).abs() < 1e-12),
                None => {
                    assert_eq!(it.claude_cost, 0.0);
                    assert_eq!(it.gemini_cost, 0.0);
                }
            }
        }
        let mix = &u.projects[1];
        assert!(mix.claude_cost > 0.0 && mix.gemini_cost > 0.0);
        assert_eq!(mix.claude, 1_700);
        assert_eq!(mix.gemini, 3_000);

        // Sin nombres igual conserva cache_read.
        let off = build(&claude, &gemini, false, now, &tz);
        assert_eq!(off.cache_read, 1_800_000);

        // demo() coherente y en orden de costo descendente.
        let d = demo();
        assert!(d.cache_read > 1_000_000_000);
        for list in [&d.projects, &d.models] {
            for pair in list.windows(2) {
                assert!(pair[0].cost >= pair[1].cost);
            }
            for it in list {
                assert!(((it.claude_cost + it.gemini_cost) - it.cost.unwrap()).abs() < 1e-9);
            }
        }
    }
}
