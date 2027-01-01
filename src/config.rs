// Ajustes, permisos, temas, rutas e inicio con Windows (puerto de Config.cs).
use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};
use windows_sys::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, KEY_READ, REG_BINARY, REG_SZ,
};

use crate::hotkeys::{self, Hotkey};
use crate::lang;
use crate::place::{SavedPos, MAX_SAVED};
use crate::tr;
use crate::util::{self, format_iso_utc, now_ms, wide_str, write_atomic};

pub struct Paths {
    pub conf: PathBuf,
    pub legacy_csharp_conf: PathBuf,
    pub legacy_main_conf: PathBuf,
    pub claude_dir: PathBuf,
    pub claude_json: PathBuf,
    pub gemini_root: PathBuf,
    pub gemini_dirs: Vec<PathBuf>,
}

impl Paths {
    /// Respeta APPDATA y CLAUDE_CONFIG_DIR igual que el widget en C# (permite pruebas aisladas).
    pub fn resolve() -> Self {
        let user_profile = std::env::var_os("USERPROFILE")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));

        let appdata = std::env::var_os("APPDATA")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| user_profile.join("AppData").join("Roaming"));

        let claude_env = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|v| !v.is_empty());
        let (claude_dir, claude_json) = match claude_env {
            Some(dir) => {
                let d = PathBuf::from(dir);
                let j = d.join(".claude.json");
                (d, j)
            }
            None => (user_profile.join(".claude"), user_profile.join(".claude.json")),
        };

        let gemini_root = user_profile.join(".gemini");
        let gemini_dirs = vec![
            gemini_root.join("antigravity-cli").join("conversations"),
            gemini_root.join("antigravity").join("conversations"),
        ];

        Self {
            conf: appdata.join("ai-quota-bar"),
            legacy_csharp_conf: appdata.join("claude-tokens-widget-csharp"),
            legacy_main_conf: appdata.join("claude-tokens-widget"),
            claude_dir,
            claude_json,
            gemini_root,
            gemini_dirs,
        }
    }

    pub fn file(&self, name: &str) -> PathBuf {
        self.conf.join(name)
    }
}

// Mismos temas que Config.cs. Orden de colores: bg, fg, bar, accent, ok, warn, bad.
pub const COLOR_KEYS: [&str; 7] = ["bg", "fg", "bar", "accent", "ok", "warn", "bad"];

pub const THEMES: [(&str, [&str; 7]); 7] = [
    (
        "Turquesa",
        ["#003437", "#FFFFFF", "#009CA6", "#B3E600", "#81C784", "#FFB74D", "#F48282"],
    ),
    (
        "Turquesa claro",
        ["#FFFFFF", "#212121", "#00686F", "#00686F", "#036642", "#9A6700", "#AB1A1A"],
    ),
    (
        "Oscuro",
        ["#1E1E1E", "#DCDCDC", "#4EA1FF", "#4EA1FF", "#7BD88F", "#E6C35C", "#F07178"],
    ),
    (
        "Claro",
        ["#F6F8FA", "#1F2328", "#0969DA", "#0969DA", "#1A7F37", "#9A6700", "#CF222E"],
    ),
    (
        "Nord",
        ["#2E3440", "#ECEFF4", "#88C0D0", "#88C0D0", "#A3BE8C", "#EBCB8B", "#BF616A"],
    ),
    (
        "Solarizado",
        ["#002B36", "#EEE8D5", "#268BD2", "#2AA198", "#859900", "#B58900", "#DC322F"],
    ),
    (
        "Alto contraste",
        ["#000000", "#FFFFFF", "#00B7FF", "#FFD400", "#00FF6A", "#FFD400", "#FF4D4D"],
    ),
];

pub fn is_valid_mode(mode: &str) -> bool {
    matches!(mode, "auto" | "claro" | "oscuro")
}

pub fn theme_colors(name: &str) -> Option<[&'static str; 7]> {
    THEMES.iter().find(|(n, _)| *n == name).map(|(_, c)| *c)
}

/// Nombre visible del tema; el identificador guardado sigue siendo siempre el nombre en español.
pub fn theme_label(id: &str) -> &str {
    match id {
        "Turquesa" => lang::t("Turquesa", "Teal"),
        "Turquesa claro" => lang::t("Turquesa claro", "Light teal"),
        "Oscuro" => lang::t("Oscuro", "Dark"),
        "Claro" => lang::t("Claro", "Light"),
        "Solarizado" => lang::t("Solarizado", "Solarized"),
        "Alto contraste" => lang::t("Alto contraste", "High contrast"),
        other => other,
    }
}

pub fn is_hex(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 7 && b[0] == b'#' && b[1..].iter().all(|c| c.is_ascii_hexdigit())
}

#[derive(Clone, Debug)]
pub struct Settings {
    pub style: String,
    pub mode: String,
    pub language: String,
    pub theme: Option<String>,
    pub font: String,
    pub font_size: f32,
    pub opacity: f64,
    pub pinned: bool,
    pub minimized: bool,
    pub hidden: bool,
    pub taskbar: bool,
    pub keep_floating: bool,
    pub strip_column: bool,
    pub positions: Vec<SavedPos>,
    pub show_claude: bool,
    pub show_gemini: bool,
    pub notify: bool,
    pub notify_at: [u8; 2],
    pub notify_pace: bool,
    pub ai_advice: bool,
    pub ai_change: bool,
    pub check_updates: bool,
    pub hotkeys: [Option<Hotkey>; hotkeys::COUNT],
    pub colors: HashMap<String, String>,
    pub favorites: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        let mut s = Self {
            style: "moderno".to_string(),
            mode: "auto".to_string(),
            language: "auto".to_string(),
            theme: Some("Turquesa".to_string()),
            font: "Consolas".to_string(),
            font_size: 9.0,
            opacity: 0.9,
            pinned: true,
            minimized: false,
            hidden: false,
            taskbar: false,
            keep_floating: false,
            strip_column: false,
            positions: Vec::new(),
            show_claude: true,
            show_gemini: true,
            notify: true,
            notify_at: [80, 95],
            notify_pace: true,
            ai_advice: true,
            ai_change: true,
            check_updates: true,
            hotkeys: [None; hotkeys::COUNT],
            colors: HashMap::new(),
            favorites: Vec::new(),
        };
        s.set_theme("Turquesa");
        s
    }
}

