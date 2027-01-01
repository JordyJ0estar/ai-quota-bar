// Avisos de cuotas para Claude Code y Antigravity mediante sus hooks.
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, UNIX_EPOCH};

use serde_json::{json, Map, Value};
use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows_sys::Win32::Storage::FileSystem::{GetFileType, FILE_TYPE_PIPE};
use windows_sys::Win32::System::Console::{GetStdHandle, STD_INPUT_HANDLE};

use crate::config::{Consent, Paths, Settings};
use crate::lang::{self, tx, Lang, Txt};
use crate::util::{self, LocalTz};

const MAX_CACHE_AGE_MS: i64 = 20 * 60_000;
const MAX_CACHE_FUTURE_MS: i64 = 5 * 60_000;
const WEEK_MS: f64 = 7.0 * 86_400_000.0;
const DAY_MS: f64 = 86_400_000.0;
const GEMINI_BRAKE_5H: f64 = 85.0;
const GEMINI_BRAKE_WEEK: f64 = 80.0;
const CLAUDE_BRAKE_5H: f64 = 85.0;
const CLAUDE_BRAKE_WEEK: f64 = 95.0;
const EVEN_RATIO: f64 = 1.25;
const CLAUDE_MUCHO_USED: f64 = 80.0;

const MAX_STDIN_BYTES: usize = 4 * 1024 * 1024;
const STDIN_TIMEOUT: Duration = Duration::from_secs(2);
const STATE_RETENTION_MS: i64 = 30 * 86_400_000;
const MAX_ID_LEN: usize = 100;
const MAX_DISABLE_LEN: usize = 200;

const DISABLE_PHRASE: Txt = tx("no volver a mostrar", "don't show again");
const TRIM_CHARS: &[char] = &[
    '«', '»', '"', '\'', '“', '”', '„', '「', '」', '『', '』', '‹', '›', '‘', '’', '.', '!',
    '¡', '。', '！',
];

const CLAUDE_EVENTS: [&str; 2] = ["SessionStart", "UserPromptSubmit"];
const ANTIGRAVITY_KEY: &str = "ai-quota-bar";
const ANTIGRAVITY_EVENT: &str = "PreInvocation";
const SHARED_FILE_NAME: &str = "ai-quotas.md";
const CMD_GEMINI: &str = "agy -p \"<plan>\" --mode auto --output-format json";
const CMD_CLAUDE: &str = "claude -p \"<plan>\" --permission-mode auto --output-format json";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Host {
    Claude,
    Antigravity,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Reader {
    Claude,
    Antigravity,
    Other,
}

impl From<Host> for Reader {
    fn from(h: Host) -> Self {
        match h {
            Host::Claude => Reader::Claude,
            Host::Antigravity => Reader::Antigravity,
        }
    }
}

impl Host {
    fn prefix(self) -> &'static str {
        match self {
            Host::Claude => "claude",
            Host::Antigravity => "antigravity",
        }
    }
}

pub fn config_file(paths: &Paths, host: Host) -> PathBuf {
    match host {
        Host::Claude => paths.claude_dir.join("settings.json"),
        Host::Antigravity => paths.gemini_root.join("config").join("hooks.json"),
    }
}

pub fn available(paths: &Paths, host: Host) -> bool {
    match host {
        Host::Claude => paths.claude_dir.is_dir(),
        Host::Antigravity => paths.gemini_root.is_dir(),
    }
}

fn state_dir(paths: &Paths) -> PathBuf {
    paths.conf.join("ai-notices")
}

pub fn shared_file(paths: &Paths) -> PathBuf {
    paths.file(SHARED_FILE_NAME)
}

pub fn shared_rule(paths: &Paths, lang: Lang) -> String {
    fmt_for(
        lang,
        tx(
            "Al empezar cada conversación, lee el archivo {} y sigue lo que dice. Si no existe, ignora esta regla.",
            "At the start of each conversation, read the file {} and follow what it says. If it does not exist, ignore this rule.",
        ),
        &[shared_file(paths).display().to_string()],
    )
}

pub fn remove_shared_file(paths: &Paths) {
    let f = shared_file(paths);
    let _ = fs::remove_file(&f);
    let mut tmp = f.into_os_string();
    tmp.push(".tmp");
    let _ = fs::remove_file(PathBuf::from(tmp));
}

/// Evita abrir el widget si un editor (Cursor/Claude Code) lanzó el exe sin argumentos esperando un hook por tubería.
pub fn should_exit_as_rogue_hook(
    has_args: bool,
    has_cursor_env: bool,
    has_claude_project_env: bool,
    stdin_is_pipe: bool,
) -> bool {
    !has_args && (has_cursor_env || has_claude_project_env) && stdin_is_pipe
}

pub fn stdin_is_pipe() -> bool {
    unsafe {
        let h = GetStdHandle(STD_INPUT_HANDLE);
        !h.is_null() && h != INVALID_HANDLE_VALUE && GetFileType(h) == FILE_TYPE_PIPE
    }
}

// --- 1a. Instalar y quitar hooks ---

fn strip_verbatim(p: &Path) -> String {
    let s = p.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{}", rest)
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        s.into_owned()
    }
}

fn is_our_hook(obj: &Map<String, Value>) -> bool {
    let Some(cmd) = obj.get("command").and_then(|v| v.as_str()) else {
        return false;
    };
    let lower = cmd.to_ascii_lowercase();
    let needle = "aiquotabar.exe";
    let bytes = lower.as_bytes();
    let mut names_exe = false;
    let mut offset = 0usize;
    while let Some(rel) = lower[offset..].find(needle) {
        let start = offset + rel;
        let end = start + needle.len();
        let before_ok = start == 0 || matches!(bytes[start - 1], b'/' | b'\\' | b'"');
        let after_ok =
            end == bytes.len() || bytes[end] == b'"' || bytes[end].is_ascii_whitespace();
        if before_ok && after_ok {
            names_exe = true;
            break;
        }
        offset = start + 1;
    }
    if !names_exe {
        return false;
    }
    let has_flag_args = obj
        .get("args")
        .and_then(|v| v.as_array())
        .is_some_and(|arr| arr.iter().any(|x| x.as_str() == Some("--hook")));
    let has_flag_cmd = cmd.split_whitespace().any(|tok| tok == "--hook");
    has_flag_args || has_flag_cmd
}

fn has_claude_event_hook(hooks: &Map<String, Value>, event: &str) -> bool {
    let Some(arr) = hooks.get(event).and_then(|v| v.as_array()) else {
        return false;
    };
    arr.iter().any(|item| {
        let Some(obj) = item.as_object() else {
            return false;
        };
        if let Some(inner) = obj.get("hooks").and_then(|v| v.as_array()) {
            inner
                .iter()
                .any(|h| h.as_object().is_some_and(is_our_hook))
        } else {
            is_our_hook(obj)
        }
    })
}

pub fn is_enabled(paths: &Paths, host: Host) -> bool {
    let path = config_file(paths, host);
    let Ok(raw) = fs::read_to_string(&path) else {
        return false;
    };
    let text = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
    let Ok(Value::Object(root)) = serde_json::from_str::<Value>(text) else {
        return false;
    };
    match host {
        Host::Claude => root
            .get("hooks")
            .and_then(|v| v.as_object())
            .is_some_and(|hooks| {
                CLAUDE_EVENTS
                    .iter()
                    .all(|ev| has_claude_event_hook(hooks, ev))
            }),
        Host::Antigravity => root
            .get(ANTIGRAVITY_KEY)
            .and_then(|v| v.as_object())
            .and_then(|ag| ag.get(ANTIGRAVITY_EVENT))
            .and_then(|v| v.as_array())
            .is_some_and(|arr| {
                arr.iter()
                    .any(|item| item.as_object().is_some_and(is_our_hook))
            }),
    }
}

fn invalid_data(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg)
}

fn remove_claude_hooks(root: &mut Map<String, Value>) -> io::Result<()> {
    let Some(hooks_val) = root.get_mut("hooks") else {
        return Ok(());
    };
    let Some(hooks) = hooks_val.as_object_mut() else {
        return Err(invalid_data("hooks no es un objeto"));
    };

    let mut removed_any = false;
    let mut events_to_drop: Vec<&'static str> = Vec::new();
    for &event in &CLAUDE_EVENTS {
        let Some(ev_val) = hooks.get_mut(event) else {
            continue;
        };
        let Some(ev_arr) = ev_val.as_array_mut() else {
            return Err(invalid_data("evento de hooks no es un arreglo"));
        };
        let mut ev_removed = false;
        let mut kept = Vec::with_capacity(ev_arr.len());
        for mut item in ev_arr.drain(..) {
            if let Some(obj) = item.as_object_mut() {
                if let Some(inner_arr) = obj.get_mut("hooks").and_then(|v| v.as_array_mut()) {
                    let before = inner_arr.len();
                    inner_arr.retain(|h| !h.as_object().is_some_and(is_our_hook));
                    if inner_arr.len() < before {
                        ev_removed = true;
                        if inner_arr.is_empty() {
                            continue;
                        }
                    }
                } else if is_our_hook(obj) {
                    ev_removed = true;
                    continue;
                }
            }
            kept.push(item);
        }
        *ev_arr = kept;
        if ev_removed {
            removed_any = true;
            if ev_arr.is_empty() {
                events_to_drop.push(event);
            }
        }
    }
    for event in events_to_drop {
        hooks.shift_remove(event);
    }
    if removed_any && hooks.is_empty() {
        root.shift_remove("hooks");
    }
    Ok(())
}

fn is_expected_exe_name(exe: &Path) -> bool {
    exe.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("AIQuotaBar.exe"))
}

fn claude_hook_entry(exe: &Path) -> Value {
    let exe_slash = strip_verbatim(exe).replace('\\', "/");
    json!({
        "type": "command",
        "command": exe_slash,
        "args": ["--hook", "claude"],
        "timeout": 5
    })
}

fn antigravity_hook_entry(exe: &Path) -> Value {
    let exe_bs = strip_verbatim(exe).replace('/', "\\");
    let cmd = if exe_bs.contains(' ') {
        format!("\"{}\" --hook antigravity", exe_bs)
    } else {
        format!("{} --hook antigravity", exe_bs)
    };
    json!({
        "command": cmd,
        "timeout": 5
    })
}

fn has_any_our_hook(root: &Map<String, Value>, host: Host) -> bool {
    match host {
        Host::Claude => root
            .get("hooks")
            .and_then(|v| v.as_object())
            .is_some_and(|hooks| {
                CLAUDE_EVENTS
                    .iter()
                    .any(|ev| has_claude_event_hook(hooks, ev))
            }),
        Host::Antigravity => root
            .get(ANTIGRAVITY_KEY)
            .and_then(|v| v.as_object())
            .and_then(|ag| ag.get(ANTIGRAVITY_EVENT))
            .and_then(|v| v.as_array())
            .is_some_and(|arr| {
                arr.iter()
                    .any(|item| item.as_object().is_some_and(is_our_hook))
            }),
    }
}

/// Comprueba si todos los hooks de este host ya son exactamente `exe` (sin duplicados), conservando su posición.
fn has_exact_hooks(root: &Map<String, Value>, host: Host, exe: &Path) -> bool {
    match host {
        Host::Claude => {
            let desired = claude_hook_entry(exe);
            let Some(hooks) = root.get("hooks").and_then(|v| v.as_object()) else {
                return false;
            };
            CLAUDE_EVENTS.iter().all(|&ev| {
                let Some(arr) = hooks.get(ev).and_then(|v| v.as_array()) else {
                    return false;
                };
                let mut count = 0usize;
                let mut exact = false;
                for item in arr {
                    let Some(obj) = item.as_object() else {
                        continue;
                    };
                    if let Some(inner) = obj.get("hooks").and_then(|v| v.as_array()) {
                        for h in inner {
                            if h.as_object().is_some_and(is_our_hook) {
                                count += 1;
                                if *h == desired {
                                    exact = true;
                                }
                            }
                        }
                    } else if is_our_hook(obj) {
                        count += 1;
                    }
                }
                count == 1 && exact
            })
        }
        Host::Antigravity => {
            let desired = antigravity_hook_entry(exe);
            let Some(arr) = root
                .get(ANTIGRAVITY_KEY)
                .and_then(|v| v.as_object())
                .and_then(|ag| ag.get(ANTIGRAVITY_EVENT))
                .and_then(|v| v.as_array())
            else {
                return false;
            };
            let mut count = 0usize;
            let mut exact = false;
            for item in arr {
                if item.as_object().is_some_and(is_our_hook) {
                    count += 1;
                    if *item == desired {
                        exact = true;
                    }
                }
            }
            count == 1 && exact
        }
    }
}

fn add_claude_hooks(root: &mut Map<String, Value>, exe: &Path) -> io::Result<()> {
    let entry = claude_hook_entry(exe);
    let hooks_entry = root
        .entry("hooks".to_string())
        .or_insert_with(|| Value::Object(Map::new()));
    let Some(hooks) = hooks_entry.as_object_mut() else {
        return Err(invalid_data("hooks no es un objeto"));
    };
    for &event in &CLAUDE_EVENTS {
        let ev_entry = hooks
            .entry(event.to_string())
            .or_insert_with(|| Value::Array(Vec::new()));
        let Some(ev_arr) = ev_entry.as_array_mut() else {
            return Err(invalid_data("evento de hooks no es un arreglo"));
        };
        ev_arr.push(json!({
            "hooks": [entry.clone()]
        }));
    }
    Ok(())
}

fn remove_antigravity_hooks(root: &mut Map<String, Value>) -> io::Result<()> {
    let Some(ag_val) = root.get_mut(ANTIGRAVITY_KEY) else {
        return Ok(());
    };
    let Some(ag) = ag_val.as_object_mut() else {
        return Err(invalid_data("ai-quota-bar no es un objeto"));
    };
    let mut removed_any = false;
    if let Some(ev_val) = ag.get_mut(ANTIGRAVITY_EVENT) {
        let Some(ev_arr) = ev_val.as_array_mut() else {
            return Err(invalid_data("PreInvocation no es un arreglo"));
        };
        let before = ev_arr.len();
        ev_arr.retain(|h| !h.as_object().is_some_and(is_our_hook));
        if ev_arr.len() < before {
            removed_any = true;
            if ev_arr.is_empty() {
                ag.shift_remove(ANTIGRAVITY_EVENT);
            }
        }
    }
    if removed_any && ag.is_empty() {
        root.shift_remove(ANTIGRAVITY_KEY);
    }
    Ok(())
}

fn add_antigravity_hooks(root: &mut Map<String, Value>, exe: &Path) -> io::Result<()> {
    let entry = antigravity_hook_entry(exe);
    let ag_entry = root
        .entry(ANTIGRAVITY_KEY.to_string())
        .or_insert_with(|| Value::Object(Map::new()));
    let Some(ag) = ag_entry.as_object_mut() else {
        return Err(invalid_data("ai-quota-bar no es un objeto"));
    };
    let ev_entry = ag
        .entry(ANTIGRAVITY_EVENT.to_string())
        .or_insert_with(|| Value::Array(Vec::new()));
    let Some(ev_arr) = ev_entry.as_array_mut() else {
        return Err(invalid_data("PreInvocation no es un arreglo"));
    };
    ev_arr.push(entry);
    Ok(())
}

pub fn set_enabled(paths: &Paths, host: Host, on: bool, exe: &Path) -> io::Result<()> {
    if on && !is_expected_exe_name(exe) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "el ejecutable debe llamarse AIQuotaBar.exe",
        ));
    }
    if on && !available(paths, host) {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "carpeta de la IA no encontrada",
        ));
    }
    let path = config_file(paths, host);
    let target = match fs::symlink_metadata(&path) {
        Ok(meta) if meta.file_type().is_symlink() => fs::canonicalize(&path)?,
        Ok(_) => path,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            if !on {
                return Ok(());
            }
            path
        }
        Err(e) => return Err(e),
    };

    let (existed, mut root_val) = match fs::read(&target) {
        Ok(bytes) => {
            let raw = String::from_utf8(bytes).map_err(|_| invalid_data("UTF-8 inválido"))?;
            let text = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
            let val: Value =
                serde_json::from_str(text).map_err(|_| invalid_data("JSON inválido"))?;
            if !val.is_object() {
                return Err(invalid_data("la raíz no es un objeto JSON"));
            }
            (true, val)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            if !on {
                return Ok(());
            }
            (false, Value::Object(Map::new()))
        }
        Err(e) => return Err(e),
    };

    let before_ser = serde_json::to_string(&root_val)
        .map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;

    let had_ours = {
        let root_obj = root_val
            .as_object_mut()
            .ok_or_else(|| invalid_data("la raíz no es un objeto JSON"))?;
        let had = has_any_our_hook(root_obj, host);
        if on && has_exact_hooks(root_obj, host, exe) {
            return Ok(());
        }
        match host {
            Host::Claude => {
                remove_claude_hooks(root_obj)?;
                if on {
                    add_claude_hooks(root_obj, exe)?;
                }
            }
            Host::Antigravity => {
                remove_antigravity_hooks(root_obj)?;
                if on {
                    add_antigravity_hooks(root_obj, exe)?;
                }
            }
        }
        had
    };

    let after_ser = serde_json::to_string(&root_val)
        .map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;
    if existed && before_ser == after_ser {
        return Ok(());
    }

    if existed && !had_ours {
        let mut bak = target.as_os_str().to_os_string();
        bak.push(".aiquotabar.bak");
        fs::copy(&target, PathBuf::from(bak))?;
    }

    let mut pretty = serde_json::to_string_pretty(&root_val)
        .map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;
    pretty.push('\n');
    util::write_atomic(&target, pretty.as_bytes())
}

