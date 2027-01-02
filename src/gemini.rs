// Límites de Gemini vía `agy usage --json` y contadores locales desde las bases SQLite de Antigravity.
use std::collections::{HashMap, HashSet};
use std::ffi::{c_char, c_int, c_void, CString, OsStr};
use std::fs;
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::config::Paths;
use crate::lang;
use crate::usage;
use crate::util::{early_reset_since, now_ms, parse_iso_ms, write_atomic, Rec};

const FIVE_HOURS_MS: i64 = 5 * 3_600_000;
const EVERY_MS: i64 = 5 * 60_000;
const FAIL_WAIT_MS: i64 = 10 * 60_000;
const FRESH_COOLDOWN_MS: i64 = 30_000;
// agy suele tardar 4 s, pero se midieron 15 s: corre en segundo plano, así que se le da margen.
const AGY_TIMEOUT: Duration = Duration::from_secs(45);
const MAX_AGY_STDOUT: usize = 2 * 1024 * 1024;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const RECENT_DAYS_MS: i64 = 8 * 86_400_000;

const SQLITE_OK: c_int = 0;
const SQLITE_ROW: c_int = 100;
const SQLITE_DONE: c_int = 101;
const SQLITE_OPEN_READONLY: c_int = 0x0000_0001;

#[link(name = "winsqlite3", kind = "raw-dylib")]
extern "C" {
    fn sqlite3_open_v2(
        filename: *const c_char,
        pp_db: *mut *mut c_void,
        flags: c_int,
        z_vfs: *const c_char,
    ) -> c_int;
    fn sqlite3_busy_timeout(db: *mut c_void, ms: c_int) -> c_int;
    fn sqlite3_prepare_v2(
        db: *mut c_void,
        z_sql: *const c_char,
        n_byte: c_int,
        pp_stmt: *mut *mut c_void,
        pz_tail: *mut *const c_char,
    ) -> c_int;
    fn sqlite3_step(stmt: *mut c_void) -> c_int;
    fn sqlite3_column_int64(stmt: *mut c_void, i_col: c_int) -> i64;
    fn sqlite3_column_blob(stmt: *mut c_void, i_col: c_int) -> *const u8;
    fn sqlite3_column_bytes(stmt: *mut c_void, i_col: c_int) -> c_int;
    fn sqlite3_finalize(stmt: *mut c_void) -> c_int;
    fn sqlite3_close_v2(db: *mut c_void) -> c_int;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GeminiBucket {
    pub used_pct: f64,
    pub reset_at: Option<i64>,
    /// Si Google devolvió el cupo antes de tiempo, desde cuándo cuenta `used_pct`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<i64>,
}

impl GeminiBucket {
    /// Sin uso, `agy` informa un reinicio 5 h después de cada consulta, que se corre solo: la ventana parte
    /// recién con el primer mensaje. Se guarda sin hora, igual que los grupos que llegan sin `reset_time`.
    fn clear_unstarted(&mut self, now: i64) {
        const SLACK_MS: i64 = 2 * 60_000;
        if self.used_pct < 0.5
            && self
                .reset_at
                .is_some_and(|r| (r - now - FIVE_HOURS_MS).abs() <= SLACK_MS)
        {
            self.reset_at = None;
        }
    }

    /// Si el reinicio cacheado ya pasó, la ventana cuenta como 0 % usada y sin hora de reinicio.
    pub fn effective(&self, now: i64) -> Self {
        if self.reset_at.is_some_and(|r| r <= now) {
            Self {
                used_pct: 0.0,
                reset_at: None,
                since: None,
            }
        } else {
            self.clone()
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct GeminiLimits {
    pub gemini_5h: Option<GeminiBucket>,
    pub gemini_weekly: Option<GeminiBucket>,
    pub third_party_5h: Option<GeminiBucket>,
    pub third_party_weekly: Option<GeminiBucket>,
}

#[derive(Default, Serialize, Deserialize)]
struct GeminiCache {
    #[serde(default)]
    at: i64,
    #[serde(default)]
    limits: Option<GeminiLimits>,
    #[serde(default, rename = "nextAt")]
    next_at: i64,
    #[serde(default)]
    error: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct DbStamp {
    db_size: u64,
    db_mtime_ms: i64,
    wal_size: u64,
    wal_mtime_ms: i64,
}

impl DbStamp {
    fn latest_mtime_ms(&self) -> i64 {
        self.db_mtime_ms.max(self.wal_mtime_ms)
    }
}

struct CachedStep {
    t: i64,
    idx: i64,
    u: [i64; 4],
    model_id: Option<u64>,
}

struct DbEntry {
    stamp: DbStamp,
    file_name: String,
    project: Option<Arc<str>>,
    steps: Vec<CachedStep>,
}

pub struct Gemini {
    cache_file: PathBuf,
    db_dirs: Vec<PathBuf>,
    fetched_at: i64,
    next_at: i64,
    last_try: i64,
    limits: Option<GeminiLimits>,
    error: Option<String>,
    loaded: bool,
    names: bool,
    db_cache: HashMap<PathBuf, DbEntry>,
    model_names: HashMap<u64, Arc<str>>,
}

impl Gemini {
    pub fn new(paths: &Paths) -> Self {
        Self {
            cache_file: paths.file("gemini-cache.json"),
            db_dirs: paths.gemini_dirs.clone(),
            fetched_at: 0,
            next_at: 0,
            last_try: 0,
            limits: None,
            error: None,
            loaded: false,
            names: false,
            db_cache: HashMap::new(),
            model_names: HashMap::new(),
        }
    }

    /// Si cambia el permiso de nombres, vacía la caché de bases para releerlas.
    pub fn set_names(&mut self, names: bool) {
        if self.names != names {
            self.names = names;
            self.db_cache.clear();
            if !names {
                self.model_names.clear();
            }
        }
    }

    pub fn limits(&self) -> Option<&GeminiLimits> {
        self.limits.as_ref()
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn display_error(&self) -> Option<String> {
        self.error.as_deref().map(localize_error)
    }

    pub fn fetched_at(&self) -> i64 {
        self.fetched_at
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
        self.next_at = 0;
        self.last_try = 0;
        self.limits = None;
        self.error = None;
        self.loaded = true;
        self.db_cache.clear();
        self.model_names.clear();
    }

    /// Carga la caché de límites en disco sin ejecutar `agy`.
    pub fn load_cached(&mut self) {
        if !self.loaded {
            self.load_cache();
            self.loaded = true;
        }
    }

    /// Parte 1: límites cada 5 min; tras fallo espera 10 min; `fresh` salta la espera pero no antes de 30 s.
    pub fn fetch_limits(&mut self, fresh: bool) {
        let now = now_ms();
        self.load_cached();
        if now < self.next_at && !(fresh && now - self.last_try > FRESH_COOLDOWN_MS) {
            return;
        }
        self.last_try = now;

        match run_agy_usage() {
            Ok(mut limits) => {
                if let Some(b) = limits.gemini_5h.as_mut() {
                    b.clear_unstarted(now_ms());
                }
                if let Some(old) = self.limits.as_ref() {
                    for (new, old) in [
                        (limits.gemini_5h.as_mut(), old.gemini_5h.as_ref()),
                        (limits.gemini_weekly.as_mut(), old.gemini_weekly.as_ref()),
                    ] {
                        if let (Some(n), Some(o)) = (new, old) {
                            n.since = early_reset_since(
                                (o.used_pct, o.reset_at, o.since),
                                self.fetched_at,
                                n.used_pct,
                                n.reset_at,
                            );
                        }
                    }
                }
                self.limits = Some(limits);
                self.fetched_at = now;
                self.error = None;
                self.next_at = now + EVERY_MS;
            }
            Err(msg) => {
                self.error = Some(msg);
                self.next_at = now + FAIL_WAIT_MS;
            }
        }
        self.save_cache();
    }

    /// Parte 2: tokens desde las bases SQLite locales. `all = false` lee solo las modificadas en los últimos 8 días.
    /// Cualquier fallo devuelve None (sin mostrar error al usuario).
    pub fn load_tokens(&mut self, all: bool, now: i64) -> Option<Vec<Rec>> {
        let cutoff = now - RECENT_DAYS_MS;
        let mut present = HashSet::new();
        let mut active = Vec::new();
        let mut any_ok = false;

        for dir in &self.db_dirs {
            let rd = match fs::read_dir(dir) {
                Ok(r) => r,
                Err(_) => continue,
            };
            for entry in rd.flatten() {
                let path = entry.path();
                let is_db = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("db"));
                if !is_db {
                    continue;
                }
                let stamp = match file_stamp(&path) {
                    Some(s) => s,
                    None => continue,
                };
                present.insert(path.clone());
                if !all && stamp.latest_mtime_ms() < cutoff {
                    continue;
                }
                let need_read = match self.db_cache.get(&path) {
                    Some(e) => e.stamp != stamp,
                    None => true,
                };
                if need_read {
                    if let Some(entry) =
                        read_db_tokens(&path, stamp, self.names, &mut self.model_names)
                    {
                        any_ok = true;
                        self.db_cache.insert(path.clone(), entry);
                        active.push(path);
                    } else if self.db_cache.contains_key(&path) {
                        // Si falla al releer una BD cambiada, se reutiliza lo previo sin tocar el sello para reintentar luego.
                        any_ok = true;
                        active.push(path);
                    }
                } else if self.db_cache.contains_key(&path) {
                    any_ok = true;
                    active.push(path);
                }
            }
        }

        self.db_cache.retain(|k, _| present.contains(k));
        if !any_ok {
            return None;
        }
        // Se resuelven los nombres al final por si otra base enseñó un modelo nuevo en esta pasada.
        let mut out = Vec::new();
        for path in active {
            let Some(e) = self.db_cache.get(&path) else {
                continue;
            };
            let proj = if self.names { e.project.clone() } else { None };
            for st in &e.steps {
                let m = if self.names {
                    st.model_id
                        .and_then(|id| self.model_names.get(&id).cloned())
                } else {
                    None
                };
                out.push(Rec {
                    t: st.t,
                    s: Some(e.file_name.clone()),
                    k: Some(format!("{}:{}", e.file_name, st.idx)),
                    u: st.u,
                    p: proj.clone(),
                    m,
                    h: 0,
                });
            }
        }
        out.sort_by_key(|r| r.t);
        Some(out)
    }

    fn load_cache(&mut self) {
        let text = match fs::read_to_string(&self.cache_file) {
            Ok(t) => t,
            Err(_) => return,
        };
        let c: GeminiCache = match serde_json::from_str(&text) {
            Ok(v) => v,
            Err(_) => return,
        };
        self.fetched_at = c.at;
        self.limits = c.limits;
        self.next_at = c.next_at;
        self.error = c.error;
    }

    fn save_cache(&self) {
        // Tras revocar, la consulta en vuelo no debe recrear la caché borrada.
        if crate::is_revoked() {
            return;
        }
        let cache = GeminiCache {
            at: self.fetched_at,
            limits: self.limits.clone(),
            next_at: self.next_at,
            error: self.error.clone(),
        };
        if let Ok(bytes) = serde_json::to_vec(&cache) {
            let _ = write_atomic(&self.cache_file, &bytes);
        }
    }
}

// --- Parte 1: agy usage --json ---

fn localize_error(err: &str) -> String {
    match err {
        "agy no está instalado" => {
            lang::t("agy no está instalado", "agy is not installed").to_string()
        }
        "agy tardó demasiado en responder" => {
            lang::t("agy tardó demasiado en responder", "agy timed out").to_string()
        }
        "respuesta inesperada de agy" => {
            lang::t("respuesta inesperada de agy", "unexpected response from agy").to_string()
        }
        other => other.to_string(),
    }
}

#[derive(Deserialize)]
struct AgyOutput {
    status: Option<String>,
    command: Option<AgyCommand>,
}

#[derive(Deserialize)]
struct AgyCommand {
    data: Option<AgyData>,
}

#[derive(Deserialize)]
struct AgyData {
    groups: Option<Vec<AgyGroup>>,
}

#[derive(Deserialize)]
struct AgyGroup {
    name: Option<String>,
    buckets: Option<Vec<AgyBucket>>,
}

#[derive(Deserialize)]
struct AgyBucket {
    id: Option<String>,
    window: Option<String>,
    remaining_fraction: Option<f64>,
    reset_time: Option<String>,
}

/// Indica si existe `agy` o alguna carpeta de Antigravity (para preguntar permiso de Gemini).
pub fn detected(paths: &Paths) -> bool {
    find_agy().is_some()
        || paths.gemini_root.join("antigravity").exists()
        || paths.gemini_root.join("antigravity-cli").exists()
        || paths.gemini_dirs.iter().any(|d| d.exists())
}

pub fn find_agy() -> Option<PathBuf> {
    let path = std::env::var_os("PATH");
    let local = std::env::var_os("LOCALAPPDATA");
    find_agy_in(path.as_deref(), local.as_deref())
}

fn find_agy_in(path_env: Option<&OsStr>, local_appdata: Option<&OsStr>) -> Option<PathBuf> {
    if let Some(paths) = path_env {
        for dir in std::env::split_paths(paths) {
            // Ignora entradas relativas en PATH para no ejecutar binarios del directorio actual.
            if !dir.is_absolute() {
                continue;
            }
            let cand = dir.join("agy.exe");
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    if let Some(local) = local_appdata.filter(|v| !v.is_empty()) {
        let cand = PathBuf::from(local).join("agy").join("bin").join("agy.exe");
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

fn run_agy_usage() -> Result<GeminiLimits, String> {
    let exe = find_agy().ok_or_else(|| "agy no está instalado".to_string())?;
    let mut child = Command::new(&exe)
        .args(["usage", "--json"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                "agy no está instalado".to_string()
            } else {
                "respuesta inesperada de agy".to_string()
            }
        })?;

    // Se lee stdout en otro hilo para no bloquear por tubería llena mientras esperamos el timeout.
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| "respuesta inesperada de agy".to_string())?;
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 8192];
        loop {
            match stdout.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    let take = n.min(MAX_AGY_STDOUT.saturating_sub(buf.len()));
                    buf.extend_from_slice(&chunk[..take]);
                    if buf.len() >= MAX_AGY_STDOUT {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        let _ = tx.send(buf);
    });

    let deadline = Instant::now() + AGY_TIMEOUT;
    let bytes = match rx.recv_timeout(AGY_TIMEOUT) {
        Ok(b) => b,
        Err(mpsc::RecvTimeoutError::Timeout) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err("agy tardó demasiado en responder".to_string());
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err("respuesta inesperada de agy".to_string());
        }
    };

    // Espera a que termine el proceso dentro del mismo límite de 20 s.
    loop {
        match child.try_wait() {
            Ok(Some(st)) => {
                if !st.success() {
                    return Err("respuesta inesperada de agy".to_string());
                }
                break;
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("agy tardó demasiado en responder".to_string());
                }
                thread::sleep(Duration::from_millis(20));
            }
            Err(_) => return Err("respuesta inesperada de agy".to_string()),
        }
    }

    parse_agy_json(&bytes).ok_or_else(|| "respuesta inesperada de agy".to_string())
}

fn parse_agy_json(bytes: &[u8]) -> Option<GeminiLimits> {
    let out: AgyOutput = serde_json::from_slice(bytes).ok()?;
    if out.status.as_deref() != Some("SUCCESS") {
        return None;
    }
    let groups = out.command?.data?.groups?;
    let mut res = GeminiLimits::default();
    let mut found = false;

    for g in groups {
        let gname = g.name.as_deref().unwrap_or("");
        for b in g.buckets.unwrap_or_default() {
            let reset_at = b.reset_time.as_deref().and_then(parse_iso_ms);
            let rem = match b.remaining_fraction {
                Some(f) if f.is_finite() => f,
                // El CLI omite valores en cero: sin remaining_fraction pero con reset_time significa 100 % usado.
                None if reset_at.is_some() => 0.0,
                _ => continue,
            };
            let bucket = GeminiBucket {
                used_pct: ((1.0 - rem) * 100.0).clamp(0.0, 100.0),
                reset_at,
                since: None,
            };
            let id = b.id.as_deref().unwrap_or("");
            let win = b.window.as_deref().unwrap_or("");
            if id == "gemini-5h" || (gname.contains("Gemini") && win == "5h") {
                res.gemini_5h = Some(bucket);
                found = true;
            } else if id == "gemini-weekly" || (gname.contains("Gemini") && win == "weekly") {
                res.gemini_weekly = Some(bucket);
                found = true;
            } else if id == "3p-5h" || (gname.contains("Claude") && win == "5h") {
                res.third_party_5h = Some(bucket);
                found = true;
            } else if id == "3p-weekly" || (gname.contains("Claude") && win == "weekly") {
                res.third_party_weekly = Some(bucket);
                found = true;
            }
        }
    }
    if found { Some(res) } else { None }
}

// --- Parte 2: lectura SQLite (solo lectura) y decodificador protobuf mínimo ---

fn file_stamp(db_path: &Path) -> Option<DbStamp> {
    let db_meta = fs::metadata(db_path).ok()?;
    let db_mtime_ms = mtime_ms(&db_meta);
    let mut wal_os = db_path.as_os_str().to_os_string();
    wal_os.push("-wal");
    let (wal_size, wal_mtime_ms) = match fs::metadata(PathBuf::from(wal_os)) {
        Ok(m) => (m.len(), mtime_ms(&m)),
        Err(_) => (0, 0),
    };
    Some(DbStamp {
        db_size: db_meta.len(),
        db_mtime_ms,
        wal_size,
        wal_mtime_ms,
    })
}

fn mtime_ms(m: &fs::Metadata) -> i64 {
    m.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

struct SqliteDb(*mut c_void);
impl Drop for SqliteDb {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                sqlite3_close_v2(self.0);
            }
        }
    }
}

struct SqliteStmt(*mut c_void);
impl Drop for SqliteStmt {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                sqlite3_finalize(self.0);
            }
        }
    }
}

