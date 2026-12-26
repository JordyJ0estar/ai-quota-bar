// Menú contextual y desplegable dibujado por el dueño (HMENU con MFT_OWNERDRAW), sin ordinales de uxtheme.
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{c_void, OsStr};
use std::mem::{size_of, zeroed};
use std::ptr;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::{
    BitBlt, ClientToScreen, CreateSolidBrush, DeleteObject, FillRect, FrameRect, GetWindowDC,
    MonitorFromPoint, ReleaseDC, WindowFromDC, HBRUSH, HDC, HGDIOBJ, MONITOR_DEFAULTTONEAREST,
    SRCCOPY,
};
use windows_sys::Win32::UI::Controls::{
    DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODS_DISABLED, ODS_GRAYED, ODS_SELECTED, ODT_MENU,
};
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, GetSystemMetricsForDpi, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CallWindowProcW, CreatePopupMenu, DefWindowProcW, DestroyMenu, GetClassNameW,
    GetClientRect, GetSystemMetrics, GetWindowRect, GetWindowThreadProcessId, InsertMenuItemW,
    PostMessageW, SetForegroundWindow, SetMenuInfo, SetWindowLongPtrW, SystemParametersInfoW,
    TrackPopupMenuEx, GWLP_WNDPROC, HMENU, MENUINFO, MENUITEMINFOW, MFS_CHECKED, MFS_DISABLED,
    MFT_OWNERDRAW, MFT_SEPARATOR, MF_CHECKED, MF_GRAYED, MF_SEPARATOR, MF_STRING, MIIM_DATA,
    MIIM_FTYPE, MIIM_ID, MIIM_STATE, MIIM_STRING, MIM_BACKGROUND, MNC_EXECUTE, MNC_IGNORE,
    MNC_SELECT, SM_CXMENUCHECK, TPM_NOANIMATION, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TPMPARAMS,
    WM_NCDESTROY, WM_NCPAINT, WM_NULL, WM_PRINT, WNDPROC,
};

use crate::app;
use crate::config::Settings;
use crate::gfx::{self, Align, Bitmap, Canvas, Color, Font, Rect, Weight};
use crate::lang;
use crate::util::{self, wide_str};

const SPI_GETHIGHCONTRAST: u32 = 0x0042;
const HCF_HIGHCONTRASTON: u32 = 0x0000_0001;
const GLYPH_CHECK: &str = "\u{E73E}";
const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
const DWMWCP_ROUNDSMALL: i32 = 3;
const DWMWA_BORDER_COLOR: u32 = 34;
const PRF_NONCLIENT: u32 = 0x0000_0002;

#[repr(C)]
struct HighContrastW {
    cb_size: u32,
    dw_flags: u32,
    lpsz_default_scheme: *mut u16,
}