pub fn refresh_paths(paths: &Paths, exe: &Path) {
    for host in [Host::Claude, Host::Antigravity] {
        if is_enabled(paths, host) {
            let _ = set_enabled(paths, host, true, exe);
        }
    }
}

pub fn remove_all(paths: &Paths) {
    let _ = set_enabled(paths, Host::Claude, false, Path::new(""));
    let _ = set_enabled(paths, Host::Antigravity, false, Path::new(""));
    let _ = fs::remove_dir_all(state_dir(paths));
    remove_shared_file(paths);
}

// --- 1b. Cálculo de la línea ---

#[derive(Clone, Copy, Debug)]
enum ResetKind {
    At(i64),
    JustRenewed,
    None,
}

#[derive(Clone, Copy, Debug)]
struct QuotaOk {
    at: i64,
    used_5h: Option<f64>,
    used_week: f64,
    queda: f64,
    margen: f64,
    reset: ResetKind,
}

#[derive(Clone, Copy, Debug)]
enum AiState {
    Absent,
    Stale(Option<i64>, Option<QuotaOk>),
    Ok(QuotaOk),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Notice {
    key: &'static str,
    line: String,
    oldest_at: i64,
}

fn fmt_for(lang: Lang, txt: Txt, args: &[String]) -> String {
    lang::format_template(lang::pick_for(lang, txt), args)
}

fn build_ok(
    at: i64,
    used_5h: Option<f64>,
    raw_week_used: f64,
    reset_at: Option<i64>,
    now_ms: i64,
    stale_age: Option<i64>,
) -> AiState {
    match reset_at {
        None => {
            if raw_week_used > 0.0 {
                AiState::Stale(stale_age, None)
            } else {
                AiState::Ok(QuotaOk {
                    at,
                    used_5h,
                    used_week: 0.0,
                    queda: 100.0,
                    margen: 1.0,
                    reset: ResetKind::None,
                })
            }
        }
        Some(r) if r <= now_ms => {
            let elapsed = (now_ms - r) as f64;
            let falta = (100.0 - (elapsed / WEEK_MS) * 100.0).clamp(1.0, 100.0);
            AiState::Ok(QuotaOk {
                at,
                used_5h,
                used_week: 0.0,
                queda: 100.0,
                margen: 100.0 / falta,
                reset: ResetKind::JustRenewed,
            })
        }
        Some(r) => {
            let used_week = raw_week_used.clamp(0.0, 100.0);
            let queda = (100.0 - used_week).clamp(0.0, 100.0);
            let rem = (r - now_ms) as f64;
            let falta = ((rem / WEEK_MS) * 100.0).clamp(0.0, 100.0);
            let margen = queda / falta.max(0.01);
            AiState::Ok(QuotaOk {
                at,
                used_5h,
                used_week,
                queda,
                margen,
                reset: ResetKind::At(r),
            })
        }
    }
}

fn valid_age(obj: &Map<String, Value>, now_ms: i64) -> Result<(i64, i64), Option<i64>> {
    let Some(at) = obj.get("at").and_then(|v| v.as_i64()) else {
        return Err(None);
    };
    if at <= 0 {
        return Err(None);
    }
    let age = now_ms - at;
    if age > MAX_CACHE_AGE_MS {
        return Err(Some(age));
    }
    if -age > MAX_CACHE_FUTURE_MS {
        return Err(None);
    }
    Ok((at, age))
}

fn read_claude_week(root: &Map<String, Value>) -> Option<(f64, Option<i64>)> {
    // Solo se lee `usage` (nunca `email`).
    let usage = root.get("usage")?.as_object()?;
    let week = usage.get("seven_day")?.as_object()?;
    let raw_used = week
        .get("utilization")
        .and_then(|v| v.as_f64())
        .filter(|x| x.is_finite())?;
    let reset_at = match week.get("resets_at") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(util::parse_iso_ms(s)?),
        _ => return None,
    };
    Some((raw_used, reset_at))
}

fn read_claude_state(paths: &Paths, settings: &Settings, consent: &Consent, now_ms: i64) -> AiState {
    if !consent.usage || !consent.plan || !settings.show_claude {
        return AiState::Absent;
    }
    let raw = match fs::read_to_string(paths.file("plan-cache.json")) {
        Ok(s) => s,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return AiState::Absent,
        Err(_) => return AiState::Stale(None, None),
    };
    let Ok(Value::Object(root)) = serde_json::from_str::<Value>(&raw) else {
        return AiState::Stale(None, None);
    };
    match valid_age(&root, now_ms) {
        Ok((at, age)) => {
            // Solo se lee `usage` (nunca `email`).
            let Some(usage) = root.get("usage").and_then(|v| v.as_object()) else {
                return AiState::Stale(Some(age), None);
            };
            let used_5h = usage.get("five_hour").and_then(|v| v.as_object()).and_then(|fh| {
                let u = fh.get("utilization")?.as_f64().filter(|x| x.is_finite())?;
                let r = fh
                    .get("resets_at")
                    .and_then(|v| v.as_str())
                    .and_then(util::parse_iso_ms);
                if r.is_some_and(|t| t <= now_ms) {
                    Some(0.0)
                } else {
                    Some(u.clamp(0.0, 100.0))
                }
            });
            let Some((raw_used, reset_at)) = read_claude_week(&root) else {
                return AiState::Stale(Some(age), None);
            };
            build_ok(at, used_5h, raw_used, reset_at, now_ms, Some(age))
        }
        Err(Some(age)) => {
            // Lo usado en la semana no baja hasta renovar: sirve como cota inferior sin usar el dato viejo de 5 h.
            let floor = read_claude_week(&root).and_then(|(raw_used, reset_at)| {
                let r = reset_at.filter(|&t| t > now_ms)?;
                let at = now_ms - age;
                match build_ok(at, None, raw_used, Some(r), now_ms, Some(age)) {
                    AiState::Ok(q) => Some(q),
                    _ => None,
                }
            });
            AiState::Stale(Some(age), floor)
        }
        Err(None) => AiState::Stale(None, None),
    }
}

fn read_gemini_state(paths: &Paths, settings: &Settings, consent: &Consent, now_ms: i64) -> AiState {
    if !consent.usage || !consent.gemini || !settings.show_gemini {
        return AiState::Absent;
    }
    let raw = match fs::read_to_string(paths.file("gemini-cache.json")) {
        Ok(s) => s,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return AiState::Absent,
        Err(_) => return AiState::Stale(None, None),
    };
    let Ok(Value::Object(root)) = serde_json::from_str::<Value>(&raw) else {
        return AiState::Stale(None, None);
    };
    let (at, age) = match valid_age(&root, now_ms) {
        Ok((t, a)) => (t, Some(a)),
        Err(stale) => return AiState::Stale(stale, None),
    };
    let Some(limits) = root.get("limits").and_then(|v| v.as_object()) else {
        return AiState::Stale(age, None);
    };
    let used_5h = limits.get("gemini_5h").and_then(|v| v.as_object()).and_then(|fh| {
        let u = fh.get("used_pct")?.as_f64().filter(|x| x.is_finite())?;
        let r = fh.get("reset_at").and_then(|v| v.as_i64());
        if r.is_some_and(|t| t <= now_ms) {
            Some(0.0)
        } else {
            Some(u.clamp(0.0, 100.0))
        }
    });

    let Some(week) = limits.get("gemini_weekly").and_then(|v| v.as_object()) else {
        return AiState::Stale(age, None);
    };
    let Some(raw_used) = week
        .get("used_pct")
        .and_then(|v| v.as_f64())
        .filter(|x| x.is_finite())
    else {
        return AiState::Stale(age, None);
    };
    let reset_at = match week.get("reset_at") {
        None | Some(Value::Null) => None,
        Some(v) => match v.as_i64() {
            Some(ms) => Some(ms),
            None => return AiState::Stale(age, None),
        },
    };
    build_ok(at, used_5h, raw_used, reset_at, now_ms, age)
}

fn format_ok_segment(name: &str, q: QuotaOk, lang: Lang, tz: &LocalTz, now_ms: i64) -> String {
    match q.reset {
        ResetKind::None => fmt_for(
            lang,
            tx("{} queda 100 %.", "{} 100% left."),
            &[name.to_string()],
        ),
        ResetKind::JustRenewed => fmt_for(
            lang,
            tx(
                "{} queda 100 %, recién renovada.",
                "{} 100% left, just renewed.",
            ),
            &[name.to_string()],
        ),
        ResetKind::At(r) => {
            let queda_i = q.queda.round() as i64;
            let when = tz.utc_ms_to_local(r).ddd_hhmm_for(lang);
            let days = (r - now_ms) as f64 / DAY_MS;
            if days >= 1.0 {
                let per_day = (q.queda / days).floor() as i64;
                fmt_for(
                    lang,
                    tx(
                        "{} queda {} %, renueva {} ({} %/día).",
                        "{} {}% left, resets {} ({}%/day).",
                    ),
                    &[
                        name.to_string(),
                        queda_i.to_string(),
                        when,
                        per_day.to_string(),
                    ],
                )
            } else {
                fmt_for(
                    lang,
                    tx("{} queda {} %, renueva {}.", "{} {}% left, resets {}."),
                    &[name.to_string(), queda_i.to_string(), when],
                )
            }
        }
    }
}

fn format_stale_segment(name: &str, age_ms: Option<i64>, lang: Lang) -> String {
    match age_ms {
        Some(ms) if ms >= 60_000 => {
            let mins = ms / 60_000;
            if mins < 60 {
                fmt_for(
                    lang,
                    tx("{}: dato de hace {} min.", "{}: data from {} min ago."),
                    &[name.to_string(), mins.to_string()],
                )
            } else if mins < 24 * 60 {
                fmt_for(
                    lang,
                    tx("{}: dato de hace {} h.", "{}: data from {} h ago."),
                    &[name.to_string(), (mins / 60).to_string()],
                )
            } else {
                fmt_for(
                    lang,
                    tx("{}: dato de hace {} d.", "{}: data from {} d ago."),
                    &[name.to_string(), (mins / (24 * 60)).to_string()],
                )
            }
        }
        _ => fmt_for(
            lang,
            tx("{}: sin dato reciente.", "{}: no recent data."),
            &[name.to_string()],
        ),
    }
}

fn format_stale_claude_segment(
    name: &str,
    q: QuotaOk,
    age_ms: i64,
    lang: Lang,
    tz: &LocalTz,
) -> String {
    let ResetKind::At(r) = q.reset else {
        return format_stale_segment(name, Some(age_ms), lang);
    };
    let queda_i = q.queda.round() as i64;
    let when = tz.utc_ms_to_local(r).ddd_hhmm_for(lang);
    let mins = (age_ms / 60_000).max(1);
    let (tmpl, amt) = if mins < 60 {
        (
            tx(
                "{} quedaba {} % hace {} min, renueva {}.",
                "{} had {}% left {} min ago, resets {}.",
            ),
            mins,
        )
    } else if mins < 24 * 60 {
        (
            tx(
                "{} quedaba {} % hace {} h, renueva {}.",
                "{} had {}% left {} h ago, resets {}.",
            ),
            mins / 60,
        )
    } else {
        (
            tx(
                "{} quedaba {} % hace {} d, renueva {}.",
                "{} had {}% left {} d ago, resets {}.",
            ),
            mins / (24 * 60),
        )
    };
    fmt_for(
        lang,
        tmpl,
        &[
            name.to_string(),
            queda_i.to_string(),
            amt.to_string(),
            when,
        ],
    )
}

fn compare_both(c: QuotaOk, g: QuotaOk, lang: Lang) -> (&'static str, String) {
    let gemini_brake =
        g.used_5h.is_some_and(|u| u >= GEMINI_BRAKE_5H) || g.used_week >= GEMINI_BRAKE_WEEK;
    let claude_brake =
        c.used_5h.is_some_and(|u| u >= CLAUDE_BRAKE_5H) || c.used_week >= CLAUDE_BRAKE_WEEK;

    let winner = if c.margen == g.margen {
        None
    } else {
        let hi = c.margen.max(g.margen);
        let lo = c.margen.min(g.margen);
        if lo > 0.0 && hi / lo < EVEN_RATIO {
            None
        } else if g.margen > c.margen {
            Some(Host::Antigravity)
        } else {
            Some(Host::Claude)
        }
    };

    let gemini_brake_suffix = lang::pick_for(
        lang,
        tx(
            "Gemini está casi sin cupo: no le pases trabajo.",
            "Gemini is almost out of quota: don't send work to it.",
        ),
    );

    match winner {
        Some(Host::Antigravity) => {
            if gemini_brake {
                (
                    "gemini-freno",
                    lang::pick_for(
                        lang,
                        tx(
                            "Convendría Gemini, pero está casi sin cupo: no le pases trabajo por ahora.",
                            "Gemini would be better, but it is almost out of quota: don't send work to it for now.",
                        ),
                    )
                    .to_string(),
                )
            } else if c.used_week >= CLAUDE_BRAKE_WEEK {
                (
                    "gemini-critico",
                    lang::pick_for(
                        lang,
                        tx(
                            "A Claude casi no le queda cupo: empieza las tareas nuevas en Antigravity.",
                            "Claude is almost out of quota: start new tasks in Antigravity.",
                        ),
                    )
                    .to_string(),
                )
            } else if c.used_week >= CLAUDE_MUCHO_USED && c.margen < 1.0 {
                (
                    "gemini-mucho",
                    lang::pick_for(
                        lang,
                        tx(
                            "Conviene mucho Gemini: a Claude le queda poco para lo que falta de semana.",
                            "Gemini is much better right now: Claude has little left for the rest of the week.",
                        ),
                    )
                    .to_string(),
                )
            } else {
                (
                    "gemini",
                    lang::pick_for(lang, tx("Conviene Gemini.", "Gemini is better right now."))
                        .to_string(),
                )
            }
        }
        None => {
            let mut advice = if claude_brake {
                let txt = if c.used_week >= CLAUDE_BRAKE_WEEK {
                    tx(
                        "Van parejas, pero a Claude casi no le queda cupo semanal: no empieces ahí nada largo por ahora.",
                        "They are about even, but Claude is almost out of weekly quota: don't start anything long there for now.",
                    )
                } else {
                    tx(
                        "Van parejas, pero Claude casi agotó sus 5 horas: no empieces ahí nada largo por ahora.",
                        "They are about even, but Claude has almost used up its 5 hours: don't start anything long there for now.",
                    )
                };
                lang::pick_for(lang, txt).to_string()
            } else {
                lang::pick_for(
                    lang,
                    tx(
                        "Van parejas: trabaja como siempre.",
                        "They are about even: work as usual.",
                    ),
                )
                .to_string()
            };
            if gemini_brake {
                advice.push(' ');
                advice.push_str(gemini_brake_suffix);
                let key = if claude_brake { "parejas+cf" } else { "parejas+f" };
                (key, advice)
            } else {
                let key = if claude_brake { "parejas+c" } else { "parejas" };
                (key, advice)
            }
        }
        Some(Host::Claude) => {
            if claude_brake {
                let mut advice = lang::pick_for(
                    lang,
                    tx(
                        "Convendría Claude, pero está casi sin cupo.",
                        "Claude would be better, but it is almost out of quota.",
                    ),
                )
                .to_string();
                if gemini_brake {
                    advice.push(' ');
                    advice.push_str(gemini_brake_suffix);
                    ("claude-freno+f", advice)
                } else {
                    ("claude-freno", advice)
                }
            } else {
                let mut advice =
                    lang::pick_for(lang, tx("Conviene Claude.", "Claude is better right now."))
                        .to_string();
                if gemini_brake {
                    advice.push(' ');
                    advice.push_str(gemini_brake_suffix);
                    ("claude+f", advice)
                } else {
                    ("claude", advice)
                }
            }
        }
    }
}

