// Ícono en la bandeja del sistema y definición del menú contextual compartido.
use std::ptr;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_USER, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, GetSystemMetrics, LoadIconW, LoadImageW, HICON, IDI_APPLICATION, IMAGE_ICON,
    LR_DEFAULTCOLOR, SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON, WM_APP,
};

use crate::config::Settings;
use crate::lang;
use crate::menu::{self, MenuItem, MenuPalette, PopupAnchor};
use crate::plan::NeedsSession;

pub const APP_NAME: &str = "AI Quota Bar";
pub const WM_APP_TRAY: u32 = WM_APP + 2;

const TRAY_UID: u32 = 1;
const IDM_SESSION: u32 = 1000;
const IDM_SETTINGS: u32 = 1001;
pub const IDM_REFRESH: u32 = 1002;
const IDM_PIN: u32 = 1003;
const IDM_HIDE: u32 = 1004;
const IDM_TASKBAR: u32 = 1005;
const IDM_CLOSE: u32 = 1006;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuAction {
    ReactivateSession,
    Settings,
    Refresh,
    TogglePin,
    ToggleHide,
    ToggleTaskbar,
    Close,
}

/// Carga el ícono incrustado en el ejecutable (recurso 1), con respaldo al ícono genérico de aplicación.
pub fn load_app_icon(small: bool) -> (HICON, bool) {
    let (cx, cy) = unsafe {
        if small {
            (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON))
        } else {
            (GetSystemMetrics(SM_CXICON), GetSystemMetrics(SM_CYICON))
        }
    };
    let hinst = unsafe { GetModuleHandleW(ptr::null()) };
    let icon = unsafe {
        LoadImageW(
            hinst,
            1usize as *const u16,
            IMAGE_ICON,
            cx,
            cy,
            LR_DEFAULTCOLOR,
        ) as HICON
    };
    if !icon.is_null() {
        (icon, true)
    } else {
        let fallback = unsafe { LoadIconW(ptr::null_mut(), IDI_APPLICATION) };
        (fallback, false)
    }
}

/// Estado del ícono de la bandeja: oculto mientras la tira en la barra de tareas está disponible.
pub struct Tray {
    hwnd: HWND,
    icon: HICON,
    icon_owned: bool,
    visible: bool,
    added: bool,
    tip: String,
}

impl Tray {
    pub fn new(hwnd: HWND) -> Self {
        let (icon, icon_owned) = load_app_icon(true);
        Self {
            hwnd,
            icon,
            icon_owned,
            visible: false,
            added: false,
            tip: APP_NAME.to_string(),
        }
    }

    /// Prepara la operación de Shell sin ejecutarla aún (evita préstamos activos durante Shell_NotifyIconW).
    pub fn plan_visible(&mut self, visible: bool) -> Option<(u32, NOTIFYICONDATAW)> {
        self.visible = visible;
        if visible && !self.added && !self.hwnd.is_null() {
            self.added = true;
            Some((NIM_ADD, self.build_nid(NIF_MESSAGE | NIF_ICON | NIF_TIP)))
        } else if !visible && self.added {
            self.added = false;
            Some((NIM_DELETE, self.build_nid(0)))
        } else {
            None
        }
    }

    pub fn plan_tooltip(&mut self, summary: &str) -> Option<(u32, NOTIFYICONDATAW)> {
        let next = if summary.is_empty() {
            APP_NAME.to_string()
        } else {
            format!("{}\n{}", APP_NAME, summary)
        };
        if next == self.tip {
            return None;
        }
        self.tip = next;
        if self.added {
            Some((NIM_MODIFY, self.build_nid(NIF_TIP)))
        } else {
            None
        }
    }

    /// Explorer se reinició: la bandeja descartó el ícono anterior y hay que volver a registrarlo.
    pub fn plan_taskbar_created(&mut self) -> Option<(u32, NOTIFYICONDATAW)> {
        self.added = false;
        if self.visible && !self.hwnd.is_null() {
            self.added = true;
            Some((NIM_ADD, self.build_nid(NIF_MESSAGE | NIF_ICON | NIF_TIP)))
        } else {
            None
        }
    }