/// Muestra de colores de un tema al final de un ítem del menú: fondo, barra y acento.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MenuSwatch {
    pub bg: Color,
    pub bar: Color,
    pub accent: Color,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuItem {
    Action {
        id: u32,
        label: String,
        icon: Option<&'static str>,
        checked: bool,
        disabled: bool,
        swatch: Option<MenuSwatch>,
    },
    Separator,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MenuPalette {
    pub bg: Color,
    pub fg: Color,
    pub accent: Color,
    pub dim: Color,
    pub sep: Color,
    pub hover: Color,
}

impl MenuPalette {
    pub fn new(bg: Color, fg: Color, accent: Color, dim: Color) -> Self {
        // Hover sutil: más claro en temas oscuros, más oscuro en temas claros (nunca azul de Windows).
        let hover = if bg.is_dark() {
            Color::mix(bg, Color::WHITE, 0.12)
        } else {
            Color::mix(bg, Color::BLACK, 0.08)
        };
        // Mismo tono suave que la línea del pie de la tarjeta (track).
        let sep = Color::mix(bg, fg, 0.15);
        Self {
            bg,
            fg,
            accent,
            dim,
            sep,
            hover,
        }
    }

    pub fn from_settings(s: &Settings) -> Self {
        let def = Settings::default();
        let get = |k: &str| -> Color {
            s.colors
                .get(k)
                .and_then(|h| Color::from_hex(h))
                .or_else(|| def.colors.get(k).and_then(|h| Color::from_hex(h)))
                .unwrap_or(Color::WHITE)
        };
        let bg = get("bg");
        let fg = get("fg");
        let bar = get("bar");
        let accent = util::readable_accent(bar, bg, fg);
        let dim = Color::mix(fg, bg, 0.4);
        Self::new(bg, fg, accent, dim)
    }
}

#[derive(Clone, Copy)]
pub struct PopupAnchor {
    pub x: i32,
    pub y: i32,
    pub flags: u32,
    pub exclude: Option<RECT>,
}

struct MenuFonts {
    text: Font,
    icon: Font,
}

impl MenuFonts {
    fn new(scale: f32) -> Self {
        // Fuente de interfaz según el idioma a 9 pt (12 px a 96 DPI) y glifos de la tarjeta.
        let text_px = (9.0 * (4.0 / 3.0) * scale).max(6.0);
        let icon_px = (12.0 * scale).max(6.0);
        let ui_fam = gfx::ui_font_family(lang::current());
        Self {
            text: Font::new(ui_fam, text_px, Weight::Regular),
            icon: Font::new("Segoe MDL2 Assets", icon_px, Weight::Regular),
        }
    }
}

struct MenuMetrics {
    item_w: i32,
    item_h: i32,
    sep_h: i32,
    pad_l: f32,
    icon_w: f32,
    icon_gap: f32,
    pad_r: f32,
    swatch_w: f32,
    swatch_h: f32,
    swatch_gap: f32,
}

impl MenuMetrics {
    fn compute(items: &[MenuItem], fonts: &MenuFonts, scale: f32, min_width: Option<i32>) -> Self {
        let pad_l = (12.0 * scale).round();
        let icon_w = (16.0 * scale).round();
        let icon_gap = (10.0 * scale).round();
        let pad_r = (16.0 * scale).round();
        let swatch_w = (28.0 * scale).round();
        let swatch_h = (14.0 * scale).round();
        let swatch_gap = (12.0 * scale).round();
        let mut scratch = Bitmap::new(1, 1);
        let mc = scratch.canvas();
        let mut max_text = 0.0f32;
        let mut has_swatch = false;
        for item in items {
            if let MenuItem::Action { label, swatch, .. } = item {
                max_text = max_text.max(mc.measure(label, &fonts.text).0);
                if swatch.is_some() {
                    has_swatch = true;
                }
            }
        }
        let swatch_extra = if has_swatch { swatch_gap + swatch_w } else { 0.0 };
        let natural = (pad_l + icon_w + icon_gap + max_text + swatch_extra + pad_r).ceil() as i32;
        let item_w = min_width.map_or(natural, |m| natural.max(m)).max(1);
        let item_h = (32.0 * scale).round().max(18.0) as i32;
        let sep_h = (9.0 * scale).round().max(5.0) as i32;
        Self {
            item_w,
            item_h,
            sep_h,
            pad_l,
            icon_w,
            icon_gap,
            pad_r,
            swatch_w,
            swatch_h,
            swatch_gap,
        }
    }
}

struct ActiveMenu {
    hmenu: HMENU,
    items: Vec<MenuItem>,
    palette: MenuPalette,
    scale: f32,
    dpi: u32,
    fonts: MenuFonts,
    metrics: MenuMetrics,
    buf: Bitmap,
    selected_pos: Option<usize>,
    popup_styled: bool,
}

struct PopupFrame {
    orig: WNDPROC,
    bg: Color,
    border: Color,
    draw_outer_border: bool,
}

thread_local! {
    static ACTIVE: RefCell<Option<ActiveMenu>> = const { RefCell::new(None) };
    static POPUPS: RefCell<HashMap<isize, PopupFrame>> = RefCell::new(HashMap::new());
}

struct ActiveGuard;
impl Drop for ActiveGuard {
    fn drop(&mut self) {
        ACTIVE.with(|a| {
            *a.borrow_mut() = None;
        });
    }
}

struct MenuGuard(HMENU);
impl Drop for MenuGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                DestroyMenu(self.0);
            }
            self.0 = ptr::null_mut();
        }
    }
}

struct SolidBrushGuard(HBRUSH);
impl SolidBrushGuard {
    fn new(c: Color) -> Self {
        Self(unsafe { CreateSolidBrush(c.to_colorref()) })
    }
}
impl Drop for SolidBrushGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                DeleteObject(self.0 as HGDIOBJ);
            }
            self.0 = ptr::null_mut();
        }
    }
}

/// Verdadero cuando Windows tiene activo el modo de alto contraste (se respeta el menú del sistema).
pub fn is_high_contrast() -> bool {
    let mut hc = HighContrastW {
        cb_size: size_of::<HighContrastW>() as u32,
        dw_flags: 0,
        lpsz_default_scheme: ptr::null_mut(),
    };
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            hc.cb_size,
            &mut hc as *mut HighContrastW as *mut c_void,
            0,
        )
    };
    ok != 0 && (hc.dw_flags & HCF_HIGHCONTRASTON) != 0
}

/// DPI y escala del monitor donde se abrirá el menú.
pub fn dpi_at(pt: POINT, fallback_hwnd: HWND) -> (u32, f32) {
    let hmon = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
    if !hmon.is_null() {
        let mut dx: u32 = 0;
        let mut dy: u32 = 0;
        if unsafe { GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) } == 0 && dx > 0 {
            return (dx, (dx as f32 / 96.0).clamp(0.5, 4.0));
        }
    }
    let scale = app::scale(fallback_hwnd).clamp(0.5, 4.0);
    ((scale * 96.0).round() as u32, scale)
}