fn read_db_tokens(
    path: &Path,
    stamp: DbStamp,
    names: bool,
    model_names: &mut HashMap<u64, Arc<str>>,
) -> Option<DbEntry> {
    let file_name = path.file_name()?.to_string_lossy().into_owned();
    let path_str = path.to_str()?;
    let path_c = CString::new(path_str).ok()?;

    let mut raw_db: *mut c_void = std::ptr::null_mut();
    let rc = unsafe {
        sqlite3_open_v2(
            path_c.as_ptr(),
            &mut raw_db,
            SQLITE_OPEN_READONLY,
            std::ptr::null(),
        )
    };
    let db = SqliteDb(raw_db);
    if rc != SQLITE_OK || db.0.is_null() {
        return None;
    }
    unsafe {
        sqlite3_busy_timeout(db.0, 500);
    }

    read_db_tokens_from(db.0, file_name, stamp, names, model_names)
}

fn read_db_tokens_from(
    db: *mut c_void,
    file_name: String,
    stamp: DbStamp,
    names: bool,
    model_names: &mut HashMap<u64, Arc<str>>,
) -> Option<DbEntry> {
    let sql = b"SELECT idx, metadata FROM steps WHERE step_type = 15\0";
    let mut raw_stmt: *mut c_void = std::ptr::null_mut();
    let rc = unsafe {
        sqlite3_prepare_v2(
            db,
            sql.as_ptr() as *const c_char,
            -1,
            &mut raw_stmt,
            std::ptr::null_mut(),
        )
    };
    let stmt = SqliteStmt(raw_stmt);
    if rc != SQLITE_OK || stmt.0.is_null() {
        return None;
    }

    let mut steps = Vec::new();
    let mut unknown_ids = HashSet::new();
    loop {
        let step_rc = unsafe { sqlite3_step(stmt.0) };
        if step_rc == SQLITE_DONE {
            break;
        }
        if step_rc != SQLITE_ROW {
            // Solo SQLITE_DONE termina bien; cualquier otro código descarta el resultado parcial.
            return None;
        }
        let idx = unsafe { sqlite3_column_int64(stmt.0, 0) };
        let ptr = unsafe { sqlite3_column_blob(stmt.0, 1) };
        let len = unsafe { sqlite3_column_bytes(stmt.0, 1) };
        if ptr.is_null() || len <= 0 {
            continue;
        }
        let blob = unsafe { std::slice::from_raw_parts(ptr, len as usize) };
        if let Some((t_ms, u, raw_model_id)) = parse_step_metadata_full(blob) {
            let model_id = if names { raw_model_id } else { None };
            if let Some(id) = model_id {
                if !model_names.contains_key(&id) {
                    unknown_ids.insert(id);
                }
            }
            steps.push(CachedStep {
                t: t_ms,
                idx,
                u,
                model_id,
            });
        }
    }

    let project = if names {
        read_db_project(db).map(Arc::from)
    } else {
        None
    };

    if names && !unknown_ids.is_empty() {
        learn_db_models(db, &mut unknown_ids, model_names);
    }

    Some(DbEntry {
        stamp,
        file_name,
        project,
        steps,
    })
}

