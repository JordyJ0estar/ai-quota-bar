// Límites reales del plan de Claude vía WinHTTP contra api.anthropic.com (puerto de Plan en TokensWidget.cs).
use std::ffi::{c_void, OsStr};
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use windows_sys::Win32::Networking::WinHttp::{
    WinHttpAddRequestHeaders, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest, WinHttpSetOption, WinHttpSetTimeouts, INTERNET_DEFAULT_HTTPS_PORT,
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ADDREQ_FLAG_ADD, WINHTTP_FLAG_SECURE,
    WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_NEVER, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_RETRY_AFTER, WINHTTP_QUERY_STATUS_CODE,
};

use crate::config::Paths;
use crate::util::{now_ms, parse_http_date_ms, wide_str, write_atomic};

const EVERY_MS: i64 = 3 * 60_000;
const DAY_MS: i64 = 24 * 3_600_000;
const MAX_WAIT_MS: i64 = 30 * 60_000;
const MIN_RATE_WAIT_MS: i64 = 4 * 60_000;
const FRESH_COOLDOWN_MS: i64 = 30_000;
const HTTP_TIMEOUT_MS: i32 = 8_000;
const MAX_BODY_BYTES: usize = 1024 * 1024;
const API_HOST: &str = "api.anthropic.com";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PlanWindow {
    pub utilization: Option<f64>,
    pub resets_at: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PlanUsage {
    pub five_hour: Option<PlanWindow>,
    pub seven_day: Option<PlanWindow>,
}

#[derive(Default, Serialize, Deserialize)]
struct PlanCache {
    #[serde(default)]
    at: i64,
    #[serde(default)]
    usage: Option<PlanUsage>,
    #[serde(default)]
    email: Option<String>,
    #[serde(default, rename = "emailAt")]
    email_at: i64,
    #[serde(default, rename = "nextAt")]
    next_at: i64,
    #[serde(default)]
    wait: i64,
    #[serde(default)]
    error: Option<String>,
}

pub struct Plan {
    cache_file: PathBuf,
    claude_dir: PathBuf,
    fetched_at: i64,
    email_at: i64,
    next_at: i64,
    wait: i64,
    last_try: i64,
    usage: Option<PlanUsage>,
    email: Option<String>,
    error: Option<String>,
    loaded: bool,
}

enum HttpErr {
    RateLimited(i64),
    Network,
    Message(String),
}

impl Plan {
    pub fn new(paths: &Paths) -> Self {
        Self {
            cache_file: paths.file("plan-cache.json"),
            claude_dir: paths.claude_dir.clone(),
            fetched_at: 0,
            email_at: 0,
            next_at: 0,
            wait: 0,
            last_try: 0,
            usage: None,
            email: None,
            error: None,
            loaded: false,
        }
    }

    pub fn usage(&self) -> Option<&PlanUsage> {
        self.usage.as_ref()
    }

    pub fn email(&self) -> Option<&str> {
        self.email.as_deref()
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn age_minutes(&self, now: i64) -> i64 {
        if self.fetched_at == 0 {
            0
        } else {
            (now - self.fetched_at).max(0) / 60_000
        }
    }

    pub fn forget(&mut self) {
        self.fetched_at = 0;
        self.email_at = 0;
        self.next_at = 0;
        self.wait = 0;
        self.last_try = 0;
        self.usage = None;
        self.email = None;
        self.error = None;
        self.loaded = true;
    }

    /// Carga la caché en disco sin consultar la red.
    pub fn load_cached(&mut self, account: bool) {
        if !self.loaded {
            self.load();
            self.loaded = true;
        }
        if !account && (self.email.is_some() || self.email_at != 0) {
            // Sin permiso de cuenta el correo se borra de memoria y de la caché.
            self.email = None;
            self.email_at = 0;
            self.save();
        }
    }

    /// Uso cada 3 min, perfil una vez al día (solo con permiso de cuenta); ante 429 espera Retry-After o duplica desde 4 hasta 30 min.
    pub fn fetch(&mut self, fresh: bool, account: bool) {
        let now = now_ms();
        self.load_cached(account);
        // "Actualizar" adelanta la consulta normal, pero nunca salta una espera pedida por la API.
        if now < self.next_at && !(fresh && self.wait == 0 && now - self.last_try > FRESH_COOLDOWN_MS)
        {
            return;
        }
        self.last_try = now;

        // El token solo vive en esta variable local; nunca se guarda en caché ni en mensajes de error.
        let token = match read_token(&self.claude_dir, now) {
            Ok(t) => t,
            Err(msg) => {
                self.wait = 0;
                self.error = Some(msg);
                self.next_at = now + EVERY_MS;
                self.save();
                return;
            }
        };

        let result = (|| -> Result<(), HttpErr> {
            let usage_bytes = winhttp_get("/api/oauth/usage", &token, now)?;
            let parsed: PlanUsage =
                serde_json::from_slice(&usage_bytes).map_err(|_| HttpErr::Network)?;
            self.usage = Some(parsed);
            self.fetched_at = now;

            if account && (self.email.is_none() || now - self.email_at > DAY_MS) {
                match winhttp_get("/api/oauth/profile", &token, now) {
                    Ok(profile_bytes) => {
                        if let Ok(v) = serde_json::from_slice::<Value>(&profile_bytes) {
                            self.email = v
                                .get("account")
                                .and_then(|a| a.get("email_address"))
                                .and_then(|e| e.as_str())
                                .map(|s| s.to_string());
                            self.email_at = now;
                        }
                    }
                    Err(HttpErr::RateLimited(_)) => {
                        // El perfil puede esperar a la próxima vuelta.
                    }
                    Err(e) => return Err(e),
                }
            }
            Ok(())
        })();

        match result {
            Ok(()) => {
                self.error = None;
                self.wait = 0;
                self.next_at = now + EVERY_MS;
            }
            Err(HttpErr::RateLimited(retry_ms)) => {
                self.wait = if retry_ms > 0 {
                    MAX_WAIT_MS.min(retry_ms)
                } else {
                    MAX_WAIT_MS.min(MIN_RATE_WAIT_MS.max(self.wait.saturating_mul(2)))
                };
                let mins = (self.wait as f64 / 60_000.0).ceil() as i64;
                self.error = Some(format!(
                    "límite de consultas de Anthropic, reintento en {} min",
                    mins
                ));
                self.next_at = now + EVERY_MS.max(self.wait);
            }
            Err(HttpErr::Network) => {
                self.wait = 0;
                self.error = Some("no se pudo contactar api.anthropic.com".to_string());
                self.next_at = now + EVERY_MS;
            }
            Err(HttpErr::Message(msg)) => {
                self.wait = 0;
                self.error = Some(msg);
                self.next_at = now + EVERY_MS;
            }
        }
        self.save();
    }

    fn load(&mut self) {
        let text = match fs::read_to_string(&self.cache_file) {
            Ok(t) => t,
            Err(_) => return,
        };
        let c: PlanCache = match serde_json::from_str(&text) {
            Ok(v) => v,
            Err(_) => return,
        };
        self.fetched_at = c.at;
        self.usage = c.usage;
        self.email = c.email;
        self.email_at = c.email_at;
        self.next_at = c.next_at;
        self.wait = c.wait;
        self.error = c.error;
    }

    fn save(&self) {
        // Tras revocar, la consulta en vuelo no debe recrear la caché borrada.
        if crate::is_revoked() {
            return;
        }
        let cache = PlanCache {
            at: self.fetched_at,
            usage: self.usage.clone(),
            email: self.email.clone(),
            email_at: self.email_at,
            next_at: self.next_at,
            wait: self.wait,
            error: self.error.clone(),
        };
        if let Ok(bytes) = serde_json::to_vec(&cache) {
            let _ = write_atomic(&self.cache_file, &bytes);
        }
    }
}

fn read_token(claude_dir: &Path, now: i64) -> Result<String, String> {
    if let Ok(tok) = std::env::var("CLAUDE_CODE_OAUTH_TOKEN") {
        return Ok(tok);
    }
    let cred_path = claude_dir.join(".credentials.json");
    let text = fs::read_to_string(&cred_path)
        .map_err(|_| "no hay sesión de Claude Code en este equipo".to_string())?;
    let v: Value = serde_json::from_str(&text)
        .map_err(|_| "no hay sesión de Claude Code en este equipo".to_string())?;
    let oauth = v.get("claudeAiOauth");
    if let Some(exp) = oauth.and_then(|o| o.get("expiresAt")).and_then(|e| e.as_i64()) {
        if exp < now {
            return Err(
                "la sesión de Claude Code venció: abre `claude` en una terminal".to_string(),
            );
        }
    }
    oauth
        .and_then(|o| o.get("accessToken"))
        .and_then(|t| t.as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| "no hay sesión de Claude Code en este equipo".to_string())
}

struct HInternet(*mut c_void);
impl Drop for HInternet {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                WinHttpCloseHandle(self.0);
            }
        }
    }
}

