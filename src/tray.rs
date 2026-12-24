// Ícono en la bandeja del sistema y menú contextual (puerto de NotifyIcon y ContextMenuStrip).
use std::ffi::OsStr;
use std::ptr;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyIcon, DestroyMenu, GetSystemMetrics, LoadIconW,
    LoadImageW, PostMessageW, SetForegroundWindow, TrackPopupMenu, HICON, HMENU, IDI_APPLICATION,
    IMAGE_ICON, LR_DEFAULTCOLOR, MF_CHECKED, MF_SEPARATOR, MF_STRING, SM_CXICON, SM_CXSMICON,
    SM_CYICON, SM_CYSMICON, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP, WM_NULL,
};

use crate::config::Settings;
use crate::util::wide_str;

pub const APP_NAME: &str = "AI Quota Bar";
pub const WM_APP_TRAY: u32 = WM_APP + 2;

const TRAY_UID: u32 = 1;
const IDM_SETTINGS: u32 = 1001;
const IDM_REFRESH: u32 = 1002;
const IDM_PIN: u32 = 1003;
const IDM_HIDE: u32 = 1004;
const IDM_TASKBAR: u32 = 1005;
const IDM_CLOSE: u32 = 1006;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuAction {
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
        nid.szTip = encode_tip(&self.tip);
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

struct MenuGuard(HMENU);
impl Drop for MenuGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                DestroyMenu(self.0);
            }
        }
    }
}

/// Muestra el menú contextual en pantalla y devuelve la acción elegida (sin mantener préstamos vivos).
pub fn show_context_menu(owner: HWND, s: &Settings, x: i32, y: i32) -> Option<MenuAction> {
    let menu = MenuGuard(unsafe { CreatePopupMenu() });
    if menu.0.is_null() {
        return None;
    }
    append_item(menu.0, IDM_SETTINGS, "Ajustes…", false);
    append_item(menu.0, IDM_REFRESH, "Actualizar", false);
    if !s.taskbar {
        // En modo barra el widget actúa como tarjeta: no se fija ni se oculta en la bandeja.
        append_item(menu.0, IDM_PIN, "Fijar encima de otras ventanas", s.pinned);
        let hide_label = if s.hidden {
            "Mostrar widget"
        } else {
            "Ocultar en la bandeja"
        };
        append_item(menu.0, IDM_HIDE, hide_label, false);
    }
    append_item(
        menu.0,
        IDM_TASKBAR,
        "Mostrar en la barra de tareas",
        s.taskbar,
    );
    unsafe {
        AppendMenuW(menu.0, MF_SEPARATOR, 0, ptr::null());
    }
    append_item(menu.0, IDM_CLOSE, "Cerrar", false);

    // Sin SetForegroundWindow + WM_NULL posterior el menú no se cierra al hacer clic afuera.
    unsafe {
        SetForegroundWindow(owner);
    }
    let cmd = unsafe {
        TrackPopupMenu(
            menu.0,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
            x,
            y,
            0,
            owner,
            ptr::null(),
        )
    } as u32;
    unsafe {
        PostMessageW(owner, WM_NULL, 0, 0);
    }

    match cmd {
        IDM_SETTINGS => Some(MenuAction::Settings),
        IDM_REFRESH => Some(MenuAction::Refresh),
        IDM_PIN => Some(MenuAction::TogglePin),
        IDM_HIDE => Some(MenuAction::ToggleHide),
        IDM_TASKBAR => Some(MenuAction::ToggleTaskbar),
        IDM_CLOSE => Some(MenuAction::Close),
        _ => None,
    }
}

fn append_item(menu: HMENU, id: u32, label: &str, checked: bool) {
    let flags = MF_STRING | if checked { MF_CHECKED } else { 0 };
    let w = wide_str(OsStr::new(label));
    unsafe {
        AppendMenuW(menu, flags, id as usize, w.as_ptr());
    }
}

/// Codifica el tooltip en hasta 127 unidades UTF-16 más NUL final, sin partir nunca un par sustituto.
fn encode_tip(text: &str) -> [u16; 128] {
    let mut buf = [0u16; 128];
    let mut len = 0usize;
    let mut tmp = [0u16; 2];
    for ch in text.chars() {
        let enc = ch.encode_utf16(&mut tmp);
        if len + enc.len() > 127 {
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
        let buf = encode_tip(&s);
        assert_eq!(buf[126], 0);
        assert_eq!(buf[127], 0);
        let end = buf.iter().position(|&u| u == 0).unwrap();
        assert_eq!(end, 126);
        assert!(String::from_utf16(&buf[..end]).is_ok());

        // Con 125 ASCII + 1 emoji (127 unidades exactas): cabe completo.
        let mut s2 = "b".repeat(125);
        s2.push('🚀');
        let buf2 = encode_tip(&s2);
        let end2 = buf2.iter().position(|&u| u == 0).unwrap();
        assert_eq!(end2, 127);
        assert_eq!(String::from_utf16(&buf2[..end2]).unwrap(), s2);
    }
}