impl Settings {
    /// El widget es solo la tarjeta de la tira.
    pub fn card_mode(&self) -> bool {
        self.taskbar && !self.keep_floating
    }

    /// Resuelve `mode` a oscuro/claro (`auto` sigue el modo de aplicaciones de Windows).
    pub fn is_dark(&self) -> bool {
        match self.mode.as_str() {
            "oscuro" => true,
            "claro" => false,
            _ => util::app_is_dark(),
        }
    }

    pub fn set_theme(&mut self, name: &str) {
        if let Some(cols) = theme_colors(name) {
            self.theme = Some(name.to_string());
            for (k, v) in COLOR_KEYS.iter().zip(cols.iter()) {
                self.colors.insert((*k).to_string(), (*v).to_string());
            }
        }
    }

    /// Cambia el modo de Ajustes sin tocar el tema ni los colores del widget.
    pub fn set_mode(&mut self, mode: &str) {
        let m = if is_valid_mode(mode) { mode } else { "auto" };
        self.mode = m.to_string();
    }

    /// Un color suelto deja el tema como personalizado (None), igual que en C#.
    pub fn set_color(&mut self, key: &str, hex: &str) {
        if is_hex(hex) {
            self.colors.insert(key.to_string(), hex.to_ascii_uppercase());
            self.theme = None;
        }
    }

    pub fn load(file: &Path) -> Self {
        let mut s = Self::default();
        let text = match fs::read_to_string(file) {
            Ok(t) => t,
            Err(_) => return s,
        };
        let obj = match serde_json::from_str::<Value>(&text) {
            Ok(Value::Object(m)) => m,
            _ => return s,
        };

        if let Some(st) = obj.get("style").and_then(|v| v.as_str()) {
            if st == "moderno" || st == "clasico" {
                s.style = st.to_string();
            }
        }
        if let Some(l) = obj.get("language").and_then(|v| v.as_str()) {
            if lang::is_valid_setting(l) {
                s.language = l.to_string();
            }
        }
        s.mode = match obj.get("mode") {
            Some(v) => v
                .as_str()
                .filter(|m| is_valid_mode(m))
                .unwrap_or("auto")
                .to_string(),
            None => "oscuro".to_string(),
        };
        if let Some(th) = obj.get("theme").and_then(|v| v.as_str()) {
            if theme_colors(th).is_some() {
                s.set_theme(th);
            }
        }
        for &k in &COLOR_KEYS {
            if let Some(v) = obj.get(k).and_then(|v| v.as_str()) {
                if is_hex(v) {
                    s.colors.insert(k.to_string(), v.to_ascii_uppercase());
                }
            }
        }
        if matches!(obj.get("theme"), Some(Value::Null)) {
            s.theme = None;
        }
        if let Some(font) = obj.get("font").and_then(|v| v.as_str()) {
            if !font.is_empty() && font.chars().count() <= 64 {
                s.font = font.to_string();
            }
        }
        s.font_size = num_in_range(obj.get("fontSize"), 6.0, 48.0, s.font_size as f64) as f32;
        s.opacity = num_in_range(obj.get("opacity"), 0.3, 1.0, s.opacity);
        if let Some(b) = obj.get("pinned").and_then(|v| v.as_bool()) {
            s.pinned = b;
        }
        if let Some(b) = obj.get("minimized").and_then(|v| v.as_bool()) {
            s.minimized = b;
        }
        if let Some(b) = obj.get("hidden").and_then(|v| v.as_bool()) {
            s.hidden = b;
        }
        if let Some(b) = obj.get("taskbar").and_then(|v| v.as_bool()) {
            s.taskbar = b;
        }
        if let Some(b) = obj.get("keepFloating").and_then(|v| v.as_bool()) {
            s.keep_floating = b;
        }
        if let Some(b) = obj.get("stripColumn").and_then(|v| v.as_bool()) {
            s.strip_column = b;
        }
        if let Some(arr) = obj.get("positions").and_then(|v| v.as_array()) {
            let mut positions = Vec::new();
            for item in arr {
                if let Some(p) = parse_saved_pos(item) {
                    positions.push(p);
                    if positions.len() >= MAX_SAVED {
                        break;
                    }
                }
            }
            s.positions = positions;
        }
        if let Some(b) = obj.get("showClaude").and_then(|v| v.as_bool()) {
            s.show_claude = b;
        }
        if let Some(b) = obj.get("showGemini").and_then(|v| v.as_bool()) {
            s.show_gemini = b;
        }
        // Al menos una IA visible: un archivo con ambas apagadas vuelve a mostrarlas.
        if !s.show_claude && !s.show_gemini {
            s.show_claude = true;
            s.show_gemini = true;
        }
        if let Some(b) = obj.get("notify").and_then(|v| v.as_bool()) {
            s.notify = b;
        }
        if let Some(arr) = obj.get("notifyAt").and_then(|v| v.as_array()) {
            if arr.len() == 2 {
                for (i, item) in arr.iter().enumerate() {
                    if let Some(n) = valid_notify_level(item) {
                        s.notify_at[i] = n;
                    }
                }
            }
        }
        if let Some(b) = obj.get("notifyPace").and_then(|v| v.as_bool()) {
            s.notify_pace = b;
        }
        if let Some(b) = obj.get("aiAdvice").and_then(|v| v.as_bool()) {
            s.ai_advice = b;
        }
        if let Some(b) = obj.get("aiChange").and_then(|v| v.as_bool()) {
            s.ai_change = b;
        }
        if let Some(b) = obj.get("checkUpdates").and_then(|v| v.as_bool()) {
            s.check_updates = b;
        }
        if let Some(hk_obj) = obj.get("hotkeys").and_then(|v| v.as_object()) {
            for (i, &k) in hotkeys::JSON_KEYS.iter().enumerate() {
                s.hotkeys[i] = hk_obj
                    .get(k)
                    .and_then(|v| v.as_str())
                    .and_then(Hotkey::parse);
            }
        }
        if let Some(arr) = obj.get("favorites").and_then(|v| v.as_array()) {
            let mut favs = Vec::new();
            for item in arr {
                if let Some(h) = item.as_str() {
                    if is_hex(h) {
                        let up = h.to_ascii_uppercase();
                        if !favs.contains(&up) {
                            favs.push(up);
                            if favs.len() >= 24 {
                                break;
                            }
                        }
                    }
                }
            }
            s.favorites = favs;
        }
        s
    }