fn read_db_project(db: *mut c_void) -> Option<String> {
    let sql = b"SELECT data FROM trajectory_metadata_blob LIMIT 1\0";
    let mut raw_stmt: *mut c_void = std::ptr::null_mut();
    let rc = unsafe {
        sqlite3_prepare_v2(
            db,
            sql.as_ptr() as *const c_char,
            -1,
            &mut raw_stmt,
            std::ptr::null_mut(),
        )
    };
    let stmt = SqliteStmt(raw_stmt);
    if rc != SQLITE_OK || stmt.0.is_null() {
        return None;
    }
    if unsafe { sqlite3_step(stmt.0) } != SQLITE_ROW {
        return None;
    }
    let ptr = unsafe { sqlite3_column_blob(stmt.0, 0) };
    let len = unsafe { sqlite3_column_bytes(stmt.0, 0) };
    if ptr.is_null() || len <= 0 {
        return None;
    }
    let blob = unsafe { std::slice::from_raw_parts(ptr, len as usize) };
    parse_trajectory_project(blob)
}

fn learn_db_models(
    db: *mut c_void,
    unknown_ids: &mut HashSet<u64>,
    model_names: &mut HashMap<u64, Arc<str>>,
) {
    let sql = b"SELECT data FROM gen_metadata ORDER BY length(data) LIMIT 64\0";
    let mut raw_stmt: *mut c_void = std::ptr::null_mut();
    let rc = unsafe {
        sqlite3_prepare_v2(
            db,
            sql.as_ptr() as *const c_char,
            -1,
            &mut raw_stmt,
            std::ptr::null_mut(),
        )
    };
    let stmt = SqliteStmt(raw_stmt);
    if rc != SQLITE_OK || stmt.0.is_null() {
        return;
    }
    while !unknown_ids.is_empty() && unsafe { sqlite3_step(stmt.0) } == SQLITE_ROW {
        let ptr = unsafe { sqlite3_column_blob(stmt.0, 0) };
        let len = unsafe { sqlite3_column_bytes(stmt.0, 0) };
        if ptr.is_null() || len <= 0 {
            continue;
        }
        let blob = unsafe { std::slice::from_raw_parts(ptr, len as usize) };
        if let Some((id, name)) = parse_gen_metadata_model(blob) {
            model_names.entry(id).or_insert_with(|| Arc::from(name));
            unknown_ids.remove(&id);
        }
    }
}