/// Muestra el menú emergente (propietario o del sistema en alto contraste) y devuelve el ID elegido.
/// Ningún préstamo de `RefCell` permanece activo mientras corre `TrackPopupMenuEx`.
pub fn show_popup(
    owner: HWND,
    items: &[MenuItem],
    palette: &MenuPalette,
    anchor: PopupAnchor,
    min_width: Option<i32>,
) -> Option<u32> {
    // Con otro menú abierto no se toca nada: Windows rechazaría el segundo y el primero dejaría de pintarse.
    if items.is_empty() || ACTIVE.with(|a| a.borrow().is_some()) {
        return None;
    }
    if is_high_contrast() {
        return show_system_popup(owner, items, anchor);
    }

    // El pincel de fondo se declara antes que el menú para liberarse después de DestroyMenu.
    let back_brush = SolidBrushGuard::new(palette.bg);
    let menu = MenuGuard(unsafe { CreatePopupMenu() });
    if menu.0.is_null() {
        return None;
    }

    let info = MENUINFO {
        cbSize: size_of::<MENUINFO>() as u32,
        fMask: MIM_BACKGROUND,
        dwStyle: 0,
        cyMax: 0,
        hbrBack: back_brush.0,
        dwContextHelpID: 0,
        dwMenuData: 0,
    };
    unsafe {
        SetMenuInfo(menu.0, &info);
    }

    insert_owner_draw_items(menu.0, items);

    let (dpi, scale) = dpi_at(POINT { x: anchor.x, y: anchor.y }, owner);
    let fonts = MenuFonts::new(scale);
    let metrics = MenuMetrics::compute(items, &fonts, scale, min_width);
    let buf = Bitmap::new(metrics.item_w, metrics.item_h);

    ACTIVE.with(|a| {
        *a.borrow_mut() = Some(ActiveMenu {
            hmenu: menu.0,
            items: items.to_vec(),
            palette: *palette,
            scale,
            dpi,
            fonts,
            metrics,
            buf,
            selected_pos: None,
            popup_styled: false,
        });
    });
    let _active_guard = ActiveGuard;

    let cmd = track_menu(owner, menu.0, anchor);
    (cmd > 0).then_some(cmd as u32)
}

fn show_system_popup(owner: HWND, items: &[MenuItem], anchor: PopupAnchor) -> Option<u32> {
    let menu = MenuGuard(unsafe { CreatePopupMenu() });
    if menu.0.is_null() {
        return None;
    }
    for item in items {
        match item {
            MenuItem::Separator => unsafe {
                AppendMenuW(menu.0, MF_SEPARATOR, 0, ptr::null());
            },
            MenuItem::Action {
                id,
                label,
                checked,
                disabled,
                ..
            } => {
                let mut flags = MF_STRING;
                if *checked {
                    flags |= MF_CHECKED;
                }
                if *disabled {
                    flags |= MF_GRAYED;
                }
                let w = wide_str(OsStr::new(label));
                unsafe {
                    AppendMenuW(menu.0, flags, *id as usize, w.as_ptr());
                }
            }
        }
    }
    let cmd = track_menu(owner, menu.0, anchor);
    (cmd > 0).then_some(cmd as u32)
}

fn track_menu(owner: HWND, hmenu: HMENU, anchor: PopupAnchor) -> i32 {
    // Sin SetForegroundWindow + WM_NULL posterior el menú no se cierra al hacer clic afuera.
    unsafe {
        SetForegroundWindow(owner);
    }
    // Sin animación el primer pintado llega a la ventana real y el marco se arregla desde el inicio.
    let flags =
        anchor.flags | TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY | TPM_NOANIMATION;
    let cmd = if let Some(rc) = anchor.exclude {
        let tpm = TPMPARAMS {
            cbSize: size_of::<TPMPARAMS>() as u32,
            rcExclude: rc,
        };
        unsafe { TrackPopupMenuEx(hmenu, flags, anchor.x, anchor.y, owner, &tpm) }
    } else {
        unsafe { TrackPopupMenuEx(hmenu, flags, anchor.x, anchor.y, owner, ptr::null()) }
    };
    unsafe {
        PostMessageW(owner, WM_NULL, 0, 0);
    }
    cmd
}