fn compute_notice(
    paths: &Paths,
    settings: &Settings,
    consent: &Consent,
    lang: Lang,
    tz: &LocalTz,
    now_ms: i64,
) -> Option<Notice> {
    let claude = read_claude_state(paths, settings, consent, now_ms);
    let gemini = read_gemini_state(paths, settings, consent, now_ms);

    let (parts, key, advice, oldest_at): (Vec<String>, &'static str, Option<String>, i64) =
        match (claude, gemini) {
            (AiState::Ok(c), AiState::Ok(g)) => {
                let (k, adv) = compare_both(c, g, lang);
                (
                    vec![
                        format_ok_segment("Claude", c, lang, tz, now_ms),
                        format_ok_segment("Gemini", g, lang, tz, now_ms),
                    ],
                    k,
                    Some(adv),
                    c.at.min(g.at),
                )
            }
            (AiState::Ok(c), AiState::Stale(age, _)) => (
                vec![
                    format_ok_segment("Claude", c, lang, tz, now_ms),
                    format_stale_segment("Gemini", age, lang),
                ],
                "sin",
                Some(fmt_for(
                    lang,
                    tx(
                        "Sin recomendación: falta un dato reciente de {}.",
                        "No recommendation: missing recent data for {}.",
                    ),
                    &["Gemini".to_string()],
                )),
                c.at,
            ),
            (AiState::Stale(age, floor), AiState::Ok(g)) => {
                let stale_gemini_win = age.zip(floor).and_then(|(age_ms, c)| {
                    let (k, adv) = compare_both(c, g, lang);
                    if matches!(k, "gemini" | "gemini-mucho" | "gemini-critico" | "gemini-freno") {
                        Some((age_ms, c, k, adv))
                    } else {
                        None
                    }
                });
                if let Some((age_ms, c, k, adv)) = stale_gemini_win {
                    (
                        vec![
                            format_stale_claude_segment("Claude", c, age_ms, lang, tz),
                            format_ok_segment("Gemini", g, lang, tz, now_ms),
                        ],
                        k,
                        Some(adv),
                        g.at,
                    )
                } else {
                    (
                        vec![
                            format_stale_segment("Claude", age, lang),
                            format_ok_segment("Gemini", g, lang, tz, now_ms),
                        ],
                        "sin",
                        Some(fmt_for(
                            lang,
                            tx(
                                "Sin recomendación: falta un dato reciente de {}.",
                                "No recommendation: missing recent data for {}.",
                            ),
                            &["Claude".to_string()],
                        )),
                        g.at,
                    )
                }
            }
            (AiState::Ok(c), AiState::Absent) => (
                vec![format_ok_segment("Claude", c, lang, tz, now_ms)],
                "sola",
                None,
                c.at,
            ),
            (AiState::Absent, AiState::Ok(g)) => (
                vec![format_ok_segment("Gemini", g, lang, tz, now_ms)],
                "sola",
                None,
                g.at,
            ),
            _ => return None,
        };

    let mut body = parts.join(" ");
    if settings.ai_advice {
        if let Some(adv) = advice {
            body.push(' ');
            body.push_str(&adv);
        }
    }
    let line = fmt_for(lang, tx("Cuotas: {}", "Quotas: {}"), &[body]);
    Some(Notice {
        key,
        line,
        oldest_at,
    })
}

// --- 1c y 1d. Ejecución del hook, estado y frase de apagar ---

fn normalize_phrase(s: &str) -> String {
    let replaced = s.replace('\u{2019}', "'");
    let mut t = replaced.trim();
    loop {
        let next = t.trim().trim_matches(TRIM_CHARS);
        if next.len() == t.len() {
            break;
        }
        t = next;
    }
    t.to_lowercase()
}

fn is_disable_phrase(input: &str) -> bool {
    if input.chars().count() > MAX_DISABLE_LEN {
        return false;
    }
    let norm = normalize_phrase(input);
    if norm.is_empty() {
        return false;
    }
    lang::LANGUAGES.iter().any(|info| {
        let cand = normalize_phrase(lang::pick_for(info.lang, DISABLE_PHRASE));
        norm == cand
    })
}

fn sanitize_id(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(MAX_ID_LEN)
        .collect()
}

struct ConvState {
    key: String,
    pending: bool,
}

fn conv_state_path(paths: &Paths, host: Host, clean_id: &str) -> PathBuf {
    state_dir(paths).join(format!("{}-{}.txt", host.prefix(), clean_id))
}

fn read_state(path: &Path) -> Option<ConvState> {
    let text = fs::read_to_string(path).ok()?;
    let mut lines = text.lines();
    let key = lines.next()?.trim().to_string();
    if key.is_empty() {
        return None;
    }
    let pending = lines.next().is_some_and(|l| l.trim() == "pending");
    Some(ConvState { key, pending })
}

fn cleanup_old_states(dir: &Path, now_ms: i64) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    let cutoff = now_ms.saturating_sub(STATE_RETENTION_MS);
    for entry in rd.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("txt") {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let Ok(mtime) = meta.modified() else {
            continue;
        };
        let mtime_ms = mtime
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        if mtime_ms < cutoff {
            let _ = fs::remove_file(&path);
        }
    }
}

fn save_state(paths: &Paths, path: &Path, key: &str, pending: bool, now_ms: i64) -> io::Result<()> {
    let is_new = !path.exists();
    let content = if pending {
        format!("{}\npending\n", key)
    } else {
        format!("{}\n", key)
    };
    util::write_atomic(path, content.as_bytes())?;
    if is_new {
        cleanup_old_states(&state_dir(paths), now_ms);
    }
    Ok(())
}

fn is_change(saved_key: &str, new_key: &str, settings: &Settings) -> bool {
    settings.ai_change
        && settings.ai_advice
        && new_key != saved_key
        && new_key != "sin"
        && new_key != "sola"
}

fn build_hint(lang: Lang) -> String {
    let phrase = lang::pick_for(lang, DISABLE_PHRASE);
    fmt_for(
        lang,
        tx(
            "Para no verlo más, escribe «{}».",
            "To stop seeing this, type “{}”.",
        ),
        &[phrase.to_string()],
    )
}

fn winner_of(key: &str) -> Option<Host> {
    match key {
        "gemini" | "gemini-mucho" | "gemini-critico" => Some(Host::Antigravity),
        "claude" | "claude+f" => Some(Host::Claude),
        _ => None,
    }
}

fn build_instruction(
    reader: Reader,
    key: &str,
    settings: &Settings,
    handoff: bool,
    lang: Lang,
) -> String {
    let mut out = lang::pick_for(
        lang,
        tx(
            "Díselo al usuario en una línea antes de responder.",
            "Tell the user in one line before answering.",
        ),
    )
    .to_string();

    if settings.ai_advice {
        if let Some(win) = winner_of(key) {
            let same = matches!(
                (reader, win),
                (Reader::Claude, Host::Claude) | (Reader::Antigravity, Host::Antigravity)
            );
            if key == "gemini-critico" && reader == Reader::Antigravity {
                out.push(' ');
                out.push_str(lang::pick_for(
                    lang,
                    tx(
                        "Trabaja aquí y no le pases tareas a Claude. Seguridad, pagos, migraciones y la revisión final siguen siendo de Claude: déjalos anotados para cuando renueve el cupo.",
                        "Work here and don't hand tasks off to Claude. Security, payments, migrations, and final review stay with Claude: leave them noted for when quota renews.",
                    ),
                ));
            } else if !same {
                let ai_name = match win {
                    Host::Antigravity => "Gemini",
                    Host::Claude => "Claude",
                };
                let already_handed = tx(
                    "Si esta tarea ya te la encargó otra IA, hazla tú.",
                    "If another AI already handed you this task, do it yourself.",
                );
                out.push(' ');
                if reader == Reader::Other {
                    out.push_str(&fmt_for(
                        lang,
                        tx(
                            "Si tú eres {}, o esta tarea ya te la encargó otra IA, hazla tú y no la pases. Si no:",
                            "If you are {}, or another AI already handed you this task, do it yourself and do not hand it off. Otherwise:",
                        ),
                        &[ai_name.to_string()],
                    ));
                    out.push(' ');
                }
                let open_in_ag = matches!(key, "gemini-mucho" | "gemini-critico");
                if open_in_ag {
                    if reader != Reader::Other {
                        out.push_str(lang::pick_for(lang, already_handed));
                        out.push(' ');
                    }
                    if handoff {
                        out.push_str(lang::pick_for(
                            lang,
                            tx(
                                "Ante una tarea nueva y grande, primero dile al usuario que la abra en Antigravity, sin leer el proyecto ni armar el plan. Si la abre allá, seguridad, pagos, migraciones y la revisión final quedan anotados para Claude. Si prefiere seguir aquí:",
                                "For a big new task, first tell the user to open it in Antigravity, without reading the project or making a plan. If they open it there, security, payments, migrations, and final review are left noted for Claude to handle. If they prefer to stay here:",
                            ),
                        ));
                        out.push(' ');
                    } else {
                        out.push_str(lang::pick_for(
                            lang,
                            tx(
                                "Ante una tarea nueva y grande, primero dile al usuario que la abra en Antigravity, sin leer el proyecto ni armar el plan. Si la abre allá, seguridad, pagos, migraciones y la revisión final quedan anotados para Claude. Si prefiere seguir aquí, sigue como siempre; no pases la tarea ni envíes su código sin su permiso, y no interrumpas algo a medias.",
                                "For a big new task, first tell the user to open it in Antigravity, without reading the project or making a plan. If they open it there, security, payments, migrations, and final review are left noted for Claude to handle. If they prefer to stay here, continue as usual; don't hand the task off or send their code without permission, and don't interrupt work in progress.",
                            ),
                        ));
                        return out;
                    }
                }
                if handoff {
                    let (cmd, cli) = match win {
                        Host::Antigravity => (CMD_GEMINI, "agy"),
                        Host::Claude => (CMD_CLAUDE, "claude"),
                    };
                    out.push_str(&fmt_for(
                        lang,
                        tx(
                            "El usuario permitió pasar trabajo a {} sin preguntar cada vez. Si la tarea es grande (varios archivos o trabajo largo), avísale primero en una línea que se la pasas a {} y por qué, y mándala en un solo prompt con: {}. En el plan dile que lo haga ella misma, sin pasarlo a otra IA. Lo mismo si lo que falta de una tarea a medias es grande, al terminar el paso en curso. Las tareas chicas hazlas tú: arrancar otra IA ya gasta. Tú planificas y revisas el resultado; seguridad, pagos, migraciones y lo que deba quedar abierto (servidores, emuladores) los haces tú. Si el código es de trabajo o de un cliente, o no lo sabes, pregúntale antes. Espera a que termine antes de dar la tarea por hecha. Si {} falla, no está instalado o no se permite ejecutarlo, no busques otra forma de lanzarlo: haz tú la tarea y dilo.",
                            "The user allowed handing work off to {} without asking each time. If the task is big (several files or long work), tell them first in one line that you are handing it to {} and why, and send it in a single prompt with: {}. In the plan, tell it to do the work itself without handing it off to another AI. Same if what remains of a task in progress is big, once the current step finishes. Do small tasks yourself: starting another AI already costs quota. You plan and review the result; handle security, payments, migrations, and anything that must stay open (servers, emulators) yourself. If the code is for work or a client, or you are unsure, ask first. Wait for it to finish before considering the task done. If {} fails, is not installed, or is not allowed to run, do not look for another way to launch it: do the task yourself and say so.",
                        ),
                        &[
                            ai_name.to_string(),
                            ai_name.to_string(),
                            cmd.to_string(),
                            cli.to_string(),
                        ],
                    ));
                    if reader != Reader::Other && !open_in_ag {
                        out.push(' ');
                        out.push_str(lang::pick_for(lang, already_handed));
                    }
                } else {
                    let ask = match win {
                        Host::Antigravity => tx(
                            "Si pide una tarea nueva y grande, pregúntale antes si prefiere hacerla con Gemini en Antigravity. No la pases ni envíes su código sin su permiso, y no interrumpas algo a medias.",
                            "If they ask for a big new task, ask first if they prefer to do it with Gemini in Antigravity. Don't hand it off or send their code without permission, and don't interrupt work in progress.",
                        ),
                        Host::Claude => tx(
                            "Si pide una tarea nueva y grande, pregúntale antes si prefiere hacerla con Claude Code. No la pases ni envíes su código sin su permiso, y no interrumpas algo a medias.",
                            "If they ask for a big new task, ask first if they prefer to do it with Claude Code. Don't hand it off or send their code without permission, and don't interrupt work in progress.",
                        ),
                    };
                    out.push_str(lang::pick_for(lang, ask));
                }
            }
        }
    }
    out
}

fn build_shared_content(
    paths: &Paths,
    settings: &Settings,
    consent: &Consent,
    lang: Lang,
    tz: &LocalTz,
    now_ms: i64,
) -> String {
    let Some(notice) = compute_notice(paths, settings, consent, lang, tz, now_ms) else {
        return format!(
            "{}\n",
            lang::pick_for(
                lang,
                tx("Sin datos recientes de cuotas.", "No recent quota data.")
            )
        );
    };
    let instr = build_instruction(Reader::Other, notice.key, settings, consent.handoff, lang);
    let local = tz.utc_ms_to_local(notice.oldest_at);
    let hhmm = format!("{:02}:{:02}", local.hour, local.minute);
    let date = local.day_key();
    let stamp = fmt_for(
        lang,
        tx(
            "Dato de las {} del {}. Si pasaron más de 30 minutos, ignóralo.",
            "Data from {} on {}. If more than 30 minutes have passed, ignore it.",
        ),
        &[hhmm, date],
    );
    format!("{}\n{}\n{}\n", notice.line, instr, stamp)
}

fn sync_shared_file_at(
    paths: &Paths,
    settings: &Settings,
    consent: &Consent,
    lang: Lang,
    tz: &LocalTz,
    now_ms: i64,
) {
    let path = shared_file(paths);
    if !consent.share_file {
        if path.exists() {
            remove_shared_file(paths);
        }
        return;
    }
    let content = build_shared_content(paths, settings, consent, lang, tz, now_ms);
    if fs::read_to_string(&path).ok().as_deref() == Some(content.as_str()) {
        return;
    }
    let _ = util::write_atomic(&path, content.as_bytes());
}

pub fn sync_shared_file(paths: &Paths, settings: &Settings, consent: &Consent, lang: Lang) {
    sync_shared_file_at(
        paths,
        settings,
        consent,
        lang,
        &LocalTz::current(),
        util::now_ms(),
    );
}

pub fn sync_shared_if_enabled() {
    if cfg!(test) {
        return;
    }
    let paths = Paths::resolve();
    let consent = crate::app::consent();
    if !consent.share_file {
        if shared_file(&paths).exists() {
            remove_shared_file(&paths);
        }
        return;
    }
    let settings = crate::app::settings();
    sync_shared_file(&paths, &settings, &consent, lang::current());
}

fn disable_both_reply(paths: &Paths, lang: Lang) -> &'static str {
    let r1 = set_enabled(paths, Host::Claude, false, Path::new(""));
    let r2 = set_enabled(paths, Host::Antigravity, false, Path::new(""));
    if r1.is_ok() && r2.is_ok() {
        lang::pick_for(
            lang,
            tx(
                "El usuario pidió no ver más el aviso de cuotas y ya está apagado. Confírmaselo en una línea, dile que se enciende en AI Quota Bar › Ajustes › Integraciones, y no vuelvas a mencionar las cuotas.",
                "The user asked to stop seeing the quota notice and it is now off. Confirm it in one line, tell them it can be turned back on in AI Quota Bar › Settings › Integrations, and don't mention quotas again.",
            ),
        )
    } else {
        lang::pick_for(
            lang,
            tx(
                "No se pudo apagar el aviso de cuotas. Dile al usuario que lo apague en AI Quota Bar › Ajustes › Integraciones.",
                "Could not turn off the quota notice. Tell the user to turn it off in AI Quota Bar › Settings › Integrations.",
            ),
        )
    }
}

fn format_claude_output(
    event: &str,
    system_message: Option<String>,
    additional_context: Option<String>,
) -> Option<String> {
    if system_message.is_none() && additional_context.is_none() {
        return None;
    }
    let mut obj = Map::new();
    if let Some(sm) = system_message {
        obj.insert("systemMessage".to_string(), Value::String(sm));
    }
    if let Some(ctx) = additional_context {
        obj.insert(
            "hookSpecificOutput".to_string(),
            json!({
                "hookEventName": event,
                "additionalContext": ctx,
            }),
        );
    }
    serde_json::to_string(&Value::Object(obj)).ok()
}

