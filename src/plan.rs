// Límites reales del plan de Claude vía WinHTTP contra api.anthropic.com (puerto de Plan en TokensWidget.cs).
use std::ffi::{c_void, OsStr};
use std::fs;
use std::io;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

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
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
const RENEW_TIMEOUT: Duration = Duration::from_secs(60);
const STRIP_ENV: [&str; 4] = [
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_BASE_URL",
    "CLAUDECODE",
];

/// Estado de sesión de Claude que habilita una acción manual del usuario.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NeedsSession {
    Renew,
    Login,
}

impl NeedsSession {
    pub fn message(self) -> &'static str {
        match self {
            Self::Renew => "la sesión de Claude venció",
            Self::Login => "no hay sesión de Claude en este equipo",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Renew => "Reactivar",
            Self::Login => "Iniciar sesión",
        }
    }

    pub fn menu_label(self) -> &'static str {
        match self {
            Self::Renew => "Reactivar sesión de Claude",
            Self::Login => "Iniciar sesión en Claude",
        }
    }

    pub fn tooltip(self) -> &'static str {
        match self {
            Self::Renew => "Envía un mensaje mínimo con Claude Code para renovar la sesión. Gasta muy poco cupo y puede iniciar la ventana de 5 horas.",
            Self::Login => "Abre el inicio de sesión de Claude Code",
        }
    }
}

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
    #[serde(default)]
    needs_session: Option<NeedsSession>,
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
    needs_session: Option<NeedsSession>,
    loaded: bool,
}

enum HttpErr {
    RateLimited(i64),
    Unauthorized,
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
            needs_session: None,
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

    pub fn needs_session(&self) -> Option<NeedsSession> {
        self.needs_session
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
        self.needs_session = None;
        self.loaded = true;
    }

    /// Marca que Claude Code no está instalado sin ofrecer reactivación.
    pub fn set_not_installed(&mut self) {
        let now = now_ms();
        self.wait = 0;
        self.error = Some("Claude Code no está instalado".to_string());
        self.needs_session = None;
        self.next_at = now + EVERY_MS;
        self.save();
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
        self.fetch_inner(fresh, false, account);
    }

    /// Consulta inmediata tras reactivar: salta el intervalo y los 30 s, pero respeta un 429 activo.
    pub fn fetch_now(&mut self, account: bool) {
        self.fetch_inner(true, true, account);
    }

    fn can_fetch(&self, now: i64, fresh: bool, force: bool) -> bool {
        // Nunca se salta una espera pedida por la API (429).
        if now < self.next_at {
            if self.wait != 0 {
                return false;
            }
            if !force && !(fresh && now - self.last_try > FRESH_COOLDOWN_MS) {
                return false;
            }
        }
        true
    }

