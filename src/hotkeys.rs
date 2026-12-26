// Atajos globales de teclado: validación, formato, análisis y registro Win32.
use std::cell::Cell;
use std::fmt;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, VK_DELETE,
    VK_DOWN, VK_END, VK_F1, VK_F24, VK_F4, VK_HOME, VK_INSERT, VK_LEFT, VK_NEXT, VK_NUMPAD0,
    VK_NUMPAD9, VK_PRIOR, VK_RIGHT, VK_SPACE, VK_UP,
};

use crate::lang::{self, tx, Lang, Txt};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hotkey {
    pub mods: u32, // MOD_CONTROL | MOD_ALT | MOD_SHIFT
    pub vk: u16,
}

// 0 mostrar/ocultar, 1 actualizar, 2 Ajustes, 3 barra de tareas, 4 fijar
pub const COUNT: usize = 5;
pub const JSON_KEYS: [&str; COUNT] = ["toggle", "refresh", "settings", "taskbar", "pin"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reject {
    NoModifier,
    CtrlChar,
    AltGr,
    Key,
}

const VALID_MODS: u32 = MOD_CONTROL | MOD_ALT | MOD_SHIFT;
const PROBE_ID: i32 = COUNT as i32 + 100;

const NAMED_KEYS: [(u16, Txt); 11] = [
    (VK_SPACE, tx("Espacio", "Space")),
    (VK_HOME, tx("Inicio", "Home")),
    (VK_END, tx("Fin", "End")),
    (VK_PRIOR, tx("RePág", "PgUp")),
    (VK_NEXT, tx("AvPág", "PgDn")),
    (VK_INSERT, tx("Insert", "Insert")),
    (VK_DELETE, tx("Supr", "Delete")),
    (VK_UP, tx("Arriba", "Up")),
    (VK_DOWN, tx("Abajo", "Down")),
    (VK_LEFT, tx("Izquierda", "Left")),
    (VK_RIGHT, tx("Derecha", "Right")),
];

thread_local! {
    static FAILED: Cell<[bool; COUNT]> = const { Cell::new([false; COUNT]) };
}

fn is_supported_vk(vk: u16) -> bool {
    (b'A' as u16..=b'Z' as u16).contains(&vk)
        || (b'0' as u16..=b'9' as u16).contains(&vk)
        || (VK_F1..=VK_F24).contains(&vk)
        || (VK_NUMPAD0..=VK_NUMPAD9).contains(&vk)
        || NAMED_KEYS.iter().any(|&(k, _)| k == vk)
}

fn is_char_key(vk: u16) -> bool {
    (b'A' as u16..=b'Z' as u16).contains(&vk)
        || (b'0' as u16..=b'9' as u16).contains(&vk)
        || vk == VK_SPACE
}

fn parse_key(part: &str) -> Option<u16> {
    if part.is_empty() {
        return None;
    }
    let bytes = part.as_bytes();
    if bytes.len() == 1 {
        let b = bytes[0];
        if b.is_ascii_alphabetic() {
            return Some(b.to_ascii_uppercase() as u16);
        }
        if b.is_ascii_digit() {
            return Some(b as u16);
        }
        return None;
    }
    // F1..F24 (sin devolver None si no es dígito, para dejar pasar "Fin").
    if matches!(bytes[0], b'F' | b'f') {
        let rest = &part[1..];
        if !rest.is_empty() && !rest.starts_with('0') && rest.bytes().all(|b| b.is_ascii_digit()) {
            if let Ok(n) = rest.parse::<u16>() {
                if (1..=24).contains(&n) {
                    return Some(VK_F1 + n - 1);
                }
            }
            return None;
        }
    }
    // Num 0..Num 9
    if bytes.len() == 5
        && part.get(..4).is_some_and(|p| p.eq_ignore_ascii_case("num "))
        && bytes[4].is_ascii_digit()
    {
        return Some(VK_NUMPAD0 + (bytes[4] - b'0') as u16);
    }
    let lower = part.to_lowercase();
    NAMED_KEYS
        .iter()
        .find(|&&(_, txt)| txt.0.to_lowercase() == lower)
        .map(|&(vk, _)| vk)
}

impl Hotkey {
    pub fn check(mods: u32, vk: u16) -> Result<Hotkey, Reject> {
        let mods = mods & VALID_MODS;
        if !is_supported_vk(vk) {
            return Err(Reject::Key);
        }
        // Alt+F4 y Alt+Espacio pertenecen a Windows.
        if mods == MOD_ALT && (vk == VK_F4 || vk == VK_SPACE) {
            return Err(Reject::Key);
        }
        if mods == 0 {
            return Err(Reject::NoModifier);
        }
        // Mayús solo sirve únicamente con F1..F24 para no romper las mayúsculas.
        if mods == MOD_SHIFT && !(VK_F1..=VK_F24).contains(&vk) {
            return Err(Reject::NoModifier);
        }
        // Ctrl solo con letra, dígito o Espacio taparía atajos como Ctrl+C o Ctrl+V.
        if mods == MOD_CONTROL && is_char_key(vk) {
            return Err(Reject::CtrlChar);
        }
        // En teclados en español Ctrl+Alt equivale a AltGr y bloquearía @, #, €.
        if (mods & (MOD_CONTROL | MOD_ALT)) == (MOD_CONTROL | MOD_ALT) && is_char_key(vk) {
            return Err(Reject::AltGr);
        }
        Ok(Hotkey { mods, vk })
    }

    pub fn parse(s: &str) -> Option<Hotkey> {
        if s.is_empty() {
            return None;
        }
        let mut parts = s.split('+').peekable();
        let mut mods = 0u32;
        while let Some(part) = parts.next() {
            if parts.peek().is_none() {
                let vk = parse_key(part)?;
                return Self::check(mods, vk).ok();
            }
            let bit = if part.eq_ignore_ascii_case("ctrl") {
                MOD_CONTROL
            } else if part.eq_ignore_ascii_case("alt") {
                MOD_ALT
            } else if part.to_lowercase() == "mayús" {
                MOD_SHIFT
            } else {
                return None;
            };
            if (mods & bit) != 0 {
                return None;
            }
            mods |= bit;
        }
        None
    }
    /// Texto visible para la interfaz en el idioma indicado (Display sigue fijo en español para guardar).
    pub fn label_for(self, lang: Lang) -> String {
        let mut out = String::new();
        if (self.mods & MOD_CONTROL) != 0 {
            out.push_str(lang::pick_for(lang, tx("Ctrl", "Ctrl")));
            out.push('+');
        }
        if (self.mods & MOD_ALT) != 0 {
            out.push_str("Alt+");
        }
        if (self.mods & MOD_SHIFT) != 0 {
            out.push_str(lang::pick_for(lang, tx("Mayús", "Shift")));
            out.push('+');
        }
        let vk = self.vk;
        if (b'A' as u16..=b'Z' as u16).contains(&vk) || (b'0' as u16..=b'9' as u16).contains(&vk) {
            out.push(vk as u8 as char);
        } else if (VK_F1..=VK_F24).contains(&vk) {
            out.push_str(&format!("F{}", vk - VK_F1 + 1));
        } else if (VK_NUMPAD0..=VK_NUMPAD9).contains(&vk) {
            out.push_str(&format!("Num {}", vk - VK_NUMPAD0));
        } else if let Some(&(_, txt)) = NAMED_KEYS.iter().find(|&&(k, _)| k == vk) {
            out.push_str(lang::pick_for(lang, txt));
        }
        out
    }

    /// Texto visible del atajo en el idioma activo de la interfaz.
    pub fn label(self) -> String {
        self.label_for(lang::current())
    }
}

impl fmt::Display for Hotkey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label_for(Lang::Es))
    }
}

