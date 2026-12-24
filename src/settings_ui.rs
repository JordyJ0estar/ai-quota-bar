// Ventana de Ajustes dibujada a mano con GDI+ (puerto de Ajustes.cs).
// Solo dos controles hijos reales (EDIT de búsqueda y EDIT hex) con colores oscuros vía WM_CTLCOLOREDIT.
use std::cell::{Cell, RefCell};
use std::ffi::OsStr;
use std::mem::{size_of, zeroed};
use std::ptr;

use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, ClientToScreen, CreateFontW, CreateSolidBrush, DeleteObject, DrawTextW,
    EndPaint, FillRect, GetDC, GetDeviceCaps, GetMonitorInfoW, InvalidateRect, MonitorFromWindow,
    ReleaseDC, SetBkColor, SetBkMode, SetTextColor, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS,
    DEFAULT_CHARSET, DEFAULT_PITCH, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, FF_DONTCARE,
    FW_NORMAL, HBRUSH, HDC, HFONT, HGDIOBJ, LOGFONTW, LOGPIXELSY, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, OUT_DEFAULT_PRECIS, PAINTSTRUCT, SRCCOPY, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::{
    DRAWITEMSTRUCT, EM_LIMITTEXT, EM_SETCUEBANNER, MEASUREITEMSTRUCT, ODS_SELECTED, ODT_MENU,
    WM_MOUSELEAVE,
};
use windows_sys::Win32::UI::Controls::Dialogs::{
    ChooseFontW, CF_FORCEFONTEXIST, CF_INITTOLOGFONTSTRUCT, CF_NOSCRIPTSEL, CF_NOVERTFONTS,
    CF_SCREENFONTS, CF_TTONLY, CHOOSEFONTW,
};
use windows_sys::Win32::UI::HiDpi::AdjustWindowRectExForDpi;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, GetKeyState, ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, TME_LEAVE,
    TRACKMOUSEEVENT, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_LEFT, VK_NEXT, VK_PRIOR, VK_RETURN,
    VK_RIGHT, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CallWindowProcW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu,
    DestroyWindow, GetClientRect, GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW,
    IsWindow, LoadCursorW, LoadImageW, MessageBoxW, MoveWindow, RegisterClassExW, SendMessageW,
    SetCursor, SetForegroundWindow, SetMenuInfo, SetWindowLongPtrW, SetWindowPos, SetWindowTextW,
    ShowWindow, MENUINFO, MF_OWNERDRAW, MIM_BACKGROUND, WM_DRAWITEM, WM_MEASUREITEM,
    TrackPopupMenuEx, CS_HREDRAW, CS_VREDRAW, EN_CHANGE, EN_KILLFOCUS, EN_SETFOCUS,
    ES_AUTOHSCROLL, ES_LEFT, ES_UPPERCASE, GCLP_HICON, GWLP_WNDPROC, HICON, HMENU, HTCLIENT,
    IDC_ARROW, IDC_CROSS, IDC_HAND, IDC_IBEAM, IDYES, IMAGE_ICON, LR_DEFAULTSIZE, LR_SHARED,
    MB_ICONQUESTION, MB_ICONWARNING, MB_YESNO, SWP_NOACTIVATE,
    SWP_NOZORDER, SW_HIDE, SW_SHOW, SW_SHOWNA, TPM_LEFTALIGN, TPM_RETURNCMD, TPM_RIGHTBUTTON,
    TPM_TOPALIGN, WM_CAPTURECHANGED, WM_CHAR, WM_CLOSE, WM_COMMAND, WM_CTLCOLOREDIT,
    WM_DPICHANGED, WM_ERASEBKGND, WM_GETICON, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCDESTROY, WM_PAINT, WM_RBUTTONUP, WM_SETCURSOR,
    WM_SETFONT, WM_SETICON, WNDCLASSEXW, WNDPROC, WS_CAPTION, WS_CHILD, WS_CLIPCHILDREN,
    WS_EX_APPWINDOW, WS_EX_TOPMOST, WS_OVERLAPPED, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
};

use crate::app;
use crate::config::{is_hex, Consent, Paths, Settings, Startup, THEMES};
use crate::gfx::{self, Align, Bitmap, Canvas, Color, Font, Rect, Weight};
use crate::util::wide_str;

// Paleta Sk de Ajustes.cs.
const C_BG: Color = Color::rgb(0x26, 0x26, 0x24);
const C_SIDE: Color = Color::rgb(0x1F, 0x1E, 0x1D);
const C_TEXT: Color = Color::rgb(0xF5, 0xF4, 0xEF);
const C_MUTED: Color = Color::rgb(0xA3, 0xA3, 0xA3);
const C_LINE: Color = Color::rgb(0x3A, 0x3A, 0x38);
const C_ACCENT: Color = Color::rgb(0x00, 0x9C, 0xA6);
const C_CTRL: Color = Color::rgb(0x30, 0x30, 0x2E);
const C_HOVER: Color = Color::rgb(0x3A, 0x3A, 0x37);
const C_ACTIVE: Color = Color::rgb(0x45, 0x45, 0x3F);
const C_OFF: Color = Color::rgb(0x5A, 0x5A, 0x55);
const C_DANGER: Color = Color::rgb(0xE5, 0x48, 0x4D);
const C_NAV_HOVER: Color = Color::rgb(42, 42, 40);
const C_NAV_IDLE: Color = Color::rgb(220, 220, 214);

// Glifos de Segoe MDL2 Assets (idénticos a Ajustes.cs).
const G_CHEVRON: &str = "\u{E70D}";
const G_SEARCH: &str = "\u{E721}";
const G_APARIENCIA: &str = "\u{E771}";
const G_COLORES: &str = "\u{E790}";
const G_VENTANA: &str = "\u{E8A7}";
const G_PERMISOS: &str = "\u{EA18}";
const G_FONT: &str = "\u{E8D2}";
const G_RESET: &str = "\u{E72C}";
const G_SAVE: &str = "\u{E734}";
const G_REVOKE: &str = "\u{E74D}";

const BASE_W: f32 = 920.0;
const BASE_H: f32 = 640.0;
const SIDE_W: f32 = 220.0;

const COLOR_KEYS: [&str; 3] = ["fg", "bg", "bar"];
const NAV_ITEMS: [(&str, &str, usize); 4] = [
    ("Apariencia", G_APARIENCIA, 0),
    ("Colores", G_COLORES, 0),
    ("Ventana", G_VENTANA, 0),
    ("Permisos", G_PERMISOS, 1),
];
const NAV_GROUPS: [&str; 2] = ["Preferencias", "Privacidad"];

const ID_EDIT_SEARCH: usize = 101;
const ID_EDIT_HEX: usize = 102;
const CLASS_NAME: &str = "AIQuotaBarSettingsWindow";
const APP_TITLE: &str = "AI Quota Bar";
const APP_VERSION_LABEL: &str = concat!("AI Quota Bar ", env!("CARGO_PKG_VERSION"));
const WIN_TITLE: &str = "Ajustes · AI Quota Bar";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RowId {
    Style,
    Theme,
    Font,
    Opacity,
    ResetLook,
    ColorTarget,
    Favorites,
    Taskbar,
    Pinned,
    Minimized,
    ShowClaude,
    ShowGemini,
    Startup,
    Usage,
    Account,
    Plan,
    Gemini,
    Revoke,
}

struct RowSpec {
    id: RowId,
    title: &'static str,
    desc: &'static str,
    keywords: &'static str,
    line: bool,
}