    /// Primera vez: importa la apariencia del widget C# o del widget principal (solo lectura; nunca importa permisos).
    pub fn load_or_import(paths: &Paths) -> Self {
        let dest = paths.file("settings.json");
        if dest.exists() {
            return Self::load(&dest);
        }
        let csharp = paths.legacy_csharp_conf.join("settings.json");
        let main = paths.legacy_main_conf.join("settings.json");
        let src = if csharp.exists() {
            Some(csharp)
        } else if main.exists() {
            Some(main)
        } else {
            None
        };
        if let Some(src_path) = src {
            let s = Self::load(&src_path);
            let _ = s.save(&dest);
            s
        } else {
            Self::default()
        }
    }

    pub fn save(&self, file: &Path) -> io::Result<()> {
        let mut m = Map::new();
        m.insert("style".to_string(), Value::String(self.style.clone()));
        m.insert("mode".to_string(), Value::String(self.mode.clone()));
        m.insert("language".to_string(), Value::String(self.language.clone()));
        m.insert(
            "theme".to_string(),
            match &self.theme {
                Some(t) => Value::String(t.clone()),
                None => Value::Null,
            },
        );
        m.insert("font".to_string(), Value::String(self.font.clone()));
        m.insert("fontSize".to_string(), Value::from(self.font_size as f64));
        m.insert("opacity".to_string(), Value::from(self.opacity));
        m.insert("pinned".to_string(), Value::Bool(self.pinned));
        m.insert("minimized".to_string(), Value::Bool(self.minimized));
        m.insert("hidden".to_string(), Value::Bool(self.hidden));
        m.insert("taskbar".to_string(), Value::Bool(self.taskbar));
        m.insert("keepFloating".to_string(), Value::Bool(self.keep_floating));
        m.insert("stripColumn".to_string(), Value::Bool(self.strip_column));
        m.insert(
            "positions".to_string(),
            Value::Array(
                self.positions
                    .iter()
                    .map(|p| {
                        let mut pm = Map::new();
                        pm.insert("monitor".to_string(), Value::String(p.monitor.clone()));
                        pm.insert("right".to_string(), Value::from(p.right));
                        pm.insert("bottom".to_string(), Value::from(p.bottom));
                        Value::Object(pm)
                    })
                    .collect(),
            ),
        );
        m.insert("showClaude".to_string(), Value::Bool(self.show_claude));
        m.insert("showGemini".to_string(), Value::Bool(self.show_gemini));
        m.insert("notify".to_string(), Value::Bool(self.notify));
        m.insert(
            "notifyAt".to_string(),
            Value::Array(self.notify_at.iter().map(|&n| Value::from(n)).collect()),
        );
        m.insert("notifyPace".to_string(), Value::Bool(self.notify_pace));
        m.insert("aiAdvice".to_string(), Value::Bool(self.ai_advice));
        m.insert("aiChange".to_string(), Value::Bool(self.ai_change));
        m.insert("checkUpdates".to_string(), Value::Bool(self.check_updates));
        let mut hk_map = Map::new();
        for (&k, hk) in hotkeys::JSON_KEYS.iter().zip(self.hotkeys.iter()) {
            hk_map.insert(
                k.to_string(),
                match hk {
                    Some(h) => Value::String(h.to_string()),
                    None => Value::Null,
                },
            );
        }
        m.insert("hotkeys".to_string(), Value::Object(hk_map));
        m.insert(
            "favorites".to_string(),
            Value::Array(
                self.favorites
                    .iter()
                    .map(|f| Value::String(f.clone()))
                    .collect(),
            ),
        );
        for &k in &COLOR_KEYS {
            if let Some(v) = self.colors.get(k) {
                m.insert(k.to_string(), Value::String(v.clone()));
            }
        }
        let bytes = serde_json::to_vec(&Value::Object(m))
            .map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;
        write_atomic(file, &bytes)
    }
}

fn num_in_range(v: Option<&Value>, min: f64, max: f64, def: f64) -> f64 {
    match v.and_then(|x| x.as_f64()) {
        Some(n) if n.is_finite() && n >= min && n <= max => n,
        _ => def,
    }
}

fn valid_notify_level(v: &Value) -> Option<u8> {
    let n = v.as_u64()?;
    if (50..=100).contains(&n) && n % 5 == 0 {
        Some(n as u8)
    } else {
        None
    }
}

