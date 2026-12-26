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

/// Evalúa las muestras recientes contra lo ya notificado y devuelve las líneas nuevas a mostrar.
pub fn evaluate(
    seen: &mut SeenMap,
    quotas: &[Quota],
    watched: impl Fn(&str) -> bool,
    levels: [u8; 2],
    now: i64,
) -> Vec<String> {
    // Una IA oculta o con avisos apagados olvida ventanas ya vencidas en silencio.
    seen.retain(|id, s| now < s.reset || watched(id));

    let mut lines = Vec::new();
    for q in quotas {
        if !watched(q.id) {
            continue;
        }
        let mut renewed = false;
        if let Some(&s) = seen.get(q.id) {
            let ended = match q.reset_at {
                Some(r) if r.abs_diff(s.reset) < SAME_WINDOW_MS as u64 => false,
                Some(_) => now >= s.reset || q.pct < s.level as f64,
                None => now >= s.reset,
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
        }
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
        assert!(evaluate(&mut seen2, &[q_none], |_| true, [80, 95], after + 60_000).is_empty());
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
}