/// GET HTTPS con validación de certificados por defecto, exclusivamente contra api.anthropic.com.
fn winhttp_get(path: &str, token: &str, now: i64) -> Result<Vec<u8>, HttpErr> {
    let agent = wide_str(OsStr::new("AIQuotaBar/1.0"));
    let session = HInternet(unsafe {
        WinHttpOpen(
            agent.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            std::ptr::null(),
            std::ptr::null(),
            0,
        )
    });
    if session.0.is_null() {
        return Err(HttpErr::Network);
    }
    unsafe {
        WinHttpSetTimeouts(
            session.0,
            HTTP_TIMEOUT_MS,
            HTTP_TIMEOUT_MS,
            HTTP_TIMEOUT_MS,
            HTTP_TIMEOUT_MS,
        );
    }

    let host = wide_str(OsStr::new(API_HOST));
    let conn = HInternet(unsafe {
        WinHttpConnect(session.0, host.as_ptr(), INTERNET_DEFAULT_HTTPS_PORT, 0)
    });
    if conn.0.is_null() {
        return Err(HttpErr::Network);
    }

    let verb = wide_str(OsStr::new("GET"));
    let path_w = wide_str(OsStr::new(path));
    let req = HInternet(unsafe {
        WinHttpOpenRequest(
            conn.0,
            verb.as_ptr(),
            path_w.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        )
    });
    if req.0.is_null() {
        return Err(HttpErr::Network);
    }

    // Sin redirecciones: WinHTTP reenviaría la cabecera con el token al host de destino.
    let never = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
    let ok = unsafe {
        WinHttpSetOption(
            req.0,
            WINHTTP_OPTION_REDIRECT_POLICY,
            &never as *const u32 as *const c_void,
            std::mem::size_of::<u32>() as u32,
        )
    };
    if ok == 0 {
        return Err(HttpErr::Network);
    }

    let headers = format!(
        "Authorization: Bearer {}\r\nanthropic-beta: oauth-2025-04-20\r\n",
        token
    );
    let headers_w = wide_str(OsStr::new(&headers));
    let ok = unsafe {
        WinHttpAddRequestHeaders(
            req.0,
            headers_w.as_ptr(),
            (headers_w.len().saturating_sub(1)) as u32,
            WINHTTP_ADDREQ_FLAG_ADD,
        )
    };
    if ok == 0 {
        return Err(HttpErr::Network);
    }

    let ok = unsafe {
        WinHttpSendRequest(
            req.0,
            std::ptr::null(),
            0,
            std::ptr::null(),
            0,
            0,
            0,
        )
    };
    if ok == 0 {
        return Err(HttpErr::Network);
    }
    let ok = unsafe { WinHttpReceiveResponse(req.0, std::ptr::null_mut()) };
    if ok == 0 {
        return Err(HttpErr::Network);
    }

    let mut status: u32 = 0;
    let mut status_len: u32 = std::mem::size_of::<u32>() as u32;
    let ok = unsafe {
        WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            std::ptr::null(),
            &mut status as *mut u32 as *mut c_void,
            &mut status_len,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(HttpErr::Network);
    }

    if status == 429 {
        let retry_ms = query_retry_after_ms(req.0, now).unwrap_or(0);
        return Err(HttpErr::RateLimited(retry_ms));
    }
    if status == 401 {
        return Err(HttpErr::Message(
            "la sesión de Claude Code venció: abre `claude` en una terminal".to_string(),
        ));
    }
    if !(200..300).contains(&status) {
        return Err(HttpErr::Message(format!(
            "api.anthropic.com respondió {}",
            status
        )));
    }

    let mut body = Vec::new();
    loop {
        let mut avail: u32 = 0;
        if unsafe { WinHttpQueryDataAvailable(req.0, &mut avail) } == 0 {
            return Err(HttpErr::Network);
        }
        if avail == 0 {
            break;
        }
        let to_read = (avail as usize).min(64 * 1024);
        if body.len().saturating_add(to_read) > MAX_BODY_BYTES {
            return Err(HttpErr::Network);
        }
        let start = body.len();
        body.resize(start + to_read, 0);
        let mut got: u32 = 0;
        let ok = unsafe {
            WinHttpReadData(
                req.0,
                body[start..].as_mut_ptr() as *mut c_void,
                to_read as u32,
                &mut got,
            )
        };
        if ok == 0 {
            return Err(HttpErr::Network);
        }
        body.truncate(start + got as usize);
        if got == 0 {
            break;
        }
    }
    Ok(body)
}

fn query_retry_after_ms(req: *mut c_void, now: i64) -> Option<i64> {
    let mut buf = [0u16; 128];
    let mut bytes_len: u32 = (buf.len() * 2) as u32;
    let ok = unsafe {
        WinHttpQueryHeaders(
            req,
            WINHTTP_QUERY_RETRY_AFTER,
            std::ptr::null(),
            buf.as_mut_ptr() as *mut c_void,
            &mut bytes_len,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 || bytes_len == 0 {
        return None;
    }
    let words = (bytes_len as usize / 2).min(buf.len());
    let text = String::from_utf16_lossy(&buf[..words]);
    let trimmed = text.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    if let Ok(secs) = trimmed.parse::<i64>() {
        return Some(secs.saturating_mul(1000).max(0));
    }
    parse_http_date_ms(trimmed).map(|t| (t - now).max(0))
}