/// Decodifica el protobuf `metadata` de un paso:
/// - campo 1 (msg) -> campo 1 (varint) = segundos unix de inicio
/// - campo 9 (msg) -> campo 1 (id de modelo), campo 2 (input), campo 3 (output), campo 5 (cache_read); sin campo 9 se omite.
pub fn parse_step_metadata(blob: &[u8]) -> Option<(i64, [i64; 4])> {
    let (t, u, _) = parse_step_metadata_full(blob)?;
    Some((t, u))
}

fn parse_step_metadata_full(mut blob: &[u8]) -> Option<(i64, [i64; 4], Option<u64>)> {
    let mut ts_secs: Option<u64> = None;
    let mut usage: Option<([i64; 4], Option<u64>)> = None;

    while !blob.is_empty() {
        let tag = read_varint(&mut blob)?;
        let field = tag >> 3;
        let wire = (tag & 7) as u8;
        if field == 0 {
            return None;
        }
        match (field, wire) {
            (1, 2) => {
                let sub = read_len_delimited(&mut blob)?;
                ts_secs = parse_ts_submsg(sub)?;
            }
            (9, 2) => {
                let sub = read_len_delimited(&mut blob)?;
                usage = Some(parse_usage_submsg(sub)?);
            }
            _ => skip_field(&mut blob, wire)?,
        }
    }

    let (u, model_id) = usage?;
    let secs = ts_secs?;
    Some((secs.saturating_mul(1000) as i64, u, model_id))
}