    fn fetch_inner(&mut self, fresh: bool, force: bool, account: bool) {
        let now = now_ms();
        self.load_cached(account);
        if !self.can_fetch(now, fresh, force) {
            return;
        }
        self.last_try = now;

        // El token solo vive en esta variable local; nunca se guarda en caché ni en mensajes de error.
        let token = match read_token(&self.claude_dir, now) {
            Ok(t) => t,
            Err(need) => {
                self.apply_session_err(need, now);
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

        self.apply_http_result(result, now);
        self.save();
    }

    fn apply_session_err(&mut self, need: NeedsSession, now: i64) {
        self.wait = 0;
        self.error = Some(need.message().to_string());
        self.needs_session = Some(need);
        self.next_at = now + EVERY_MS;
    }

    fn apply_http_result(&mut self, result: Result<(), HttpErr>, now: i64) {
        match result {
            Ok(()) => {
                self.error = None;
                self.needs_session = None;
                self.wait = 0;
                self.next_at = now + EVERY_MS;
            }
            Err(HttpErr::Unauthorized) => {
                self.apply_session_err(NeedsSession::Renew, now);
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
                self.needs_session = None;
                self.next_at = now + EVERY_MS.max(self.wait);
            }
            Err(HttpErr::Network) => {
                self.wait = 0;
                self.error = Some("no se pudo contactar api.anthropic.com".to_string());
                self.needs_session = None;
                self.next_at = now + EVERY_MS;
            }
            Err(HttpErr::Message(msg)) => {
                self.wait = 0;
                self.error = Some(msg);
                self.needs_session = None;
                self.next_at = now + EVERY_MS;
            }
        }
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
        self.needs_session = if self.error.is_some() {
            c.needs_session
        } else {
            None
        };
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
            needs_session: self.needs_session,
        };
        if let Ok(bytes) = serde_json::to_vec(&cache) {
            let _ = write_atomic(&self.cache_file, &bytes);
        }
    }
}

fn read_token(claude_dir: &Path, now: i64) -> Result<String, NeedsSession> {
    if let Ok(tok) = std::env::var("CLAUDE_CODE_OAUTH_TOKEN") {
        if !tok.is_empty() {
            return Ok(tok);
        }
    }
    read_token_file(claude_dir, now)
}

fn read_token_file(claude_dir: &Path, now: i64) -> Result<String, NeedsSession> {
    let cred_path = claude_dir.join(".credentials.json");
    let text = fs::read_to_string(&cred_path).map_err(|_| NeedsSession::Login)?;
    let v: Value = serde_json::from_str(&text).map_err(|_| NeedsSession::Login)?;
    let oauth = v.get("claudeAiOauth");
    if let Some(exp) = oauth.and_then(|o| o.get("expiresAt")).and_then(|e| e.as_i64()) {
        if exp < now {
            return Err(NeedsSession::Renew);
        }
    }
    oauth
        .and_then(|o| o.get("accessToken"))
        .and_then(|t| t.as_str())
        .map(|s| s.to_string())
        .ok_or(NeedsSession::Login)
}

/// Busca el ejecutable de Claude Code en PATH (.exe antes que .cmd) y en rutas habituales de Windows.
pub fn find_claude() -> Option<PathBuf> {
    let path = std::env::var_os("PATH");
    let profile = std::env::var_os("USERPROFILE");
    let local = std::env::var_os("LOCALAPPDATA");
    let appdata = std::env::var_os("APPDATA");
    find_claude_in(
        path.as_deref(),
        profile.as_deref(),
        local.as_deref(),
        appdata.as_deref(),
    )
}

fn find_claude_in(
    path_env: Option<&OsStr>,
    user_profile: Option<&OsStr>,
    local_appdata: Option<&OsStr>,
    appdata: Option<&OsStr>,
) -> Option<PathBuf> {
    if let Some(paths) = path_env {
        // Primero claude.exe y luego claude.cmd para preferir el binario nativo sobre el script de npm.
        for name in ["claude.exe", "claude.cmd"] {
            for dir in std::env::split_paths(paths) {
                if dir.as_os_str().is_empty() {
                    continue;
                }
                let cand = dir.join(name);
                if cand.is_file() {
                    return Some(cand);
                }
            }
        }
    }
    if let Some(p) = user_profile.filter(|v| !v.is_empty()) {
        let cand = PathBuf::from(p).join(".local").join("bin").join("claude.exe");
        if cand.is_file() {
            return Some(cand);
        }
    }
    if let Some(p) = local_appdata.filter(|v| !v.is_empty()) {
        let cand = PathBuf::from(p)
            .join("Microsoft")
            .join("WinGet")
            .join("Links")
            .join("claude.exe");
        if cand.is_file() {
            return Some(cand);
        }
    }
    if let Some(p) = appdata.filter(|v| !v.is_empty()) {
        let cand = PathBuf::from(p).join("npm").join("claude.cmd");
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

fn claude_cmd(exe: &Path) -> Command {
    let mut cmd = Command::new(exe);
    cmd.current_dir(std::env::temp_dir());
    // Sin estas variables para no cobrar a la API en lugar de renovar la sesión del plan.
    for var in STRIP_ENV {
        cmd.env_remove(var);
    }
    cmd
}

/// Envía un mensaje mínimo oculto con Claude Code para renovar el token; corta al vencer 60 s o si `cancel` se activa.
pub fn run_renew(exe: &Path, cancel: impl Fn() -> bool) -> Result<(), io::ErrorKind> {
    let mut child = claude_cmd(exe)
        .args([
            "-p",
            "ok",
            "--model",
            "haiku",
            "--safe-mode",
            "--tools",
            "",
            "--system-prompt",
            "Reply with: ok",
            "--no-session-persistence",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| e.kind())?;

    let deadline = Instant::now() + RENEW_TIMEOUT;
    loop {
        if cancel() || Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(());
        }
        match child.try_wait() {
            Ok(Some(_)) => return Ok(()),
            Ok(None) => thread::sleep(Duration::from_millis(50)),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e.kind());
            }
        }
    }
}

/// Abre una consola visible para `claude auth login` sin esperar a que termine.
pub fn spawn_login(exe: &Path) -> Result<(), io::ErrorKind> {
    claude_cmd(exe)
        .args(["auth", "login"])
        .creation_flags(CREATE_NEW_CONSOLE)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.kind())
}