fn parse_saved_pos(v: &Value) -> Option<SavedPos> {
    let obj = v.as_object()?;
    let monitor = obj.get("monitor")?.as_str()?;
    if monitor.is_empty() || monitor.chars().count() > 256 {
        return None;
    }
    let right = obj.get("right")?.as_i64()?;
    let bottom = obj.get("bottom")?.as_i64()?;
    if !(-100_000..=100_000).contains(&right) || !(-100_000..=100_000).contains(&bottom) {
        return None;
    }
    Some(SavedPos {
        monitor: monitor.to_string(),
        right: right as i32,
        bottom: bottom as i32,
    })
}

#[derive(Clone, Debug, Default)]
pub struct Consent {
    pub usage: bool,
    pub account: bool,
    pub plan: bool,
    pub gemini: bool,
    pub names: bool,
    pub handoff: bool,
    pub share_file: bool,
}

impl Consent {
    pub fn notice_usage(paths: &Paths) -> String {
        tr!(
            "Leer el uso de tokens de Claude Code en este equipo ({}). Solo se usan contadores de tokens y fechas: el contenido de tus conversaciones se descarta sin mostrarse ni guardarse, y nada se envía a internet.",
            "Read Claude Code token usage on this PC ({}). Only token counts and timestamps are used: conversation content is discarded without being shown or saved, and nothing is sent to the internet.",
            paths.claude_dir.join("projects").display()
        )
    }

    pub fn notice_account() -> &'static str {
        lang::t(
            "Mostrar tu cuenta de Claude (email, nombre y organización) de la sesión de Claude Code de este equipo. Solo se usan esos campos.",
            "Show your Claude account (email, name, and organization) from the Claude Code session on this PC. Only those fields are used.",
        )
    }

    pub fn notice_plan(paths: &Paths) -> String {
        tr!(
            "Mostrar los límites reales de tu plan (5 horas y semanal) de la cuenta conectada en Claude Code. Para eso se lee el token de sesión de {} y se consulta api.anthropic.com, igual que /usage. El token solo se usa en memoria para esa consulta: nunca se guarda, se muestra ni se envía a otro sitio. Es un servicio interno de Claude Code y podría dejar de responder sin aviso.",
            "Show your real plan limits (5-hour and weekly) for the account signed into Claude Code. This reads the session token from {} and queries api.anthropic.com, just like /usage. The token is only used in memory for that request: it is never saved, shown, or sent elsewhere. This is an internal Claude Code endpoint and could stop responding without notice.",
            paths.claude_dir.join(".credentials.json").display()
        )
    }

    pub fn notice_gemini(paths: &Paths) -> String {
        tr!(
            "Mostrar el uso de Gemini en Antigravity: se ejecuta `agy usage --json` para leer los límites de 5 horas y semanal, y se leen los contadores de tokens y fechas de las bases locales de Antigravity ({}). El widget no lee tus credenciales de Google ni el contenido de tus conversaciones.",
            "Show Gemini usage in Antigravity: runs `agy usage --json` to read 5-hour and weekly limits, and reads token counts and timestamps from local Antigravity databases ({}). The widget never reads your Google credentials or conversation content.",
            paths.gemini_root.display()
        )
    }

    pub fn notice_names() -> &'static str {
        lang::t(
            "Leer también el nombre de la carpeta de cada proyecto y el nombre del modelo en los registros locales de Claude Code y Antigravity, para repartir el gasto y estimar su costo. Se guardan solo en este PC, nada se envía a internet y el contenido de tus conversaciones se sigue descartando.",
            "Also read each project's folder name and the model name from the local Claude Code and Antigravity logs, to break down usage and estimate its cost. They are kept only on this PC, nothing is sent to the internet, and conversation content is still discarded.",
        )
    }

    pub fn load(paths: &Paths) -> Self {
        let mut c = Self::default();
        let text = match fs::read_to_string(paths.file("consent.json")) {
            Ok(t) => t,
            Err(_) => return c,
        };
        let obj = match serde_json::from_str::<Value>(&text) {
            Ok(Value::Object(m)) => m,
            _ => return c,
        };
        c.usage = obj.get("usage").and_then(|v| v.as_bool()) == Some(true);
        c.account = obj.get("account").and_then(|v| v.as_bool()) == Some(true);
        c.plan = obj.get("plan").and_then(|v| v.as_bool()) == Some(true);
        c.gemini = obj.get("gemini").and_then(|v| v.as_bool()) == Some(true);
        c.names = obj.get("names").and_then(|v| v.as_bool()) == Some(true);
        c.handoff = obj.get("handoff").and_then(|v| v.as_bool()) == Some(true);
        c.share_file = obj.get("shareFile").and_then(|v| v.as_bool()) == Some(true);
        c
    }

    pub fn save(&self, paths: &Paths) -> io::Result<()> {
        let mut m = Map::new();
        m.insert("usage".to_string(), Value::Bool(self.usage));
        m.insert("account".to_string(), Value::Bool(self.account));
        m.insert("plan".to_string(), Value::Bool(self.plan));
        m.insert("gemini".to_string(), Value::Bool(self.gemini));
        m.insert("names".to_string(), Value::Bool(self.names));
        m.insert("handoff".to_string(), Value::Bool(self.handoff));
        m.insert("shareFile".to_string(), Value::Bool(self.share_file));
        m.insert("at".to_string(), Value::String(format_iso_utc(now_ms())));
        let bytes = serde_json::to_vec(&Value::Object(m))
            .map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;
        write_atomic(&paths.file("consent.json"), &bytes)
    }

    /// Sin permiso no queda nada derivado: permisos, cachés, avisos y sus temporales fuera.
    pub fn revoke(paths: &Paths) {
        for name in [
            "consent.json",
            "usage-cache.bin",
            "plan-cache.json",
            "gemini-cache.json",
            "notices.json",
            "version-check.json",
        ] {
            let _ = fs::remove_file(paths.file(name));
            let _ = fs::remove_file(paths.file(&format!("{}.tmp", name)));
        }
        crate::ai_notice::remove_all(paths);
    }
}