fn parse_ts_submsg(mut sub: &[u8]) -> Option<Option<u64>> {
    let mut secs = None;
    while !sub.is_empty() {
        let tag = read_varint(&mut sub)?;
        let field = tag >> 3;
        let wire = (tag & 7) as u8;
        if field == 0 {
            return None;
        }
        match (field, wire) {
            (1, 0) => secs = Some(read_varint(&mut sub)?),
            _ => skip_field(&mut sub, wire)?,
        }
    }
    Some(secs)
}

fn parse_usage_submsg(mut sub: &[u8]) -> Option<([i64; 4], Option<u64>)> {
    let mut model_id = None;
    let mut input = 0i64;
    let mut output = 0i64;
    let mut cache_read = 0i64;
    while !sub.is_empty() {
        let tag = read_varint(&mut sub)?;
        let field = tag >> 3;
        let wire = (tag & 7) as u8;
        if field == 0 {
            return None;
        }
        match (field, wire) {
            (1, 0) => model_id = Some(read_varint(&mut sub)?),
            (2, 0) => input = read_varint(&mut sub)? as i64,
            (3, 0) => output = read_varint(&mut sub)? as i64,
            (5, 0) => cache_read = read_varint(&mut sub)? as i64,
            _ => skip_field(&mut sub, wire)?,
        }
    }
    Some(([input, output, 0, cache_read], model_id))
}

