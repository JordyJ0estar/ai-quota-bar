// Ventana de Ajustes dibujada a mano con GDI+ (puerto de Ajustes.cs).
// Solo dos controles hijos reales (EDIT de búsqueda y EDIT hex) con colores oscuros vía WM_CTLCOLOREDIT.
use std::cell::{Cell, RefCell};
use std::ffi::OsStr;
use std::mem::{size_of, zeroed};
use std::ptr;
use std::time::Instant;

use windows_sys::Win32::Foundation::{
    GlobalFree, COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, ClientToScreen, CreateFontW, CreateSolidBrush, DeleteObject, DrawTextW,
    EndPaint, FillRect, GetDC, GetDeviceCaps, GetMonitorInfoW, InvalidateRect, MonitorFromWindow,
    ReleaseDC, SelectObject, SetBkColor, SetBkMode, SetTextColor, CLEARTYPE_QUALITY,
    CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX,
    DT_SINGLELINE, DT_TOP, FF_DONTCARE, FW_NORMAL, HBRUSH, HDC, HFONT, HGDIOBJ, LOGFONTW,
    LOGPIXELSY, MONITORINFO, MONITOR_DEFAULTTONEAREST, OUT_DEFAULT_PRECIS, PAINTSTRUCT, SRCCOPY,
    TRANSPARENT,
};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::{
    GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE,
};
use windows_sys::Win32::UI::Controls::{
    EM_GETRECT, EM_LIMITTEXT, EM_SETCUEBANNER, WM_MOUSELEAVE,
};
use windows_sys::Win32::UI::Controls::Dialogs::{
    ChooseFontW, CF_FORCEFONTEXIST, CF_INITTOLOGFONTSTRUCT, CF_NOSCRIPTSEL, CF_NOVERTFONTS,
    CF_SCREENFONTS, CF_TTONLY, CHOOSEFONTW,
};
use windows_sys::Win32::UI::HiDpi::AdjustWindowRectExForDpi;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, GetKeyState, ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, MOD_ALT,
    MOD_CONTROL, MOD_SHIFT, TME_LEAVE, TRACKMOUSEEVENT, VK_BACK, VK_CONTROL, VK_DELETE, VK_DOWN,
    VK_END, VK_ESCAPE, VK_F4, VK_HOME, VK_LCONTROL, VK_LEFT, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MENU,
    VK_NEXT, VK_PRIOR, VK_RCONTROL, VK_RETURN, VK_RIGHT, VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SHIFT,
    VK_SPACE, VK_TAB, VK_UP,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallWindowProcW, CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect,
    GetForegroundWindow, GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW, HideCaret,
    IsWindow, KillTimer, LoadCursorW, LoadImageW, MoveWindow, RegisterClassExW,
    SendMessageW, SetCursor, SetForegroundWindow, SetTimer, SetWindowLongPtrW, SetWindowPos,
    SetWindowTextW, ShowCaret, ShowWindow, CS_HREDRAW, CS_VREDRAW, EN_CHANGE, EN_KILLFOCUS,
    EN_SETFOCUS, ES_AUTOHSCROLL, ES_LEFT, ES_UPPERCASE, GCLP_HICON, GWLP_WNDPROC, HICON, HMENU,
    HTCLIENT, IDC_ARROW, IDC_CROSS, IDC_HAND, IDC_IBEAM, IMAGE_ICON, LR_DEFAULTSIZE,
    LR_SHARED, SWP_FRAMECHANGED, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_SHOW, SW_SHOWNA, SW_SHOWNORMAL,
    TPM_LEFTALIGN, TPM_TOPALIGN, TPM_VERTICAL, WA_INACTIVE, WM_ACTIVATE, WM_CAPTURECHANGED,
    WM_CHAR, WM_CLOSE, WM_COMMAND,
    WM_CTLCOLOREDIT, WM_DPICHANGED, WM_DRAWITEM, WM_ERASEBKGND, WM_GETICON, WM_KEYDOWN,
    WM_KILLFOCUS, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MEASUREITEM, WM_MENUCHAR,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCACTIVATE, WM_NCDESTROY, WM_PAINT, WM_RBUTTONDOWN,
    WM_RBUTTONUP, WM_SETCURSOR, WM_SETFONT, WM_SETICON, WM_SYSCHAR, WM_SYSKEYDOWN, WM_TIMER,
    WNDCLASSEXW, WNDPROC, WS_CAPTION, WS_CHILD, WS_CLIPCHILDREN, WS_EX_APPWINDOW, WS_EX_TOPMOST,
    WS_OVERLAPPED, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
};

use crate::ai_notice;
use crate::anim::{self, Anims, FAST_MS, FRAME_MS, MOVE_MS};
use crate::app;
use crate::config::{self, is_hex, Consent, Paths, Settings, Startup, THEMES};
use crate::dialog;
use crate::gfx::{self, Align, Bitmap, Canvas, Color, Font, Logo, Rect, Weight};
use crate::hotkeys::{self, Hotkey};
use crate::lang::{self, tx, Lang, Txt};
use crate::menu::{self, MenuItem, MenuPalette, MenuSwatch, PopupAnchor};
use crate::model::Level;
use crate::setup_ui::draw_primary_button;
use crate::tr;
use crate::usage::{self, Usage};
use crate::util::{self, wide_str};
use crate::version::{self, Footer};
use crate::widget;

/// Paleta resuelta de la ventana de Ajustes según el modo y el color de barra activo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Palette {
    pub dark: bool,
    pub bg: Color,
    pub side: Color,
    pub text: Color,
    pub muted: Color,
    pub line: Color,
    pub accent: Color,
    pub side_link: Color,
    pub ctrl: Color,
    pub hover: Color,
    pub active: Color,
    pub off: Color,
    pub danger: Color,
    pub error: Color,
    pub nav_hover: Color,
    pub nav_idle: Color,
}

impl Palette {
    pub(crate) fn for_mode(dark: bool, bar: Color) -> Self {
        let mut p = if dark {
            Self {
                dark: true,
                bg: Color::rgb(0x26, 0x26, 0x24),
                side: Color::rgb(0x1F, 0x1E, 0x1D),
                text: Color::rgb(0xF5, 0xF4, 0xEF),
                muted: Color::rgb(0xA3, 0xA3, 0xA3),
                line: Color::rgb(0x3A, 0x3A, 0x38),
                accent: Color::rgb(0x00, 0x9C, 0xA6),
                side_link: Color::rgb(0x00, 0x9C, 0xA6),
                ctrl: Color::rgb(0x30, 0x30, 0x2E),
                hover: Color::rgb(0x3A, 0x3A, 0x37),
                active: Color::rgb(0x45, 0x45, 0x3F),
                off: Color::rgb(0x5A, 0x5A, 0x55),
                danger: Color::rgb(0xE5, 0x48, 0x4D),
                error: Color::rgb(0xF4, 0x82, 0x82),
                nav_hover: Color::rgb(42, 42, 40),
                nav_idle: Color::rgb(220, 220, 214),
            }
        } else {
            Self {
                dark: false,
                bg: Color::rgb(0xFA, 0xF9, 0xF5),
                side: Color::rgb(0xF1, 0xEF, 0xE8),
                text: Color::rgb(0x1F, 0x1E, 0x1D),
                muted: Color::rgb(0x65, 0x64, 0x5F),
                line: Color::rgb(0xDE, 0xDB, 0xD1),
                accent: Color::rgb(0x00, 0x68, 0x6F),
                side_link: Color::rgb(0x00, 0x68, 0x6F),
                ctrl: Color::rgb(0xFF, 0xFF, 0xFF),
                hover: Color::rgb(0xE4, 0xE1, 0xD6),
                active: Color::rgb(0xD8, 0xD4, 0xC7),
                off: Color::rgb(0x8F, 0x8C, 0x82),
                danger: Color::rgb(0xC0, 0x32, 0x3A),
                error: Color::rgb(0xB3, 0x26, 0x1E),
                nav_hover: Color::rgb(0xEA, 0xE7, 0xDD),
                nav_idle: Color::rgb(0x3D, 0x3C, 0x38),
            }
        };
        p.accent = util::readable_accent(bar, p.bg, p.text);
        p.side_link = util::readable_accent_min(bar, p.side, p.text, 4.5);
        p
    }

    pub(crate) fn from_settings(s: &Settings) -> Self {
        let dark = s.is_dark();
        let fallback_bar = if dark {
            Color::rgb(0x00, 0x9C, 0xA6)
        } else {
            Color::rgb(0x00, 0x68, 0x6F)
        };
        let bar = s
            .colors
            .get("bar")
            .and_then(|h| Color::from_hex(h))
            .unwrap_or(fallback_bar);
        Self::for_mode(dark, bar)
    }
}

/// Paleta de menús desplegables de Ajustes.
pub fn dropdown_palette(s: &Settings) -> MenuPalette {
    let p = Palette::from_settings(s);
    let accent = util::readable_accent(p.accent, p.ctrl, p.text);
    MenuPalette::new(p.ctrl, p.text, accent, p.muted)
}

/// Entradas del selector de tema con la muestra de colores de cada tema.
pub fn theme_dropdown_items(s: &Settings) -> Vec<MenuItem> {
    THEMES
        .iter()
        .enumerate()
        .map(|(i, &(id, cols))| {
            let swatch = Some(MenuSwatch {
                bg: Color::from_hex(cols[0]).unwrap_or(Color::BLACK),
                bar: Color::from_hex(cols[2]).unwrap_or(Color::WHITE),
                accent: Color::from_hex(cols[3]).unwrap_or(Color::WHITE),
            });
            MenuItem::Action {
                id: (i + 1) as u32,
                label: config::theme_label(id).to_string(),
                icon: None,
                checked: s.theme.as_deref() == Some(id),
                disabled: false,
                swatch,
            }
        })
        .collect()
}

// Glifos de Segoe MDL2 Assets (idénticos a Ajustes.cs).
const G_CHEVRON: &str = "\u{E70D}";
const G_SEARCH: &str = "\u{E721}";
const G_USO: &str = "\u{E9D9}";
const G_APARIENCIA: &str = "\u{E771}";
const G_COLORES: &str = "\u{E790}";
const G_VENTANA: &str = "\u{E8A7}";
const G_AVISOS: &str = "\u{EA8F}";
const G_ATAJOS: &str = "\u{E765}";
const G_INTEGRACIONES: &str = "\u{E71B}";
const G_PERMISOS: &str = "\u{EA18}";
const G_FONT: &str = "\u{E8D2}";
const G_RESET: &str = "\u{E72C}";
const G_CHECK: &str = "\u{E73E}";
const G_SAVE: &str = "\u{E734}";
const G_REVOKE: &str = "\u{E74D}";
const G_CLEAR: &str = "\u{E711}";
// Los glifos de Segoe MDL2 se dibujan ~2 px más altos que el texto.
const GLYPH_Y_OFF: f32 = 1.0;

const BASE_W: f32 = 920.0;
const BASE_H: f32 = 640.0;
const SIDE_W: f32 = 220.0;

const PAGE_USAGE: usize = 0;
const PAGE_APPEARANCE: usize = 1;
const PAGE_COLORS: usize = 2;
const PAGE_WINDOW: usize = 3;
const PAGE_ALERTS: usize = 4;
const PAGE_HOTKEYS: usize = 5;
const PAGE_INTEGRATIONS: usize = 6;
const PAGE_PERMISSIONS: usize = 7;

const COLOR_KEYS: [&str; 3] = ["fg", "bg", "bar"];
const STYLE_VALUES: [&str; 2] = ["moderno", "clasico"];
const MODE_VALUES: [&str; 3] = ["auto", "claro", "oscuro"];
const NAV_ITEMS: [(Txt, &str, usize); 8] = [
    (tx("Uso", "Usage"), G_USO, 0),
    (tx("Apariencia", "Appearance"), G_APARIENCIA, 1),
    (tx("Colores", "Colors"), G_COLORES, 1),
    (tx("Ventana", "Window"), G_VENTANA, 1),
    (tx("Avisos", "Alerts"), G_AVISOS, 1),
    (tx("Atajos", "Shortcuts"), G_ATAJOS, 1),
    (tx("Integraciones", "Integrations"), G_INTEGRACIONES, 1),
    (tx("Permisos", "Permissions"), G_PERMISOS, 2),
];
pub const PAGES: usize = NAV_ITEMS.len();
const NAV_GROUPS: [Txt; 3] = [
    tx("Consumo", "Activity"),
    tx("Preferencias", "Preferences"),
    tx("Privacidad", "Privacy"),
];

const ID_EDIT_SEARCH: usize = 101;
const ID_EDIT_HEX: usize = 102;
const TIMER_ANIM: usize = 1;
const CLASS_NAME: &str = "AIQuotaBarSettingsWindow";
const APP_VERSION_LABEL: &str = concat!("AI Quota Bar ", env!("CARGO_PKG_VERSION"));
const WIN_TITLE: Txt = tx("Ajustes · AI Quota Bar", "Settings · AI Quota Bar");
const TXT_CHECK_UPDATES: Txt = tx("Buscar actualizaciones", "Check for updates");
const TXT_CHECKING: Txt = tx("Buscando…", "Checking…");
const TXT_UP_TO_DATE: Txt = tx("Tienes la última versión", "You have the latest version");
const TXT_OFFLINE: Txt = tx("Sin conexión.", "No connection.");
const TXT_FAILED: Txt = tx("GitHub no responde.", "GitHub is not responding.");
const TXT_RETRY: Txt = tx("Reintentar", "Try again");
const TXT_NEW_VER: Txt = tx("Versión nueva: {}", "New version: {}");
const TXT_UPDATE: Txt = tx("Actualizar", "Update");
const TXT_DOWNLOADING: Txt = tx("Descargando la {}…", "Downloading {}…");
const TXT_INSTALLING: Txt = tx("Sigue en el instalador", "Continue in the installer");
const TXT_PCT: Txt = tx("{} %", "{}%");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RowId {
    Style,
    Theme,
    Font,
    Opacity,
    Mode,
    Language,
    ResetLook,
    ColorTarget,
    Favorites,
    Taskbar,
    KeepFloating,
    StripColumn,
    Pinned,
    Minimized,
    ShowClaude,
    ShowGemini,
    Startup,
    Notify,
    NotifyFirst,
    NotifySecond,
    NotifyPace,
    AiClaude,
    AiAntigravity,
    AiOther,
    AiAdvice,
    AiDirect,
    AiChange,
    CheckUpdates,
    Hotkey(usize),
    Usage,
    Account,
    Plan,
    Gemini,
    Names,
    Revoke,
}

struct RowSpec {
    id: RowId,
    title: Txt,
    desc: Txt,
    keywords: (&'static str, &'static str),
    line: bool,
}

const ALL_ROWS: [RowSpec; 39] = [
    // Apariencia
    RowSpec {
        id: RowId::Style,
        title: tx("Estilo", "Style"),
        desc: tx(
            "Moderno: límites de cada IA con barra. Clásico: agrega la tabla con promedios y output.",
            "Modern: each AI's limits with bars. Classic: adds the table with averages and output.",
        ),
        keywords: ("", ""),
        line: true,
    },
    RowSpec {
        id: RowId::Theme,
        title: tx("Tema", "Theme"),
        desc: tx(
            "Colores del widget. Si cambias un color a mano, el tema pasa a Personalizado.",
            "Widget colors. Editing a color manually switches the theme to Custom.",
        ),
        keywords: ("", ""),
        line: true,
    },
    RowSpec {
        id: RowId::Font,
        title: tx("Fuente", "Font"),
        desc: tx(
            "Familia y tamaño del texto del widget. Una monoespaciada alinea mejor las columnas.",
            "Font family and size for the widget. A monospace font aligns columns better.",
        ),
        keywords: ("letra tipografia", "typeface typography"),
        line: true,
    },
    RowSpec {
        id: RowId::Opacity,
        title: tx("Transparencia", "Transparency"),
        desc: tx(
            "Deja ver lo que hay detrás del widget.",
            "Lets you see what is behind the widget.",
        ),
        keywords: ("opacidad", "opacity"),
        line: true,
    },
    RowSpec {
        id: RowId::Mode,
        title: tx("Modo de Ajustes", "Settings mode"),
        desc: tx(
            "Colores de esta ventana. Automático sigue a Windows. El widget conserva su tema.",
            "Colors of this window. Automatic follows Windows. The widget keeps its theme.",
        ),
        keywords: ("modo claro oscuro noche", "mode light dark night"),
        line: true,
    },
    RowSpec {
        id: RowId::Language,
        title: tx("Idioma", "Language"),
        desc: tx(
            "Automático usa el idioma de Windows.",
            "Automatic follows your Windows language.",
        ),
        keywords: (
            "idioma language lengua spanish ingles Español English 中文（简体） हिन्दी Português (Brasil) Français Русский Deutsch 日本語",
            "",
        ),
        line: true,
    },
    RowSpec {
        id: RowId::ResetLook,
        title: tx("Restablecer apariencia", "Reset appearance"),
        desc: tx(
            "Vuelve al estilo y al tema por defecto. No toca fijar, minimizar ni tus favoritos.",
            "Restores the default style and theme. Keeps pin, minimize, and your favorites.",
        ),
        keywords: ("", ""),
        line: false,
    },
    // Colores
    RowSpec {
        id: RowId::ColorTarget,
        title: tx("Color que editas", "Color to edit"),
        desc: tx(
            "La rueda da tono y saturación; la barra, brillo.",
            "The wheel sets hue and saturation; the bar sets brightness.",
        ),
        keywords: (
            "texto fondo barras rueda hex rgb",
            "text background bars wheel hex rgb",
        ),
        line: true,
    },
    RowSpec {
        id: RowId::Favorites,
        title: tx("Favoritos", "Favorites"),
        desc: tx(
            "Clic aplica el favorito al color que editas; clic derecho lo quita. Hasta 24.",
            "Click applies a favorite to the edited color; right-click removes it. Up to 24.",
        ),
        keywords: ("guardar", "save"),
        line: false,
    },
    // Ventana
    RowSpec {
        id: RowId::Taskbar,
        title: tx("Mostrar en la barra de tareas", "Show on taskbar"),
        desc: tx(
            "Una tira junto al reloj con los límites de 5 horas y semanal de cada IA. Al pasar el mouse muestra el widget; un clic lo deja abierto; clic derecho abre el menú.",
            "A strip next to the clock with 5-hour and weekly limits for each AI. Hover shows the widget; click keeps it open; right-click opens the menu.",
        ),
        keywords: ("taskbar barra reloj bandeja", "taskbar strip clock tray"),
        line: true,
    },
    RowSpec {
        id: RowId::KeepFloating,
        title: tx("Mantener también el widget flotante", "Also keep floating widget"),
        desc: tx(
            "El widget queda siempre a la vista donde lo dejes, también en otro monitor. Un clic en la tira lo trae al frente.",
            "Keeps the widget visible wherever you place it, even on another monitor. Clicking the strip brings it to front.",
        ),
        keywords: (
            "monitor pantalla segundo celular panel",
            "monitor screen second display panel",
        ),
        line: true,
    },
    RowSpec {
        id: RowId::StripColumn,
        title: tx("Límites en columna", "Stacked limits"),
        desc: tx(
            "En la tira, el límite semanal va debajo del de 5 horas. Con dos IA, una queda al lado de la otra.",
            "In the strip, the weekly limit goes below the 5-hour one. With two AIs, they sit side by side.",
        ),
        keywords: ("sesion semana vertical apilar", "session week vertical column"),
        line: true,
    },
    RowSpec {
        id: RowId::Pinned,
        title: tx("Fijar encima de otras ventanas", "Pin on top of other windows"),
        desc: tx(
            "El widget queda sobre las demás ventanas. Para ocultarlo en la bandeja hay que soltarlo.",
            "Keeps the widget above other windows. Unpin it first to hide it to the tray.",
        ),
        keywords: ("", "always on top"),
        line: true,
    },
    RowSpec {
        id: RowId::Minimized,
        title: tx("Mostrar minimizado", "Show minimized"),
        desc: tx(
            "Una sola línea con el plan de 5 horas y el semanal, o el total de hoy.",
            "A single line with 5-hour and weekly quota, or today's total.",
        ),
        keywords: ("", "compact"),
        line: false,
    },
    RowSpec {
        id: RowId::ShowClaude,
        title: tx("Mostrar Claude", "Show Claude"),
        desc: tx(
            "Sus límites y tokens en el widget y en la tira.",
            "Its limits and tokens in the widget and strip.",
        ),
        keywords: ("ocultar desactivar ia", "hide disable ai"),
        line: true,
    },
    RowSpec {
        id: RowId::ShowGemini,
        title: tx("Mostrar Gemini", "Show Gemini"),
        desc: tx(
            "Sus límites y tokens de Antigravity. Necesita el permiso de Gemini.",
            "Its limits and tokens from Antigravity. Requires Gemini permission.",
        ),
        keywords: ("ocultar desactivar ia", "hide disable ai"),
        line: false,
    },
    RowSpec {
        id: RowId::Startup,
        title: tx("Abrir al iniciar sesión", "Start at sign-in"),
        desc: tx(
            "Abre el widget al entrar a Windows y lo aprueba en Aplicaciones de inicio. Si lo dejaste oculto, arranca en la bandeja.",
            "Opens the widget when you sign in to Windows and approves it in Startup apps. If left hidden, it starts in the tray.",
        ),
        keywords: ("arranque windows", "startup boot windows"),
        line: false,
    },
    // Avisos
    RowSpec {
        id: RowId::Notify,
        title: tx("Avisar cuando quede poco cupo", "Alert when quota runs low"),
        desc: tx(
            "Notificación de Windows cuando Claude o Gemini pasan cada nivel de uso, en 5 horas o en la semana, y otra cuando ese cupo se renueva.",
            "Windows notification when Claude or Gemini crosses each usage threshold, for 5-hour or weekly quota, and again when that quota renews.",
        ),
        keywords: ("notificacion alerta limite", "notification alert limit quota"),
        line: true,
    },
    RowSpec {
        id: RowId::NotifyFirst,
        title: tx("Primer aviso", "First alert"),
        desc: tx(
            "Porcentaje usado que lanza el primer aviso.",
            "Used percentage that triggers the first alert.",
        ),
        keywords: ("notificacion umbral nivel", "notification threshold level"),
        line: true,
    },
    RowSpec {
        id: RowId::NotifySecond,
        title: tx("Segundo aviso", "Second alert"),
        desc: tx(
            "Si coincide con el primero, llega uno solo.",
            "If equal to the first, only one alert is sent.",
        ),
        keywords: ("notificacion umbral nivel", "notification threshold level"),
        line: true,
    },
    RowSpec {
        id: RowId::NotifyPace,
        title: tx(
            "Avisar si a este ritmo no alcanza",
            "Alert when the pace is too fast",
        ),
        desc: tx(
            "Una vez por ventana de 5 horas, si el cupo se acabaría antes de renovarse. Necesita unos 20 minutos de uso para calcularlo.",
            "Once per 5-hour window, if the quota would run out before it renews. Needs about 20 minutes of usage to work it out.",
        ),
        keywords: (
            "ritmo velocidad notificacion agotar",
            "pace rate speed notification run out",
        ),
        line: false,
    },
    RowSpec {
        id: RowId::AiClaude,
        title: tx("Avisar a Claude Code", "Tell Claude Code"),
        desc: tx(
            "Cuando trabajas ahí: al empezar una conversación le dice cuánto queda de cada límite, y él te lo cuenta. Agrega dos avisos automáticos (hooks) a su configuración.",
            "When you work there: at the start of a conversation, tells it how much of each limit is left, and it tells you. Adds two automatic hooks to its settings.",
        ),
        keywords: (
            "claude hook cuota aviso ia",
            "claude hook quota notice ai",
        ),
        line: true,
    },
    RowSpec {
        id: RowId::AiAntigravity,
        title: tx("Avisar a Antigravity", "Tell Antigravity"),
        desc: tx(
            "Cuando trabajas ahí. No llega a las conversaciones que corren en la nube.",
            "When you work there. Does not reach conversations running in the cloud.",
        ),
        keywords: (
            "gemini antigravity hook cuota aviso ia",
            "gemini antigravity hook quota notice ai",
        ),
        line: true,
    },
    RowSpec {
        id: RowId::AiOther,
        title: tx("Avisar a otra IA o editor", "Tell another AI or editor"),
        desc: tx(
            "Para Cursor, Codex, Copilot y otros. Mantiene un archivo con tus cuotas y copia la instrucción que pegas en sus reglas.",
            "For Cursor, Codex, Copilot, and others. Keeps a file with your quotas and copies the instruction you paste into their rules.",
        ),
        keywords: (
            "cursor codex copilot windsurf vscode editor ide reglas",
            "cursor codex copilot windsurf vscode editor ide rules",
        ),
        line: true,
    },
    RowSpec {
        id: RowId::AiAdvice,
        title: tx("Recomendar qué IA usar", "Recommend which AI to use"),
        desc: tx(
            "Compara lo que queda de la semana en cada una para que se gasten parejas. La IA te pregunta antes de pasar una tarea, salvo que actives «Pasar el trabajo sin preguntar».",
            "Compares what is left of the week in each one so they are used evenly. The AI asks before handing off a task, unless you turn on “Hand off work without asking”.",
        ),
        keywords: (
            "claude gemini recomendar cuota consejo ia",
            "claude gemini recommend quota advice ai",
        ),
        line: true,
    },
    RowSpec {
        id: RowId::AiDirect,
        title: tx("Pasar el trabajo sin preguntar", "Hand off work without asking"),
        desc: tx(
            "Si conviene la otra IA, la que estés usando te avisa en una línea y le manda las tareas grandes: una dirige y la otra ejecuta. El código de trabajo o de un cliente siempre se pregunta. Necesita «Recomendar qué IA usar».",
            "If the other AI is better, the one you are using tells you in one line and sends big tasks over: one directs and the other executes. Work or client code always asks first. Requires “Recommend which AI to use”.",
        ),
        keywords: (
            "claude gemini agy delegar automatico permiso",
            "claude gemini agy delegate automatic permission",
        ),
        line: true,
    },
    RowSpec {
        id: RowId::AiChange,
        title: tx("Avisar otra vez si cambia", "Alert again if it changes"),
        desc: tx(
            "Repite el aviso a media conversación cuando cambia la recomendación.",
            "Repeats the notice mid-conversation when the recommendation changes.",
        ),
        keywords: (
            "claude gemini cuota cambio aviso ia",
            "claude gemini quota change notice ai",
        ),
        line: false,
    },
    RowSpec {
        id: RowId::CheckUpdates,
        title: tx("Avisar si hay una versión nueva", "Check for new versions"),
        desc: tx(
            "Varias veces al día pregunta a api.github.com cuál es la última versión y avisa una vez. No envía datos tuyos (GitHub ve tu IP, como cualquier web). Solo descarga si pulsas «Actualizar».",
            "Several times a day it asks api.github.com for the latest version and notifies you once. It sends no data of yours (GitHub sees your IP, like any website). It only downloads if you press “Update”.",
        ),
        keywords: (
            "actualizar actualizacion github internet",
            "update updates release github internet",
        ),
        line: false,
    },
    // Atajos
    RowSpec {
        id: RowId::Hotkey(0),
        title: tx("Mostrar u ocultar el widget", "Show or hide widget"),
        desc: tx(
            "En la barra de tareas, abre o cierra la tarjeta.",
            "On the taskbar, opens or closes the card.",
        ),
        keywords: (
            "atajo teclado tecla combinacion",
            "shortcut hotkey keyboard key",
        ),
        line: true,
    },
    RowSpec {
        id: RowId::Hotkey(1),
        title: tx("Actualizar ahora", "Refresh now"),
        desc: tx(
            "Vuelve a consultar los límites.",
            "Queries limits again.",
        ),
        keywords: (
            "atajo teclado tecla combinacion",
            "shortcut hotkey keyboard key",
        ),
        line: true,
    },
    RowSpec {
        id: RowId::Hotkey(2),
        title: tx("Abrir Ajustes", "Open Settings"),
        desc: tx(
            "Trae esta ventana al frente.",
            "Brings this window to front.",
        ),
        keywords: (
            "atajo teclado tecla combinacion",
            "shortcut hotkey keyboard key",
        ),
        line: true,
    },
    RowSpec {
        id: RowId::Hotkey(3),
        title: tx("Mostrar en la barra de tareas", "Show on taskbar"),
        desc: tx(
            "Cambia entre la tira y el widget flotante.",
            "Switches between the strip and the floating widget.",
        ),
        keywords: (
            "atajo teclado tecla combinacion",
            "shortcut hotkey keyboard key",
        ),
        line: true,
    },
    RowSpec {
        id: RowId::Hotkey(4),
        title: tx("Fijar encima de otras ventanas", "Pin on top of other windows"),
        desc: tx(
            "Fija o suelta el widget flotante.",
            "Pins or unpins the floating widget.",
        ),
        keywords: (
            "atajo teclado tecla combinacion",
            "shortcut hotkey keyboard key",
        ),
        line: false,
    },
    // Permisos
    RowSpec {
        id: RowId::Usage,
        title: tx("Uso de tokens de este PC", "Token usage on this PC"),
        desc: tx(
            "Necesario. Solo lee contadores de tokens y fechas; el contenido de tus conversaciones se descarta.",
            "Required. Only reads token counts and timestamps; conversation content is discarded.",
        ),
        keywords: ("", ""),
        line: true,
    },
    RowSpec {
        id: RowId::Account,
        title: tx("Mostrar mi cuenta", "Show my account"),
        desc: tx(
            "Email y organización de la cuenta de Claude conectada en este equipo.",
            "Email and organization of the Claude account signed in on this PC.",
        ),
        keywords: ("email", "email"),
        line: true,
    },
    RowSpec {
        id: RowId::Plan,
        title: tx("Límites reales del plan", "Real plan limits"),
        desc: tx(
            "Usa el token de sesión de Claude Code solo en memoria para consultar api.anthropic.com, igual que /usage.",
            "Uses the Claude Code session token in memory only to query api.anthropic.com, just like /usage.",
        ),
        keywords: ("token limite", "token limit"),
        line: true,
    },
    RowSpec {
        id: RowId::Gemini,
        title: tx("Límites y tokens de Gemini", "Gemini limits and tokens"),
        desc: tx(
            "Ejecuta agy usage para leer los límites y lee los contadores locales de Antigravity. No lee tus credenciales.",
            "Runs agy usage to read limits and reads local Antigravity counters. Never reads your credentials.",
        ),
        keywords: ("gemini antigravity agy limite", "gemini antigravity agy limit"),
        line: true,
    },
    RowSpec {
        id: RowId::Names,
        title: tx("Nombres de proyecto y modelo", "Project and model names"),
        desc: tx(
            "Reparte el gasto por proyecto y por modelo en la página Uso, y estima su costo. Los nombres se quedan en este PC.",
            "Breaks down usage by project and model on the Usage page and estimates its cost. The names stay on this PC.",
        ),
        keywords: ("gasto costo dinero carpeta", "spending cost money folder"),
        line: false,
    },
    RowSpec {
        id: RowId::Revoke,
        title: tx("Revocar todos los permisos", "Revoke all permissions"),
        desc: tx(
            "Borra permisos y cachés del widget y lo cierra. Al abrirlo de nuevo te volverá a preguntar.",
            "Deletes widget permissions and caches and quits. Next time you open it, it will ask again.",
        ),
        keywords: ("", ""),
        line: false,
    },
];