impl Reject {
    pub fn message(self) -> &'static str {
        match self {
            Reject::NoModifier => lang::t(
                "Agrega Ctrl o Alt a la combinación.",
                "Add Ctrl or Alt to the shortcut.",
            ),
            Reject::CtrlChar => lang::t(
                "Taparía atajos como Ctrl+C. Agrega Mayús.",
                "Would shadow shortcuts like Ctrl+C. Add Shift.",
            ),
            Reject::AltGr => lang::t(
                "Equivale a AltGr: no podrías escribir @ o €.",
                "Same as AltGr: would block symbols like @ or €.",
            ),
            Reject::Key => lang::t(
                "Esa tecla no sirve para un atajo.",
                "That key cannot be used for a shortcut.",
            ),
        }
    }
}

/// Registra los atajos configurados en el hilo de interfaz y anota los que fallaron.
pub fn register_all(hwnd: HWND, hotkeys: &[Option<Hotkey>; COUNT]) {
    unregister_all(hwnd);
    let mut failed = [false; COUNT];
    if !hwnd.is_null() {
        for (i, hk) in hotkeys.iter().enumerate() {
            if let Some(hk) = hk {
                let ok = unsafe {
                    RegisterHotKey(hwnd, i as i32 + 1, hk.mods | MOD_NOREPEAT, hk.vk as u32)
                };
                failed[i] = ok == 0;
            }
        }
    }
    FAILED.with(|f| f.set(failed));
}

/// Quita todos los atajos registrados por la ventana.
pub fn unregister_all(hwnd: HWND) {
    if hwnd.is_null() {
        return;
    }
    for i in 0..COUNT {
        unsafe {
            UnregisterHotKey(hwnd, i as i32 + 1);
        }
    }
}

