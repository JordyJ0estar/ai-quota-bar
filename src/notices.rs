// Lógica pura y persistencia de avisos de límites de uso (sin duplicar por ventana ni tras reiniciar).
use std::collections::HashMap;
use std::fs;

use serde::{Deserialize, Serialize};

use crate::config::Paths;
use crate::model::{fmt_pct, Quota};
use crate::tr;
use crate::util::write_atomic;

/// Ventana ya notificada y nivel más alto avisado en ella.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Seen {
    reset: i64,
    level: u8,
}

pub type SeenMap = HashMap<String, Seen>;

// resets_at puede oscilar unos segundos o minutos entre consultas de la misma ventana.
const SAME_WINDOW_MS: i64 = 30 * 60_000;
const PACE_HISTORY_MS: i64 = 45 * 60_000;
const PACE_MIN_SPAN_MS: i64 = 20 * 60_000;
const PACE_ACTIVE_MS: i64 = 15 * 60_000;
const PACE_MARGIN_MS: i64 = 10 * 60_000;
const PACE_MIN_RISE: f64 = 3.0;
const PACE_MAX_PCT: f64 = 95.0;

#[derive(Clone, Copy, Debug)]
struct PaceSample {
    sampled_at: i64,
    pct: f64,
    reset: i64,
}

// ponytail: el historial de ritmo solo vive en memoria; tras reiniciar vuelve a necesitar 20 min.
#[derive(Default, Debug)]
pub struct Pace {
    samples: HashMap<String, Vec<PaceSample>>,
}

/// Evalúa las muestras recientes contra lo ya notificado y devuelve las líneas nuevas a mostrar.
pub fn evaluate(
    seen: &mut SeenMap,
    quotas: &[Quota],
    watched: impl Fn(&str) -> bool,
    levels: [u8; 2],
    now: i64,
) -> Vec<String> {
    // Una IA oculta o con avisos apagados olvida ventanas ya vencidas en silencio.
    // Las claves "-pace" las gestiona evaluate_pace.
    seen.retain(|id, s| id.ends_with("-pace") || now < s.reset || watched(id));

    let mut lines = Vec::new();
    for q in quotas {
        if !watched(q.id) {
            continue;
        }
        let mut renewed = false;
        if let Some(&s) = seen.get(q.id) {
            let ended = match q.reset_at {
                Some(r) if r.abs_diff(s.reset) < SAME_WINDOW_MS as u64 => false,
                _ => now >= s.reset || q.pct < s.level as f64,
            };
            if ended {
                seen.remove(q.id);
                renewed = true;
            }
        }

        let level = levels.into_iter().filter(|&l| q.pct >= l as f64).max();
        let prev = seen.get(q.id).map_or(0, |s| s.level);

        if let (Some(l), Some(r)) = (level, q.reset_at) {
            if l > prev {
                seen.insert(q.id.to_string(), Seen { reset: r, level: l });
                lines.push(tr!(
                    "{}: {} usado (reinicio {})",
                    "{}: {} used (reset {})",
                    q.name,
                    fmt_pct(Some(q.pct)),
                    q.at
                ));
                continue;
            }
        }
        if renewed {
            lines.push(tr!("{}: cupo renovado", "{}: quota renewed", q.name));
        }
    }
    lines
}