fn row_spec(id: RowId) -> &'static RowSpec {
    ALL_ROWS
        .iter()
        .find(|r| r.id == id)
        .expect("RowId siempre existe en ALL_ROWS")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FocusId {
    Search,
    Nav(usize),
    Row(RowId),
    Hex,
    NewVersion,
    CheckNow,
    UpdateBtn,
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HitTarget {
    SearchBox,
    Nav(usize),
    NewVersion,
    CheckNow,
    UpdateBtn,
    Close,
    Seg(RowId, usize),
    DropBtn(RowId),
    FontBtn,
    Slider(RowId),
    ResetBtn,
    Wheel,
    Bright,
    HexBox,
    SaveFavBtn,
    FavCell(usize),
    Toggle(RowId),
    HotkeyBox(usize),
    HotkeyClear(usize),
    RevokeBtn,
    ScrollThumb,
    ScrollTrack,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum DragTarget {
    Slider(RowId),
    Wheel,
    Bright,
    Scroll { grab_offset: f32 },
    Press(HitTarget),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum AnimKey {
    Hover(HitTarget),
    Press(HitTarget),
    Toggle(RowId),
    Nav,
    Seg(RowId),
    Slider(RowId),
}

// Acciones que disparan cambios de app o diálogos modales: siempre se ejecutan fuera de cualquier borrow de UI.
enum Action {
    None,
    ChangeStyle(&'static str),
    ChangeMode(&'static str),
    OpenDropdown(RowId, Rect),
    PickFont,
    ChangeOpacity(f64),
    ResetLook,
    ChangeColor(String, String),
    SaveFav,
    RemoveFav(String),
    ToggleTaskbar(bool),
    ToggleKeepFloating(bool),
    ToggleStripColumn(bool),
    TogglePinned(bool),
    ToggleMinimized(bool),
    ToggleShowClaude(bool),
    ToggleShowGemini(bool),
    ToggleStartup(bool),
    ToggleNotify(bool),
    ChangeNotifyAt(usize, u8),
    ToggleNotifyPace(bool),
    ToggleAiClaude(bool),
    ToggleAiAntigravity(bool),
    ToggleAiOther(bool),
    ToggleAiAdvice(bool),
    ToggleAiDirect(bool),
    ToggleAiChange(bool),
    ToggleCheckUpdates(bool),
    OpenReleases,
    CheckNow,
    StartUpdate,
    StartCapture(usize),
    ClearHotkey(usize),
    ToggleAccount(bool),
    TogglePlan(bool),
    ToggleGemini(bool),
    ToggleNames(bool),
    Revoke,
    CloseWindow,
    FocusEdit(HWND),
    FocusMain,
    ClearSearchAndSelect(usize),
}

// --- Fuentes escaladas ---

pub(crate) struct Fonts {
    scale: f32,
    pub(crate) title: Font,
    pub(crate) group: Font,
    pub(crate) row_title: Font,
    pub(crate) desc: Font,
    pub(crate) body: Font,
    mono: Font,
    pub(crate) glyph: Font,
    small_glyph: Font,
    pub(crate) small: Font,
    font_btn: Font,
    font_btn_family: String,
}

impl Fonts {
    pub(crate) fn new(scale: f32, user_font: &str) -> Self {
        Self::for_lang(scale, user_font, lang::current())
    }

    pub(crate) fn for_lang(scale: f32, user_font: &str, ui_lang: Lang) -> Self {
        let pt = |p: f32| (p * (96.0 / 72.0) * scale).round();
        let ui = gfx::ui_font_family(ui_lang);
        Self {
            scale,
            title: Font::new(ui, pt(15.0), Weight::SemiBold),
            group: Font::new(ui, pt(11.0), Weight::SemiBold),
            row_title: Font::new(ui, pt(10.0), Weight::SemiBold),
            desc: Font::new(ui, pt(9.0), Weight::Regular),
            body: Font::new(ui, pt(9.5), Weight::Regular),
            mono: Font::new("Consolas", pt(10.0), Weight::Regular),
            glyph: Font::new("Segoe MDL2 Assets", pt(11.0), Weight::Regular),
            small_glyph: Font::new("Segoe MDL2 Assets", pt(9.0), Weight::Regular),
            small: Font::new(ui, pt(9.0), Weight::Regular),
            font_btn: Font::new(user_font, pt(10.0), Weight::Regular),
            font_btn_family: user_font.to_string(),
        }
    }

    fn ensure_user_font(&mut self, family: &str) {
        if self.font_btn_family != family {
            let size = (10.0 * (96.0 / 72.0) * self.scale).round();
            self.font_btn = Font::new(family, size, Weight::Regular);
            self.font_btn_family = family.to_string();
        }
    }
}

// --- Bloques y layout ---

/// Textos de página: título de sección, grupo, aviso vacío y nota al pie.
#[derive(Clone, Copy)]
enum TextKind {
    Header,
    Group,
    Empty,
    Note,
}

enum Block {
    Text {
        kind: TextKind,
        text: String,
        rect: Rect,
        pad_top: f32,
    },
    Row {
        id: RowId,
        rect: Rect,
        ctrl_rect: Rect,
        text_w: f32,
        top_pad: f32,
        title_h: f32,
    },
    ColorEditor {
        rect: Rect,
        wheel: Rect,
        bright: Rect,
        preview: Rect,
        hex_label: Rect,
        hex_box: Rect,
        rgb_label: Rect,
        rgb_val: Rect,
    },
    SwatchStrip {
        rect: Rect,
        cells: Vec<(Rect, String)>,
    },
    Usage {
        rect: Rect,
        legend_inline: bool,
        chart_y: f32,
        chart_h: f32,
        lists_y: Option<f32>,
    },
}

#[derive(Default)]
struct FooterLayout {
    compact: bool,
    brand_rect: Option<Rect>,
    link_rect: Option<Rect>,
    row_rect: Option<Rect>,
    row_two_lines: bool,
    update_btn: Option<Rect>,
    progress_bar: Option<Rect>,
}

#[derive(Default)]
struct Layout {
    client_w: f32,
    client_h: f32,
    side_w: f32,
    search_box: Rect,
    search_edit: Rect,
    nav_groups: Vec<(&'static str, Rect)>,
    nav_rects: [Rect; NAV_ITEMS.len()],
    footer: FooterLayout,
    close_btn: Rect,
    blocks: Vec<Block>,
    hits: Vec<(Rect, HitTarget)>,
    tab_order: Vec<(FocusId, Option<Rect>)>,
    hex_edit: Option<Rect>,
    wheel_rect: Option<Rect>,
    bright_rect: Option<Rect>,
    sliders: Vec<(RowId, Rect)>,
    fav_cells: Vec<(Rect, String)>,
    content_h: f32,
    max_scroll: f32,
    scroll_track: Option<Rect>,
    scroll_thumb: Option<Rect>,
}

pub(crate) fn px(v: f32, k: f32) -> f32 {
    (v * k).round()
}

/// Normaliza a minúsculas sin tildes ni marcas combinantes (para búsqueda insensible a mayúsculas y acentos).
fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.to_lowercase().chars() {
        if ('\u{0300}'..='\u{036F}').contains(&ch) {
            continue;
        }
        let base = match ch {
            'á' | 'à' | 'ä' | 'â' | 'ã' | 'å' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            'ý' | 'ÿ' => 'y',
            'ё' => 'е',
            other => other,
        };
        out.push(base);
    }
    out
}

/// Comprueba si la fila coincide con la búsqueda en español, inglés o el idioma activo.
fn row_matches(spec: &RowSpec, q_folded: &str) -> bool {
    let hay = fold(&format!(
        "{} {} {} {} {} {} {} {}",
        spec.title.0,
        spec.title.1,
        lang::pick(spec.title),
        spec.desc.0,
        spec.desc.1,
        lang::pick(spec.desc),
        spec.keywords.0,
        spec.keywords.1
    ));
    hay.contains(q_folded)
}

fn seg_count(id: RowId) -> Option<usize> {
    match id {
        RowId::Style => Some(STYLE_VALUES.len()),
        RowId::Mode => Some(MODE_VALUES.len()),
        RowId::ColorTarget => Some(COLOR_KEYS.len()),
        _ => None,
    }
}

fn style_idx(val: &str) -> usize {
    if val == "clasico" { 1 } else { 0 }
}

fn mode_idx(val: &str) -> usize {
    match val {
        "claro" => 1,
        "oscuro" => 2,
        _ => 0,
    }
}

fn dropdown_label(id: RowId, settings: &Settings) -> &str {
    match id {
        RowId::Theme => settings
            .theme
            .as_deref()
            .map(config::theme_label)
            .unwrap_or_else(|| lang::t("Personalizado", "Custom")),
        RowId::Language => match lang::from_code(&settings.language) {
            Some(l) => l.native(),
            None => lang::t("Automático", "Automatic"),
        },
        _ => "",
    }
}

/// Acepta "#RRGGBB" o "RRGGBB" con espacios alrededor y lo devuelve en mayúsculas con '#'.
fn normalize_hex(input: &str) -> Option<String> {
    let t = input.trim();
    if t.is_empty() {
        return None;
    }
    let cand = if t.starts_with('#') {
        t.to_string()
    } else {
        format!("#{}", t)
    };
    if is_hex(&cand) {
        Some(cand.to_ascii_uppercase())
    } else {
        None
    }
}

fn color_or(settings: &Settings, key: &str) -> Color {
    settings
        .colors
        .get(key)
        .and_then(|h| Color::from_hex(h))
        .unwrap_or(Color::BLACK)
}

fn slider_max(id: RowId) -> i32 {
    match id {
        RowId::Opacity => 7,
        RowId::NotifyFirst | RowId::NotifySecond => 10,
        _ => 1,
    }
}

fn slider_step(id: RowId, s: &Settings) -> i32 {
    match id {
        RowId::Opacity => ((1.0 - s.opacity) * 10.0).round().clamp(0.0, 7.0) as i32,
        RowId::NotifyFirst => ((s.notify_at[0] as i32 - 50) / 5).clamp(0, 10),
        RowId::NotifySecond => ((s.notify_at[1] as i32 - 50) / 5).clamp(0, 10),
        _ => 0,
    }
}

fn slider_label(id: RowId, step: i32) -> String {
    match id {
        RowId::Opacity => tr!("{} %", "{}%", step * 10),
        RowId::NotifyFirst | RowId::NotifySecond => tr!("{} %", "{}%", 50 + step * 5),
        _ => String::new(),
    }
}

fn slider_action(id: RowId, step: i32) -> Action {
    match id {
        RowId::Opacity => {
            let op = ((1.0 - step as f64 / 10.0) * 10.0).round() / 10.0;
            Action::ChangeOpacity(op)
        }
        RowId::NotifyFirst => Action::ChangeNotifyAt(0, (50 + step * 5) as u8),
        RowId::NotifySecond => Action::ChangeNotifyAt(1, (50 + step * 5) as u8),
        _ => Action::None,
    }
}

fn row_ctrl_size(
    id: RowId,
    k: f32,
    mc: &Canvas<'_>,
    fonts: &Fonts,
    settings: &Settings,
    row_w: f32,
) -> (f32, f32) {
    let h = px(36.0, k);
    let fit_btn = |min_w: f32, glyph: &str, text: &str| {
        let gw = mc.measure(glyph, &fonts.glyph).0 + px(6.0, k);
        let tw = mc.measure(text, &fonts.body).0;
        let natural = (gw + tw + px(28.0, k)).ceil();
        let cap = (row_w * 0.45).max(min_w);
        natural.max(min_w).min(cap)
    };
    match id {
        RowId::Style => {
            let max_lbl = mc
                .measure(lang::t("Moderno", "Modern"), &fonts.body)
                .0
                .max(mc.measure(lang::t("Clásico", "Classic"), &fonts.body).0);
            let seg_w = px(96.0, k).max((max_lbl + px(24.0, k)).ceil());
            let base = px(6.0, k) + px(96.0, k) * 2.0;
            let w = (px(6.0, k) + seg_w * 2.0).min((row_w * 0.50).max(base));
            (w, h)
        }
        RowId::Mode => {
            let max_lbl = [
                lang::t("Automático", "Automatic"),
                lang::t("Claro", "Light"),
                lang::t("Oscuro", "Dark"),
            ]
            .into_iter()
            .map(|s| mc.measure(s, &fonts.body).0)
            .fold(0.0f32, f32::max);
            let seg_w = px(84.0, k).max((max_lbl + px(20.0, k)).ceil());
            let base = px(6.0, k) + px(84.0, k) * 3.0;
            let w = (px(6.0, k) + seg_w * 3.0).min((row_w * 0.56).max(base));
            (w, h)
        }
        RowId::ColorTarget => {
            let dot_part = px(16.0, k);
            let max_lbl = [
                lang::t("Texto", "Text"),
                lang::t("Fondo", "Background"),
                lang::t("Barras", "Bars"),
            ]
            .into_iter()
            .map(|s| mc.measure(s, &fonts.body).0 + dot_part)
            .fold(0.0f32, f32::max);
            let seg_w = px(100.0, k).max((max_lbl + px(20.0, k)).ceil());
            let base = px(6.0, k) + px(100.0, k) * 3.0;
            let w = (px(6.0, k) + seg_w * 3.0).min((row_w * 0.56).max(base));
            (w, h)
        }
        RowId::Theme | RowId::Language => {
            let base = px(240.0, k);
            let tw = mc.measure(dropdown_label(id, settings), &fonts.body).0;
            let natural = (tw + px(52.0, k)).ceil();
            (natural.max(base).min((row_w * 0.48).max(base)), h)
        }
        RowId::Font => (px(240.0, k), h),
        RowId::Hotkey(i) => {
            let base = px(240.0, k);
            let lbl = settings.hotkeys[i]
                .map(|hk| hk.label())
                .unwrap_or_else(|| lang::t("Sin atajo", "No shortcut").to_string());
            let tw = mc
                .measure(&lbl, &fonts.body)
                .0
                .max(mc.measure(lang::t("Pulsa la combinación", "Press shortcut"), &fonts.body).0);
            let natural = (tw + px(52.0, k)).ceil();
            (natural.max(base).min((row_w * 0.48).max(base)), h)
        }
        RowId::Opacity | RowId::NotifyFirst | RowId::NotifySecond => (px(240.0, k), px(26.0, k)),
        RowId::ResetLook => (fit_btn(px(150.0, k), G_RESET, lang::t("Restablecer", "Reset")), h),
        RowId::Favorites => (
            fit_btn(px(170.0, k), G_SAVE, lang::t("Guardar color", "Save color")),
            h,
        ),
        RowId::Taskbar
        | RowId::KeepFloating
        | RowId::StripColumn
        | RowId::Pinned
        | RowId::Minimized
        | RowId::ShowClaude
        | RowId::ShowGemini
        | RowId::Startup
        | RowId::Notify
        | RowId::NotifyPace
        | RowId::AiClaude
        | RowId::AiAntigravity
        | RowId::AiOther
        | RowId::AiAdvice
        | RowId::AiDirect
        | RowId::AiChange
        | RowId::CheckUpdates
        | RowId::Usage
        | RowId::Account
        | RowId::Plan
        | RowId::Gemini
        | RowId::Names => (px(42.0, k), px(24.0, k)),
        RowId::Revoke => (fit_btn(px(130.0, k), G_REVOKE, lang::t("Revocar", "Revoke")), h),
    }
}

fn usage_colors(dark: bool) -> (Color, Color) {
    if dark {
        (Color::rgb(0xD9, 0x77, 0x57), Color::rgb(0x5B, 0x9B, 0xF0))
    } else {
        (Color::rgb(0xB8, 0x56, 0x2F), Color::rgb(0x2A, 0x66, 0xC8))
    }
}

fn usage_summary_text_for(u: &Usage, l: Lang) -> String {
    let total = util::fmt_tokens(u.claude.saturating_add(u.gemini) as f64);
    let tmpl = lang::pick_for(
        l,
        tx(
            "Últimos 7 días: {} tokens nuevos",
            "Last 7 days: {} new tokens",
        ),
    );
    let mut s = lang::format_template(tmpl, &[total]);
    if let Some(c) = u.cost {
        s.push_str(&format!(" · ≈ {}", usage::fmt_cost(c)));
    }
    s
}

/// Formatea caché releída: millones enteros desde 1M (`1638M`), si no `fmt_tokens`.
fn fmt_cache_tokens(n: i64) -> String {
    if n >= 1_000_000 {
        format!("{}M", (n as f64 / 1e6).round() as i64)
    } else {
        util::fmt_tokens(n.max(0) as f64)
    }
}

fn usage_cache_text_for(u: &Usage, l: Lang) -> Option<String> {
    if u.cache_read <= 0 {
        return None;
    }
    let tmpl = lang::pick_for(l, tx("+ {} de caché releída", "+ {} re-read from cache"));
    Some(lang::format_template(tmpl, &[fmt_cache_tokens(u.cache_read)]))
}

fn usage_footnote_text_for(u: &Usage, l: Lang) -> String {
    let mut parts = vec![lang::pick_for(
        l,
        tx(
            "Tokens nuevos: lo que la IA lee por primera vez más lo que responde, igual que «hoy» en el widget. La caché es la conversación que relee en cada paso.",
            "New tokens: what the AI reads for the first time plus what it answers, like \"today\" in the widget. Cache is the conversation it re-reads at every step.",
        ),
    )];
    if u.cost.is_some() {
        parts.push(lang::pick_for(
            l,
            tx(
                "El costo es una estimación con precios de API de diciembre de 2026: con una suscripción no pagas ese monto.",
                "The cost is an estimate at December 2026 API prices: with a subscription you do not pay that amount.",
            ),
        ));
    }
    if u.unpriced {
        parts.push(lang::pick_for(
            l,
            tx(
                "Algunos modelos no tienen precio conocido y no suman.",
                "Some models have no known price and are not counted.",
            ),
        ));
    }
    parts.join(" ")
}

fn measure_usage_legend(mc: &Canvas<'_>, fonts: &Fonts, k: f32) -> f32 {
    let sq = px(9.0, k);
    let sq_gap = px(5.0, k);
    let item_gap = px(14.0, k);
    let cw = mc.measure("Claude", &fonts.small).0;
    let gw = mc.measure("Gemini", &fonts.small).0;
    sq + sq_gap + cw + item_gap + sq + sq_gap + gw
}

fn usage_item_value(it: &usage::Item) -> String {
    let tot = util::fmt_tokens(it.claude.saturating_add(it.gemini) as f64);
    match it.cost {
        Some(c) => format!("{} · {}", tot, usage::fmt_cost(c)),
        None => tot,
    }
}

fn footer_error_texts(footer: &Footer, ui_lang: Lang) -> (&'static str, &'static str) {
    let msg = match footer {
        Footer::Offline => lang::pick_for(ui_lang, TXT_OFFLINE),
        _ => lang::pick_for(ui_lang, TXT_FAILED),
    };
    (msg, lang::pick_for(ui_lang, TXT_RETRY))
}

fn footer_new_version_text(ver: &str, ui_lang: Lang) -> String {
    lang::format_template(lang::pick_for(ui_lang, TXT_NEW_VER), &[ver.to_string()])
}

fn footer_downloading_texts(ver: &str, pct: u8, ui_lang: Lang) -> (String, String) {
    let left = lang::format_template(lang::pick_for(ui_lang, TXT_DOWNLOADING), &[ver.to_string()]);
    let right = lang::format_template(lang::pick_for(ui_lang, TXT_PCT), &[pct.to_string()]);
    (left, right)
}

#[allow(clippy::too_many_arguments)]
fn compute_layout(
    measure_canvas: &Canvas<'_>,
    fonts: &Fonts,
    scale: f32,
    client_w: f32,
    client_h: f32,
    page: usize,
    query: &str,
    settings: &Settings,
    usage: Option<&Usage>,
    scroll_y: f32,
    footer: &Footer,
) -> Layout {
    compute_layout_in(
        measure_canvas,
        fonts,
        scale,
        client_w,
        client_h,
        page,
        query,
        settings,
        usage,
        scroll_y,
        footer,
        lang::current(),
    )
}

#[allow(clippy::too_many_arguments)]
fn compute_layout_in(
    measure_canvas: &Canvas<'_>,
    fonts: &Fonts,
    scale: f32,
    client_w: f32,
    client_h: f32,
    page: usize,
    query: &str,
    settings: &Settings,
    usage: Option<&Usage>,
    scroll_y: f32,
    footer: &Footer,
    ui_lang: Lang,
) -> Layout {
    let k = scale;
    let side_w = px(SIDE_W, k);
    let mut lo = Layout {
        client_w,
        client_h,
        side_w,
        ..Layout::default()
    };

    // --- Barra lateral ---
    let item_w = side_w - px(32.0, k);
    let search_box = Rect::new(px(16.0, k), px(16.0, k), item_w, px(36.0, k));
    let sample = gfx::line_sample(ui_lang);
    let edit_h = (measure_canvas.measure(sample, &fonts.body).1 + 2.0)
        .min(search_box.h - px(8.0, k));
    let search_edit = Rect::new(
        search_box.x + px(36.0, k),
        search_box.y + ((search_box.h - edit_h) / 2.0).round(),
        search_box.w - px(46.0, k),
        edit_h,
    );
    lo.search_box = search_box;
    lo.search_edit = search_edit;
    lo.hits.push((search_box, HitTarget::SearchBox));
    lo.tab_order.push((FocusId::Search, None));

    let row_h = px(34.0, k);
    let row_pitch = px(36.0, k);
    let mut sy = px(76.0, k);
    let mut last_group: Option<usize> = None;
    for (i, &(_, _, grp)) in NAV_ITEMS.iter().enumerate() {
        if last_group != Some(grp) {
            if i > 0 {
                sy += px(24.0, k) - (row_pitch - row_h);
            }
            last_group = Some(grp);
            let grp_label = lang::pick_for(ui_lang, NAV_GROUPS[grp]);
            let gh = measure_canvas.measure(grp_label, &fonts.small).1;
            lo.nav_groups.push((
                grp_label,
                Rect::new(px(20.0, k), sy, item_w - px(8.0, k), gh),
            ));
            sy += gh + px(8.0, k);
        }
        let r = Rect::new(px(16.0, k), sy, item_w, row_h);
        lo.nav_rects[i] = r;
        lo.hits.push((r, HitTarget::Nav(i)));
        lo.tab_order.push((FocusId::Nav(i), None));
        sy += row_pitch;
    }

    let close_h = px(36.0, k);
    let close_btn = Rect::new(
        px(16.0, k),
        client_h - px(16.0, k) - close_h,
        item_w,
        close_h,
    );
    let text_x = px(20.0, k);
    let text_w = item_w - px(8.0, k);
    let small_h = measure_canvas.measure(sample, &fonts.small).1;
    let brand_h = measure_canvas.measure(APP_VERSION_LABEL, &fonts.small).1;
    let footer_row_h = px(22.0, k).max(small_h + px(4.0, k));
    let gap_close = px(8.0, k);
    let gap_brand = px(4.0, k);
    let nav_limit = lo.nav_rects[NAV_ITEMS.len() - 1].bottom() + px(4.0, k);

    let mut fl = FooterLayout::default();
    let normal_top = match footer {
        Footer::Idle | Footer::Checking | Footer::UpToDate | Footer::Installing(_) => {
            let rr = Rect::new(text_x, close_btn.y - gap_close - footer_row_h, text_w, footer_row_h);
            let br = Rect::new(text_x, rr.y - gap_brand - brand_h, text_w, brand_h);
            fl.row_rect = Some(rr);
            fl.brand_rect = Some(br);
            br.y
        }
        Footer::Offline | Footer::Failed => {
            let (msg, retry) = footer_error_texts(footer, ui_lang);
            let msg_w = measure_canvas.measure(msg, &fonts.small).0;
            let retry_w = measure_canvas.measure(retry, &fonts.small).0;
            let two_lines = msg_w + px(5.0, k) + retry_w > text_w;
            let h = if two_lines {
                small_h * 2.0 + px(4.0, k)
            } else {
                footer_row_h
            };
            let rr = Rect::new(text_x, close_btn.y - gap_close - h, text_w, h);
            let br = Rect::new(text_x, rr.y - gap_brand - brand_h, text_w, brand_h);
            fl.row_rect = Some(rr);
            fl.row_two_lines = two_lines;
            fl.brand_rect = Some(br);
            br.y
        }
        Footer::Available(_) => {
            let btn_h = px(36.0, k);
            let ub = Rect::new(px(16.0, k), close_btn.y - gap_close - btn_h, item_w, btn_h);
            let lr = Rect::new(text_x, ub.y - px(6.0, k) - footer_row_h, text_w, footer_row_h);
            let br = Rect::new(text_x, lr.y - gap_brand - brand_h, text_w, brand_h);
            fl.update_btn = Some(ub);
            fl.link_rect = Some(lr);
            fl.brand_rect = Some(br);
            br.y
        }
        Footer::Downloading(_, _) => {
            let bar_h = px(6.0, k);
            let bar = Rect::new(text_x, close_btn.y - px(12.0, k) - bar_h, text_w, bar_h);
            let rr = Rect::new(text_x, bar.y - px(6.0, k) - footer_row_h, text_w, footer_row_h);
            let br = Rect::new(text_x, rr.y - gap_brand - brand_h, text_w, brand_h);
            fl.progress_bar = Some(bar);
            fl.row_rect = Some(rr);
            fl.brand_rect = Some(br);
            br.y
        }
    };

    if normal_top < nav_limit {
        // Ventana baja: pie compacto de una sola fila en el lugar de la marca, sin marca, botón ni barra.
        let avail_h = (close_btn.y - nav_limit - px(4.0, k)).max(small_h);
        let ch = footer_row_h.min(avail_h);
        let cy = (close_btn.y - gap_close - ch).max(nav_limit);
        fl = FooterLayout {
            compact: true,
            brand_rect: None,
            link_rect: None,
            row_rect: Some(Rect::new(text_x, cy, text_w, ch)),
            row_two_lines: false,
            update_btn: None,
            progress_bar: None,
        };
    }

    if let Some(lr) = fl.link_rect {
        lo.hits.push((lr, HitTarget::NewVersion));
    }
    if let Some(ub) = fl.update_btn {
        lo.hits.push((ub, HitTarget::UpdateBtn));
    } else if let Some(rr) = fl.row_rect {
        match footer {
            Footer::Idle | Footer::UpToDate | Footer::Offline | Footer::Failed => {
                lo.hits.push((rr, HitTarget::CheckNow));
            }
            Footer::Available(_) => {
                lo.hits.push((rr, HitTarget::UpdateBtn));
            }
            Footer::Checking | Footer::Downloading(..) | Footer::Installing(_) => {}
        }
    }
    lo.footer = fl;
    lo.close_btn = close_btn;
    lo.hits.push((close_btn, HitTarget::Close));

    // --- Contenido principal ---
    let content_x = side_w + px(48.0, k);
    let row_w = (client_w - side_w - px(96.0, k)).max(px(240.0, k));

    // Construimos primero en coordenadas de documento (y >= 0) para medir el alto total y fijar scroll_y.
    enum Proto {
        Text(TextKind, String, f32, f32),
        Row {
            id: RowId,
            h: f32,
            ctrl_w: f32,
            ctrl_h: f32,
            text_w: f32,
            top_pad: f32,
            title_h: f32,
        },
        ColorEditor {
            h: f32,
        },
        SwatchStrip {
            h: f32,
            per_row: usize,
            cell: f32,
            gap: f32,
        },
        Usage {
            h: f32,
            legend_inline: bool,
            chart_off: f32,
            chart_h: f32,
            lists_off: Option<f32>,
        },
    }

    let mut protos = Vec::new();
    let push_header = |protos: &mut Vec<Proto>, text: String| {
        let pt = px(4.0, k);
        let pb = px(14.0, k);
        let th = measure_canvas.measure(&text, &fonts.title).1;
        protos.push(Proto::Text(TextKind::Header, text, pt, pt + th + pb));
    };
    let push_group = |protos: &mut Vec<Proto>, text: &'static str| {
        let pt = px(26.0, k);
        let pb = px(2.0, k);
        let th = measure_canvas.measure(text, &fonts.group).1;
        protos.push(Proto::Text(TextKind::Group, text.to_string(), pt, pt + th + pb));
    };
    let push_row = |protos: &mut Vec<Proto>, id: RowId| {
        let spec = row_spec(id);
        let (cw, ch) = row_ctrl_size(id, k, measure_canvas, fonts, settings, row_w);
        let text_w = (row_w - cw - px(40.0, k)).max(px(120.0, k));
        let top_pad = px(16.0, k);
        let title_h = measure_canvas
            .measure_wrapped(lang::pick_for(ui_lang, spec.title), &fonts.row_title, text_w)
            .1;
        let desc_h = measure_canvas
            .measure_wrapped(lang::pick_for(ui_lang, spec.desc), &fonts.desc, text_w)
            .1;
        let h = (top_pad * 2.0 + title_h + px(3.0, k) + desc_h).max(ch + top_pad * 2.0);
        protos.push(Proto::Row {
            id,
            h,
            ctrl_w: cw,
            ctrl_h: ch,
            text_w,
            top_pad,
            title_h,
        });
    };
    let push_editor = |protos: &mut Vec<Proto>| {
        let wheel_size = px(220.0, k);
        protos.push(Proto::ColorEditor {
            h: wheel_size + px(78.0, k),
        });
    };
    let push_favs = |protos: &mut Vec<Proto>| {
        let cell = px(30.0, k);
        let gap = px(10.0, k);
        let per_row = (((row_w + gap) / (cell + gap)).floor() as usize).max(1);
        let rows = ((settings.favorites.len() + per_row - 1) / per_row).max(1);
        let h = rows as f32 * (cell + gap) + px(8.0, k);
        protos.push(Proto::SwatchStrip {
            h,
            per_row,
            cell,
            gap,
        });
    };

    let push_empty = |protos: &mut Vec<Proto>, msg: String| {
        let pt = px(8.0, k);
        let th = measure_canvas.measure_wrapped(&msg, &fonts.body, row_w).1;
        protos.push(Proto::Text(TextKind::Empty, msg, pt, pt + th + px(8.0, k)));
    };
    let push_note = |protos: &mut Vec<Proto>, msg: String| {
        let pt = px(12.0, k);
        let th = measure_canvas.measure_wrapped(&msg, &fonts.desc, row_w).1;
        protos.push(Proto::Text(TextKind::Note, msg, pt, pt + th + px(8.0, k)));
    };

    let q_trimmed = query.trim();
    let q_folded = fold(q_trimmed);
    if !q_folded.is_empty() {
        push_header(&mut protos, lang::t("Resultados", "Results").to_string());
        let mut found = 0usize;
        for spec in &ALL_ROWS {
            if matches!(spec.id, RowId::KeepFloating | RowId::StripColumn) && !settings.taskbar {
                continue;
            }
            if row_matches(spec, &q_folded) {
                found += 1;
                push_row(&mut protos, spec.id);
                if spec.id == RowId::ColorTarget {
                    push_editor(&mut protos);
                } else if spec.id == RowId::Favorites {
                    push_favs(&mut protos);
                }
            }
        }
        if found == 0 {
            let msg = tr!(
                "Sin resultados para «{}»",
                "No results for \"{}\"",
                q_trimmed
            );
            push_empty(&mut protos, msg);
        }
    } else {
        let p = page.min(NAV_ITEMS.len() - 1);
        push_header(&mut protos, lang::pick_for(ui_lang, NAV_ITEMS[p].0).to_string());
        match p {
            PAGE_USAGE => match usage {
                None => {
                    push_empty(
                        &mut protos,
                        lang::pick_for(ui_lang, tx("Cargando…", "Loading…")).to_string(),
                    );
                }
                Some(u) if u.claude.saturating_add(u.gemini).saturating_add(u.cache_read) == 0 => {
                    push_empty(
                        &mut protos,
                        lang::pick_for(
                            ui_lang,
                            tx(
                                "Sin uso en los últimos 7 días.",
                                "No usage in the last 7 days.",
                            ),
                        )
                        .to_string(),
                    );
                    if !u.names {
                        push_row(&mut protos, RowId::Names);
                    }
                }
                Some(u) => {
                    let sample = gfx::line_sample(ui_lang);
                    let summary_txt = usage_summary_text_for(u, ui_lang);
                    let cache_txt = usage_cache_text_for(u, ui_lang);
                    let cache_gap = px(2.0, k);
                    let cache_h = cache_txt
                        .as_deref()
                        .map(|ct| {
                            cache_gap + measure_canvas.measure_wrapped(ct, &fonts.small, row_w).1
                        })
                        .unwrap_or(0.0);
                    let has_legend = u.claude > 0 && u.gemini > 0;
                    let legend_w = if has_legend {
                        measure_usage_legend(measure_canvas, fonts, k)
                    } else {
                        0.0
                    };
                    let single_w = measure_canvas.measure(&summary_txt, &fonts.row_title).0;
                    let legend_inline =
                        !has_legend || single_w + px(12.0, k) + legend_w <= row_w;
                    let summary_h = if legend_inline {
                        measure_canvas
                            .measure(&summary_txt, &fonts.row_title)
                            .1
                            .max(px(18.0, k))
                            + cache_h
                    } else {
                        measure_canvas
                            .measure_wrapped(&summary_txt, &fonts.row_title, row_w)
                            .1
                            + cache_h
                            + px(6.0, k)
                            + measure_canvas.measure(sample, &fonts.small).1
                    };
                    let chart_off = summary_h + px(12.0, k);
                    let chart_h = px(170.0, k);
                    let list_rows = if u.names {
                        u.projects.len().max(u.models.len())
                    } else {
                        0
                    };
                    let (lists_off, h) = if list_rows > 0 {
                        let sec_h =
                            measure_canvas.measure(sample, &fonts.row_title).1 + px(10.0, k);
                        let item_txt_h = measure_canvas.measure(sample, &fonts.desc).1;
                        let track_h = px(4.0, k).max(2.0);
                        let pitch = item_txt_h + px(4.0, k) + track_h + px(10.0, k);
                        let lists_h = sec_h + list_rows as f32 * pitch - px(6.0, k);
                        let loff = chart_off + chart_h + px(18.0, k);
                        (Some(loff), loff + lists_h)
                    } else {
                        (None, chart_off + chart_h + px(8.0, k))
                    };
                    protos.push(Proto::Usage {
                        h,
                        legend_inline,
                        chart_off,
                        chart_h,
                        lists_off,
                    });
                    if !u.names {
                        push_row(&mut protos, RowId::Names);
                    }
                    push_note(&mut protos, usage_footnote_text_for(u, ui_lang));
                }
            },
            PAGE_APPEARANCE => {
                push_row(&mut protos, RowId::Style);
                push_row(&mut protos, RowId::Theme);
                push_row(&mut protos, RowId::Font);
                push_row(&mut protos, RowId::Opacity);
                push_row(&mut protos, RowId::Mode);
                push_row(&mut protos, RowId::Language);
                push_row(&mut protos, RowId::ResetLook);
            }
            PAGE_COLORS => {
                push_row(&mut protos, RowId::ColorTarget);
                push_editor(&mut protos);
                push_row(&mut protos, RowId::Favorites);
                push_favs(&mut protos);
            }
            PAGE_WINDOW => {
                push_row(&mut protos, RowId::Taskbar);
                if settings.taskbar {
                    push_row(&mut protos, RowId::KeepFloating);
                    push_row(&mut protos, RowId::StripColumn);
                }
                push_row(&mut protos, RowId::Pinned);
                push_row(&mut protos, RowId::Minimized);
                push_group(&mut protos, lang::t("IA visibles", "Visible AIs"));
                push_row(&mut protos, RowId::ShowClaude);
                push_row(&mut protos, RowId::ShowGemini);
                push_group(&mut protos, lang::t("Inicio", "Startup"));
                push_row(&mut protos, RowId::Startup);
            }
            PAGE_ALERTS => {
                push_row(&mut protos, RowId::Notify);
                push_row(&mut protos, RowId::NotifyFirst);
                push_row(&mut protos, RowId::NotifySecond);
                push_row(&mut protos, RowId::NotifyPace);
                push_group(&mut protos, lang::t("Versiones", "Versions"));
                push_row(&mut protos, RowId::CheckUpdates);
            }
            PAGE_HOTKEYS => {
                for i in 0..hotkeys::COUNT {
                    push_row(&mut protos, RowId::Hotkey(i));
                }
            }
            PAGE_INTEGRATIONS => {
                push_group(&mut protos, lang::t("Avisar a las IA", "Tell your AIs"));
                push_row(&mut protos, RowId::AiClaude);
                push_row(&mut protos, RowId::AiAntigravity);
                push_row(&mut protos, RowId::AiOther);
                push_row(&mut protos, RowId::AiAdvice);
                push_row(&mut protos, RowId::AiDirect);
                push_row(&mut protos, RowId::AiChange);
            }
            _ => {
                push_row(&mut protos, RowId::Usage);
                push_row(&mut protos, RowId::Account);
                push_row(&mut protos, RowId::Plan);
                push_row(&mut protos, RowId::Gemini);
                push_row(&mut protos, RowId::Names);
                push_group(&mut protos, lang::t("Zona de riesgo", "Danger zone"));
                push_row(&mut protos, RowId::Revoke);
            }
        }
    }

    let mut total_h = px(28.0, k);
    for p in &protos {
        total_h += match p {
            Proto::Text(_, _, _, h)
            | Proto::Row { h, .. }
            | Proto::ColorEditor { h }
            | Proto::SwatchStrip { h, .. }
            | Proto::Usage { h, .. } => *h,
        };
    }
    total_h += px(24.0, k);

    lo.content_h = total_h;
    lo.max_scroll = (total_h - client_h).max(0.0);
    let scroll = scroll_y.clamp(0.0, lo.max_scroll);

    // Segunda pasada: proyecta cada bloque a coordenadas cliente aplicando el scroll.
    let mut y = px(28.0, k) - scroll;
    let content_clip = Rect::new(side_w, 0.0, client_w - side_w, client_h);

    for p in protos {
        match p {
            Proto::Text(kind, text, pad_top, h) => {
                lo.blocks.push(Block::Text {
                    kind,
                    text,
                    rect: Rect::new(content_x, y, row_w, h),
                    pad_top,
                });
                y += h;
            }
            Proto::Row {
                id,
                h,
                ctrl_w,
                ctrl_h,
                text_w,
                top_pad,
                title_h,
            } => {
                let rect = Rect::new(content_x, y, row_w, h);
                let ctrl_rect = Rect::new(
                    content_x + row_w - ctrl_w,
                    y + ((h - ctrl_h) / 2.0).round(),
                    ctrl_w,
                    ctrl_h,
                );
                let doc_rect = Rect::new(content_x, y + scroll, row_w, h);
                if id != RowId::Usage {
                    lo.tab_order.push((FocusId::Row(id), Some(doc_rect)));
                }
                if intersects_y(ctrl_rect, content_clip) {
                    if let Some(n) = seg_count(id) {
                        let seg_w = (ctrl_rect.w - px(6.0, k)) / n as f32;
                        for i in 0..n {
                            let sr = Rect::new(
                                ctrl_rect.x + px(3.0, k) + i as f32 * seg_w,
                                ctrl_rect.y + px(3.0, k),
                                seg_w,
                                ctrl_rect.h - px(6.0, k),
                            );
                            lo.hits.push((sr, HitTarget::Seg(id, i)));
                        }
                    } else {
                        match id {
                            RowId::Theme | RowId::Language => {
                                lo.hits.push((ctrl_rect, HitTarget::DropBtn(id)));
                            }
                            RowId::Font => lo.hits.push((ctrl_rect, HitTarget::FontBtn)),
                            RowId::Opacity | RowId::NotifyFirst | RowId::NotifySecond => {
                                let slider = Rect::new(
                                    ctrl_rect.x,
                                    ctrl_rect.y,
                                    px(180.0, k),
                                    ctrl_rect.h,
                                );
                                lo.sliders.push((id, slider));
                                lo.hits.push((slider, HitTarget::Slider(id)));
                            }
                            RowId::ResetLook => lo.hits.push((ctrl_rect, HitTarget::ResetBtn)),
                            RowId::Favorites => lo.hits.push((ctrl_rect, HitTarget::SaveFavBtn)),
                            RowId::Taskbar
                            | RowId::KeepFloating
                            | RowId::StripColumn
                            | RowId::Pinned
                            | RowId::Minimized
                            | RowId::ShowClaude
                            | RowId::ShowGemini
                            | RowId::Startup
                            | RowId::Notify
                            | RowId::NotifyPace
                            | RowId::AiClaude
                            | RowId::AiAntigravity
                            | RowId::AiOther
                            | RowId::AiAdvice
                            | RowId::AiDirect
                            | RowId::AiChange
                            | RowId::CheckUpdates
                            | RowId::Account
                            | RowId::Plan
                            | RowId::Gemini
                            | RowId::Names => lo.hits.push((ctrl_rect, HitTarget::Toggle(id))),
                            RowId::Usage => {}
                            RowId::Hotkey(i) => {
                                if settings.hotkeys[i].is_some() {
                                    lo.hits.push((
                                        hotkey_clear_rect(ctrl_rect, k),
                                        HitTarget::HotkeyClear(i),
                                    ));
                                }
                                lo.hits.push((ctrl_rect, HitTarget::HotkeyBox(i)));
                            }
                            RowId::Revoke => lo.hits.push((ctrl_rect, HitTarget::RevokeBtn)),
                            RowId::Style | RowId::Mode | RowId::ColorTarget => {}
                        }
                    }
                }
                lo.blocks.push(Block::Row {
                    id,
                    rect,
                    ctrl_rect,
                    text_w,
                    top_pad,
                    title_h,
                });
                y += h;
            }
            Proto::ColorEditor { h } => {
                let rect = Rect::new(content_x, y, row_w, h);
                let size = px(220.0, k);
                let margin = px(10.0, k);
                let wheel = Rect::new(
                    content_x,
                    y + px(6.0, k),
                    size + 2.0 * margin,
                    size + 2.0 * margin,
                );
                let bright = Rect::new(
                    content_x + size + px(40.0, k),
                    y + px(16.0, k),
                    px(24.0, k),
                    size,
                );
                let preview = Rect::new(
                    content_x + px(302.0, k),
                    bright.y,
                    (row_w - px(302.0, k)).max(0.0),
                    bright.h,
                );
                let hex_box = Rect::new(
                    content_x + px(40.0, k),
                    y + size + px(30.0, k),
                    px(120.0, k),
                    px(36.0, k),
                );
                let hex_edit_h =
                    (measure_canvas.measure("#00", &fonts.mono).1 + 2.0).min(hex_box.h - px(8.0, k));
                let hex_edit = Rect::new(
                    hex_box.x + px(12.0, k),
                    hex_box.y + ((hex_box.h - hex_edit_h) / 2.0).round(),
                    px(96.0, k),
                    hex_edit_h,
                );
                let hex_label = Rect::new(content_x, hex_box.y, px(36.0, k), hex_box.h);
                let rgb_label = Rect::new(
                    content_x + px(184.0, k),
                    hex_box.y,
                    px(34.0, k),
                    hex_box.h,
                );
                let rgb_val = Rect::new(
                    content_x + px(222.0, k),
                    hex_box.y,
                    row_w - px(222.0, k),
                    hex_box.h,
                );

                lo.wheel_rect = Some(wheel);
                lo.bright_rect = Some(bright);
                lo.hex_edit = Some(hex_edit);
                let hex_doc = Rect::new(hex_box.x, hex_box.y + scroll, hex_box.w, hex_box.h);
                lo.tab_order.push((FocusId::Hex, Some(hex_doc)));

                if intersects_y(wheel, content_clip) {
                    lo.hits.push((wheel, HitTarget::Wheel));
                }
                if intersects_y(bright, content_clip) {
                    lo.hits.push((bright, HitTarget::Bright));
                }
                if intersects_y(hex_box, content_clip) {
                    lo.hits.push((hex_box, HitTarget::HexBox));
                }
                lo.blocks.push(Block::ColorEditor {
                    rect,
                    wheel,
                    bright,
                    preview,
                    hex_label,
                    hex_box,
                    rgb_label,
                    rgb_val,
                });
                y += h;
            }
            Proto::SwatchStrip {
                h,
                per_row,
                cell,
                gap,
            } => {
                let rect = Rect::new(content_x, y, row_w, h);
                let mut cells = Vec::with_capacity(settings.favorites.len());
                for (i, hexv) in settings.favorites.iter().enumerate() {
                    let col = (i % per_row) as f32;
                    let row = (i / per_row) as f32;
                    let cr = Rect::new(
                        content_x + col * (cell + gap),
                        y + px(4.0, k) + row * (cell + gap),
                        cell,
                        cell,
                    );
                    if intersects_y(cr, content_clip) {
                        lo.hits.push((cr, HitTarget::FavCell(i)));
                    }
                    cells.push((cr, hexv.clone()));
                }
                lo.fav_cells = cells.clone();
                lo.blocks.push(Block::SwatchStrip { rect, cells });
                y += h;
            }
            Proto::Usage {
                h,
                legend_inline,
                chart_off,
                chart_h,
                lists_off,
            } => {
                lo.blocks.push(Block::Usage {
                    rect: Rect::new(content_x, y, row_w, h),
                    legend_inline,
                    chart_y: y + chart_off,
                    chart_h,
                    lists_y: lists_off.map(|o| y + o),
                });
                y += h;
            }
        }
    }

    if lo.footer.link_rect.is_some() {
        lo.tab_order.push((FocusId::NewVersion, None));
    }
    if lo.footer.update_btn.is_some() {
        lo.tab_order.push((FocusId::UpdateBtn, None));
    } else if lo.footer.row_rect.is_some() {
        match footer {
            Footer::Idle
            | Footer::Checking
            | Footer::UpToDate
            | Footer::Offline
            | Footer::Failed => {
                lo.tab_order.push((FocusId::CheckNow, None));
            }
            Footer::Available(_) => {
                lo.tab_order.push((FocusId::UpdateBtn, None));
            }
            Footer::Downloading(..) | Footer::Installing(_) => {}
        }
    }
    // Cerrar va al final del orden de tabulación.
    lo.tab_order.push((FocusId::Close, None));

    // Barra de desplazamiento fina a la derecha si el contenido supera la ventana.
    if lo.max_scroll > 0.0 {
        let track_w = px(6.0, k);
        let pad_v = px(8.0, k);
        let track = Rect::new(
            client_w - track_w - px(4.0, k),
            pad_v,
            track_w,
            (client_h - 2.0 * pad_v).max(px(24.0, k)),
        );
        let ratio = (client_h / lo.content_h).clamp(0.08, 1.0);
        let thumb_h = (track.h * ratio).max(px(28.0, k)).min(track.h);
        let avail = (track.h - thumb_h).max(0.0);
        let frac = (scroll / lo.max_scroll).clamp(0.0, 1.0);
        let thumb = Rect::new(track.x, track.y + avail * frac, track.w, thumb_h);
        // Zona de impacto algo más ancha que el dibujo para facilitar el arrastre.
        let hit_thumb = Rect::new(thumb.x - px(4.0, k), thumb.y, thumb.w + px(8.0, k), thumb.h);
        let hit_track = Rect::new(track.x - px(4.0, k), track.y, track.w + px(8.0, k), track.h);
        lo.hits.push((hit_thumb, HitTarget::ScrollThumb));
        lo.hits.push((hit_track, HitTarget::ScrollTrack));
        lo.scroll_track = Some(track);
        lo.scroll_thumb = Some(thumb);
    }

    lo
}

fn intersects_y(r: Rect, clip: Rect) -> bool {
    r.bottom() > clip.y && r.y < clip.bottom()
}

fn hotkey_clear_rect(ctrl_rect: Rect, k: f32) -> Rect {
    let w = px(36.0, k);
    Rect::new(ctrl_rect.right() - w, ctrl_rect.y, w, ctrl_rect.h)
}

// --- Rueda de color cacheada ---

fn build_wheel_bitmap(diameter: i32) -> Bitmap {
    let n = diameter.max(2);
    let mut bmp = Bitmap::new(n, n);
    let r = n as f64 / 2.0;
    let px_buf = bmp.pixels_mut();
    for y in 0..n {
        for x in 0..n {
            let dx = x as f64 + 0.5 - r;
            let dy = y as f64 + 0.5 - r;
            let dist = (dx * dx + dy * dy).sqrt();
            let alpha = (r - dist).clamp(0.0, 1.0);
            if alpha <= 0.0 {
                continue;
            }
            let hue = ((-dy).atan2(dx).to_degrees() + 360.0).rem_euclid(360.0);
            let sat = (dist / r).min(1.0);
            let c = gfx::from_hsv(hue, sat, 1.0).with_alpha((alpha * 255.0) as u8);
            px_buf[(y * n + x) as usize] = c.to_premul();
        }
    }
    bmp
}

// --- Dibujo completo de la ventana ---

struct PaintArgs<'a> {
    layout: &'a Layout,
    fonts: &'a Fonts,
    palette: Palette,
    scale: f32,
    page: usize,
    query: &'a str,
    settings: &'a Settings,
    consent: &'a Consent,
    usage: Option<&'a Usage>,
    startup: bool,
    ai_claude: bool,
    ai_antigravity: bool,
    edit_key_idx: usize,
    hsv: (f64, f64, f64),
    wheel_bmp: &'a Bitmap,
    hover: Option<HitTarget>,
    pressed: Option<HitTarget>,
    focus: Option<FocusId>,
    show_focus_ring: bool,
    draw_edit_text: bool,
    capture: Option<usize>,
    capture_msg: Option<&'a str>,
    footer: &'a Footer,
}

fn lerp_rect(a: Rect, b: Rect, t: f32) -> Rect {
    Rect::new(
        a.x + (b.x - a.x) * t,
        a.y + (b.y - a.y) * t,
        a.w + (b.w - a.w) * t,
        a.h + (b.h - a.h) * t,
    )
}

fn anim_hover(an: &mut Anims<AnimKey>, a: &PaintArgs<'_>, target: HitTarget) -> f32 {
    an.value(
        AnimKey::Hover(target),
        if a.hover == Some(target) { 1.0 } else { 0.0 },
        FAST_MS,
    )
}

fn anim_press(an: &mut Anims<AnimKey>, a: &PaintArgs<'_>, target: HitTarget) -> f32 {
    an.value(
        AnimKey::Press(target),
        if a.pressed == Some(target) { 1.0 } else { 0.0 },
        FAST_MS,
    )
}

fn paint_all(c: &mut Canvas<'_>, a: &PaintArgs<'_>, an: &mut Anims<AnimKey>) {
    let k = a.scale;
    let lo = a.layout;
    let f = a.fonts;
    let p = a.palette;

    c.clear(p.bg);

    // --- Barra lateral ---
    c.fill_rect(Rect::new(0.0, 0.0, lo.side_w, lo.client_h), p.side);

    // Caja de búsqueda
    let search_focused = a.focus == Some(FocusId::Search);
    let sb = lo.search_box;
    c.fill_round(
        Rect::new(sb.x + 0.5, sb.y + 0.5, sb.w - 1.0, sb.h - 1.0),
        px(8.0, k),
        p.ctrl,
        Some(if search_focused { p.accent } else { p.line }),
    );
    if search_focused {
        draw_focus_ring(c, sb, px(8.0, k), p.accent);
    }
    let gy = px(GLYPH_Y_OFF, k);
    c.text(
        G_SEARCH,
        &f.glyph,
        p.muted,
        Rect::new(sb.x + px(10.0, k), sb.y + gy, px(20.0, k), sb.h),
        Align::Near,
        Align::Center,
    );
    if a.draw_edit_text {
        let (txt, col) = if a.query.is_empty() {
            (lang::t("Buscar", "Search"), p.muted)
        } else {
            (a.query, p.text)
        };
        let shown = fit_ellipsis(c, txt, &f.body, lo.search_edit.w);
        c.text(
            &shown,
            &f.body,
            col,
            Rect::new(lo.search_edit.x, sb.y, lo.search_edit.w, sb.h),
            Align::Near,
            Align::Center,
        );
    }

    // Grupos e ítems de navegación
    for &(label, rect) in &lo.nav_groups {
        let shown = fit_ellipsis(c, label, &f.small, rect.w);
        c.text(&shown, &f.small, p.muted, rect, Align::Near, Align::Near);
    }
    let searching = !a.query.trim().is_empty();
    let max_nav = lo.nav_rects.len().saturating_sub(1);
    let nav_pos = if !searching {
        Some(an.value(AnimKey::Nav, a.page.min(max_nav) as f32, MOVE_MS))
    } else {
        None
    };
    let mut nav_active = [0.0f32; NAV_ITEMS.len()];
    for (i, slot) in nav_active.iter_mut().enumerate() {
        let active_t = nav_pos.map_or(0.0, |pos| (1.0 - (pos - i as f32).abs()).max(0.0));
        *slot = active_t;
        let hover_t = anim_hover(an, a, HitTarget::Nav(i));
        let alpha = (hover_t * (1.0 - active_t) * 255.0).round().clamp(0.0, 255.0) as u8;
        if alpha > 0 {
            c.fill_round(
                lo.nav_rects[i],
                px(8.0, k),
                p.nav_hover.with_alpha(alpha),
                None,
            );
        }
    }
    if let Some(pos) = nav_pos {
        let clamped = pos.clamp(0.0, max_nav as f32);
        let i0 = (clamped.floor() as usize).min(max_nav);
        let i1 = (clamped.ceil() as usize).min(max_nav);
        let pill = lerp_rect(lo.nav_rects[i0], lo.nav_rects[i1], clamped - i0 as f32);
        c.fill_round(pill, px(8.0, k), p.hover, None);
    }
    for (i, &(label, glyph, _)) in NAV_ITEMS.iter().enumerate() {
        let r = lo.nav_rects[i];
        let active_t = nav_active[i];
        c.text(
            glyph,
            &f.glyph,
            Color::mix(p.muted, p.text, active_t),
            Rect::new(r.x + px(12.0, k), r.y + gy, px(24.0, k), r.h),
            Align::Near,
            Align::Center,
        );
        let nav_avail = (r.w - px(48.0, k)).max(px(16.0, k));
        let nav_txt = fit_ellipsis(c, lang::pick(label), &f.body, nav_avail);
        c.text(
            &nav_txt,
            &f.body,
            Color::mix(p.nav_idle, p.text, active_t),
            Rect::new(r.x + px(44.0, k), r.y, nav_avail, r.h),
            Align::Near,
            Align::Center,
        );
        if a.show_focus_ring && a.focus == Some(FocusId::Nav(i)) {
            draw_focus_ring(c, r, px(8.0, k), p.accent);
        }
    }

    // Pie de barra lateral
    paint_sidebar_footer(c, a, an);
    let close_hover = anim_hover(an, a, HitTarget::Close);
    let close_press = anim_press(an, a, HitTarget::Close);
    draw_button(
        c,
        lo.close_btn,
        lang::t("Cerrar", "Close"),
        None,
        &f.body,
        &f.glyph,
        p,
        k,
        false,
        false,
        close_hover,
        close_press,
        a.show_focus_ring && a.focus == Some(FocusId::Close),
    );

    // --- Contenido principal (recortado a la zona de contenido) ---
    let content_clip = Rect::new(lo.side_w, 0.0, lo.client_w - lo.side_w, lo.client_h);
    c.clip(content_clip);

    let edit_key = COLOR_KEYS[a.edit_key_idx.min(2)];
    let cur_hex = a
        .settings
        .colors
        .get(edit_key)
        .map(String::as_str)
        .unwrap_or("#000000");
    let cur_col = color_or(a.settings, edit_key);

    for block in &lo.blocks {
        match block {
            Block::Text {
                kind,
                text,
                rect,
                pad_top,
            } => {
                if intersects_y(*rect, content_clip) {
                    let r = Rect::new(rect.x, rect.y + *pad_top, rect.w, rect.h - *pad_top);
                    match kind {
                        TextKind::Header => c.text(text, &f.title, p.text, r, Align::Near, Align::Near),
                        TextKind::Group => c.text(text, &f.group, p.text, r, Align::Near, Align::Near),
                        TextKind::Empty => {
                            c.text_wrapped(text, &f.body, p.muted, r, Align::Near, Align::Near)
                        }
                        TextKind::Note => {
                            c.text_wrapped(text, &f.desc, p.muted, r, Align::Near, Align::Near)
                        }
                    }
                }
            }
            Block::Row {
                id,
                rect,
                ctrl_rect,
                text_w,
                top_pad,
                title_h,
            } => {
                if !intersects_y(*rect, content_clip) {
                    continue;
                }
                let spec = row_spec(*id);
                c.text_wrapped(
                    lang::pick(spec.title),
                    &f.row_title,
                    p.text,
                    Rect::new(rect.x, rect.y + *top_pad, *text_w, *title_h + 2.0),
                    Align::Near,
                    Align::Near,
                );
                let desc_y = rect.y + *top_pad + *title_h + px(3.0, k);
                let (desc_text, desc_col) = match *id {
                    RowId::Hotkey(i) if a.capture == Some(i) => match a.capture_msg {
                        Some(msg) => (msg, p.error),
                        None => (
                            lang::t(
                                "Esc cancela. Supr quita el atajo.",
                                "Esc cancels. Delete clears the shortcut.",
                            ),
                            p.muted,
                        ),
                    },
                    RowId::Hotkey(i)
                        if a.settings.hotkeys[i].is_some() && hotkeys::failed(i) =>
                    {
                        (
                            lang::t(
                                "No funciona: la usa otro programa.",
                                "Not working: already used by another app.",
                            ),
                            p.error,
                        )
                    }
                    _ => (lang::pick(spec.desc), p.muted),
                };
                c.text_wrapped(
                    desc_text,
                    &f.desc,
                    desc_col,
                    Rect::new(rect.x, desc_y, *text_w, (rect.bottom() - desc_y).max(0.0)),
                    Align::Near,
                    Align::Near,
                );
                if spec.line {
                    c.line(
                        rect.x,
                        rect.bottom() - 1.0,
                        rect.right(),
                        rect.bottom() - 1.0,
                        p.line,
                        1.0,
                    );
                }

                let focused = a.show_focus_ring && a.focus == Some(FocusId::Row(*id));
                match *id {
                    RowId::Style | RowId::Mode | RowId::ColorTarget => {
                        let (sel, labels_buf, dots_buf);
                        let (labels, dots): (&[&str], Option<&[Color]>) = match *id {
                            RowId::Style => {
                                sel = style_idx(&a.settings.style);
                                labels_buf = [
                                    lang::t("Moderno", "Modern"),
                                    lang::t("Clásico", "Classic"),
                                    "",
                                ];
                                (&labels_buf[..2], None)
                            }
                            RowId::Mode => {
                                sel = mode_idx(&a.settings.mode);
                                labels_buf = [
                                    lang::t("Automático", "Automatic"),
                                    lang::t("Claro", "Light"),
                                    lang::t("Oscuro", "Dark"),
                                ];
                                (&labels_buf[..3], None)
                            }
                            _ => {
                                sel = a.edit_key_idx.min(2);
                                labels_buf = [
                                    lang::t("Texto", "Text"),
                                    lang::t("Fondo", "Background"),
                                    lang::t("Barras", "Bars"),
                                ];
                                dots_buf = [
                                    color_or(a.settings, "fg"),
                                    color_or(a.settings, "bg"),
                                    color_or(a.settings, "bar"),
                                ];
                                (&labels_buf[..3], Some(&dots_buf[..]))
                            }
                        };
                        let pos = an.value(AnimKey::Seg(*id), sel as f32, MOVE_MS);
                        let mut hovers = [0.0f32; 3];
                        for (i, slot) in hovers.iter_mut().take(labels.len()).enumerate() {
                            *slot = anim_hover(an, a, HitTarget::Seg(*id, i));
                        }
                        draw_segmented(
                            c,
                            *ctrl_rect,
                            labels,
                            dots,
                            pos,
                            &hovers[..labels.len()],
                            &f.body,
                            p,
                            k,
                            focused,
                        );
                    }
                    RowId::Theme | RowId::Language => {
                        let label = dropdown_label(*id, a.settings);
                        let hover_t = anim_hover(an, a, HitTarget::DropBtn(*id));
                        let press_t = 0.0; // abre el menú al presionar
                        draw_button(
                            c,
                            *ctrl_rect,
                            label,
                            Some(G_CHEVRON),
                            &f.body,
                            &f.glyph,
                            p,
                            k,
                            true,
                            false,
                            hover_t,
                            press_t,
                            focused,
                        );
                    }
                    RowId::Font => {
                        let label = format!("{} · {} pt", a.settings.font, a.settings.font_size);
                        let hover_t = anim_hover(an, a, HitTarget::FontBtn);
                        let press_t = 0.0; // abre el diálogo al presionar
                        draw_button(
                            c,
                            *ctrl_rect,
                            &label,
                            Some(G_FONT),
                            &f.font_btn,
                            &f.glyph,
                            p,
                            k,
                            true,
                            false,
                            hover_t,
                            press_t,
                            focused,
                        );
                    }
                    RowId::Opacity | RowId::NotifyFirst | RowId::NotifySecond => {
                        let step = slider_step(*id, a.settings);
                        let anim_step = an.value(AnimKey::Slider(*id), step as f32, FAST_MS);
                        let slider_r =
                            Rect::new(ctrl_rect.x, ctrl_rect.y, px(180.0, k), ctrl_rect.h);
                        draw_slider(c, slider_r, anim_step, slider_max(*id), p, k, focused);
                        let pct = slider_label(*id, step);
                        c.text(
                            &pct,
                            &f.body,
                            p.text,
                            Rect::new(
                                ctrl_rect.x + px(184.0, k),
                                ctrl_rect.y,
                                px(56.0, k),
                                ctrl_rect.h,
                            ),
                            Align::Far,
                            Align::Center,
                        );
                    }
                    RowId::ResetLook => {
                        let hover_t = anim_hover(an, a, HitTarget::ResetBtn);
                        let press_t = anim_press(an, a, HitTarget::ResetBtn);
                        draw_button(
                            c,
                            *ctrl_rect,
                            lang::t("Restablecer", "Reset"),
                            Some(G_RESET),
                            &f.body,
                            &f.glyph,
                            p,
                            k,
                            false,
                            false,
                            hover_t,
                            press_t,
                            focused,
                        );
                    }
                    RowId::Favorites => {
                        let hover_t = anim_hover(an, a, HitTarget::SaveFavBtn);
                        let press_t = anim_press(an, a, HitTarget::SaveFavBtn);
                        draw_button(
                            c,
                            *ctrl_rect,
                            lang::t("Guardar color", "Save color"),
                            Some(G_SAVE),
                            &f.body,
                            &f.glyph,
                            p,
                            k,
                            false,
                            false,
                            hover_t,
                            press_t,
                            focused,
                        );
                    }
                    RowId::Usage => draw_toggle(c, *ctrl_rect, 1.0, false, 0.0, p, k, false),
                    RowId::Taskbar
                    | RowId::KeepFloating
                    | RowId::StripColumn
                    | RowId::Pinned
                    | RowId::Minimized
                    | RowId::ShowClaude
                    | RowId::ShowGemini
                    | RowId::Startup
                    | RowId::Notify
                    | RowId::NotifyPace
                    | RowId::AiClaude
                    | RowId::AiAntigravity
                    | RowId::AiOther
                    | RowId::AiAdvice
                    | RowId::AiDirect
                    | RowId::AiChange
                    | RowId::CheckUpdates
                    | RowId::Account
                    | RowId::Plan
                    | RowId::Gemini
                    | RowId::Names => {
                        let on = match *id {
                            RowId::Taskbar => a.settings.taskbar,
                            RowId::KeepFloating => a.settings.keep_floating,
                            RowId::StripColumn => a.settings.strip_column,
                            RowId::Pinned => a.settings.pinned,
                            RowId::Minimized => a.settings.minimized,
                            RowId::ShowClaude => a.settings.show_claude,
                            RowId::ShowGemini => a.settings.show_gemini,
                            RowId::Startup => a.startup,
                            RowId::Notify => a.settings.notify,
                            RowId::NotifyPace => a.settings.notify_pace,
                            RowId::AiClaude => a.ai_claude,
                            RowId::AiAntigravity => a.ai_antigravity,
                            RowId::AiOther => a.consent.share_file,
                            RowId::AiAdvice => a.settings.ai_advice,
                            RowId::AiDirect => a.consent.handoff,
                            RowId::AiChange => a.settings.ai_change,
                            RowId::CheckUpdates => a.settings.check_updates,
                            RowId::Account => a.consent.account,
                            RowId::Plan => a.consent.plan,
                            RowId::Gemini => a.consent.gemini,
                            RowId::Names => a.consent.names,
                            _ => false,
                        };
                        let t = an.value(AnimKey::Toggle(*id), if on { 1.0 } else { 0.0 }, MOVE_MS);
                        let hover_t = anim_hover(an, a, HitTarget::Toggle(*id));
                        draw_toggle(c, *ctrl_rect, t, true, hover_t, p, k, focused);
                    }
                    RowId::Hotkey(i) => {
                        let capturing = a.capture == Some(i);
                        let hk = a.settings.hotkeys[i];
                        let box_hover = anim_hover(an, a, HitTarget::HotkeyBox(i));
                        let clear_hover = if hk.is_some() && !capturing {
                            anim_hover(an, a, HitTarget::HotkeyClear(i))
                        } else {
                            0.0
                        };
                        draw_hotkey_box(
                            c,
                            *ctrl_rect,
                            hk,
                            capturing,
                            &f.body,
                            &f.glyph,
                            p,
                            k,
                            box_hover,
                            clear_hover,
                            focused,
                        );
                    }
                    RowId::Revoke => {
                        let hover_t = anim_hover(an, a, HitTarget::RevokeBtn);
                        let press_t = anim_press(an, a, HitTarget::RevokeBtn);
                        draw_button(
                            c,
                            *ctrl_rect,
                            lang::t("Revocar", "Revoke"),
                            Some(G_REVOKE),
                            &f.body,
                            &f.glyph,
                            p,
                            k,
                            false,
                            true,
                            hover_t,
                            press_t,
                            focused,
                        );
                    }
                }
            }
            Block::ColorEditor {
                rect,
                wheel,
                bright,
                preview,
                hex_label,
                hex_box,
                rgb_label,
                rgb_val,
            } => {
                if !intersects_y(*rect, content_clip) {
                    continue;
                }
                let (h, s, v) = a.hsv;
                // Rueda de color cacheada + marcador
                let m = px(10.0, k);
                c.image(
                    a.wheel_bmp,
                    (wheel.x + m).round() as i32,
                    (wheel.y + m).round() as i32,
                );
                let radius = (wheel.w - 2.0 * m) as f64 / 2.0;
                let ang = h.to_radians();
                let mx = (wheel.x + m) as f64 + radius + ang.cos() * s * radius;
                let my = (wheel.y + m) as f64 + radius - ang.sin() * s * radius;
                let mr = px(8.0, k);
                c.stroke_ellipse(
                    Rect::new(
                        mx as f32 - mr - 1.0,
                        my as f32 - mr - 1.0,
                        2.0 * mr + 2.0,
                        2.0 * mr + 2.0,
                    ),
                    Color::BLACK,
                    1.0,
                );
                c.stroke_ellipse(
                    Rect::new(mx as f32 - mr, my as f32 - mr, 2.0 * mr, 2.0 * mr),
                    Color::WHITE,
                    (2.5 * k).max(1.5),
                );

                // Barra vertical de brillo
                let br = Rect::new(
                    bright.x + px(4.0, k),
                    bright.y + px(4.0, k),
                    bright.w - px(8.0, k),
                    bright.h - px(8.0, k),
                );
                c.gradient_v(br, br.w / 2.0, gfx::from_hsv(h, s, 1.0), Color::BLACK);
                let by = br.y + (1.0 - v as f32) * br.h;
                c.fill_round(
                    Rect::new(
                        bright.x + 1.0,
                        by - px(4.0, k),
                        bright.w - 2.0,
                        px(8.0, k),
                    ),
                    px(4.0, k),
                    Color::WHITE,
                    Some(Color::BLACK),
                );

                // Vista previa en vivo del widget (o muestra plana si el espacio es estrecho)
                if preview.w < px(160.0, k) {
                    c.fill_round(
                        Rect::new(
                            preview.x + 0.5,
                            preview.y + 0.5,
                            preview.w - 1.0,
                            preview.h - 1.0,
                        ),
                        px(8.0, k),
                        cur_col,
                        Some(p.line),
                    );
                } else {
                    draw_widget_preview(c, *preview, content_clip, a.settings, f, p, k);
                }

                // Hex + caja + RGB
                c.text("Hex", &f.body, p.muted, *hex_label, Align::Near, Align::Center);
                let hex_focused = a.focus == Some(FocusId::Hex);
                c.fill_round(
                    Rect::new(
                        hex_box.x + 0.5,
                        hex_box.y + 0.5,
                        hex_box.w - 1.0,
                        hex_box.h - 1.0,
                    ),
                    px(8.0, k),
                    p.ctrl,
                    Some(if hex_focused { p.accent } else { p.line }),
                );
                if hex_focused {
                    draw_focus_ring(c, *hex_box, px(8.0, k), p.accent);
                }
                if a.draw_edit_text || hex_edit_visible(lo).is_none() {
                    c.text(
                        cur_hex,
                        &f.mono,
                        p.text,
                        Rect::new(
                            hex_box.x + px(12.0, k),
                            hex_box.y,
                            hex_box.w - px(24.0, k),
                            hex_box.h,
                        ),
                        Align::Near,
                        Align::Center,
                    );
                }
                c.text("RGB", &f.body, p.muted, *rgb_label, Align::Near, Align::Center);
                let rgb_txt = format!("{}, {}, {}", cur_col.r(), cur_col.g(), cur_col.b());
                c.text(&rgb_txt, &f.mono, p.text, *rgb_val, Align::Near, Align::Center);
            }
            Block::SwatchStrip { rect, cells } => {
                if !intersects_y(*rect, content_clip) {
                    continue;
                }
                if cells.is_empty() {
                    c.text(
                        lang::t(
                            "Todavía no hay favoritos: elige un color y guárdalo.",
                            "No favorites yet: pick a color and save it.",
                        ),
                        &f.desc,
                        p.muted,
                        Rect::new(rect.x, rect.y + px(10.0, k), rect.w, rect.h - px(10.0, k)),
                        Align::Near,
                        Align::Near,
                    );
                } else {
                    for (i, (cr, hexv)) in cells.iter().enumerate() {
                        let col = Color::from_hex(hexv).unwrap_or(Color::BLACK);
                        let hover_t = anim_hover(an, a, HitTarget::FavCell(i));
                        let border = Color::mix(p.line, p.text, hover_t);
                        c.fill_round(*cr, px(7.0, k), col, Some(border));
                    }
                }
            }
            Block::Usage {
                rect,
                legend_inline,
                chart_y,
                chart_h,
                lists_y,
            } => {
                if intersects_y(*rect, content_clip) {
                    if let Some(u) = a.usage {
                        draw_usage_block(
                            c,
                            *rect,
                            *legend_inline,
                            *chart_y,
                            *chart_h,
                            *lists_y,
                            content_clip,
                            u,
                            f,
                            p,
                            k,
                        );
                    }
                }
            }
        }
    }

    c.unclip();

    // Barra de desplazamiento fina cuando hace falta
    if let Some(thumb) = lo.scroll_thumb {
        let hot = matches!(
            a.hover,
            Some(HitTarget::ScrollThumb | HitTarget::ScrollTrack)
        );
        let hot_t = an.value(
            AnimKey::Hover(HitTarget::ScrollThumb),
            if hot { 1.0 } else { 0.0 },
            FAST_MS,
        );
        c.fill_round(
            thumb,
            thumb.w / 2.0,
            Color::mix(p.off, p.muted, hot_t),
            None,
        );
    }
}

fn draw_icon_row(
    c: &mut Canvas<'_>,
    r: Rect,
    glyph: &str,
    glyph_col: Color,
    text: &str,
    text_col: Color,
    f: &Fonts,
    k: f32,
) {
    let gw = c.measure(glyph, &f.small_glyph).0;
    let gap = px(5.0, k);
    let gy = px(GLYPH_Y_OFF, k);
    c.text(
        glyph,
        &f.small_glyph,
        glyph_col,
        Rect::new(r.x, r.y + gy, gw + 2.0, r.h),
        Align::Near,
        Align::Center,
    );
    let avail = (r.w - gw - gap).max(px(12.0, k));
    let shown = fit_ellipsis(c, text, &f.small, avail);
    c.text(
        &shown,
        &f.small,
        text_col,
        Rect::new(r.x + gw + gap, r.y, avail + 1.0, r.h),
        Align::Near,
        Align::Center,
    );
}

fn draw_link_focus_ring(c: &mut Canvas<'_>, r: Rect, k: f32, accent: Color) {
    draw_focus_ring(
        c,
        Rect::new(r.x - px(4.0, k), r.y, r.w + px(8.0, k), r.h),
        px(6.0, k),
        accent,
    );
}

fn paint_sidebar_footer(c: &mut Canvas<'_>, a: &PaintArgs<'_>, an: &mut Anims<AnimKey>) {
    let k = a.scale;
    let f = a.fonts;
    let p = a.palette;
    let fl = &a.layout.footer;
    let cur_lang = lang::current();

    if let Some(br) = fl.brand_rect {
        c.text(
            APP_VERSION_LABEL,
            &f.small,
            p.muted,
            br,
            Align::Near,
            Align::Near,
        );
    }

    if let Some(lr) = fl.link_rect {
        if let Footer::Available(ref ver) = a.footer {
            let hover_t = anim_hover(an, a, HitTarget::NewVersion);
            let col = Color::mix(p.side_link, p.text, 0.45 * hover_t);
            let txt = footer_new_version_text(ver, cur_lang);
            let shown = fit_ellipsis(c, &txt, &f.small, lr.w);
            c.text(&shown, &f.small, col, lr, Align::Near, Align::Center);
            if a.show_focus_ring && a.focus == Some(FocusId::NewVersion) {
                draw_link_focus_ring(c, lr, k, p.accent);
            }
        }
    }

    if let Some(ub) = fl.update_btn {
        let hover_t = anim_hover(an, a, HitTarget::UpdateBtn);
        let press_t = anim_press(an, a, HitTarget::UpdateBtn);
        draw_primary_button(
            c,
            ub,
            lang::pick_for(cur_lang, TXT_UPDATE),
            f,
            p,
            k,
            false,
            hover_t,
            press_t,
            a.show_focus_ring && a.focus == Some(FocusId::UpdateBtn),
        );
    }

    if let Some(bar) = fl.progress_bar {
        let rad = bar.h / 2.0;
        c.fill_round(bar, rad, p.off, None);
        if let Footer::Downloading(_, pct) = a.footer {
            if *pct > 0 {
                let fw = (bar.w * ((*pct).min(100) as f32 / 100.0))
                    .round()
                    .max(bar.h)
                    .min(bar.w);
                c.fill_round(Rect::new(bar.x, bar.y, fw, bar.h), rad, p.accent, None);
            }
        }
    }

    if let Some(rr) = fl.row_rect {
        match a.footer {
            Footer::Idle => {
                let hover_t = anim_hover(an, a, HitTarget::CheckNow);
                let col = Color::mix(p.side_link, p.text, 0.45 * hover_t);
                draw_icon_row(
                    c,
                    rr,
                    G_RESET,
                    col,
                    lang::pick_for(cur_lang, TXT_CHECK_UPDATES),
                    col,
                    f,
                    k,
                );
                if a.show_focus_ring && a.focus == Some(FocusId::CheckNow) {
                    draw_link_focus_ring(c, rr, k, p.accent);
                }
            }
            Footer::Checking => {
                draw_icon_row(
                    c,
                    rr,
                    G_RESET,
                    p.muted,
                    lang::pick_for(cur_lang, TXT_CHECKING),
                    p.muted,
                    f,
                    k,
                );
                if a.show_focus_ring && a.focus == Some(FocusId::CheckNow) {
                    draw_link_focus_ring(c, rr, k, p.accent);
                }
            }
            Footer::UpToDate => {
                let hover_t = anim_hover(an, a, HitTarget::CheckNow);
                let icon_col = Color::mix(p.side_link, p.text, 0.45 * hover_t);
                let txt_col = Color::mix(p.muted, p.text, 0.45 * hover_t);
                draw_icon_row(
                    c,
                    rr,
                    G_CHECK,
                    icon_col,
                    lang::pick_for(cur_lang, TXT_UP_TO_DATE),
                    txt_col,
                    f,
                    k,
                );
                if a.show_focus_ring && a.focus == Some(FocusId::CheckNow) {
                    draw_link_focus_ring(c, rr, k, p.accent);
                }
            }
            Footer::Offline | Footer::Failed => {
                let hover_t = anim_hover(an, a, HitTarget::CheckNow);
                let retry_col = Color::mix(p.side_link, p.text, 0.45 * hover_t);
                let (msg, retry) = footer_error_texts(a.footer, cur_lang);
                if fl.row_two_lines {
                    let half = (rr.h / 2.0).floor();
                    let top_r = Rect::new(rr.x, rr.y, rr.w, half);
                    let bot_r = Rect::new(rr.x, rr.y + half, rr.w, rr.h - half);
                    let shown_msg = fit_ellipsis(c, msg, &f.small, top_r.w);
                    let shown_retry = fit_ellipsis(c, retry, &f.small, bot_r.w);
                    c.text(&shown_msg, &f.small, p.muted, top_r, Align::Near, Align::Center);
                    c.text(&shown_retry, &f.small, retry_col, bot_r, Align::Near, Align::Center);
                } else {
                    let gap = px(5.0, k);
                    let retry_w = c.measure(retry, &f.small).0;
                    let msg_max = (rr.w - retry_w - gap).max(px(20.0, k));
                    let shown_msg = fit_ellipsis(c, msg, &f.small, msg_max);
                    let msg_w = c.measure(&shown_msg, &f.small).0;
                    c.text(
                        &shown_msg,
                        &f.small,
                        p.muted,
                        Rect::new(rr.x, rr.y, msg_w + 1.0, rr.h),
                        Align::Near,
                        Align::Center,
                    );
                    let rx = rr.x + msg_w + gap;
                    let rem = (rr.right() - rx).max(px(12.0, k));
                    let shown_retry = fit_ellipsis(c, retry, &f.small, rem);
                    c.text(
                        &shown_retry,
                        &f.small,
                        retry_col,
                        Rect::new(rx, rr.y, rem + 1.0, rr.h),
                        Align::Near,
                        Align::Center,
                    );
                }
                if a.show_focus_ring && a.focus == Some(FocusId::CheckNow) {
                    draw_link_focus_ring(c, rr, k, p.accent);
                }
            }
            Footer::Available(ref ver) => {
                // Pie compacto: enlace que inicia la actualización directamente.
                let hover_t = anim_hover(an, a, HitTarget::UpdateBtn);
                let col = Color::mix(p.side_link, p.text, 0.45 * hover_t);
                let txt = footer_new_version_text(ver, cur_lang);
                let shown = fit_ellipsis(c, &txt, &f.small, rr.w);
                c.text(&shown, &f.small, col, rr, Align::Near, Align::Center);
                if a.show_focus_ring && a.focus == Some(FocusId::UpdateBtn) {
                    draw_link_focus_ring(c, rr, k, p.accent);
                }
            }
            Footer::Downloading(ref ver, pct) => {
                let (left_txt, pct_txt) = footer_downloading_texts(ver, *pct, cur_lang);
                let pct_w = c.measure(&pct_txt, &f.small).0;
                let gap = px(6.0, k);
                let left_w = (rr.w - pct_w - gap).max(px(20.0, k));
                let shown_left = fit_ellipsis(c, &left_txt, &f.small, left_w);
                c.text(
                    &shown_left,
                    &f.small,
                    p.muted,
                    Rect::new(rr.x, rr.y, left_w + 1.0, rr.h),
                    Align::Near,
                    Align::Center,
                );
                c.text(&pct_txt, &f.small, p.muted, rr, Align::Far, Align::Center);
            }
            Footer::Installing(_) => {
                let txt = lang::pick_for(cur_lang, TXT_INSTALLING);
                let shown = fit_ellipsis(c, txt, &f.small, rr.w);
                c.text(&shown, &f.small, p.muted, rr, Align::Near, Align::Center);
            }
        }
    }
}

fn intersect_rect(a: Rect, b: Rect) -> Rect {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = a.right().min(b.right());
    let y1 = a.bottom().min(b.bottom());
    Rect::new(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0))
}

/// Rectángulo con esquinas redondeadas solo arriba (recorta la extensión inferior).
fn fill_top_round(c: &mut Canvas<'_>, r: Rect, radius: f32, color: Color, content_clip: Rect) {
    let rad = radius.min(r.w / 2.0).min(r.h);
    if rad < 1.0 || r.h <= rad {
        c.fill_rect(r, color);
        return;
    }
    let clip = intersect_rect(r, content_clip);
    if clip.w <= 0.0 || clip.h <= 0.0 {
        return;
    }
    c.clip(clip);
    c.fill_round(Rect::new(r.x, r.y, r.w, r.h + rad), rad, color, None);
    c.clip(content_clip);
}

#[allow(clippy::too_many_arguments)]
fn draw_usage_legend(
    c: &mut Canvas<'_>,
    x: f32,
    y: f32,
    h: f32,
    claude_col: Color,
    gemini_col: Color,
    fonts: &Fonts,
    p: Palette,
    k: f32,
) {
    let sq = px(9.0, k);
    let sq_r = px(2.0, k);
    let sq_gap = px(5.0, k);
    let item_gap = px(14.0, k);
    let mut cx = x;
    for (col, label) in [(claude_col, "Claude"), (gemini_col, "Gemini")] {
        let sy = y + ((h - sq) / 2.0).round();
        c.fill_round(Rect::new(cx, sy, sq, sq), sq_r, col, None);
        cx += sq + sq_gap;
        let tw = c.measure(label, &fonts.small).0;
        c.text(
            label,
            &fonts.small,
            p.muted,
            Rect::new(cx, y, tw + 2.0, h),
            Align::Near,
            Align::Center,
        );
        cx += tw + item_gap;
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_usage_list(
    c: &mut Canvas<'_>,
    x: f32,
    y: f32,
    w: f32,
    title: &str,
    items: &[usage::Item],
    claude_col: Color,
    gemini_col: Color,
    content_clip: Rect,
    fonts: &Fonts,
    p: Palette,
    k: f32,
) {
    let sample = gfx::line_sample(lang::current());
    let title_h = c.measure(sample, &fonts.row_title).1;
    let shown_title = fit_ellipsis(c, title, &fonts.row_title, w);
    c.text(
        &shown_title,
        &fonts.row_title,
        p.text,
        Rect::new(x, y, w, title_h + 2.0),
        Align::Near,
        Align::Near,
    );

    let max_cost = items
        .iter()
        .filter_map(|it| it.cost)
        .fold(0.0f64, f64::max);
    let item_txt_h = c.measure(sample, &fonts.desc).1;
    let track_h = px(4.0, k).max(2.0);
    let track_r = track_h / 2.0;
    let min_seg = px(2.0, k).max(2.0);
    let pitch = item_txt_h + px(4.0, k) + track_h + px(10.0, k);
    let mut iy = y + title_h + px(10.0, k);

    for it in items {
        let val_str = usage_item_value(it);
        let shown_val = fit_ellipsis(c, &val_str, &fonts.desc, w * 0.58);
        let val_w = c.measure(&shown_val, &fonts.desc).0;
        let name_max = (w - val_w - px(8.0, k)).max(px(20.0, k));
        let shown_name = fit_ellipsis(c, &it.label, &fonts.desc, name_max);

        c.text(
            &shown_name,
            &fonts.desc,
            p.text,
            Rect::new(x, iy, name_max + 1.0, item_txt_h + 1.0),
            Align::Near,
            Align::Near,
        );
        c.text(
            &shown_val,
            &fonts.desc,
            p.muted,
            Rect::new(x + w - val_w - 1.0, iy, val_w + 1.0, item_txt_h + 1.0),
            Align::Far,
            Align::Near,
        );

        let ty = iy + item_txt_h + px(4.0, k);
        let track = Rect::new(x, ty, w, track_h);
        c.fill_round(track, track_r, p.line, None);

        // Barra proporcional al costo, dividida por costo de Claude y Gemini; sin precio queda vacía.
        if max_cost > 0.0 {
            if let Some(cost) = it.cost.filter(|&c| c > 0.0) {
                let fill_w = ((cost / max_cost) * w as f64).round() as f32;
                let cc = it.claude_cost.max(0.0);
                let gc = it.gemini_cost.max(0.0);
                if cc > 0.0 && gc > 0.0 {
                    let fw = fill_w.clamp(2.0 * min_seg, w);
                    let cw = (((cc / (cc + gc)) * fw as f64).round() as f32)
                        .clamp(min_seg, fw - min_seg);
                    let pill = Rect::new(x, ty, fw, track_h);
                    let left_clip = intersect_rect(Rect::new(x, ty, cw, track_h), content_clip);
                    if left_clip.w > 0.0 && left_clip.h > 0.0 {
                        c.clip(left_clip);
                        c.fill_round(pill, track_r, claude_col, None);
                    }
                    let right_clip = intersect_rect(
                        Rect::new(x + cw, ty, (fw - cw).max(0.0), track_h),
                        content_clip,
                    );
                    if right_clip.w > 0.0 && right_clip.h > 0.0 {
                        c.clip(right_clip);
                        c.fill_round(pill, track_r, gemini_col, None);
                    }
                    c.clip(content_clip);
                } else {
                    let fw = fill_w.clamp(min_seg, w);
                    let col = if cc > 0.0 { claude_col } else { gemini_col };
                    c.fill_round(Rect::new(x, ty, fw, track_h), track_r, col, None);
                }
            }
        }
        iy += pitch;
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_usage_block(
    c: &mut Canvas<'_>,
    rect: Rect,
    legend_inline: bool,
    chart_y: f32,
    chart_h: f32,
    lists_y: Option<f32>,
    content_clip: Rect,
    u: &Usage,
    fonts: &Fonts,
    p: Palette,
    k: f32,
) {
    let (claude_col, gemini_col) = usage_colors(p.dark);
    let cur_lang = lang::current();
    let summary_txt = usage_summary_text_for(u, cur_lang);
    let cache_txt = usage_cache_text_for(u, cur_lang);
    let cache_gap = px(2.0, k);
    let has_legend = u.claude > 0 && u.gemini > 0;
    let legend_w = if has_legend {
        measure_usage_legend(c, fonts, k)
    } else {
        0.0
    };

    // Línea de resumen, caché releída (si > 0) y leyenda (solo si ambas IA tienen tokens).
    if legend_inline {
        let title_h = c
            .measure(&summary_txt, &fonts.row_title)
            .1
            .max(px(18.0, k));
        let left_w = if has_legend {
            (rect.w - legend_w - px(12.0, k)).max(px(60.0, k))
        } else {
            rect.w
        };
        let shown = fit_ellipsis(c, &summary_txt, &fonts.row_title, left_w);
        c.text(
            &shown,
            &fonts.row_title,
            p.text,
            Rect::new(rect.x, rect.y, left_w + 1.0, title_h),
            Align::Near,
            Align::Center,
        );
        if has_legend {
            draw_usage_legend(
                c,
                rect.right() - legend_w,
                rect.y,
                title_h,
                claude_col,
                gemini_col,
                fonts,
                p,
                k,
            );
        }
        if let Some(ref ct) = cache_txt {
            let ch = c.measure_wrapped(ct, &fonts.small, rect.w).1;
            c.text_wrapped(
                ct,
                &fonts.small,
                p.muted,
                Rect::new(rect.x, rect.y + title_h + cache_gap, rect.w, ch + 2.0),
                Align::Near,
                Align::Near,
            );
        }
    } else {
        let lh = c.measure_wrapped(&summary_txt, &fonts.row_title, rect.w).1;
        c.text_wrapped(
            &summary_txt,
            &fonts.row_title,
            p.text,
            Rect::new(rect.x, rect.y, rect.w, lh + 2.0),
            Align::Near,
            Align::Near,
        );
        let mut cy = rect.y + lh;
        if let Some(ref ct) = cache_txt {
            cy += cache_gap;
            let ch = c.measure_wrapped(ct, &fonts.small, rect.w).1;
            c.text_wrapped(
                ct,
                &fonts.small,
                p.muted,
                Rect::new(rect.x, cy, rect.w, ch + 2.0),
                Align::Near,
                Align::Near,
            );
            cy += ch;
        }
        if has_legend {
            let small_h = c.measure("Claude", &fonts.small).1;
            draw_usage_legend(
                c,
                rect.x,
                cy + px(6.0, k),
                small_h,
                claude_col,
                gemini_col,
                fonts,
                p,
                k,
            );
        }
    }

    // Gráfico de 7 columnas apiladas: Claude abajo, Gemini arriba.
    let sample = gfx::line_sample(lang::current());
    let val_h = c.measure("888M", &fonts.small).1;
    let lbl_h = c.measure(sample, &fonts.small).1;
    let base_y = chart_y + chart_h - lbl_h - px(6.0, k);
    let top_limit = chart_y + val_h + px(4.0, k);
    let bar_area_h = (base_y - top_limit).max(px(24.0, k));
    let n = u.days.len().max(1);
    let slot_w = rect.w / n as f32;
    let col_w = px(44.0, k).min((slot_w - px(8.0, k)).max(px(10.0, k)));
    let seg_gap = px(2.0, k);
    let min_seg = px(2.0, k).max(2.0);
    let top_rad = px(3.0, k);
    let max_day = u
        .days
        .iter()
        .map(|d| d.claude.saturating_add(d.gemini))
        .max()
        .unwrap_or(0)
        .max(1);

    c.line(rect.x, base_y + 0.5, rect.right(), base_y + 0.5, p.line, 1.0);

    let max_slot_txt = (slot_w - px(4.0, k)).max(px(12.0, k));
    for (i, day) in u.days.iter().enumerate() {
        let slot_x = rect.x + i as f32 * slot_w;
        let col_x = slot_x + ((slot_w - col_w) / 2.0).round();
        let day_tot = day.claude.saturating_add(day.gemini);
        if day_tot > 0 {
            let top_y = if day.claude > 0 && day.gemini > 0 {
                let tot_h = (((day_tot as f64 / max_day as f64) * bar_area_h as f64).round()
                    as f32)
                    .clamp(2.0 * min_seg + seg_gap, bar_area_h);
                let avail = (tot_h - seg_gap).max(2.0 * min_seg);
                let c_h = (((day.claude as f64 / day_tot as f64) * avail as f64).round() as f32)
                    .clamp(min_seg, avail - min_seg);
                let g_h = (avail - c_h).max(min_seg);
                let cy = base_y - c_h;
                let gy = cy - seg_gap - g_h;
                c.fill_rect(Rect::new(col_x, cy, col_w, c_h), claude_col);
                fill_top_round(
                    c,
                    Rect::new(col_x, gy, col_w, g_h),
                    top_rad,
                    gemini_col,
                    content_clip,
                );
                gy
            } else if day.claude > 0 {
                let c_h = (((day.claude as f64 / max_day as f64) * bar_area_h as f64).round()
                    as f32)
                    .clamp(min_seg, bar_area_h);
                let cy = base_y - c_h;
                fill_top_round(
                    c,
                    Rect::new(col_x, cy, col_w, c_h),
                    top_rad,
                    claude_col,
                    content_clip,
                );
                cy
            } else {
                let g_h = (((day.gemini as f64 / max_day as f64) * bar_area_h as f64).round()
                    as f32)
                    .clamp(min_seg, bar_area_h);
                let gy = base_y - g_h;
                fill_top_round(
                    c,
                    Rect::new(col_x, gy, col_w, g_h),
                    top_rad,
                    gemini_col,
                    content_clip,
                );
                gy
            };

            let val_txt = util::fmt_tokens(day_tot as f64);
            let shown_val = fit_ellipsis(c, &val_txt, &fonts.small, max_slot_txt);
            let val_y = (top_y - val_h - px(3.0, k)).max(chart_y);
            c.text(
                &shown_val,
                &fonts.small,
                p.text,
                Rect::new(slot_x, val_y, slot_w, val_h),
                Align::Center,
                Align::Far,
            );
        }

        let shown_lbl = fit_ellipsis(c, &day.label, &fonts.small, max_slot_txt);
        c.text(
            &shown_lbl,
            &fonts.small,
            p.muted,
            Rect::new(slot_x, base_y + px(6.0, k), slot_w, lbl_h),
            Align::Center,
            Align::Near,
        );
    }

    // Listas por proyecto y por modelo cuando hay permiso de nombres.
    if let Some(ly) = lists_y {
        let col_gap = px(32.0, k);
        let col_w = ((rect.w - col_gap) / 2.0).floor().max(px(80.0, k));
        draw_usage_list(
            c,
            rect.x,
            ly,
            col_w,
            lang::t("Por proyecto", "By project"),
            &u.projects,
            claude_col,
            gemini_col,
            content_clip,
            fonts,
            p,
            k,
        );
        draw_usage_list(
            c,
            rect.x + col_w + col_gap,
            ly,
            col_w,
            lang::t("Por modelo", "By model"),
            &u.models,
            claude_col,
            gemini_col,
            content_clip,
            fonts,
            p,
            k,
        );
    }
}

/// Tarjeta estática con aspecto real del widget para previsualizar los colores elegidos.
fn draw_widget_preview(
    c: &mut Canvas<'_>,
    area: Rect,
    content_clip: Rect,
    settings: &Settings,
    fonts: &Fonts,
    p: Palette,
    k: f32,
) {
    let preview_title = lang::t("Vista previa", "Preview");
    let lbl_h = c.measure(preview_title, &fonts.small).1;
    c.text(
        preview_title,
        &fonts.small,
        p.muted,
        Rect::new(area.x, area.y, area.w, lbl_h),
        Align::Near,
        Align::Near,
    );

    let card_y = area.y + lbl_h + px(8.0, k);
    let card = Rect::new(area.x, card_y, area.w, (area.bottom() - card_y).max(1.0));
    let look = widget::Look::from(settings);
    c.fill_round(
        Rect::new(card.x + 0.5, card.y + 0.5, card.w - 1.0, card.h - 1.0),
        px(8.0, k),
        look.bg,
        Some(p.line),
    );

    let inner_clip = intersect_rect(
        Rect::new(
            card.x + 1.0,
            card.y + 1.0,
            (card.w - 2.0).max(0.0),
            (card.h - 2.0).max(0.0),
        ),
        content_clip,
    );
    if inner_clip.w <= 0.0 || inner_clip.h <= 0.0 {
        return;
    }

    let wk = lang::t("Semana", "Week");
    let samples: [(Logo, &str, [(&str, u32); 2]); 2] = [
        (Logo::Claude, "Claude", [("5 h", 59), (wk, 31)]),
        (Logo::Gemini, "Gemini", [("5 h", 7), (wk, 12)]),
    ];

    let pad = px(12.0, k);
    let inner_x = card.x + pad;
    let inner_y = card.y + pad;
    let inner_w = (card.w - 2.0 * pad).max(1.0);
    let inner_h = (card.h - 2.0 * pad).max(1.0);

    let font = &fonts.font_btn;
    let logo_sz = px(13.0, k);
    let logo_gap = px(6.0, k);
    let col_gap = px(8.0, k);
    let bar_h = px(5.0, k).max(2.0);
    let prov_gap = px(10.0, k);
    let slot_h = ((inner_h - prov_gap) / 6.0).max(px(14.0, k));

    let pct_w = c.measure("100%", font).0;
    let max_lbl_w = (inner_w - pct_w - 2.0 * col_gap - px(24.0, k)).max(px(20.0, k));
    let label_w = c.measure("5 h", font).0.max(c.measure(wk, font).0).min(max_lbl_w);
    let bar_x = inner_x + label_w + col_gap;
    let bar_w = (inner_w - label_w - pct_w - 2.0 * col_gap).max(px(16.0, k));
    let pct_x = inner_x + inner_w - pct_w;
    let dark_bg = look.bg.is_dark();
    let bar_col = look.bar_color(Level::Ok);
    let pct_col = look.level_color(Level::Ok);

    c.clip(inner_clip);
    let mut y = inner_y;
    for (pi, (logo, name, rows)) in samples.iter().enumerate() {
        if pi > 0 {
            y += prov_gap;
        }
        let ly = y + ((slot_h - logo_sz) / 2.0).round();
        gfx::draw_logo(c, *logo, Rect::new(inner_x, ly, logo_sz, logo_sz), dark_bg);
        c.text(
            name,
            font,
            look.fg,
            Rect::new(
                inner_x + logo_sz + logo_gap,
                y,
                (inner_w - logo_sz - logo_gap).max(1.0),
                slot_h,
            ),
            Align::Near,
            Align::Center,
        );
        y += slot_h;

        for (label, pct) in rows {
            let shown = fit_ellipsis(c, label, font, label_w);
            c.text(
                &shown,
                font,
                look.fg,
                Rect::new(inner_x, y, label_w + 2.0, slot_h),
                Align::Near,
                Align::Center,
            );
            let by = y + ((slot_h - bar_h) / 2.0).floor();
            c.fill_rect(Rect::new(bar_x, by, bar_w, bar_h), look.track);
            let fw = (bar_w * (*pct as f32 / 100.0)).round();
            if fw > 0.0 {
                c.fill_rect(Rect::new(bar_x, by, fw, bar_h), bar_col);
            }
            let pct_txt = format!("{}%", pct);
            c.text(
                &pct_txt,
                font,
                pct_col,
                Rect::new(pct_x, y, pct_w, slot_h),
                Align::Far,
                Align::Center,
            );
            y += slot_h;
        }
    }
    c.clip(content_clip);
}

pub(crate) fn draw_focus_ring(c: &mut Canvas<'_>, r: Rect, radius: f32, accent: Color) {
    c.fill_round_ex(
        Rect::new(r.x + 1.0, r.y + 1.0, r.w - 2.0, r.h - 2.0),
        radius,
        Color::TRANSPARENT,
        Some(accent),
        2.0,
    );
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_toggle(
    c: &mut Canvas<'_>,
    r: Rect,
    t: f32,
    enabled: bool,
    hover_t: f32,
    p: Palette,
    k: f32,
    focused: bool,
) {
    let pill = Rect::new(r.x + 1.0, r.y + 1.0, r.w - 3.0, r.h - 3.0);
    let hover_toward = if p.dark { Color::WHITE } else { Color::BLACK };
    let base = Color::mix(p.off, p.accent, t);
    // Perilla blanca salvo acentos muy claros; se decide sin el hover para que no salte de color.
    let on_knob = if util::contrast_ratio(Color::WHITE, base) >= 2.0 {
        Color::WHITE
    } else {
        Color::rgb(0x1F, 0x1E, 0x1D)
    };
    // Deshabilitado y activo (permiso necesario): acento atenuado.
    let (fill, knob) = if enabled {
        (Color::mix(base, hover_toward, 0.10 * hover_t), on_knob)
    } else if t >= 0.5 {
        (p.accent.with_alpha(120), on_knob)
    } else {
        (p.line, p.muted)
    };
    c.fill_round(pill, pill.h / 2.0, fill, None);
    let d = pill.h - px(6.0, k);
    let x_off = pill.x + px(3.0, k);
    let x_on = pill.right() - d - px(3.0, k);
    let kx = x_off + (x_on - x_off) * t.clamp(0.0, 1.0);
    c.fill_ellipse(Rect::new(kx, pill.y + px(3.0, k), d, d), knob);
    if focused {
        draw_focus_ring(c, pill, pill.h / 2.0, p.accent);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_segmented(
    c: &mut Canvas<'_>,
    r: Rect,
    items: &[&str],
    dots: Option<&[Color]>,
    pos: f32,
    hovers: &[f32],
    font: &Font,
    p: Palette,
    k: f32,
    focused: bool,
) {
    if items.is_empty() {
        return;
    }
    c.fill_round(
        Rect::new(r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0),
        px(8.0, k),
        p.ctrl,
        Some(p.line),
    );
    let seg_w = (r.w - px(6.0, k)) / items.len() as f32;
    let pill = Rect::new(
        r.x + px(3.0, k) + pos * seg_w,
        r.y + px(3.0, k),
        seg_w,
        r.h - px(6.0, k),
    );
    c.fill_round(pill, px(6.0, k), p.active, None);
    for (i, &label) in items.iter().enumerate() {
        let sr = Rect::new(
            r.x + px(3.0, k) + i as f32 * seg_w,
            r.y + px(3.0, k),
            seg_w,
            r.h - px(6.0, k),
        );
        let active_t = (1.0 - (pos - i as f32).abs()).max(0.0);
        let hover_t = hovers.get(i).copied().unwrap_or(0.0);
        let tc = Color::mix(p.muted, p.text, active_t.max(hover_t));
        if let Some(dot_cols) = dots {
            let dot = px(10.0, k);
            let gap = px(6.0, k);
            let max_tw = (sr.w - dot - gap - px(8.0, k)).max(px(12.0, k));
            let shown = fit_ellipsis(c, label, font, max_tw);
            let tw = c.measure(&shown, font).0;
            let start = sr.x + ((sr.w - dot - gap - tw) / 2.0).max(px(4.0, k));
            let dr = Rect::new(start, sr.y + (sr.h - dot) / 2.0, dot, dot);
            if let Some(&dot_col) = dot_cols.get(i) {
                c.fill_ellipse(dr, dot_col);
                c.stroke_ellipse(dr, p.muted, 1.0);
            }
            c.text(
                &shown,
                font,
                tc,
                Rect::new(start + dot + gap, sr.y, max_tw + px(2.0, k), sr.h),
                Align::Near,
                Align::Center,
            );
        } else {
            let max_tw = (sr.w - px(8.0, k)).max(px(12.0, k));
            let shown = fit_ellipsis(c, label, font, max_tw);
            c.text(&shown, font, tc, sr, Align::Center, Align::Center);
        }
    }
    if focused {
        draw_focus_ring(c, r, px(8.0, k), p.accent);
    }
}

fn draw_slider(
    c: &mut Canvas<'_>,
    r: Rect,
    val: f32,
    max: i32,
    p: Palette,
    k: f32,
    focused: bool,
) {
    let pad = px(9.0, k);
    let cy = r.y + r.h / 2.0;
    let w = (r.w - 2.0 * pad).max(1.0);
    let frac = (val / max.max(1) as f32).clamp(0.0, 1.0);
    let x = r.x + pad + w * frac;
    let th = px(4.0, k);
    c.fill_round(
        Rect::new(r.x + pad, cy - th / 2.0, w, th),
        th / 2.0,
        p.off,
        None,
    );
    if x > r.x + pad + 1.0 {
        c.fill_round(
            Rect::new(r.x + pad, cy - th / 2.0, x - (r.x + pad), th),
            th / 2.0,
            p.accent,
            None,
        );
    }
    let kd = px(16.0, k);
    let kr = Rect::new(x - kd / 2.0, cy - kd / 2.0, kd, kd);
    c.fill_ellipse(kr, Color::WHITE);
    if !p.dark {
        c.stroke_ellipse(kr, p.accent, (2.0 * k).max(1.5));
    }
    if focused {
        let fd = px(20.0, k);
        c.stroke_ellipse(Rect::new(x - fd / 2.0, cy - fd / 2.0, fd, fd), p.accent, 2.0);
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_button(
    c: &mut Canvas<'_>,
    r: Rect,
    text: &str,
    glyph: Option<&str>,
    font: &Font,
    glyph_font: &Font,
    p: Palette,
    k: f32,
    dropdown: bool,
    danger: bool,
    hover_t: f32,
    press_t: f32,
    focused: bool,
) {
    let border = if danger {
        p.danger.with_alpha(110)
    } else {
        p.line
    };
    let fill = Color::mix(Color::mix(p.ctrl, p.hover, hover_t), p.active, press_t);
    c.fill_round(
        Rect::new(r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0),
        px(8.0, k),
        fill,
        Some(border),
    );
    let tc = if danger { p.danger } else { p.text };
    let gy = px(GLYPH_Y_OFF, k);
    if dropdown {
        let avail = (r.w - px(46.0, k)).max(px(16.0, k));
        let shown = fit_ellipsis(c, text, font, avail);
        c.text(
            &shown,
            font,
            tc,
            Rect::new(r.x + px(14.0, k), r.y, avail, r.h),
            Align::Near,
            Align::Center,
        );
        c.text(
            glyph.unwrap_or(G_CHEVRON),
            glyph_font,
            p.muted,
            Rect::new(r.right() - px(36.0, k), r.y + gy, px(24.0, k), r.h),
            Align::Center,
            Align::Center,
        );
    } else {
        let gw = glyph
            .map(|g| c.measure(g, glyph_font).0 + px(6.0, k))
            .unwrap_or(0.0);
        let max_tw = (r.w - gw - px(16.0, k)).max(px(12.0, k));
        let shown = fit_ellipsis(c, text, font, max_tw);
        let tw = c.measure(&shown, font).0;
        let x = r.x + ((r.w - gw - tw) / 2.0).max(px(8.0, k));
        if let Some(g) = glyph {
            c.text(
                g,
                glyph_font,
                tc,
                Rect::new(x, r.y + gy, gw, r.h),
                Align::Near,
                Align::Center,
            );
        }
        c.text(
            &shown,
            font,
            tc,
            Rect::new(x + gw, r.y, max_tw + px(2.0, k), r.h),
            Align::Near,
            Align::Center,
        );
    }
    if focused {
        draw_focus_ring(c, r, px(8.0, k), p.accent);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_hotkey_box(
    c: &mut Canvas<'_>,
    r: Rect,
    hk: Option<Hotkey>,
    capturing: bool,
    font: &Font,
    glyph_font: &Font,
    p: Palette,
    k: f32,
    hover_t: f32,
    clear_hover_t: f32,
    focused: bool,
) {
    let border = if capturing { p.accent } else { p.line };
    let fill = if capturing {
        p.ctrl
    } else {
        Color::mix(p.ctrl, p.hover, hover_t)
    };
    c.fill_round(
        Rect::new(r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0),
        px(8.0, k),
        fill,
        Some(border),
    );
    let show_clear = hk.is_some() && !capturing;
    let right_pad = if show_clear {
        px(46.0, k)
    } else {
        px(28.0, k)
    };
    let avail = (r.w - right_pad).max(px(16.0, k));
    let (label, tc) = if capturing {
        (
            lang::t("Pulsa la combinación", "Press shortcut").to_string(),
            p.text,
        )
    } else if let Some(h) = hk {
        (h.label(), p.text)
    } else {
        (lang::t("Sin atajo", "No shortcut").to_string(), p.muted)
    };
    let shown = fit_ellipsis(c, &label, font, avail);
    c.text(
        &shown,
        font,
        tc,
        Rect::new(r.x + px(14.0, k), r.y, avail, r.h),
        Align::Near,
        Align::Center,
    );
    if show_clear {
        let cr = hotkey_clear_rect(r, k);
        let gy = px(GLYPH_Y_OFF, k);
        c.text(
            G_CLEAR,
            glyph_font,
            Color::mix(p.muted, p.text, clear_hover_t),
            Rect::new(cr.x, cr.y + gy, cr.w, cr.h),
            Align::Center,
            Align::Center,
        );
    }
    if capturing || focused {
        draw_focus_ring(c, r, px(8.0, k), p.accent);
    }
}

/// Recorta con puntos suspensivos para que textos largos (p. ej. nombres de fuente) no pisen el icono derecho.
pub(crate) fn fit_ellipsis(c: &Canvas<'_>, text: &str, font: &Font, max_w: f32) -> String {
    if c.measure(text, font).0 <= max_w {
        return text.to_string();
    }
    let mut chars: Vec<char> = text.chars().collect();
    while !chars.is_empty() {
        chars.pop();
        let mut cand: String = chars.iter().collect();
        cand.push('…');
        if c.measure(&cand, font).0 <= max_w {
            return cand;
        }
    }
    "…".to_string()
}

// --- Envoltorios RAII para recursos Win32 ---

struct GdiBrush(HBRUSH);
impl GdiBrush {
    fn new(c: Color) -> Self {
        Self(unsafe { CreateSolidBrush(c.to_colorref()) })
    }
}
impl Drop for GdiBrush {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                DeleteObject(self.0 as HGDIOBJ);
            }
            self.0 = ptr::null_mut();
        }
    }
}

struct GdiFont(HFONT);
impl GdiFont {
    fn new(family: &str, pt: f32, scale: f32) -> Self {
        let height = -((pt * 96.0 / 72.0 * scale).round() as i32).max(8);
        let name = wide_str(OsStr::new(family));
        let h = unsafe {
            CreateFontW(
                height,
                0,
                0,
                0,
                FW_NORMAL as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                OUT_DEFAULT_PRECIS as u32,
                CLIP_DEFAULT_PRECIS as u32,
                CLEARTYPE_QUALITY as u32,
                (DEFAULT_PITCH | FF_DONTCARE) as u32,
                name.as_ptr(),
            )
        };
        Self(h)
    }
}
impl Drop for GdiFont {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                DeleteObject(self.0 as HGDIOBJ);
            }
            self.0 = ptr::null_mut();
        }
    }
}

// --- Estado de la ventana viva ---

struct SettingsWin {
    hwnd: HWND,
    search_hwnd: HWND,
    hex_hwnd: HWND,
    scale: f32,
    page: usize,
    query: String,
    edit_key_idx: usize,
    hsv: (f64, f64, f64),
    last_hex: Option<String>,
    last_hex_text: String,
    startup: bool,
    ai_claude: bool,
    ai_antigravity: bool,
    scroll_y: f32,
    hover: Option<HitTarget>,
    focus: Option<FocusId>,
    show_focus_ring: bool,
    drag: Option<DragTarget>,
    tracking_mouse: bool,
    ignore_edit_events: bool,
    fonts: Fonts,
    wheel_cache: Bitmap,
    backbuf: Bitmap,
    layout: Layout,
    palette: Palette,
    brush_ctrl: GdiBrush,
    font_search_gdi: GdiFont,
    font_hex_gdi: GdiFont,
    anims: Anims<AnimKey>,
    anim_timer: bool,
    capture: Option<usize>,
    capture_msg: Option<String>,
    lang: Lang,
    footer: Footer,
}

impl SettingsWin {
    fn new(hwnd: HWND, search_hwnd: HWND, hex_hwnd: HWND, scale: f32) -> Self {
        let settings = app::settings();
        let palette = Palette::from_settings(&settings);
        let edit_key_idx = 1; // "bg" (Fondo), igual que en Ajustes.cs
        let cur_hex = settings
            .colors
            .get(COLOR_KEYS[edit_key_idx])
            .cloned()
            .unwrap_or_else(|| "#000000".to_string());
        let hsv = gfx::to_hsv(color_or(&settings, COLOR_KEYS[edit_key_idx]));
        let cw = (BASE_W * scale).round() as i32;
        let ch = (BASE_H * scale).round() as i32;
        let fonts = Fonts::new(scale, &settings.font);
        let wheel_cache = build_wheel_bitmap(px(220.0, scale) as i32);
        let mut backbuf = Bitmap::new(cw, ch);
        let usage = stored_usage();
        let footer = version::footer();
        let layout = {
            let canvas = backbuf.canvas();
            compute_layout(
                &canvas,
                &fonts,
                scale,
                cw as f32,
                ch as f32,
                PAGE_APPEARANCE,
                "",
                &settings,
                usage.as_ref(),
                0.0,
                &footer,
            )
        };
        let paths = Paths::resolve();
        Self {
            hwnd,
            search_hwnd,
            hex_hwnd,
            scale,
            page: PAGE_APPEARANCE,
            query: String::new(),
            edit_key_idx,
            hsv,
            last_hex: Some(cur_hex.clone()),
            last_hex_text: cur_hex,
            startup: Startup::is_enabled(),
            ai_claude: ai_notice::is_enabled(&paths, ai_notice::Host::Claude),
            ai_antigravity: ai_notice::is_enabled(&paths, ai_notice::Host::Antigravity),
            scroll_y: 0.0,
            hover: None,
            focus: None,
            show_focus_ring: false,
            drag: None,
            tracking_mouse: false,
            ignore_edit_events: false,
            fonts,
            wheel_cache,
            backbuf,
            layout,
            palette,
            brush_ctrl: GdiBrush::new(palette.ctrl),
            font_search_gdi: GdiFont::new(gfx::ui_font_family(lang::current()), 9.5, scale),
            font_hex_gdi: GdiFont::new("Consolas", 10.0, scale),
            anims: Anims::new(),
            anim_timer: false,
            capture: None,
            capture_msg: None,
            lang: lang::current(),
            footer,
        }
    }

    fn relayout(&mut self, settings: &Settings) {
        self.fonts.ensure_user_font(&settings.font);
        let (cw, ch) = client_size(self.hwnd, self.scale);
        if self.backbuf.width() != cw || self.backbuf.height() != ch {
            self.backbuf = Bitmap::new(cw, ch);
        }
        let wheel_d = px(220.0, self.scale) as i32;
        if self.wheel_cache.width() != wheel_d {
            self.wheel_cache = build_wheel_bitmap(wheel_d);
        }
        let usage = stored_usage();
        self.footer = version::footer();
        let lo = {
            let canvas = self.backbuf.canvas();
            compute_layout(
                &canvas,
                &self.fonts,
                self.scale,
                cw as f32,
                ch as f32,
                self.page,
                &self.query,
                settings,
                usage.as_ref(),
                self.scroll_y,
                &self.footer,
            )
        };
        self.scroll_y = self.scroll_y.clamp(0.0, lo.max_scroll);
        let focus = reconcile_focus(self.focus, &lo.tab_order);
        // Si el foco salta solo a «Actualizar», que se vea antes de que Intro lo active.
        self.show_focus_ring |= focus != self.focus && focus == Some(FocusId::UpdateBtn);
        self.focus = focus;
        if let Some(h) = self.hover {
            if !lo.hits.iter().any(|&(_, t)| t == h) {
                self.hover = None;
            }
        }
        self.layout = lo;
    }

    fn hit_test(&self, x: f32, y: f32) -> Option<HitTarget> {
        for &(r, target) in &self.layout.hits {
            if matches!(target, HitTarget::HotkeyClear(i) if self.capture == Some(i)) {
                continue;
            }
            if r.contains(x, y) {
                return Some(target);
            }
        }
        None
    }

    fn ensure_focus_visible(&mut self, target: FocusId, settings: &Settings) {
        if let Some((_, Some(doc_rect))) = self.layout.tab_order.iter().find(|(id, _)| *id == target)
        {
            let top = doc_rect.y - px(16.0, self.scale);
            let bot = doc_rect.bottom() + px(16.0, self.scale);
            let mut next = self.scroll_y;
            if top < next {
                next = top;
            } else if bot > next + self.layout.client_h {
                next = bot - self.layout.client_h;
            }
            next = next.clamp(0.0, self.layout.max_scroll);
            if (next - self.scroll_y).abs() > 0.5 {
                self.scroll_y = next;
                self.relayout(settings);
            }
        }
    }

    fn paint_backbuf(&mut self, settings: &Settings, consent: &Consent) -> bool {
        let pressed = match self.drag {
            Some(DragTarget::Press(t)) if self.hover == Some(t) => Some(t),
            _ => None,
        };
        self.anims.begin(Instant::now(), anim::system_enabled());
        let usage = stored_usage();
        let mut canvas = self.backbuf.canvas();
        let args = PaintArgs {
            layout: &self.layout,
            fonts: &self.fonts,
            palette: self.palette,
            scale: self.scale,
            page: self.page,
            query: &self.query,
            settings,
            consent,
            usage: usage.as_ref(),
            startup: self.startup,
            ai_claude: self.ai_claude,
            ai_antigravity: self.ai_antigravity,
            edit_key_idx: self.edit_key_idx,
            hsv: self.hsv,
            wheel_bmp: &self.wheel_cache,
            hover: self.hover,
            pressed,
            focus: self.focus,
            show_focus_ring: self.show_focus_ring,
            draw_edit_text: false,
            capture: self.capture,
            capture_msg: self.capture_msg.as_deref(),
            footer: &self.footer,
        };
        paint_all(&mut canvas, &args, &mut self.anims);
        drop(canvas);
        self.anims.end()
    }
}

thread_local! {
    static UI: RefCell<Option<SettingsWin>> = const { RefCell::new(None) };
    static USAGE: RefCell<Option<Usage>> = const { RefCell::new(None) };
    static ORIG_EDIT_PROC: Cell<WNDPROC> = const { Cell::new(None) };
    static CLASS_REGISTERED: Cell<bool> = const { Cell::new(false) };
}

fn stored_usage() -> Option<Usage> {
    USAGE.with(|cell| cell.borrow().clone())
}

/// Quita nombres y costos de un resumen cuando no hay permiso de nombres.
fn sanitize_usage(mut u: Usage, allow_names: bool) -> Usage {
    if !allow_names {
        u.projects.clear();
        u.models.clear();
        u.cost = None;
        u.unpriced = false;
        u.names = false;
    }
    u
}

/// Actualiza el resumen de Uso; solo recalcula y repinta si la ventana está abierta en esa página sin búsqueda.
pub fn set_usage(next: Option<Usage>) {
    // En modo bench/demo se conservan los datos de ejemplo; en uso normal manda el permiso actual.
    let allow_names = app::is_bench() || app::consent().names;
    let next = next.map(|u| sanitize_usage(u, allow_names));
    let changed = USAGE.with(|cell| {
        let mut slot = cell.borrow_mut();
        if *slot == next {
            false
        } else {
            *slot = next;
            true
        }
    });
    if !changed {
        return;
    }
    let settings = app::settings();
    let hwnd = UI.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let w = borrow.as_mut()?;
        if w.page != PAGE_USAGE || !w.query.trim().is_empty() {
            return None;
        }
        w.relayout(&settings);
        Some(w.hwnd)
    });
    if let Some(hwnd) = hwnd {
        position_child_edits();
        invalidate(hwnd);
    }
}

/// Ejecuta `f` sobre la ventana abierta, si existe. No llamar con UI prestada ni dentro de Win32 que despache mensajes.
fn with_win(f: impl FnOnce(&mut SettingsWin)) {
    UI.with(|cell| {
        if let Some(w) = cell.borrow_mut().as_mut() {
            f(w);
        }
    });
}

// --- API pública (firmas fijas) ---

/// Devuelve el HWND de la ventana de Ajustes si está abierta y válida.
pub(crate) fn open_hwnd() -> Option<HWND> {
    UI.with(|cell| {
        cell.borrow()
            .as_ref()
            .map(|w| w.hwnd)
            .filter(|&h| !h.is_null() && unsafe { IsWindow(h) } != 0)
    })
}

/// Abre la página de lanzamientos en el navegador predeterminado.
pub(crate) fn open_releases(hwnd: HWND) {
    let verb = wide_str(OsStr::new("open"));
    let url = wide_str(OsStr::new(version::RELEASES_URL));
    unsafe {
        ShellExecuteW(
            hwnd,
            verb.as_ptr(),
            url.as_ptr(),
            ptr::null(),
            ptr::null(),
            SW_SHOWNORMAL,
        );
    }
}

pub fn open(owner: HWND) {
    // Si ya existe, la traemos al frente y sincronizamos.
    if let Some(hwnd) = open_hwnd() {
        unsafe {
            ShowWindow(hwnd, SW_SHOW);
            SetForegroundWindow(hwnd);
        }
        sync();
        return;
    }

    version::check_on_open(widget::hwnd());

    let hinst = unsafe { GetModuleHandleW(ptr::null()) };
    register_class(hinst);

    let scale = app::scale(owner);
    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN;
    // WS_EX_APPWINDOW: al ser ventana dueña, sin él no tendría botón propio en la barra de tareas.
    let ex_style = WS_EX_TOPMOST | WS_EX_APPWINDOW;
    let (win_w, win_h) = fit_to_work_area(owner, window_size_for_client(scale, style, ex_style));
    let (x, y) = center_on_monitor(owner, win_w, win_h);

    let class_w = wide_str(OsStr::new(CLASS_NAME));
    let title_w = wide_str(OsStr::new(lang::pick(WIN_TITLE)));
    let hwnd = unsafe {
        CreateWindowExW(
            ex_style,
            class_w.as_ptr(),
            title_w.as_ptr(),
            style,
            x,
            y,
            win_w,
            win_h,
            owner,
            ptr::null_mut(),
            hinst,
            ptr::null(),
        )
    };
    if hwnd.is_null() {
        return;
    }

    apply_titlebar_theme(hwnd, app::settings().is_dark(), false);
    apply_window_icon(hwnd, owner, hinst);

    // Crea los dos controles EDIT reales: búsqueda y código hex.
    let edit_cls = wide_str(OsStr::new("EDIT"));
    let search_hwnd = unsafe {
        CreateWindowExW(
            0,
            edit_cls.as_ptr(),
            ptr::null(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | ES_LEFT as u32 | ES_AUTOHSCROLL as u32,
            0,
            0,
            100,
            20,
            hwnd,
            ID_EDIT_SEARCH as HMENU,
            hinst,
            ptr::null(),
        )
    };
    let hex_hwnd = unsafe {
        CreateWindowExW(
            0,
            edit_cls.as_ptr(),
            ptr::null(),
            WS_CHILD | WS_TABSTOP | ES_LEFT as u32 | ES_AUTOHSCROLL as u32 | ES_UPPERCASE as u32,
            0,
            0,
            80,
            20,
            hwnd,
            ID_EDIT_HEX as HMENU,
            hinst,
            ptr::null(),
        )
    };

    subclass_edit(search_hwnd);
    subclass_edit(hex_hwnd);

    let cue_w = wide_str(OsStr::new(lang::t("Buscar", "Search")));
    unsafe {
        SendMessageW(search_hwnd, EM_SETCUEBANNER, 1, cue_w.as_ptr() as LPARAM);
        SendMessageW(hex_hwnd, EM_LIMITTEXT, 7, 0);
    }

    let real_scale = app::scale(hwnd);
    if (real_scale - scale).abs() > 0.01 {
        let (ww, wh) = fit_to_work_area(hwnd, window_size_for_client(real_scale, style, ex_style));
        let (cx, cy) = center_on_monitor(hwnd, ww, wh);
        unsafe {
            SetWindowPos(
                hwnd,
                ptr::null_mut(),
                cx,
                cy,
                ww,
                wh,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
    let win = SettingsWin::new(hwnd, search_hwnd, hex_hwnd, real_scale);
    let f_search = win.font_search_gdi.0;
    let f_hex = win.font_hex_gdi.0;
    let hex_init = win.last_hex_text.clone();
    UI.with(|cell| {
        *cell.borrow_mut() = Some(win);
    });

    unsafe {
        SendMessageW(search_hwnd, WM_SETFONT, f_search as WPARAM, 1);
        SendMessageW(hex_hwnd, WM_SETFONT, f_hex as WPARAM, 1);
    }
    set_edit_text_silent(hex_hwnd, &hex_init);
    position_child_edits();

    unsafe {
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
        InvalidateRect(hwnd, ptr::null(), 0);
    }
}

pub fn sync() {
    let settings = app::settings();
    let hex_focused = UI.with(|cell| {
        let borrow = cell.borrow();
        borrow
            .as_ref()
            .is_some_and(|w| unsafe { GetFocus() } == w.hex_hwnd)
    });

    let update = UI.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let Some(w) = borrow.as_mut() else {
            return None;
        };
        let key = COLOR_KEYS[w.edit_key_idx.min(2)];
        let cur = settings
            .colors
            .get(key)
            .cloned()
            .unwrap_or_else(|| "#000000".to_string());
        // Si el color cambió desde afuera (tema, favorito, hex), reubicamos la rueda; si viene de la rueda, no.
        if w.last_hex.as_deref() != Some(cur.as_str()) {
            w.hsv = gfx::to_hsv(color_or(&settings, key));
            w.last_hex = Some(cur.clone());
        }
        let next_pal = Palette::from_settings(&settings);
        let pal_changed = w.palette != next_pal;
        let mode_changed = w.palette.dark != next_pal.dark;
        let ctrl_changed = w.palette.ctrl != next_pal.ctrl
            || w.palette.text != next_pal.text
            || w.palette.muted != next_pal.muted;
        if pal_changed {
            w.palette = next_pal;
            if ctrl_changed {
                w.brush_ctrl = GdiBrush::new(next_pal.ctrl);
            }
        }
        let lang_now = lang::current();
        let lang_changed = w.lang != lang_now;
        let new_search_font = if lang_changed {
            w.lang = lang_now;
            w.fonts = Fonts::new(w.scale, &settings.font);
            w.font_search_gdi = GdiFont::new(gfx::ui_font_family(lang_now), 9.5, w.scale);
            Some(w.font_search_gdi.0)
        } else {
            None
        };
        w.relayout(&settings);
        let new_hex_text = if !hex_focused && w.last_hex_text != cur {
            w.last_hex_text = cur.clone();
            Some((w.hex_hwnd, cur))
        } else {
            None
        };
        Some((
            w.hwnd,
            w.search_hwnd,
            w.hex_hwnd,
            lang_changed,
            new_search_font,
            new_hex_text,
            pal_changed,
            mode_changed,
            next_pal.dark,
        ))
    });

    if let Some((
        hwnd,
        search_hwnd,
        hex_hwnd,
        lang_changed,
        new_search_font,
        hex_upd,
        pal_changed,
        mode_changed,
        dark_now,
    )) = update
    {
        if mode_changed {
            apply_titlebar_theme(hwnd, dark_now, true);
        }
        if lang_changed {
            let title_w = wide_str(OsStr::new(lang::pick(WIN_TITLE)));
            let cue_w = wide_str(OsStr::new(lang::t("Buscar", "Search")));
            unsafe {
                SetWindowTextW(hwnd, title_w.as_ptr());
                if let Some(sf) = new_search_font {
                    SendMessageW(search_hwnd, WM_SETFONT, sf as WPARAM, 1);
                }
                SendMessageW(search_hwnd, EM_SETCUEBANNER, 1, cue_w.as_ptr() as LPARAM);
            }
        }
        if let Some((hh, txt)) = hex_upd {
            set_edit_text_silent(hh, &txt);
        }
        position_child_edits();
        unsafe {
            InvalidateRect(hwnd, ptr::null(), 0);
            if pal_changed || lang_changed {
                InvalidateRect(search_hwnd, ptr::null(), 1);
                InvalidateRect(hex_hwnd, ptr::null(), 1);
            }
        }
    }
}

pub fn render_page(page: usize, scale: f32) -> Bitmap {
    render_page_with(page, scale, &app::settings())
}

fn render_page_with(page: usize, scale: f32, settings: &Settings) -> Bitmap {
    let footer = version::footer();
    render_page_full(
        page,
        scale,
        settings,
        &app::consent(),
        stored_usage().as_ref(),
        &footer,
    )
}

fn render_page_full(
    page: usize,
    scale: f32,
    settings: &Settings,
    consent: &Consent,
    usage: Option<&Usage>,
    footer: &Footer,
) -> Bitmap {
    render_page_scrolled(page, scale, settings, consent, usage, footer, 0.0)
}

fn render_page_scrolled(
    page: usize,
    scale: f32,
    settings: &Settings,
    consent: &Consent,
    usage: Option<&Usage>,
    footer: &Footer,
    scroll_y: f32,
) -> Bitmap {
    let k = if scale.is_finite() {
        scale.clamp(0.5, 4.0)
    } else {
        1.0
    };
    let p = page.min(NAV_ITEMS.len() - 1);
    let startup = Startup::is_enabled();
    let w = (BASE_W * k).round() as i32;
    let h = (BASE_H * k).round() as i32;
    let fonts = Fonts::new(k, &settings.font);
    let wheel_bmp = build_wheel_bitmap(px(220.0, k) as i32);
    let edit_key_idx = 1; // "bg" (Fondo)
    let hsv = gfx::to_hsv(color_or(settings, COLOR_KEYS[edit_key_idx]));
    let mut bmp = Bitmap::new(w, h);
    {
        let mut canvas = bmp.canvas();
        let layout = compute_layout(
            &canvas,
            &fonts,
            k,
            w as f32,
            h as f32,
            p,
            "",
            settings,
            usage,
            scroll_y,
            footer,
        );
        let args = PaintArgs {
            layout: &layout,
            fonts: &fonts,
            palette: Palette::from_settings(settings),
            scale: k,
            page: p,
            query: "",
            settings,
            consent,
            usage,
            startup,
            ai_claude: false,
            ai_antigravity: false,
            edit_key_idx,
            hsv,
            wheel_bmp: &wheel_bmp,
            hover: None,
            pressed: None,
            focus: None,
            show_focus_ring: false,
            draw_edit_text: true,
            capture: None,
            capture_msg: None,
            footer,
        };
        let mut anims = Anims::new();
        anims.begin(Instant::now(), false);
        paint_all(&mut canvas, &args, &mut anims);
    }
    bmp
}

// --- Posicionamiento de los dos EDIT reales (fuera de cualquier borrow de UI) ---

/// Caja hex dentro del área visible; fuera de ella su texto se pinta en el lienzo.
fn hex_edit_visible(lo: &Layout) -> Option<Rect> {
    lo.hex_edit
        .filter(|r| r.y >= 2.0 && r.bottom() <= lo.client_h - 2.0)
}

fn position_child_edits() {
    let info = UI.with(|cell| {
        let borrow = cell.borrow();
        let w = borrow.as_ref()?;
        let hex_vis = hex_edit_visible(&w.layout);
        Some((w.hwnd, w.search_hwnd, w.layout.search_edit, w.hex_hwnd, hex_vis))
    });
    let Some((hwnd, search_hwnd, sr, hex_hwnd, hex_vis)) = info else {
        return;
    };
    unsafe {
        MoveWindow(
            search_hwnd,
            sr.x.round() as i32,
            sr.y.round() as i32,
            sr.w.round() as i32,
            sr.h.round() as i32,
            1,
        );
        if let Some(hr) = hex_vis {
            MoveWindow(
                hex_hwnd,
                hr.x.round() as i32,
                hr.y.round() as i32,
                hr.w.round() as i32,
                hr.h.round() as i32,
                1,
            );
            ShowWindow(hex_hwnd, SW_SHOWNA);
        } else {
            // Un EDIT oculto no debe conservar el foco: el teclado vuelve a la ventana.
            if GetFocus() == hex_hwnd {
                SetFocus(hwnd);
            }
            ShowWindow(hex_hwnd, SW_HIDE);
        }
    }
}

fn set_edit_text_silent(edit: HWND, text: &str) {
    with_win(|w| w.ignore_edit_events = true);
    let wtext = wide_str(OsStr::new(text));
    unsafe {
        SetWindowTextW(edit, wtext.as_ptr());
    }
    with_win(|w| w.ignore_edit_events = false);
}

fn read_edit_text(edit: HWND) -> String {
    let len = unsafe { GetWindowTextLengthW(edit) };
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; (len + 1) as usize];
    let got = unsafe { GetWindowTextW(edit, buf.as_mut_ptr(), buf.len() as i32) };
    String::from_utf16_lossy(&buf[..got.max(0) as usize])
}

// --- Ejecución de acciones fuera del borrow de UI ---

fn run_action(hwnd: HWND, action: Action) {
    match action {
        Action::None => {}
        Action::ChangeStyle(st) => {
            app::change(|s| s.style = st.to_string());
        }
        Action::ChangeMode(m) => {
            app::change(|s| s.set_mode(m));
        }
        Action::OpenDropdown(id, btn_rect) => open_dropdown(hwnd, id, btn_rect),
        Action::PickFont => pick_font(hwnd),
        Action::ChangeOpacity(op) => {
            app::change(|s| s.opacity = op);
        }
        Action::ResetLook => {
            app::reset_look();
        }
        Action::ChangeColor(key, hex) => {
            app::change(|s| s.set_color(&key, &hex));
        }
        Action::SaveFav => {
            let key = UI.with(|c| {
                c.borrow()
                    .as_ref()
                    .map(|w| COLOR_KEYS[w.edit_key_idx.min(2)])
                    .unwrap_or("bg")
            });
            app::change(|s| {
                if let Some(hex) = s.colors.get(key).cloned() {
                    if !s.favorites.contains(&hex) {
                        s.favorites.push(hex);
                        if s.favorites.len() > 24 {
                            s.favorites.remove(0);
                        }
                    }
                }
            });
        }
        Action::RemoveFav(hex) => {
            app::change(|s| s.favorites.retain(|x| x != &hex));
        }
        Action::ToggleTaskbar(v) => {
            app::change(|s| s.taskbar = v);
        }
        Action::ToggleKeepFloating(v) => {
            app::change(|s| {
                s.keep_floating = v;
                if v {
                    s.hidden = false; // activarla promete verlo
                }
            });
        }
        Action::ToggleStripColumn(v) => {
            app::change(|s| s.strip_column = v);
        }
        Action::TogglePinned(v) => {
            app::change(|s| s.pinned = v);
        }
        Action::ToggleMinimized(v) => {
            app::change(|s| s.minimized = v);
        }
        // Al menos una IA queda visible: apagar la última no hace nada.
        Action::ToggleShowClaude(v) => {
            if v || app::settings().show_gemini {
                app::change(|s| s.show_claude = v);
                crate::request_reload();
            }
            sync();
        }
        Action::ToggleShowGemini(v) => {
            if v || app::settings().show_claude {
                app::change(|s| s.show_gemini = v);
                crate::request_reload();
            }
            sync();
        }
        Action::ToggleStartup(v) => {
            let _ = Startup::set_enabled(v);
            let actual = Startup::is_enabled();
            with_win(|w| w.startup = actual);
            invalidate(hwnd);
        }
        Action::ToggleNotify(v) => {
            app::change(|s| s.notify = v);
        }
        Action::ChangeNotifyAt(i, v) => {
            app::change(|s| s.notify_at[i] = v);
        }
        Action::ToggleNotifyPace(v) => {
            app::change(|s| s.notify_pace = v);
        }
        Action::ToggleAiClaude(v) => toggle_ai_host(hwnd, ai_notice::Host::Claude, v),
        Action::ToggleAiAntigravity(v) => toggle_ai_host(hwnd, ai_notice::Host::Antigravity, v),
        Action::ToggleAiOther(v) => {
            let paths = Paths::resolve();
            if v {
                let pal = Palette::from_settings(&app::settings());
                let file = ai_notice::shared_file(&paths);
                if !dialog::ask(hwnd, &dialog::ai_other(&file), pal) {
                    invalidate(hwnd);
                    return;
                }
            }
            let mut c = app::consent();
            c.share_file = v;
            app::set_consent(c);
            if v && !copy_to_clipboard(hwnd, &ai_notice::shared_rule(&paths, lang::current())) {
                let pal = Palette::from_settings(&app::settings());
                dialog::ask(hwnd, &dialog::ai_copy_failed(), pal);
            }
            invalidate(hwnd);
        }
        Action::ToggleAiAdvice(v) => {
            app::change(|s| s.ai_advice = v);
        }
        Action::ToggleAiDirect(v) => {
            if v {
                let pal = Palette::from_settings(&app::settings());
                if !dialog::ask(hwnd, &dialog::ai_handoff(), pal) {
                    invalidate(hwnd);
                    return;
                }
            }
            let mut c = app::consent();
            c.handoff = v;
            app::set_consent(c);
            invalidate(hwnd);
        }
        Action::ToggleAiChange(v) => {
            app::change(|s| s.ai_change = v);
        }
        Action::ToggleCheckUpdates(v) => {
            app::change(|s| s.check_updates = v);
            if v {
                crate::request_refresh(false);
            }
        }
        Action::OpenReleases => open_releases(hwnd),
        Action::CheckNow => version::check_now(widget::hwnd()),
        Action::StartUpdate => version::start_update(widget::hwnd()),
        Action::StartCapture(i) => {
            unsafe {
                SetFocus(hwnd);
            }
            widget::suspend_hotkeys();
            with_win(|w| {
                w.capture = Some(i);
                w.capture_msg = None;
                w.focus = Some(FocusId::Row(RowId::Hotkey(i)));
            });
            invalidate(hwnd);
        }
        Action::ClearHotkey(i) => {
            let had = app::settings().hotkeys[i].is_some();
            if had {
                app::change(|s| s.hotkeys[i] = None);
            }
            if !end_capture(hwnd) && had {
                widget::apply_hotkeys();
                invalidate(hwnd);
            }
        }
        Action::ToggleAccount(v) => {
            let mut c = app::consent();
            c.account = v;
            app::set_consent(c);
            invalidate(hwnd);
        }
        Action::TogglePlan(v) => {
            if v {
                let paths = Paths::resolve();
                let pal = Palette::from_settings(&app::settings());
                if !dialog::ask(hwnd, &dialog::plan(&paths), pal) {
                    invalidate(hwnd);
                    return;
                }
            }
            let mut c = app::consent();
            c.plan = v;
            app::set_consent(c);
            invalidate(hwnd);
        }
        Action::ToggleGemini(v) => {
            if v {
                let paths = Paths::resolve();
                let pal = Palette::from_settings(&app::settings());
                if !dialog::ask(hwnd, &dialog::gemini(&paths), pal) {
                    invalidate(hwnd);
                    return;
                }
            }
            let mut c = app::consent();
            c.gemini = v;
            app::set_consent(c);
            invalidate(hwnd);
        }
        Action::ToggleNames(v) => {
            if v {
                let pal = Palette::from_settings(&app::settings());
                if !dialog::ask(hwnd, &dialog::names(), pal) {
                    invalidate(hwnd);
                    return;
                }
            }
            let mut c = app::consent();
            c.names = v;
            app::set_consent(c);
            if !v {
                let cleaned = stored_usage().map(|u| sanitize_usage(u, false));
                set_usage(cleaned);
            }
            invalidate(hwnd);
        }
        Action::Revoke => {
            let pal = Palette::from_settings(&app::settings());
            if dialog::ask(hwnd, &dialog::revoke(), pal) {
                app::revoke();
                unsafe {
                    DestroyWindow(hwnd);
                }
            }
        }
        Action::CloseWindow => unsafe {
            DestroyWindow(hwnd);
        },
        Action::FocusEdit(edit) => unsafe {
            SetFocus(edit);
        },
        Action::FocusMain => unsafe {
            SetFocus(hwnd);
        },
        Action::ClearSearchAndSelect(p) => {
            let search_hwnd = UI.with(|cell| cell.borrow().as_ref().map(|w| w.search_hwnd));
            if let Some(sh) = search_hwnd {
                set_edit_text_silent(sh, "");
            }
            let settings = app::settings();
            with_win(|w| {
                w.query.clear();
                w.page = p.min(NAV_ITEMS.len() - 1);
                w.scroll_y = 0.0;
                if w.page == PAGE_WINDOW {
                    w.startup = Startup::is_enabled();
                } else if w.page == PAGE_INTEGRATIONS {
                    let paths = Paths::resolve();
                    w.ai_claude = ai_notice::is_enabled(&paths, ai_notice::Host::Claude);
                    w.ai_antigravity = ai_notice::is_enabled(&paths, ai_notice::Host::Antigravity);
                }
                w.relayout(&settings);
            });
            position_child_edits();
            invalidate(hwnd);
        }
    }
}

fn toggle_ai_host(hwnd: HWND, host: ai_notice::Host, on: bool) {
    let paths = Paths::resolve();
    let pal = Palette::from_settings(&app::settings());
    if on && !dialog::ask(hwnd, &dialog::ai_notice(&paths, host), pal) {
        invalidate(hwnd);
        return;
    }
    let res = if on {
        std::env::current_exe().and_then(|exe| ai_notice::set_enabled(&paths, host, true, &exe))
    } else {
        ai_notice::set_enabled(&paths, host, false, std::path::Path::new(""))
    };
    if let Err(err) = res {
        let file = ai_notice::config_file(&paths, host);
        dialog::ask(hwnd, &dialog::ai_notice_failed(&file, &err), pal);
    }
    let claude = ai_notice::is_enabled(&paths, ai_notice::Host::Claude);
    let antigravity = ai_notice::is_enabled(&paths, ai_notice::Host::Antigravity);
    with_win(|w| {
        w.ai_claude = claude;
        w.ai_antigravity = antigravity;
    });
    invalidate(hwnd);
}

fn copy_to_clipboard(hwnd: HWND, text: &str) -> bool {
    const CF_UNICODETEXT: u32 = 13;
    let wide = wide_str(OsStr::new(text));
    let bytes = wide.len() * size_of::<u16>();
    unsafe {
        // Reserva y rellena antes de abrir o vaciar el portapapeles para no dejarlo vacío si falla.
        let hmem = GlobalAlloc(GMEM_MOVEABLE, bytes);
        if hmem.is_null() {
            return false;
        }
        let dst = GlobalLock(hmem) as *mut u16;
        if dst.is_null() {
            GlobalFree(hmem);
            return false;
        }
        ptr::copy_nonoverlapping(wide.as_ptr(), dst, wide.len());
        GlobalUnlock(hmem);

        let mut opened = false;
        for attempt in 0..5 {
            if OpenClipboard(hwnd) != 0 {
                opened = true;
                break;
            }
            if attempt < 4 {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }
        if !opened {
            GlobalFree(hmem);
            return false;
        }
        let ok = EmptyClipboard() != 0 && !SetClipboardData(CF_UNICODETEXT, hmem).is_null();
        if !ok {
            GlobalFree(hmem);
        }
        CloseClipboard();
        ok
    }
}

/// Desplegable genérico con menú temático (usado por Tema e Idioma).
fn show_dropdown_items(hwnd: HWND, btn_rect: Rect, items: &[MenuItem]) -> Option<usize> {
    let scale = UI.with(|c| c.borrow().as_ref().map(|w| w.scale).unwrap_or(1.0));
    let palette = dropdown_palette(&app::settings());
    let mut tl = POINT {
        x: btn_rect.x.round() as i32,
        y: btn_rect.y.round() as i32,
    };
    let mut br = POINT {
        x: btn_rect.right().round() as i32,
        y: btn_rect.bottom().round() as i32,
    };
    unsafe {
        ClientToScreen(hwnd, &mut tl);
        ClientToScreen(hwnd, &mut br);
    }
    let anchor = PopupAnchor {
        x: tl.x,
        y: br.y + px(4.0, scale).round() as i32,
        flags: TPM_LEFTALIGN | TPM_TOPALIGN | TPM_VERTICAL,
        exclude: Some(RECT {
            left: tl.x,
            top: tl.y,
            right: br.x,
            bottom: br.y,
        }),
    };
    let cmd = menu::show_popup(
        hwnd,
        items,
        &palette,
        anchor,
        Some(btn_rect.w.round() as i32),
    )?;
    Some((cmd - 1) as usize)
}

fn open_dropdown(hwnd: HWND, id: RowId, btn_rect: Rect) {
    match id {
        RowId::Theme => {
            let items = theme_dropdown_items(&app::settings());
            if let Some(idx) = show_dropdown_items(hwnd, btn_rect, &items) {
                if let Some(&(id, _)) = THEMES.get(idx) {
                    app::change(|s| s.set_theme(id));
                }
            }
        }
        RowId::Language => {
            let cur = app::settings().language;
            let is_auto = cur == "auto" || lang::from_code(&cur).is_none();
            let mut items: Vec<MenuItem> = Vec::with_capacity(1 + lang::LANGUAGES.len());
            items.push(MenuItem::Action {
                id: 1,
                label: lang::t("Automático", "Automatic").to_string(),
                icon: None,
                checked: is_auto,
                disabled: false,
                swatch: None,
            });
            for (i, info) in lang::LANGUAGES.iter().enumerate() {
                items.push(MenuItem::Action {
                    id: (i + 2) as u32,
                    label: info.native.to_string(),
                    icon: None,
                    checked: cur == info.code,
                    disabled: false,
                    swatch: None,
                });
            }
            if let Some(idx) = show_dropdown_items(hwnd, btn_rect, &items) {
                let code = if idx == 0 {
                    "auto"
                } else {
                    lang::LANGUAGES[idx - 1].code
                };
                if cur != code {
                    lang::apply(code);
                    app::change(|s| s.language = code.to_string());
                    crate::request_reload();
                }
            }
        }
        _ => {}
    }
}

fn pick_font(hwnd: HWND) {
    let cur = app::settings();
    let dc = unsafe { GetDC(hwnd) };
    let log_py = if !dc.is_null() {
        let v = unsafe { GetDeviceCaps(dc, LOGPIXELSY as i32) };
        unsafe {
            ReleaseDC(hwnd, dc);
        }
        if v > 0 { v } else { 96 }
    } else {
        96
    };

    let mut lf: LOGFONTW = unsafe { zeroed() };
    lf.lfHeight = -((cur.font_size * log_py as f32 / 72.0).round() as i32);
    lf.lfWeight = FW_NORMAL as i32;
    lf.lfCharSet = DEFAULT_CHARSET as u8;
    for (dst, ch) in lf.lfFaceName.iter_mut().take(31).zip(cur.font.encode_utf16()) {
        *dst = ch;
    }

    let mut cf: CHOOSEFONTW = unsafe { zeroed() };
    cf.lStructSize = size_of::<CHOOSEFONTW>() as u32;
    cf.hwndOwner = hwnd;
    cf.lpLogFont = &mut lf;
    cf.iPointSize = (cur.font_size * 10.0).round() as i32;
    cf.Flags = CF_INITTOLOGFONTSTRUCT
        | CF_SCREENFONTS
        | CF_FORCEFONTEXIST
        | CF_NOSCRIPTSEL
        | CF_TTONLY
        | CF_NOVERTFONTS;

    let ok = unsafe { ChooseFontW(&mut cf) };
    if ok != 0 {
        let end = lf
            .lfFaceName
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(lf.lfFaceName.len());
        let name = String::from_utf16_lossy(&lf.lfFaceName[..end]);
        let pt = (cf.iPointSize as f32 / 10.0).round().clamp(6.0, 48.0);
        if !name.is_empty() {
            app::change(|s| {
                s.font = name;
                s.font_size = pt;
            });
        }
    }
}

fn apply_hex_from_edit(hwnd: HWND) {
    let hex_hwnd = UI.with(|cell| cell.borrow().as_ref().map(|w| w.hex_hwnd));
    let Some(hex_hwnd) = hex_hwnd else {
        return;
    };
    let raw = read_edit_text(hex_hwnd);
    if let Some(valid) = normalize_hex(&raw) {
        let key = UI.with(|cell| {
            cell.borrow()
                .as_ref()
                .map(|w| COLOR_KEYS[w.edit_key_idx.min(2)])
                .unwrap_or("bg")
        });
        let changed = app::settings()
            .colors
            .get(key)
            .is_none_or(|cur| cur != &valid);
        if changed {
            app::change(|s| s.set_color(key, &valid));
        }
        sync();
    } else {
        // Texto inválido: restaura el color vigente.
        let cur = UI.with(|cell| {
            let b = cell.borrow();
            let key = b
                .as_ref()
                .map(|w| COLOR_KEYS[w.edit_key_idx.min(2)])
                .unwrap_or("bg");
            app::settings()
                .colors
                .get(key)
                .cloned()
                .unwrap_or_else(|| "#000000".to_string())
        });
        with_win(|w| w.last_hex_text = cur.clone());
        set_edit_text_silent(hex_hwnd, &cur);
        invalidate(hwnd);
    }
}

// --- Captura de atajos ---

#[derive(Clone, Debug, PartialEq, Eq)]
enum CaptureOutcome {
    Accept(Hotkey),
    Error(String),
}

/// Decide, a partir de la tecla pulsada y los atajos actuales, si se acepta o qué error mostrar.
fn evaluate_capture(
    idx: usize,
    mods: u32,
    vk: u16,
    current: &[Option<Hotkey>; hotkeys::COUNT],
) -> CaptureOutcome {
    let hk = match Hotkey::check(mods, vk) {
        Ok(h) => h,
        Err(e) => return CaptureOutcome::Error(e.message().to_string()),
    };
    for (other, &existing) in current.iter().enumerate() {
        if other != idx && existing == Some(hk) {
            let title = lang::pick(row_spec(RowId::Hotkey(other)).title);
            return CaptureOutcome::Error(tr!(
                "Ya la usas en «{}».",
                "Already used for \"{}\".",
                title
            ));
        }
    }
    CaptureOutcome::Accept(hk)
}

/// Termina la captura si estaba activa, vuelve a registrar atajos y repinta si `hwnd` no es nulo.
fn end_capture(hwnd: HWND) -> bool {
    let had = UI.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let Some(w) = borrow.as_mut() else {
            return false;
        };
        if w.capture.take().is_some() {
            w.capture_msg = None;
            true
        } else {
            false
        }
    });
    if had {
        widget::apply_hotkeys();
        if !hwnd.is_null() {
            invalidate(hwnd);
        }
    }
    had
}

fn current_mods() -> (u32, bool) {
    let down = |vk: u16| unsafe { GetKeyState(vk as i32) < 0 };
    let mut mods = 0u32;
    if down(VK_CONTROL) {
        mods |= MOD_CONTROL;
    }
    if down(VK_MENU) {
        mods |= MOD_ALT;
    }
    if down(VK_SHIFT) {
        mods |= MOD_SHIFT;
    }
    let win = down(VK_LWIN) || down(VK_RWIN);
    (mods, win)
}

fn is_modifier_vk(vk: u16) -> bool {
    matches!(
        vk,
        VK_CONTROL
            | VK_LCONTROL
            | VK_RCONTROL
            | VK_MENU
            | VK_LMENU
            | VK_RMENU
            | VK_SHIFT
            | VK_LSHIFT
            | VK_RSHIFT
            | VK_LWIN
            | VK_RWIN
    )
}

/// Atiende teclas mientras se captura un atajo; devuelve Some(LRESULT) si consumió el mensaje.
fn handle_capture_key(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    let idx = UI.with(|cell| cell.borrow().as_ref().and_then(|w| w.capture))?;
    // Ignora auto-repetición (bit 30 de lParam).
    if (lparam & (1 << 30)) != 0 {
        return Some(0);
    }
    let vk = (wparam & 0xFFFF) as u16;
    let (mods, win) = current_mods();

    if vk == VK_ESCAPE && mods == 0 && !win {
        end_capture(hwnd);
        return Some(0);
    }
    if vk == VK_TAB && (mods & (MOD_CONTROL | MOD_ALT)) == 0 && !win {
        end_capture(hwnd);
        handle_tab(hwnd, (mods & MOD_SHIFT) != 0);
        return Some(0);
    }
    if (vk == VK_DELETE || vk == VK_BACK) && mods == 0 && !win {
        run_action(hwnd, Action::ClearHotkey(idx));
        return Some(0);
    }
    if is_modifier_vk(vk) {
        return Some(0);
    }
    // Alt+F4 y Alt+Espacio pasan a DefWindowProcW como siempre.
    if mods == MOD_ALT && !win && (vk == VK_F4 || vk == VK_SPACE) {
        return Some(unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) });
    }
    if win {
        with_win(|w| {
            w.capture_msg = Some(
                lang::t(
                    "Las combinaciones con Win son de Windows.",
                    "Shortcuts with Win are reserved by Windows.",
                )
                .to_string(),
            );
        });
        invalidate(hwnd);
        return Some(0);
    }

    let current = app::settings().hotkeys;
    match evaluate_capture(idx, mods, vk, &current) {
        CaptureOutcome::Error(err) => {
            with_win(|w| w.capture_msg = Some(err));
            invalidate(hwnd);
        }
        CaptureOutcome::Accept(hk) => {
            if hotkeys::is_free(hwnd, hk) {
                app::change(|s| s.hotkeys[idx] = Some(hk));
                end_capture(hwnd);
            } else {
                with_win(|w| {
                    w.capture_msg = Some(
                        lang::t(
                            "Ya la usa otro programa. Prueba con otra.",
                            "Already used by another app. Try another.",
                        )
                        .to_string(),
                    );
                });
                invalidate(hwnd);
            }
        }
    }
    Some(0)
}

// --- Lógica de teclado y ratón ---

/// Ajusta el foco tras un cambio de estado del pie sin saltar nunca a Cerrar por accidente.
fn reconcile_focus(
    prev: Option<FocusId>,
    tab_order: &[(FocusId, Option<Rect>)],
) -> Option<FocusId> {
    let f = prev?;
    if tab_order.iter().any(|(id, _)| *id == f) {
        return Some(f);
    }
    if f == FocusId::CheckNow && tab_order.iter().any(|(id, _)| *id == FocusId::UpdateBtn) {
        return Some(FocusId::UpdateBtn);
    }
    None
}

fn handle_escape(hwnd: HWND) {
    let has_query = UI.with(|cell| {
        cell.borrow()
            .as_ref()
            .is_some_and(|w| !w.query.is_empty())
    });
    if has_query {
        let page = UI.with(|cell| {
            cell.borrow()
                .as_ref()
                .map(|w| w.page)
                .unwrap_or(PAGE_APPEARANCE)
        });
        run_action(hwnd, Action::ClearSearchAndSelect(page));
    } else {
        run_action(hwnd, Action::CloseWindow);
    }
}

fn handle_tab(hwnd: HWND, backward: bool) {
    let settings = app::settings();
    let next_action = UI.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let w = borrow.as_mut()?;
        let order = &w.layout.tab_order;
        if order.is_empty() {
            return None;
        }
        let idx = w
            .focus
            .and_then(|f| order.iter().position(|(id, _)| *id == f));
        let next_idx = match (idx, backward) {
            (None, false) => 0,
            (None, true) => order.len() - 1,
            (Some(i), false) => (i + 1) % order.len(),
            (Some(0), true) => order.len() - 1,
            (Some(i), true) => i - 1,
        };
        let next_id = order[next_idx].0;
        w.focus = Some(next_id);
        w.show_focus_ring = true;
        w.ensure_focus_visible(next_id, &settings);
        let act = match next_id {
            FocusId::Search => Action::FocusEdit(w.search_hwnd),
            FocusId::Hex => Action::FocusEdit(w.hex_hwnd),
            _ => Action::FocusMain,
        };
        Some(act)
    });
    if let Some(act) = next_action {
        position_child_edits();
        run_action(hwnd, act);
        invalidate(hwnd);
    }
}

fn handle_keydown(hwnd: HWND, vk: u16) {
    match vk {
        VK_ESCAPE => handle_escape(hwnd),
        VK_TAB => {
            let shift = unsafe { GetKeyState(VK_SHIFT as i32) } < 0;
            handle_tab(hwnd, shift);
        }
        VK_SPACE | VK_RETURN => {
            let settings = app::settings();
            let consent = app::consent();
            let act = UI.with(|cell| {
                let mut borrow = cell.borrow_mut();
                let Some(w) = borrow.as_mut() else {
                    return Action::None;
                };
                let Some(f) = w.focus else {
                    return Action::None;
                };
                match f {
                    FocusId::Nav(i) => Action::ClearSearchAndSelect(i),
                    FocusId::NewVersion => Action::OpenReleases,
                    FocusId::CheckNow if w.footer != Footer::Checking => Action::CheckNow,
                    FocusId::UpdateBtn => Action::StartUpdate,
                    FocusId::Close => Action::CloseWindow,
                    FocusId::Row(id) => activate_row_key(w, id, &settings, &consent),
                    _ => Action::None,
                }
            });
            run_action(hwnd, act);
        }
        VK_DELETE | VK_BACK => {
            let act = UI.with(|cell| match cell.borrow().as_ref().and_then(|w| w.focus) {
                Some(FocusId::Row(RowId::Hotkey(i))) => Action::ClearHotkey(i),
                _ => Action::None,
            });
            run_action(hwnd, act);
        }
        VK_LEFT | VK_RIGHT => {
            let delta = if vk == VK_LEFT { -1 } else { 1 };
            let settings = app::settings();
            let (need_sync, act) = UI.with(|cell| {
                let mut borrow = cell.borrow_mut();
                let Some(w) = borrow.as_mut() else {
                    return (false, Action::None);
                };
                match w.focus {
                    Some(FocusId::Row(id @ (RowId::Style | RowId::Mode | RowId::ColorTarget))) => {
                        let max = seg_count(id).unwrap_or(1) as i32 - 1;
                        let cur = match id {
                            RowId::Style => style_idx(&settings.style) as i32,
                            RowId::Mode => mode_idx(&settings.mode) as i32,
                            _ => w.edit_key_idx as i32,
                        };
                        let next = (cur + delta).clamp(0, max) as usize;
                        if next == cur as usize {
                            (false, Action::None)
                        } else {
                            match id {
                                RowId::Style => (false, Action::ChangeStyle(STYLE_VALUES[next])),
                                RowId::Mode => (false, Action::ChangeMode(MODE_VALUES[next])),
                                _ => {
                                    w.edit_key_idx = next;
                                    w.last_hex = None;
                                    (true, Action::None)
                                }
                            }
                        }
                    }
                    Some(FocusId::Row(
                        id @ (RowId::Opacity | RowId::NotifyFirst | RowId::NotifySecond),
                    )) => {
                        let cur = slider_step(id, &settings);
                        let next = (cur + delta).clamp(0, slider_max(id));
                        let act = if next == cur {
                            Action::None
                        } else {
                            slider_action(id, next)
                        };
                        (false, act)
                    }
                    _ => (false, Action::None),
                }
            });
            if need_sync {
                sync();
            } else {
                run_action(hwnd, act);
            }
        }
        VK_UP | VK_DOWN | VK_PRIOR | VK_NEXT | VK_HOME | VK_END => {
            let settings = app::settings();
            let moved = UI.with(|cell| {
                let mut borrow = cell.borrow_mut();
                let Some(w) = borrow.as_mut() else {
                    return false;
                };
                let step = px(48.0, w.scale);
                let page_step = (w.layout.client_h - px(64.0, w.scale)).max(step);
                let next = match vk {
                    VK_UP => w.scroll_y - step,
                    VK_DOWN => w.scroll_y + step,
                    VK_PRIOR => w.scroll_y - page_step,
                    VK_NEXT => w.scroll_y + page_step,
                    VK_HOME => 0.0,
                    VK_END => w.layout.max_scroll,
                    _ => w.scroll_y,
                }
                .clamp(0.0, w.layout.max_scroll);
                if (next - w.scroll_y).abs() > 0.5 {
                    w.scroll_y = next;
                    w.relayout(&settings);
                    true
                } else {
                    false
                }
            });
            if moved {
                position_child_edits();
                invalidate(hwnd);
            }
        }
        _ => {}
    }
}

fn activate_row_key(w: &SettingsWin, id: RowId, settings: &Settings, consent: &Consent) -> Action {
    match id {
        RowId::Theme | RowId::Language => find_row_ctrl_rect(&w.layout, id)
            .map(|r| Action::OpenDropdown(id, r))
            .unwrap_or(Action::None),
        RowId::Font => Action::PickFont,
        RowId::ResetLook => Action::ResetLook,
        RowId::Favorites => Action::SaveFav,
        RowId::Taskbar => Action::ToggleTaskbar(!settings.taskbar),
        RowId::KeepFloating => Action::ToggleKeepFloating(!settings.keep_floating),
        RowId::StripColumn => Action::ToggleStripColumn(!settings.strip_column),
        RowId::Pinned => Action::TogglePinned(!settings.pinned),
        RowId::Minimized => Action::ToggleMinimized(!settings.minimized),
        RowId::ShowClaude => Action::ToggleShowClaude(!settings.show_claude),
        RowId::ShowGemini => Action::ToggleShowGemini(!settings.show_gemini),
        RowId::Startup => Action::ToggleStartup(!w.startup),
        RowId::Notify => Action::ToggleNotify(!settings.notify),
        RowId::NotifyPace => Action::ToggleNotifyPace(!settings.notify_pace),
        RowId::AiClaude => Action::ToggleAiClaude(!w.ai_claude),
        RowId::AiAntigravity => Action::ToggleAiAntigravity(!w.ai_antigravity),
        RowId::AiOther => Action::ToggleAiOther(!consent.share_file),
        RowId::AiAdvice => Action::ToggleAiAdvice(!settings.ai_advice),
        RowId::AiDirect => Action::ToggleAiDirect(!consent.handoff),
        RowId::AiChange => Action::ToggleAiChange(!settings.ai_change),
        RowId::CheckUpdates => Action::ToggleCheckUpdates(!settings.check_updates),
        RowId::Hotkey(i) => Action::StartCapture(i),
        RowId::Account => Action::ToggleAccount(!consent.account),
        RowId::Plan => Action::TogglePlan(!consent.plan),
        RowId::Gemini => Action::ToggleGemini(!consent.gemini),
        RowId::Names => Action::ToggleNames(!consent.names),
        RowId::Revoke => Action::Revoke,
        _ => Action::None,
    }
}

fn find_row_ctrl_rect(lo: &Layout, target: RowId) -> Option<Rect> {
    lo.blocks.iter().find_map(|b| match b {
        Block::Row { id, ctrl_rect, .. } if *id == target => Some(*ctrl_rect),
        _ => None,
    })
}

fn update_drag(w: &mut SettingsWin, x: f32, y: f32, settings: &Settings) -> Action {
    match w.drag {
        Some(DragTarget::Slider(id)) => {
            if let Some(&(_, sr)) = w.layout.sliders.iter().find(|&&(r, _)| r == id) {
                let pad = px(9.0, w.scale);
                let frac = ((x - (sr.x + pad)) / (sr.w - 2.0 * pad).max(1.0)).clamp(0.0, 1.0);
                let step = (frac * slider_max(id) as f32).round() as i32;
                if step != slider_step(id, settings) {
                    return slider_action(id, step);
                }
            }
            Action::None
        }
        Some(DragTarget::Wheel) => {
            if let Some(wr) = w.layout.wheel_rect {
                let m = px(10.0, w.scale);
                let r = (wr.w - 2.0 * m) as f64 / 2.0;
                let dx = x as f64 - (wr.x + m) as f64 - r;
                let dy = y as f64 - (wr.y + m) as f64 - r;
                let h = ((-dy).atan2(dx).to_degrees() + 360.0).rem_euclid(360.0);
                let s = ((dx * dx + dy * dy).sqrt() / r).min(1.0);
                w.hsv.0 = h;
                w.hsv.1 = s;
                let hex = gfx::to_hex(gfx::from_hsv(w.hsv.0, w.hsv.1, w.hsv.2));
                w.last_hex = Some(hex.clone());
                let key = COLOR_KEYS[w.edit_key_idx.min(2)].to_string();
                return Action::ChangeColor(key, hex);
            }
            Action::None
        }
        Some(DragTarget::Bright) => {
            if let Some(br) = w.layout.bright_rect {
                let pad = px(4.0, w.scale);
                let v = 1.0 - ((y - (br.y + pad)) / (br.h - 2.0 * pad).max(1.0)).clamp(0.0, 1.0) as f64;
                w.hsv.2 = v;
                let hex = gfx::to_hex(gfx::from_hsv(w.hsv.0, w.hsv.1, w.hsv.2));
                w.last_hex = Some(hex.clone());
                let key = COLOR_KEYS[w.edit_key_idx.min(2)].to_string();
                return Action::ChangeColor(key, hex);
            }
            Action::None
        }
        Some(DragTarget::Scroll { grab_offset }) => {
            if let (Some(track), Some(thumb)) = (w.layout.scroll_track, w.layout.scroll_thumb) {
                let avail = (track.h - thumb.h).max(1.0);
                let frac = ((y - grab_offset - track.y) / avail).clamp(0.0, 1.0);
                let next = frac * w.layout.max_scroll;
                if (next - w.scroll_y).abs() > 0.5 {
                    w.scroll_y = next;
                    w.relayout(settings);
                }
            }
            Action::None
        }
        Some(DragTarget::Press(_)) | None => Action::None,
    }
}

fn handle_lbutton_down(hwnd: HWND, x: f32, y: f32, prev_cap: Option<usize>) {
    // Antes de cambiar el color editado, la caja hex pierde el foco: EN_KILLFOCUS aplica su texto con el índice anterior.
    let focus = unsafe { GetFocus() };
    if !focus.is_null() && UI.with(|cell| cell.borrow().as_ref().is_some_and(|w| w.hex_hwnd == focus)) {
        unsafe {
            SetFocus(hwnd);
        }
    }
    let settings = app::settings();
    let consent = app::consent();
    let (capture, focus_edit, focus_main, need_sync, scrolled, need_inv, act) = UI.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let Some(w) = borrow.as_mut() else {
            return (false, None, false, false, false, false, Action::None);
        };
        let hit = w.hit_test(x, y);
        w.show_focus_ring = false;
        match hit {
            Some(HitTarget::SearchBox) => {
                w.focus = Some(FocusId::Search);
                (false, Some(w.search_hwnd), false, false, false, false, Action::None)
            }
            Some(HitTarget::HexBox) => {
                w.focus = Some(FocusId::Hex);
                let prev = w.scroll_y;
                w.ensure_focus_visible(FocusId::Hex, &settings);
                let scrolled = (w.scroll_y - prev).abs() > 0.5;
                (false, Some(w.hex_hwnd), false, false, scrolled, false, Action::None)
            }
            Some(HitTarget::Nav(i)) => {
                w.focus = Some(FocusId::Nav(i));
                (false, None, true, false, false, false, Action::ClearSearchAndSelect(i))
            }
            Some(HitTarget::NewVersion) => {
                w.focus = Some(FocusId::NewVersion);
                w.hover = Some(HitTarget::NewVersion);
                w.drag = Some(DragTarget::Press(HitTarget::NewVersion));
                (true, None, true, false, false, true, Action::None)
            }
            Some(HitTarget::CheckNow) => {
                w.focus = Some(FocusId::CheckNow);
                w.hover = Some(HitTarget::CheckNow);
                w.drag = Some(DragTarget::Press(HitTarget::CheckNow));
                (true, None, true, false, false, true, Action::None)
            }
            Some(HitTarget::UpdateBtn) => {
                w.focus = Some(FocusId::UpdateBtn);
                w.hover = Some(HitTarget::UpdateBtn);
                w.drag = Some(DragTarget::Press(HitTarget::UpdateBtn));
                (true, None, true, false, false, true, Action::None)
            }
            Some(HitTarget::Close) => {
                w.focus = Some(FocusId::Close);
                w.hover = Some(HitTarget::Close);
                w.drag = Some(DragTarget::Press(HitTarget::Close));
                (true, None, false, false, false, true, Action::None)
            }
            Some(HitTarget::Seg(id, i)) => {
                w.focus = Some(FocusId::Row(id));
                match id {
                    RowId::Style => {
                        let target = STYLE_VALUES[i.min(STYLE_VALUES.len() - 1)];
                        let act = if settings.style != target {
                            Action::ChangeStyle(target)
                        } else {
                            Action::None
                        };
                        (false, None, true, false, false, false, act)
                    }
                    RowId::Mode => {
                        let target = MODE_VALUES[i.min(MODE_VALUES.len() - 1)];
                        let act = if settings.mode != target {
                            Action::ChangeMode(target)
                        } else {
                            Action::None
                        };
                        (false, None, true, false, false, false, act)
                    }
                    RowId::ColorTarget => {
                        let changed = w.edit_key_idx != i;
                        if changed {
                            w.edit_key_idx = i;
                            w.last_hex = None;
                        }
                        (false, None, true, changed, false, false, Action::None)
                    }
                    _ => (false, None, true, false, false, false, Action::None),
                }
            }
            Some(HitTarget::DropBtn(id)) => {
                w.focus = Some(FocusId::Row(id));
                let act = find_row_ctrl_rect(&w.layout, id)
                    .map(|r| Action::OpenDropdown(id, r))
                    .unwrap_or(Action::None);
                (false, None, true, false, false, false, act)
            }
            Some(HitTarget::FontBtn) => {
                w.focus = Some(FocusId::Row(RowId::Font));
                (false, None, true, false, false, false, Action::PickFont)
            }
            Some(HitTarget::Slider(id)) => {
                w.focus = Some(FocusId::Row(id));
                w.drag = Some(DragTarget::Slider(id));
                let act = update_drag(w, x, y, &settings);
                (true, None, true, false, false, false, act)
            }
            Some(HitTarget::ResetBtn) => {
                w.focus = Some(FocusId::Row(RowId::ResetLook));
                w.hover = Some(HitTarget::ResetBtn);
                w.drag = Some(DragTarget::Press(HitTarget::ResetBtn));
                (true, None, true, false, false, true, Action::None)
            }
            Some(HitTarget::Wheel) => {
                w.drag = Some(DragTarget::Wheel);
                let act = update_drag(w, x, y, &settings);
                (true, None, true, false, false, false, act)
            }
            Some(HitTarget::Bright) => {
                w.drag = Some(DragTarget::Bright);
                let act = update_drag(w, x, y, &settings);
                (true, None, true, false, false, false, act)
            }
            Some(HitTarget::SaveFavBtn) => {
                w.focus = Some(FocusId::Row(RowId::Favorites));
                w.hover = Some(HitTarget::SaveFavBtn);
                w.drag = Some(DragTarget::Press(HitTarget::SaveFavBtn));
                (true, None, true, false, false, true, Action::None)
            }
            Some(HitTarget::FavCell(i)) => {
                let act = w.layout.fav_cells.get(i).map_or(Action::None, |(_, hex)| {
                    let key = COLOR_KEYS[w.edit_key_idx.min(2)].to_string();
                    Action::ChangeColor(key, hex.clone())
                });
                (false, None, true, false, false, false, act)
            }
            Some(HitTarget::Toggle(id)) => {
                w.focus = Some(FocusId::Row(id));
                let act = activate_row_key(w, id, &settings, &consent);
                (false, None, true, false, false, false, act)
            }
            Some(HitTarget::HotkeyClear(i)) if prev_cap != Some(i) => {
                w.focus = Some(FocusId::Row(RowId::Hotkey(i)));
                (false, None, true, false, false, false, Action::ClearHotkey(i))
            }
            Some(HitTarget::HotkeyBox(i) | HitTarget::HotkeyClear(i)) => {
                w.focus = Some(FocusId::Row(RowId::Hotkey(i)));
                (false, None, false, false, false, false, Action::StartCapture(i))
            }
            Some(HitTarget::RevokeBtn) => {
                w.focus = Some(FocusId::Row(RowId::Revoke));
                w.hover = Some(HitTarget::RevokeBtn);
                w.drag = Some(DragTarget::Press(HitTarget::RevokeBtn));
                (true, None, true, false, false, true, Action::None)
            }
            Some(HitTarget::ScrollThumb) => {
                let offset = w
                    .layout
                    .scroll_thumb
                    .map(|t| y - t.y)
                    .unwrap_or(0.0);
                w.drag = Some(DragTarget::Scroll {
                    grab_offset: offset,
                });
                (true, None, true, false, false, false, Action::None)
            }
            Some(HitTarget::ScrollTrack) => {
                if let (Some(track), Some(thumb)) = (w.layout.scroll_track, w.layout.scroll_thumb) {
                    let avail = (track.h - thumb.h).max(1.0);
                    let frac = ((y - thumb.h / 2.0 - track.y) / avail).clamp(0.0, 1.0);
                    w.scroll_y = frac * w.layout.max_scroll;
                    w.relayout(&settings);
                    let offset = w
                        .layout
                        .scroll_thumb
                        .map(|t| y - t.y)
                        .unwrap_or(0.0);
                    w.drag = Some(DragTarget::Scroll {
                        grab_offset: offset,
                    });
                    (true, None, true, false, true, false, Action::None)
                } else {
                    (false, None, true, false, false, false, Action::None)
                }
            }
            None => (false, None, true, false, false, false, Action::None),
        }
    });

    if let Some(edit) = focus_edit {
        unsafe {
            SetFocus(edit);
        }
    } else if focus_main {
        unsafe {
            SetFocus(hwnd);
        }
    }
    if capture {
        unsafe {
            SetCapture(hwnd);
        }
    }
    if scrolled {
        position_child_edits();
        invalidate(hwnd);
    } else if need_inv {
        invalidate(hwnd);
    }
    if need_sync {
        sync();
    }
    run_action(hwnd, act);
}