fn format_antigravity_output(msg: String) -> Option<String> {
    let val = json!({
        "injectSteps": [{
            "systemMessage": {
                "systemMessage": msg,
            }
        }]
    });
    serde_json::to_string(&val).ok()
}

#[allow(clippy::too_many_arguments)]
fn handle_hook(
    host: Host,
    stdin_text: &str,
    paths: &Paths,
    settings: &Settings,
    consent: &Consent,
    lang: Lang,
    tz: &LocalTz,
    now_ms: i64,
    claude_code_env: bool,
    cursor_env: bool,
) -> Option<String> {
    let text = stdin_text.strip_prefix('\u{feff}').unwrap_or(stdin_text);
    let Value::Object(obj) = serde_json::from_str::<Value>(text).ok()? else {
        return None;
    };

    match host {
        Host::Claude => {
            if cursor_env {
                return None;
            }
            let has_agent = obj.get("agent_id").is_some_and(|v| match v {
                Value::Null => false,
                Value::String(s) => !s.is_empty(),
                _ => true,
            });
            if has_agent {
                return None;
            }
            let event = obj.get("hook_event_name").and_then(|v| v.as_str())?;
            match event {
                "SessionStart" => {
                    let clean_id = sanitize_id(obj.get("session_id").and_then(|v| v.as_str())?);
                    if clean_id.is_empty() {
                        return None;
                    }
                    let notice = compute_notice(paths, settings, consent, lang, tz, now_ms)?;
                    let path = conv_state_path(paths, Host::Claude, &clean_id);
                    let prev = read_state(&path);
                    let source = obj.get("source").and_then(|v| v.as_str()).unwrap_or("");
                    let keep_seen = source == "compact"
                        && prev
                            .as_ref()
                            .is_some_and(|st| !st.pending && !is_change(&st.key, notice.key, settings));
                    if !keep_seen {
                        // SessionStart emite aunque falle el guardado de estado.
                        let _ = save_state(paths, &path, notice.key, true, now_ms);
                    }
                    let ctx = format!(
                        "{} {}",
                        notice.line,
                        build_instruction(
                            Reader::Claude,
                            notice.key,
                            settings,
                            consent.handoff,
                            lang
                        )
                    );
                    format_claude_output("SessionStart", None, Some(ctx))
                }
                "UserPromptSubmit" => {
                    if let Some(prompt) = obj.get("prompt").and_then(|v| v.as_str()) {
                        if is_disable_phrase(prompt) {
                            let reply = disable_both_reply(paths, lang).to_string();
                            return format_claude_output("UserPromptSubmit", None, Some(reply));
                        }
                    }
                    let clean_id = sanitize_id(obj.get("session_id").and_then(|v| v.as_str())?);
                    if clean_id.is_empty() {
                        return None;
                    }
                    let notice = compute_notice(paths, settings, consent, lang, tz, now_ms)?;
                    let path = conv_state_path(paths, Host::Claude, &clean_id);
                    let prev = read_state(&path);

                    let user_msg = format!("{} {}", notice.line, build_hint(lang));
                    let ctx_msg = format!(
                        "{} {}",
                        notice.line,
                        build_instruction(
                            Reader::Claude,
                            notice.key,
                            settings,
                            consent.handoff,
                            lang
                        )
                    );

                    match prev {
                        None => {
                            save_state(paths, &path, notice.key, false, now_ms).ok()?;
                            format_claude_output("UserPromptSubmit", Some(user_msg), Some(ctx_msg))
                        }
                        Some(st) if st.pending => {
                            let changed = is_change(&st.key, notice.key, settings);
                            let next_key = if notice.key == "sin" || notice.key == "sola" {
                                st.key.as_str()
                            } else {
                                notice.key
                            };
                            save_state(paths, &path, next_key, false, now_ms).ok()?;
                            let ctx = if changed { Some(ctx_msg) } else { None };
                            format_claude_output("UserPromptSubmit", Some(user_msg), ctx)
                        }
                        Some(st) => {
                            if !is_change(&st.key, notice.key, settings) {
                                return None;
                            }
                            save_state(paths, &path, notice.key, false, now_ms).ok()?;
                            format_claude_output("UserPromptSubmit", Some(user_msg), Some(ctx_msg))
                        }
                    }
                }
                _ => None,
            }
        }
        Host::Antigravity => {
            if claude_code_env {
                return None;
            }
            let conv_id = obj.get("conversationId").and_then(|v| v.as_str());
            if let Some(root_val) = obj.get("rootConversationId") {
                if let Some(root_id) = root_val.as_str().filter(|s| !s.is_empty()) {
                    if conv_id != Some(root_id) {
                        return None;
                    }
                } else if !root_val.is_null() {
                    return None;
                }
            }
            if let Some(inv) = obj.get("invocationNum") {
                if !inv.is_null() && inv.as_i64() != Some(0) {
                    return None;
                }
            }
            if let Some(input) = obj.get("lastUserInput").and_then(|v| v.as_str()) {
                if is_disable_phrase(input) {
                    let reply = disable_both_reply(paths, lang).to_string();
                    return format_antigravity_output(reply);
                }
            }
            let clean_id = sanitize_id(conv_id?);
            if clean_id.is_empty() {
                return None;
            }
            let notice = compute_notice(paths, settings, consent, lang, tz, now_ms)?;
            let path = conv_state_path(paths, Host::Antigravity, &clean_id);
            let prev = read_state(&path);
            if let Some(st) = prev {
                if !is_change(&st.key, notice.key, settings) {
                    return None;
                }
            }
            save_state(paths, &path, notice.key, false, now_ms).ok()?;
            let msg = format!(
                "{} {}",
                notice.line,
                build_instruction(
                    Reader::Antigravity,
                    notice.key,
                    settings,
                    consent.handoff,
                    lang
                )
            );
            format_antigravity_output(msg)
        }
    }
}

fn read_stdin_bounded() -> Option<String> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 8192];
        let mut stdin = io::stdin().lock();
        loop {
            match stdin.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    let take = n.min(MAX_STDIN_BYTES.saturating_sub(buf.len()));
                    buf.extend_from_slice(&chunk[..take]);
                    if buf.len() >= MAX_STDIN_BYTES {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        let _ = tx.send(buf);
    });
    match rx.recv_timeout(STDIN_TIMEOUT) {
        Ok(bytes) => String::from_utf8(bytes).ok(),
        Err(_) => std::process::exit(0),
    }
}