/// Proyecta cuándo se agotará cada cupo de 5 horas al ritmo reciente y avisa una vez por ventana.
pub fn evaluate_pace(
    pace: &mut Pace,
    seen: &mut SeenMap,
    quotas: &[Quota],
    watched: impl Fn(&str) -> bool,
    now: i64,
    clock: impl Fn(i64) -> String,
) -> Vec<String> {
    // Olvida avisos de ritmo de ventanas ya cerradas (con margen por oscilación de reset_at).
    seen.retain(|id, s| !id.ends_with("-pace") || now < s.reset.saturating_add(SAME_WINDOW_MS));

    let mut lines = Vec::new();
    for q in quotas {
        if !matches!(q.id, "claude-5h" | "gemini-5h") {
            continue;
        }
        let Some(reset) = q.reset_at else {
            continue;
        };

        // Siempre registra la muestra aunque el aviso esté apagado, para tener historial listo.
        let list = pace.samples.entry(q.id.to_string()).or_default();
        let is_newer = list.last().is_none_or(|last| q.sampled_at > last.sampled_at);
        if is_newer {
            if let Some(last) = list.last() {
                let diff_window = reset.abs_diff(last.reset) >= SAME_WINDOW_MS as u64;
                let dropped = q.pct < last.pct - 1.0;
                if diff_window || dropped {
                    list.clear();
                }
            }
            list.push(PaceSample {
                sampled_at: q.sampled_at,
                pct: q.pct,
                reset,
            });
            // Conserva solo las muestras dentro de los últimos 45 min respecto a la más reciente.
            let cutoff = q.sampled_at - PACE_HISTORY_MS;
            list.retain(|s| s.sampled_at >= cutoff);
        }

        if !watched(q.id) {
            continue;
        }
        let (Some(&first), Some(&last)) = (list.first(), list.last()) else {
            continue;
        };
        if last.pct >= PACE_MAX_PCT {
            continue;
        }
        let span = last.sampled_at - first.sampled_at;
        if span < PACE_MIN_SPAN_MS {
            continue;
        }
        let rise = last.pct - first.pct;
        if rise < PACE_MIN_RISE {
            continue;
        }
        // Si no subió en los últimos 15 min, el usuario paró y no conviene proyectar.
        let recent_ref = list
            .iter()
            .rev()
            .find(|s| last.sampled_at - s.sampled_at >= PACE_ACTIVE_MS);
        if recent_ref.is_none_or(|r| last.pct <= r.pct) {
            continue;
        }

        let pace_key = format!("{}-pace", q.id);
        if seen
            .get(&pace_key)
            .is_some_and(|s| reset.abs_diff(s.reset) < SAME_WINDOW_MS as u64)
        {
            continue;
        }

        let rate = rise / span as f64;
        let eta = (last.sampled_at + ((100.0 - last.pct) / rate).round() as i64).max(now);
        if eta >= reset - PACE_MARGIN_MS {
            continue;
        }

        seen.insert(pace_key, Seen { reset, level: 0 });
        lines.push(tr!(
            "{}: a este ritmo te quedas sin cupo a las {} (reinicio {})",
            "{}: at this pace you run out at {} (reset {})",
            q.name,
            clock(eta),
            q.at
        ));
    }
    lines
}

pub fn load(paths: &Paths) -> SeenMap {
    let text = match fs::read_to_string(paths.file("notices.json")) {
        Ok(t) => t,
        Err(_) => return SeenMap::new(),
    };
    serde_json::from_str(&text).unwrap_or_default()
}