    /// Prepara una notificación de globo sobre el ícono actual; None si no está en la bandeja.
    pub fn notice_op(&self, title: &str, text: &str) -> Option<(u32, NOTIFYICONDATAW)> {
        if !self.added {
            return None;
        }
        let mut nid = self.build_nid(NIF_INFO);
        nid.szInfoTitle = encode_fixed(title);
        nid.szInfo = encode_fixed(text);
        nid.dwInfoFlags = NIIF_USER;
        nid.hBalloonIcon = self.icon;
        Some((NIM_MODIFY, nid))
    }

    pub fn mark_add_failed(&mut self) {
        self.added = false;
    }

    fn build_nid(&self, flags: u32) -> NOTIFYICONDATAW {
        let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = self.hwnd;
        nid.uID = TRAY_UID;
        nid.uFlags = flags;
        nid.uCallbackMessage = WM_APP_TRAY;
        nid.hIcon = self.icon;
        nid.szTip = encode_fixed(&self.tip);
        nid
    }
}

/// Ejecuta una operación preparada fuera de cualquier préstamo de RefCell.
pub fn apply_op(op: Option<(u32, NOTIFYICONDATAW)>) -> bool {
    let Some((msg, nid)) = op else {
        return true;
    };
    unsafe { Shell_NotifyIconW(msg, &nid) != 0 }
}

impl Drop for Tray {
    fn drop(&mut self) {
        if self.added {
            let nid = self.build_nid(0);
            unsafe {
                Shell_NotifyIconW(NIM_DELETE, &nid);
            }
            self.added = false;
        }
        if self.icon_owned && !self.icon.is_null() {
            unsafe {
                DestroyIcon(self.icon);
            }
            self.icon = ptr::null_mut();
        }
    }
}

/// Construye las entradas del menú contextual compartido por widget, tira y bandeja.
pub fn context_menu_items(s: &Settings, session: Option<NeedsSession>) -> Vec<MenuItem> {
    let mut items = Vec::with_capacity(8);
    if let Some(need) = session {
        items.push(MenuItem::Action {
            id: IDM_SESSION,
            label: need.menu_label().to_string(),
            icon: Some("\u{E72C}"),
            checked: false,
            disabled: false,
            swatch: None,
        });
        items.push(MenuItem::Separator);
    }
    items.push(MenuItem::Action {
        id: IDM_SETTINGS,
        label: lang::t("Ajustes…", "Settings…").to_string(),
        icon: Some("\u{E713}"),
        checked: false,
        disabled: false,
        swatch: None,
    });
    items.push(MenuItem::Action {
        id: IDM_REFRESH,
        label: lang::t("Actualizar", "Refresh").to_string(),
        icon: Some("\u{E895}"),
        checked: false,
        disabled: false,
        swatch: None,
    });
    if !s.card_mode() {
        // En modo tarjeta el widget no se fija ni se oculta.
        items.push(MenuItem::Action {
            id: IDM_PIN,
            label: lang::t(
                "Fijar encima de otras ventanas",
                "Pin on top of other windows",
            )
            .to_string(),
            icon: None,
            checked: s.pinned,
            disabled: false,
            swatch: None,
        });
        let hide_label = if s.hidden {
            lang::t("Mostrar widget", "Show widget")
        } else if s.taskbar {
            lang::t("Ocultar widget", "Hide widget")
        } else {
            lang::t("Ocultar en la bandeja", "Hide to tray")
        };
        items.push(MenuItem::Action {
            id: IDM_HIDE,
            label: hide_label.to_string(),
            icon: None,
            checked: false,
            disabled: false,
            swatch: None,
        });
    }
    items.push(MenuItem::Action {
        id: IDM_TASKBAR,
        label: lang::t("Mostrar en la barra de tareas", "Show on taskbar").to_string(),
        icon: None,
        checked: s.taskbar,
        disabled: false,
        swatch: None,
    });
    items.push(MenuItem::Separator);
    items.push(MenuItem::Action {
        id: IDM_CLOSE,
        label: lang::t("Cerrar", "Quit").to_string(),
        icon: Some("\u{E711}"),
        checked: false,
        disabled: false,
        swatch: None,
    });
    items
}