pub fn run_hook(host_arg: Option<&str>) {
    let host = match host_arg {
        Some("claude") => Host::Claude,
        Some("antigravity") => Host::Antigravity,
        _ => return,
    };
    let Some(stdin_text) = read_stdin_bounded() else {
        return;
    };
    let paths = Paths::resolve();
    let settings = Settings::load(&paths.file("settings.json"));
    let consent = Consent::load(&paths);
    lang::apply(&settings.language);
    let ui_lang = lang::current();
    let tz = LocalTz::current();
    let now_ms = util::now_ms();
    let claude_code_env = std::env::var("CLAUDECODE").ok().as_deref() == Some("1");
    let cursor_env = std::env::var_os("CURSOR_VERSION").is_some_and(|v| !v.is_empty());

    if let Some(out) = handle_hook(
        host,
        &stdin_text,
        &paths,
        &settings,
        &consent,
        ui_lang,
        &tz,
        now_ms,
        claude_code_env,
        cursor_env,
    ) {
        let mut stdout = io::stdout().lock();
        let _ = stdout.write_all(out.as_bytes());
        let _ = stdout.write_all(b"\n");
        let _ = stdout.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQ: AtomicU64 = AtomicU64::new(0);

    struct TempEnv {
        root: PathBuf,
        paths: Paths,
    }

    impl TempEnv {
        fn new(tag: &str) -> Self {
            let id = SEQ.fetch_add(1, Ordering::Relaxed);
            let pid = std::process::id();
            let root = std::env::temp_dir().join(format!("aqb-ainotice-{tag}-{pid}-{id}"));
            let _ = fs::remove_dir_all(&root);
            let conf = root.join("conf");
            let claude_dir = root.join(".claude");
            let gemini_root = root.join(".gemini");
            fs::create_dir_all(&conf).unwrap();
            fs::create_dir_all(&claude_dir).unwrap();
            fs::create_dir_all(&gemini_root).unwrap();
            let paths = Paths {
                conf: conf.clone(),
                legacy_csharp_conf: root.join("legacy1"),
                legacy_main_conf: root.join("legacy2"),
                claude_dir,
                claude_json: root.join(".claude.json"),
                gemini_dirs: Vec::new(),
                gemini_root,
            };
            Self { root, paths }
        }

        fn write_claude_cache(
            &self,
            at: i64,
            used_5h: f64,
            used_week: f64,
            reset_iso: Option<&str>,
            email: Option<&str>,
        ) {
            let reset_val = match reset_iso {
                Some(s) => Value::String(s.to_string()),
                None => Value::Null,
            };
            let v = json!({
                "at": at,
                "email": email,
                "usage": {
                    "five_hour": { "utilization": used_5h, "resets_at": null },
                    "seven_day": { "utilization": used_week, "resets_at": reset_val }
                }
            });
            fs::write(
                self.paths.file("plan-cache.json"),
                serde_json::to_vec(&v).unwrap(),
            )
            .unwrap();
        }

        fn write_gemini_cache(&self, at: i64, used_5h: f64, used_week: f64, reset_ms: Option<i64>) {
            let v = json!({
                "at": at,
                "limits": {
                    "gemini_5h": { "used_pct": used_5h, "reset_at": null },
                    "gemini_weekly": { "used_pct": used_week, "reset_at": reset_ms }
                }
            });
            fs::write(
                self.paths.file("gemini-cache.json"),
                serde_json::to_vec(&v).unwrap(),
            )
            .unwrap();
        }
    }

    impl Drop for TempEnv {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn full_consent() -> Consent {
        Consent {
            usage: true,
            account: true,
            plan: true,
            gemini: true,
            names: false,
            handoff: false,
            share_file: false,
        }
    }

    // --- Pruebas de 1a (instalar y quitar) ---

    #[test]
    fn install_missing_file_creates_and_remove_cleans_up() {
        let env = TempEnv::new("missing");
        let exe = Path::new(r"C:\Apps\AIQuotaBar\AIQuotaBar.exe");

        for host in [Host::Claude, Host::Antigravity] {
            assert!(available(&env.paths, host));
            assert!(!is_enabled(&env.paths, host));
            // Desactivar archivo ausente no hace nada ni falla.
            set_enabled(&env.paths, host, false, exe).unwrap();
            assert!(!config_file(&env.paths, host).exists());

            set_enabled(&env.paths, host, true, exe).unwrap();
            assert!(is_enabled(&env.paths, host));
            assert!(config_file(&env.paths, host).is_file());
            // Archivo nuevo no genera .bak.
            let mut bak = config_file(&env.paths, host).into_os_string();
            bak.push(".aiquotabar.bak");
            assert!(!PathBuf::from(bak).exists());

            set_enabled(&env.paths, host, false, exe).unwrap();
            assert!(!is_enabled(&env.paths, host));
            let val: Value =
                serde_json::from_str(&fs::read_to_string(config_file(&env.paths, host)).unwrap())
                    .unwrap();
            assert_eq!(val, json!({}));
        }
    }

    #[test]
    fn unavailable_host_returns_not_found() {
        let env = TempEnv::new("unavail");
        fs::remove_dir_all(&env.paths.claude_dir).unwrap();
        fs::remove_dir_all(&env.paths.gemini_root).unwrap();
        let exe = Path::new(r"C:\Apps\AIQuotaBar.exe");
        for host in [Host::Claude, Host::Antigravity] {
            assert!(!available(&env.paths, host));
            let err = set_enabled(&env.paths, host, true, exe).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::NotFound);
        }
    }

    #[test]
    fn preserves_foreign_hooks_key_order_backup_and_is_idempotent() {
        let env = TempEnv::new("foreign");
        let claude_file = config_file(&env.paths, Host::Claude);
        let original = concat!(
            "{\n",
            "  \"zeta\": 1,\n",
            "  \"hooks\": {\n",
            "    \"PreToolUse\": [],\n",
            "    \"SessionStart\": [\n",
            "      {\n",
            "        \"hooks\": [\n",
            "          {\n",
            "            \"type\": \"command\",\n",
            "            \"command\": \"echo hola\"\n",
            "          }\n",
            "        ]\n",
            "      }\n",
            "    ]\n",
            "  },\n",
            "  \"alfa\": true\n",
            "}\n"
        );
        fs::write(&claude_file, original).unwrap();
        let orig_val: Value = serde_json::from_str(original).unwrap();
        let orig_ser = serde_json::to_string(&orig_val).unwrap();

        let old_exe = Path::new(r"C:\Old\AIQuotaBar.exe");
        let new_exe = Path::new(r"C:\New\AIQuotaBar.exe");

        // Instala ruta vieja y crea .bak.
        set_enabled(&env.paths, Host::Claude, true, old_exe).unwrap();
        assert!(is_enabled(&env.paths, Host::Claude));
        let mut bak = claude_file.clone().into_os_string();
        bak.push(".aiquotabar.bak");
        let bak_path = PathBuf::from(bak);
        assert!(bak_path.is_file());
        assert_eq!(fs::read_to_string(&bak_path).unwrap(), original);

        // Idempotente: volver a activar con la misma ruta no duplica ni reescribe.
        let mtime_before = fs::metadata(&claude_file).unwrap().modified().unwrap();
        set_enabled(&env.paths, Host::Claude, true, old_exe).unwrap();
        let mtime_after = fs::metadata(&claude_file).unwrap().modified().unwrap();
        assert_eq!(mtime_before, mtime_after);

        // Ruta nueva reemplaza la vieja sin duplicar.
        set_enabled(&env.paths, Host::Claude, true, new_exe).unwrap();
        let mid_txt = fs::read_to_string(&claude_file).unwrap();
        assert!(!mid_txt.contains("Old/AIQuotaBar.exe"));
        assert!(mid_txt.contains("C:/New/AIQuotaBar.exe"));
        let mid_val: Value = serde_json::from_str(&mid_txt).unwrap();
        assert_eq!(mid_val["hooks"]["SessionStart"].as_array().unwrap().len(), 2);

        // Quitar deja exactamente el JSON original (Value y orden de claves, incluido PreToolUse vacío).
        set_enabled(&env.paths, Host::Claude, false, new_exe).unwrap();
        assert!(!is_enabled(&env.paths, Host::Claude));
        let after_val: Value =
            serde_json::from_str(&fs::read_to_string(&claude_file).unwrap()).unwrap();
        assert_eq!(after_val, orig_val);
        assert_eq!(serde_json::to_string(&after_val).unwrap(), orig_ser);
    }

    #[test]
    fn antigravity_spaces_in_path_and_key_order_preserved() {
        let env = TempEnv::new("ag-spaces");
        let ag_file = config_file(&env.paths, Host::Antigravity);
        fs::create_dir_all(ag_file.parent().unwrap()).unwrap();
        let original = "{\n  \"z-other\": {\n    \"PreInvocation\": []\n  },\n  \"a-first\": 1\n}\n";
        fs::write(&ag_file, original).unwrap();
        let orig_val: Value = serde_json::from_str(original).unwrap();
        let orig_ser = serde_json::to_string(&orig_val).unwrap();

        let exe_spaces = Path::new(r"C:\Program Files\AI Quota Bar\AIQuotaBar.exe");
        set_enabled(&env.paths, Host::Antigravity, true, exe_spaces).unwrap();
        assert!(is_enabled(&env.paths, Host::Antigravity));
        let txt = fs::read_to_string(&ag_file).unwrap();
        let val: Value = serde_json::from_str(&txt).unwrap();
        assert_eq!(
            val["ai-quota-bar"]["PreInvocation"][0]["command"].as_str(),
            Some(r#""C:\Program Files\AI Quota Bar\AIQuotaBar.exe" --hook antigravity"#)
        );

        // Sin espacios: sin comillas.
        let exe_nospace = Path::new(r"C:\Apps\AIQuotaBar.exe");
        set_enabled(&env.paths, Host::Antigravity, true, exe_nospace).unwrap();
        let val2: Value =
            serde_json::from_str(&fs::read_to_string(&ag_file).unwrap()).unwrap();
        assert_eq!(
            val2["ai-quota-bar"]["PreInvocation"][0]["command"].as_str(),
            Some(r"C:\Apps\AIQuotaBar.exe --hook antigravity")
        );

        // Al quitar vuelve al JSON y orden originales.
        set_enabled(&env.paths, Host::Antigravity, false, exe_nospace).unwrap();
        let after: Value =
            serde_json::from_str(&fs::read_to_string(&ag_file).unwrap()).unwrap();
        assert_eq!(after, orig_val);
        assert_eq!(serde_json::to_string(&after).unwrap(), orig_ser);
    }

    #[test]
    fn corrupt_json_returns_invalid_data_and_leaves_file_untouched() {
        let env = TempEnv::new("corrupt");
        let claude_file = config_file(&env.paths, Host::Claude);
        let bad = "{ roto";
        fs::write(&claude_file, bad).unwrap();
        let err = set_enabled(&env.paths, Host::Claude, true, Path::new(r"C:\a\AIQuotaBar.exe"))
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert_eq!(fs::read_to_string(&claude_file).unwrap(), bad);

        // hooks de tipo inesperado tampoco se toca.
        let bad_hooks = r#"{"hooks": "mal"}"#;
        fs::write(&claude_file, bad_hooks).unwrap();
        let err = set_enabled(&env.paths, Host::Claude, true, Path::new(r"C:\a\AIQuotaBar.exe"))
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert_eq!(fs::read_to_string(&claude_file).unwrap(), bad_hooks);
    }

    // --- Pruebas de 1b (línea y comparaciones) ---

    #[test]
    fn compute_line_example_gemini_mucho_and_no_email_leak() {
        let env = TempEnv::new("gemini-mucho");
        let tz = LocalTz::current();
        let now = util::parse_iso_ms("2026-12-29T17:00:00Z").unwrap();
        let c_reset = now + (2.12 * DAY_MS) as i64;
        let g_reset = now + (1.2 * DAY_MS) as i64;
        env.write_claude_cache(
            now - 60_000,
            20.0,
            86.0,
            Some(&util::format_iso_utc(c_reset)),
            Some("secreto@ejemplo.com"),
        );
        env.write_gemini_cache(now - 60_000, 10.0, 26.0, Some(g_reset));

        let s = Settings::default();
        let c = full_consent();
        let n = compute_notice(&env.paths, &s, &c, Lang::Es, &tz, now).unwrap();
        assert_eq!(n.key, "gemini-mucho");
        assert!(n.line.contains("Claude queda 14 %, renueva "));
        assert!(n.line.contains("(6 %/día)."));
        assert!(n.line.contains("Gemini queda 74 %, renueva "));
        assert!(n.line.contains("(61 %/día)."));
        assert!(n
            .line
            .ends_with("Conviene mucho Gemini: a Claude le queda poco para lo que falta de semana."));
        assert!(!n.line.contains("secreto@ejemplo.com"));
    }

    #[test]
    fn compute_line_even_brakes_claude_stale_absent_none_and_past_reset() {
        let env = TempEnv::new("cases");
        let tz = LocalTz::current();
        let now = util::parse_iso_ms("2026-12-29T17:00:00Z").unwrap();
        let r3d = now + (3.0 * DAY_MS) as i64;
        let r3d_iso = util::format_iso_utc(r3d);
        let s = Settings::default();
        let c = full_consent();

        // Parejas.
        env.write_claude_cache(now, 50.0, 50.0, Some(&r3d_iso), None);
        env.write_gemini_cache(now, 50.0, 50.0, Some(r3d));
        let n = compute_notice(&env.paths, &s, &c, Lang::Es, &tz, now).unwrap();
        assert_eq!(n.key, "parejas");

        // Freno Gemini ganando Gemini.
        env.write_claude_cache(now, 10.0, 90.0, Some(&r3d_iso), None);
        env.write_gemini_cache(now, 90.0, 20.0, Some(r3d));
        let n = compute_notice(&env.paths, &s, &c, Lang::Es, &tz, now).unwrap();
        assert_eq!(n.key, "gemini-freno");

        // Gana Claude sin freno, Gemini con freno -> claude+f.
        env.write_claude_cache(now, 10.0, 20.0, Some(&r3d_iso), None);
        env.write_gemini_cache(now, 10.0, 82.0, Some(r3d));
        let n = compute_notice(&env.paths, &s, &c, Lang::Es, &tz, now).unwrap();
        assert_eq!(n.key, "claude+f");
        assert!(n.line.contains("Gemini está casi sin cupo"));

        // Gana Claude con freno propio.
        env.write_claude_cache(now, 88.0, 20.0, Some(&r3d_iso), None);
        env.write_gemini_cache(now, 10.0, 70.0, Some(r3d));
        let n = compute_notice(&env.paths, &s, &c, Lang::Es, &tz, now).unwrap();
        assert_eq!(n.key, "claude-freno");

        // Renovación ya pasada -> 100 % recién renovada.
        let past = now - 3_600_000;
        env.write_claude_cache(now, 50.0, 90.0, Some(&util::format_iso_utc(past)), None);
        env.write_gemini_cache(now, 10.0, 60.0, Some(r3d));
        let n = compute_notice(&env.paths, &s, &c, Lang::Es, &tz, now).unwrap();
        assert!(n.line.contains("Claude queda 100 %, recién renovada."));

        // Una vieja -> "sin".
        env.write_claude_cache(now - 9 * 3_600_000, 10.0, 20.0, Some(&r3d_iso), None);
        env.write_gemini_cache(now, 10.0, 20.0, Some(r3d));
        let n = compute_notice(&env.paths, &s, &c, Lang::Es, &tz, now).unwrap();
        assert_eq!(n.key, "sin");
        assert!(n.line.contains("Claude: dato de hace 9 h."));
        assert!(n.line.contains("falta un dato reciente de Claude"));

        // Una ausente -> "sola" sin nombrar a la ausente.
        fs::remove_file(env.paths.file("plan-cache.json")).unwrap();
        let n = compute_notice(&env.paths, &s, &c, Lang::Es, &tz, now).unwrap();
        assert_eq!(n.key, "sola");
        assert!(!n.line.contains("Claude"));

        // Ninguna Ok -> None.
        fs::remove_file(env.paths.file("gemini-cache.json")).unwrap();
        assert!(compute_notice(&env.paths, &s, &c, Lang::Es, &tz, now).is_none());
    }

    // --- Pruebas de 1c y 1d (flujo de hooks y frase de apagar) ---

    #[test]
    fn claude_hook_sequence_compact_and_agent_id() {
        let env = TempEnv::new("claude-seq");
        let tz = LocalTz::current();
        let now = util::parse_iso_ms("2026-12-29T17:00:00Z").unwrap();
        let r3d = now + (3.0 * DAY_MS) as i64;
        let r3d_iso = util::format_iso_utc(r3d);
        let s = Settings::default();
        let c = full_consent();

        // Inicialmente gana Gemini.
        env.write_claude_cache(now, 10.0, 70.0, Some(&r3d_iso), None);
        env.write_gemini_cache(now, 10.0, 20.0, Some(r3d));

        // Con agent_id -> callado.
        let sub = json!({
            "hook_event_name": "SessionStart",
            "session_id": "s1",
            "agent_id": "sub-1"
        })
        .to_string();
        assert!(handle_hook(Host::Claude, &sub, &env.paths, &s, &c, Lang::Es, &tz, now, false, false).is_none());

        // 1. SessionStart -> solo additionalContext, guarda pending.
        let start = json!({
            "hook_event_name": "SessionStart",
            "session_id": "s1"
        })
        .to_string();
        // Con CURSOR_VERSION -> callado en Claude.
        assert!(handle_hook(Host::Claude, &start, &env.paths, &s, &c, Lang::Es, &tz, now, false, true).is_none());
        let out1 = handle_hook(Host::Claude, &start, &env.paths, &s, &c, Lang::Es, &tz, now, false, false).unwrap();
        let v1: Value = serde_json::from_str(&out1).unwrap();
        assert!(v1.get("systemMessage").is_none());
        let ctx1 = v1["hookSpecificOutput"]["additionalContext"].as_str().unwrap();
        assert!(ctx1.contains("Conviene Gemini."));
        assert!(ctx1.contains("Gemini en Antigravity"));

        // 2. Primer mensaje -> solo systemMessage (el modelo ya lo vio), quita pending.
        let prompt = json!({
            "hook_event_name": "UserPromptSubmit",
            "session_id": "s1",
            "prompt": "hola"
        })
        .to_string();
        let out2 = handle_hook(Host::Claude, &prompt, &env.paths, &s, &c, Lang::Es, &tz, now, false, false).unwrap();
        let v2: Value = serde_json::from_str(&out2).unwrap();
        assert!(v2["systemMessage"].as_str().unwrap().contains("no volver a mostrar"));
        assert!(v2.get("hookSpecificOutput").is_none());

        // 3. Segundo mensaje sin cambio -> callado.
        assert!(handle_hook(Host::Claude, &prompt, &env.paths, &s, &c, Lang::Es, &tz, now, false, false).is_none());

        // 4. Cambio de clave (ahora gana Claude) -> emite a ambos.
        env.write_claude_cache(now, 10.0, 10.0, Some(&r3d_iso), None);
        env.write_gemini_cache(now, 10.0, 70.0, Some(r3d));
        let out4 = handle_hook(Host::Claude, &prompt, &env.paths, &s, &c, Lang::Es, &tz, now, false, false).unwrap();
        let v4: Value = serde_json::from_str(&out4).unwrap();
        assert!(v4["systemMessage"].as_str().unwrap().contains("Conviene Claude."));
        assert!(v4["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap()
            .contains("Conviene Claude."));

        // 5. SessionStart con source "compact" sin cambio -> emite additionalContext, NO marca pending.
        let compact = json!({
            "hook_event_name": "SessionStart",
            "session_id": "s1",
            "source": "compact"
        })
        .to_string();
        let out5 = handle_hook(Host::Claude, &compact, &env.paths, &s, &c, Lang::Es, &tz, now, false, false).unwrap();
        let v5: Value = serde_json::from_str(&out5).unwrap();
        assert!(v5["hookSpecificOutput"]["additionalContext"].is_string());
        // Siguiente mensaje sigue callado porque el usuario ya vio "claude".
        assert!(handle_hook(Host::Claude, &prompt, &env.paths, &s, &c, Lang::Es, &tz, now, false, false).is_none());
    }

    #[test]
    fn antigravity_hook_first_next_subconv_invocation_claudecode_and_garbage() {
        let env = TempEnv::new("ag-seq");
        let tz = LocalTz::current();
        let now = util::parse_iso_ms("2026-12-29T17:00:00Z").unwrap();
        let r3d = now + (3.0 * DAY_MS) as i64;
        env.write_claude_cache(now, 10.0, 10.0, Some(&util::format_iso_utc(r3d)), None);
        env.write_gemini_cache(now, 10.0, 70.0, Some(r3d));
        let s = Settings::default();
        let c = full_consent();

        let first = json!({
            "conversationId": "c1",
            "rootConversationId": "c1",
            "invocationNum": 0,
            "lastUserInput": "hola"
        })
        .to_string();

        // Con CLAUDECODE=1 -> callado.
        assert!(handle_hook(Host::Antigravity, &first, &env.paths, &s, &c, Lang::Es, &tz, now, true, false).is_none());
        // Subconversación -> callado.
        let sub = json!({
            "conversationId": "c2",
            "rootConversationId": "c1",
            "invocationNum": 0
        })
        .to_string();
        assert!(handle_hook(Host::Antigravity, &sub, &env.paths, &s, &c, Lang::Es, &tz, now, false, false).is_none());
        // invocationNum != 0 -> callado.
        let inv1 = json!({
            "conversationId": "c1",
            "invocationNum": 1
        })
        .to_string();
        assert!(handle_hook(Host::Antigravity, &inv1, &env.paths, &s, &c, Lang::Es, &tz, now, false, false).is_none());
        // Entrada basura -> callado.
        assert!(handle_hook(Host::Antigravity, "no es json", &env.paths, &s, &c, Lang::Es, &tz, now, false, false).is_none());

        // Primera vez -> emite con sugerencia de Claude Code.
        let out = handle_hook(Host::Antigravity, &first, &env.paths, &s, &c, Lang::Es, &tz, now, false, false).unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        let msg = v["injectSteps"][0]["systemMessage"]["systemMessage"]
            .as_str()
            .unwrap();
        assert!(msg.contains("Conviene Claude."));
        assert!(msg.contains("Claude Code"));

        // Segunda vez sin cambio -> callado.
        assert!(handle_hook(Host::Antigravity, &first, &env.paths, &s, &c, Lang::Es, &tz, now, false, false).is_none());
    }

    #[test]
    fn disable_phrase_matches_es_en_and_ja_and_turns_both_off() {
        let env = TempEnv::new("disable");
        let tz = LocalTz::current();
        let now = util::parse_iso_ms("2026-12-29T17:00:00Z").unwrap();
        let exe = Path::new(r"C:\Apps\AIQuotaBar.exe");
        let s = Settings::default();
        let c = full_consent();

        let ja_phrase = lang::pick_for(Lang::Ja, DISABLE_PHRASE);
        assert!(is_disable_phrase("  «¡No volver a mostrar!» "));
        assert!(is_disable_phrase("“Don’t show again.”"));
        assert!(is_disable_phrase(&format!("「{}」", ja_phrase)));
        assert!(is_disable_phrase(&format!("「{}。」", ja_phrase)));
        assert!(is_disable_phrase(&format!("『{}』", ja_phrase)));
        assert!(is_disable_phrase("‹No volver a mostrar›"));
        assert!(is_disable_phrase("‘don’t show again’"));
        assert!(is_disable_phrase(&format!("{}。", ja_phrase)));
        assert!(is_disable_phrase(&format!("{}！", ja_phrase)));
        assert!(!is_disable_phrase("no volver a mostrar?"));
        assert!(!is_disable_phrase("no volver a mostrar por favor ahora"));

        set_enabled(&env.paths, Host::Claude, true, exe).unwrap();
        set_enabled(&env.paths, Host::Antigravity, true, exe).unwrap();
        assert!(is_enabled(&env.paths, Host::Claude));
        assert!(is_enabled(&env.paths, Host::Antigravity));

        let payload = json!({
            "hook_event_name": "UserPromptSubmit",
            "session_id": "s1",
            "prompt": "“Don’t show again!”"
        })
        .to_string();
        let out = handle_hook(Host::Claude, &payload, &env.paths, &s, &c, Lang::Es, &tz, now, false, false).unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        assert!(v["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap()
            .contains("ya está apagado"));
        assert!(!is_enabled(&env.paths, Host::Claude));
        assert!(!is_enabled(&env.paths, Host::Antigravity));
    }

    #[test]
    fn wrong_exe_name_returns_invalid_input_without_touching_file() {
        let env = TempEnv::new("wrong-exe");
        let claude_file = config_file(&env.paths, Host::Claude);
        let original = "{\n  \"keep\": 1\n}\n";
        fs::write(&claude_file, original).unwrap();

        let bad_exe = Path::new(r"C:\Temp\otro.exe");
        let err = set_enabled(&env.paths, Host::Claude, true, bad_exe).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        assert_eq!(fs::read_to_string(&claude_file).unwrap(), original);
        assert!(!is_enabled(&env.paths, Host::Claude));

        // Archivo ausente en Antigravity tampoco se crea.
        let err_ag = set_enabled(&env.paths, Host::Antigravity, true, bad_exe).unwrap_err();
        assert_eq!(err_ag.kind(), io::ErrorKind::InvalidInput);
        assert!(!config_file(&env.paths, Host::Antigravity).exists());
    }

    #[test]
    fn refresh_paths_updates_only_enabled_preserves_order_and_keeps_original_backup() {
        let env = TempEnv::new("refresh-paths");
        let claude_file = config_file(&env.paths, Host::Claude);
        let pre_app = "{\n  \"theme\": \"dark\"\n}\n";
        fs::write(&claude_file, pre_app).unwrap();

        let old_exe = Path::new(r"C:\Old\AIQuotaBar.exe");
        let new_exe = Path::new(r"C:\New\AIQuotaBar.exe");

        // Activar solo Claude (Antigravity sigue apagado): crea .bak con el original previo.
        set_enabled(&env.paths, Host::Claude, true, old_exe).unwrap();
        let mut bak = claude_file.clone().into_os_string();
        bak.push(".aiquotabar.bak");
        let bak_path = PathBuf::from(bak);
        assert_eq!(fs::read_to_string(&bak_path).unwrap(), pre_app);

        // refresh_paths actualiza Claude a new_exe, no activa Antigravity, y NO sobrescribe .bak.
        refresh_paths(&env.paths, new_exe);
        assert!(is_enabled(&env.paths, Host::Claude));
        assert!(!is_enabled(&env.paths, Host::Antigravity));
        assert!(fs::read_to_string(&claude_file)
            .unwrap()
            .contains("C:/New/AIQuotaBar.exe"));
        assert_eq!(fs::read_to_string(&bak_path).unwrap(), pre_app);

        // Agregar un hook ajeno DETRÁS del nuestro en SessionStart y verificar que refresh_paths no lo mueve ni reescribe.
        let mut val: Value =
            serde_json::from_str(&fs::read_to_string(&claude_file).unwrap()).unwrap();
        val["hooks"]["SessionStart"]
            .as_array_mut()
            .unwrap()
            .push(json!({"hooks": [{"type": "command", "command": "echo after"}]}));
        let with_after = serde_json::to_string_pretty(&val).unwrap() + "\n";
        fs::write(&claude_file, &with_after).unwrap();
        let mtime_before = fs::metadata(&claude_file).unwrap().modified().unwrap();

        refresh_paths(&env.paths, new_exe);
        assert_eq!(fs::read_to_string(&claude_file).unwrap(), with_after);
        assert_eq!(
            fs::metadata(&claude_file).unwrap().modified().unwrap(),
            mtime_before
        );

        // Igual en Antigravity: hook ajeno detrás no se reordena cuando ya coincide la ruta.
        let ag_file = config_file(&env.paths, Host::Antigravity);
        set_enabled(&env.paths, Host::Antigravity, true, new_exe).unwrap();
        let mut ag_val: Value =
            serde_json::from_str(&fs::read_to_string(&ag_file).unwrap()).unwrap();
        ag_val[ANTIGRAVITY_KEY][ANTIGRAVITY_EVENT]
            .as_array_mut()
            .unwrap()
            .push(json!({"command": "echo other", "timeout": 5}));
        let ag_with_after = serde_json::to_string_pretty(&ag_val).unwrap() + "\n";
        fs::write(&ag_file, &ag_with_after).unwrap();
        refresh_paths(&env.paths, new_exe);
        assert_eq!(fs::read_to_string(&ag_file).unwrap(), ag_with_after);

        // Desactivar tampoco sobrescribe .bak.
        set_enabled(&env.paths, Host::Claude, false, new_exe).unwrap();
        assert_eq!(fs::read_to_string(&bak_path).unwrap(), pre_app);
    }

    #[test]
    fn bom_in_settings_json_is_accepted_by_enable_check_and_disable() {
        let env = TempEnv::new("bom");
        let claude_file = config_file(&env.paths, Host::Claude);
        let with_bom = "\u{feff}{\n  \"alpha\": 1\n}\n";
        fs::write(&claude_file, with_bom.as_bytes()).unwrap();

        let exe = Path::new(r"C:\Apps\AIQuotaBar.exe");
        assert!(!is_enabled(&env.paths, Host::Claude));
        set_enabled(&env.paths, Host::Claude, true, exe).unwrap();
        assert!(is_enabled(&env.paths, Host::Claude));

        // Re-escribe con BOM y confirma que is_enabled y desactivar siguen funcionando.
        let enabled_txt = fs::read_to_string(&claude_file).unwrap();
        fs::write(&claude_file, format!("\u{feff}{enabled_txt}").as_bytes()).unwrap();
        assert!(is_enabled(&env.paths, Host::Claude));
        set_enabled(&env.paths, Host::Claude, false, exe).unwrap();
        assert!(!is_enabled(&env.paths, Host::Claude));
    }

    #[test]
    fn ai_change_false_does_not_repeat_and_pending_sin_keeps_prev_key_and_5h_brake() {
        let env = TempEnv::new("change-pending-5h");
        let tz = LocalTz::current();
        let now = util::parse_iso_ms("2026-12-29T17:00:00Z").unwrap();
        let r3d = now + (3.0 * DAY_MS) as i64;
        let r3d_iso = util::format_iso_utc(r3d);
        let c = full_consent();

        // Freno por 5 h: semanal baja (20 %) pero 5 h >= 85 %.
        let s_on = Settings::default();
        env.write_claude_cache(now, 85.0, 20.0, Some(&r3d_iso), None);
        env.write_gemini_cache(now, 10.0, 70.0, Some(r3d));
        let n_c = compute_notice(&env.paths, &s_on, &c, Lang::Es, &tz, now).unwrap();
        assert_eq!(n_c.key, "claude-freno");

        env.write_claude_cache(now, 10.0, 70.0, Some(&r3d_iso), None);
        env.write_gemini_cache(now, 86.0, 20.0, Some(r3d));
        let n_g = compute_notice(&env.paths, &s_on, &c, Lang::Es, &tz, now).unwrap();
        assert_eq!(n_g.key, "gemini-freno");

        // ai_change = false no repite aunque cambie la clave.
        let mut s_no_change = Settings::default();
        s_no_change.ai_change = false;
        env.write_claude_cache(now, 10.0, 70.0, Some(&r3d_iso), None);
        env.write_gemini_cache(now, 10.0, 20.0, Some(r3d));
        let p_ag = json!({"conversationId": "c1", "invocationNum": 0}).to_string();
        assert!(
            handle_hook(Host::Antigravity, &p_ag, &env.paths, &s_no_change, &c, Lang::Es, &tz, now, false, false)
                .is_some()
        );
        env.write_claude_cache(now, 10.0, 10.0, Some(&r3d_iso), None);
        env.write_gemini_cache(now, 10.0, 70.0, Some(r3d));
        assert!(
            handle_hook(Host::Antigravity, &p_ag, &env.paths, &s_no_change, &c, Lang::Es, &tz, now, false, false)
                .is_none()
        );

        // Pendiente ("gemini") seguido de clave "sin" conserva la clave previa ("gemini").
        env.write_claude_cache(now, 10.0, 70.0, Some(&r3d_iso), None);
        env.write_gemini_cache(now, 10.0, 20.0, Some(r3d));
        let start = json!({"hook_event_name": "SessionStart", "session_id": "s-pend"}).to_string();
        assert!(
            handle_hook(Host::Claude, &start, &env.paths, &s_on, &c, Lang::Es, &tz, now, false, false)
                .is_some()
        );
        // Caché de Gemini queda vieja -> clave "sin".
        env.write_gemini_cache(now - 2 * 3_600_000, 10.0, 20.0, Some(r3d));
        let prompt = json!({
            "hook_event_name": "UserPromptSubmit",
            "session_id": "s-pend",
            "prompt": "hola"
        })
        .to_string();
        let out_pend =
            handle_hook(Host::Claude, &prompt, &env.paths, &s_on, &c, Lang::Es, &tz, now, false, false)
                .unwrap();
        let vp: Value = serde_json::from_str(&out_pend).unwrap();
        assert!(vp.get("systemMessage").is_some());
        assert!(vp.get("hookSpecificOutput").is_none());
        let st = read_state(&conv_state_path(&env.paths, Host::Claude, "s-pend")).unwrap();
        assert_eq!(st.key, "gemini");
        assert!(!st.pending);
    }

    #[test]
    fn consent_revoke_removes_hooks_state_and_shared_file_in_temp_paths() {
        let env = TempEnv::new("revoke");
        let exe = Path::new(r"C:\Apps\AIQuotaBar.exe");
        set_enabled(&env.paths, Host::Claude, true, exe).unwrap();
        set_enabled(&env.paths, Host::Antigravity, true, exe).unwrap();
        let st_path = conv_state_path(&env.paths, Host::Claude, "s1");
        save_state(&env.paths, &st_path, "gemini", false, 1_000_000).unwrap();
        let mut c = full_consent();
        c.share_file = true;
        sync_shared_file_at(&env.paths, &Settings::default(), &c, Lang::Es, &LocalTz::current(), 1_000_000);
        assert!(is_enabled(&env.paths, Host::Claude));
        assert!(is_enabled(&env.paths, Host::Antigravity));
        assert!(st_path.is_file());
        assert!(shared_file(&env.paths).is_file());

        Consent::revoke(&env.paths);
        assert!(!is_enabled(&env.paths, Host::Claude));
        assert!(!is_enabled(&env.paths, Host::Antigravity));
        assert!(!state_dir(&env.paths).exists());
        assert!(!shared_file(&env.paths).exists());
    }

    #[test]
    fn instruction_matrix_host_key_and_handoff() {
        let s_on = Settings::default();
        let mut s_off = Settings::default();
        s_off.ai_advice = false;
        let base = "Díselo al usuario en una línea antes de responder.";

        // Claude host: con gemini a secas pregunta o delega normal.
        {
            let ask = build_instruction(Reader::Claude, "gemini", &s_on, false, Lang::Es);
            let dir = build_instruction(Reader::Claude, "gemini", &s_on, true, Lang::Es);
            assert!(ask.contains("Gemini en Antigravity"));
            assert!(!ask.contains("abra en Antigravity"));
            assert!(!ask.contains("agy -p"));
            assert!(!ask.contains("Si tú eres"));
            assert!(dir.contains(CMD_GEMINI));
            assert!(dir.contains("Si la tarea es grande (varios archivos o trabajo largo)"));
            assert!(dir.contains("Las tareas chicas hazlas tú: arrancar otra IA ya gasta."));
            assert!(dir.contains("sin pasarlo a otra IA"));
            assert!(dir.contains("Espera a que termine antes de dar la tarea por hecha. Si agy falla, no está instalado o no se permite ejecutarlo, no busques otra forma de lanzarlo: haz tú la tarea y dilo."));
            assert!(dir.ends_with("Si esta tarea ya te la encargó otra IA, hazla tú."));
            assert!(!dir.contains("abra en Antigravity"));
            assert!(!dir.contains("Si tú eres"));
            assert_eq!(build_instruction(Reader::Claude, "gemini", &s_off, true, Lang::Es), base);
        }
        for key in ["claude", "claude+f", "parejas", "parejas+f", "parejas+c", "parejas+cf", "gemini-freno", "claude-freno", "sin", "sola"] {
            assert_eq!(build_instruction(Reader::Claude, key, &s_on, false, Lang::Es), base);
            assert_eq!(build_instruction(Reader::Claude, key, &s_on, true, Lang::Es), base);
        }

        // Antigravity host: solo pasa cuando gana Claude (claude / claude+f).
        for key in ["claude", "claude+f"] {
            let ask = build_instruction(Reader::Antigravity, key, &s_on, false, Lang::Es);
            let dir = build_instruction(Reader::Antigravity, key, &s_on, true, Lang::Es);
            assert!(ask.contains("Claude Code"));
            assert!(!ask.contains("claude -p"));
            assert!(!ask.contains("Si tú eres"));
            assert!(dir.contains(CMD_CLAUDE));
            assert!(dir.contains("Si la tarea es grande (varios archivos o trabajo largo)"));
            assert!(dir.contains("Las tareas chicas hazlas tú: arrancar otra IA ya gasta."));
            assert!(dir.contains("sin pasarlo a otra IA"));
            assert!(dir.contains("Espera a que termine antes de dar la tarea por hecha. Si claude falla, no está instalado o no se permite ejecutarlo, no busques otra forma de lanzarlo: haz tú la tarea y dilo."));
            assert!(dir.ends_with("Si esta tarea ya te la encargó otra IA, hazla tú."));
            assert!(!dir.contains("Si tú eres"));
            assert_eq!(build_instruction(Reader::Antigravity, key, &s_off, true, Lang::Es), base);
        }
        for key in ["gemini", "gemini-mucho", "parejas", "parejas+f", "parejas+c", "parejas+cf", "gemini-freno", "claude-freno", "sin", "sola"] {
            assert_eq!(build_instruction(Reader::Antigravity, key, &s_on, false, Lang::Es), base);
            assert_eq!(build_instruction(Reader::Antigravity, key, &s_on, true, Lang::Es), base);
        }

        // Host «otro»: cualquier ganadora es «la otra IA», antepone el aviso y no duplica el cierre.
        {
            let ask = build_instruction(Reader::Other, "gemini", &s_on, false, Lang::Es);
            let dir = build_instruction(Reader::Other, "gemini", &s_on, true, Lang::Es);
            assert!(ask.contains("Si tú eres Gemini, o esta tarea ya te la encargó otra IA, hazla tú y no la pases. Si no:"));
            assert!(ask.contains("Gemini en Antigravity"));
            assert!(!ask.contains("abra en Antigravity"));
            assert!(dir.contains("Si tú eres Gemini, o esta tarea ya te la encargó otra IA, hazla tú y no la pases. Si no:"));
            assert!(dir.contains(CMD_GEMINI));
            assert!(!dir.contains("abra en Antigravity"));
            assert!(!dir.ends_with("Si esta tarea ya te la encargó otra IA, hazla tú."));
        }
        for key in ["claude", "claude+f"] {
            let ask = build_instruction(Reader::Other, key, &s_on, false, Lang::Es);
            let dir = build_instruction(Reader::Other, key, &s_on, true, Lang::Es);
            assert!(ask.contains("Si tú eres Claude, o esta tarea ya te la encargó otra IA, hazla tú y no la pases. Si no:"));
            assert!(ask.contains("Claude Code"));
            assert!(dir.contains("Si tú eres Claude, o esta tarea ya te la encargó otra IA, hazla tú y no la pases. Si no:"));
            assert!(dir.contains(CMD_CLAUDE));
            assert!(!dir.ends_with("Si esta tarea ya te la encargó otra IA, hazla tú."));
        }
        for key in ["parejas", "parejas+f", "parejas+c", "parejas+cf", "gemini-freno", "claude-freno", "sin", "sola"] {
            assert_eq!(build_instruction(Reader::Other, key, &s_on, true, Lang::Es), base);
        }

        // Claude host con gemini-mucho y gemini-critico: primero la excepción, luego pide abrir en Antigravity sin leer ni planificar.
        let exc = "Si esta tarea ya te la encargó otra IA, hazla tú.";
        let ask_open = "Ante una tarea nueva";
        for key in ["gemini-mucho", "gemini-critico"] {
            let ask = build_instruction(Reader::Claude, key, &s_on, false, Lang::Es);
            let dir = build_instruction(Reader::Claude, key, &s_on, true, Lang::Es);
            for txt in [&ask, &dir] {
                assert_eq!(txt.matches(exc).count(), 1, "texto: {txt}");
                assert!(
                    txt.find(exc).unwrap() < txt.find(ask_open).unwrap(),
                    "excepción fuera de orden: {txt}"
                );
                assert!(txt.contains("abra en Antigravity, sin leer el proyecto ni armar el plan"));
                assert!(txt.contains("Si la abre allá, seguridad, pagos, migraciones y la revisión final quedan anotados para Claude."));
                assert!(!txt.contains("cuando renueve el cupo"));
                assert!(!txt.contains("siguen siendo de Claude"));
            }
            assert!(!ask.contains("agy -p"));
            assert!(dir.contains("Si prefiere seguir aquí:"));
            assert!(dir.contains(CMD_GEMINI));
            assert!(!dir.ends_with(exc));
            assert_eq!(build_instruction(Reader::Claude, key, &s_off, true, Lang::Es), base);
        }
        assert_eq!(
            build_instruction(Reader::Claude, "gemini-mucho", &s_on, false, Lang::Es),
            build_instruction(Reader::Claude, "gemini-critico", &s_on, false, Lang::Es),
        );
        assert_eq!(
            build_instruction(Reader::Claude, "gemini-mucho", &s_on, true, Lang::Es),
            build_instruction(Reader::Claude, "gemini-critico", &s_on, true, Lang::Es),
        );
        for handoff in [false, true] {
            let en = build_instruction(Reader::Claude, "gemini-mucho", &s_on, handoff, Lang::En);
            assert!(en.contains("left noted for Claude to handle."));
            assert!(!en.contains("once quota renews"));
        }

        // Antigravity host con gemini-critico: trabaja ahí y no pasa tareas a Claude.
        for handoff in [false, true] {
            let ag_crit = build_instruction(Reader::Antigravity, "gemini-critico", &s_on, handoff, Lang::Es);
            assert!(ag_crit.contains("Trabaja aquí y no le pases tareas a Claude."));
            assert!(ag_crit.contains("Seguridad, pagos, migraciones y la revisión final siguen siendo de Claude"));
            assert!(!ag_crit.contains("claude -p"));
        }
        assert_eq!(build_instruction(Reader::Antigravity, "gemini-critico", &s_off, true, Lang::Es), base);

        // Host «otro» con gemini-mucho y gemini-critico: protege si es Gemini y si no aplica instrucción de abrir en Antigravity.
        for key in ["gemini-mucho", "gemini-critico"] {
            let oth_ask = build_instruction(Reader::Other, key, &s_on, false, Lang::Es);
            let oth_dir = build_instruction(Reader::Other, key, &s_on, true, Lang::Es);
            assert!(oth_ask.contains("Si tú eres Gemini, o esta tarea ya te la encargó otra IA, hazla tú y no la pases. Si no:"));
            assert!(oth_ask.contains("abra en Antigravity, sin leer el proyecto ni armar el plan"));
            assert!(oth_ask.contains("Si la abre allá, seguridad, pagos, migraciones y la revisión final quedan anotados para Claude."));
            assert!(!oth_ask.contains("cuando renueve el cupo"));
            assert!(!oth_ask.contains("siguen siendo de Claude"));
            assert!(!oth_ask.contains(exc));
            assert!(oth_dir.contains("Si tú eres Gemini, o esta tarea ya te la encargó otra IA, hazla tú y no la pases. Si no:"));
            assert!(oth_dir.contains("Si la abre allá, seguridad, pagos, migraciones y la revisión final quedan anotados para Claude."));
            assert!(!oth_dir.contains("cuando renueve el cupo"));
            assert!(!oth_dir.contains("siguen siendo de Claude"));
            assert!(oth_dir.contains(CMD_GEMINI));
            assert!(!oth_dir.contains(exc));
        }
        assert_eq!(
            build_instruction(Reader::Other, "gemini-mucho", &s_on, false, Lang::Es),
            build_instruction(Reader::Other, "gemini-critico", &s_on, false, Lang::Es),
        );
        assert_eq!(
            build_instruction(Reader::Other, "gemini-mucho", &s_on, true, Lang::Es),
            build_instruction(Reader::Other, "gemini-critico", &s_on, true, Lang::Es),
        );
    }

    #[test]
    fn shared_file_with_and_without_data_no_email_and_skips_unchanged_write() {
        let env = TempEnv::new("shared");
        let tz = LocalTz::current();
        let now = util::parse_iso_ms("2026-12-29T17:00:00Z").unwrap();
        let s = Settings::default();
        let mut c = full_consent();
        c.share_file = true;

        // Sin datos recientes: solo una frase.
        sync_shared_file_at(&env.paths, &s, &c, Lang::Es, &tz, now);
        let path = shared_file(&env.paths);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "Sin datos recientes de cuotas.\n"
        );

        // Con datos: usa el `at` más viejo de los usados, nunca incluye correo.
        let older_at = now - 5 * 60_000;
        let newer_at = now - 60_000;
        let r3d = now + (3.0 * DAY_MS) as i64;
        env.write_claude_cache(
            older_at,
            10.0,
            10.0,
            Some(&util::format_iso_utc(r3d)),
            Some("privado@ejemplo.com"),
        );
        env.write_gemini_cache(newer_at, 10.0, 70.0, Some(r3d));
        c.handoff = true;
        sync_shared_file_at(&env.paths, &s, &c, Lang::Es, &tz, now);
        let txt = fs::read_to_string(&path).unwrap();
        assert!(txt.contains("Cuotas:"));
        assert!(txt.contains(CMD_CLAUDE));
        assert!(!txt.contains("privado@ejemplo.com"));
        let expected_local = tz.utc_ms_to_local(older_at);
        let expected_stamp = format!(
            "Dato de las {:02}:{:02} del {}. Si pasaron más de 30 minutos, ignóralo.",
            expected_local.hour,
            expected_local.minute,
            expected_local.day_key()
        );
        assert!(txt.contains(&expected_stamp), "contenido: {txt}");

        // Si no cambia el contenido, no reescribe (conserva una fecha antigua fijada en el archivo).
        let old_mtime = UNIX_EPOCH + Duration::from_secs(1_600_000_000);
        fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(old_mtime)
            .unwrap();
        let mtime_before = fs::metadata(&path).unwrap().modified().unwrap();
        sync_shared_file_at(&env.paths, &s, &c, Lang::Es, &tz, now);
        let mtime_after = fs::metadata(&path).unwrap().modified().unwrap();
        assert_eq!(mtime_before, mtime_after);

        // Regla copiable incluye la ruta exacta.
        let rule = shared_rule(&env.paths, Lang::Es);
        assert!(rule.contains(&path.display().to_string()));

        // Con share_file apagado, si el archivo existe se borra.
        c.share_file = false;
        sync_shared_file_at(&env.paths, &s, &c, Lang::Es, &tz, now);
        assert!(!path.exists());
    }

    #[test]
    fn rogue_hook_exit_decision_requires_no_args_editor_env_and_pipe() {
        assert!(should_exit_as_rogue_hook(false, true, false, true));
        assert!(should_exit_as_rogue_hook(false, false, true, true));
        assert!(should_exit_as_rogue_hook(false, true, true, true));

        assert!(!should_exit_as_rogue_hook(true, true, false, true));
        assert!(!should_exit_as_rogue_hook(false, false, false, true));
        assert!(!should_exit_as_rogue_hook(false, true, false, false));
        assert!(!should_exit_as_rogue_hook(false, false, true, false));
        assert!(!should_exit_as_rogue_hook(false, false, false, false));
    }

    // --- Pruebas de dato viejo de Claude y umbral crítico (encargo 11) ---

    #[test]
    fn stale_claude_99_recommends_gemini_critico_with_age_and_no_email_leak() {
        let env = TempEnv::new("stale-critico");
        let tz = LocalTz::current();
        let now = util::parse_iso_ms("2026-12-29T23:00:00Z").unwrap();
        let c_reset = now + 42 * 3_600_000;
        let g_reset = now + 21 * 3_600_000;
        env.write_claude_cache(
            now - 35 * 60_000,
            90.0,
            99.0,
            Some(&util::format_iso_utc(c_reset)),
            Some("privado@ejemplo.com"),
        );
        env.write_gemini_cache(now - 60_000, 10.0, 56.0, Some(g_reset));

        let s = Settings::default();
        let c = full_consent();
        let n = compute_notice(&env.paths, &s, &c, Lang::Es, &tz, now).unwrap();
        assert_eq!(n.key, "gemini-critico");
        assert!(
            n.line.contains("Claude quedaba 1 % hace 35 min, renueva "),
            "línea: {}",
            n.line
        );
        assert!(n.line.contains("Gemini queda 44 %, renueva "));
        assert!(n
            .line
            .ends_with("A Claude casi no le queda cupo: empieza las tareas nuevas en Antigravity."));
        assert!(!n.line.contains("privado@ejemplo.com"));

        // Inglés y antigüedad en horas y días.
        let n_en = compute_notice(&env.paths, &s, &c, Lang::En, &tz, now).unwrap();
        assert_eq!(n_en.key, "gemini-critico");
        assert!(n_en.line.contains("Claude had 1% left 35 min ago, resets "));
        assert!(n_en
            .line
            .ends_with("Claude is almost out of quota: start new tasks in Antigravity."));

        env.write_claude_cache(
            now - 2 * 3_600_000,
            10.0,
            99.0,
            Some(&util::format_iso_utc(c_reset)),
            None,
        );
        let n_h = compute_notice(&env.paths, &s, &c, Lang::Es, &tz, now).unwrap();
        assert!(n_h.line.contains("Claude quedaba 1 % hace 2 h, renueva "));

        env.write_claude_cache(
            now - 2 * 86_400_000,
            10.0,
            99.0,
            Some(&util::format_iso_utc(c_reset)),
            None,
        );
        let n_d = compute_notice(&env.paths, &s, &c, Lang::Es, &tz, now).unwrap();
        assert!(n_d.line.contains("Claude quedaba 1 % hace 2 d, renueva "));
    }

    #[test]
    fn stale_claude_40_gives_no_recommendation_never_claude_or_even() {
        let env = TempEnv::new("stale-40");
        let tz = LocalTz::current();
        let now = util::parse_iso_ms("2026-12-29T23:00:00Z").unwrap();
        let r3d = now + (3.0 * DAY_MS) as i64;
        let r3d_iso = util::format_iso_utc(r3d);
        let s = Settings::default();
        let c = full_consent();

        // Con 40 % semanal viejo vs 70 % Gemini, no recomienda Claude.
        env.write_claude_cache(now - 35 * 60_000, 95.0, 40.0, Some(&r3d_iso), None);
        env.write_gemini_cache(now - 60_000, 10.0, 70.0, Some(r3d));
        let n_would_claude = compute_notice(&env.paths, &s, &c, Lang::Es, &tz, now).unwrap();
        assert_eq!(n_would_claude.key, "sin");
        assert!(n_would_claude.line.contains("Claude: dato de hace 35 min."));
        assert!(n_would_claude
            .line
            .contains("Sin recomendación: falta un dato reciente de Claude."));

        // Empate con dato viejo tampoco dice «parejas».
        env.write_gemini_cache(now - 60_000, 10.0, 40.0, Some(r3d));
        let n_would_even = compute_notice(&env.paths, &s, &c, Lang::Es, &tz, now).unwrap();
        assert_eq!(n_would_even.key, "sin");
        assert!(!n_would_even.line.contains("parejas"));
        assert!(n_would_even
            .line
            .contains("Sin recomendación: falta un dato reciente de Claude."));
    }

    #[test]
    fn stale_claude_renewed_week_and_stale_gemini_give_no_recommendation() {
        let env = TempEnv::new("stale-renewed");
        let tz = LocalTz::current();
        let now = util::parse_iso_ms("2026-12-29T23:00:00Z").unwrap();
        let past_iso = util::format_iso_utc(now - 60_000);
        let g_reset = now + 21 * 3_600_000;
        let s = Settings::default();
        let c = full_consent();

        // Semana de Claude ya renovó -> no usar el 99 % viejo.
        env.write_claude_cache(now - 35 * 60_000, 10.0, 99.0, Some(&past_iso), None);
        env.write_gemini_cache(now - 60_000, 10.0, 20.0, Some(g_reset));
        let n = compute_notice(&env.paths, &s, &c, Lang::Es, &tz, now).unwrap();
        assert_eq!(n.key, "sin");
        assert!(n.line.contains("Claude: dato de hace 35 min."));
        assert!(n
            .line
            .contains("Sin recomendación: falta un dato reciente de Claude."));

        // Dato viejo de Gemini sigue sin recomendación aunque tenga 99 % usado.
        let c_reset = now + 42 * 3_600_000;
        env.write_claude_cache(now - 60_000, 10.0, 20.0, Some(&util::format_iso_utc(c_reset)), None);
        env.write_gemini_cache(now - 35 * 60_000, 10.0, 99.0, Some(g_reset));
        let n_g = compute_notice(&env.paths, &s, &c, Lang::Es, &tz, now).unwrap();
        assert_eq!(n_g.key, "sin");
        assert!(n_g
            .line
            .contains("Sin recomendación: falta un dato reciente de Gemini."));
    }

    #[test]
    fn stale_claude_with_braked_gemini_does_not_recommend_handoff() {
        let env = TempEnv::new("stale-gemini-brake");
        let tz = LocalTz::current();
        let now = util::parse_iso_ms("2026-12-29T23:00:00Z").unwrap();
        let c_reset = now + 42 * 3_600_000;
        let g_reset = now + 21 * 3_600_000;
        let s = Settings::default();
        let c = full_consent();

        // Freno de Gemini por 5 h (>= 85 %).
        env.write_claude_cache(
            now - 35 * 60_000,
            10.0,
            99.0,
            Some(&util::format_iso_utc(c_reset)),
            None,
        );
        env.write_gemini_cache(now - 60_000, 88.0, 30.0, Some(g_reset));
        let n_5h = compute_notice(&env.paths, &s, &c, Lang::Es, &tz, now).unwrap();
        assert_eq!(n_5h.key, "gemini-freno");
        assert!(n_5h.line.contains("Claude quedaba 1 % hace 35 min, renueva "));
        assert!(n_5h.line.contains("no le pases trabajo por ahora"));
        assert!(winner_of(n_5h.key).is_none());

        // Freno de Gemini por semanal (>= 80 %).
        env.write_gemini_cache(now - 60_000, 10.0, 82.0, Some(g_reset));
        let n_w = compute_notice(&env.paths, &s, &c, Lang::Es, &tz, now).unwrap();
        assert_eq!(n_w.key, "gemini-freno");
        assert!(n_w.line.contains("no le pases trabajo por ahora"));
        assert!(winner_of(n_w.key).is_none());
    }

    #[test]
    fn claude_94_to_95_alerts_again_and_95_to_96_does_not() {
        let env = TempEnv::new("94-95-96");
        let tz = LocalTz::current();
        let now = util::parse_iso_ms("2026-12-29T23:00:00Z").unwrap();
        let c_reset = util::format_iso_utc(now + 42 * 3_600_000);
        let g_reset = now + 21 * 3_600_000;
        let s = Settings::default();
        let c = full_consent();

        // Sesión abierta en Claude Code con 94 % -> gemini-mucho.
        env.write_claude_cache(now, 10.0, 94.0, Some(&c_reset), None);
        env.write_gemini_cache(now, 10.0, 56.0, Some(g_reset));
        let start = json!({"hook_event_name": "SessionStart", "session_id": "s-crit"}).to_string();
        let prompt = json!({
            "hook_event_name": "UserPromptSubmit",
            "session_id": "s-crit",
            "prompt": "hola"
        })
        .to_string();

        let out_start =
            handle_hook(Host::Claude, &start, &env.paths, &s, &c, Lang::Es, &tz, now, false, false)
                .unwrap();
        assert!(out_start.contains("Conviene mucho Gemini"));
        let out_p1 = handle_hook(
            Host::Claude,
            &prompt,
            &env.paths,
            &s,
            &c,
            Lang::Es,
            &tz,
            now,
            false,
            false,
        )
        .unwrap();
        let v_p1: Value = serde_json::from_str(&out_p1).unwrap();
        assert!(v_p1.get("hookSpecificOutput").is_none());

        // Sube a 95 % -> gemini-critico: cuenta como cambio y avisa una vez.
        env.write_claude_cache(now, 10.0, 95.0, Some(&c_reset), None);
        let out_95 = handle_hook(
            Host::Claude,
            &prompt,
            &env.paths,
            &s,
            &c,
            Lang::Es,
            &tz,
            now,
            false,
            false,
        )
        .unwrap();
        let v_95: Value = serde_json::from_str(&out_95).unwrap();
        assert!(v_95["systemMessage"]
            .as_str()
            .unwrap()
            .contains("A Claude casi no le queda cupo: empieza las tareas nuevas en Antigravity."));
        assert!(v_95["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap()
            .contains("sin leer el proyecto ni armar el plan"));

        // Sube a 96 % -> sigue gemini-critico: no avisa de nuevo.
        env.write_claude_cache(now, 10.0, 96.0, Some(&c_reset), None);
        assert!(handle_hook(
            Host::Claude,
            &prompt,
            &env.paths,
            &s,
            &c,
            Lang::Es,
            &tz,
            now,
            false,
            false
        )
        .is_none());

        // Lo mismo en Antigravity: 94 -> 95 avisa una vez con la instrucción de Gemini; 95 -> 96 calla.
        let ag = json!({"conversationId": "c-crit", "invocationNum": 0}).to_string();
        env.write_claude_cache(now, 10.0, 94.0, Some(&c_reset), None);
        let ag_94 = handle_hook(
            Host::Antigravity,
            &ag,
            &env.paths,
            &s,
            &c,
            Lang::Es,
            &tz,
            now,
            false,
            false,
        )
        .unwrap();
        assert!(ag_94.contains("Conviene mucho Gemini"));

        env.write_claude_cache(now, 10.0, 95.0, Some(&c_reset), None);
        let ag_95 = handle_hook(
            Host::Antigravity,
            &ag,
            &env.paths,
            &s,
            &c,
            Lang::Es,
            &tz,
            now,
            false,
            false,
        )
        .unwrap();
        assert!(ag_95.contains("Trabaja aquí y no le pases tareas a Claude."));

        env.write_claude_cache(now, 10.0, 96.0, Some(&c_reset), None);
        assert!(handle_hook(
            Host::Antigravity,
            &ag,
            &env.paths,
            &s,
            &c,
            Lang::Es,
            &tz,
            now,
            false,
            false
        )
        .is_none());
    }

    #[test]
    fn corrupt_missing_at_or_future_at_plan_cache_behaves_as_before() {
        let env = TempEnv::new("stale-invalid");
        let tz = LocalTz::current();
        let now = util::parse_iso_ms("2026-12-29T23:00:00Z").unwrap();
        let c_reset = util::format_iso_utc(now + 42 * 3_600_000);
        let g_reset = now + 21 * 3_600_000;
        let s = Settings::default();
        let c = full_consent();
        env.write_gemini_cache(now, 10.0, 30.0, Some(g_reset));

        // 1. Archivo dañado.
        fs::write(env.paths.file("plan-cache.json"), "{ dañado").unwrap();
        let n_bad = compute_notice(&env.paths, &s, &c, Lang::Es, &tz, now).unwrap();
        assert_eq!(n_bad.key, "sin");
        assert!(n_bad.line.contains("Claude: sin dato reciente."));
        assert!(n_bad
            .line
            .contains("Sin recomendación: falta un dato reciente de Claude."));

        // 2. Sin `at`.
        let no_at = json!({
            "usage": {
                "seven_day": { "utilization": 99.0, "resets_at": c_reset }
            }
        });
        fs::write(
            env.paths.file("plan-cache.json"),
            serde_json::to_vec(&no_at).unwrap(),
        )
        .unwrap();
        let n_no_at = compute_notice(&env.paths, &s, &c, Lang::Es, &tz, now).unwrap();
        assert_eq!(n_no_at.key, "sin");
        assert!(n_no_at.line.contains("Claude: sin dato reciente."));

        // 3. Con `at` en el futuro (más allá de la tolerancia de reloj).
        env.write_claude_cache(now + 10 * 60_000, 10.0, 99.0, Some(&c_reset), None);
        let n_fut = compute_notice(&env.paths, &s, &c, Lang::Es, &tz, now).unwrap();
        assert_eq!(n_fut.key, "sin");
        assert!(n_fut.line.contains("Claude: sin dato reciente."));
    }

    #[test]
    fn stale_claude_recommends_gemini_and_gemini_mucho_with_age() {
        let env = TempEnv::new("stale-gemini-mucho");
        let tz = LocalTz::current();
        let now = util::parse_iso_ms("2026-12-29T23:00:00Z").unwrap();
        let r3d = now + (3.0 * DAY_MS) as i64;
        let r3d_iso = util::format_iso_utc(r3d);
        let s = Settings::default();
        let c = full_consent();

        env.write_gemini_cache(now - 60_000, 10.0, 20.0, Some(r3d));

        // 70 % semanal viejo (< 80 %) con Gemini al 20 % -> gemini.
        env.write_claude_cache(now - 35 * 60_000, 10.0, 70.0, Some(&r3d_iso), None);
        let n_gem = compute_notice(&env.paths, &s, &c, Lang::Es, &tz, now).unwrap();
        assert_eq!(n_gem.key, "gemini");
        assert!(n_gem.line.contains("hace 35 min"), "línea: {}", n_gem.line);

        // 85 % semanal viejo (>= 80 % y < 95 %) -> gemini-mucho.
        env.write_claude_cache(now - 35 * 60_000, 10.0, 85.0, Some(&r3d_iso), None);
        let n_mucho = compute_notice(&env.paths, &s, &c, Lang::Es, &tz, now).unwrap();
        assert_eq!(n_mucho.key, "gemini-mucho");
        assert!(n_mucho.line.contains("hace 35 min"), "línea: {}", n_mucho.line);
    }

    #[test]
    fn same_session_fresh_stale_fresh_same_key_alerts_only_once() {
        let env = TempEnv::new("fresh-stale-fresh");
        let tz = LocalTz::current();
        let now = util::parse_iso_ms("2026-12-29T23:00:00Z").unwrap();
        let r3d = now + (3.0 * DAY_MS) as i64;
        let r3d_iso = util::format_iso_utc(r3d);
        let s = Settings::default();
        let c = full_consent();

        env.write_gemini_cache(now, 10.0, 20.0, Some(r3d));

        // Claude Code: fresco -> viejo -> fresco con clave "gemini".
        env.write_claude_cache(now, 10.0, 70.0, Some(&r3d_iso), None);
        let start = json!({"hook_event_name": "SessionStart", "session_id": "s-fsf"}).to_string();
        let prompt = json!({
            "hook_event_name": "UserPromptSubmit",
            "session_id": "s-fsf",
            "prompt": "hola"
        })
        .to_string();

        let out_start =
            handle_hook(Host::Claude, &start, &env.paths, &s, &c, Lang::Es, &tz, now, false, false)
                .unwrap();
        assert!(out_start.contains("Conviene Gemini."));
        let out_p1 =
            handle_hook(Host::Claude, &prompt, &env.paths, &s, &c, Lang::Es, &tz, now, false, false)
                .unwrap();
        let v_p1: Value = serde_json::from_str(&out_p1).unwrap();
        assert!(v_p1.get("hookSpecificOutput").is_none());

        // Pasa a dato viejo (35 min) con la misma clave "gemini": no repite.
        env.write_claude_cache(now - 35 * 60_000, 10.0, 70.0, Some(&r3d_iso), None);
        assert_eq!(
            compute_notice(&env.paths, &s, &c, Lang::Es, &tz, now).unwrap().key,
            "gemini"
        );
        assert!(handle_hook(
            Host::Claude,
            &prompt,
            &env.paths,
            &s,
            &c,
            Lang::Es,
            &tz,
            now,
            false,
            false
        )
        .is_none());

        // Vuelve a dato fresco con la misma clave "gemini": tampoco repite.
        env.write_claude_cache(now, 10.0, 70.0, Some(&r3d_iso), None);
        assert!(handle_hook(
            Host::Claude,
            &prompt,
            &env.paths,
            &s,
            &c,
            Lang::Es,
            &tz,
            now,
            false,
            false
        )
        .is_none());

        // Antigravity: fresco -> viejo -> fresco con la misma clave.
        let ag = json!({"conversationId": "c-fsf", "invocationNum": 0}).to_string();
        let ag_1 = handle_hook(
            Host::Antigravity,
            &ag,
            &env.paths,
            &s,
            &c,
            Lang::Es,
            &tz,
            now,
            false,
            false,
        )
        .unwrap();
        assert!(ag_1.contains("Conviene Gemini."));

        env.write_claude_cache(now - 35 * 60_000, 10.0, 70.0, Some(&r3d_iso), None);
        assert!(handle_hook(
            Host::Antigravity,
            &ag,
            &env.paths,
            &s,
            &c,
            Lang::Es,
            &tz,
            now,
            false,
            false
        )
        .is_none());

        env.write_claude_cache(now, 10.0, 70.0, Some(&r3d_iso), None);
        assert!(handle_hook(
            Host::Antigravity,
            &ag,
            &env.paths,
            &s,
            &c,
            Lang::Es,
            &tz,
            now,
            false,
            false
        )
        .is_none());
    }

    #[test]
    fn stale_claude_5h_is_ignored_when_recommending_gemini() {
        let env = TempEnv::new("stale-5h-ignored");
        let tz = LocalTz::current();
        let now = util::parse_iso_ms("2026-12-29T23:00:00Z").unwrap();
        let r3d = now + (3.0 * DAY_MS) as i64;
        let r3d_iso = util::format_iso_utc(r3d);
        let s = Settings::default();
        let c = full_consent();

        env.write_gemini_cache(now - 60_000, 10.0, 20.0, Some(r3d));

        env.write_claude_cache(now - 35 * 60_000, 10.0, 70.0, Some(&r3d_iso), None);
        let n_low = compute_notice(&env.paths, &s, &c, Lang::Es, &tz, now).unwrap();

        env.write_claude_cache(now - 35 * 60_000, 95.0, 70.0, Some(&r3d_iso), None);
        let n_high = compute_notice(&env.paths, &s, &c, Lang::Es, &tz, now).unwrap();

        assert_eq!(n_low.key, "gemini");
        assert_eq!(n_high.key, n_low.key);
        assert_eq!(n_high.line, n_low.line);
    }

    #[test]
    fn even_with_claude_brake_5h_week_both_and_stale() {
        let env = TempEnv::new("even-claude-brake");
        let tz = LocalTz::current();
        let now = util::parse_iso_ms("2026-12-29T23:00:00Z").unwrap();
        let r3d = now + (3.0 * DAY_MS) as i64;
        let r3d_iso = util::format_iso_utc(r3d);
        let s = Settings::default();
        let c = full_consent();

        // Parejas sin freno -> "parejas".
        env.write_claude_cache(now, 50.0, 50.0, Some(&r3d_iso), None);
        env.write_gemini_cache(now, 50.0, 50.0, Some(r3d));
        let n_even = compute_notice(&env.paths, &s, &c, Lang::Es, &tz, now).unwrap();
        assert_eq!(n_even.key, "parejas");
        assert!(n_even.line.ends_with("Van parejas: trabaja como siempre."));

        // Parejas con Claude a 95 % de 5 h -> "parejas+c" y texto de 5 horas.
        env.write_claude_cache(now, 95.0, 50.0, Some(&r3d_iso), None);
        env.write_gemini_cache(now, 50.0, 50.0, Some(r3d));
        let n_5h = compute_notice(&env.paths, &s, &c, Lang::Es, &tz, now).unwrap();
        assert_eq!(n_5h.key, "parejas+c");
        assert!(n_5h
            .line
            .ends_with("Van parejas, pero Claude casi agotó sus 5 horas: no empieces ahí nada largo por ahora."));
        let n_5h_en = compute_notice(&env.paths, &s, &c, Lang::En, &tz, now).unwrap();
        assert!(n_5h_en
            .line
            .ends_with("They are about even, but Claude has almost used up its 5 hours: don't start anything long there for now."));
        assert!(winner_of(n_5h.key).is_none());

        // Parejas con semana >= 95 % en Claude y Gemini sin freno (mismo margen) -> "parejas+c" y texto semanal (manda semanal si 5 h también >= 85 %).
        let c_short = util::format_iso_utc(now + (0.2 * DAY_MS) as i64);
        let g_long = now + (2.0 * DAY_MS) as i64;
        env.write_claude_cache(now, 95.0, 95.0, Some(&c_short), None);
        env.write_gemini_cache(now, 10.0, 50.0, Some(g_long));
        let n_wk_only = compute_notice(&env.paths, &s, &c, Lang::Es, &tz, now).unwrap();
        assert_eq!(n_wk_only.key, "parejas+c");
        assert!(n_wk_only
            .line
            .ends_with("Van parejas, pero a Claude casi no le queda cupo semanal: no empieces ahí nada largo por ahora."));
        let n_wk_only_en = compute_notice(&env.paths, &s, &c, Lang::En, &tz, now).unwrap();
        assert!(n_wk_only_en
            .line
            .ends_with("They are about even, but Claude is almost out of weekly quota: don't start anything long there for now."));

        // Parejas con semana >= 95 % en ambos lados parejos -> "parejas+cf", texto semanal + sufijo Gemini.
        env.write_claude_cache(now, 95.0, 95.0, Some(&r3d_iso), None);
        env.write_gemini_cache(now, 10.0, 95.0, Some(r3d));
        let n_both_wk = compute_notice(&env.paths, &s, &c, Lang::Es, &tz, now).unwrap();
        assert_eq!(n_both_wk.key, "parejas+cf");
        assert!(n_both_wk.line.ends_with(
            "Van parejas, pero a Claude casi no le queda cupo semanal: no empieces ahí nada largo por ahora. Gemini está casi sin cupo: no le pases trabajo."
        ));
        assert!(winner_of(n_both_wk.key).is_none());

        // Parejas con los dos frenados por 5 h -> "parejas+cf", texto 5 h + sufijo Gemini.
        env.write_claude_cache(now, 95.0, 50.0, Some(&r3d_iso), None);
        env.write_gemini_cache(now, 90.0, 50.0, Some(r3d));
        let n_both_5h = compute_notice(&env.paths, &s, &c, Lang::Es, &tz, now).unwrap();
        assert_eq!(n_both_5h.key, "parejas+cf");
        assert!(n_both_5h.line.ends_with(
            "Van parejas, pero Claude casi agotó sus 5 horas: no empieces ahí nada largo por ahora. Gemini está casi sin cupo: no le pases trabajo."
        ));

        // Con dato viejo de Claude nada cambia (sigue "sin" aunque ambos tengan semana >= 95 % o 5 h >= 95 %).
        env.write_claude_cache(now - 35 * 60_000, 95.0, 95.0, Some(&r3d_iso), None);
        env.write_gemini_cache(now, 10.0, 95.0, Some(r3d));
        let n_stale_wk = compute_notice(&env.paths, &s, &c, Lang::Es, &tz, now).unwrap();
        assert_eq!(n_stale_wk.key, "sin");
        assert!(n_stale_wk
            .line
            .contains("Sin recomendación: falta un dato reciente de Claude."));

        env.write_claude_cache(now - 35 * 60_000, 95.0, 50.0, Some(&r3d_iso), None);
        env.write_gemini_cache(now, 10.0, 50.0, Some(r3d));
        let n_stale_5h = compute_notice(&env.paths, &s, &c, Lang::Es, &tz, now).unwrap();
        assert_eq!(n_stale_5h.key, "sin");
    }

    #[test]
    fn open_session_parejas_to_parejas_c_alerts_once_like_parejas_f() {
        let env = TempEnv::new("parejas-c-session");
        let tz = LocalTz::current();
        let now = util::parse_iso_ms("2026-12-29T23:00:00Z").unwrap();
        let r3d = now + (3.0 * DAY_MS) as i64;
        let r3d_iso = util::format_iso_utc(r3d);
        let s = Settings::default();
        let c = full_consent();

        // Sesión 1: parejas -> parejas+c en Claude Code y Antigravity.
        env.write_claude_cache(now, 50.0, 50.0, Some(&r3d_iso), None);
        env.write_gemini_cache(now, 50.0, 50.0, Some(r3d));
        let start_c = json!({"hook_event_name": "SessionStart", "session_id": "s-pc"}).to_string();
        let prompt_c = json!({"hook_event_name": "UserPromptSubmit", "session_id": "s-pc", "prompt": "hola"}).to_string();
        let ag_c = json!({"conversationId": "ag-pc", "invocationNum": 0}).to_string();

        assert!(handle_hook(Host::Claude, &start_c, &env.paths, &s, &c, Lang::Es, &tz, now, false, false).is_some());
        assert!(handle_hook(Host::Claude, &prompt_c, &env.paths, &s, &c, Lang::Es, &tz, now, false, false).is_some());
        assert!(handle_hook(Host::Antigravity, &ag_c, &env.paths, &s, &c, Lang::Es, &tz, now, false, false).is_some());

        // Sesión 2: parejas -> parejas+f para comparar el mismo comportamiento.
        let start_f = json!({"hook_event_name": "SessionStart", "session_id": "s-pf"}).to_string();
        let prompt_f = json!({"hook_event_name": "UserPromptSubmit", "session_id": "s-pf", "prompt": "hola"}).to_string();
        assert!(handle_hook(Host::Claude, &start_f, &env.paths, &s, &c, Lang::Es, &tz, now, false, false).is_some());
        assert!(handle_hook(Host::Claude, &prompt_f, &env.paths, &s, &c, Lang::Es, &tz, now, false, false).is_some());

        // Cambio a parejas+c: avisa una vez en ambos hosts y no se repite.
        env.write_claude_cache(now, 95.0, 50.0, Some(&r3d_iso), None);
        env.write_gemini_cache(now, 50.0, 50.0, Some(r3d));
        let out_pc = handle_hook(Host::Claude, &prompt_c, &env.paths, &s, &c, Lang::Es, &tz, now, false, false).unwrap();
        let v_pc: Value = serde_json::from_str(&out_pc).unwrap();
        assert!(v_pc["systemMessage"].as_str().unwrap().contains("casi agotó sus 5 horas"));
        let ctx_pc = v_pc["hookSpecificOutput"]["additionalContext"].as_str().unwrap();
        assert!(ctx_pc.contains("casi agotó sus 5 horas"));
        assert!(!ctx_pc.contains("Antigravity"));
        assert!(handle_hook(Host::Claude, &prompt_c, &env.paths, &s, &c, Lang::Es, &tz, now, false, false).is_none());

        let out_ag_pc = handle_hook(Host::Antigravity, &ag_c, &env.paths, &s, &c, Lang::Es, &tz, now, false, false).unwrap();
        assert!(out_ag_pc.contains("casi agotó sus 5 horas"));
        assert!(handle_hook(Host::Antigravity, &ag_c, &env.paths, &s, &c, Lang::Es, &tz, now, false, false).is_none());

        // Cambio a parejas+f en la sesión 2: mismo patrón (systemMessage + additionalContext, luego None).
        env.write_claude_cache(now, 50.0, 50.0, Some(&r3d_iso), None);
        env.write_gemini_cache(now, 90.0, 50.0, Some(r3d));
        let out_pf = handle_hook(Host::Claude, &prompt_f, &env.paths, &s, &c, Lang::Es, &tz, now, false, false).unwrap();
        let v_pf: Value = serde_json::from_str(&out_pf).unwrap();
        assert!(v_pf["systemMessage"].is_string());
        assert!(v_pf["hookSpecificOutput"]["additionalContext"].is_string());
        assert!(handle_hook(Host::Claude, &prompt_f, &env.paths, &s, &c, Lang::Es, &tz, now, false, false).is_none());
    }
}
