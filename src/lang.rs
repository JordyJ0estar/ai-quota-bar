// Idioma de la interfaz: 9 idiomas con detección del idioma de Windows y tablas JSON incrustadas.
use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

#[link(name = "kernel32")]
extern "system" {
    fn GetUserDefaultUILanguage() -> u16;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Lang {
    Es = 0,
    En = 1,
    Zh = 2,
    Hi = 3,
    Pt = 4,
    Fr = 5,
    Ru = 6,
    De = 7,
    Ja = 8,
}

#[derive(Clone, Copy, Debug)]
pub struct LangInfo {
    pub lang: Lang,
    pub code: &'static str,
    pub native: &'static str,
    pub win_primary: u16,
}

// Tabla única de idiomas: orden de selector, códigos guardados, nombres nativos e ID primario de Windows.
pub const LANGUAGES: [LangInfo; 9] = [
    LangInfo {
        lang: Lang::Es,
        code: "es",
        native: "Español",
        win_primary: 0x0A,
    },
    LangInfo {
        lang: Lang::En,
        code: "en",
        native: "English",
        win_primary: 0x09,
    },
    LangInfo {
        lang: Lang::Zh,
        code: "zh",
        native: "中文（简体）",
        win_primary: 0x04,
    },
    LangInfo {
        lang: Lang::Hi,
        code: "hi",
        native: "हिन्दी",
        win_primary: 0x39,
    },
    LangInfo {
        lang: Lang::Pt,
        code: "pt",
        native: "Português (Brasil)",
        win_primary: 0x16,
    },
    LangInfo {
        lang: Lang::Fr,
        code: "fr",
        native: "Français",
        win_primary: 0x0C,
    },
    LangInfo {
        lang: Lang::Ru,
        code: "ru",
        native: "Русский",
        win_primary: 0x19,
    },
    LangInfo {
        lang: Lang::De,
        code: "de",
        native: "Deutsch",
        win_primary: 0x07,
    },
    LangInfo {
        lang: Lang::Ja,
        code: "ja",
        native: "日本語",
        win_primary: 0x11,
    },
];

impl Lang {
    #[cfg(test)]
    pub fn code(self) -> &'static str {
        LANGUAGES[self as usize].code
    }

    pub fn native(self) -> &'static str {
        LANGUAGES[self as usize].native
    }

    fn from_u8(v: u8) -> Self {
        LANGUAGES
            .get(v as usize)
            .map(|info| info.lang)
            .unwrap_or(Lang::Es)
    }
}

pub type Txt = (&'static str, &'static str);

/// Constructor explícito para tablas de texto (`Txt`), detectable por el escáner de claves.
pub const fn tx(es: &'static str, en: &'static str) -> Txt {
    (es, en)
}

pub fn from_code(code: &str) -> Option<Lang> {
    LANGUAGES
        .iter()
        .find(|info| info.code == code)
        .map(|info| info.lang)
}

pub fn is_valid_setting(value: &str) -> bool {
    value == "auto" || from_code(value).is_some()
}

// Valor inicial 0 (Es) para que las pruebas unitarias sigan viendo español sin tocar estado global.
static CURRENT: AtomicU8 = AtomicU8::new(0);

pub fn current() -> Lang {
    Lang::from_u8(CURRENT.load(Ordering::Acquire))
}

pub fn set(lang: Lang) {
    CURRENT.store(lang as u8, Ordering::Release);
}

type Table = HashMap<&'static str, &'static str>;

static TABLE_ZH: OnceLock<Table> = OnceLock::new();
static TABLE_HI: OnceLock<Table> = OnceLock::new();
static TABLE_PT: OnceLock<Table> = OnceLock::new();
static TABLE_FR: OnceLock<Table> = OnceLock::new();
static TABLE_RU: OnceLock<Table> = OnceLock::new();
static TABLE_DE: OnceLock<Table> = OnceLock::new();
static TABLE_JA: OnceLock<Table> = OnceLock::new();