// Inicio automático con Windows: misma lógica del registro que Config.cs, con nombre AIQuotaBar.
pub struct Startup;

impl Startup {
    const RUN_KEY: &'static str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const APPROVED_KEY: &'static str =
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
    const NAME: &'static str = "AIQuotaBar";

    pub fn is_enabled() -> bool {
        let run_key = match open_hkcu(Self::RUN_KEY, KEY_READ) {
            Some(k) => k,
            None => return false,
        };
        let app_key = match open_hkcu(Self::APPROVED_KEY, KEY_READ) {
            Some(k) => k,
            None => return false,
        };
        let has_run = query_value_exists(run_key.0, Self::NAME);
        let state = query_binary(app_key.0, Self::NAME);
        has_run && state.as_deref().is_some_and(|b| !b.is_empty() && (b[0] & 1) == 0)
    }

    pub fn set_enabled(enabled: bool) -> io::Result<()> {
        if enabled {
            let exe = std::env::current_exe()?;
            Self::set_enabled_for(true, &exe)
        } else {
            Self::set_enabled_for(false, Path::new(""))
        }
    }

    /// Registra o elimina el inicio con Windows apuntando a `exe`.
    pub fn set_enabled_for(enabled: bool, exe: &Path) -> io::Result<()> {
        let run_key = create_hkcu(Self::RUN_KEY)?;
        let app_key = create_hkcu(Self::APPROVED_KEY)?;
        let name_w = wide_str(OsStr::new(Self::NAME));
        if enabled {
            let cmd = format!("\"{}\" --startup", exe.display());
            let cmd_w = wide_str(OsStr::new(&cmd));
            let rc1 = unsafe {
                RegSetValueExW(
                    run_key.0,
                    name_w.as_ptr(),
                    0,
                    REG_SZ,
                    cmd_w.as_ptr() as *const u8,
                    (cmd_w.len() * 2) as u32,
                )
            };
            if rc1 != 0 {
                return Err(io::Error::from_raw_os_error(rc1 as i32));
            }
            // Mismo valor que escribe Windows al activar una entrada en Aplicaciones de inicio.
            let approved: [u8; 12] = [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
            let rc2 = unsafe {
                RegSetValueExW(
                    app_key.0,
                    name_w.as_ptr(),
                    0,
                    REG_BINARY,
                    approved.as_ptr(),
                    approved.len() as u32,
                )
            };
            if rc2 != 0 {
                return Err(io::Error::from_raw_os_error(rc2 as i32));
            }
        } else {
            for h in [run_key.0, app_key.0] {
                let rc = unsafe { RegDeleteValueW(h, name_w.as_ptr()) };
                if rc != 0 && rc != ERROR_FILE_NOT_FOUND {
                    return Err(io::Error::from_raw_os_error(rc as i32));
                }
            }
        }
        Ok(())
    }
}

struct RegHandle(HKEY);
impl Drop for RegHandle {
    fn drop(&mut self) {
        unsafe {
            RegCloseKey(self.0);
        }
    }
}

fn open_hkcu(subkey: &str, access: u32) -> Option<RegHandle> {
    let sub_w = wide_str(OsStr::new(subkey));
    let mut h: HKEY = std::ptr::null_mut();
    let rc = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, sub_w.as_ptr(), 0, access, &mut h) };
    if rc == 0 {
        Some(RegHandle(h))
    } else {
        None
    }
}

fn create_hkcu(subkey: &str) -> io::Result<RegHandle> {
    let sub_w = wide_str(OsStr::new(subkey));
    let mut h: HKEY = std::ptr::null_mut();
    let rc = unsafe { RegCreateKeyW(HKEY_CURRENT_USER, sub_w.as_ptr(), &mut h) };
    if rc == 0 {
        Ok(RegHandle(h))
    } else {
        Err(io::Error::from_raw_os_error(rc as i32))
    }
}

fn query_value_exists(h: HKEY, name: &str) -> bool {
    let name_w = wide_str(OsStr::new(name));
    let mut ty: u32 = 0;
    let mut len: u32 = 0;
    let rc = unsafe {
        RegQueryValueExW(
            h,
            name_w.as_ptr(),
            std::ptr::null_mut(),
            &mut ty,
            std::ptr::null_mut(),
            &mut len,
        )
    };
    rc == 0
}