/// Inserta ítems con MFT_OWNERDRAW y MIIM_STRING juntos para que los lectores de pantalla lean el texto.
fn insert_owner_draw_items(hmenu: HMENU, items: &[MenuItem]) {
    for (idx, item) in items.iter().enumerate() {
        let mut mii: MENUITEMINFOW = unsafe { zeroed() };
        mii.cbSize = size_of::<MENUITEMINFOW>() as u32;
        mii.dwItemData = idx;
        match item {
            MenuItem::Separator => {
                mii.fMask = MIIM_FTYPE | MIIM_DATA;
                mii.fType = MFT_OWNERDRAW | MFT_SEPARATOR;
                unsafe {
                    InsertMenuItemW(hmenu, idx as u32, 1, &mii);
                }
            }
            MenuItem::Action {
                id,
                label,
                checked,
                disabled,
                ..
            } => {
                let mut wide = wide_str(OsStr::new(label));
                mii.fMask = MIIM_FTYPE | MIIM_ID | MIIM_STATE | MIIM_STRING | MIIM_DATA;
                mii.fType = MFT_OWNERDRAW;
                mii.wID = *id;
                mii.fState = (if *checked { MFS_CHECKED } else { 0 })
                    | (if *disabled { MFS_DISABLED } else { 0 });
                mii.dwTypeData = wide.as_mut_ptr();
                mii.cch = wide.len().saturating_sub(1) as u32;
                unsafe {
                    InsertMenuItemW(hmenu, idx as u32, 1, &mii);
                }
            }
        }
    }
}

/// Responde a WM_MEASUREITEM para el menú emergente activo.
pub unsafe fn on_measure_item(lparam: LPARAM) -> bool {
    if lparam == 0 {
        return false;
    }
    let mi = &mut *(lparam as *mut MEASUREITEMSTRUCT);
    if mi.CtlType != ODT_MENU {
        return false;
    }
    ACTIVE.with(|a| {
        let borrow = a.borrow();
        let Some(st) = borrow.as_ref() else {
            return false;
        };
        let Some(item) = st.items.get(mi.itemData) else {
            return false;
        };
        // Windows suma el ancho de la columna de marca de verificación a los ítems owner-draw.
        let check_w = {
            let v = GetSystemMetricsForDpi(SM_CXMENUCHECK, st.dpi);
            if v > 0 { v } else { GetSystemMetrics(SM_CXMENUCHECK) }
        };
        mi.itemWidth = (st.metrics.item_w - check_w).max(1) as u32;
        mi.itemHeight = match item {
            MenuItem::Separator => st.metrics.sep_h as u32,
            MenuItem::Action { .. } => st.metrics.item_h as u32,
        };
        true
    })
}

/// Responde a WM_DRAWITEM usando la misma rutina de pintado que las capturas fuera de pantalla.
pub unsafe fn on_draw_item(lparam: LPARAM) -> bool {
    if lparam == 0 {
        return false;
    }
    let d = &*(lparam as *const DRAWITEMSTRUCT);
    if d.CtlType != ODT_MENU {
        return false;
    }
    let (handled, style_pal) = ACTIVE.with(|a| {
        let mut borrow = a.borrow_mut();
        let Some(st) = borrow.as_mut() else {
            return (false, None);
        };
        if d.hwndItem != st.hmenu as HWND {
            return (false, None);
        }
        let idx = d.itemData;
        let Some(item) = st.items.get(idx).cloned() else {
            return (false, None);
        };
        let w = (d.rcItem.right - d.rcItem.left).max(1);
        let h = (d.rcItem.bottom - d.rcItem.top).max(1);
        if st.buf.width() != w || st.buf.height() != h {
            st.buf = Bitmap::new(w, h);
        }
        let state_disabled = (d.itemState & (ODS_DISABLED | ODS_GRAYED)) != 0;
        let selected = !state_disabled && (d.itemState & ODS_SELECTED) != 0;
        if selected {
            st.selected_pos = Some(idx);
        } else if st.selected_pos == Some(idx) {
            st.selected_pos = None;
        }
        {
            let mut c = st.buf.canvas();
            c.clear(st.palette.bg);
            draw_item(
                &mut c,
                &item,
                Rect::new(0.0, 0.0, w as f32, h as f32),
                &st.palette,
                &st.fonts,
                &st.metrics,
                st.scale,
                selected,
                state_disabled,
            );
        }
        BitBlt(
            d.hDC,
            d.rcItem.left,
            d.rcItem.top,
            w,
            h,
            st.buf.dc(),
            0,
            0,
            SRCCOPY,
        );
        let style_pal = (!st.popup_styled).then_some(st.palette);
        (true, style_pal)
    });
    // Sin préstamo de ACTIVE: DWM y la subclase del popup pueden despachar mensajes Win32.
    if let Some(pal) = style_pal {
        if style_popup_from_dc(d.hDC, pal) {
            ACTIVE.with(|a| {
                if let Some(st) = a.borrow_mut().as_mut() {
                    st.popup_styled = true;
                }
            });
        }
    }
    handled
}