fn raw_table(lang: Lang) -> Option<&'static str> {
    match lang {
        Lang::Es | Lang::En => None,
        Lang::Zh => Some(include_str!("i18n/zh.json")),
        Lang::Hi => Some(include_str!("i18n/hi.json")),
        Lang::Pt => Some(include_str!("i18n/pt.json")),
        Lang::Fr => Some(include_str!("i18n/fr.json")),
        Lang::Ru => Some(include_str!("i18n/ru.json")),
        Lang::De => Some(include_str!("i18n/de.json")),
        Lang::Ja => Some(include_str!("i18n/ja.json")),
    }
}

fn parse_table(raw: &'static str) -> Table {
    let parsed: HashMap<String, String> = serde_json::from_str(raw).unwrap_or_default();
    let mut map = HashMap::with_capacity(parsed.len());
    for (k, v) in parsed {
        let k_static: &'static str = Box::leak(k.into_boxed_str());
        let v_static: &'static str = Box::leak(v.into_boxed_str());
        map.insert(k_static, v_static);
    }
    map
}

fn table_for(lang: Lang) -> Option<&'static Table> {
    let slot = match lang {
        Lang::Es | Lang::En => return None,
        Lang::Zh => &TABLE_ZH,
        Lang::Hi => &TABLE_HI,
        Lang::Pt => &TABLE_PT,
        Lang::Fr => &TABLE_FR,
        Lang::Ru => &TABLE_RU,
        Lang::De => &TABLE_DE,
        Lang::Ja => &TABLE_JA,
    };
    let raw = raw_table(lang)?;
    Some(slot.get_or_init(|| parse_table(raw)))
}

/// Busca una clave inglesa en la tabla del idioma; si falta, devuelve el inglés sin fallar.
pub fn lookup(lang: Lang, en: &'static str) -> &'static str {
    match lang {
        Lang::Es | Lang::En => en,
        other => table_for(other)
            .and_then(|m| m.get(en).copied())
            .unwrap_or(en),
    }
}

pub fn pick_for(lang: Lang, txt: Txt) -> &'static str {
    match lang {
        Lang::Es => txt.0,
        Lang::En => txt.1,
        other => lookup(other, txt.1),
    }
}

pub fn pick(txt: Txt) -> &'static str {
    pick_for(current(), txt)
}

pub fn t(es: &'static str, en: &'static str) -> &'static str {
    pick((es, en))
}

/// Rellena `{}` secuenciales y `{0}`, `{1}` posicionales en una plantilla traducida; nunca entra en pánico.
pub fn format_template(tmpl: &str, args: &[String]) -> String {
    let bytes = tmpl.as_bytes();
    let mut out = String::with_capacity(tmpl.len() + args.iter().map(String::len).sum::<usize>());
    let mut i = 0usize;
    let mut auto_idx = 0usize;

    while i < bytes.len() {
        match bytes[i] {
            b'{' => {
                if i + 1 < bytes.len() && bytes[i + 1] == b'{' {
                    out.push('{');
                    i += 2;
                    continue;
                }
                if let Some(rel_end) = bytes[i + 1..].iter().position(|&b| b == b'}') {
                    let inner = &tmpl[i + 1..i + 1 + rel_end];
                    if inner.is_empty() {
                        if let Some(val) = args.get(auto_idx) {
                            out.push_str(val);
                        } else {
                            out.push_str("{}");
                        }
                        auto_idx += 1;
                        i += 2;
                        continue;
                    }
                    if inner.bytes().all(|b| b.is_ascii_digit()) {
                        if let Ok(idx) = inner.parse::<usize>() {
                            if let Some(val) = args.get(idx) {
                                out.push_str(val);
                                i += rel_end + 2;
                                continue;
                            }
                        }
                    }
                }
                out.push('{');
                i += 1;
            }
            b'}' => {
                if i + 1 < bytes.len() && bytes[i + 1] == b'}' {
                    out.push('}');
                    i += 2;
                } else {
                    out.push('}');
                    i += 1;
                }
            }
            _ => {
                let ch = tmpl[i..].chars().next().unwrap();
                out.push(ch);
                i += ch.len_utf8();
            }
        }
    }
    out
}