/// Muestra el menú contextual estilizado (o del sistema en alto contraste) sin mantener préstamos vivos.
pub fn show_context_menu(
    owner: HWND,
    s: &Settings,
    session: Option<NeedsSession>,
    anchor: PopupAnchor,
) -> Option<MenuAction> {
    let items = context_menu_items(s, session);
    let palette = MenuPalette::from_settings(s);
    let cmd = menu::show_popup(owner, &items, &palette, anchor, None)?;
    match cmd {
        IDM_SESSION => Some(MenuAction::ReactivateSession),
        IDM_SETTINGS => Some(MenuAction::Settings),
        IDM_REFRESH => Some(MenuAction::Refresh),
        IDM_PIN => Some(MenuAction::TogglePin),
        IDM_HIDE => Some(MenuAction::ToggleHide),
        IDM_TASKBAR => Some(MenuAction::ToggleTaskbar),
        IDM_CLOSE => Some(MenuAction::Close),
        _ => None,
    }
}

/// Codifica un texto en hasta N-1 unidades UTF-16 más NUL final, sin partir nunca un par sustituto.
fn encode_fixed<const N: usize>(text: &str) -> [u16; N] {
    let mut buf = [0u16; N];
    let max = N.saturating_sub(1);
    let mut len = 0usize;
    let mut tmp = [0u16; 2];
    for ch in text.chars() {
        let enc = ch.encode_utf16(&mut tmp);
        if len + enc.len() > max {
            break;
        }
        for &u in enc.iter() {
            buf[len] = u;
            len += 1;
        }
    }
    buf
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tooltip_respects_limit_and_never_splits_surrogate() {
        // 126 caracteres ASCII + 1 emoji de 2 unidades UTF-16 (128 > 127): el emoji queda fuera entero.
        let mut s = "a".repeat(126);
        s.push('🚀');
        s.push('z');
        let buf = encode_fixed::<128>(&s);
        assert_eq!(buf[126], 0);
        assert_eq!(buf[127], 0);
        let end = buf.iter().position(|&u| u == 0).unwrap();
        assert_eq!(end, 126);
        assert!(String::from_utf16(&buf[..end]).is_ok());

        // Con 125 ASCII + 1 emoji (127 unidades exactas): cabe completo.
        let mut s2 = "b".repeat(125);
        s2.push('🚀');
        let buf2 = encode_fixed::<128>(&s2);
        let end2 = buf2.iter().position(|&u| u == 0).unwrap();
        assert_eq!(end2, 127);
        assert_eq!(String::from_utf16(&buf2[..end2]).unwrap(), s2);
    }

    #[test]
    fn context_menu_shows_pin_and_hide_outside_card_mode() {
        fn find_label(items: &[MenuItem], target: u32) -> Option<&str> {
            items.iter().find_map(|it| match it {
                MenuItem::Action { id, label, .. } if *id == target => Some(label.as_str()),
                _ => None,
            })
        }

        // Flotante puro.
        let mut s = Settings::default();
        let items = context_menu_items(&s, None);
        assert!(find_label(&items, IDM_PIN).is_some());
        assert_eq!(find_label(&items, IDM_HIDE), Some("Ocultar en la bandeja"));

        // Solo tira (modo tarjeta): sin fijar ni ocultar.
        s.taskbar = true;
        s.keep_floating = false;
        let items = context_menu_items(&s, None);
        assert!(find_label(&items, IDM_PIN).is_none());
        assert!(find_label(&items, IDM_HIDE).is_none());

        // Tira + flotante: muestra fijar y "Ocultar widget".
        s.keep_floating = true;
        let items = context_menu_items(&s, None);
        assert!(find_label(&items, IDM_PIN).is_some());
        assert_eq!(find_label(&items, IDM_HIDE), Some("Ocultar widget"));

        // Oculto en tira + flotante.
        s.hidden = true;
        let items = context_menu_items(&s, None);
        assert_eq!(find_label(&items, IDM_HIDE), Some("Mostrar widget"));
    }
}