/// Redondea y subclasea la ventana `#32768` del menú para reemplazar el marco gris de Windows.
unsafe fn style_popup_from_dc(hdc: HDC, palette: MenuPalette) -> bool {
    let hwnd = WindowFromDC(hdc);
    if hwnd.is_null() {
        return false;
    }
    let mut cls = [0u16; 32];
    let n = GetClassNameW(hwnd, cls.as_mut_ptr(), cls.len() as i32);
    if n <= 0 || String::from_utf16_lossy(&cls[..n as usize]) != "#32768" {
        return false;
    }
    let mut pid: u32 = 0;
    GetWindowThreadProcessId(hwnd, &mut pid);
    if pid != std::process::id() {
        return false;
    }

    let border = Color::mix(palette.bg, palette.fg, 0.18);
    let round: i32 = DWMWCP_ROUNDSMALL;
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_WINDOW_CORNER_PREFERENCE,
        &round as *const i32 as *const c_void,
        size_of::<i32>() as u32,
    );
    let border_ref: u32 = border.to_colorref();
    let dwm_border_ok = DwmSetWindowAttribute(
        hwnd,
        DWMWA_BORDER_COLOR,
        &border_ref as *const u32 as *const c_void,
        size_of::<u32>() as u32,
    ) == 0;
    let draw_outer = !dwm_border_ok;

    let key = hwnd as isize;
    let already = POPUPS.with(|p| {
        let mut map = p.borrow_mut();
        if let Some(frame) = map.get_mut(&key) {
            frame.bg = palette.bg;
            frame.border = border;
            frame.draw_outer_border = draw_outer;
            true
        } else {
            false
        }
    });
    if !already {
        let proc_ptr = popup_wnd_proc as *const () as isize;
        let prev = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, proc_ptr);
        if prev != 0 && prev != proc_ptr {
            let orig: WNDPROC = Some(std::mem::transmute::<
                isize,
                unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
            >(prev));
            POPUPS.with(|p| {
                p.borrow_mut().insert(
                    key,
                    PopupFrame {
                        orig,
                        bg: palette.bg,
                        border,
                        draw_outer_border: draw_outer,
                    },
                );
            });
        }
    }
    paint_popup_nc(hwnd, ptr::null_mut(), palette.bg, border, draw_outer);
    true
}

unsafe extern "system" fn popup_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let key = hwnd as isize;
    if msg == WM_NCDESTROY {
        let frame = POPUPS.with(|p| p.borrow_mut().remove(&key));
        if let Some(f) = frame {
            if let Some(orig) = f.orig {
                SetWindowLongPtrW(hwnd, GWLP_WNDPROC, orig as isize);
                return CallWindowProcW(Some(orig), hwnd, msg, wparam, lparam);
            }
        }
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }

    let info = POPUPS.with(|p| {
        p.borrow()
            .get(&key)
            .map(|f| (f.orig, f.bg, f.border, f.draw_outer_border))
    });
    let Some((orig, bg, border, draw_outer)) = info else {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    };

    let res = CallWindowProcW(orig, hwnd, msg, wparam, lparam);
    if msg == WM_NCPAINT {
        paint_popup_nc(hwnd, ptr::null_mut(), bg, border, draw_outer);
    } else if msg == WM_PRINT {
        let flags = lparam as u32;
        if (flags & PRF_NONCLIENT) != 0 && wparam != 0 {
            paint_popup_nc(hwnd, wparam as HDC, bg, border, draw_outer);
        }
    }
    res
}

/// Pinta la banda no cliente del popup con el fondo del menú y un borde de 1 px si DWM no lo puso.
unsafe fn paint_popup_nc(
    hwnd: HWND,
    target_dc: HDC,
    bg: Color,
    border: Color,
    draw_outer_border: bool,
) {
    let mut wr: RECT = zeroed();
    let mut cr: RECT = zeroed();
    if GetWindowRect(hwnd, &mut wr) == 0 || GetClientRect(hwnd, &mut cr) == 0 {
        return;
    }
    let w = wr.right - wr.left;
    let h = wr.bottom - wr.top;
    if w <= 0 || h <= 0 {
        return;
    }

    let mut tl = POINT {
        x: cr.left,
        y: cr.top,
    };
    let mut br = POINT {
        x: cr.right,
        y: cr.bottom,
    };
    ClientToScreen(hwnd, &mut tl);
    ClientToScreen(hwnd, &mut br);
    let cl = (tl.x - wr.left).clamp(0, w);
    let ct = (tl.y - wr.top).clamp(0, h);
    let cr_x = (br.x - wr.left).clamp(cl, w);
    let cb = (br.y - wr.top).clamp(ct, h);

    let (hdc, owned) = if !target_dc.is_null() {
        (target_dc, false)
    } else {
        let dc = GetWindowDC(hwnd);
        if dc.is_null() {
            return;
        }
        (dc, true)
    };

    let bg_brush = SolidBrushGuard::new(bg);
    if !bg_brush.0.is_null() {
        let bands = [
            RECT { left: 0, top: 0, right: w, bottom: ct },
            RECT { left: 0, top: cb, right: w, bottom: h },
            RECT { left: 0, top: ct, right: cl, bottom: cb },
            RECT { left: cr_x, top: ct, right: w, bottom: cb },
        ];
        for band in &bands {
            if band.right > band.left && band.bottom > band.top {
                FillRect(hdc, band, bg_brush.0);
            }
        }
    }

    if draw_outer_border {
        let border_brush = SolidBrushGuard::new(border);
        if !border_brush.0.is_null() {
            let outer = RECT {
                left: 0,
                top: 0,
                right: w,
                bottom: h,
            };
            FrameRect(hdc, &outer, border_brush.0);
        }
    }

    if owned {
        ReleaseDC(hwnd, hdc);
    }
}