const ALL_ROWS: [RowSpec; 18] = [
    // Apariencia
    RowSpec {
        id: RowId::Style,
        title: "Estilo",
        desc: "Moderno: límites de cada IA con barra. Clásico: agrega la tabla con promedios y output.",
        keywords: "",
        line: true,
    },
    RowSpec {
        id: RowId::Theme,
        title: "Tema",
        desc: "Colores del widget. Si cambias un color a mano, el tema pasa a Personalizado.",
        keywords: "",
        line: true,
    },
    RowSpec {
        id: RowId::Font,
        title: "Fuente",
        desc: "Familia y tamaño del texto del widget. Una monoespaciada alinea mejor las columnas.",
        keywords: "letra tipografia",
        line: true,
    },
    RowSpec {
        id: RowId::Opacity,
        title: "Transparencia",
        desc: "Deja ver lo que hay detrás del widget.",
        keywords: "opacidad",
        line: true,
    },
    RowSpec {
        id: RowId::ResetLook,
        title: "Restablecer apariencia",
        desc: "Vuelve al estilo y al tema por defecto. No toca fijar, minimizar ni tus favoritos.",
        keywords: "",
        line: false,
    },
    // Colores
    RowSpec {
        id: RowId::ColorTarget,
        title: "Color que editas",
        desc: "Tono y saturación en la rueda, brillo en la barra. Un color propio deja el tema como Personalizado.",
        keywords: "texto fondo barras rueda hex rgb",
        line: true,
    },
    RowSpec {
        id: RowId::Favorites,
        title: "Favoritos",
        desc: "Clic aplica el favorito al color que editas; clic derecho lo quita. Hasta 24.",
        keywords: "guardar",
        line: false,
    },
    // Ventana
    RowSpec {
        id: RowId::Taskbar,
        title: "Mostrar en la barra de tareas",
        desc: "Una tira junto al reloj con los límites de 5 horas y semanal de cada IA. Al pasar el mouse muestra el widget; un clic lo deja abierto; clic derecho abre el menú.",
        keywords: "taskbar barra reloj bandeja",
        line: true,
    },
    RowSpec {
        id: RowId::Pinned,
        title: "Fijar encima de otras ventanas",
        desc: "El widget queda sobre las demás ventanas. Para ocultarlo en la bandeja hay que soltarlo.",
        keywords: "",
        line: true,
    },
    RowSpec {
        id: RowId::Minimized,
        title: "Mostrar minimizado",
        desc: "Una sola línea con el plan de 5 horas y el semanal, o el total de hoy.",
        keywords: "",
        line: false,
    },
    RowSpec {
        id: RowId::ShowClaude,
        title: "Mostrar Claude",
        desc: "Sus límites y tokens en el widget y en la tira.",
        keywords: "ocultar desactivar ia",
        line: true,
    },
    RowSpec {
        id: RowId::ShowGemini,
        title: "Mostrar Gemini",
        desc: "Sus límites y tokens de Antigravity. Necesita el permiso de Gemini.",
        keywords: "ocultar desactivar ia",
        line: false,
    },
    RowSpec {
        id: RowId::Startup,
        title: "Abrir al iniciar sesión",
        desc: "Abre el widget al entrar a Windows y lo aprueba en Aplicaciones de inicio. Si lo dejaste oculto, arranca en la bandeja.",
        keywords: "arranque windows",
        line: false,
    },
    // Permisos
    RowSpec {
        id: RowId::Usage,
        title: "Uso de tokens de este PC",
        desc: "Necesario. Solo lee contadores de tokens y fechas; el contenido de tus conversaciones se descarta.",
        keywords: "",
        line: true,
    },
    RowSpec {
        id: RowId::Account,
        title: "Mostrar mi cuenta",
        desc: "Email y organización de la cuenta de Claude conectada en este equipo.",
        keywords: "email",
        line: true,
    },
    RowSpec {
        id: RowId::Plan,
        title: "Límites reales del plan",
        desc: "Usa el token de sesión de Claude Code solo en memoria para consultar api.anthropic.com, igual que /usage.",
        keywords: "token limite",
        line: true,
    },
    RowSpec {
        id: RowId::Gemini,
        title: "Límites y tokens de Gemini",
        desc: "Ejecuta `agy usage` para leer los límites y lee los contadores locales de Antigravity. No lee tus credenciales.",
        keywords: "gemini antigravity agy limite",
        line: false,
    },
    RowSpec {
        id: RowId::Revoke,
        title: "Revocar todos los permisos",
        desc: "Borra permisos y cachés del widget y lo cierra. Al abrirlo de nuevo te volverá a preguntar.",
        keywords: "",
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
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HitTarget {
    SearchBox,
    Nav(usize),
    Close,
    StyleSeg(usize),
    ThemeBtn,
    FontBtn,
    OpacitySlider,
    ResetBtn,
    ColorSeg(usize),
    Wheel,
    Bright,
    HexBox,
    SaveFavBtn,
    FavCell(usize),
    Toggle(RowId),
    RevokeBtn,
    ScrollThumb,
    ScrollTrack,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum DragTarget {
    OpacitySlider,
    Wheel,
    Bright,
    Scroll { grab_offset: f32 },
}

// Acciones que disparan cambios de app o diálogos modales: siempre se ejecutan fuera de cualquier borrow de UI.
enum Action {
    None,
    ChangeStyle(&'static str),
    OpenThemeMenu(Rect),
    PickFont,
    ChangeOpacity(f64),
    ResetLook,
    ChangeColor(String, String),
    SaveFav,
    RemoveFav(String),
    ToggleTaskbar(bool),
    TogglePinned(bool),
    ToggleMinimized(bool),
    ToggleShowClaude(bool),
    ToggleShowGemini(bool),
    ToggleStartup(bool),
    ToggleAccount(bool),
    TogglePlan(bool),
    ToggleGemini(bool),
    Revoke,
    CloseWindow,
    FocusEdit(HWND),
    FocusMain,
    ClearSearchAndSelect(usize),
}

// --- Fuentes escaladas ---

struct Fonts {
    scale: f32,
    title: Font,
    group: Font,
    row_title: Font,
    desc: Font,
    body: Font,
    mono: Font,
    glyph: Font,
    small: Font,
    font_btn: Font,
    font_btn_family: String,
}

impl Fonts {
    fn new(scale: f32, user_font: &str) -> Self {
        let pt = |p: f32| p * (96.0 / 72.0) * scale;
        Self {
            scale,
            title: Font::new("Segoe UI", pt(15.0), Weight::Bold),
            group: Font::new("Segoe UI", pt(11.0), Weight::SemiBold),
            row_title: Font::new("Segoe UI", pt(10.0), Weight::SemiBold),
            desc: Font::new("Segoe UI", pt(9.0), Weight::Regular),
            body: Font::new("Segoe UI", pt(9.5), Weight::Regular),
            mono: Font::new("Consolas", pt(10.0), Weight::Regular),
            glyph: Font::new("Segoe MDL2 Assets", pt(11.0), Weight::Regular),
            small: Font::new("Segoe UI", pt(8.5), Weight::Regular),
            font_btn: Font::new(user_font, pt(10.0), Weight::Regular),
            font_btn_family: user_font.to_string(),
        }
    }

    fn ensure_user_font(&mut self, family: &str) {
        if self.font_btn_family != family {
            let size = 10.0 * (96.0 / 72.0) * self.scale;
            self.font_btn = Font::new(family, size, Weight::Regular);
            self.font_btn_family = family.to_string();
        }
    }
}

// --- Bloques y layout ---

/// Textos de página: título de sección, grupo y aviso de búsqueda sin resultados.
#[derive(Clone, Copy)]
enum TextKind {
    Header,
    Group,
    Empty,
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
}

#[derive(Default)]
struct Layout {
    client_w: f32,
    client_h: f32,
    side_w: f32,
    search_box: Rect,
    search_edit: Rect,
    nav_groups: Vec<(&'static str, Rect)>,
    nav_rects: [Rect; 4],
    brand_rect: Rect,
    close_btn: Rect,
    blocks: Vec<Block>,
    hits: Vec<(Rect, HitTarget)>,
    tab_order: Vec<(FocusId, Option<Rect>)>,
    hex_edit: Option<Rect>,
    wheel_rect: Option<Rect>,
    bright_rect: Option<Rect>,
    opacity_slider: Option<Rect>,
    fav_cells: Vec<(Rect, String)>,
    content_h: f32,
    max_scroll: f32,
    scroll_track: Option<Rect>,
    scroll_thumb: Option<Rect>,
}

fn px(v: f32, k: f32) -> f32 {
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
            other => other,
        };
        out.push(base);
    }
    out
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

fn opacity_step(opacity: f64) -> i32 {
    ((1.0 - opacity) * 10.0).round().clamp(0.0, 7.0) as i32
}

fn row_ctrl_size(id: RowId, k: f32) -> (f32, f32) {
    match id {
        RowId::Style => (px(6.0, k) + px(96.0, k) * 2.0, px(36.0, k)),
        RowId::Theme | RowId::Font => (px(240.0, k), px(36.0, k)),
        RowId::Opacity => (px(240.0, k), px(26.0, k)),
        RowId::ResetLook => (px(150.0, k), px(36.0, k)),
        RowId::ColorTarget => (px(6.0, k) + px(100.0, k) * 3.0, px(36.0, k)),
        RowId::Favorites => (px(170.0, k), px(36.0, k)),
        RowId::Taskbar
        | RowId::Pinned
        | RowId::Minimized
        | RowId::ShowClaude
        | RowId::ShowGemini
        | RowId::Startup
        | RowId::Usage
        | RowId::Account
        | RowId::Plan
        | RowId::Gemini => (px(42.0, k), px(24.0, k)),
        RowId::Revoke => (px(130.0, k), px(36.0, k)),
    }
}

fn compute_layout(
    measure_canvas: &Canvas<'_>,
    fonts: &Fonts,
    scale: f32,
    client_w: f32,
    client_h: f32,
    page: usize,
    query: &str,
    settings: &Settings,
    scroll_y: f32,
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
    let search_box = Rect::new(px(16.0, k), px(16.0, k), item_w, px(38.0, k));
    let edit_h = (measure_canvas.measure("Ag", &fonts.body).1 + 2.0).min(search_box.h - px(8.0, k));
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

    let mut sy = px(70.0, k);
    let mut last_group: Option<usize> = None;
    for (i, &(_, _, grp)) in NAV_ITEMS.iter().enumerate() {
        if last_group != Some(grp) {
            if i > 0 {
                sy += px(10.0, k);
            }
            last_group = Some(grp);
            let gh = measure_canvas.measure(NAV_GROUPS[grp], &fonts.small).1;
            lo.nav_groups.push((
                NAV_GROUPS[grp],
                Rect::new(px(20.0, k), sy, item_w - px(8.0, k), gh),
            ));
            sy += px(26.0, k);
        }
        let r = Rect::new(px(16.0, k), sy, item_w, px(38.0, k));
        lo.nav_rects[i] = r;
        lo.hits.push((r, HitTarget::Nav(i)));
        lo.tab_order.push((FocusId::Nav(i), None));
        sy += px(40.0, k);
    }

    let brand_h = measure_canvas.measure(APP_VERSION_LABEL, &fonts.small).1;
    lo.brand_rect = Rect::new(
        px(20.0, k),
        client_h - px(82.0, k),
        item_w - px(8.0, k),
        brand_h,
    );
    let close_btn = Rect::new(px(16.0, k), client_h - px(56.0, k), item_w, px(36.0, k));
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
        let (cw, ch) = row_ctrl_size(id, k);
        let text_w = (row_w - cw - px(40.0, k)).max(px(120.0, k));
        let top_pad = px(16.0, k);
        let title_h = measure_canvas.measure(spec.title, &fonts.row_title).1;
        let desc_h = measure_canvas
            .measure_wrapped(spec.desc, &fonts.desc, text_w)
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

    let q_trimmed = query.trim();
    let q_folded = fold(q_trimmed);
    if !q_folded.is_empty() {
        push_header(&mut protos, "Resultados".to_string());
        let mut found = 0usize;
        for spec in &ALL_ROWS {
            let hay = fold(&format!("{} {} {}", spec.title, spec.desc, spec.keywords));
            if hay.contains(&q_folded) {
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
            let msg = format!("Sin resultados para «{}».", q_trimmed);
            let pt = px(8.0, k);
            let th = measure_canvas.measure_wrapped(&msg, &fonts.body, row_w).1;
            protos.push(Proto::Text(TextKind::Empty, msg, pt, pt + th + px(8.0, k)));
        }
    } else {
        match page.min(3) {
            0 => {
                push_header(&mut protos, "Apariencia".to_string());
                push_row(&mut protos, RowId::Style);
                push_row(&mut protos, RowId::Theme);
                push_row(&mut protos, RowId::Font);
                push_row(&mut protos, RowId::Opacity);
                push_group(&mut protos, "Restablecer");
                push_row(&mut protos, RowId::ResetLook);
            }
            1 => {
                push_header(&mut protos, "Colores".to_string());
                push_row(&mut protos, RowId::ColorTarget);
                push_editor(&mut protos);
                push_row(&mut protos, RowId::Favorites);
                push_favs(&mut protos);
            }
            2 => {
                push_header(&mut protos, "Ventana".to_string());
                push_row(&mut protos, RowId::Taskbar);
                push_row(&mut protos, RowId::Pinned);
                push_row(&mut protos, RowId::Minimized);
                push_group(&mut protos, "IA visibles");
                push_row(&mut protos, RowId::ShowClaude);
                push_row(&mut protos, RowId::ShowGemini);
                push_group(&mut protos, "Inicio");
                push_row(&mut protos, RowId::Startup);
            }
            _ => {
                push_header(&mut protos, "Permisos".to_string());
                push_row(&mut protos, RowId::Usage);
                push_row(&mut protos, RowId::Account);
                push_row(&mut protos, RowId::Plan);
                push_row(&mut protos, RowId::Gemini);
                push_group(&mut protos, "Zona de riesgo");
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
            | Proto::SwatchStrip { h, .. } => *h,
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
                    match id {
                        RowId::Style => {
                            let seg_w = (ctrl_rect.w - px(6.0, k)) / 2.0;
                            for i in 0..2 {
                                let sr = Rect::new(
                                    ctrl_rect.x + px(3.0, k) + i as f32 * seg_w,
                                    ctrl_rect.y + px(3.0, k),
                                    seg_w,
                                    ctrl_rect.h - px(6.0, k),
                                );
                                lo.hits.push((sr, HitTarget::StyleSeg(i)));
                            }
                        }
                        RowId::Theme => lo.hits.push((ctrl_rect, HitTarget::ThemeBtn)),
                        RowId::Font => lo.hits.push((ctrl_rect, HitTarget::FontBtn)),
                        RowId::Opacity => {
                            let slider = Rect::new(
                                ctrl_rect.x,
                                ctrl_rect.y,
                                px(180.0, k),
                                ctrl_rect.h,
                            );
                            lo.opacity_slider = Some(slider);
                            lo.hits.push((slider, HitTarget::OpacitySlider));
                        }
                        RowId::ResetLook => lo.hits.push((ctrl_rect, HitTarget::ResetBtn)),
                        RowId::ColorTarget => {
                            let seg_w = (ctrl_rect.w - px(6.0, k)) / 3.0;
                            for i in 0..3 {
                                let sr = Rect::new(
                                    ctrl_rect.x + px(3.0, k) + i as f32 * seg_w,
                                    ctrl_rect.y + px(3.0, k),
                                    seg_w,
                                    ctrl_rect.h - px(6.0, k),
                                );
                                lo.hits.push((sr, HitTarget::ColorSeg(i)));
                            }
                        }
                        RowId::Favorites => lo.hits.push((ctrl_rect, HitTarget::SaveFavBtn)),
                        RowId::Taskbar
                        | RowId::Pinned
                        | RowId::Minimized
                        | RowId::ShowClaude
                        | RowId::ShowGemini
                        | RowId::Startup
                        | RowId::Account
                        | RowId::Plan
                        | RowId::Gemini => lo.hits.push((ctrl_rect, HitTarget::Toggle(id))),
                        RowId::Usage => {}
                        RowId::Revoke => lo.hits.push((ctrl_rect, HitTarget::RevokeBtn)),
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
                    content_x + size + px(82.0, k),
                    y + px(20.0, k),
                    px(56.0, k),
                    size - px(8.0, k),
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
    scale: f32,
    page: usize,
    query: &'a str,
    settings: &'a Settings,
    consent: &'a Consent,
    startup: bool,
    edit_key_idx: usize,
    hsv: (f64, f64, f64),
    wheel_bmp: &'a Bitmap,
    hover: Option<HitTarget>,
    focus: Option<FocusId>,
    show_focus_ring: bool,
    draw_edit_text: bool,
}

fn paint_all(c: &mut Canvas<'_>, a: &PaintArgs<'_>) {
    let k = a.scale;
    let lo = a.layout;
    let f = a.fonts;

    c.clear(C_BG);

    // --- Barra lateral ---
    c.fill_rect(Rect::new(0.0, 0.0, lo.side_w, lo.client_h), C_SIDE);

    // Caja de búsqueda
    let search_focused = a.focus == Some(FocusId::Search);
    let sb = lo.search_box;
    c.fill_round(
        Rect::new(sb.x + 0.5, sb.y + 0.5, sb.w - 1.0, sb.h - 1.0),
        px(8.0, k),
        C_CTRL,
        Some(if search_focused { C_ACCENT } else { C_LINE }),
    );
    if search_focused {
        draw_focus_ring(c, sb, px(8.0, k));
    }
    c.text(
        G_SEARCH,
        &f.glyph,
        C_MUTED,
        Rect::new(sb.x + px(10.0, k), sb.y, px(20.0, k), sb.h),
        Align::Near,
        Align::Center,
    );
    if a.draw_edit_text {
        let (txt, col) = if a.query.is_empty() {
            ("Buscar", C_MUTED)
        } else {
            (a.query, C_TEXT)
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
        c.text(label, &f.small, C_MUTED, rect, Align::Near, Align::Near);
    }
    let searching = !a.query.trim().is_empty();
    for (i, &(label, glyph, _)) in NAV_ITEMS.iter().enumerate() {
        let r = lo.nav_rects[i];
        let active = !searching && a.page == i;
        let hovered = a.hover == Some(HitTarget::Nav(i));
        if active || hovered {
            c.fill_round(
                r,
                px(8.0, k),
                if active { C_HOVER } else { C_NAV_HOVER },
                None,
            );
        }
        c.text(
            glyph,
            &f.glyph,
            if active { C_TEXT } else { C_MUTED },
            Rect::new(r.x + px(12.0, k), r.y, px(24.0, k), r.h),
            Align::Near,
            Align::Center,
        );
        c.text(
            label,
            &f.body,
            if active { C_TEXT } else { C_NAV_IDLE },
            Rect::new(r.x + px(44.0, k), r.y, r.w - px(48.0, k), r.h),
            Align::Near,
            Align::Center,
        );
        if a.show_focus_ring && a.focus == Some(FocusId::Nav(i)) {
            draw_focus_ring(c, r, px(8.0, k));
        }
    }

    // Pie de barra lateral
    c.text(
        APP_VERSION_LABEL,
        &f.small,
        C_MUTED,
        lo.brand_rect,
        Align::Near,
        Align::Near,
    );
    draw_button(
        c,
        lo.close_btn,
        "Cerrar",
        None,
        &f.body,
        &f.glyph,
        k,
        false,
        false,
        a.hover == Some(HitTarget::Close),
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
                        TextKind::Header => c.text(text, &f.title, C_TEXT, r, Align::Near, Align::Near),
                        TextKind::Group => c.text(text, &f.group, C_TEXT, r, Align::Near, Align::Near),
                        TextKind::Empty => {
                            c.text_wrapped(text, &f.body, C_MUTED, r, Align::Near, Align::Near)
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
                c.text(
                    spec.title,
                    &f.row_title,
                    C_TEXT,
                    Rect::new(rect.x, rect.y + *top_pad, *text_w, *title_h + 2.0),
                    Align::Near,
                    Align::Near,
                );
                let desc_y = rect.y + *top_pad + *title_h + px(3.0, k);
                c.text_wrapped(
                    spec.desc,
                    &f.desc,
                    C_MUTED,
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
                        C_LINE,
                        1.0,
                    );
                }

                let focused = a.show_focus_ring && a.focus == Some(FocusId::Row(*id));
                match *id {
                    RowId::Style => {
                        let sel = if a.settings.style == "clasico" { 1 } else { 0 };
                        draw_segmented(
                            c,
                            *ctrl_rect,
                            &["Moderno", "Clásico"],
                            None,
                            sel,
                            &f.body,
                            k,
                            focused,
                        );
                    }
                    RowId::Theme => {
                        let label = a.settings.theme.as_deref().unwrap_or("Personalizado");
                        draw_button(
                            c,
                            *ctrl_rect,
                            label,
                            Some(G_CHEVRON),
                            &f.body,
                            &f.glyph,
                            k,
                            true,
                            false,
                            a.hover == Some(HitTarget::ThemeBtn),
                            focused,
                        );
                    }
                    RowId::Font => {
                        let label = format!("{} · {} pt", a.settings.font, a.settings.font_size);
                        draw_button(
                            c,
                            *ctrl_rect,
                            &label,
                            Some(G_FONT),
                            &f.font_btn,
                            &f.glyph,
                            k,
                            true,
                            false,
                            a.hover == Some(HitTarget::FontBtn),
                            focused,
                        );
                    }
                    RowId::Opacity => {
                        let step = opacity_step(a.settings.opacity);
                        let slider_r =
                            Rect::new(ctrl_rect.x, ctrl_rect.y, px(180.0, k), ctrl_rect.h);
                        draw_slider(c, slider_r, step, 7, k, focused);
                        let pct = format!("{} %", step * 10);
                        c.text(
                            &pct,
                            &f.body,
                            C_TEXT,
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
                        draw_button(
                            c,
                            *ctrl_rect,
                            "Restablecer",
                            Some(G_RESET),
                            &f.body,
                            &f.glyph,
                            k,
                            false,
                            false,
                            a.hover == Some(HitTarget::ResetBtn),
                            focused,
                        );
                    }
                    RowId::ColorTarget => {
                        let dots = [
                            color_or(a.settings, "fg"),
                            color_or(a.settings, "bg"),
                            color_or(a.settings, "bar"),
                        ];
                        draw_segmented(
                            c,
                            *ctrl_rect,
                            &["Texto", "Fondo", "Barras"],
                            Some(&dots),
                            a.edit_key_idx.min(2),
                            &f.body,
                            k,
                            focused,
                        );
                    }
                    RowId::Favorites => {
                        draw_button(
                            c,
                            *ctrl_rect,
                            "Guardar color",
                            Some(G_SAVE),
                            &f.body,
                            &f.glyph,
                            k,
                            false,
                            false,
                            a.hover == Some(HitTarget::SaveFavBtn),
                            focused,
                        );
                    }
                    RowId::Usage => draw_toggle(c, *ctrl_rect, true, false, k, false),
                    RowId::Taskbar => {
                        draw_toggle(c, *ctrl_rect, a.settings.taskbar, true, k, focused)
                    }
                    RowId::Pinned => {
                        draw_toggle(c, *ctrl_rect, a.settings.pinned, true, k, focused)
                    }
                    RowId::Minimized => {
                        draw_toggle(c, *ctrl_rect, a.settings.minimized, true, k, focused)
                    }
                    RowId::ShowClaude => {
                        draw_toggle(c, *ctrl_rect, a.settings.show_claude, true, k, focused)
                    }
                    RowId::ShowGemini => {
                        draw_toggle(c, *ctrl_rect, a.settings.show_gemini, true, k, focused)
                    }
                    RowId::Startup => draw_toggle(c, *ctrl_rect, a.startup, true, k, focused),
                    RowId::Account => {
                        draw_toggle(c, *ctrl_rect, a.consent.account, true, k, focused)
                    }
                    RowId::Plan => draw_toggle(c, *ctrl_rect, a.consent.plan, true, k, focused),
                    RowId::Gemini => {
                        draw_toggle(c, *ctrl_rect, a.consent.gemini, true, k, focused)
                    }
                    RowId::Revoke => {
                        draw_button(
                            c,
                            *ctrl_rect,
                            "Revocar",
                            Some(G_REVOKE),
                            &f.body,
                            &f.glyph,
                            k,
                            false,
                            true,
                            a.hover == Some(HitTarget::RevokeBtn),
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

                // Muestra del color actual
                c.fill_round(
                    Rect::new(
                        preview.x + 0.5,
                        preview.y + 0.5,
                        preview.w - 1.0,
                        preview.h - 1.0,
                    ),
                    px(8.0, k),
                    cur_col,
                    Some(C_LINE),
                );

                // Hex + caja + RGB
                c.text("Hex", &f.body, C_MUTED, *hex_label, Align::Near, Align::Center);
                let hex_focused = a.focus == Some(FocusId::Hex);
                c.fill_round(
                    Rect::new(
                        hex_box.x + 0.5,
                        hex_box.y + 0.5,
                        hex_box.w - 1.0,
                        hex_box.h - 1.0,
                    ),
                    px(8.0, k),
                    C_CTRL,
                    Some(if hex_focused { C_ACCENT } else { C_LINE }),
                );
                if hex_focused {
                    draw_focus_ring(c, *hex_box, px(8.0, k));
                }
                if a.draw_edit_text || hex_edit_visible(lo).is_none() {
                    c.text(
                        cur_hex,
                        &f.mono,
                        C_TEXT,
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
                c.text("RGB", &f.body, C_MUTED, *rgb_label, Align::Near, Align::Center);
                let rgb_txt = format!("{}, {}, {}", cur_col.r(), cur_col.g(), cur_col.b());
                c.text(&rgb_txt, &f.mono, C_TEXT, *rgb_val, Align::Near, Align::Center);
            }
            Block::SwatchStrip { rect, cells } => {
                if !intersects_y(*rect, content_clip) {
                    continue;
                }
                if cells.is_empty() {
                    c.text(
                        "Todavía no hay favoritos: elige un color y guárdalo.",
                        &f.desc,
                        C_MUTED,
                        Rect::new(rect.x, rect.y + px(10.0, k), rect.w, rect.h - px(10.0, k)),
                        Align::Near,
                        Align::Near,
                    );
                } else {
                    for (i, (cr, hexv)) in cells.iter().enumerate() {
                        let col = Color::from_hex(hexv).unwrap_or(Color::BLACK);
                        let border = if a.hover == Some(HitTarget::FavCell(i)) {
                            C_TEXT
                        } else {
                            C_LINE
                        };
                        c.fill_round(*cr, px(7.0, k), col, Some(border));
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
        c.fill_round(
            thumb,
            thumb.w / 2.0,
            if hot { C_MUTED } else { C_OFF },
            None,
        );
    }
}

fn draw_focus_ring(c: &mut Canvas<'_>, r: Rect, radius: f32) {
    c.fill_round_ex(
        Rect::new(r.x + 1.0, r.y + 1.0, r.w - 2.0, r.h - 2.0),
        radius,
        Color::TRANSPARENT,
        Some(C_ACCENT),
        2.0,
    );
}

fn draw_toggle(c: &mut Canvas<'_>, r: Rect, on: bool, enabled: bool, k: f32, focused: bool) {
    let pill = Rect::new(r.x + 1.0, r.y + 1.0, r.w - 3.0, r.h - 3.0);
    // Deshabilitado y activo (permiso necesario): teal atenuado.
    let fill = if on {
        if enabled {
            C_ACCENT
        } else {
            C_ACCENT.with_alpha(120)
        }
    } else if enabled {
        C_OFF
    } else {
        C_LINE
    };
    c.fill_round(pill, pill.h / 2.0, fill, None);
    let d = pill.h - px(6.0, k);
    let kx = if on {
        pill.right() - d - px(3.0, k)
    } else {
        pill.x + px(3.0, k)
    };
    c.fill_ellipse(
        Rect::new(kx, pill.y + px(3.0, k), d, d),
        if enabled { Color::WHITE } else { C_MUTED },
    );
    if focused {
        draw_focus_ring(c, pill, pill.h / 2.0);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_segmented(
    c: &mut Canvas<'_>,
    r: Rect,
    items: &[&str],
    dots: Option<&[Color]>,
    sel: usize,
    font: &Font,
    k: f32,
    focused: bool,
) {
    c.fill_round(
        Rect::new(r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0),
        px(8.0, k),
        C_CTRL,
        Some(C_LINE),
    );
    let seg_w = (r.w - px(6.0, k)) / items.len() as f32;
    for (i, &label) in items.iter().enumerate() {
        let sr = Rect::new(
            r.x + px(3.0, k) + i as f32 * seg_w,
            r.y + px(3.0, k),
            seg_w,
            r.h - px(6.0, k),
        );
        if i == sel {
            c.fill_round(sr, px(6.0, k), C_ACTIVE, None);
        }
        let tc = if i == sel { C_TEXT } else { C_MUTED };
        if let Some(dot_cols) = dots {
            let dot = px(10.0, k);
            let gap = px(6.0, k);
            let tw = c.measure(label, font).0;
            let start = sr.x + ((sr.w - dot - gap - tw) / 2.0).max(px(4.0, k));
            let dr = Rect::new(start, sr.y + (sr.h - dot) / 2.0, dot, dot);
            c.fill_ellipse(dr, dot_cols[i]);
            c.stroke_ellipse(dr, C_MUTED, 1.0);
            c.text(
                label,
                font,
                tc,
                Rect::new(start + dot + gap, sr.y, tw + px(4.0, k), sr.h),
                Align::Near,
                Align::Center,
            );
        } else {
            c.text(label, font, tc, sr, Align::Center, Align::Center);
        }
    }
    if focused {
        draw_focus_ring(c, r, px(8.0, k));
    }
}

fn draw_slider(c: &mut Canvas<'_>, r: Rect, val: i32, max: i32, k: f32, focused: bool) {
    let pad = px(9.0, k);
    let cy = r.y + r.h / 2.0;
    let w = (r.w - 2.0 * pad).max(1.0);
    let frac = (val as f32 / max.max(1) as f32).clamp(0.0, 1.0);
    let x = r.x + pad + w * frac;
    let th = px(4.0, k);
    c.fill_round(
        Rect::new(r.x + pad, cy - th / 2.0, w, th),
        th / 2.0,
        C_OFF,
        None,
    );
    if x > r.x + pad + 1.0 {
        c.fill_round(
            Rect::new(r.x + pad, cy - th / 2.0, x - (r.x + pad), th),
            th / 2.0,
            C_ACCENT,
            None,
        );
    }
    let kd = px(16.0, k);
    c.fill_ellipse(Rect::new(x - kd / 2.0, cy - kd / 2.0, kd, kd), Color::WHITE);
    if focused {
        let fd = px(20.0, k);
        c.stroke_ellipse(Rect::new(x - fd / 2.0, cy - fd / 2.0, fd, fd), C_ACCENT, 2.0);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_button(
    c: &mut Canvas<'_>,
    r: Rect,
    text: &str,
    glyph: Option<&str>,
    font: &Font,
    glyph_font: &Font,
    k: f32,
    dropdown: bool,
    danger: bool,
    hovered: bool,
    focused: bool,
) {
    let border = if danger {
        C_DANGER.with_alpha(110)
    } else {
        C_LINE
    };
    let fill = if hovered { C_HOVER } else { C_CTRL };
    c.fill_round(
        Rect::new(r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0),
        px(8.0, k),
        fill,
        Some(border),
    );
    let tc = if danger { C_DANGER } else { C_TEXT };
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
            C_MUTED,
            Rect::new(r.right() - px(36.0, k), r.y, px(24.0, k), r.h),
            Align::Center,
            Align::Center,
        );
    } else {
        let gw = glyph
            .map(|g| c.measure(g, glyph_font).0 + px(6.0, k))
            .unwrap_or(0.0);
        let tw = c.measure(text, font).0;
        let x = r.x + ((r.w - gw - tw) / 2.0).max(px(6.0, k));
        if let Some(g) = glyph {
            c.text(
                g,
                glyph_font,
                tc,
                Rect::new(x, r.y, gw, r.h),
                Align::Near,
                Align::Center,
            );
        }
        c.text(
            text,
            font,
            tc,
            Rect::new(x + gw, r.y, tw + px(4.0, k), r.h),
            Align::Near,
            Align::Center,
        );
    }
    if focused {
        draw_focus_ring(c, r, px(8.0, k));
    }
}

/// Recorta con puntos suspensivos para que textos largos (p. ej. nombres de fuente) no pisen el icono derecho.
fn fit_ellipsis(c: &Canvas<'_>, text: &str, font: &Font, max_w: f32) -> String {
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

struct PopupMenu(HMENU);
impl Drop for PopupMenu {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                DestroyMenu(self.0);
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
    brush_ctrl: GdiBrush,
    font_search_gdi: GdiFont,
    font_hex_gdi: GdiFont,
}

impl SettingsWin {
    fn new(hwnd: HWND, search_hwnd: HWND, hex_hwnd: HWND, scale: f32) -> Self {
        let settings = app::settings();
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
        let layout = {
            let canvas = backbuf.canvas();
            compute_layout(
                &canvas,
                &fonts,
                scale,
                cw as f32,
                ch as f32,
                0,
                "",
                &settings,
                0.0,
            )
        };
        Self {
            hwnd,
            search_hwnd,
            hex_hwnd,
            scale,
            page: 0,
            query: String::new(),
            edit_key_idx,
            hsv,
            last_hex: Some(cur_hex.clone()),
            last_hex_text: cur_hex,
            startup: Startup::is_enabled(),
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
            brush_ctrl: GdiBrush::new(C_CTRL),
            font_search_gdi: GdiFont::new("Segoe UI", 9.5, scale),
            font_hex_gdi: GdiFont::new("Consolas", 10.0, scale),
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
                self.scroll_y,
            )
        };
        self.scroll_y = self.scroll_y.clamp(0.0, lo.max_scroll);
        self.layout = lo;
    }

    fn hit_test(&self, x: f32, y: f32) -> Option<HitTarget> {
        for &(r, target) in &self.layout.hits {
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

    fn paint_backbuf(&mut self, settings: &Settings, consent: &Consent) {
        let mut canvas = self.backbuf.canvas();
        let args = PaintArgs {
            layout: &self.layout,
            fonts: &self.fonts,
            scale: self.scale,
            page: self.page,
            query: &self.query,
            settings,
            consent,
            startup: self.startup,
            edit_key_idx: self.edit_key_idx,
            hsv: self.hsv,
            wheel_bmp: &self.wheel_cache,
            hover: self.hover,
            focus: self.focus,
            show_focus_ring: self.show_focus_ring,
            draw_edit_text: false,
        };
        paint_all(&mut canvas, &args);
    }
}

thread_local! {
    static UI: RefCell<Option<SettingsWin>> = const { RefCell::new(None) };
    static ORIG_EDIT_PROC: Cell<WNDPROC> = const { Cell::new(None) };
    static CLASS_REGISTERED: Cell<bool> = const { Cell::new(false) };
    // Ancho y alto de las filas del menú de temas, leídos por WM_MEASUREITEM.
    static THEME_MENU: Cell<(i32, i32)> = const { Cell::new((0, 0)) };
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

pub fn open(owner: HWND) {
    // Si ya existe, la traemos al frente y sincronizamos.
    let existing = UI.with(|cell| {
        cell.borrow()
            .as_ref()
            .map(|w| w.hwnd)
            .filter(|&h| !h.is_null() && unsafe { IsWindow(h) } != 0)
    });
    if let Some(hwnd) = existing {
        unsafe {
            ShowWindow(hwnd, SW_SHOW);
            SetForegroundWindow(hwnd);
        }
        sync();
        return;
    }

    let hinst = unsafe { GetModuleHandleW(ptr::null()) };
    register_class(hinst);

    let scale = app::scale(owner);
    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN;
    // WS_EX_APPWINDOW: al ser ventana dueña, sin él no tendría botón propio en la barra de tareas.
    let ex_style = WS_EX_TOPMOST | WS_EX_APPWINDOW;
    let (win_w, win_h) = fit_to_work_area(owner, window_size_for_client(scale, style, ex_style));
    let (x, y) = center_on_monitor(owner, win_w, win_h);

    let class_w = wide_str(OsStr::new(CLASS_NAME));
    let title_w = wide_str(OsStr::new(WIN_TITLE));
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

    apply_dark_titlebar(hwnd);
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

    let cue_w = wide_str(OsStr::new("Buscar"));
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
        w.relayout(&settings);
        let new_hex_text = if !hex_focused && w.last_hex_text != cur {
            w.last_hex_text = cur.clone();
            Some((w.hex_hwnd, cur))
        } else {
            None
        };
        Some((w.hwnd, new_hex_text))
    });

    if let Some((hwnd, hex_upd)) = update {
        if let Some((hex_hwnd, txt)) = hex_upd {
            set_edit_text_silent(hex_hwnd, &txt);
        }
        position_child_edits();
        unsafe {
            InvalidateRect(hwnd, ptr::null(), 0);
        }
    }
}

pub fn render_page(page: usize, scale: f32) -> Bitmap {
    let k = if scale.is_finite() {
        scale.clamp(0.5, 4.0)
    } else {
        1.0
    };
    let p = page.min(3);
    let settings = app::settings();
    let consent = app::consent();
    let startup = Startup::is_enabled();
    let w = (BASE_W * k).round() as i32;
    let h = (BASE_H * k).round() as i32;
    let fonts = Fonts::new(k, &settings.font);
    let wheel_bmp = build_wheel_bitmap(px(220.0, k) as i32);
    let edit_key_idx = 1; // "bg" (Fondo)
    let hsv = gfx::to_hsv(color_or(&settings, COLOR_KEYS[edit_key_idx]));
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
            &settings,
            0.0,
        );
        let args = PaintArgs {
            layout: &layout,
            fonts: &fonts,
            scale: k,
            page: p,
            query: "",
            settings: &settings,
            consent: &consent,
            startup,
            edit_key_idx,
            hsv,
            wheel_bmp: &wheel_bmp,
            hover: None,
            focus: None,
            show_focus_ring: false,
            draw_edit_text: true,
        };
        paint_all(&mut canvas, &args);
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
        Action::OpenThemeMenu(btn_rect) => open_theme_menu(hwnd, btn_rect),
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
        Action::ToggleAccount(v) => {
            let mut c = app::consent();
            c.account = v;
            app::set_consent(c);
            invalidate(hwnd);
        }
        Action::TogglePlan(v) => {
            if v {
                let paths = Paths::resolve();
                let msg = format!("{}\n\n¿Permitir?", Consent::notice_plan(&paths));
                if !confirm_box(hwnd, &msg, MB_ICONQUESTION) {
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
                let msg = format!("{}\n\n¿Permitir?", Consent::notice_gemini(&paths));
                if !confirm_box(hwnd, &msg, MB_ICONQUESTION) {
                    invalidate(hwnd);
                    return;
                }
            }
            let mut c = app::consent();
            c.gemini = v;
            app::set_consent(c);
            invalidate(hwnd);
        }
        Action::Revoke => {
            let msg = "¿Revocar todos los permisos? El widget se cerrará y al abrirlo de nuevo te volverá a preguntar.";
            if confirm_box(hwnd, msg, MB_ICONWARNING) {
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
                w.page = p.min(3);
                w.scroll_y = 0.0;
                if w.page == 2 {
                    w.startup = Startup::is_enabled();
                }
                w.relayout(&settings);
            });
            position_child_edits();
            invalidate(hwnd);
        }
    }
}

fn open_theme_menu(hwnd: HWND, btn_rect: Rect) {
    let hmenu = unsafe { CreatePopupMenu() };
    if hmenu.is_null() {
        return;
    }
    let _guard = PopupMenu(hmenu);
    let cur_theme = app::settings().theme;
    let scale = UI.with(|c| c.borrow().as_ref().map(|w| w.scale).unwrap_or(1.0));
    // Menú de propietario: fondo oscuro y ancho igual al botón, sin ordinales de uxtheme.
    let back = GdiBrush::new(C_CTRL);
    let info = MENUINFO {
        cbSize: size_of::<MENUINFO>() as u32,
        fMask: MIM_BACKGROUND,
        dwStyle: 0,
        cyMax: 0,
        hbrBack: back.0,
        dwContextHelpID: 0,
        dwMenuData: 0,
    };
    // Las cadenas viven hasta que termina TrackPopupMenuEx; el dueño las pinta en WM_DRAWITEM.
    let labels: Vec<Vec<u16>> = THEMES
        .iter()
        .map(|&(name, _)| {
            let mark = if cur_theme.as_deref() == Some(name) { "✓ " } else { "   " };
            wide_str(OsStr::new(&format!("{mark}{name}")))
        })
        .collect();
    unsafe {
        SetMenuInfo(hmenu, &info);
        for (i, label) in labels.iter().enumerate() {
            AppendMenuW(hmenu, MF_OWNERDRAW, i + 1, label.as_ptr());
        }
    }
    THEME_MENU.with(|c| c.set((btn_rect.w.round() as i32, px(26.0, scale).round() as i32)));
    let mut pt = POINT {
        x: btn_rect.x.round() as i32,
        y: (btn_rect.bottom() + px(4.0, scale)).round() as i32,
    };
    unsafe {
        ClientToScreen(hwnd, &mut pt);
    }
    let cmd = unsafe {
        TrackPopupMenuEx(
            hmenu,
            TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD | TPM_RIGHTBUTTON,
            pt.x,
            pt.y,
            hwnd,
            ptr::null(),
        )
    };
    if cmd > 0 {
        let idx = (cmd - 1) as usize;
        if let Some(&(name, _)) = THEMES.get(idx) {
            app::change(|s| s.set_theme(name));
        }
    }
}

/// Pinta una opción del menú de temas: fondo, marca y nombre, con el color de la app.
unsafe fn draw_theme_item(d: &DRAWITEMSTRUCT) {
    let bg = if d.itemState & ODS_SELECTED != 0 { C_ACCENT } else { C_CTRL };
    let brush = GdiBrush::new(bg);
    FillRect(d.hDC, &d.rcItem, brush.0);
    SetBkMode(d.hDC, TRANSPARENT as i32);
    SetTextColor(d.hDC, C_TEXT.to_colorref() as COLORREF);
    let mut rc = d.rcItem;
    rc.left += (rc.bottom - rc.top) / 3;
    DrawTextW(
        d.hDC,
        d.itemData as *const u16,
        -1,
        &mut rc,
        DT_SINGLELINE | DT_VCENTER | DT_LEFT | DT_NOPREFIX,
    );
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

fn confirm_box(hwnd: HWND, text: &str, icon: u32) -> bool {
    let text_w = wide_str(OsStr::new(text));
    let title_w = wide_str(OsStr::new(APP_TITLE));
    let res = unsafe { MessageBoxW(hwnd, text_w.as_ptr(), title_w.as_ptr(), MB_YESNO | icon) };
    res == IDYES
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

// --- Lógica de teclado y ratón ---

fn handle_escape(hwnd: HWND) {
    let has_query = UI.with(|cell| {
        cell.borrow()
            .as_ref()
            .is_some_and(|w| !w.query.is_empty())
    });
    if has_query {
        let page = UI.with(|cell| cell.borrow().as_ref().map(|w| w.page).unwrap_or(0));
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
                    FocusId::Close => Action::CloseWindow,
                    FocusId::Row(id) => activate_row_key(w, id, &settings, &consent),
                    _ => Action::None,
                }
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
                    Some(FocusId::Row(RowId::Style)) => {
                        let cur = if settings.style == "clasico" { 1 } else { 0 };
                        let next = (cur + delta).clamp(0, 1);
                        let act = if next == cur {
                            Action::None
                        } else if next == 1 {
                            Action::ChangeStyle("clasico")
                        } else {
                            Action::ChangeStyle("moderno")
                        };
                        (false, act)
                    }
                    Some(FocusId::Row(RowId::ColorTarget)) => {
                        let next = (w.edit_key_idx as i32 + delta).clamp(0, 2) as usize;
                        if next != w.edit_key_idx {
                            w.edit_key_idx = next;
                            w.last_hex = None;
                            (true, Action::None)
                        } else {
                            (false, Action::None)
                        }
                    }
                    Some(FocusId::Row(RowId::Opacity)) => {
                        let cur = opacity_step(settings.opacity);
                        let next = (cur + delta).clamp(0, 7);
                        let act = if next == cur {
                            Action::None
                        } else {
                            let op = ((1.0 - next as f64 / 10.0) * 10.0).round() / 10.0;
                            Action::ChangeOpacity(op)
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
        RowId::Theme => find_row_ctrl_rect(&w.layout, RowId::Theme)
            .map(Action::OpenThemeMenu)
            .unwrap_or(Action::None),
        RowId::Font => Action::PickFont,
        RowId::ResetLook => Action::ResetLook,
        RowId::Favorites => Action::SaveFav,
        RowId::Taskbar => Action::ToggleTaskbar(!settings.taskbar),
        RowId::Pinned => Action::TogglePinned(!settings.pinned),
        RowId::Minimized => Action::ToggleMinimized(!settings.minimized),
        RowId::ShowClaude => Action::ToggleShowClaude(!settings.show_claude),
        RowId::ShowGemini => Action::ToggleShowGemini(!settings.show_gemini),
        RowId::Startup => Action::ToggleStartup(!w.startup),
        RowId::Account => Action::ToggleAccount(!consent.account),
        RowId::Plan => Action::TogglePlan(!consent.plan),
        RowId::Gemini => Action::ToggleGemini(!consent.gemini),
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
        Some(DragTarget::OpacitySlider) => {
            if let Some(sr) = w.layout.opacity_slider {
                let pad = px(9.0, w.scale);
                let frac = ((x - (sr.x + pad)) / (sr.w - 2.0 * pad).max(1.0)).clamp(0.0, 1.0);
                let step = (frac * 7.0).round() as i32;
                let op = ((1.0 - step as f64 / 10.0) * 10.0).round() / 10.0;
                if (op - settings.opacity).abs() > 0.01 {
                    return Action::ChangeOpacity(op);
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
        None => Action::None,
    }
}

fn handle_lbutton_down(hwnd: HWND, x: f32, y: f32) {
    // Antes de cambiar el color editado, la caja hex pierde el foco: EN_KILLFOCUS aplica su texto con el índice anterior.
    let focus = unsafe { GetFocus() };
    if !focus.is_null() && UI.with(|cell| cell.borrow().as_ref().is_some_and(|w| w.hex_hwnd == focus)) {
        unsafe {
            SetFocus(hwnd);
        }
    }
    let settings = app::settings();
    let consent = app::consent();
    let (capture, focus_edit, focus_main, need_sync, scrolled, act) = UI.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let Some(w) = borrow.as_mut() else {
            return (false, None, false, false, false, Action::None);
        };
        let hit = w.hit_test(x, y);
        w.show_focus_ring = false;
        match hit {
            Some(HitTarget::SearchBox) => {
                w.focus = Some(FocusId::Search);
                (false, Some(w.search_hwnd), false, false, false, Action::None)
            }
            Some(HitTarget::HexBox) => {
                w.focus = Some(FocusId::Hex);
                let prev = w.scroll_y;
                w.ensure_focus_visible(FocusId::Hex, &settings);
                let scrolled = (w.scroll_y - prev).abs() > 0.5;
                (false, Some(w.hex_hwnd), false, false, scrolled, Action::None)
            }
            Some(HitTarget::Nav(i)) => {
                w.focus = Some(FocusId::Nav(i));
                (false, None, true, false, false, Action::ClearSearchAndSelect(i))
            }
            Some(HitTarget::Close) => {
                w.focus = Some(FocusId::Close);
                (false, None, false, false, false, Action::CloseWindow)
            }
            Some(HitTarget::StyleSeg(i)) => {
                w.focus = Some(FocusId::Row(RowId::Style));
                let target = if i == 1 { "clasico" } else { "moderno" };
                let act = if settings.style != target {
                    Action::ChangeStyle(target)
                } else {
                    Action::None
                };
                (false, None, true, false, false, act)
            }
            Some(HitTarget::ThemeBtn) => {
                w.focus = Some(FocusId::Row(RowId::Theme));
                let act = find_row_ctrl_rect(&w.layout, RowId::Theme)
                    .map(Action::OpenThemeMenu)
                    .unwrap_or(Action::None);
                (false, None, true, false, false, act)
            }
            Some(HitTarget::FontBtn) => {
                w.focus = Some(FocusId::Row(RowId::Font));
                (false, None, true, false, false, Action::PickFont)
            }
            Some(HitTarget::OpacitySlider) => {
                w.focus = Some(FocusId::Row(RowId::Opacity));
                w.drag = Some(DragTarget::OpacitySlider);
                let act = update_drag(w, x, y, &settings);
                (true, None, true, false, false, act)
            }
            Some(HitTarget::ResetBtn) => {
                w.focus = Some(FocusId::Row(RowId::ResetLook));
                (false, None, true, false, false, Action::ResetLook)
            }
            Some(HitTarget::ColorSeg(i)) => {
                w.focus = Some(FocusId::Row(RowId::ColorTarget));
                let changed = w.edit_key_idx != i;
                if changed {
                    w.edit_key_idx = i;
                    w.last_hex = None;
                }
                (false, None, true, changed, false, Action::None)
            }
            Some(HitTarget::Wheel) => {
                w.drag = Some(DragTarget::Wheel);
                let act = update_drag(w, x, y, &settings);
                (true, None, true, false, false, act)
            }
            Some(HitTarget::Bright) => {
                w.drag = Some(DragTarget::Bright);
                let act = update_drag(w, x, y, &settings);
                (true, None, true, false, false, act)
            }
            Some(HitTarget::SaveFavBtn) => {
                w.focus = Some(FocusId::Row(RowId::Favorites));
                (false, None, true, false, false, Action::SaveFav)
            }
            Some(HitTarget::FavCell(i)) => {
                let act = w.layout.fav_cells.get(i).map_or(Action::None, |(_, hex)| {
                    let key = COLOR_KEYS[w.edit_key_idx.min(2)].to_string();
                    Action::ChangeColor(key, hex.clone())
                });
                (false, None, true, false, false, act)
            }
            Some(HitTarget::Toggle(id)) => {
                w.focus = Some(FocusId::Row(id));
                let act = activate_row_key(w, id, &settings, &consent);
                (false, None, true, false, false, act)
            }
            Some(HitTarget::RevokeBtn) => {
                w.focus = Some(FocusId::Row(RowId::Revoke));
                (false, None, true, false, false, Action::Revoke)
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
                (true, None, true, false, false, Action::None)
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
                    (true, None, true, false, true, Action::None)
                } else {
                    (false, None, true, false, false, Action::None)
                }
            }
            None => (false, None, true, false, false, Action::None),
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
        w.font_search_gdi = GdiFont::new("Segoe UI", 9.5, new_scale);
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
            if !hdc.is_null() {
                let settings = app::settings();
                let consent = app::consent();
                UI.with(|cell| {
                    if let Some(w) = cell.borrow_mut().as_mut() {
                        w.paint_backbuf(&settings, &consent);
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
                    }
                });
            }
            EndPaint(hwnd, &ps);
            0
        }
        WM_CTLCOLOREDIT => {
            let hdc = wparam as HDC;
            SetTextColor(hdc, C_TEXT.to_colorref() as COLORREF);
            SetBkColor(hdc, C_CTRL.to_colorref() as COLORREF);
            let brush = UI.with(|cell| {
                cell.borrow()
                    .as_ref()
                    .map(|w| w.brush_ctrl.0)
                    .unwrap_or(ptr::null_mut())
            });
            brush as LRESULT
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
            let (x, y) = unpack_xy(lparam);
            handle_lbutton_down(hwnd, x, y);
            0
        }
        WM_MOUSEMOVE => {
            let (x, y) = unpack_xy(lparam);
            handle_mouse_move(hwnd, x, y);
            0
        }
        WM_LBUTTONUP => {
            let was_drag = UI.with(|cell| {
                cell.borrow_mut()
                    .as_mut()
                    .is_some_and(|w| w.drag.take().is_some())
            });
            if was_drag {
                ReleaseCapture();
            }
            0
        }
        WM_CAPTURECHANGED => {
            UI.with(|cell| {
                if let Some(w) = cell.borrow_mut().as_mut() {
                    w.drag = None;
                }
            });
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
            let mi = &mut *(lparam as *mut MEASUREITEMSTRUCT);
            if mi.CtlType != ODT_MENU {
                return DefWindowProcW(hwnd, msg, wparam, lparam);
            }
            let (w, h) = THEME_MENU.with(|c| c.get());
            // Windows suma el ancho de la marca de verificación a los elementos dibujados por el dueño.
            mi.itemWidth = (w as i32 - windows_sys::Win32::UI::WindowsAndMessaging::GetSystemMetrics(
                    windows_sys::Win32::UI::WindowsAndMessaging::SM_CXMENUCHECK,
                )).max(1) as u32;
            mi.itemHeight = h as u32;
            1
        }
        WM_DRAWITEM => {
            let d = &*(lparam as *const DRAWITEMSTRUCT);
            if d.CtlType != ODT_MENU {
                return DefWindowProcW(hwnd, msg, wparam, lparam);
            }
            draw_theme_item(d);
            1
        }
        WM_KEYDOWN => {
            handle_keydown(hwnd, (wparam & 0xFFFF) as u16);
            0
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
    let parent = UI.with(|c| c.borrow().as_ref().map(|w| w.hwnd));
    let is_hex_edit = UI.with(|c| c.borrow().as_ref().is_some_and(|w| w.hex_hwnd == hwnd));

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

fn apply_dark_titlebar(hwnd: HWND) {
    let dark: i32 = 1;
    unsafe {
        if DwmSetWindowAttribute(hwnd, 20, &dark as *const i32 as *const _, 4) != 0 {
            DwmSetWindowAttribute(hwnd, 19, &dark as *const i32 as *const _, 4);
        }
    }
}

fn apply_window_icon(hwnd: HWND, owner: HWND, hinst: *mut core::ffi::c_void) {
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

fn center_on_monitor(owner: HWND, w: i32, h: i32) -> (i32, i32) {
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

fn unpack_xy(lparam: LPARAM) -> (f32, f32) {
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
            .filter(|r| fold(&format!("{} {} {}", r.title, r.desc, r.keywords)).contains(&q))
            .map(|r| r.id)
            .collect();
        assert!(hits.contains(&RowId::Style));
        assert!(hits.contains(&RowId::Taskbar));
        assert!(hits.contains(&RowId::Plan));
        assert!(hits.contains(&RowId::Gemini));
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
        let bmp = render_page(0, 1.5);
        assert_eq!(bmp.width(), 1380);
        assert_eq!(bmp.height(), 960);

        // Con una búsqueda amplia (todas las filas), debe activar scroll y barra lateral fina.
        let settings = Settings::default();
        let fonts = Fonts::new(1.0, &settings.font);
        let mut scratch = Bitmap::new(920, 640);
        let canvas = scratch.canvas();
        let lo = compute_layout(&canvas, &fonts, 1.0, 920.0, 640.0, 0, "a", &settings, 0.0);
        assert!(lo.max_scroll > 0.0);
        assert!(lo.scroll_thumb.is_some());
    }

    #[test]
    #[ignore]
    fn capture_four_pages_to_png() {
        let _token = gfx::Token::start().expect("GDI+ debe iniciar");
        let out_dir = PathBuf::from("target/settings-captures");
        let names = ["apariencia", "colores", "ventana", "permisos"];
        for (i, name) in names.iter().enumerate() {
            let bmp = render_page(i, 1.0);
            assert_eq!(bmp.width(), 920);
            assert_eq!(bmp.height(), 640);
            bmp.save_png(&out_dir.join(format!("{}_{}.png", i, name)))
                .expect("guardar PNG");
        }
    }
}