fn query_binary(h: HKEY, name: &str) -> Option<Vec<u8>> {
    let name_w = wide_str(OsStr::new(name));
    let mut ty: u32 = 0;
    let mut len: u32 = 0;
    let rc = unsafe {
        RegQueryValueExW(
            h,
            name_w.as_ptr(),
            std::ptr::null_mut(),
            &mut ty,
            std::ptr::null_mut(),
            &mut len,
        )
    };
    if rc != 0 || ty != REG_BINARY || len == 0 || len > 1024 {
        return None;
    }
    let mut buf = vec![0u8; len as usize];
    let rc = unsafe {
        RegQueryValueExW(
            h,
            name_w.as_ptr(),
            std::ptr::null_mut(),
            &mut ty,
            buf.as_mut_ptr(),
            &mut len,
        )
    };
    if rc == 0 && ty == REG_BINARY {
        buf.truncate(len as usize);
        Some(buf)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_ai_hidden_in_file_load_as_visible() {
        let file = std::env::temp_dir().join("aqb-show-test-settings.json");
        fs::write(&file, r#"{"showClaude": false, "showGemini": false}"#).unwrap();
        let s = Settings::load(&file);
        let _ = fs::remove_file(&file);
        assert!(s.show_claude && s.show_gemini);
    }

    #[test]
    fn one_hidden_ai_stays_hidden_on_load() {
        let file = std::env::temp_dir().join("aqb-show-test-one.json");
        fs::write(&file, r#"{"showGemini": false}"#).unwrap();
        let s = Settings::load(&file);
        let _ = fs::remove_file(&file);
        assert!(s.show_claude && !s.show_gemini);
    }

    #[test]
    fn notify_settings_round_trip_and_invalid_fallback() {
        let file = std::env::temp_dir().join("aqb-notify-test-settings.json");
        let mut s = Settings::default();
        assert!(s.notify);
        assert_eq!(s.notify_at, [80, 95]);
        assert!(s.notify_pace);
        assert!(s.ai_advice);
        assert!(s.ai_change);
        assert!(s.check_updates);
        assert_eq!(s.hotkeys, [None; hotkeys::COUNT]);

        s.notify = false;
        s.notify_at = [70, 90];
        s.notify_pace = false;
        s.ai_advice = false;
        s.ai_change = false;
        s.check_updates = false;
        s.hotkeys = [
            Hotkey::parse("Ctrl+Alt+F9"),
            None,
            Hotkey::parse("Ctrl+Mayús+Q"),
            Hotkey::parse("Alt+Num 5"),
            Hotkey::parse("Ctrl+Mayús+P"),
        ];
        s.save(&file).unwrap();
        let loaded = Settings::load(&file);
        assert!(!loaded.notify);
        assert_eq!(loaded.notify_at, [70, 90]);
        assert!(!loaded.notify_pace);
        assert!(!loaded.ai_advice);
        assert!(!loaded.ai_change);
        assert!(!loaded.check_updates);
        assert_eq!(loaded.hotkeys, s.hotkeys);

        // Atajos inválidos o nulos en JSON cargan como None sin descartar los válidos.
        fs::write(
            &file,
            r#"{"hotkeys": {"toggle": "Ctrl+Alt+Q", "refresh": "Alt+F4", "settings": "Mayús+F9", "taskbar": null}}"#,
        )
        .unwrap();
        let hk_partial = Settings::load(&file);
        assert_eq!(
            hk_partial.hotkeys,
            [None, None, Hotkey::parse("Mayús+F9"), None, None]
        );

        // Un nivel inválido mantiene su defecto sin descartar el otro; notifyPace ausente cae a true.
        fs::write(&file, r#"{"notify": true, "notifyAt": [45, 85]}"#).unwrap();
        let partial = Settings::load(&file);
        assert!(partial.notify);
        assert_eq!(partial.notify_at, [80, 85]);
        assert!(partial.notify_pace);
        assert!(partial.ai_advice);
        assert!(partial.ai_change);

        // Valores inválidos para notifyPace / aiAdvice / aiChange vuelven al defecto (true).
        for bad in [
            r#"{"notifyPace": "no", "aiAdvice": "no", "aiChange": "no"}"#,
            r#"{"notifyPace": 0, "aiAdvice": 0, "aiChange": 0}"#,
            r#"{"notifyPace": null, "aiAdvice": null, "aiChange": null}"#,
        ] {
            fs::write(&file, bad).unwrap();
            let loaded_bad = Settings::load(&file);
            assert!(loaded_bad.notify_pace);
            assert!(loaded_bad.ai_advice);
            assert!(loaded_bad.ai_change);
        }

        // Valores fuera de rango, no múltiplos de 5 o largo distinto vuelven al defecto.
        for bad in [
            r#"{"notifyAt": [73, 105]}"#,
            r#"{"notifyAt": [70]}"#,
            r#"{"notifyAt": [70, 80, 90]}"#,
            r#"{"notifyAt": ["80", null]}"#,
        ] {
            fs::write(&file, bad).unwrap();
            assert_eq!(Settings::load(&file).notify_at, [80, 95]);
        }
        let _ = fs::remove_file(&file);
    }

    #[test]
    fn positions_keep_floating_and_card_mode() {
        let mut s = Settings::default();
        assert!(!s.keep_floating);
        assert!(!s.strip_column);
        assert!(s.positions.is_empty());

        // Tabla de verdad de card_mode.
        for (tb, kf, want) in [
            (false, false, false),
            (false, true, false),
            (true, false, true),
            (true, true, false),
        ] {
            s.taskbar = tb;
            s.keep_floating = kf;
            assert_eq!(s.card_mode(), want);
        }

        let file = std::env::temp_dir().join("aqb-pos-test-settings.json");
        s.keep_floating = true;
        s.strip_column = true;
        s.positions = vec![
            SavedPos {
                monitor: r"\\?\DISPLAY#PHN1#1&0&UID1#{guid}".to_string(),
                right: 16,
                bottom: 48,
            },
            SavedPos {
                monitor: r"\\.\DISPLAY1".to_string(),
                right: -10,
                bottom: 100_000,
            },
        ];
        s.save(&file).unwrap();
        let loaded = Settings::load(&file);
        assert!(loaded.keep_floating);
        assert!(loaded.strip_column);
        assert_eq!(loaded.positions, s.positions);

        // Descarta entradas inválidas y recorta al máximo permitido.
        let long_id = "x".repeat(257);
        let raw = format!(
            r#"{{
                "keepFloating": true,
                "positions": [
                    {{"monitor": "", "right": 10, "bottom": 10}},
                    {{"monitor": "{long_id}", "right": 10, "bottom": 10}},
                    {{"monitor": "M0", "right": 10.5, "bottom": 10}},
                    {{"monitor": "M0", "right": "10", "bottom": 10}},
                    {{"monitor": "M0", "right": 100001, "bottom": 10}},
                    {{"monitor": "M0", "right": 10, "bottom": -100001}},
                    {{"monitor": "M1", "right": 1, "bottom": 2}},
                    {{"monitor": "M2", "right": 3, "bottom": 4}},
                    {{"monitor": "M3", "right": 5, "bottom": 6}},
                    {{"monitor": "M4", "right": 7, "bottom": 8}},
                    {{"monitor": "M5", "right": 9, "bottom": 10}}
                ]
            }}"#
        );
        fs::write(&file, raw).unwrap();
        let filtered = Settings::load(&file);
        let _ = fs::remove_file(&file);
        assert!(filtered.keep_floating);
        assert_eq!(filtered.positions.len(), MAX_SAVED);
        assert_eq!(filtered.positions[0].monitor, "M1");
        assert_eq!(filtered.positions[MAX_SAVED - 1].monitor, "M4");
    }

    #[test]
    fn language_round_trip_and_invalid_fallback() {
        let file = std::env::temp_dir().join("aqb-lang-test-settings.json");
        let mut s = Settings::default();
        assert_eq!(s.language, "auto");

        for val in std::iter::once("auto").chain(lang::LANGUAGES.iter().map(|l| l.code)) {
            s.language = val.to_string();
            s.save(&file).unwrap();
            assert_eq!(Settings::load(&file).language, val);
        }

        for bad in [
            r#"{"language": "it"}"#,
            r#"{"language": ""}"#,
            r#"{"language": "ES"}"#,
            r#"{"language": 42}"#,
            r#"{"language": null}"#,
        ] {
            fs::write(&file, bad).unwrap();
            assert_eq!(Settings::load(&file).language, "auto");
        }
        let _ = fs::remove_file(&file);
    }

    #[test]
    fn legacy_four_hotkeys_leave_pin_empty_and_pin_round_trips() {
        let file = std::env::temp_dir().join("aqb-pin-hotkey-test-settings.json");

        // Archivo previo con cuatro atajos: el quinto ("pin") carga como None.
        fs::write(
            &file,
            r#"{"hotkeys": {"toggle": "Ctrl+Mayús+Q", "refresh": "Alt+R", "settings": "Mayús+F9", "taskbar": "Alt+Num 5"}}"#,
        )
        .unwrap();
        let legacy = Settings::load(&file);
        assert_eq!(
            legacy.hotkeys,
            [
                Hotkey::parse("Ctrl+Mayús+Q"),
                Hotkey::parse("Alt+R"),
                Hotkey::parse("Mayús+F9"),
                Hotkey::parse("Alt+Num 5"),
                None,
            ]
        );

        // "pin" sobrevive al guardado y recarga.
        let mut s = legacy;
        s.hotkeys[4] = Hotkey::parse("Alt+P");
        s.save(&file).unwrap();
        let raw = fs::read_to_string(&file).unwrap();
        assert!(raw.contains(r#""pin":"Alt+P""#));
        let reloaded = Settings::load(&file);
        assert_eq!(reloaded.hotkeys, s.hotkeys);
        let _ = fs::remove_file(&file);
    }

    #[test]
    fn set_mode_and_set_theme_are_independent() {
        // set_mode no toca tema ni colores para ningún tema predefinido.
        for &(id, _) in &THEMES {
            let mut s = Settings::default();
            s.set_theme(id);
            let orig_theme = s.theme.clone();
            let orig_colors = s.colors.clone();
            for mode in ["auto", "claro", "oscuro"] {
                s.set_mode(mode);
                assert_eq!(s.mode, mode);
                assert_eq!(s.theme, orig_theme);
                assert_eq!(s.colors, orig_colors);
            }
            s.set_mode("invalido");
            assert_eq!(s.mode, "auto");
            assert_eq!(s.theme, orig_theme);
            assert_eq!(s.colors, orig_colors);
        }

        // set_mode no toca tema ni colores con tema personalizado.
        let mut custom = Settings::default();
        custom.set_color("bg", "#102030");
        custom.set_color("bar", "#405060");
        let orig_colors = custom.colors.clone();
        for mode in ["claro", "oscuro", "auto"] {
            custom.set_mode(mode);
            assert_eq!(custom.mode, mode);
            assert_eq!(custom.theme, None);
            assert_eq!(custom.colors, orig_colors);
        }

        // set_theme conserva el modo elegido.
        for mode in ["auto", "claro", "oscuro"] {
            let mut s = Settings::default();
            s.set_mode(mode);
            for &(id, cols) in &THEMES {
                s.set_theme(id);
                assert_eq!(s.mode, mode);
                assert_eq!(s.theme.as_deref(), Some(id));
                assert_eq!(s.colors.get("bg").map(String::as_str), Some(cols[0]));
            }
        }
    }

    #[test]
    fn load_mode_and_themes_round_trip_and_preserve_edited_colors() {
        let file = std::env::temp_dir().join("aqb-mode-decoupled-test.json");
        let missing = std::env::temp_dir().join("aqb-mode-decoupled-missing-99999.json");
        let _ = fs::remove_file(&missing);

        // Sin archivo -> modo auto por defecto.
        let def = Settings::load(&missing);
        assert_eq!(def.mode, "auto");
        assert_eq!(def.theme.as_deref(), Some("Turquesa"));

        // Archivo sin clave `mode` -> conserva tema y colores y da modo oscuro.
        fs::write(
            &file,
            r##"{"theme": "Claro", "bg": "#F6F8FA", "fg": "#1F2328"}"##,
        )
        .unwrap();
        let no_mode = Settings::load(&file);
        assert_eq!(no_mode.mode, "oscuro");
        assert_eq!(no_mode.theme.as_deref(), Some("Claro"));
        assert_eq!(no_mode.colors.get("bg").map(String::as_str), Some("#F6F8FA"));
        assert_eq!(no_mode.colors.get("fg").map(String::as_str), Some("#1F2328"));

        // Archivo con `mode` inválido -> auto, conservando tema y colores.
        for bad in [
            r#"{"mode": "noche", "theme": "Nord"}"#,
            r#"{"mode": "", "theme": "Nord"}"#,
            r#"{"mode": 123, "theme": "Nord"}"#,
            r#"{"mode": null, "theme": "Nord"}"#,
        ] {
            fs::write(&file, bad).unwrap();
            let s = Settings::load(&file);
            assert_eq!(s.mode, "auto");
            assert_eq!(s.theme.as_deref(), Some("Nord"));
            assert_eq!(s.colors.get("bg").map(String::as_str), Some("#2E3440"));
        }

        // Guardar y recargar es estable para cada tema con cada modo.
        for &(id, _) in &THEMES {
            for mode in ["auto", "claro", "oscuro"] {
                let mut s = Settings::default();
                s.set_theme(id);
                s.set_mode(mode);
                s.save(&file).unwrap();
                let loaded = Settings::load(&file);
                assert_eq!(loaded.mode, mode, "tema={id}");
                assert_eq!(loaded.theme.as_deref(), Some(id), "mode={mode}");
                assert_eq!(loaded.colors, s.colors, "tema={id} mode={mode}");
            }
        }

        // Colores editados en el archivo se conservan (con tema o personalizados).
        fs::write(
            &file,
            r##"{"mode": "claro", "theme": "Nord", "bg": "#112233", "bar": "#445566"}"##,
        )
        .unwrap();
        let edited = Settings::load(&file);
        assert_eq!(edited.mode, "claro");
        assert_eq!(edited.theme.as_deref(), Some("Nord"));
        assert_eq!(edited.colors.get("bg").map(String::as_str), Some("#112233"));
        assert_eq!(edited.colors.get("bar").map(String::as_str), Some("#445566"));
        assert_eq!(edited.colors.get("fg").map(String::as_str), Some("#ECEFF4"));

        fs::write(
            &file,
            r##"{"theme": null, "bg": "#112233", "fg": "#EEEEEE", "bar": "#445566"}"##,
        )
        .unwrap();
        let custom = Settings::load(&file);
        assert_eq!(custom.mode, "oscuro");
        assert_eq!(custom.theme, None);
        assert_eq!(custom.colors.get("bg").map(String::as_str), Some("#112233"));
        assert_eq!(custom.colors.get("fg").map(String::as_str), Some("#EEEEEE"));
        assert_eq!(custom.colors.get("bar").map(String::as_str), Some("#445566"));

        let _ = fs::remove_file(&file);
    }

    #[test]
    fn consent_round_trip_and_missing_names_defaults_false() {
        let dir = std::env::temp_dir().join("aqb-consent-names-test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let paths = Paths {
            conf: dir.clone(),
            legacy_csharp_conf: dir.clone(),
            legacy_main_conf: dir.clone(),
            claude_dir: dir.clone(),
            claude_json: dir.join(".claude.json"),
            gemini_root: dir.clone(),
            gemini_dirs: Vec::new(),
        };

        assert!(!Consent::default().names);
        assert!(!Consent::default().handoff);
        assert!(!Consent::default().share_file);
        assert!(!Consent::load(&paths).names);
        assert!(!Consent::load(&paths).handoff);
        assert!(!Consent::load(&paths).share_file);

        // Archivo previo sin claves "names", "handoff" ni "shareFile" -> false.
        fs::write(
            paths.file("consent.json"),
            r#"{"usage":true,"account":true,"plan":false,"gemini":true}"#,
        )
        .unwrap();
        let legacy = Consent::load(&paths);
        assert!(
            legacy.usage
                && legacy.account
                && !legacy.plan
                && legacy.gemini
                && !legacy.names
                && !legacy.handoff
                && !legacy.share_file
        );

        // Valores no booleanos en "handoff" / "shareFile" -> carga estricta false.
        fs::write(
            paths.file("consent.json"),
            r#"{"usage":true,"handoff":"true","shareFile":1}"#,
        )
        .unwrap();
        let strict = Consent::load(&paths);
        assert!(!strict.handoff && !strict.share_file);

        // Guardado y recarga con names, handoff y shareFile en true y en false.
        let mut c = legacy;
        c.names = true;
        c.handoff = true;
        c.share_file = true;
        c.save(&paths).unwrap();
        let loaded = Consent::load(&paths);
        assert!(loaded.names && loaded.handoff && loaded.share_file && loaded.usage && loaded.gemini);

        c.names = false;
        c.handoff = false;
        c.share_file = false;
        c.save(&paths).unwrap();
        let reloaded = Consent::load(&paths);
        assert!(!reloaded.names && !reloaded.handoff && !reloaded.share_file);

        Consent::revoke(&paths);
        assert!(!paths.file("consent.json").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn all_themes_meet_contrast_thresholds() {
        use crate::gfx::Color;
        for &(id, cols) in &THEMES {
            let bg = Color::from_hex(cols[0]).unwrap();
            for (i, &key) in COLOR_KEYS.iter().enumerate().skip(1) {
                let c = Color::from_hex(cols[i]).unwrap();
                let min = if key == "fg" { 4.5 } else { 3.0 };
                let ratio = util::contrast_ratio(c, bg);
                assert!(
                    ratio >= min,
                    "tema {id} {key} ({}) sobre bg ({}): {ratio:.2} < {min}",
                    cols[i],
                    cols[0]
                );
            }
        }
    }
}