/// Responde a WM_MENUCHAR para conservar atajos por inicial o mnemónico en ítems owner-draw.
pub fn on_menu_char(wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    let ch = char::from_u32((wparam & 0xFFFF) as u32)?;
    ACTIVE.with(|a| {
        let borrow = a.borrow();
        let st = borrow.as_ref()?;
        if lparam as HMENU != st.hmenu {
            return None;
        }
        let (action, pos) = match_menu_char(&st.items, ch, st.selected_pos);
        Some((((action as usize) << 16) | (pos & 0xFFFF)) as LRESULT)
    })
}

#[allow(clippy::too_many_arguments)]
fn draw_item(
    c: &mut Canvas<'_>,
    item: &MenuItem,
    r: Rect,
    palette: &MenuPalette,
    fonts: &MenuFonts,
    metrics: &MenuMetrics,
    scale: f32,
    selected: bool,
    force_disabled: bool,
) {
    match item {
        MenuItem::Separator => {
            let inset = (10.0 * scale).round();
            let cy = (r.y + r.h * 0.5).floor();
            // Rectángulo de 1 px exacto (evita que el antialiasing de GDI+ lo ensanche a 2 px).
            c.fill_rect(
                Rect::new(r.x + inset, cy, (r.w - 2.0 * inset).max(1.0), 1.0),
                palette.sep,
            );
        }
        MenuItem::Action {
            label,
            icon,
            checked,
            disabled,
            swatch,
            ..
        } => {
            let is_disabled = *disabled || force_disabled;
            if selected && !is_disabled {
                let ix = (4.0 * scale).round();
                let iy = (2.0 * scale).round();
                c.fill_round(
                    Rect::new(r.x + ix, r.y + iy, (r.w - 2.0 * ix).max(1.0), (r.h - 2.0 * iy).max(1.0)),
                    (4.0 * scale).round(),
                    palette.hover,
                    None,
                );
            }
            let icon_rect = Rect::new(r.x + metrics.pad_l, r.y, metrics.icon_w, r.h);
            if let Some(glyph) = icon {
                let col = if is_disabled { palette.dim } else { palette.fg };
                c.text(glyph, &fonts.icon, col, icon_rect, Align::Center, Align::Center);
            } else if *checked {
                let col = if is_disabled { palette.dim } else { palette.accent };
                c.text(GLYPH_CHECK, &fonts.icon, col, icon_rect, Align::Center, Align::Center);
            }
            let text_x = r.x + metrics.pad_l + metrics.icon_w + metrics.icon_gap;
            let right_extra = if swatch.is_some() {
                metrics.swatch_gap + metrics.swatch_w
            } else {
                0.0
            };
            let text_w = (r.right() - text_x - metrics.pad_r - right_extra).max(1.0);
            let text_col = if is_disabled { palette.dim } else { palette.fg };
            c.text(
                label,
                &fonts.text,
                text_col,
                Rect::new(text_x, r.y, text_w, r.h),
                Align::Near,
                Align::Center,
            );
            if let Some(sw) = swatch {
                let sx = r.right() - metrics.pad_r - metrics.swatch_w;
                let sy = r.y + ((r.h - metrics.swatch_h) / 2.0).round();
                let sr = Rect::new(sx, sy, metrics.swatch_w, metrics.swatch_h);
                let border = Color::mix(palette.bg, palette.fg, 0.22);
                c.fill_round(sr, (4.0 * scale).round(), sw.bg, Some(border));
                let dot = (6.0 * scale).round().max(3.0);
                let gap = (4.0 * scale).round().max(2.0);
                let dx = sx + ((metrics.swatch_w - (2.0 * dot + gap)) / 2.0).round();
                let dy = sy + ((metrics.swatch_h - dot) / 2.0).round();
                c.fill_ellipse(Rect::new(dx, dy, dot, dot), sw.bar);
                c.fill_ellipse(Rect::new(dx + dot + gap, dy, dot, dot), sw.accent);
            }
        }
    }
}

