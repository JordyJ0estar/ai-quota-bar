// Comprobación diaria y silenciosa de una versión nueva contra api.github.com.
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::Paths;
use crate::plan::{self, HttpErr};
use crate::util::{now_ms, write_atomic};

pub const RELEASES_URL: &str = "https://github.com/JordyJ0estar/ai-quota-bar/releases/latest";
const HOST: &str = "api.github.com";
const PATH: &str = "/repos/JordyJ0estar/ai-quota-bar/releases/latest";
const EVERY_MS: i64 = 24 * 3_600_000;
const RETRY_MS: i64 = 3_600_000;
const CURRENT: &str = env!("CARGO_PKG_VERSION");

static ENABLED: AtomicBool = AtomicBool::new(false);
static NEWER: AtomicBool = AtomicBool::new(false);

fn parse(v: &str) -> Option<(u32, u32, u32)> {
    let s = v.strip_prefix('v').unwrap_or(v);
    let mut parts = s.split('.');
    let part = |p: &str| -> Option<u32> {
        if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        p.parse().ok()
    };
    let major = part(parts.next()?)?;
    let minor = part(parts.next()?)?;
    let patch = part(parts.next()?)?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

fn is_newer(latest: &str, current: &str) -> bool {
    match (parse(latest), parse(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

fn is_due(now: i64, at: i64, retry_at: i64) -> bool {
    now >= retry_at && (now.saturating_sub(at) >= EVERY_MS || at > now)
}

pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Release);
}

pub fn available() -> bool {
    ENABLED.load(Ordering::Acquire) && NEWER.load(Ordering::Acquire)
}

#[derive(Default, Serialize, Deserialize)]
struct VersionCache {
    #[serde(default)]
    at: i64,
    #[serde(default)]
    latest: String,
}

pub struct Checker {
    file: PathBuf,
    at: i64,
    retry_at: i64,
    latest: String,
    loaded: bool,
}

impl Checker {
    pub fn new(paths: &Paths) -> Self {
        Self {
            file: paths.file("version-check.json"),
            at: 0,
            retry_at: 0,
            latest: String::new(),
            loaded: false,
        }
    }

    /// Comprueba si hay una versión nueva como máximo una vez al día, siempre en silencio.
    /// Devuelve verdadero si cambió la disponibilidad de una versión nueva durante la llamada.
    pub fn run(&mut self) -> bool {
        if !ENABLED.load(Ordering::Acquire) {
            return false;
        }
        let prev = NEWER.load(Ordering::Acquire);
        if !self.loaded {
            self.load();
            self.loaded = true;
            NEWER.store(is_newer(&self.latest, CURRENT), Ordering::Release);
        }
        let now = now_ms();
        if is_due(now, self.at, self.retry_at) {
            match plan::winhttp_get(HOST, PATH, "", now) {
                Err(HttpErr::Network) => {
                    // Sin contacto con GitHub: reintenta más tarde solo en memoria.
                    self.retry_at = now.saturating_add(RETRY_MS);
                }
                res => {
                    self.at = now;
                    self.retry_at = 0;
                    if let Ok(bytes) = res {
                        if let Ok(v) = serde_json::from_slice::<Value>(&bytes) {
                            if let Some(tag) = v.get("tag_name").and_then(|t| t.as_str()) {
                                if parse(tag).is_some() {
                                    self.latest = tag.to_string();
                                    NEWER.store(is_newer(&self.latest, CURRENT), Ordering::Release);
                                }
                            }
                        }
                    }
                    self.save();
                }
            }
        }
        NEWER.load(Ordering::Acquire) != prev
    }

    fn load(&mut self) {
        let text = match fs::read_to_string(&self.file) {
            Ok(t) => t,
            Err(_) => return,
        };
        let c: VersionCache = match serde_json::from_str(&text) {
            Ok(v) => v,
            Err(_) => return,
        };
        self.at = c.at;
        self.latest = c.latest;
    }

    fn save(&self) {
        if crate::is_revoked() {
            return;
        }
        let cache = VersionCache {
            at: self.at,
            latest: self.latest.clone(),
        };
        if let Ok(bytes) = serde_json::to_vec(&cache) {
            let _ = write_atomic(&self.file, &bytes);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_is_newer_cases() {
        assert_eq!(parse("v0.2.0"), Some((0, 2, 0)));
        assert_eq!(parse("0.1.1"), Some((0, 1, 1)));
        assert_eq!(parse("0.10.0"), Some((0, 10, 0)));
        for bad in ["v0.2", "v0.2.0-beta", "", "abc", "vv0.2.0", "V0.2.0", "0.2.0.1", "0.+2.0"] {
            assert_eq!(parse(bad), None, "no debe aceptar {:?}", bad);
            assert!(!is_newer(bad, "0.1.1"));
            assert!(!is_newer(bad, "0.0.0"));
        }

        assert!(is_newer("v0.2.0", "0.1.1"));
        assert!(!is_newer("0.1.1", "0.1.1"));
        assert!(!is_newer("v0.1.1", "0.1.1"));
        assert!(!is_newer("0.1.0", "0.1.1"));
        assert!(!is_newer("v0.0.9", "0.1.1"));
        assert!(is_newer("0.10.0", "0.9.9"));
        assert!(!is_newer("0.2.0", "invalida"));
    }

    #[test]
    fn is_due_respects_day_retry_and_clock_rollback() {
        let now = 1_700_000_000_000i64;
        // Primera vez (sin registro previo)
        assert!(is_due(now, 0, 0));
        // Menos de 24 h desde la última respuesta
        assert!(!is_due(now, now - EVERY_MS + 1, 0));
        // Al cumplir 24 h o más
        assert!(is_due(now, now - EVERY_MS, 0));
        assert!(is_due(now, now - EVERY_MS - 10_000, 0));
        // Reloj atrasado (at en el futuro)
        assert!(is_due(now, now + 60_000, 0));
        // En espera tras error de red
        assert!(!is_due(now, 0, now + 1));
        assert!(!is_due(now, now + 60_000, now + RETRY_MS));
        // Al cumplirse retry_at
        assert!(is_due(now, 0, now));
        assert!(is_due(now, now - EVERY_MS, now));
    }
}