pub fn save(paths: &Paths, seen: &SeenMap) {
    if crate::is_revoked() {
        return;
    }
    if let Ok(bytes) = serde_json::to_vec(seen) {
        let _ = write_atomic(&paths.file("notices.json"), &bytes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quota(id: &'static str, name: &'static str, pct: f64, reset_at: Option<i64>, at: &str) -> Quota {
        Quota {
            id,
            name,
            pct,
            reset_at,
            at: at.to_string(),
            sampled_at: 0,
        }
    }

    fn quota_at(
        id: &'static str,
        name: &'static str,
        pct: f64,
        reset_at: Option<i64>,
        at: &str,
        sampled_at: i64,
    ) -> Quota {
        Quota {
            id,
            name,
            pct,
            reset_at,
            at: at.to_string(),
            sampled_at,
        }
    }

    /// Formatea ms UTC como HH:MM (determinista sin depender de la zona horaria del equipo).
    fn utc_hhmm(ms: i64) -> String {
        let mins = ms.div_euclid(60_000).rem_euclid(24 * 60);
        format!("{:02}:{:02}", mins / 60, mins % 60)
    }

    #[test]
    fn crosses_threshold_without_repeating_on_jitter_or_reload() {
        let mut seen = SeenMap::new();
        let now = 1_700_000_000_000i64;
        let reset = now + 3_600_000;
        let q = quota("claude-5h", "Claude · 5 horas", 82.0, Some(reset), "07:00");

        let lines = evaluate(&mut seen, &[q], |_| true, [80, 95], now);
        assert_eq!(lines, vec!["Claude · 5 horas: 82% usado (reinicio 07:00)"]);

        // Misma ventana con leve oscilación de reset_at: no repite.
        let q2 = quota("claude-5h", "Claude · 5 horas", 84.0, Some(reset + 8_000), "07:00");
        assert!(evaluate(&mut seen, &[q2.clone()], |_| true, [80, 95], now + 60_000).is_empty());

        // Simula reinicio del widget vía serde: tampoco repite.
        let raw = serde_json::to_string(&seen).unwrap();
        let mut reloaded: SeenMap = serde_json::from_str(&raw).unwrap();
        assert!(evaluate(&mut reloaded, &[q2], |_| true, [80, 95], now + 120_000).is_empty());
    }

    #[test]
    fn notifies_second_level_and_collapses_big_jump() {
        let now = 1_700_000_000_000i64;
        let reset = now + 3_600_000;

        // Primero 80, luego 95 -> dos avisos separados.
        let mut seen = SeenMap::new();
        let l1 = evaluate(
            &mut seen,
            &[quota("claude-5h", "Claude · 5 horas", 80.0, Some(reset), "07:00")],
            |_| true,
            [80, 95],
            now,
        );
        assert_eq!(l1.len(), 1);
        let l2 = evaluate(
            &mut seen,
            &[quota("claude-5h", "Claude · 5 horas", 95.0, Some(reset), "07:00")],
            |_| true,
            [80, 95],
            now + 60_000,
        );
        assert_eq!(l2, vec!["Claude · 5 horas: 95% usado (reinicio 07:00)"]);

        // Salto directo 70 -> 96: una sola línea.
        let mut seen2 = SeenMap::new();
        assert!(evaluate(
            &mut seen2,
            &[quota("gemini-5h", "Gemini · 5 horas", 70.0, Some(reset), "08:00")],
            |_| true,
            [80, 95],
            now,
        )
        .is_empty());
        let jump = evaluate(
            &mut seen2,
            &[quota("gemini-5h", "Gemini · 5 horas", 96.0, Some(reset), "08:00")],
            |_| true,
            [80, 95],
            now + 60_000,
        );
        assert_eq!(jump, vec!["Gemini · 5 horas: 96% usado (reinicio 08:00)"]);

        // Bajar el umbral después no repite un nivel menor o igual al ya avisado.
        assert!(evaluate(
            &mut seen2,
            &[quota("gemini-5h", "Gemini · 5 horas", 96.0, Some(reset), "08:00")],
            |_| true,
            [60, 85],
            now + 120_000,
        )
        .is_empty());
    }

    #[test]
    fn notifies_renewal_once_with_or_without_next_reset() {
        let now = 1_700_000_000_000i64;
        let reset = now + 3_600_000;
        let mut seen = SeenMap::new();
        evaluate(
            &mut seen,
            &[quota("claude-5h", "Claude · 5 horas", 85.0, Some(reset), "07:00")],
            |_| true,
            [80, 95],
            now,
        );

        // Tras el reinicio con nueva ventana baja: un solo "cupo renovado".
        let after = reset + 60_000;
        let next_reset = after + 5 * 3_600_000;
        let q_new = quota("claude-5h", "Claude · 5 horas", 5.0, Some(next_reset), "12:00");
        assert_eq!(
            evaluate(&mut seen, &[q_new.clone()], |_| true, [80, 95], after),
            vec!["Claude · 5 horas: cupo renovado"]
        );
        assert!(evaluate(&mut seen, &[q_new], |_| true, [80, 95], after + 60_000).is_empty());

        // Renovación con reset_at None tras el reinicio (ventana sin uso nuevo).
        let mut seen2 = SeenMap::new();
        evaluate(
            &mut seen2,
            &[quota("gemini-5h", "Gemini · 5 horas", 90.0, Some(reset), "07:00")],
            |_| true,
            [80, 95],
            now,
        );
        let q_none = quota("gemini-5h", "Gemini · 5 horas", 0.0, None, "");
        assert_eq!(
            evaluate(&mut seen2, &[q_none.clone()], |_| true, [80, 95], after),
            vec!["Gemini · 5 horas: cupo renovado"]
        );
        assert!(evaluate(&mut seen2, &[q_none.clone()], |_| true, [80, 95], after + 60_000).is_empty());

        // Renovación antes de la hora, con la ventana nueva aún sin empezar: avisa de inmediato.
        evaluate(
            &mut seen2,
            &[quota("gemini-5h", "Gemini · 5 horas", 90.0, Some(reset), "07:00")],
            |_| true,
            [80, 95],
            now,
        );
        assert_eq!(
            evaluate(&mut seen2, &[q_none], |_| true, [80, 95], now + 60_000),
            vec!["Gemini · 5 horas: cupo renovado"]
        );
    }

    #[test]
    fn new_window_already_over_threshold_reports_threshold_not_renewal() {
        let now = 1_700_000_000_000i64;
        let reset = now + 3_600_000;
        let mut seen = SeenMap::new();
        evaluate(
            &mut seen,
            &[quota("claude-5h", "Claude · 5 horas", 85.0, Some(reset), "07:00")],
            |_| true,
            [80, 95],
            now,
        );

        let after = reset + 3_600_000;
        let next_reset = after + 4 * 3_600_000;
        let q = quota("claude-5h", "Claude · 5 horas", 83.0, Some(next_reset), "12:00");
        assert_eq!(
            evaluate(&mut seen, &[q], |_| true, [80, 95], after),
            vec!["Claude · 5 horas: 83% usado (reinicio 12:00)"]
        );
    }

    #[test]
    fn unwatched_drops_expired_silently_and_missing_quotas_keep_seen() {
        let now = 1_700_000_000_000i64;
        let reset = now + 3_600_000;
        let mut seen = SeenMap::new();
        evaluate(
            &mut seen,
            &[quota("claude-5h", "Claude · 5 horas", 85.0, Some(reset), "07:00")],
            |_| true,
            [80, 95],
            now,
        );

        // Sin muestras (p. ej. error o caché vieja): conserva Seen incluso tras pasar el reset.
        let after = reset + 60_000;
        assert!(evaluate(&mut seen, &[], |_| true, [80, 95], after).is_empty());
        assert!(seen.contains_key("claude-5h"));

        // Con avisos apagados o IA oculta: no avisa nada y descarta en silencio el Seen vencido.
        let q = quota("claude-5h", "Claude · 5 horas", 10.0, Some(after + 3_600_000), "10:00");
        assert!(evaluate(&mut seen, &[q], |_| false, [80, 95], after).is_empty());
        assert!(seen.is_empty());
    }

    #[test]
    fn pace_alerts_once_with_expected_hour_and_survives_jitter_and_reload() {
        let min = 60_000i64;
        // 15:00 UTC
        let t0 = 15 * 60 * min;
        let reset = t0 + 5 * 60 * min; // 20:00
        let mut pace = Pace::default();
        let mut seen = SeenMap::new();

        // 15:00 -> 20 %, 15:20 -> 40 % (1 %/min => 100 % en 60 min = 16:20).
        let q1 = quota_at("claude-5h", "Claude · 5 horas", 20.0, Some(reset), "20:00", t0);
        assert!(evaluate_pace(&mut pace, &mut seen, &[q1], |_| true, t0, utc_hhmm).is_empty());

        let t1 = t0 + 20 * min;
        let q2 = quota_at("claude-5h", "Claude · 5 horas", 40.0, Some(reset), "20:00", t1);
        let lines = evaluate_pace(&mut pace, &mut seen, &[q2], |_| true, t1, utc_hhmm);
        assert_eq!(
            lines,
            vec!["Claude · 5 horas: a este ritmo te quedas sin cupo a las 16:20 (reinicio 20:00)"]
        );

        // Oscilación en reset_at dentro de SAME_WINDOW_MS: no repite.
        let t2 = t1 + 5 * min;
        let q3 = quota_at("claude-5h", "Claude · 5 horas", 45.0, Some(reset + 12_000), "20:00", t2);
        assert!(evaluate_pace(&mut pace, &mut seen, &[q3], |_| true, t2, utc_hhmm).is_empty());

        // evaluate normal conserva la clave "-pace" incluso si los avisos de umbral están apagados.
        let q_eval = quota_at("claude-5h", "Claude · 5 horas", 45.0, Some(reset), "20:00", t2);
        assert!(evaluate(&mut seen, &[q_eval], |_| false, [80, 95], t2).is_empty());
        assert!(seen.contains_key("claude-5h-pace"));

        // Tras round-trip serde de SeenMap tampoco repite en la misma ventana.
        let raw = serde_json::to_string(&seen).unwrap();
        let mut reloaded: SeenMap = serde_json::from_str(&raw).unwrap();
        let t3 = t2 + 5 * min;
        let q4 = quota_at("claude-5h", "Claude · 5 horas", 50.0, Some(reset), "20:00", t3);
        assert!(evaluate_pace(&mut pace, &mut reloaded, &[q4], |_| true, t3, utc_hhmm).is_empty());

        // En la ventana siguiente vuelve a avisar.
        let t_next0 = reset + 10 * min; // 20:10
        let next_reset = t_next0 + 5 * 60 * min; // 01:10
        let qn1 = quota_at("claude-5h", "Claude · 5 horas", 10.0, Some(next_reset), "01:10", t_next0);
        assert!(evaluate_pace(&mut pace, &mut reloaded, &[qn1], |_| true, t_next0, utc_hhmm).is_empty());

        let t_next1 = t_next0 + 20 * min; // 20:30, sube 20 puntos => 1 %/min => +70 min = 21:40
        let qn2 = quota_at("claude-5h", "Claude · 5 horas", 30.0, Some(next_reset), "01:10", t_next1);
        let next_lines = evaluate_pace(&mut pace, &mut reloaded, &[qn2], |_| true, t_next1, utc_hhmm);
        assert_eq!(
            next_lines,
            vec!["Claude · 5 horas: a este ritmo te quedas sin cupo a las 21:40 (reinicio 01:10)"]
        );
    }

    #[test]
    fn pace_silent_when_insufficient_span_rise_or_recent_activity() {
        let min = 60_000i64;
        let t0 = 10 * 60 * min;
        let reset = t0 + 5 * 60 * min;

        // Menos de 20 min de datos.
        let mut pace = Pace::default();
        let mut seen = SeenMap::new();
        let q1 = quota_at("claude-5h", "Claude · 5 horas", 10.0, Some(reset), "15:00", t0);
        let q2 = quota_at("claude-5h", "Claude · 5 horas", 50.0, Some(reset), "15:00", t0 + 19 * min);
        assert!(evaluate_pace(&mut pace, &mut seen, &[q1], |_| true, t0, utc_hhmm).is_empty());
        assert!(evaluate_pace(&mut pace, &mut seen, &[q2], |_| true, t0 + 19 * min, utc_hhmm).is_empty());

        // Menos de 3 puntos de subida en >= 20 min.
        let mut pace = Pace::default();
        let mut seen = SeenMap::new();
        let q1 = quota_at("gemini-5h", "Gemini · 5 horas", 80.0, Some(reset), "15:00", t0);
        let q2 = quota_at("gemini-5h", "Gemini · 5 horas", 82.9, Some(reset), "15:00", t0 + 20 * min);
        assert!(evaluate_pace(&mut pace, &mut seen, &[q1], |_| true, t0, utc_hhmm).is_empty());
        assert!(evaluate_pace(&mut pace, &mut seen, &[q2], |_| true, t0 + 20 * min, utc_hhmm).is_empty());

        // Sin subida en los últimos 15 min (pico inicial y luego parado).
        let mut pace = Pace::default();
        let mut seen = SeenMap::new();
        for (dt, pct) in [(0, 10.0), (5, 45.0), (10, 45.0), (20, 45.0), (25, 45.0)] {
            let t = t0 + dt * min;
            let q = quota_at("claude-5h", "Claude · 5 horas", pct, Some(reset), "15:00", t);
            assert!(evaluate_pace(&mut pace, &mut seen, &[q], |_| true, t, utc_hhmm).is_empty());
        }
    }

    #[test]
    fn pace_silent_at_high_pct_near_reset_unwatched_repeated_and_weekly() {
        let min = 60_000i64;
        let t0 = 10 * 60 * min;
        let reset = t0 + 5 * 60 * min;

        // pct >= 95 no avisa.
        let mut pace = Pace::default();
        let mut seen = SeenMap::new();
        let q1 = quota_at("claude-5h", "Claude · 5 horas", 75.0, Some(reset), "15:00", t0);
        let q2 = quota_at("claude-5h", "Claude · 5 horas", 95.0, Some(reset), "15:00", t0 + 20 * min);
        assert!(evaluate_pace(&mut pace, &mut seen, &[q1], |_| true, t0, utc_hhmm).is_empty());
        assert!(evaluate_pace(&mut pace, &mut seen, &[q2], |_| true, t0 + 20 * min, utc_hhmm).is_empty());

        // Reinicio llega antes que el agotamiento (eta > reset) o dentro de los 10 min tras eta.
        // 10 % -> 20 % en 20 min (0.5 %/min => +160 min => eta = t0 + 180 min).
        for reset_at in [t0 + 170 * min, t0 + 190 * min] {
            let mut pace = Pace::default();
            let mut seen = SeenMap::new();
            let q1 = quota_at("claude-5h", "Claude · 5 horas", 10.0, Some(reset_at), "13:00", t0);
            let q2 = quota_at("claude-5h", "Claude · 5 horas", 20.0, Some(reset_at), "13:00", t0 + 20 * min);
            assert!(evaluate_pace(&mut pace, &mut seen, &[q1], |_| true, t0, utc_hhmm).is_empty());
            assert!(evaluate_pace(&mut pace, &mut seen, &[q2], |_| true, t0 + 20 * min, utc_hhmm).is_empty());
        }

        // No vigilado: no avisa, aunque guarda muestras en memoria.
        let mut pace = Pace::default();
        let mut seen = SeenMap::new();
        let q1 = quota_at("claude-5h", "Claude · 5 horas", 10.0, Some(reset), "15:00", t0);
        let q2 = quota_at("claude-5h", "Claude · 5 horas", 40.0, Some(reset), "15:00", t0 + 20 * min);
        assert!(evaluate_pace(&mut pace, &mut seen, &[q1], |_| false, t0, utc_hhmm).is_empty());
        assert!(evaluate_pace(&mut pace, &mut seen, &[q2], |_| false, t0 + 20 * min, utc_hhmm).is_empty());
        assert!(seen.is_empty());

        // Muestras repetidas con el mismo sampled_at no cuentan como nuevas.
        let mut pace = Pace::default();
        let mut seen = SeenMap::new();
        let q1 = quota_at("claude-5h", "Claude · 5 horas", 10.0, Some(reset), "15:00", t0);
        let q_dup = quota_at("claude-5h", "Claude · 5 horas", 40.0, Some(reset), "15:00", t0);
        assert!(evaluate_pace(&mut pace, &mut seen, &[q1], |_| true, t0, utc_hhmm).is_empty());
        assert!(evaluate_pace(&mut pace, &mut seen, &[q_dup], |_| true, t0 + 25 * min, utc_hhmm).is_empty());

        // Semanales siempre se ignoran.
        let mut pace = Pace::default();
        let mut seen = SeenMap::new();
        let w1 = quota_at("claude-sem", "Claude · Semana", 10.0, Some(reset), "15:00", t0);
        let w2 = quota_at("claude-sem", "Claude · Semana", 40.0, Some(reset), "15:00", t0 + 20 * min);
        let g1 = quota_at("gemini-sem", "Gemini · Semana", 10.0, Some(reset), "15:00", t0);
        let g2 = quota_at("gemini-sem", "Gemini · Semana", 40.0, Some(reset), "15:00", t0 + 20 * min);
        assert!(evaluate_pace(&mut pace, &mut seen, &[w1, g1], |_| true, t0, utc_hhmm).is_empty());
        assert!(evaluate_pace(&mut pace, &mut seen, &[w2, g2], |_| true, t0 + 20 * min, utc_hhmm).is_empty());
        assert!(seen.is_empty());
    }
}