fn handle_mouse_move(hwnd: HWND, x: f32, y: f32) {
    let settings = app::settings();
    let (start_track, scroll_moved, hover_changed, act) = UI.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let Some(w) = borrow.as_mut() else {
            return (false, false, false, Action::None);
        };
        let need_track = !w.tracking_mouse;
        if need_track {
            w.tracking_mouse = true;
        }
        if let Some(DragTarget::Press(target)) = w.drag {
            let next_hover = if w.hit_test(x, y) == Some(target) {
                Some(target)
            } else {
                None
            };
            let changed = next_hover != w.hover;
            w.hover = next_hover;
            return (need_track, false, changed, Action::None);
        }
        if w.drag.is_some() {
            let is_scroll = matches!(w.drag, Some(DragTarget::Scroll { .. }));
            let prev = w.scroll_y;
            let act = update_drag(w, x, y, &settings);
            let moved = is_scroll && (w.scroll_y - prev).abs() > 0.5;
            return (need_track, moved, false, act);
        }
        let next_hover = w.hit_test(x, y);
        let changed = next_hover != w.hover;
        w.hover = next_hover;
        (need_track, false, changed, Action::None)
    });

    if start_track {
        let mut tme = TRACKMOUSEEVENT {
            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: hwnd,
            dwHoverTime: 0,
        };
        unsafe {
            TrackMouseEvent(&mut tme);
        }
    }
    if scroll_moved {
        position_child_edits();
        invalidate(hwnd);
    } else if hover_changed {
        invalidate(hwnd);
    }
    run_action(hwnd, act);
}