/// Resuelve el idioma efectivo a partir del ajuste guardado y el ID primario de Windows.
pub fn resolve(setting: &str, windows_primary_lang: u16) -> Lang {
    if let Some(explicit) = from_code(setting) {
        return explicit;
    }
    LANGUAGES
        .iter()
        .find(|info| info.win_primary == windows_primary_lang)
        .map(|info| info.lang)
        .unwrap_or(Lang::En)
}

/// Aplica el idioma según el ajuste y el idioma de visualización actual de Windows.
pub fn apply(setting: &str) {
    let primary = unsafe { GetUserDefaultUILanguage() } & 0x03FF;
    set(resolve(setting, primary));
}

#[macro_export]
macro_rules! tr {
    ($es:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        match $crate::lang::current() {
            $crate::lang::Lang::Es => format!($es $(, $arg)*),
            $crate::lang::Lang::En => format!($en $(, $arg)*),
            other => {
                let tmpl = $crate::lang::lookup(other, $en);
                let args: &[String] = &[$(format!("{}", $arg)),*];
                $crate::lang::format_template(tmpl, args)
            }
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, HashSet};
    use std::fs;
    use std::path::Path;

    #[test]
    fn resolve_handles_explicit_auto_and_unknown() {
        // Cada idioma explícito prevalece sobre el idioma de Windows.
        for info in &LANGUAGES {
            assert_eq!(resolve(info.code, 0x00), info.lang);
            assert_eq!(resolve(info.code, 0x09), info.lang);
            assert_eq!(resolve(info.code, 0x0A), info.lang);
            assert!(is_valid_setting(info.code));
        }
        assert!(is_valid_setting("auto"));
        assert!(!is_valid_setting(""));
        assert!(!is_valid_setting("it"));
        assert!(!is_valid_setting("ES"));

        // Automático sigue la tabla de ID primarios de Windows; desconocido cae a inglés.
        for info in &LANGUAGES {
            assert_eq!(resolve("auto", info.win_primary), info.lang);
            assert_eq!(resolve("", info.win_primary), info.lang);
            assert_eq!(resolve("it", info.win_primary), info.lang);
        }
        assert_eq!(resolve("auto", 0x00), Lang::En);
        assert_eq!(resolve("auto", 0x10), Lang::En); // italiano -> En
        assert_eq!(resolve("auto", 0x12), Lang::En); // coreano -> En
    }

    #[test]
    fn pick_for_selects_expected_language_and_falls_back_to_english() {
        assert_eq!(pick_for(Lang::Es, tx("Hola", "Hello")), "Hola");
        assert_eq!(pick_for(Lang::En, tx("Hola", "Hello")), "Hello");
        // Clave inexistente en la tabla cae al inglés sin pánico.
        assert_eq!(
            pick_for(Lang::Fr, tx("Texto de prueba", "Missing test key")),
            "Missing test key"
        );
    }

    #[test]
    fn format_template_handles_sequential_positional_escapes_and_edges() {
        let args = vec!["Claude".to_string(), "82%".to_string(), "07:00".to_string()];
        assert_eq!(
            format_template("{}: {} used (reset {})", &args),
            "Claude: 82% used (reset 07:00)"
        );
        // Reordenación con índices posicionales.
        assert_eq!(
            format_template("Reset {2} — {1} ({0})", &args),
            "Reset 07:00 — 82% (Claude)"
        );
        // Llaves escapadas y casos límite sin pánico.
        assert_eq!(format_template("{{}} {}", &args), "{} Claude");
        assert_eq!(format_template("{9} {abc} {", &args), "{9} {abc} {");
        assert_eq!(format_template("{} {}", &["solo".to_string()]), "solo {}");
    }

    #[test]
    fn tr_evaluates_arguments_once_in_active_branch() {
        let mut calls = 0usize;
        let out = tr!(
            "valor {}",
            "value {}",
            {
                calls += 1;
                42
            }
        );
        assert_eq!(calls, 1);
        assert_eq!(out, "valor 42");
    }

    // --- Escáner de claves en src/*.rs y prueba de completitud de las 7 tablas ---

    #[derive(Clone, Debug)]
    struct ExtractedKey {
        en: String,
        es: String,
        file: String,
    }

    struct Scanner<'a> {
        src: &'a str,
        b: &'a [u8],
        pos: usize,
    }

    impl<'a> Scanner<'a> {
        fn new(src: &'a str) -> Self {
            Self {
                src,
                b: src.as_bytes(),
                pos: 0,
            }
        }

        fn peek(&self) -> Option<u8> {
            self.b.get(self.pos).copied()
        }

        fn starts_with(&self, s: &str) -> bool {
            self.src[self.pos..].starts_with(s)
        }

        fn skip_ws_and_comments(&mut self) {
            loop {
                while self.pos < self.b.len() && self.b[self.pos].is_ascii_whitespace() {
                    self.pos += 1;
                }
                if self.starts_with("//") {
                    self.pos += 2;
                    while self.pos < self.b.len() && self.b[self.pos] != b'\n' {
                        self.pos += 1;
                    }
                    continue;
                }
                if self.starts_with("/*") {
                    self.pos += 2;
                    let mut depth = 1usize;
                    while self.pos < self.b.len() && depth > 0 {
                        if self.starts_with("/*") {
                            depth += 1;
                            self.pos += 2;
                        } else if self.starts_with("*/") {
                            depth -= 1;
                            self.pos += 2;
                        } else {
                            self.pos += 1;
                        }
                    }
                    continue;
                }
                break;
            }
        }

        fn parse_string_literal(&mut self) -> Option<String> {
            self.skip_ws_and_comments();
            // Cadena cruda: r"...", r#"..."#
            if self.peek() == Some(b'r') {
                let save = self.pos;
                self.pos += 1;
                let mut hashes = 0usize;
                while self.peek() == Some(b'#') {
                    hashes += 1;
                    self.pos += 1;
                }
                if self.peek() == Some(b'"') {
                    self.pos += 1;
                    let start = self.pos;
                    while self.pos < self.b.len() {
                        if self.b[self.pos] == b'"' {
                            let end = self.pos;
                            self.pos += 1;
                            let mut ok = true;
                            for _ in 0..hashes {
                                if self.peek() == Some(b'#') {
                                    self.pos += 1;
                                } else {
                                    ok = false;
                                    break;
                                }
                            }
                            if ok {
                                return Some(self.src[start..end].to_string());
                            }
                        } else {
                            self.pos += 1;
                        }
                    }
                }
                self.pos = save;
                return None;
            }
            if self.peek() != Some(b'"') {
                return None;
            }
            self.pos += 1;
            let mut out = String::new();
            while self.pos < self.b.len() {
                let c = self.b[self.pos];
                if c == b'"' {
                    self.pos += 1;
                    return Some(out);
                }
                if c == b'\\' {
                    self.pos += 1;
                    let esc = *self.b.get(self.pos)?;
                    self.pos += 1;
                    match esc {
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'\\' => out.push('\\'),
                        b'"' => out.push('"'),
                        b'\'' => out.push('\''),
                        b'0' => out.push('\0'),
                        b'x' => {
                            let hex = self.src.get(self.pos..self.pos + 2)?;
                            let val = u8::from_str_radix(hex, 16).ok()?;
                            out.push(val as char);
                            self.pos += 2;
                        }
                        b'u' => {
                            if self.peek() != Some(b'{') {
                                return None;
                            }
                            self.pos += 1;
                            let start = self.pos;
                            while self.pos < self.b.len() && self.b[self.pos] != b'}' {
                                self.pos += 1;
                            }
                            let hex = &self.src[start..self.pos].replace('_', "");
                            if self.peek() != Some(b'}') {
                                return None;
                            }
                            self.pos += 1;
                            let code = u32::from_str_radix(hex, 16).ok()?;
                            out.push(char::from_u32(code)?);
                        }
                        b'\n' | b'\r' => {
                            // Continuación de línea en literal Rust.
                            while self.pos < self.b.len()
                                && matches!(self.b[self.pos], b' ' | b'\t' | b'\r' | b'\n')
                            {
                                self.pos += 1;
                            }
                        }
                        _ => return None,
                    }
                } else {
                    let ch = self.src[self.pos..].chars().next()?;
                    out.push(ch);
                    self.pos += ch.len_utf8();
                }
            }
            None
        }

        fn skip_char_or_lifetime(&mut self) {
            // self.b[self.pos] == b'\''
            self.pos += 1;
            if self.pos >= self.b.len() {
                return;
            }
            if self.b[self.pos] == b'\\' {
                self.pos += 1;
                while self.pos < self.b.len() && self.b[self.pos] != b'\'' {
                    self.pos += 1;
                }
                if self.pos < self.b.len() {
                    self.pos += 1;
                }
                return;
            }
            if let Some(ch) = self.src[self.pos..].chars().next() {
                let next = self.pos + ch.len_utf8();
                if self.b.get(next) == Some(&b'\'') {
                    self.pos = next + 1;
                }
            }
        }

        fn skip_balanced(&mut self, open: u8, close: u8) {
            if self.peek() != Some(open) {
                return;
            }
            self.pos += 1;
            let mut depth = 1usize;
            while self.pos < self.b.len() && depth > 0 {
                self.skip_ws_and_comments();
                let Some(c) = self.peek() else { break };
                if c == b'"' || (c == b'r' && self.looks_like_raw_str()) {
                    let _ = self.parse_string_literal();
                } else if c == b'b' && self.b.get(self.pos + 1) == Some(&b'"') {
                    self.pos += 1;
                    let _ = self.parse_string_literal();
                } else if c == b'\'' {
                    self.skip_char_or_lifetime();
                } else if c == open {
                    depth += 1;
                    self.pos += 1;
                } else if c == close {
                    depth -= 1;
                    self.pos += 1;
                } else {
                    self.pos += 1;
                }
            }
        }

        fn looks_like_raw_str(&self) -> bool {
            let mut p = self.pos + 1;
            while p < self.b.len() && self.b[p] == b'#' {
                p += 1;
            }
            self.b.get(p) == Some(&b'"')
        }

        fn try_skip_cfg_test(&mut self) -> bool {
            let save = self.pos;
            if !self.starts_with("#[") {
                return false;
            }
            let attr_start = self.pos;
            self.pos += 1;
            self.skip_balanced(b'[', b']');
            let attr: String = self.src[attr_start..self.pos]
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect();
            if attr != "#[cfg(test)]" {
                self.pos = save;
                return false;
            }
            // Salta atributos encadenados y el elemento completo (mod tests { ... } o fn ... { ... }).
            loop {
                self.skip_ws_and_comments();
                if self.starts_with("#[") {
                    self.pos += 1;
                    self.skip_balanced(b'[', b']');
                    continue;
                }
                let Some(c) = self.peek() else { break };
                if c == b'{' {
                    self.skip_balanced(b'{', b'}');
                    break;
                } else if c == b';' {
                    self.pos += 1;
                    break;
                } else if c == b'"' || (c == b'r' && self.looks_like_raw_str()) {
                    let _ = self.parse_string_literal();
                } else if c == b'\'' {
                    self.skip_char_or_lifetime();
                } else {
                    self.pos += 1;
                }
            }
            true
        }

        fn read_ident(&mut self) -> &'a str {
            let start = self.pos;
            while self.pos < self.b.len()
                && (self.b[self.pos].is_ascii_alphanumeric() || self.b[self.pos] == b'_')
            {
                self.pos += 1;
            }
            &self.src[start..self.pos]
        }
    }

    fn scan_file(file_name: &str, src: &str, out: &mut Vec<ExtractedKey>) {
        let mut sc = Scanner::new(src);
        let mut prev_ident = "";
        let mut prev_dot = false;

        while sc.pos < sc.b.len() {
            sc.skip_ws_and_comments();
            let Some(c) = sc.peek() else { break };

            if c == b'#' && sc.try_skip_cfg_test() {
                prev_ident = "";
                prev_dot = false;
                continue;
            }
            if c == b'"' || (c == b'r' && sc.looks_like_raw_str()) {
                let _ = sc.parse_string_literal();
                prev_ident = "";
                prev_dot = false;
                continue;
            }
            if c == b'b' && sc.b.get(sc.pos + 1) == Some(&b'"') {
                sc.pos += 1;
                let _ = sc.parse_string_literal();
                prev_ident = "";
                prev_dot = false;
                continue;
            }
            if c == b'\'' {
                sc.skip_char_or_lifetime();
                prev_ident = "";
                prev_dot = false;
                continue;
            }
            if c.is_ascii_alphabetic() || c == b'_' {
                let ident = sc.read_ident();
                let is_def = prev_ident == "fn" || prev_ident == "macro_rules";
                if !is_def && !prev_dot {
                    let save = sc.pos;
                    let matched = match ident {
                        "t" | "tx" => {
                            sc.skip_ws_and_comments();
                            sc.peek() == Some(b'(')
                        }
                        "tr" => {
                            sc.skip_ws_and_comments();
                            if sc.peek() == Some(b'!') {
                                sc.pos += 1;
                                sc.skip_ws_and_comments();
                                sc.peek() == Some(b'(')
                            } else {
                                false
                            }
                        }
                        _ => false,
                    };
                    if matched {
                        sc.pos += 1; // '('
                        let es = sc.parse_string_literal().unwrap_or_else(|| {
                            panic!("{file_name}: se esperaba literal español en {ident}(")
                        });
                        sc.skip_ws_and_comments();
                        assert_eq!(
                            sc.peek(),
                            Some(b','),
                            "{file_name}: falta coma tras literal español en {ident}("
                        );
                        sc.pos += 1;
                        let en = sc.parse_string_literal().unwrap_or_else(|| {
                            panic!("{file_name}: se esperaba literal inglés en {ident}(")
                        });
                        out.push(ExtractedKey {
                            en,
                            es,
                            file: file_name.to_string(),
                        });
                        prev_ident = "";
                        prev_dot = false;
                        continue;
                    }
                    sc.pos = save;
                }
                prev_ident = ident;
                prev_dot = false;
                continue;
            }
            if c == b'.' {
                prev_dot = true;
                prev_ident = "";
                sc.pos += 1;
                continue;
            }
            if c == b'!' && prev_ident == "macro_rules" {
                sc.pos += 1;
                continue;
            }
            prev_ident = "";
            prev_dot = false;
            sc.pos += 1;
        }
    }

    fn collect_all_keys() -> Vec<ExtractedKey> {
        let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files: Vec<_> = fs::read_dir(&src_dir)
            .expect("leer src/")
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("rs"))
            .collect();
        files.sort();

        let mut raw = Vec::new();
        for path in files {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            let content = fs::read_to_string(&path).expect("leer archivo fuente");
            scan_file(&name, &content, &mut raw);
        }

        // Deduplica por clave inglesa conservando el orden de primera aparición y valida consistencia en español.
        let mut seen: HashMap<String, (String, String)> = HashMap::new();
        let mut ordered = Vec::new();
        for item in raw {
            if let Some((prev_es, prev_file)) = seen.get(&item.en) {
                assert_eq!(
                    prev_es, &item.es,
                    "clave inglesa repetida con distinto español ({:?}): {:?} en {} vs {:?} en {}",
                    item.en, prev_es, prev_file, item.es, item.file
                );
            } else {
                seen.insert(item.en.clone(), (item.es.clone(), item.file.clone()));
                ordered.push(item);
            }
        }
        ordered
    }

    /// Cuenta marcadores `{}` y `{n}` y devuelve `(total, max_positional_plus_one)`.
    fn inspect_placeholders(s: &str) -> Result<(usize, usize), String> {
        let bytes = s.as_bytes();
        let mut i = 0usize;
        let mut count = 0usize;
        let mut max_pos = 0usize;
        while i < bytes.len() {
            match bytes[i] {
                b'{' => {
                    if i + 1 < bytes.len() && bytes[i + 1] == b'{' {
                        i += 2;
                        continue;
                    }
                    let Some(rel_end) = bytes[i + 1..].iter().position(|&b| b == b'}') else {
                        return Err(format!("llave sin cerrar en {:?}", s));
                    };
                    let inner = &s[i + 1..i + 1 + rel_end];
                    if inner.is_empty() {
                        count += 1;
                    } else if inner.bytes().all(|b| b.is_ascii_digit()) {
                        let idx: usize = inner
                            .parse()
                            .map_err(|_| format!("índice inválido en {:?}", s))?;
                        count += 1;
                        max_pos = max_pos.max(idx + 1);
                    } else {
                        return Err(format!("marcador no soportado {{{}}} en {:?}", inner, s));
                    }
                    i += rel_end + 2;
                }
                b'}' => {
                    if i + 1 < bytes.len() && bytes[i + 1] == b'}' {
                        i += 2;
                    } else {
                        return Err(format!("llave de cierre suelta en {:?}", s));
                    }
                }
                _ => i += 1,
            }
        }
        Ok((count, max_pos))
    }

    #[test]
    fn i18n_tables_are_complete_and_valid() {
        let keys = collect_all_keys();
        assert!(
            keys.len() >= 150,
            "el escáner solo encontró {} claves (< 150)",
            keys.len()
        );
        let key_set: HashSet<&str> = keys.iter().map(|k| k.en.as_str()).collect();

        for info in &LANGUAGES {
            let Some(raw) = raw_table(info.lang) else {
                continue;
            };
            let table: BTreeMap<String, String> = serde_json::from_str(raw)
                .unwrap_or_else(|e| panic!("JSON inválido en {}.json: {}", info.code, e));

            let missing: Vec<&str> = keys
                .iter()
                .map(|k| k.en.as_str())
                .filter(|k| !table.contains_key(*k))
                .collect();
            assert!(
                missing.is_empty(),
                "{}.json: faltan {} claves (ej. {:?})",
                info.code,
                missing.len(),
                &missing[..missing.len().min(5)]
            );

            let unused: Vec<&str> = table
                .keys()
                .map(String::as_str)
                .filter(|k| !key_set.contains(k))
                .collect();
            assert!(
                unused.is_empty(),
                "{}.json: sobran {} claves sin uso (ej. {:?})",
                info.code,
                unused.len(),
                &unused[..unused.len().min(5)]
            );

            for (en, val) in &table {
                assert!(
                    !val.trim().is_empty(),
                    "{}.json: valor vacío para {:?}",
                    info.code,
                    en
                );
                let (en_ph, _) = inspect_placeholders(en).unwrap_or_else(|e| panic!("{e}"));
                let (val_ph, max_pos) = inspect_placeholders(val)
                    .unwrap_or_else(|e| panic!("{}.json ({:?}): {}", info.code, en, e));
                assert_eq!(
                    val_ph, en_ph,
                    "{}.json: distinto número de marcadores para {:?} ({} vs {})",
                    info.code, en, val_ph, en_ph
                );
                assert!(
                    max_pos <= en_ph,
                    "{}.json: índice posicional fuera de rango para {:?}",
                    info.code,
                    en
                );
                assert_eq!(
                    val.matches('\n').count(),
                    en.matches('\n').count(),
                    "{}.json: distinto número de saltos de línea para {:?}",
                    info.code,
                    en
                );
            }
        }
    }

    #[test]
    #[ignore]
    fn export_keys() {
        let keys = collect_all_keys();
        assert!(
            keys.len() >= 150,
            "el escáner solo encontró {} claves (< 150)",
            keys.len()
        );
        let arr: Vec<serde_json::Value> = keys
            .iter()
            .map(|k| {
                serde_json::json!({
                    "en": k.en,
                    "es": k.es,
                    "where": k.file,
                    "hint": "",
                })
            })
            .collect();
        let out_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("i18n-keys.json");
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent).expect("crear target/");
        }
        let body = serde_json::to_string_pretty(&arr).expect("serializar claves");
        fs::write(&out_path, body).expect("escribir target/i18n-keys.json");
    }
}