/// Renderiza el menú completo fuera de pantalla con la misma función de dibujo (usado por --bench).
pub fn render_offscreen(
    items: &[MenuItem],
    palette: &MenuPalette,
    scale: f32,
    highlight_id: Option<u32>,
) -> Bitmap {
    let k = if scale.is_finite() {
        scale.clamp(0.5, 4.0)
    } else {
        1.0
    };
    let fonts = MenuFonts::new(k);
    let metrics = MenuMetrics::compute(items, &fonts, k, None);
    let margin = (4.0 * k).round() as i32;
    let body_h: i32 = items
        .iter()
        .map(|it| match it {
            MenuItem::Separator => metrics.sep_h,
            MenuItem::Action { .. } => metrics.item_h,
        })
        .sum();
    let total_w = metrics.item_w + margin * 2;
    let total_h = body_h + margin * 2;

    let mut bmp = Bitmap::new(total_w, total_h);
    {
        let mut c = bmp.canvas();
        c.clear(palette.bg);
        let border = Color::mix(palette.bg, palette.fg, 0.18);
        c.fill_round(
            Rect::new(0.5, 0.5, total_w as f32 - 1.0, total_h as f32 - 1.0),
            (6.0 * k).round(),
            Color::TRANSPARENT,
            Some(border),
        );
        let mut y = margin as f32;
        for item in items {
            let ih = match item {
                MenuItem::Separator => metrics.sep_h as f32,
                MenuItem::Action { .. } => metrics.item_h as f32,
            };
            let selected = matches!(
                item,
                MenuItem::Action { id, disabled: false, .. } if highlight_id == Some(*id)
            );
            draw_item(
                &mut c,
                item,
                Rect::new(margin as f32, y, metrics.item_w as f32, ih),
                palette,
                &fonts,
                &metrics,
                k,
                selected,
                false,
            );
            y += ih;
        }
    }
    bmp
}

fn fold_char(ch: char) -> char {
    match ch.to_lowercase().next().unwrap_or(ch) {
        'á' | 'à' | 'ä' | 'â' => 'a',
        'é' | 'è' | 'ë' | 'ê' => 'e',
        'í' | 'ì' | 'ï' | 'î' => 'i',
        'ó' | 'ò' | 'ö' | 'ô' => 'o',
        'ú' | 'ù' | 'ü' | 'û' => 'u',
        'ñ' => 'n',
        other => other,
    }
}

/// Tecla del ítem: su primera letra o número.
fn item_shortcut_char(label: &str) -> Option<char> {
    label.chars().find(|c| c.is_alphanumeric()).map(fold_char)
}