/// Extrae el proyecto de `trajectory_metadata_blob`: campo 1 -> campo 1 ("file:///C:/...").
fn parse_trajectory_project(mut blob: &[u8]) -> Option<String> {
    while !blob.is_empty() {
        let tag = read_varint(&mut blob)?;
        let field = tag >> 3;
        let wire = (tag & 7) as u8;
        if field == 0 {
            return None;
        }
        if (field, wire) == (1, 2) {
            let mut sub = read_len_delimited(&mut blob)?;
            while !sub.is_empty() {
                let stag = read_varint(&mut sub)?;
                let sfield = stag >> 3;
                let swire = (stag & 7) as u8;
                if sfield == 0 {
                    return None;
                }
                if (sfield, swire) == (1, 2) {
                    let uri_bytes = read_len_delimited(&mut sub)?;
                    let uri = std::str::from_utf8(uri_bytes).ok()?;
                    let path = strip_file_uri(uri)?;
                    let decoded = percent_decode(path)?;
                    let name = usage::project_name(&decoded);
                    return (!name.is_empty()).then_some(name);
                }
                skip_field(&mut sub, swire)?;
            }
        } else {
            skip_field(&mut blob, wire)?;
        }
    }
    None
}

fn strip_file_uri(uri: &str) -> Option<&str> {
    let b = uri.as_bytes();
    if b.len() >= 8 && b[..8].eq_ignore_ascii_case(b"file:///") {
        Some(&uri[8..])
    } else if b.len() >= 7 && b[..7].eq_ignore_ascii_case(b"file://") {
        Some(&uri[7..])
    } else {
        None
    }
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(hi), Some(lo)) = (hex_nibble(b[i + 1]), hex_nibble(b[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8(out).ok()
}

/// Extrae `(id, nombre)` de `gen_metadata`: campo 1 -> campo 20 ("model_enum") y campo 21 (nombre visible).
/// Salta cualquier otro campo por longitud sin decodificar ni conservar contenido de conversaciones.
fn parse_gen_metadata_model(mut blob: &[u8]) -> Option<(u64, String)> {
    let mut model_id: Option<u64> = None;
    let mut display: Option<&[u8]> = None;

    while !blob.is_empty() {
        let tag = read_varint(&mut blob)?;
        let field = tag >> 3;
        let wire = (tag & 7) as u8;
        if field == 0 {
            return None;
        }
        if (field, wire) == (1, 2) {
            let mut sub = read_len_delimited(&mut blob)?;
            while !sub.is_empty() {
                let stag = read_varint(&mut sub)?;
                let sfield = stag >> 3;
                let swire = (stag & 7) as u8;
                if sfield == 0 {
                    return None;
                }
                match (sfield, swire) {
                    (20, 2) => {
                        let kv = read_len_delimited(&mut sub)?;
                        if let Some(id) = parse_model_enum_entry(kv)? {
                            model_id = Some(id);
                        }
                    }
                    (21, 2) => {
                        let raw = read_len_delimited(&mut sub)?;
                        if !raw.is_empty() {
                            display = Some(raw);
                        }
                    }
                    _ => skip_field(&mut sub, swire)?,
                }
            }
        } else {
            skip_field(&mut blob, wire)?;
        }
    }

    let id = model_id?;
    let name = std::str::from_utf8(display?).ok()?;
    (!name.is_empty()).then(|| (id, name.to_string()))
}

fn parse_model_enum_entry(mut sub: &[u8]) -> Option<Option<u64>> {
    let mut key: Option<&[u8]> = None;
    let mut val: Option<&[u8]> = None;
    while !sub.is_empty() {
        let tag = read_varint(&mut sub)?;
        let field = tag >> 3;
        let wire = (tag & 7) as u8;
        if field == 0 {
            return None;
        }
        match (field, wire) {
            (1, 2) => key = Some(read_len_delimited(&mut sub)?),
            (2, 2) => val = Some(read_len_delimited(&mut sub)?),
            _ => skip_field(&mut sub, wire)?,
        }
    }
    if key != Some(b"model_enum") {
        return Some(None);
    }
    let val_str = std::str::from_utf8(val.unwrap_or(b"")).ok();
    Some(val_str.and_then(parse_model_enum_id))
}

fn parse_model_enum_id(s: &str) -> Option<u64> {
    let digits = s.strip_prefix("MODEL_PLACEHOLDER_M")?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    1000u64.checked_add(digits.parse::<u64>().ok()?)
}

fn read_varint(cur: &mut &[u8]) -> Option<u64> {
    let mut val = 0u64;
    let mut shift = 0u32;
    for i in 0..10 {
        let b = *cur.get(i)?;
        val |= ((b & 0x7F) as u64) << shift;
        if (b & 0x80) == 0 {
            *cur = &cur[i + 1..];
            return Some(val);
        }
        shift += 7;
        if shift >= 64 {
            return None;
        }
    }
    None
}

fn read_len_delimited<'a>(cur: &mut &'a [u8]) -> Option<&'a [u8]> {
    let len = read_varint(cur)? as usize;
    if len > cur.len() {
        return None;
    }
    let (head, tail) = cur.split_at(len);
    *cur = tail;
    Some(head)
}