fn handle_rbutton_up(hwnd: HWND, x: f32, y: f32) {
    let act = UI.with(|cell| {
        let borrow = cell.borrow();
        let Some(w) = borrow.as_ref() else {
            return Action::None;
        };
        if let Some(HitTarget::FavCell(i)) = w.hit_test(x, y) {
            if let Some((_, hex)) = w.layout.fav_cells.get(i) {
                return Action::RemoveFav(hex.clone());
            }
        }
        Action::None
    });
    run_action(hwnd, act);
}

fn handle_wheel(hwnd: HWND, delta: i16) {
    let settings = app::settings();
    let moved = UI.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let Some(w) = borrow.as_mut() else {
            return false;
        };
        if w.layout.max_scroll <= 0.0 {
            return false;
        }
        let step = (delta as f32 / 120.0) * px(48.0, w.scale);
        let next = (w.scroll_y - step).clamp(0.0, w.layout.max_scroll);
        if (next - w.scroll_y).abs() > 0.5 {
            w.scroll_y = next;
            w.relayout(&settings);
            true
        } else {
            false
        }
    });
    if moved {
        position_child_edits();
        invalidate(hwnd);
    }
}

fn handle_dpi_changed(hwnd: HWND, new_dpi: u32, suggested: *const RECT) {
    let new_scale = (new_dpi as f32 / 96.0).clamp(0.5, 4.0);
    let settings = app::settings();
    let fonts_gdi = UI.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let w = borrow.as_mut()?;
        w.scale = new_scale;
        w.fonts = Fonts::new(new_scale, &settings.font);
        w.font_search_gdi = GdiFont::new(gfx::ui_font_family(w.lang), 9.5, new_scale);
        w.font_hex_gdi = GdiFont::new("Consolas", 10.0, new_scale);
        Some((
            w.search_hwnd,
            w.font_search_gdi.0,
            w.hex_hwnd,
            w.font_hex_gdi.0,
        ))
    });

    if !suggested.is_null() {
        let r = unsafe { &*suggested };
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN;
        let (ww, wh) = fit_to_work_area(hwnd, window_size_for_client(new_scale, style, WS_EX_TOPMOST | WS_EX_APPWINDOW));
        unsafe {
            SetWindowPos(
                hwnd,
                ptr::null_mut(),
                r.left,
                r.top,
                ww,
                wh,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }

    if let Some((sh, sf, hh, hf)) = fonts_gdi {
        unsafe {
            SendMessageW(sh, WM_SETFONT, sf as WPARAM, 1);
            SendMessageW(hh, WM_SETFONT, hf as WPARAM, 1);
        }
    }

    with_win(|w| w.relayout(&settings));
    position_child_edits();
    invalidate(hwnd);
}

// --- WndProc principal y subclase de EDIT ---

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            let mut timer_op: Option<bool> = None;
            if !hdc.is_null() {
                let settings = app::settings();
                let consent = app::consent();
                timer_op = UI.with(|cell| {
                    let mut borrow = cell.borrow_mut();
                    let w = borrow.as_mut()?;
                    let moving = w.paint_backbuf(&settings, &consent);
                    BitBlt(
                        hdc,
                        0,
                        0,
                        w.backbuf.width(),
                        w.backbuf.height(),
                        w.backbuf.dc(),
                        0,
                        0,
                        SRCCOPY,
                    );
                    if moving && !w.anim_timer {
                        w.anim_timer = true;
                        Some(true)
                    } else if !moving && w.anim_timer {
                        w.anim_timer = false;
                        Some(false)
                    } else {
                        None
                    }
                });
            }
            EndPaint(hwnd, &ps);
            match timer_op {
                Some(true) => {
                    if SetTimer(hwnd, TIMER_ANIM, FRAME_MS, None) == 0 {
                        with_win(|w| w.anim_timer = false);
                    }
                }
                Some(false) => {
                    KillTimer(hwnd, TIMER_ANIM);
                }
                None => {}
            }
            0
        }
        WM_TIMER => {
            if wparam == TIMER_ANIM {
                invalidate(hwnd);
            }
            0
        }
        WM_CTLCOLOREDIT => {
            let hdc = wparam as HDC;
            let info = UI.with(|cell| {
                cell.borrow()
                    .as_ref()
                    .map(|w| (w.palette.text, w.palette.ctrl, w.brush_ctrl.0))
            });
            if let Some((text, ctrl, brush)) = info {
                SetTextColor(hdc, text.to_colorref() as COLORREF);
                SetBkColor(hdc, ctrl.to_colorref() as COLORREF);
                brush as LRESULT
            } else {
                0
            }
        }
        WM_COMMAND => {
            let id = (wparam & 0xFFFF) as usize;
            let code = ((wparam >> 16) & 0xFFFF) as u32;
            let ignoring = UI.with(|c| c.borrow().as_ref().is_some_and(|w| w.ignore_edit_events));
            if !ignoring {
                match (id, code) {
                    (ID_EDIT_SEARCH, EN_CHANGE) => {
                        let sh = UI.with(|c| c.borrow().as_ref().map(|w| w.search_hwnd));
                        if let Some(sh) = sh {
                            let text = read_edit_text(sh);
                            let settings = app::settings();
                            UI.with(|c| {
                                if let Some(w) = c.borrow_mut().as_mut() {
                                    w.query = text;
                                    w.scroll_y = 0.0;
                                    w.relayout(&settings);
                                }
                            });
                            position_child_edits();
                            invalidate(hwnd);
                        }
                    }
                    (ID_EDIT_SEARCH, EN_SETFOCUS) => {
                        UI.with(|c| {
                            if let Some(w) = c.borrow_mut().as_mut() {
                                w.focus = Some(FocusId::Search);
                            }
                        });
                        invalidate(hwnd);
                    }
                    (ID_EDIT_SEARCH, EN_KILLFOCUS) => {
                        UI.with(|c| {
                            if let Some(w) = c.borrow_mut().as_mut() {
                                if w.focus == Some(FocusId::Search) {
                                    w.focus = None;
                                }
                            }
                        });
                        invalidate(hwnd);
                    }
                    (ID_EDIT_HEX, EN_SETFOCUS) => {
                        UI.with(|c| {
                            if let Some(w) = c.borrow_mut().as_mut() {
                                w.focus = Some(FocusId::Hex);
                            }
                        });
                        invalidate(hwnd);
                    }
                    (ID_EDIT_HEX, EN_KILLFOCUS) => {
                        UI.with(|c| {
                            if let Some(w) = c.borrow_mut().as_mut() {
                                if w.focus == Some(FocusId::Hex) {
                                    w.focus = None;
                                }
                            }
                        });
                        apply_hex_from_edit(hwnd);
                    }
                    _ => {}
                }
            }
            0
        }
        WM_LBUTTONDOWN => {
            let prev_cap = UI.with(|cell| cell.borrow().as_ref().and_then(|w| w.capture));
            end_capture(hwnd);
            let (x, y) = unpack_xy(lparam);
            handle_lbutton_down(hwnd, x, y, prev_cap);
            0
        }
        WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
            end_capture(hwnd);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_MOUSEMOVE => {
            let (x, y) = unpack_xy(lparam);
            handle_mouse_move(hwnd, x, y);
            0
        }
        WM_LBUTTONUP => {
            let (x, y) = unpack_xy(lparam);
            let (was_drag, was_press, act) = UI.with(|cell| {
                let mut borrow = cell.borrow_mut();
                let Some(w) = borrow.as_mut() else {
                    return (false, false, Action::None);
                };
                w.tracking_mouse = false;
                let drag = w.drag.take();
                if let Some(DragTarget::Press(target)) = drag {
                    let hit = w.hit_test(x, y);
                    w.hover = hit;
                    let act = if hit == Some(target) {
                        match target {
                            HitTarget::Close => Action::CloseWindow,
                            HitTarget::NewVersion => Action::OpenReleases,
                            HitTarget::CheckNow => Action::CheckNow,
                            HitTarget::UpdateBtn => Action::StartUpdate,
                            HitTarget::ResetBtn => Action::ResetLook,
                            HitTarget::SaveFavBtn => Action::SaveFav,
                            HitTarget::RevokeBtn => Action::Revoke,
                            _ => Action::None,
                        }
                    } else {
                        Action::None
                    };
                    (true, true, act)
                } else {
                    (drag.is_some(), false, Action::None)
                }
            });
            if was_drag {
                ReleaseCapture();
            }
            if was_press {
                invalidate(hwnd);
            }
            run_action(hwnd, act);
            0
        }
        WM_CAPTURECHANGED => {
            let was_press = UI.with(|cell| {
                cell.borrow_mut().as_mut().is_some_and(|w| {
                    let press = matches!(w.drag, Some(DragTarget::Press(_)));
                    w.drag = None;
                    press
                })
            });
            if was_press {
                invalidate(hwnd);
            }
            0
        }
        WM_RBUTTONUP => {
            let (x, y) = unpack_xy(lparam);
            handle_rbutton_up(hwnd, x, y);
            0
        }
        WM_MOUSELEAVE => {
            let changed = UI.with(|cell| {
                cell.borrow_mut().as_mut().is_some_and(|w| {
                    w.tracking_mouse = false;
                    w.hover.take().is_some()
                })
            });
            if changed {
                invalidate(hwnd);
            }
            0
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam >> 16) & 0xFFFF) as i16;
            handle_wheel(hwnd, delta);
            0
        }
        WM_SETCURSOR => {
            // Solo la propia ventana fija el cursor; los EDIT hijos mantienen el de texto.
            if wparam == hwnd as usize && (lparam & 0xFFFF) as u32 == HTCLIENT {
                let cursor_id = UI.with(|cell| {
                    let b = cell.borrow();
                    let hover = b.as_ref().and_then(|w| w.hover);
                    match hover {
                        Some(HitTarget::Wheel) => IDC_CROSS,
                        Some(HitTarget::SearchBox | HitTarget::HexBox) => IDC_IBEAM,
                        Some(_) => IDC_HAND,
                        None => IDC_ARROW,
                    }
                });
                let cur = LoadCursorW(ptr::null_mut(), cursor_id);
                if !cur.is_null() {
                    SetCursor(cur);
                    return 1;
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_MEASUREITEM => {
            if menu::on_measure_item(lparam) {
                1
            } else {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
        WM_DRAWITEM => {
            if menu::on_draw_item(lparam) {
                1
            } else {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
        WM_MENUCHAR => menu::on_menu_char(wparam, lparam)
            .unwrap_or_else(|| DefWindowProcW(hwnd, msg, wparam, lparam)),
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            if let Some(res) = handle_capture_key(hwnd, msg, wparam, lparam) {
                return res;
            }
            if msg == WM_KEYDOWN {
                handle_keydown(hwnd, (wparam & 0xFFFF) as u16);
                0
            } else {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
        WM_SYSCHAR => {
            if (wparam & 0xFFFF) as u16 == VK_SPACE {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            } else {
                0
            }
        }
        WM_ACTIVATE => {
            if (wparam & 0xFFFF) as u32 != WA_INACTIVE {
                let on_integrations = UI.with(|cell| {
                    cell.borrow()
                        .as_ref()
                        .is_some_and(|w| w.page == PAGE_INTEGRATIONS)
                });
                if on_integrations {
                    let paths = Paths::resolve();
                    let claude = ai_notice::is_enabled(&paths, ai_notice::Host::Claude);
                    let antigravity = ai_notice::is_enabled(&paths, ai_notice::Host::Antigravity);
                    let changed = UI.with(|cell| {
                        let mut borrow = cell.borrow_mut();
                        let Some(w) = borrow.as_mut() else {
                            return false;
                        };
                        if w.ai_claude != claude || w.ai_antigravity != antigravity {
                            w.ai_claude = claude;
                            w.ai_antigravity = antigravity;
                            true
                        } else {
                            false
                        }
                    });
                    if changed {
                        invalidate(hwnd);
                    }
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_KILLFOCUS => {
            end_capture(hwnd);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_DPICHANGED => {
            let new_dpi = (wparam & 0xFFFF) as u32;
            handle_dpi_changed(hwnd, new_dpi, lparam as *const RECT);
            0
        }
        WM_CLOSE => {
            DestroyWindow(hwnd);
            0
        }
        WM_NCDESTROY => {
            KillTimer(hwnd, TIMER_ANIM);
            end_capture(ptr::null_mut());
            // Libera todo el estado y los handles GDI/GDI+ asociados a la ventana.
            UI.with(|cell| {
                *cell.borrow_mut() = None;
            });
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe extern "system" fn edit_sub_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let (parent, is_hex_edit, is_search_edit) = UI.with(|c| {
        c.borrow()
            .as_ref()
            .map_or((None, false, false), |w| {
                (Some(w.hwnd), w.hex_hwnd == hwnd, w.search_hwnd == hwnd)
            })
    });

    if msg == WM_PAINT && is_search_edit {
        let res = match ORIG_EDIT_PROC.with(|c| c.get()) {
            Some(orig) => CallWindowProcW(Some(orig), hwnd, msg, wparam, lparam),
            None => DefWindowProcW(hwnd, msg, wparam, lparam),
        };
        if GetWindowTextLengthW(hwnd) == 0 {
            paint_search_cue(hwnd, wparam as HDC);
        }
        return res;
    }

    if msg == WM_KEYDOWN {
        let vk = (wparam & 0xFFFF) as u16;
        if let Some(p) = parent {
            if vk == VK_TAB {
                let shift = GetKeyState(VK_SHIFT as i32) < 0;
                handle_tab(p, shift);
                return 0;
            }
            if vk == VK_ESCAPE {
                handle_escape(p);
                return 0;
            }
            if vk == VK_RETURN && is_hex_edit {
                apply_hex_from_edit(p);
                return 0;
            }
        }
    } else if msg == WM_CHAR {
        let ch = (wparam & 0xFFFF) as u16;
        // Evita el pitido del EDIT nativo al interceptar Tab, Esc o Enter en hex.
        if ch == VK_TAB || ch == VK_ESCAPE || (ch == VK_RETURN && is_hex_edit) {
            return 0;
        }
    }

    match ORIG_EDIT_PROC.with(|c| c.get()) {
        Some(orig) => CallWindowProcW(Some(orig), hwnd, msg, wparam, lparam),
        None => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Pinta el texto guía del buscador con el color `muted` de la paleta (el cue banner sigue para accesibilidad).
unsafe fn paint_search_cue(hwnd: HWND, target_dc: HDC) {
    let info = UI.with(|c| {
        c.borrow().as_ref().map(|w| {
            (
                w.palette.ctrl,
                w.palette.muted,
                w.brush_ctrl.0,
                w.font_search_gdi.0,
            )
        })
    });
    let Some((ctrl, muted, brush, font)) = info else {
        return;
    };
    let mut client: RECT = zeroed();
    if GetClientRect(hwnd, &mut client) == 0 {
        return;
    }
    let mut rc: RECT = zeroed();
    SendMessageW(hwnd, EM_GETRECT, 0, &mut rc as *mut RECT as LPARAM);
    if rc.right <= rc.left || rc.bottom <= rc.top {
        rc = client;
    }

    let focused = target_dc.is_null() && GetFocus() == hwnd;
    if focused {
        HideCaret(hwnd);
    }
    let (hdc, owned) = if !target_dc.is_null() {
        (target_dc, false)
    } else {
        let dc = GetDC(hwnd);
        if dc.is_null() {
            if focused {
                ShowCaret(hwnd);
            }
            return;
        }
        (dc, true)
    };
    if !brush.is_null() {
        FillRect(hdc, &client, brush);
    }
    let old_font = if !font.is_null() {
        SelectObject(hdc, font as HGDIOBJ)
    } else {
        ptr::null_mut()
    };
    SetBkColor(hdc, ctrl.to_colorref() as COLORREF);
    SetBkMode(hdc, TRANSPARENT as i32);
    SetTextColor(hdc, muted.to_colorref() as COLORREF);
    let cue_w = wide_str(OsStr::new(lang::t("Buscar", "Search")));
    DrawTextW(
        hdc,
        cue_w.as_ptr(),
        -1,
        &mut rc,
        DT_LEFT | DT_TOP | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
    );
    if !old_font.is_null() {
        SelectObject(hdc, old_font);
    }
    if owned {
        ReleaseDC(hwnd, hdc);
    }
    if focused {
        ShowCaret(hwnd);
    }
}

// --- Utilidades Win32 pequeñas ---

fn register_class(hinst: *mut core::ffi::c_void) {
    if CLASS_REGISTERED.with(|c| c.get()) {
        return;
    }
    let class_w = wide_str(OsStr::new(CLASS_NAME));
    let wc = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(wnd_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinst,
        hIcon: ptr::null_mut(),
        hCursor: unsafe { LoadCursorW(ptr::null_mut(), IDC_ARROW) },
        hbrBackground: ptr::null_mut(),
        lpszMenuName: ptr::null(),
        lpszClassName: class_w.as_ptr(),
        hIconSm: ptr::null_mut(),
    };
    unsafe {
        RegisterClassExW(&wc);
    }
    CLASS_REGISTERED.with(|c| c.set(true));
}

fn subclass_edit(edit: HWND) {
    if edit.is_null() {
        return;
    }
    unsafe {
        let prev = SetWindowLongPtrW(edit, GWLP_WNDPROC, edit_sub_proc as *const () as isize);
        if prev != 0 {
            let proc_fn: WNDPROC = Some(std::mem::transmute::<
                isize,
                unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
            >(prev));
            ORIG_EDIT_PROC.with(|c| {
                if c.get().is_none() {
                    c.set(proc_fn);
                }
            });
        }
    }
}

pub(crate) fn apply_titlebar_theme(hwnd: HWND, dark: bool, refresh_caption: bool) {
    let val: i32 = if dark { 1 } else { 0 };
    unsafe {
        if DwmSetWindowAttribute(hwnd, 20, &val as *const i32 as *const _, 4) != 0 {
            DwmSetWindowAttribute(hwnd, 19, &val as *const i32 as *const _, 4);
        }
        if refresh_caption {
            let active = GetForegroundWindow() == hwnd;
            SendMessageW(hwnd, WM_NCACTIVATE, usize::from(!active), 0);
            SendMessageW(hwnd, WM_NCACTIVATE, usize::from(active), 0);
            SetWindowPos(
                hwnd,
                ptr::null_mut(),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
    }
}

pub(crate) fn apply_window_icon(hwnd: HWND, owner: HWND, hinst: *mut core::ffi::c_void) {
    unsafe {
        let mut icon: HICON = ptr::null_mut();
        if !owner.is_null() {
            let from_msg = SendMessageW(owner, WM_GETICON, 1, 0) as HICON;
            if !from_msg.is_null() {
                icon = from_msg;
            } else {
                let from_cls = GetWindowLongPtrW(owner, GCLP_HICON) as HICON;
                if !from_cls.is_null() {
                    icon = from_cls;
                }
            }
        }
        if icon.is_null() {
            // Recurso 1 ICON "icon.ico" definido en app.rc (LR_SHARED: Windows gestiona el handle).
            icon = LoadImageW(
                hinst,
                1usize as *const u16,
                IMAGE_ICON,
                0,
                0,
                LR_DEFAULTSIZE | LR_SHARED,
            ) as HICON;
        }
        if !icon.is_null() {
            SendMessageW(hwnd, WM_SETICON, 1, icon as LPARAM);
            SendMessageW(hwnd, WM_SETICON, 0, icon as LPARAM);
        }
    }
}

fn window_size_for_client(scale: f32, style: u32, ex_style: u32) -> (i32, i32) {
    let mut r = RECT {
        left: 0,
        top: 0,
        right: (BASE_W * scale).round() as i32,
        bottom: (BASE_H * scale).round() as i32,
    };
    let dpi = (scale * 96.0).round().max(48.0) as u32;
    unsafe {
        AdjustWindowRectExForDpi(&mut r, style, 0, ex_style, dpi);
    }
    (r.right - r.left, r.bottom - r.top)
}

/// Ajusta el tamaño de la ventana al área de trabajo del monitor (el contenido ya hace scroll).
fn fit_to_work_area(hwnd: HWND, (w, h): (i32, i32)) -> (i32, i32) {
    unsafe {
        let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        if !mon.is_null() && GetMonitorInfoW(mon, &mut mi) != 0 {
            let wa = mi.rcWork;
            return (w.min(wa.right - wa.left), h.min(wa.bottom - wa.top));
        }
    }
    (w, h)
}

pub(crate) fn center_on_monitor(owner: HWND, w: i32, h: i32) -> (i32, i32) {
    unsafe {
        let mon = MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST);
        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        if !mon.is_null() && GetMonitorInfoW(mon, &mut mi) != 0 {
            let wa = mi.rcWork;
            let x = wa.left + ((wa.right - wa.left) - w) / 2;
            let y = wa.top + ((wa.bottom - wa.top) - h) / 2;
            return (x, y);
        }
    }
    (100, 100)
}

fn client_size(hwnd: HWND, scale: f32) -> (i32, i32) {
    let mut r: RECT = unsafe { zeroed() };
    if unsafe { GetClientRect(hwnd, &mut r) } != 0 && r.right > 0 && r.bottom > 0 {
        (r.right, r.bottom)
    } else {
        ((BASE_W * scale).round() as i32, (BASE_H * scale).round() as i32)
    }
}

pub(crate) fn unpack_xy(lparam: LPARAM) -> (f32, f32) {
    let x = (lparam & 0xFFFF) as i16 as f32;
    let y = ((lparam >> 16) & 0xFFFF) as i16 as f32;
    (x, y)
}

fn invalidate(hwnd: HWND) {
    unsafe {
        InvalidateRect(hwnd, ptr::null(), 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn search_folding_ignores_case_and_accents() {
        assert_eq!(fold("Clásico"), "clasico");
        assert_eq!(fold("Límites reales del plan"), "limites reales del plan");
        assert_eq!(fold("ÁÉÍÓÚÜÑ ç"), "aeiouun c");
        assert_eq!(fold("e\u{0301}xito"), "exito");
        assert_eq!(fold("  Tipografía  "), "  tipografia  ");

        // Comprueba coincidencia real contra filas de Ajustes.
        let q = fold("limites");
        let hits: Vec<RowId> = ALL_ROWS
            .iter()
            .filter(|r| row_matches(r, &q))
            .map(|r| r.id)
            .collect();
        assert!(hits.contains(&RowId::Style));
        assert!(hits.contains(&RowId::Taskbar));
        assert!(hits.contains(&RowId::Plan));
        assert!(hits.contains(&RowId::Gemini));
    }

    #[test]
    fn search_matches_both_spanish_and_english_words() {
        for (es_word, en_word, expected) in [
            ("idioma", "language", RowId::Language),
            ("espanol", "english", RowId::Language),
            ("transparencia", "transparency", RowId::Opacity),
            ("bandeja", "taskbar", RowId::Taskbar),
            ("umbral", "threshold", RowId::NotifyFirst),
            ("atajo", "shortcut", RowId::Hotkey(0)),
            ("revocar", "revoke", RowId::Revoke),
        ] {
            let es_hits: Vec<RowId> = ALL_ROWS
                .iter()
                .filter(|r| row_matches(r, &fold(es_word)))
                .map(|r| r.id)
                .collect();
            let en_hits: Vec<RowId> = ALL_ROWS
                .iter()
                .filter(|r| row_matches(r, &fold(en_word)))
                .map(|r| r.id)
                .collect();
            assert!(es_hits.contains(&expected), "debe encontrar {:?} con {:?}", expected, es_word);
            assert!(en_hits.contains(&expected), "debe encontrar {:?} con {:?}", expected, en_word);
        }
        // Los nombres nativos de todos los idiomas encuentran la fila Idioma.
        for info in &lang::LANGUAGES {
            let hits: Vec<RowId> = ALL_ROWS
                .iter()
                .filter(|r| row_matches(r, &fold(info.native)))
                .map(|r| r.id)
                .collect();
            assert!(
                hits.contains(&RowId::Language),
                "debe encontrar Language con {:?}",
                info.native
            );
        }
    }

    #[test]
    fn all_rows_have_non_empty_es_and_en_title_and_desc() {
        for spec in &ALL_ROWS {
            assert!(!spec.title.0.trim().is_empty(), "{:?}: falta título es", spec.id);
            assert!(!spec.title.1.trim().is_empty(), "{:?}: falta título en", spec.id);
            assert!(!spec.desc.0.trim().is_empty(), "{:?}: falta desc es", spec.id);
            assert!(!spec.desc.1.trim().is_empty(), "{:?}: falta desc en", spec.id);
        }
    }

    #[test]
    fn hsv_round_trip_matches_rgb_within_rounding() {
        let samples = [
            "#003437", "#FFFFFF", "#000000", "#009CA6", "#B3E600", "#E5484D", "#4EA1FF", "#88C0D0",
            "#FF7700", "#7F3FBF",
        ];
        for hex in samples {
            let c = Color::from_hex(hex).unwrap();
            let (h, s, v) = gfx::to_hsv(c);
            let back = gfx::from_hsv(h, s, v);
            assert!(
                (back.r() as i32 - c.r() as i32).abs() <= 1
                    && (back.g() as i32 - c.g() as i32).abs() <= 1
                    && (back.b() as i32 - c.b() as i32).abs() <= 1,
                "round-trip falló para {}: {:?}",
                hex,
                back
            );
        }
    }

    #[test]
    fn hex_validation_and_normalization() {
        assert_eq!(normalize_hex("#009ca6"), Some("#009CA6".to_string()));
        assert_eq!(normalize_hex("009ca6"), Some("#009CA6".to_string()));
        assert_eq!(normalize_hex("  #AbCdEf  "), Some("#ABCDEF".to_string()));
        assert_eq!(normalize_hex(""), None);
        assert_eq!(normalize_hex("#123"), None);
        assert_eq!(normalize_hex("#12345G"), None);
        assert_eq!(normalize_hex("#1234567"), None);
        assert!(is_hex("#003437"));
        assert!(!is_hex("003437"));
    }

    #[test]
    fn render_page_scales_and_scrolls_when_tall() {
        let _token = gfx::Token::start().expect("GDI+ debe iniciar");
        let bmp = render_page(PAGE_APPEARANCE, 1.5);
        assert_eq!(bmp.width(), 1380);
        assert_eq!(bmp.height(), 960);

        // Con una búsqueda amplia (todas las filas), debe activar scroll y barra lateral fina.
        let settings = Settings::default();
        let fonts = Fonts::new(1.0, &settings.font);
        let mut scratch = Bitmap::new(920, 640);
        let canvas = scratch.canvas();
        let lo = compute_layout(
            &canvas,
            &fonts,
            1.0,
            920.0,
            640.0,
            PAGE_APPEARANCE,
            "a",
            &settings,
            None,
            0.0,
            &Footer::Idle,
        );
        assert!(lo.max_scroll > 0.0);
        assert!(lo.scroll_thumb.is_some());
    }

    #[test]
    fn footer_states_layout_all_languages_scales_and_low_window() {
        let _token = gfx::Token::start().expect("GDI+ debe iniciar");
        let settings = Settings::default();
        let states = [
            ("idle", Footer::Idle),
            ("checking", Footer::Checking),
            ("uptodate", Footer::UpToDate),
            ("offline", Footer::Offline),
            ("failed", Footer::Failed),
            ("available", Footer::Available("1.4.0".into())),
            ("downloading", Footer::Downloading("1.4.0".into(), 100)),
            ("installing", Footer::Installing("1.4.0".into())),
        ];
        let mut scratch = Bitmap::new(1, 1);
        let canvas = scratch.canvas();

        for info in &lang::LANGUAGES {
            let ui_lang = info.lang;
            for (case_tag, k, h) in [
                ("1.0", 1.0f32, 640.0f32),
                ("1.5", 1.5f32, 960.0f32),
                ("low", 1.0f32, 552.0f32),
            ] {
                let w = px(BASE_W, k);
                let fonts = Fonts::for_lang(k, &settings.font, ui_lang);
                let side_w = px(SIDE_W, k);

                for (st_name, footer) in &states {
                    let tag = format!("{}/{case_tag}/{st_name}", info.code);
                    let lo = compute_layout_in(
                        &canvas,
                        &fonts,
                        k,
                        w,
                        h,
                        PAGE_APPEARANCE,
                        "",
                        &settings,
                        None,
                        0.0,
                        footer,
                        ui_lang,
                    );
                    let last_nav = lo.nav_rects[NAV_ITEMS.len() - 1];
                    let fl = &lo.footer;
                    if case_tag == "low" {
                        assert!(fl.compact, "{tag}: ventana baja debe usar pie compacto");
                        assert!(fl.brand_rect.is_none(), "{tag}: compacto sin marca");
                        assert!(fl.update_btn.is_none(), "{tag}: compacto sin botón");
                        assert!(fl.progress_bar.is_none(), "{tag}: compacto sin barra");
                    } else {
                        assert!(!fl.compact, "{tag}: alto normal no debe compactar");
                    }

                    // Todos los rectángulos del pie dentro de la barra lateral, entre nav y Cerrar.
                    let rects = [
                        ("brand", fl.brand_rect),
                        ("link", fl.link_rect),
                        ("row", fl.row_rect),
                        ("btn", fl.update_btn),
                        ("bar", fl.progress_bar),
                    ];
                    let mut prev_bottom: Option<f32> = None;
                    for (rname, opt_r) in rects {
                        if let Some(r) = opt_r {
                            assert!(
                                r.x >= 0.0 && r.right() <= side_w + 0.5,
                                "{tag}: {rname} fuera de la barra lateral: {:?}",
                                r
                            );
                            assert!(
                                r.y >= last_nav.bottom() - 0.5,
                                "{tag}: {rname} ({}) pisa el último ítem de nav ({})",
                                r.y,
                                last_nav.bottom()
                            );
                            assert!(
                                r.bottom() <= lo.close_btn.y + 0.5,
                                "{tag}: {rname} ({}) pisa Cerrar ({})",
                                r.bottom(),
                                lo.close_btn.y
                            );
                            if let Some(pb) = prev_bottom {
                                assert!(
                                    r.y >= pb - 0.5,
                                    "{tag}: {rname} ({}) pisa elemento superior ({})",
                                    r.y,
                                    pb
                                );
                            }
                            prev_bottom = Some(r.bottom());
                        }
                    }

                    // Sin recortes con puntos suspensivos en alto normal.
                    if !fl.compact {
                        let gw_reset = canvas.measure(G_RESET, &fonts.small_glyph).0 + px(5.0, k);
                        let gw_check = canvas.measure(G_CHECK, &fonts.small_glyph).0 + px(5.0, k);
                        match footer {
                            Footer::Idle => {
                                let rr = fl.row_rect.unwrap();
                                let txt = lang::pick_for(ui_lang, TXT_CHECK_UPDATES);
                                assert_eq!(
                                    fit_ellipsis(&canvas, txt, &fonts.small, rr.w - gw_reset),
                                    txt,
                                    "{tag}: texto recortado: {txt:?}"
                                );
                            }
                            Footer::Checking => {
                                let rr = fl.row_rect.unwrap();
                                let txt = lang::pick_for(ui_lang, TXT_CHECKING);
                                assert_eq!(
                                    fit_ellipsis(&canvas, txt, &fonts.small, rr.w - gw_reset),
                                    txt,
                                    "{tag}: texto recortado: {txt:?}"
                                );
                            }
                            Footer::UpToDate => {
                                let rr = fl.row_rect.unwrap();
                                let txt = lang::pick_for(ui_lang, TXT_UP_TO_DATE);
                                assert_eq!(
                                    fit_ellipsis(&canvas, txt, &fonts.small, rr.w - gw_check),
                                    txt,
                                    "{tag}: texto recortado: {txt:?}"
                                );
                            }
                            Footer::Offline | Footer::Failed => {
                                let rr = fl.row_rect.unwrap();
                                let (msg, retry) = footer_error_texts(footer, ui_lang);
                                assert_eq!(
                                    fit_ellipsis(&canvas, msg, &fonts.small, rr.w),
                                    msg,
                                    "{tag}: mensaje recortado: {msg:?}"
                                );
                                assert_eq!(
                                    fit_ellipsis(&canvas, retry, &fonts.small, rr.w),
                                    retry,
                                    "{tag}: reintentar recortado: {retry:?}"
                                );
                            }
                            Footer::Available(ver) => {
                                let lr = fl.link_rect.unwrap();
                                let ltxt = footer_new_version_text(ver, ui_lang);
                                assert_eq!(
                                    fit_ellipsis(&canvas, &ltxt, &fonts.small, lr.w),
                                    ltxt,
                                    "{tag}: enlace recortado: {ltxt:?}"
                                );
                                let ub = fl.update_btn.unwrap();
                                let btxt = lang::pick_for(ui_lang, TXT_UPDATE);
                                let bmax = ub.w - px(16.0, k);
                                assert_eq!(
                                    fit_ellipsis(&canvas, btxt, &fonts.row_title, bmax),
                                    btxt,
                                    "{tag}: botón recortado: {btxt:?}"
                                );
                            }
                            Footer::Downloading(ver, pct) => {
                                let rr = fl.row_rect.unwrap();
                                let (ltxt, rtxt) = footer_downloading_texts(ver, *pct, ui_lang);
                                let rw = canvas.measure(&rtxt, &fonts.small).0;
                                let lmax = rr.w - rw - px(6.0, k);
                                assert_eq!(
                                    fit_ellipsis(&canvas, &ltxt, &fonts.small, lmax),
                                    ltxt,
                                    "{tag}: descarga recortada: {ltxt:?}"
                                );
                            }
                            Footer::Installing(_) => {
                                let rr = fl.row_rect.unwrap();
                                let txt = lang::pick_for(ui_lang, TXT_INSTALLING);
                                assert_eq!(
                                    fit_ellipsis(&canvas, txt, &fonts.small, rr.w),
                                    txt,
                                    "{tag}: instalando recortado: {txt:?}"
                                );
                            }
                        }
                    }

                    // Orden de tabulación del pie: enlace, fila o botón, y Cerrar al final.
                    let n = lo.tab_order.len();
                    assert_eq!(lo.tab_order[n - 1].0, FocusId::Close, "{tag}: Cerrar al final");
                    let tail: Vec<FocusId> = lo
                        .tab_order
                        .iter()
                        .map(|(f, _)| *f)
                        .filter(|f| {
                            matches!(
                                f,
                                FocusId::NewVersion
                                    | FocusId::CheckNow
                                    | FocusId::UpdateBtn
                                    | FocusId::Close
                            )
                        })
                        .collect();
                    let expected_tail: Vec<FocusId> = match footer {
                        Footer::Idle
                        | Footer::Checking
                        | Footer::UpToDate
                        | Footer::Offline
                        | Footer::Failed => {
                            vec![FocusId::CheckNow, FocusId::Close]
                        }
                        Footer::Downloading(..) | Footer::Installing(_) => {
                            vec![FocusId::Close]
                        }
                        Footer::Available(_) if fl.compact => {
                            vec![FocusId::UpdateBtn, FocusId::Close]
                        }
                        Footer::Available(_) => {
                            vec![FocusId::NewVersion, FocusId::UpdateBtn, FocusId::Close]
                        }
                    };
                    assert_eq!(tail, expected_tail, "{tag}: orden de tabulación del pie");
                    if matches!(footer, Footer::Checking) {
                        assert!(
                            !lo.hits.iter().any(|&(_, t)| t == HitTarget::CheckNow),
                            "{tag}: Checking no debe ser clicable"
                        );
                    }
                }
            }
        }

        // Transiciones de foco al cambiar de estado del pie (nunca salta a Cerrar).
        let order_checking = vec![(FocusId::CheckNow, None), (FocusId::Close, None)];
        let order_avail = vec![
            (FocusId::NewVersion, None),
            (FocusId::UpdateBtn, None),
            (FocusId::Close, None),
        ];
        let order_downloading = vec![(FocusId::Close, None)];
        assert_eq!(
            reconcile_focus(Some(FocusId::CheckNow), &order_checking),
            Some(FocusId::CheckNow)
        );
        assert_eq!(
            reconcile_focus(Some(FocusId::CheckNow), &order_avail),
            Some(FocusId::UpdateBtn)
        );
        assert_eq!(
            reconcile_focus(Some(FocusId::UpdateBtn), &order_downloading),
            None
        );
        assert_eq!(
            reconcile_focus(Some(FocusId::NewVersion), &order_downloading),
            None
        );
    }

    #[test]
    fn capture_evaluation_handles_valid_errors_and_duplicates() {
        let f9 = Hotkey::parse("Ctrl+Alt+F9").unwrap();
        let ctrl_shift_q = Hotkey::parse("Ctrl+Mayús+Q").unwrap();
        let alt_p = Hotkey::parse("Alt+P").unwrap();
        let current = [Some(f9), None, Some(ctrl_shift_q), None, Some(alt_p)];

        // Acepta una combinación válida nueva o la misma de la fila que se edita.
        assert_eq!(
            evaluate_capture(1, MOD_ALT, b'Q' as u16, &current),
            CaptureOutcome::Accept(Hotkey::parse("Alt+Q").unwrap())
        );
        assert_eq!(
            evaluate_capture(0, MOD_CONTROL | MOD_ALT, f9.vk, &current),
            CaptureOutcome::Accept(f9)
        );
        assert_eq!(
            evaluate_capture(4, MOD_ALT, b'P' as u16, &current),
            CaptureOutcome::Accept(alt_p)
        );

        // Duplicado en otra acción muestra el título correspondiente.
        assert_eq!(
            evaluate_capture(1, f9.mods, f9.vk, &current),
            CaptureOutcome::Error("Ya la usas en «Mostrar u ocultar el widget».".to_string())
        );
        assert_eq!(
            evaluate_capture(3, ctrl_shift_q.mods, ctrl_shift_q.vk, &current),
            CaptureOutcome::Error("Ya la usas en «Abrir Ajustes».".to_string())
        );
        assert_eq!(
            evaluate_capture(1, alt_p.mods, alt_p.vk, &current),
            CaptureOutcome::Error("Ya la usas en «Fijar encima de otras ventanas».".to_string())
        );

        // Errores de validación propagan su mensaje.
        assert_eq!(
            evaluate_capture(1, 0, b'Q' as u16, &current),
            CaptureOutcome::Error("Agrega Ctrl o Alt a la combinación.".to_string())
        );
        assert_eq!(
            evaluate_capture(1, MOD_CONTROL, b'C' as u16, &current),
            CaptureOutcome::Error("Taparía atajos como Ctrl+C. Agrega Mayús.".to_string())
        );
        assert_eq!(
            evaluate_capture(1, MOD_CONTROL | MOD_ALT, b'Q' as u16, &current),
            CaptureOutcome::Error("Equivale a AltGr: no podrías escribir @ o €.".to_string())
        );
        assert_eq!(
            evaluate_capture(1, MOD_CONTROL, VK_TAB, &current),
            CaptureOutcome::Error("Esa tecla no sirve para un atajo.".to_string())
        );
    }

    #[test]
    fn keep_floating_row_follows_taskbar_setting() {
        let _token = gfx::Token::start().expect("GDI+ debe iniciar");
        let mut settings = Settings::default();
        let fonts = Fonts::new(1.0, &settings.font);
        let mut scratch = Bitmap::new(920, 640);
        let canvas = scratch.canvas();

        let has_row = |lo: &Layout| {
            lo.blocks
                .iter()
                .any(|b| matches!(b, Block::Row { id: RowId::KeepFloating, .. }))
        };
        let has_hit = |lo: &Layout| {
            lo.hits
                .iter()
                .any(|&(_, t)| t == HitTarget::Toggle(RowId::KeepFloating))
        };
        let has_tab = |lo: &Layout| {
            lo.tab_order
                .iter()
                .any(|(f, _)| *f == FocusId::Row(RowId::KeepFloating))
        };

        // Con taskbar = false no aparece ni en Ventana ni al buscar "monitor".
        settings.taskbar = false;
        let lo_page_off = compute_layout(
            &canvas,
            &fonts,
            1.0,
            920.0,
            640.0,
            PAGE_WINDOW,
            "",
            &settings,
            None,
            0.0,
            &Footer::Idle,
        );
        let lo_search_off = compute_layout(
            &canvas,
            &fonts,
            1.0,
            920.0,
            640.0,
            PAGE_APPEARANCE,
            "monitor",
            &settings,
            None,
            0.0,
            &Footer::Idle,
        );
        assert!(!has_row(&lo_page_off) && !has_hit(&lo_page_off) && !has_tab(&lo_page_off));
        assert!(!has_row(&lo_search_off) && !has_hit(&lo_search_off) && !has_tab(&lo_search_off));

        // Con taskbar = true aparece justo tras Taskbar en Ventana y al buscar "monitor".
        settings.taskbar = true;
        let lo_page_on = compute_layout(
            &canvas,
            &fonts,
            1.0,
            920.0,
            640.0,
            PAGE_WINDOW,
            "",
            &settings,
            None,
            0.0,
            &Footer::Idle,
        );
        let lo_search_on = compute_layout(
            &canvas,
            &fonts,
            1.0,
            920.0,
            640.0,
            PAGE_APPEARANCE,
            "monitor",
            &settings,
            None,
            0.0,
            &Footer::Idle,
        );
        assert!(has_row(&lo_page_on) && has_hit(&lo_page_on) && has_tab(&lo_page_on));
        assert!(has_row(&lo_search_on) && has_hit(&lo_search_on) && has_tab(&lo_search_on));

        let row_ids: Vec<RowId> = lo_page_on
            .blocks
            .iter()
            .filter_map(|b| match b {
                Block::Row { id, .. } => Some(*id),
                _ => None,
            })
            .collect();
        let tb_idx = row_ids.iter().position(|&id| id == RowId::Taskbar).unwrap();
        assert_eq!(row_ids.get(tb_idx + 1), Some(&RowId::KeepFloating));
        assert_eq!(row_ids.get(tb_idx + 2), Some(&RowId::StripColumn));
    }

    #[test]
    fn light_settings_palette_meets_wcag_aa_contrast() {
        let p = Palette::for_mode(false, Color::rgb(0x00, 0x68, 0x6F));
        for (name, fg, bg) in [
            ("text/bg", p.text, p.bg),
            ("text/side", p.text, p.side),
            ("text/ctrl", p.text, p.ctrl),
            ("text/hover", p.text, p.hover),
            ("text/active", p.text, p.active),
            ("muted/bg", p.muted, p.bg),
            ("muted/side", p.muted, p.side),
            ("muted/ctrl", p.muted, p.ctrl),
            ("danger/ctrl", p.danger, p.ctrl),
            ("danger/bg", p.danger, p.bg),
            ("error/bg", p.error, p.bg),
            ("nav_idle/side", p.nav_idle, p.side),
            ("nav_idle/nav_hover", p.nav_idle, p.nav_hover),
            ("side_link/side", p.side_link, p.side),
        ] {
            let r = util::contrast_ratio(fg, bg);
            assert!(r >= 4.5, "paleta clara {name}: contraste {r:.2} < 4.5");
        }
        // Enlaces del pie alcanzan >= 4.5:1 sobre p.side en ambos modos con cualquier color `bar`.
        let mut bars = vec![
            Color::WHITE,
            Color::BLACK,
            Color::rgb(0xFF, 0xFF, 0x00),
            Color::rgb(0x00, 0xFF, 0x6A),
            Color::rgb(0x80, 0x80, 0x80),
        ];
        for &(_, cols) in &THEMES {
            if let Some(c) = Color::from_hex(cols[2]) {
                bars.push(c);
            }
        }
        for dark in [false, true] {
            for &bar in &bars {
                let pal = Palette::for_mode(dark, bar);
                let r = util::contrast_ratio(pal.side_link, pal.side);
                assert!(
                    r >= 4.5,
                    "side_link (dark={dark}, bar={bar:?}): contraste {r:.2} < 4.5"
                );
            }
        }
    }

    #[test]
    fn mode_row_position_search_and_theme_swatches() {
        let _token = gfx::Token::start().expect("GDI+ debe iniciar");
        let mut settings = Settings::default();
        settings.set_mode("claro");
        let fonts = Fonts::new(1.0, &settings.font);
        let mut scratch = Bitmap::new(920, 640);
        let canvas = scratch.canvas();

        let lo = compute_layout(
            &canvas,
            &fonts,
            1.0,
            920.0,
            640.0,
            PAGE_APPEARANCE,
            "",
            &settings,
            None,
            0.0,
            &Footer::Idle,
        );
        let rows: Vec<RowId> = lo
            .blocks
            .iter()
            .filter_map(|b| match b {
                Block::Row { id, .. } => Some(*id),
                _ => None,
            })
            .collect();
        let expected_rows = vec![
            RowId::Style,
            RowId::Theme,
            RowId::Font,
            RowId::Opacity,
            RowId::Mode,
            RowId::Language,
            RowId::ResetLook,
        ];
        assert_eq!(rows, expected_rows);
        let tab_rows: Vec<RowId> = lo
            .tab_order
            .iter()
            .filter_map(|(f, _)| match f {
                FocusId::Row(id) => Some(*id),
                _ => None,
            })
            .collect();
        assert_eq!(tab_rows, expected_rows);
        // Si no cabe en 640 px, la barra de desplazamiento se activa sola.
        if lo.content_h > 640.0 {
            assert!(lo.max_scroll > 0.0 && lo.scroll_thumb.is_some());
        }

        for word in ["modo", "claro", "oscuro", "noche", "mode", "light", "dark", "night"] {
            let hits: Vec<RowId> = ALL_ROWS
                .iter()
                .filter(|r| row_matches(r, &fold(word)))
                .map(|r| r.id)
                .collect();
            assert!(hits.contains(&RowId::Mode), "debe encontrar Mode con {word:?}");
        }

        // Selector de temas: 7 ítems con la muestra propia de cada tema y espacio reservado.
        let items = theme_dropdown_items(&settings);
        assert_eq!(items.len(), THEMES.len());
        for (it, &(_, cols)) in items.iter().zip(THEMES.iter()) {
            let expected = MenuSwatch {
                bg: Color::from_hex(cols[0]).unwrap(),
                bar: Color::from_hex(cols[2]).unwrap(),
                accent: Color::from_hex(cols[3]).unwrap(),
            };
            assert!(matches!(it, MenuItem::Action { swatch: Some(sw), .. } if *sw == expected));
        }
        settings.set_mode("oscuro");
        assert_eq!(theme_dropdown_items(&settings), items);
        let plain: Vec<MenuItem> = items
            .iter()
            .map(|it| match it {
                MenuItem::Action { id, label, icon, checked, disabled, .. } => MenuItem::Action {
                    id: *id,
                    label: label.clone(),
                    icon: *icon,
                    checked: *checked,
                    disabled: *disabled,
                    swatch: None,
                },
                MenuItem::Separator => MenuItem::Separator,
            })
            .collect();
        let pal = dropdown_palette(&settings);
        let bmp_sw = menu::render_offscreen(&items, &pal, 1.0, None);
        let bmp_pl = menu::render_offscreen(&plain, &pal, 1.0, None);
        assert!(
            bmp_sw.width() >= bmp_pl.width() + 36,
            "debe reservar ancho para la muestra: con={} sin={}",
            bmp_sw.width(),
            bmp_pl.width()
        );
    }

    #[test]
    fn fmt_cache_tokens_uses_whole_millions_from_one_million() {
        assert_eq!(fmt_cache_tokens(1_638_000_000), "1638M");
        assert_eq!(fmt_cache_tokens(1_000_000), "1M");
        assert_eq!(fmt_cache_tokens(900_000), util::fmt_tokens(900_000.0));
        assert_eq!(fmt_cache_tokens(500), util::fmt_tokens(500.0));
    }

    #[test]
    fn usage_page_layout_es_de_and_ru_fits_boxes_and_search_has_names_once() {
        let _token = gfx::Token::start().expect("GDI+ debe iniciar");
        let settings = Settings::default();
        let fonts = Fonts::new(1.0, &settings.font);
        let mut scratch = Bitmap::new(920, 640);
        let canvas = scratch.canvas();
        let content_x = px(SIDE_W, 1.0) + px(48.0, 1.0);
        let row_w = 920.0 - px(SIDE_W, 1.0) - px(96.0, 1.0);

        let demo_on = usage::demo();
        let mut demo_off = demo_on.clone();
        demo_off.names = false;
        demo_off.projects.clear();
        demo_off.models.clear();
        demo_off.cost = None;
        demo_off.unpriced = false;

        let mut no_cache = demo_on.clone();
        no_cache.cache_read = 0;

        let empty = Usage {
            days: demo_on
                .days
                .iter()
                .map(|d| usage::Day {
                    label: d.label.clone(),
                    claude: 0,
                    gemini: 0,
                })
                .collect(),
            projects: Vec::new(),
            models: Vec::new(),
            claude: 0,
            gemini: 0,
            cache_read: 0,
            cost: None,
            unpriced: false,
            names: false,
        };

        for ui_lang in [Lang::Es, Lang::De, Lang::Ru] {
            let lo_no_cache = compute_layout_in(
                &canvas,
                &fonts,
                1.0,
                920.0,
                640.0,
                PAGE_USAGE,
                "",
                &settings,
                Some(&no_cache),
                0.0,
                &Footer::Idle,
                ui_lang,
            );
            for (tag, sample_u) in [
                ("on", Some(&demo_on)),
                ("off", Some(&demo_off)),
                ("none", None),
                ("empty", Some(&empty)),
            ] {
                let lo = compute_layout_in(
                    &canvas,
                    &fonts,
                    1.0,
                    920.0,
                    640.0,
                    PAGE_USAGE,
                    "",
                    &settings,
                    sample_u,
                    0.0,
                    &Footer::Idle,
                    ui_lang,
                );
                let mut prev_bottom = 0.0f32;
                for block in &lo.blocks {
                    let r = match block {
                        Block::Text { rect, .. }
                        | Block::Row { rect, .. }
                        | Block::ColorEditor { rect, .. }
                        | Block::SwatchStrip { rect, .. }
                        | Block::Usage { rect, .. } => *rect,
                    };
                    assert!(
                        r.x >= content_x - 0.5 && r.right() <= content_x + row_w + 0.5,
                        "{:?}/{tag}: bloque fuera de row_w: {:?}",
                        ui_lang,
                        r
                    );
                    assert!(
                        r.y >= prev_bottom - 0.5,
                        "{:?}/{tag}: solapamiento vertical ({} < {})",
                        ui_lang,
                        r.y,
                        prev_bottom
                    );
                    prev_bottom = r.bottom();
                }

                // Comprueba textos recortados/ajustados dentro de su caja.
                if let Some(u) = sample_u.filter(|u| u.claude + u.gemini > 0) {
                    let ub = lo
                        .blocks
                        .iter()
                        .find(|b| matches!(b, Block::Usage { .. }))
                        .expect("debe incluir Block::Usage");
                    if let Block::Usage {
                        rect,
                        legend_inline,
                        chart_y,
                        lists_y,
                        ..
                    } = ub
                    {
                        let summary = usage_summary_text_for(u, ui_lang);
                        let legend_w = measure_usage_legend(&canvas, &fonts, 1.0);
                        if *legend_inline && u.claude > 0 && u.gemini > 0 {
                            let left_w = rect.w - legend_w - px(12.0, 1.0);
                            let shown = fit_ellipsis(&canvas, &summary, &fonts.row_title, left_w);
                            assert!(canvas.measure(&shown, &fonts.row_title).0 <= left_w + 0.5);
                        }
                        if let Some(ct) = usage_cache_text_for(u, ui_lang) {
                            let ch = canvas.measure_wrapped(&ct, &fonts.small, rect.w).1;
                            let title_h = if *legend_inline {
                                canvas.measure(&summary, &fonts.row_title).1.max(px(18.0, 1.0))
                            } else {
                                canvas.measure_wrapped(&summary, &fonts.row_title, rect.w).1
                            };
                            assert!(
                                rect.y + title_h + px(2.0, 1.0) + ch <= *chart_y + 0.5,
                                "{:?}/{tag}: línea de caché se solapa con el gráfico",
                                ui_lang
                            );
                        }
                        if tag == "on" {
                            assert!(
                                lo.content_h > lo_no_cache.content_h,
                                "{:?}: caché releída debe reservar alto en el layout",
                                ui_lang
                            );
                        }
                        let slot_w = rect.w / u.days.len().max(1) as f32;
                        let max_slot = slot_w - px(4.0, 1.0);
                        for d in &u.days {
                            let shown = fit_ellipsis(&canvas, &d.label, &fonts.small, max_slot);
                            assert!(canvas.measure(&shown, &fonts.small).0 <= max_slot + 0.5);
                        }
                        if lists_y.is_some() {
                            let col_w = ((rect.w - px(32.0, 1.0)) / 2.0).floor();
                            for it in u.projects.iter().chain(u.models.iter()) {
                                let vs = usage_item_value(it);
                                let sv = fit_ellipsis(&canvas, &vs, &fonts.desc, col_w * 0.58);
                                let vw = canvas.measure(&sv, &fonts.desc).0;
                                let nm = (col_w - vw - px(8.0, 1.0)).max(px(20.0, 1.0));
                                let sn = fit_ellipsis(&canvas, &it.label, &fonts.desc, nm);
                                assert!(vw + px(8.0, 1.0) + canvas.measure(&sn, &fonts.desc).0 <= col_w + 0.5);
                            }
                        }
                    }
                    let has_names_row = lo
                        .blocks
                        .iter()
                        .any(|b| matches!(b, Block::Row { id: RowId::Names, .. }));
                    assert_eq!(has_names_row, !u.names, "{:?}/{tag}", ui_lang);
                }
            }
        }

        // Búsqueda incluye RowId::Names una sola vez.
        let lo_search = compute_layout(
            &canvas,
            &fonts,
            1.0,
            920.0,
            640.0,
            PAGE_APPEARANCE,
            "costo",
            &settings,
            Some(&demo_off),
            0.0,
            &Footer::Idle,
        );
        let names_count = lo_search
            .blocks
            .iter()
            .filter(|b| matches!(b, Block::Row { id: RowId::Names, .. }))
            .count();
        assert_eq!(names_count, 1);
    }

    #[test]
    fn sanitize_usage_strips_names_and_cost_when_disallowed() {
        let mut src = usage::demo();
        src.unpriced = true;
        let kept = sanitize_usage(src.clone(), true);
        assert_eq!(kept, src);

        let cleaned = sanitize_usage(src.clone(), false);
        assert_eq!(cleaned.days, src.days);
        assert_eq!(cleaned.claude, src.claude);
        assert_eq!(cleaned.gemini, src.gemini);
        assert_eq!(cleaned.cache_read, src.cache_read);
        assert!(cleaned.projects.is_empty());
        assert!(cleaned.models.is_empty());
        assert_eq!(cleaned.cost, None);
        assert!(!cleaned.unpriced);
        assert!(!cleaned.names);
    }

    #[test]
    fn integrations_page_has_ai_rows_and_alerts_keeps_versions_across_pages_langs_and_scales() {
        let _token = gfx::Token::start().expect("GDI+ debe iniciar");
        let settings = Settings::default();
        let fonts = Fonts::new(1.0, &settings.font);
        let mut scratch = Bitmap::new(920, 640);
        let canvas = scratch.canvas();

        assert_eq!(PAGES, 8);
        assert_eq!(PAGE_INTEGRATIONS, 6);
        assert_eq!(PAGE_PERMISSIONS, 7);

        let ai_rows = [
            RowId::AiClaude,
            RowId::AiAntigravity,
            RowId::AiOther,
            RowId::AiAdvice,
            RowId::AiDirect,
            RowId::AiChange,
        ];

        let lo_int = compute_layout(
            &canvas,
            &fonts,
            1.0,
            920.0,
            640.0,
            PAGE_INTEGRATIONS,
            "",
            &settings,
            None,
            0.0,
            &Footer::Idle,
        );
        let int_rows: Vec<RowId> = lo_int
            .blocks
            .iter()
            .filter_map(|b| match b {
                Block::Row { id, .. } => Some(*id),
                _ => None,
            })
            .collect();
        assert_eq!(int_rows, ai_rows);
        assert!(lo_int.blocks.iter().any(|b| matches!(
            b,
            Block::Text { kind: TextKind::Group, text, .. } if text == "Avisar a las IA"
        )));
        let int_tab_rows: Vec<RowId> = lo_int
            .tab_order
            .iter()
            .filter_map(|(f, _)| match f {
                FocusId::Row(id) => Some(*id),
                _ => None,
            })
            .collect();
        assert_eq!(int_tab_rows, ai_rows);
        for p in 0..PAGES {
            assert!(lo_int.tab_order.iter().any(|(f, _)| *f == FocusId::Nav(p)));
        }

        let lo_alerts = compute_layout(
            &canvas,
            &fonts,
            1.0,
            920.0,
            640.0,
            PAGE_ALERTS,
            "",
            &settings,
            None,
            0.0,
            &Footer::Idle,
        );
        let alerts_rows: Vec<RowId> = lo_alerts
            .blocks
            .iter()
            .filter_map(|b| match b {
                Block::Row { id, .. } => Some(*id),
                _ => None,
            })
            .collect();
        assert_eq!(
            alerts_rows,
            vec![
                RowId::Notify,
                RowId::NotifyFirst,
                RowId::NotifySecond,
                RowId::NotifyPace,
                RowId::CheckUpdates,
            ]
        );
        for id in ai_rows {
            assert!(!alerts_rows.contains(&id), "Avisos no debe incluir {:?}", id);
        }
        assert!(lo_alerts.blocks.iter().any(|b| matches!(
            b,
            Block::Text { kind: TextKind::Group, text, .. } if text == "Versiones"
        )));
        assert!(!lo_alerts.blocks.iter().any(|b| matches!(
            b,
            Block::Text { kind: TextKind::Group, text, .. } if text == "Avisar a las IA"
        )));

        // Recorre todas las páginas (incluida Integraciones), los 9 idiomas y escalas 1.0 / 1.5.
        let demo = usage::demo();
        for info in &lang::LANGUAGES {
            let ui_lang = info.lang;
            for k in [1.0f32, 1.5f32] {
                let w = px(BASE_W, k);
                let h = px(BASE_H, k);
                let fl_fonts = Fonts::for_lang(k, &settings.font, ui_lang);
                let content_x = px(SIDE_W, k) + px(48.0, k);
                let row_w = (w - px(SIDE_W, k) - px(96.0, k)).max(px(240.0, k));

                for p in 0..PAGES {
                    let lo = compute_layout_in(
                        &canvas,
                        &fl_fonts,
                        k,
                        w,
                        h,
                        p,
                        "",
                        &settings,
                        Some(&demo),
                        0.0,
                        &Footer::Idle,
                        ui_lang,
                    );
                    let mut prev_bottom = 0.0f32;
                    for block in &lo.blocks {
                        let r = match block {
                            Block::Text { rect, .. }
                            | Block::Row { rect, .. }
                            | Block::ColorEditor { rect, .. }
                            | Block::SwatchStrip { rect, .. }
                            | Block::Usage { rect, .. } => *rect,
                        };
                        assert!(
                            r.x >= content_x - 0.5 && r.right() <= content_x + row_w + 0.5,
                            "{}/{k}/p{p}: bloque fuera de row_w: {:?}",
                            info.code,
                            r
                        );
                        assert!(
                            r.y >= prev_bottom - 0.5,
                            "{}/{k}/p{p}: solapamiento vertical ({} < {})",
                            info.code,
                            r.y,
                            prev_bottom
                        );
                        prev_bottom = r.bottom();
                    }
                    if p == PAGE_INTEGRATIONS {
                        let nav_r = lo.nav_rects[p];
                        let nav_avail = (nav_r.w - px(48.0, k)).max(px(16.0, k));
                        let label = lang::pick_for(ui_lang, NAV_ITEMS[p].0);
                        assert_eq!(
                            fit_ellipsis(&canvas, label, &fl_fonts.body, nav_avail),
                            label,
                            "{}/{k}: etiqueta de Integraciones recortada: {label:?}",
                            info.code
                        );
                    }
                }
            }
        }
    }

    #[test]
    #[ignore]
    fn capture_pages_to_png() {
        let _token = gfx::Token::start().expect("GDI+ debe iniciar");
        let active = std::env::var("AQB_LANG")
            .ok()
            .and_then(|v| lang::from_code(&v.to_ascii_lowercase()))
            .unwrap_or(Lang::Es);
        let mode = match std::env::var("AQB_MODE")
            .ok()
            .map(|v| v.to_ascii_lowercase())
            .as_deref()
        {
            Some("claro") => "claro",
            _ => "oscuro",
        };
        let tag = active.code();
        lang::set(active);
        let out_dir = PathBuf::from("target/settings-captures").join(format!("{}-{}", tag, mode));
        let mut s = Settings::default();
        s.set_mode(mode);
        let demo_on = usage::demo();
        let mut demo_off = demo_on.clone();
        demo_off.names = false;
        demo_off.projects.clear();
        demo_off.models.clear();
        demo_off.cost = None;
        demo_off.unpriced = false;
        let consent_on = Consent {
            usage: true,
            account: true,
            plan: true,
            gemini: true,
            names: true,
            handoff: false,
            share_file: false,
        };
        let consent_off = Consent {
            usage: true,
            account: true,
            plan: true,
            gemini: true,
            names: false,
            handoff: false,
            share_file: false,
        };
        let names = [
            "uso",
            "apariencia",
            "colores",
            "ventana",
            "avisos",
            "atajos",
            "integraciones",
            "permisos",
        ];
        for (i, name) in names.iter().enumerate() {
            let bmp = render_page_full(i, 1.0, &s, &consent_on, Some(&demo_on), &Footer::Idle);
            assert_eq!(bmp.width(), 920);
            assert_eq!(bmp.height(), 640);
            bmp.save_png(&out_dir.join(format!("{}_{}.png", i, name)))
                .expect("guardar PNG");
        }
        let bmp_sin = render_page_full(
            PAGE_USAGE,
            1.0,
            &s,
            &consent_off,
            Some(&demo_off),
            &Footer::Idle,
        );
        assert_eq!(bmp_sin.width(), 920);
        assert_eq!(bmp_sin.height(), 640);
        bmp_sin
            .save_png(&out_dir.join("0_uso_sin_permiso.png"))
            .expect("guardar PNG");

        let mut s_tira = s.clone();
        s_tira.taskbar = true;
        s_tira.keep_floating = true;
        let bmp_tira = render_page_full(
            PAGE_WINDOW,
            1.0,
            &s_tira,
            &consent_on,
            Some(&demo_on),
            &Footer::Idle,
        );
        assert_eq!(bmp_tira.width(), 920);
        assert_eq!(bmp_tira.height(), 640);
        bmp_tira
            .save_png(&out_dir.join("3_ventana_tira.png"))
            .expect("guardar PNG");

        // Una página completa con versión disponible y recortes de la barra lateral para cada estado del pie.
        let avail = Footer::Available("1.4.0".into());
        let bmp_avail = render_page_full(PAGE_ALERTS, 1.0, &s, &consent_on, Some(&demo_on), &avail);
        assert_eq!(bmp_avail.width(), 920);
        assert_eq!(bmp_avail.height(), 640);
        bmp_avail
            .save_png(&out_dir.join("4_avisos_disponible.png"))
            .expect("guardar PNG");

        let bmp_alerts_end = render_page_scrolled(
            PAGE_ALERTS,
            1.0,
            &s,
            &consent_on,
            Some(&demo_on),
            &Footer::Idle,
            f32::MAX,
        );
        assert_eq!(bmp_alerts_end.width(), 920);
        assert_eq!(bmp_alerts_end.height(), 640);
        bmp_alerts_end
            .save_png(&out_dir.join("4_avisos_final.png"))
            .expect("guardar PNG");

        let side_w = SIDE_W as i32;
        let footer_states = [
            ("idle", Footer::Idle),
            ("checking", Footer::Checking),
            ("uptodate", Footer::UpToDate),
            ("offline", Footer::Offline),
            ("failed", Footer::Failed),
            ("available", avail),
            ("downloading", Footer::Downloading("1.4.0".into(), 42)),
            ("installing", Footer::Installing("1.4.0".into())),
        ];
        for (st_name, ft) in &footer_states {
            let full = render_page_full(PAGE_APPEARANCE, 1.0, &s, &consent_on, Some(&demo_on), ft);
            let mut side = Bitmap::new(side_w, full.height());
            let src = full.pixels();
            let dst = side.pixels_mut();
            let fw = full.width() as usize;
            let sw = side_w as usize;
            for y in 0..full.height() as usize {
                dst[y * sw..(y + 1) * sw].copy_from_slice(&src[y * fw..y * fw + sw]);
            }
            side.save_png(&out_dir.join(format!("pie_{}.png", st_name)))
                .expect("guardar PNG del pie");
        }
    }

    // Herramienta manual: guarda fotogramas PNG en AQB_FRAMES para revisarlos a ojo.
    #[test]
    #[ignore]
    fn animation_frames() {
        let Some(dir) = std::env::var_os("AQB_FRAMES").filter(|v| !v.is_empty()) else {
            return;
        };
        let out_dir = PathBuf::from(dir);
        let _token = gfx::Token::start().expect("GDI+ debe iniciar");
        let k = 1.0f32;
        let w = (BASE_W * k).round() as i32;
        let h = (BASE_H * k).round() as i32;
        let consent = Consent::default();
        let wheel_bmp = build_wheel_bitmap(px(220.0, k) as i32);
        let offsets = [0u64, 45, 90, 135, 200];
        let mut total_ms = 0.0f64;
        let mut frames = 0usize;

        // Página Apariencia: estilo, hover y pestaña lateral en movimiento.
        let mut settings = Settings::default();
        let fonts = Fonts::new(k, &settings.font);
        let hsv = gfx::to_hsv(color_or(&settings, COLOR_KEYS[1]));
        let mut bmp = Bitmap::new(w, h);
        let layout0 = {
            let canvas = bmp.canvas();
            compute_layout(
                &canvas,
                &fonts,
                k,
                w as f32,
                h as f32,
                PAGE_APPEARANCE,
                "",
                &settings,
                None,
                0.0,
                &Footer::Idle,
            )
        };
        let base0 = Instant::now();
        let mut an0 = Anims::new();
        {
            // Fotograma inicial asentado antes del cambio.
            let mut canvas = bmp.canvas();
            let init_args = PaintArgs {
                layout: &layout0,
                fonts: &fonts,
                palette: Palette::from_settings(&settings),
                scale: k,
                page: PAGE_COLORS,
                query: "",
                settings: &settings,
                consent: &consent,
                usage: None,
                startup: false,
                ai_claude: false,
                ai_antigravity: false,
                edit_key_idx: 1,
                hsv,
                wheel_bmp: &wheel_bmp,
                hover: None,
                pressed: None,
                focus: None,
                show_focus_ring: false,
                draw_edit_text: true,
                capture: None,
                capture_msg: None,
                footer: &Footer::Idle,
            };
            an0.begin(base0, true);
            paint_all(&mut canvas, &init_args, &mut an0);
            an0.end();
        }
        settings.style = "clasico".to_string();
        for ms in offsets {
            let t = base0 + std::time::Duration::from_millis(ms);
            {
                let mut canvas = bmp.canvas();
                let args = PaintArgs {
                    layout: &layout0,
                    fonts: &fonts,
                    palette: Palette::from_settings(&settings),
                    scale: k,
                    page: PAGE_APPEARANCE,
                    query: "",
                    settings: &settings,
                    consent: &consent,
                    usage: None,
                    startup: false,
                    ai_claude: false,
                    ai_antigravity: false,
                    edit_key_idx: 1,
                    hsv,
                    wheel_bmp: &wheel_bmp,
                    hover: Some(HitTarget::DropBtn(RowId::Theme)),
                    pressed: None,
                    focus: None,
                    show_focus_ring: false,
                    draw_edit_text: true,
                    capture: None,
                    capture_msg: None,
                    footer: &Footer::Idle,
                };
                an0.begin(t, true);
                let t0 = Instant::now();
                paint_all(&mut canvas, &args, &mut an0);
                total_ms += t0.elapsed().as_secs_f64() * 1000.0;
                frames += 1;
                an0.end();
            }
            bmp.save_png(&out_dir.join(format!("p0_{:03}ms.png", ms)))
                .expect("guardar PNG");
        }

        // Página Ventana: interruptor cambiando de estado.
        let mut settings2 = Settings::default();
        settings2.taskbar = false;
        let layout2 = {
            let canvas = bmp.canvas();
            compute_layout(
                &canvas,
                &fonts,
                k,
                w as f32,
                h as f32,
                PAGE_WINDOW,
                "",
                &settings2,
                None,
                0.0,
                &Footer::Idle,
            )
        };
        let base2 = Instant::now();
        let mut an2 = Anims::new();
        {
            let mut canvas = bmp.canvas();
            let init_args = PaintArgs {
                layout: &layout2,
                fonts: &fonts,
                palette: Palette::from_settings(&settings2),
                scale: k,
                page: PAGE_WINDOW,
                query: "",
                settings: &settings2,
                consent: &consent,
                usage: None,
                startup: false,
                ai_claude: false,
                ai_antigravity: false,
                edit_key_idx: 1,
                hsv,
                wheel_bmp: &wheel_bmp,
                hover: None,
                pressed: None,
                focus: None,
                show_focus_ring: false,
                draw_edit_text: true,
                capture: None,
                capture_msg: None,
                footer: &Footer::Idle,
            };
            an2.begin(base2, true);
            paint_all(&mut canvas, &init_args, &mut an2);
            an2.end();
        }
        settings2.taskbar = true;
        for ms in offsets {
            let t = base2 + std::time::Duration::from_millis(ms);
            {
                let mut canvas = bmp.canvas();
                let args = PaintArgs {
                    layout: &layout2,
                    fonts: &fonts,
                    palette: Palette::from_settings(&settings2),
                    scale: k,
                    page: PAGE_WINDOW,
                    query: "",
                    settings: &settings2,
                    consent: &consent,
                    usage: None,
                    startup: false,
                    ai_claude: false,
                    ai_antigravity: false,
                    edit_key_idx: 1,
                    hsv,
                    wheel_bmp: &wheel_bmp,
                    hover: Some(HitTarget::Toggle(RowId::Taskbar)),
                    pressed: None,
                    focus: None,
                    show_focus_ring: false,
                    draw_edit_text: true,
                    capture: None,
                    capture_msg: None,
                    footer: &Footer::Idle,
                };
                an2.begin(t, true);
                let t0 = Instant::now();
                paint_all(&mut canvas, &args, &mut an2);
                total_ms += t0.elapsed().as_secs_f64() * 1000.0;
                frames += 1;
                an2.end();
            }
            bmp.save_png(&out_dir.join(format!("p2_{:03}ms.png", ms)))
                .expect("guardar PNG");
        }

        if frames > 0 {
            println!("paint_all promedio: {:.2} ms", total_ms / frames as f64);
        }
    }
}