/// Busca el ítem que corresponde a una tecla en WM_MENUCHAR (ejecuta si es único, cicla si hay varios).
fn match_menu_char(items: &[MenuItem], ch: char, current: Option<usize>) -> (u32, usize) {
    let target = fold_char(ch);
    let matches: Vec<usize> = items
        .iter()
        .enumerate()
        .filter_map(|(i, it)| match it {
            MenuItem::Action {
                label,
                disabled: false,
                ..
            } if item_shortcut_char(label) == Some(target) => Some(i),
            _ => None,
        })
        .collect();
    match matches.len() {
        0 => (MNC_IGNORE, 0),
        1 => (MNC_EXECUTE, matches[0]),
        _ => {
            let next = current
                .and_then(|cur| matches.iter().copied().find(|&p| p > cur))
                .unwrap_or(matches[0]);
            (MNC_SELECT, next)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::THEMES;
    use crate::gfx::Token;
    use windows_sys::Win32::UI::WindowsAndMessaging::GetMenuItemInfoW;

    #[test]
    fn all_builtin_themes_meet_wcag_aa_normal_and_hover() {
        for &(name, _) in &THEMES {
            let mut s = Settings::default();
            s.set_theme(name);
            let p_auto = {
                s.set_mode("auto");
                MenuPalette::from_settings(&s)
            };
            let p_light = {
                s.set_mode("claro");
                MenuPalette::from_settings(&s)
            };
            let p_dark = {
                s.set_mode("oscuro");
                MenuPalette::from_settings(&s)
            };
            assert_eq!(p_auto, p_light, "tema {name}: el menú no debe cambiar con el modo");
            assert_eq!(p_auto, p_dark, "tema {name}: el menú no debe cambiar con el modo");

            let c_norm = util::contrast_ratio(p_auto.fg, p_auto.bg);
            let c_hover = util::contrast_ratio(p_auto.fg, p_auto.hover);
            let c_acc = util::contrast_ratio(p_auto.accent, p_auto.bg);
            assert!(
                c_norm >= 4.5,
                "tema {name}: contraste normal {c_norm:.2} < 4.5"
            );
            assert!(
                c_hover >= 4.5,
                "tema {name}: contraste hover {c_hover:.2} < 4.5"
            );
            assert!(
                c_acc >= 3.0,
                "tema {name}: contraste marca {c_acc:.2} < 3.0"
            );
            // El hover debe distinguirse del fondo sin ser el azul de Windows.
            assert_ne!(p_auto.hover, p_auto.bg, "tema {name}: hover igual al fondo");
        }

        // Con tema personalizado sigue sus propios colores e ignora el modo de Ajustes.
        let mut custom = Settings::default();
        custom.set_color("bg", "#123456");
        custom.set_color("fg", "#F0F0F0");
        custom.set_color("bar", "#123456");
        let p_auto = {
            custom.set_mode("auto");
            MenuPalette::from_settings(&custom)
        };
        let p_light = {
            custom.set_mode("claro");
            MenuPalette::from_settings(&custom)
        };
        let p_dark = {
            custom.set_mode("oscuro");
            MenuPalette::from_settings(&custom)
        };
        assert_eq!(p_auto, p_light);
        assert_eq!(p_auto, p_dark);
        assert_eq!(p_auto.bg, Color::from_hex("#123456").unwrap());
        assert_eq!(p_auto.fg, Color::from_hex("#F0F0F0").unwrap());
        assert!(util::contrast_ratio(p_auto.accent, p_auto.bg) >= 3.0);
    }

    #[test]
    fn menu_char_matches_unique_cycles_duplicates_and_skips_disabled() {
        let items = vec![
            MenuItem::Action {
                id: 1,
                label: "Ajustes…".into(),
                icon: None,
                checked: false,
                disabled: false,
                swatch: None,
            },
            MenuItem::Action {
                id: 2,
                label: "Actualizar".into(),
                icon: None,
                checked: false,
                disabled: false,
                swatch: None,
            },
            MenuItem::Separator,
            MenuItem::Action {
                id: 3,
                label: "Cerrar".into(),
                icon: None,
                checked: false,
                disabled: false,
                swatch: None,
            },
            MenuItem::Action {
                id: 4,
                label: "Deshabilitado".into(),
                icon: None,
                checked: false,
                disabled: true,
                swatch: None,
            },
        ];
        // Coincidencia única -> ejecuta directo
        assert_eq!(match_menu_char(&items, 'c', None), (MNC_EXECUTE, 3));
        assert_eq!(match_menu_char(&items, 'C', None), (MNC_EXECUTE, 3));
        // Coincidencia múltiple -> cicla entre posiciones
        assert_eq!(match_menu_char(&items, 'a', None), (MNC_SELECT, 0));
        assert_eq!(match_menu_char(&items, 'a', Some(0)), (MNC_SELECT, 1));
        assert_eq!(match_menu_char(&items, 'a', Some(1)), (MNC_SELECT, 0));
        // Deshabilitado o sin coincidencia -> ignora
        assert_eq!(match_menu_char(&items, 'd', None), (MNC_IGNORE, 0));
        assert_eq!(match_menu_char(&items, 'z', None), (MNC_IGNORE, 0));
    }

    #[test]
    fn owner_draw_items_preserve_string_for_screen_readers() {
        let menu = MenuGuard(unsafe { CreatePopupMenu() });
        assert!(!menu.0.is_null());
        let items = vec![
            MenuItem::Action {
                id: 1001,
                label: "Ajustes…".into(),
                icon: Some("\u{E713}"),
                checked: false,
                disabled: false,
                swatch: None,
            },
            MenuItem::Separator,
            MenuItem::Action {
                id: 1006,
                label: "Cerrar".into(),
                icon: Some("\u{E711}"),
                checked: false,
                disabled: false,
                swatch: None,
            },
        ];
        insert_owner_draw_items(menu.0, &items);

        let mut buf = [0u16; 64];
        let mut mii: MENUITEMINFOW = unsafe { zeroed() };
        mii.cbSize = size_of::<MENUITEMINFOW>() as u32;
        mii.fMask = MIIM_STRING | MIIM_FTYPE | MIIM_DATA;
        mii.dwTypeData = buf.as_mut_ptr();
        mii.cch = buf.len() as u32;
        let ok = unsafe { GetMenuItemInfoW(menu.0, 0, 1, &mut mii) };
        assert_ne!(ok, 0);
        assert_ne!(mii.fType & MFT_OWNERDRAW, 0);
        let text = String::from_utf16_lossy(&buf[..mii.cch as usize]);
        assert_eq!(text, "Ajustes…");
    }

    #[test]
    fn offscreen_menu_renders_dark_and_light_cleanly() {
        let _tok = Token::start().unwrap();
        let items = vec![
            MenuItem::Action {
                id: 1000,
                label: "Reactivar sesión de Claude".into(),
                icon: Some("\u{E72C}"),
                checked: false,
                disabled: false,
                swatch: None,
            },
            MenuItem::Separator,
            MenuItem::Action {
                id: 1002,
                label: "Actualizar".into(),
                icon: Some("\u{E895}"),
                checked: false,
                disabled: false,
                swatch: None,
            },
            MenuItem::Action {
                id: 1005,
                label: "Mostrar en la barra de tareas".into(),
                icon: None,
                checked: true,
                disabled: false,
                swatch: None,
            },
        ];
        for theme in ["Turquesa", "Turquesa claro"] {
            let mut s = Settings::default();
            s.set_theme(theme);
            let p = MenuPalette::from_settings(&s);
            let bmp = render_offscreen(&items, &p, 1.0, Some(1002));
            assert!(bmp.width() > 180 && bmp.height() > 100);
            assert!(bmp.pixels().iter().all(|&px| (px >> 24) == 255));
        }
    }
}