/// Indica si el último registro del atajo `i` falló (p. ej. lo usa otro programa).
pub fn failed(i: usize) -> bool {
    FAILED.with(|f| f.get().get(i).copied().unwrap_or(false))
}

/// Comprueba si un atajo está libre en Windows registrándolo y liberándolo al instante.
pub fn is_free(hwnd: HWND, hk: Hotkey) -> bool {
    if hwnd.is_null() {
        return false;
    }
    let ok = unsafe { RegisterHotKey(hwnd, PROBE_ID, hk.mods | MOD_NOREPEAT, hk.vk as u32) };
    if ok != 0 {
        unsafe {
            UnregisterHotKey(hwnd, PROBE_ID);
        }
        true
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_and_parse_round_trip() {
        let samples = [
            "Ctrl+Mayús+Q",
            "Alt+Z",
            "Ctrl+Mayús+0",
            "Alt+9",
            "Ctrl+Alt+F9",
            "Ctrl+Alt+Mayús+F24",
            "Ctrl+Num 5",
            "Alt+RePág",
            "Ctrl+Mayús+Supr",
            "Ctrl+Arriba",
            "Alt+Abajo",
            "Ctrl+Izquierda",
            "Ctrl+Alt+Derecha",
            "Ctrl+Mayús+Espacio",
            "Ctrl+Inicio",
            "Alt+Fin",
            "Ctrl+AvPág",
            "Alt+Insert",
        ];
        for s in samples {
            let hk = Hotkey::parse(s).unwrap_or_else(|| panic!("debe aceptar {s}"));
            assert_eq!(hk.to_string(), s);
            // Insensible a mayúsculas en ASCII.
            let lower = Hotkey::parse(&s.to_ascii_lowercase())
                .unwrap_or_else(|| panic!("debe aceptar minúsculas para {s}"));
            assert_eq!(lower, hk);
        }
    }

    #[test]
    fn parse_rejects_and_accepts_expected_combinations() {
        for bad in [
            "",
            "Q",
            "Mayús+Q",
            "Ctrl+C",
            "Ctrl+1",
            "Ctrl+Espacio",
            "Ctrl+Alt+Q",
            "Ctrl+Alt+Mayús+2",
            "Ctrl+",
            "Ctrl+Tab",
            "Alt+F4",
            "Alt+Espacio",
        ] {
            assert_eq!(Hotkey::parse(bad), None, "debe rechazar {bad:?}");
        }

        for good in ["Ctrl+Alt+F9", "Ctrl+Mayús+Q", "Alt+Q", "Mayús+F9"] {
            let hk = Hotkey::parse(good).unwrap_or_else(|| panic!("debe aceptar {good:?}"));
            assert_eq!(hk.to_string(), good);
        }

        assert_eq!(Hotkey::check(0, b'Q' as u16), Err(Reject::NoModifier));
        assert_eq!(Hotkey::check(MOD_SHIFT, b'Q' as u16), Err(Reject::NoModifier));
        assert_eq!(Hotkey::check(MOD_CONTROL, b'C' as u16), Err(Reject::CtrlChar));
        assert_eq!(
            Hotkey::check(MOD_CONTROL | MOD_ALT, b'Q' as u16),
            Err(Reject::AltGr)
        );
        assert_eq!(Hotkey::check(MOD_ALT, VK_F4), Err(Reject::Key));
        assert_eq!(Hotkey::check(MOD_ALT, VK_SPACE), Err(Reject::Key));
    }

    #[test]
    fn saved_text_stays_canonical_while_label_translates() {
        let cases = [
            ("Ctrl+Mayús+Q", "Ctrl+Shift+Q"),
            ("Ctrl+Mayús+Espacio", "Ctrl+Shift+Space"),
            ("Ctrl+Inicio", "Ctrl+Home"),
            ("Alt+Fin", "Alt+End"),
            ("Alt+RePág", "Alt+PgUp"),
            ("Ctrl+AvPág", "Ctrl+PgDn"),
            ("Alt+Insert", "Alt+Insert"),
            ("Ctrl+Mayús+Supr", "Ctrl+Shift+Delete"),
            ("Ctrl+Arriba", "Ctrl+Up"),
            ("Alt+Abajo", "Alt+Down"),
            ("Ctrl+Izquierda", "Ctrl+Left"),
            ("Ctrl+Alt+Derecha", "Ctrl+Alt+Right"),
        ];
        for (saved, en) in cases {
            let hk = Hotkey::parse(saved).unwrap();
            // Display (usado al guardar en JSON) no cambia con el idioma.
            assert_eq!(hk.to_string(), saved);
            assert_eq!(hk.label_for(Lang::Es), saved);
            assert_eq!(hk.label_for(Lang::En), en);
        }
    }
}
