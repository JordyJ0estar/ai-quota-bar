// Estado compartido en el hilo de interfaz: ajustes, permisos y escala DPI.
// Ningún préstamo de RefCell queda activo al salir hacia cierres, disco o mensajes Win32.
use std::cell::RefCell;
use std::ptr;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Gdi::{GetDC, GetDeviceCaps, ReleaseDC, LOGPIXELSX};
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::PostQuitMessage;

use crate::config::{Consent, Paths, Settings};

struct AppState {
    settings: Settings,
    consent: Consent,
    bench: bool,
}

impl AppState {
    fn new() -> Self {
        Self {
            settings: Settings::default(),
            consent: Consent::default(),
            bench: false,
        }
    }
}

thread_local! {
    static STATE: RefCell<AppState> = RefCell::new(AppState::new());
}

pub(crate) fn init(settings: Settings, consent: Consent, bench: bool) {
    STATE.with(|s| {
        let mut st = s.borrow_mut();
        st.settings = settings;
        st.consent = consent;
        st.bench = bench;
    });
}

pub(crate) fn is_bench() -> bool {
    STATE.with(|s| s.borrow().bench)
}

pub(crate) fn save_settings_now() {
    if is_bench() {
        return;
    }
    let s = settings();
    let paths = Paths::resolve();
    let _ = s.save(&paths.file("settings.json"));
}

pub fn settings() -> Settings {
    STATE.with(|s| s.borrow().settings.clone())
}

pub fn consent() -> Consent {
    STATE.with(|s| s.borrow().consent.clone())
}

/// Aplica un cambio a los ajustes, actualiza la interfaz y programa el guardado diferido.
pub fn change(f: impl FnOnce(&mut Settings)) {
    let prev = settings();
    let mut next = prev.clone();
    f(&mut next);
    let need_share = prev.ai_advice != next.ai_advice
        || prev.language != next.language
        || prev.show_claude != next.show_claude
        || prev.show_gemini != next.show_gemini;
    STATE.with(|s| s.borrow_mut().settings = next);
    // Sin préstamo activo de STATE: las actualizaciones pueden despachar mensajes Win32.
    crate::widget::on_settings_changed();
    crate::settings_ui::sync();
    if need_share && !is_bench() {
        crate::ai_notice::sync_shared_if_enabled();
    }
}

/// Guarda los nuevos permisos y pide al hilo de datos un refresco.
pub fn set_consent(c: Consent) {
    let (bench, prev_share) = STATE.with(|s| {
        let mut st = s.borrow_mut();
        let prev = st.consent.share_file;
        st.consent = c.clone();
        (st.bench, prev)
    });
    if !bench {
        let paths = Paths::resolve();
        let _ = c.save(&paths);
        if c.share_file {
            crate::ai_notice::sync_shared_file(&paths, &settings(), &c, crate::lang::current());
        } else if prev_share {
            crate::ai_notice::remove_shared_file(&paths);
        }
    }
    crate::request_refresh(true);
}

/// Puerto de ResetLook: vuelve al estilo, modo, fuente, opacidad y tema por defecto sin tocar ventana ni favoritos.
pub fn reset_look() {
    let fresh = Settings::default();
    change(|s| {
        s.style = fresh.style;
        s.mode = fresh.mode;
        s.font = fresh.font;
        s.font_size = fresh.font_size;
        s.opacity = fresh.opacity;
        if let Some(theme) = fresh.theme.as_deref() {
            s.set_theme(theme);
        }
    });
}

/// Borra permisos y cachés en disco y cierra la aplicación.
pub fn revoke() {
    let bench = STATE.with(|s| {
        let mut st = s.borrow_mut();
        st.consent = Consent::default();
        st.bench
    });
    if !bench {
        crate::mark_revoked();
        crate::stop_worker();
        let paths = Paths::resolve();
        Consent::revoke(&paths);
    }
    unsafe {
        PostQuitMessage(0);
    }
}

/// Escala DPI de la ventana (DPI / 96), con respaldo al DC de pantalla si el HWND es nulo.
pub fn scale(hwnd: HWND) -> f32 {
    if !hwnd.is_null() {
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        if dpi > 0 {
            return dpi as f32 / 96.0;
        }
    }
    let dc = unsafe { GetDC(ptr::null_mut()) };
    if dc.is_null() {
        return 1.0;
    }
    let dpi = unsafe { GetDeviceCaps(dc, LOGPIXELSX as i32) };
    unsafe {
        ReleaseDC(ptr::null_mut(), dc);
    }
    if dpi > 0 {
        dpi as f32 / 96.0
    } else {
        1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn change_and_reset_look_preserve_window_flags_and_favorites() {
        change(|s| {
            s.style = "clasico".to_string();
            s.set_mode("claro");
            s.language = "en".to_string();
            s.font = "Arial".to_string();
            s.font_size = 14.0;
            s.opacity = 0.5;
            s.set_color("bg", "#112233");
            s.pinned = false;
            s.minimized = true;
            s.hidden = true;
            s.taskbar = true;
            s.favorites = vec!["#AABBCC".to_string()];
        });
        reset_look();
        let s = settings();
        let def = Settings::default();
        assert_eq!(s.style, def.style);
        assert_eq!(s.mode, def.mode);
        assert_eq!(s.language, "en");
        assert_eq!(s.font, def.font);
        assert_eq!(s.font_size, def.font_size);
        assert_eq!(s.opacity, def.opacity);
        assert_eq!(s.theme, def.theme);
        assert_eq!(s.colors.get("bg"), def.colors.get("bg"));
        assert!(!s.pinned);
        assert!(s.minimized);
        assert!(s.hidden);
        assert!(s.taskbar);
        assert_eq!(s.favorites, vec!["#AABBCC".to_string()]);
    }

    #[test]
    fn change_allows_reentrant_reads() {
        change(|s| {
            let cur = settings();
            s.font_size = cur.font_size + 1.0;
        });
    }

    #[test]
    fn scale_returns_positive_value() {
        let k = scale(ptr::null_mut());
        assert!(k >= 0.5 && k <= 5.0);
    }
}