/// Solo metadatos para detectar cambios en `.credentials.json`; el token solo se lee en `read_token`.
pub fn credentials_mtime(claude_dir: &Path) -> Option<SystemTime> {
    fs::metadata(claude_dir.join(".credentials.json"))
        .ok()
        .and_then(|m| m.modified().ok())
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
        return Err(HttpErr::Unauthorized);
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

    struct TempDir(PathBuf);
    impl TempDir {
        fn new(tag: &str) -> Self {
            let p = std::env::temp_dir().join(format!("aqb-plan-{}-{}", tag, std::process::id()));
            let _ = fs::remove_dir_all(&p);
            fs::create_dir_all(&p).unwrap();
            Self(p)
        }
        fn paths(&self) -> Paths {
            Paths {
                conf: self.0.join("conf"),
                legacy_csharp_conf: self.0.join("legacy-cs"),
                legacy_main_conf: self.0.join("legacy-main"),
                claude_dir: self.0.join("claude"),
                claude_json: self.0.join(".claude.json"),
                gemini_root: self.0.join("gemini"),
                gemini_dirs: Vec::new(),
            }
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn session_state_from_expired_missing_and_401() {
        let dir = TempDir::new("session");
        let paths = dir.paths();
        fs::create_dir_all(&paths.claude_dir).unwrap();
        let now = 2_000_000_000_000i64;

        // Sin .credentials.json -> Login
        assert_eq!(read_token_file(&paths.claude_dir, now), Err(NeedsSession::Login));
        let mut plan = Plan::new(&paths);
        plan.apply_session_err(NeedsSession::Login, now);
        assert_eq!(plan.needs_session(), Some(NeedsSession::Login));
        assert_eq!(plan.error(), Some("no hay sesión de Claude en este equipo"));

        // Con expiresAt en el pasado -> Renew
        let cred = paths.claude_dir.join(".credentials.json");
        fs::write(
            &cred,
            r#"{"claudeAiOauth":{"accessToken":"tok-prueba","expiresAt":1000000000000}}"#,
        )
        .unwrap();
        assert_eq!(read_token_file(&paths.claude_dir, now), Err(NeedsSession::Renew));
        plan.apply_session_err(NeedsSession::Renew, now);
        assert_eq!(plan.needs_session(), Some(NeedsSession::Renew));
        assert_eq!(plan.error(), Some("la sesión de Claude venció"));

        // Token vigente -> Ok
        fs::write(
            &cred,
            r#"{"claudeAiOauth":{"accessToken":"tok-prueba","expiresAt":3000000000000}}"#,
        )
        .unwrap();
        assert_eq!(
            read_token_file(&paths.claude_dir, now),
            Ok("tok-prueba".to_string())
        );

        // HTTP 401 -> Renew
        plan.apply_http_result(Ok(()), now);
        assert_eq!(plan.needs_session(), None);
        assert_eq!(plan.error(), None);
        plan.apply_http_result(Err(HttpErr::Unauthorized), now);
        assert_eq!(plan.needs_session(), Some(NeedsSession::Renew));
        assert_eq!(plan.error(), Some("la sesión de Claude venció"));

        // Tras reactivar salta el intervalo y los 30 s, pero respeta un 429 activo.
        plan.last_try = now;
        assert!(!plan.can_fetch(now + 5_000, false, false));
        assert!(!plan.can_fetch(now + 5_000, true, false));
        assert!(plan.can_fetch(now + 5_000, true, true));

        plan.apply_http_result(Err(HttpErr::RateLimited(600_000)), now);
        assert_eq!(plan.needs_session(), None);
        assert!(!plan.can_fetch(now + 5_000, true, true));
    }

    #[test]
    fn cache_without_needs_session_field_loads() {
        let dir = TempDir::new("cache");
        let paths = dir.paths();
        fs::create_dir_all(&paths.conf).unwrap();
        let old_json = r#"{
            "at": 1700000000000,
            "usage": {"five_hour": {"utilization": 42.0, "resets_at": "2026-12-25T10:00:00Z"}},
            "email": "u@ejemplo.com",
            "emailAt": 1700000000000,
            "nextAt": 1700000180000,
            "wait": 0,
            "error": "error viejo"
        }"#;
        fs::write(paths.file("plan-cache.json"), old_json).unwrap();

        let mut plan = Plan::new(&paths);
        plan.load_cached(true);
        assert_eq!(plan.email(), Some("u@ejemplo.com"));
        assert_eq!(plan.error(), Some("error viejo"));
        assert_eq!(plan.needs_session(), None);
        assert_eq!(
            plan.usage()
                .and_then(|u| u.five_hour.as_ref())
                .and_then(|w| w.utilization),
            Some(42.0)
        );

        // Serializar con needs_session recarga el enum y nunca escribe tokens.
        plan.apply_session_err(NeedsSession::Renew, 1_700_000_000_000);
        let cache = PlanCache {
            at: plan.fetched_at,
            usage: plan.usage.clone(),
            email: plan.email.clone(),
            email_at: plan.email_at,
            next_at: plan.next_at,
            wait: plan.wait,
            error: plan.error.clone(),
            needs_session: plan.needs_session,
        };
        let saved = serde_json::to_string(&cache).unwrap();
        assert!(!saved.contains("accessToken"));
        fs::write(paths.file("plan-cache.json"), &saved).unwrap();
        let mut plan2 = Plan::new(&paths);
        plan2.load_cached(true);
        assert_eq!(plan2.needs_session(), Some(NeedsSession::Renew));
    }

    #[test]
    fn find_claude_in_fake_path_and_fallbacks() {
        let dir = TempDir::new("find-claude");
        let path_dir = dir.0.join("bin");
        fs::create_dir_all(&path_dir).unwrap();
        let path_env = OsString::from(path_dir.as_os_str());

        assert_eq!(find_claude_in(Some(&path_env), None, None, None), None);

        // Solo claude.cmd en PATH
        let cmd_path = path_dir.join("claude.cmd");
        fs::write(&cmd_path, "").unwrap();
        assert_eq!(
            find_claude_in(Some(&path_env), None, None, None),
            Some(cmd_path.clone())
        );

        // Si existen ambos, prefiere claude.exe antes que claude.cmd
        let exe_path = path_dir.join("claude.exe");
        fs::write(&exe_path, "").unwrap();
        assert_eq!(
            find_claude_in(Some(&path_env), None, None, None),
            Some(exe_path)
        );

        // Respaldos fuera de PATH en orden: USERPROFILE, LOCALAPPDATA (WinGet), APPDATA (npm)
        let prof = dir.0.join("prof");
        let local = dir.0.join("local");
        let appdata = dir.0.join("roaming");
        let npm_cmd = appdata.join("npm").join("claude.cmd");
        fs::create_dir_all(npm_cmd.parent().unwrap()).unwrap();
        fs::write(&npm_cmd, "").unwrap();
        assert_eq!(
            find_claude_in(
                None,
                Some(prof.as_os_str()),
                Some(local.as_os_str()),
                Some(appdata.as_os_str()),
            ),
            Some(npm_cmd)
        );

        let winget_exe = local
            .join("Microsoft")
            .join("WinGet")
            .join("Links")
            .join("claude.exe");
        fs::create_dir_all(winget_exe.parent().unwrap()).unwrap();
        fs::write(&winget_exe, "").unwrap();
        assert_eq!(
            find_claude_in(
                None,
                Some(prof.as_os_str()),
                Some(local.as_os_str()),
                Some(appdata.as_os_str()),
            ),
            Some(winget_exe)
        );

        let local_bin_exe = prof.join(".local").join("bin").join("claude.exe");
        fs::create_dir_all(local_bin_exe.parent().unwrap()).unwrap();
        fs::write(&local_bin_exe, "").unwrap();
        assert_eq!(
            find_claude_in(
                None,
                Some(prof.as_os_str()),
                Some(local.as_os_str()),
                Some(appdata.as_os_str()),
            ),
            Some(local_bin_exe)
        );
    }
}