fn skip_field(cur: &mut &[u8], wire: u8) -> Option<()> {
    match wire {
        0 => {
            read_varint(cur)?;
            Some(())
        }
        1 => {
            if cur.len() < 8 {
                return None;
            }
            *cur = &cur[8..];
            Some(())
        }
        2 => {
            read_len_delimited(cur)?;
            Some(())
        }
        5 => {
            if cur.len() < 4 {
                return None;
            }
            *cur = &cur[4..];
            Some(())
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode_varint(mut v: u64, out: &mut Vec<u8>) {
        loop {
            let b = (v & 0x7F) as u8;
            v >>= 7;
            if v == 0 {
                out.push(b);
                break;
            }
            out.push(b | 0x80);
        }
    }

    fn encode_msg(field: u64, payload: &[u8], out: &mut Vec<u8>) {
        encode_varint((field << 3) | 2, out);
        encode_varint(payload.len() as u64, out);
        out.extend_from_slice(payload);
    }

    #[test]
    fn protobuf_good_and_truncated() {
        // Campo 1 (ts): field 1 = 1_766_540_000
        let mut ts = Vec::new();
        encode_varint((1 << 3) | 0, &mut ts);
        encode_varint(1_766_540_000, &mut ts);

        // Campo 9 (usage): input=1200, output=350, cache_read=9000, más un fixed32 a saltar
        let mut us = Vec::new();
        encode_varint((2 << 3) | 0, &mut us);
        encode_varint(1200, &mut us);
        encode_varint((3 << 3) | 0, &mut us);
        encode_varint(350, &mut us);
        encode_varint((4 << 3) | 5, &mut us);
        us.extend_from_slice(&42u32.to_le_bytes());
        encode_varint((5 << 3) | 0, &mut us);
        encode_varint(9000, &mut us);

        let mut blob = Vec::new();
        encode_msg(1, &ts, &mut blob);
        // Campo 3 (fixed64) a saltar
        encode_varint((3 << 3) | 1, &mut blob);
        blob.extend_from_slice(&99u64.to_le_bytes());
        encode_msg(9, &us, &mut blob);

        let (t_ms, u) = parse_step_metadata(&blob).unwrap();
        assert_eq!(t_ms, 1_766_540_000_000);
        assert_eq!(u, [1200, 350, 0, 9000]);

        // Blob truncado en cualquier prefijo nunca debe hacer pánico y devuelve None.
        for cut in 0..blob.len() {
            let res = parse_step_metadata(&blob[..cut]);
            if cut > 0 {
                // Hasta antes de completar el campo 9, nunca produce un resultado válido.
                assert!(res.is_none());
            }
        }

        // Sin campo 9 se omite.
        let mut no_usage = Vec::new();
        encode_msg(1, &ts, &mut no_usage);
        assert!(parse_step_metadata(&no_usage).is_none());
    }

    #[test]
    fn unstarted_five_hour_window_has_no_reset() {
        let now = 1_798_839_660_000;
        let cleared = |used_pct: f64, left_ms: i64| {
            let mut b = GeminiBucket {
                used_pct,
                reset_at: Some(now + left_ms),
                since: None,
            };
            b.clear_unstarted(now);
            b.reset_at.is_none()
        };
        assert!(cleared(0.0, FIVE_HOURS_MS));
        assert!(cleared(0.0, FIVE_HOURS_MS - 20_000));
        // Ya empezó: lleva uso, o le queda menos tiempo.
        assert!(!cleared(3.0, FIVE_HOURS_MS));
        assert!(!cleared(0.0, FIVE_HOURS_MS - 10 * 60_000));
    }

    #[test]
    fn parse_agy_omitted_zero_remaining_and_empty_bucket() {
        let json = br#"{
            "status": "SUCCESS",
            "command": {
                "data": {
                    "groups": [{
                        "name": "Gemini",
                        "buckets": [
                            {"id": "gemini-5h", "window": "5h", "reset_time": "2026-12-25T10:00:00Z"},
                            {"id": "gemini-weekly", "window": "weekly"}
                        ]
                    }]
                }
            }
        }"#;
        let lim = parse_agy_json(json).unwrap();
        let b5 = lim.gemini_5h.unwrap();
        assert_eq!(b5.used_pct, 100.0);
        assert!(b5.reset_at.is_some());
        assert!(lim.gemini_weekly.is_none());
    }

    #[test]
    fn find_agy_ignores_relative_path_entries() {
        let rel = std::ffi::OsString::from(".;sub\\dir");
        assert_eq!(find_agy_in(Some(&rel), None), None);
    }

    #[test]
    fn protobuf_trajectory_uri_and_model_metadata() {
        // URI percent-encoded en trajectory_metadata_blob: campo 1 -> campo 1.
        let mut inner_uri = Vec::new();
        encode_msg(1, b"file:///C:/Users/demo/Mi%20Proyecto", &mut inner_uri);
        let mut traj_blob = Vec::new();
        encode_msg(2, b"ignorado", &mut traj_blob);
        encode_msg(1, &inner_uri, &mut traj_blob);
        assert_eq!(
            parse_trajectory_project(&traj_blob).as_deref(),
            Some("Mi Proyecto")
        );
        assert_eq!(parse_trajectory_project(b""), None);

        // Id de modelo en steps.metadata: campo 9 -> campo 1 = 1532.
        let mut ts = Vec::new();
        encode_varint((1 << 3) | 0, &mut ts);
        encode_varint(1_766_540_000, &mut ts);
        let mut us = Vec::new();
        encode_varint((1 << 3) | 0, &mut us);
        encode_varint(1532, &mut us);
        encode_varint((2 << 3) | 0, &mut us);
        encode_varint(500, &mut us);
        let mut step_blob = Vec::new();
        encode_msg(1, &ts, &mut step_blob);
        encode_msg(9, &us, &mut step_blob);
        let (t, u, mid) = parse_step_metadata_full(&step_blob).unwrap();
        assert_eq!(t, 1_766_540_000_000);
        assert_eq!(u, [500, 0, 0, 0]);
        assert_eq!(mid, Some(1532));

        // gen_metadata: campo 1 -> campo 20 repetido ("other", "model_enum") y campo 21 (nombre), con otros campos grandes saltados.
        let mut kv_other = Vec::new();
        encode_msg(1, b"other_key", &mut kv_other);
        encode_msg(2, b"value", &mut kv_other);
        let mut kv_model = Vec::new();
        encode_msg(1, b"model_enum", &mut kv_model);
        encode_msg(2, b"MODEL_PLACEHOLDER_M532", &mut kv_model);

        let mut gen_inner = Vec::new();
        encode_msg(5, b"texto de conversacion a saltar", &mut gen_inner);
        encode_msg(20, &kv_other, &mut gen_inner);
        encode_msg(20, &kv_model, &mut gen_inner);
        encode_msg(21, b"Gemini Neon (High)", &mut gen_inner);
        let mut gen_blob = Vec::new();
        encode_msg(3, b"otro campo externo", &mut gen_blob);
        encode_msg(1, &gen_inner, &mut gen_blob);

        assert_eq!(
            parse_gen_metadata_model(&gen_blob),
            Some((1532, "Gemini Neon (High)".to_string()))
        );
        // Truncado no hace pánico y devuelve None.
        for cut in 0..gen_blob.len() {
            assert!(parse_gen_metadata_model(&gen_blob[..cut]).is_none());
        }
    }

    #[test]
    fn missing_metadata_tables_do_not_break_token_reading() {
        const SQLITE_OPEN_RW_CREATE: c_int = 0x0000_0002 | 0x0000_0004;
        let exec = |db: *mut c_void, sql: &str| {
            let csql = CString::new(sql).unwrap();
            let mut raw_stmt: *mut c_void = std::ptr::null_mut();
            let rc = unsafe {
                sqlite3_prepare_v2(db, csql.as_ptr(), -1, &mut raw_stmt, std::ptr::null_mut())
            };
            assert_eq!(rc, SQLITE_OK);
            let stmt = SqliteStmt(raw_stmt);
            assert_eq!(unsafe { sqlite3_step(stmt.0) }, SQLITE_DONE);
        };

        let mut raw_db: *mut c_void = std::ptr::null_mut();
        let mem = CString::new(":memory:").unwrap();
        let rc = unsafe {
            sqlite3_open_v2(mem.as_ptr(), &mut raw_db, SQLITE_OPEN_RW_CREATE, std::ptr::null())
        };
        assert_eq!(rc, SQLITE_OK);
        let db = SqliteDb(raw_db);

        let mut ts = Vec::new();
        encode_varint((1 << 3) | 0, &mut ts);
        encode_varint(1_766_540_000, &mut ts);
        let mut us = Vec::new();
        encode_varint((1 << 3) | 0, &mut us);
        encode_varint(1532, &mut us);
        encode_varint((2 << 3) | 0, &mut us);
        encode_varint(700, &mut us);
        let mut step_blob = Vec::new();
        encode_msg(1, &ts, &mut step_blob);
        encode_msg(9, &us, &mut step_blob);
        let hex: String = step_blob.iter().map(|b| format!("{:02X}", b)).collect();

        exec(db.0, "CREATE TABLE steps (idx INTEGER, step_type INTEGER, metadata BLOB)");
        exec(db.0, &format!("INSERT INTO steps VALUES (1, 15, X'{hex}')"));

        let stamp = DbStamp {
            db_size: 0,
            db_mtime_ms: 0,
            wal_size: 0,
            wal_mtime_ms: 0,
        };
        let mut model_names = HashMap::new();
        let entry =
            read_db_tokens_from(db.0, "mem.db".to_string(), stamp, true, &mut model_names)
                .expect("debe leer tokens aunque falten trajectory_metadata_blob y gen_metadata");
        assert!(entry.project.is_none());
        assert!(model_names.is_empty());
        assert_eq!(entry.steps.len(), 1);
        assert_eq!(entry.steps[0].u, [700, 0, 0, 0]);
        assert_eq!(entry.steps[0].model_id, Some(1532));
    }
}
