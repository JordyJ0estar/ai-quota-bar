// Aviso modal propio con GDI+ que sustituye a los MessageBox del sistema.
use std::cell::Cell;
use std::ffi::OsStr;
use std::mem::{size_of, zeroed};
use std::ptr;
use std::rc::Rc;
use std::sync::Once;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, EndPaint, GetMonitorInfoW, InvalidateRect, MonitorFromPoint,
    MonitorFromWindow, HMONITOR, MONITORINFO, MONITOR_DEFAULTTONEAREST, PAINTSTRUCT, SRCCOPY,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, IsWindowEnabled, ReleaseCapture, SetActiveWindow, SetCapture, SetFocus,
    TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT, VK_SPACE,
    VK_TAB,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW,
    GetWindowLongPtrW, IsWindow, IsWindowVisible, LoadCursorW, PostMessageW, PostQuitMessage,
    PostThreadMessageW, RegisterClassExW, SetCursor, SetForegroundWindow, SetWindowLongPtrW,
    SetWindowPos, ShowWindow, TranslateMessage, CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA, HTCLIENT,
    IDC_ARROW, IDC_HAND, MSG, SWP_NOACTIVATE, SWP_NOZORDER, SW_SHOW, SW_SHOWNORMAL,
    WM_CAPTURECHANGED, WM_CLOSE, WM_DPICHANGED, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCDESTROY, WM_NULL, WM_PAINT, WM_SETCURSOR, WNDCLASSEXW,
    WS_CAPTION, WS_EX_APPWINDOW, WS_EX_DLGMODALFRAME, WS_EX_TOPMOST, WS_POPUP, WS_SYSMENU,
};

use crate::ai_notice::{self, Host};
use crate::app;
use crate::config::{Consent, Paths};
use crate::gfx::{self, Align, Bitmap, Canvas, Color, Rect};
use crate::lang;
use crate::settings_ui::{
    apply_titlebar_theme, apply_window_icon, center_on_monitor, draw_button, px, unpack_xy, Fonts,
    Palette,
};
use crate::setup_ui::{button_width, draw_mark, draw_primary_button};
use crate::tr;
use crate::tray::APP_NAME;
use crate::util::wide_str;

const BASE_W: f32 = 480.0;
const CLASS_NAME: &str = "AIQuotaBarDialogWindow";
const CLICK_GUARD_MS: u64 = 250;

static CLASS_REG: Once = Once::new();

thread_local! {
    static OPEN_GUARD: Cell<bool> = const { Cell::new(false) };
    static OPEN_HWND: Cell<HWND> = const { Cell::new(ptr::null_mut()) };
}

/// Verdadero si ya hay un aviso modal propio abierto en este hilo.
pub(crate) fn is_open() -> bool {
    OPEN_GUARD.with(Cell::get)
}

struct OpenGuard;
impl Drop for OpenGuard {
    fn drop(&mut self) {
        OPEN_HWND.with(|c| c.set(ptr::null_mut()));
        OPEN_GUARD.with(|c| c.set(false));
        // Si quedó un fallo de actualización pendiente mientras había otro aviso abierto, lo reenvía ahora.
        if crate::version::has_failure() {
            let h = crate::widget::hwnd();
            if !h.is_null() {
                unsafe {
                    PostMessageW(h, crate::widget::WM_APP_VERSION, 0, 0);
                }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Ask {
    pub title: String,
    pub optional: bool, // dibuja «Opcional» atenuado a la derecha del título
    pub body: String,   // puede traer '\n'
    pub accept: &'static str,
    pub decline: &'static str,
    pub danger: bool, // botón de aceptar en p.danger
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Btn {
    Accept,
    Decline,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KeyEffect {
    None,
    Redraw,
    Finish(bool),
}

pub(crate) struct Layout {
    pub(crate) width: f32,
    pub(crate) height: f32,
    pub(crate) mark_rect: Rect,
    pub(crate) title_rect: Rect,
    pub(crate) optional_rect: Option<Rect>,
    pub(crate) optional_label: &'static str,
    pub(crate) body_rect: Rect,
    pub(crate) footer_rect: Rect,
    pub(crate) accept_rect: Rect,
    pub(crate) decline_rect: Rect,
    pub(crate) hits: Vec<(Btn, Rect)>,
}

/// Pinta la barra de título con el mismo fondo y texto que el contenido (Windows 11; ignorado en 10).
pub(crate) fn blend_caption(hwnd: HWND, palette: Palette) {
    let bg = palette.bg.to_colorref();
    let fg = palette.text.to_colorref();
    unsafe {
        // DWMWA_CAPTION_COLOR = 35, DWMWA_TEXT_COLOR = 36
        DwmSetWindowAttribute(hwnd, 35, &bg as *const u32 as *const _, 4);
        DwmSetWindowAttribute(hwnd, 36, &fg as *const u32 as *const _, 4);
    }
}

fn initial_focus(danger: bool) -> Btn {
    if danger {
        Btn::Decline
    } else {
        Btn::Accept
    }
}

/// Lógica pura de navegación por teclado y activación; ignora autorrepetición en Intro/Espacio/Esc.
fn handle_key(
    vk: u16,
    repeat: bool,
    single: bool,
    focus: &mut Btn,
    show_focus_ring: &mut bool,
) -> KeyEffect {
    match vk {
        VK_TAB | VK_LEFT | VK_RIGHT => {
            if single {
                *focus = Btn::Accept;
            } else {
                *focus = match *focus {
                    Btn::Accept => Btn::Decline,
                    Btn::Decline => Btn::Accept,
                };
            }
            *show_focus_ring = true;
            KeyEffect::Redraw
        }
        VK_RETURN | VK_SPACE => {
            if repeat {
                KeyEffect::None
            } else {
                KeyEffect::Finish(*focus == Btn::Accept)
            }
        }
        VK_ESCAPE => {
            if repeat {
                KeyEffect::None
            } else {
                KeyEffect::Finish(false)
            }
        }
        _ => KeyEffect::None,
    }
}

pub(crate) fn clamp_to_work_area(x: i32, y: i32, w: i32, h: i32, wa: RECT) -> (i32, i32) {
    let max_x = (wa.right - w).max(wa.left);
    let max_y = (wa.bottom - h).max(wa.top);
    (x.clamp(wa.left, max_x), y.clamp(wa.top, max_y))
}

/// Calcula posiciones y alto total del aviso a partir de su contenido.
pub(crate) fn layout(c: &Canvas<'_>, fonts: &Fonts, k: f32, ask: &Ask) -> Layout {
    let width = px(BASE_W, k);
    let margin_x = px(28.0, k);
    let content_x = margin_x;
    let content_w = (width - 2.0 * margin_x).max(1.0);
    let header_y = px(26.0, k);

    let mark_side = px(28.0, k);
    let mark_gap = px(12.0, k);
    let title_x = content_x + mark_side + mark_gap;
    let right_edge = content_x + content_w;

    let optional_label = lang::t("Opcional", "Optional");
    let (opt_w, opt_h) = if ask.optional {
        c.measure(optional_label, &fonts.small)
    } else {
        (0.0, 0.0)
    };
    let opt_gap = if ask.optional { px(12.0, k) } else { 0.0 };
    let title_w = (right_edge - title_x - opt_w - opt_gap).max(px(80.0, k));
    let title_h = c.measure_wrapped(&ask.title, &fonts.title, title_w).1;
    let header_h = title_h.max(mark_side);

    let mark_rect = Rect::new(
        content_x,
        header_y + ((header_h - mark_side) / 2.0).round(),
        mark_side,
        mark_side,
    );
    let title_rect = Rect::new(
        title_x,
        header_y + ((header_h - title_h) / 2.0).round(),
        title_w,
        title_h,
    );
    let optional_rect = if ask.optional {
        let line1_h = c
            .measure(gfx::line_sample(lang::current()), &fonts.title)
            .1
            .min(title_h);
        let oy = title_rect.y + ((line1_h - opt_h) / 2.0).round();
        Some(Rect::new(right_edge - opt_w, oy, opt_w, opt_h))
    } else {
        None
    };

    let body_y = header_y + header_h + px(14.0, k);
    let body_h = c.measure_wrapped(&ask.body, &fonts.body, content_w).1;
    let body_rect = Rect::new(content_x, body_y, content_w, body_h);

    let btn_h = px(36.0, k);
    let footer_pad_v = px(16.0, k);
    let footer_y = body_rect.bottom() + px(22.0, k);
    let footer_h = btn_h + 2.0 * footer_pad_v;
    let footer_rect = Rect::new(0.0, footer_y, width, footer_h);

    let btn_y = footer_y + footer_pad_v;
    let btn_gap = px(8.0, k);
    let accept_w = button_width(c, ask.accept, fonts, true, k);
    let accept_rect = Rect::new(right_edge - accept_w, btn_y, accept_w, btn_h);
    let mut hits = vec![(Btn::Accept, accept_rect)];
    let decline_rect = if ask.decline.is_empty() {
        Rect::new(accept_rect.x, btn_y, 0.0, btn_h)
    } else {
        let decline_w = button_width(c, ask.decline, fonts, false, k);
        let r = Rect::new(accept_rect.x - btn_gap - decline_w, btn_y, decline_w, btn_h);
        hits.push((Btn::Decline, r));
        r
    };

    Layout {
        width,
        height: footer_rect.bottom(),
        mark_rect,
        title_rect,
        optional_rect,
        optional_label,
        body_rect,
        footer_rect,
        accept_rect,
        decline_rect,
        hits,
    }
}

/// Pinta el aviso completo con estados de puntero y foco en los dos botones.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint(
    c: &mut Canvas<'_>,
    l: &Layout,
    ask: &Ask,
    fonts: &Fonts,
    palette: Palette,
    k: f32,
    hover: Option<Btn>,
    pressed: Option<Btn>,
    focus: Option<Btn>,
) {
    c.clear(palette.bg);

    draw_mark(c, l.mark_rect, 1.0);
    c.text_wrapped(
        &ask.title,
        &fonts.title,
        palette.text,
        Rect::new(
            l.title_rect.x,
            l.title_rect.y,
            l.title_rect.w,
            l.title_rect.h + 2.0,
        ),
        Align::Near,
        Align::Near,
    );
    if let Some(opt_r) = l.optional_rect {
        c.text(
            l.optional_label,
            &fonts.small,
            palette.muted,
            Rect::new(opt_r.x, opt_r.y, opt_r.w + 1.0, opt_r.h + 2.0),
            Align::Far,
            Align::Near,
        );
    }

    let body_col = Color::mix(palette.text, palette.muted, 0.15);
    c.text_wrapped(
        &ask.body,
        &fonts.body,
        body_col,
        Rect::new(
            l.body_rect.x,
            l.body_rect.y,
            l.body_rect.w,
            l.body_rect.h + 2.0,
        ),
        Align::Near,
        Align::Near,
    );

    // --- Franja de pie ---
    c.fill_rect(l.footer_rect, palette.side);
    c.line(
        0.0,
        l.footer_rect.y + 0.5,
        l.width,
        l.footer_rect.y + 0.5,
        palette.line,
        1.0,
    );

    if !ask.decline.is_empty() {
        draw_button(
            c,
            l.decline_rect,
            ask.decline,
            None,
            &fonts.body,
            &fonts.glyph,
            palette,
            k,
            false,
            false,
            if hover == Some(Btn::Decline) {
                1.0
            } else {
                0.0
            },
            if pressed == Some(Btn::Decline) {
                1.0
            } else {
                0.0
            },
            focus == Some(Btn::Decline),
        );
    }
    draw_primary_button(
        c,
        l.accept_rect,
        ask.accept,
        fonts,
        palette,
        k,
        ask.danger,
        if hover == Some(Btn::Accept) { 1.0 } else { 0.0 },
        if pressed == Some(Btn::Accept) {
            1.0
        } else {
            0.0
        },
        focus == Some(Btn::Accept),
    );
}

#[cfg(test)]
/// Renderiza el aviso en memoria con el alto exacto calculado por `layout`.
pub(crate) fn render(ask: &Ask, dark: bool, k: f32) -> Bitmap {
    let palette = crate::setup_ui::palette(dark);
    let fonts = Fonts::new(k, "Segoe UI");
    let mut scratch = Bitmap::new(1, 1);
    let l = {
        let sc = scratch.canvas();
        layout(&sc, &fonts, k, ask)
    };
    let mut bmp = Bitmap::new(l.width.ceil() as i32, l.height.ceil() as i32);
    {
        let mut c = bmp.canvas();
        paint(&mut c, &l, ask, &fonts, palette, k, None, None, None);
    }
    bmp
}

// --- Ventana modal Win32 ---

struct DialogState {
    ask: Ask,
    palette: Palette,
    scale: f32,
    fonts: Fonts,
    layout: Layout,
    backbuf: Bitmap,
    dirty: bool,
    style: u32,
    ex_style: u32,
    hover: Option<Btn>,
    pressed: Option<Btn>,
    focus: Btn,
    show_focus_ring: bool,
    tracking_mouse: bool,
    shown_at: Instant,
    result: Rc<Cell<Option<bool>>>,
}

impl DialogState {
    fn hit_test(&self, x: f32, y: f32) -> Option<Btn> {
        self.layout
            .hits
            .iter()
            .find(|(_, r)| r.contains(x, y))
            .map(|&(b, _)| b)
    }

    fn finish(&self, accepted: bool) {
        if self.result.get().is_none() {
            self.result.set(Some(accepted));
            // Despierta GetMessageW si el cierre ocurrió durante un mensaje enviado.
            unsafe {
                PostThreadMessageW(GetCurrentThreadId(), WM_NULL, 0, 0);
            }
        }
    }

    fn rescale(&mut self, new_scale: f32) -> (i32, i32) {
        self.scale = new_scale;
        self.fonts = Fonts::new(new_scale, "Segoe UI");
        let mut scratch = Bitmap::new(1, 1);
        let l = {
            let sc = scratch.canvas();
            layout(&sc, &self.fonts, new_scale, &self.ask)
        };
        let cw = l.width.ceil() as i32;
        let ch = l.height.ceil() as i32;
        self.layout = l;
        self.backbuf = Bitmap::new(cw, ch);
        self.dirty = true;
        let dpi = (new_scale * 96.0).round().max(48.0) as u32;
        outer_size(cw, ch, self.style, self.ex_style, dpi)
    }
}

fn register_class(hinst: *mut core::ffi::c_void) {
    CLASS_REG.call_once(|| {
        let cls_w = wide_str(OsStr::new(CLASS_NAME));
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(dlg_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: ptr::null_mut(),
            hCursor: unsafe { LoadCursorW(ptr::null_mut(), IDC_ARROW) },
            hbrBackground: ptr::null_mut(),
            lpszMenuName: ptr::null(),
            lpszClassName: cls_w.as_ptr(),
            hIconSm: ptr::null_mut(),
        };
        unsafe {
            RegisterClassExW(&wc);
        }
    });
}

pub(crate) fn outer_size(
    client_w: i32,
    client_h: i32,
    style: u32,
    ex_style: u32,
    dpi: u32,
) -> (i32, i32) {
    let mut r = RECT {
        left: 0,
        top: 0,
        right: client_w,
        bottom: client_h,
    };
    unsafe {
        AdjustWindowRectExForDpi(&mut r, style, 0, ex_style, dpi);
    }
    (r.right - r.left, r.bottom - r.top)
}

pub(crate) fn monitor_work_area(mon: HMONITOR) -> Option<RECT> {
    if mon.is_null() {
        return None;
    }
    let mut mi: MONITORINFO = unsafe { zeroed() };
    mi.cbSize = size_of::<MONITORINFO>() as u32;
    if unsafe { GetMonitorInfoW(mon, &mut mi) } != 0 {
        Some(mi.rcWork)
    } else {
        None
    }
}

pub(crate) fn monitor_scale(mon: HMONITOR, fallback_hwnd: HWND) -> f32 {
    if !mon.is_null() {
        let mut dx: u32 = 0;
        let mut dy: u32 = 0;
        if unsafe { GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) } == 0 && dx > 0 {
            return dx as f32 / 96.0;
        }
    }
    app::scale(fallback_hwnd)
}

pub(crate) fn place_on_monitor(mon: HMONITOR, visible_owner: HWND, w: i32, h: i32) -> (i32, i32) {
    let (cx, cy) = if !visible_owner.is_null() {
        center_on_monitor(visible_owner, w, h)
    } else if let Some(wa) = monitor_work_area(mon) {
        (
            wa.left + ((wa.right - wa.left) - w) / 2,
            wa.top + ((wa.bottom - wa.top) - h) / 2,
        )
    } else {
        center_on_monitor(ptr::null_mut(), w, h)
    };
    match monitor_work_area(mon) {
        Some(wa) => clamp_to_work_area(cx, cy, w, h, wa),
        None => (cx, cy),
    }
}

/// Muestra un aviso modal propio y devuelve `true` solo si el usuario acepta.
pub(crate) fn ask(owner: HWND, ask: &Ask, palette: Palette) -> bool {
    // Evita reentrada: si ya hay un aviso abierto en este hilo, lo trae al frente.
    if OPEN_GUARD.with(Cell::get) {
        let existing = OPEN_HWND.with(Cell::get);
        if !existing.is_null() && unsafe { IsWindow(existing) } != 0 {
            unsafe {
                ShowWindow(existing, SW_SHOW);
                SetForegroundWindow(existing);
            }
        }
        return false;
    }
    OPEN_GUARD.with(|c| c.set(true));
    let _guard = OpenGuard;

    let valid_owner = !owner.is_null() && unsafe { IsWindow(owner) } != 0;
    let owner_visible = valid_owner && unsafe { IsWindowVisible(owner) } != 0;
    let hmon = if owner_visible {
        unsafe { MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST) }
    } else {
        let mut pt: POINT = unsafe { zeroed() };
        unsafe {
            GetCursorPos(&mut pt);
            MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST)
        }
    };

    let scale = monitor_scale(
        hmon,
        if owner_visible {
            owner
        } else {
            ptr::null_mut()
        },
    );
    let fonts = Fonts::new(scale, "Segoe UI");
    let mut scratch = Bitmap::new(1, 1);
    let (gdip_ok, l) = {
        let sc = scratch.canvas();
        let (mw, mh) = sc.measure("A", &fonts.body);
        if mw <= 0.0 || mh <= 0.0 {
            (false, layout(&sc, &fonts, scale, ask))
        } else {
            (true, layout(&sc, &fonts, scale, ask))
        }
    };
    // Sin GDI+ activo nunca se concede permiso ni se intenta abrir ventana vacía.
    if !gdip_ok {
        return false;
    }

    let style = WS_POPUP | WS_CAPTION | WS_SYSMENU;
    let ex_style =
        WS_EX_TOPMOST | WS_EX_DLGMODALFRAME | if owner.is_null() { WS_EX_APPWINDOW } else { 0 };
    let cw = l.width.ceil() as i32;
    let ch = l.height.ceil() as i32;
    let init_dpi = (scale * 96.0).round().max(48.0) as u32;
    let (win_w, win_h) = outer_size(cw, ch, style, ex_style, init_dpi);
    let (x, y) = place_on_monitor(
        hmon,
        if owner_visible {
            owner
        } else {
            ptr::null_mut()
        },
        win_w,
        win_h,
    );

    let result = Rc::new(Cell::new(None::<bool>));
    let mut state = Box::new(DialogState {
        ask: ask.clone(),
        palette,
        scale,
        fonts,
        layout: l,
        backbuf: Bitmap::new(cw, ch),
        dirty: true,
        style,
        ex_style,
        hover: None,
        pressed: None,
        focus: initial_focus(ask.danger),
        show_focus_ring: false,
        tracking_mouse: false,
        shown_at: Instant::now(),
        result: Rc::clone(&result),
    });

    let hinst = unsafe { GetModuleHandleW(ptr::null()) };
    register_class(hinst);
    let cls_w = wide_str(OsStr::new(CLASS_NAME));
    let title_w = wide_str(OsStr::new(APP_NAME));
    let owner_arg = if valid_owner { owner } else { ptr::null_mut() };

    let hwnd = unsafe {
        CreateWindowExW(
            ex_style,
            cls_w.as_ptr(),
            title_w.as_ptr(),
            style,
            x,
            y,
            win_w,
            win_h,
            owner_arg,
            ptr::null_mut(),
            hinst,
            ptr::null(),
        )
    };
    if hwnd.is_null() {
        // `state` sigue en el Box local y se libera aquí una sola vez.
        return false;
    }

    let real_dpi = unsafe { GetDpiForWindow(hwnd) };
    if real_dpi > 0 && real_dpi != init_dpi {
        let (rw, rh) = state.rescale(real_dpi as f32 / 96.0);
        let mon_now = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
        let (rx, ry) = place_on_monitor(mon_now, hwnd, rw, rh);
        unsafe {
            SetWindowPos(
                hwnd,
                ptr::null_mut(),
                rx,
                ry,
                rw,
                rh,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }

    apply_titlebar_theme(hwnd, palette.dark, false);
    blend_caption(hwnd, palette);
    apply_window_icon(hwnd, owner_arg, hinst);

    state.shown_at = Instant::now();
    // A partir de aquí `hwnd` es dueño del estado y solo `WM_NCDESTROY` lo libera.
    let raw_state = Box::into_raw(state);
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, raw_state as isize);
    }
    OPEN_HWND.with(|c| c.set(hwnd));

    let owner_was_enabled = valid_owner && unsafe { IsWindowEnabled(owner) } != 0;
    if owner_was_enabled {
        unsafe {
            EnableWindow(owner, 0);
        }
    }

    unsafe {
        ShowWindow(hwnd, SW_SHOWNORMAL);
        SetForegroundWindow(hwnd);
        SetFocus(hwnd);
    }

    // Bucle modal propio: sale al responder, cerrarse, destruirse el dueño o llegar WM_QUIT.
    let mut msg: MSG = unsafe { zeroed() };
    while result.get().is_none() {
        if valid_owner && unsafe { IsWindow(owner) } == 0 {
            result.set(Some(false));
            break;
        }
        if unsafe { IsWindow(hwnd) } == 0 {
            break;
        }
        let gm = unsafe { GetMessageW(&mut msg, ptr::null_mut(), 0, 0) };
        if gm <= 0 {
            if gm == 0 {
                unsafe {
                    PostQuitMessage(msg.wParam as i32);
                }
            }
            result.set(Some(false));
            break;
        }
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    // Habilita y reactiva el dueño ANTES de destruir el aviso para no perder el foco.
    if owner_was_enabled && unsafe { IsWindow(owner) } != 0 {
        unsafe {
            EnableWindow(owner, 1);
            if IsWindowVisible(owner) != 0 {
                SetActiveWindow(owner);
                SetForegroundWindow(owner);
            }
        }
    }
    if unsafe { IsWindow(hwnd) } != 0 {
        unsafe {
            DestroyWindow(hwnd);
        }
    }

    result.get().unwrap_or(false)
}

unsafe extern "system" fn dlg_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_ERASEBKGND {
        return 1;
    }

    let raw = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut DialogState;
    if raw.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }

    match msg {
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            if !hdc.is_null() {
                let (src_dc, w, h) = {
                    let st = &mut *raw;
                    if st.dirty {
                        let press = st.pressed.filter(|&b| st.hover == Some(b));
                        let foc = if st.show_focus_ring {
                            Some(st.focus)
                        } else {
                            None
                        };
                        let mut c = st.backbuf.canvas();
                        paint(
                            &mut c, &st.layout, &st.ask, &st.fonts, st.palette, st.scale, st.hover,
                            press, foc,
                        );
                        st.dirty = false;
                    }
                    (st.backbuf.dc(), st.backbuf.width(), st.backbuf.height())
                };
                BitBlt(hdc, 0, 0, w, h, src_dc, 0, 0, SRCCOPY);
            }
            EndPaint(hwnd, &ps);
            0
        }
        WM_MOUSEMOVE => {
            let (x, y) = unpack_xy(lparam);
            let (need_track, need_redraw) = {
                let st = &mut *raw;
                let track = !st.tracking_mouse;
                if track {
                    st.tracking_mouse = true;
                }
                let hit = st.hit_test(x, y);
                let changed = st.hover != hit;
                if changed {
                    st.hover = hit;
                    st.dirty = true;
                }
                (track, changed)
            };
            if need_track {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                TrackMouseEvent(&mut tme);
            }
            if need_redraw {
                InvalidateRect(hwnd, ptr::null(), 0);
            }
            0
        }
        WM_MOUSELEAVE => {
            let need_redraw = {
                let st = &mut *raw;
                st.tracking_mouse = false;
                let had = st.hover.take().is_some();
                if had {
                    st.dirty = true;
                }
                had
            };
            if need_redraw {
                InvalidateRect(hwnd, ptr::null(), 0);
            }
            0
        }
        WM_LBUTTONDOWN => {
            let (x, y) = unpack_xy(lparam);
            let (capture, need_redraw) = {
                let st = &mut *raw;
                if st.shown_at.elapsed() < Duration::from_millis(CLICK_GUARD_MS) {
                    (false, false)
                } else if let Some(hit) = st.hit_test(x, y) {
                    st.pressed = Some(hit);
                    st.hover = Some(hit);
                    st.show_focus_ring = false;
                    st.dirty = true;
                    (true, true)
                } else {
                    (false, false)
                }
            };
            if capture {
                SetCapture(hwnd);
            }
            if need_redraw {
                InvalidateRect(hwnd, ptr::null(), 0);
            }
            0
        }
        WM_LBUTTONUP => {
            let (x, y) = unpack_xy(lparam);
            let (release, need_redraw) = {
                let st = &mut *raw;
                if let Some(pressed) = st.pressed.take() {
                    let hit = st.hit_test(x, y);
                    st.hover = hit;
                    st.dirty = true;
                    if hit == Some(pressed) {
                        st.finish(pressed == Btn::Accept);
                    }
                    (true, true)
                } else {
                    (false, false)
                }
            };
            if release {
                ReleaseCapture();
            }
            if need_redraw {
                InvalidateRect(hwnd, ptr::null(), 0);
            }
            0
        }
        WM_CAPTURECHANGED => {
            let need_redraw = {
                let st = &mut *raw;
                let had = st.pressed.take().is_some();
                if had {
                    st.dirty = true;
                }
                had
            };
            if need_redraw {
                InvalidateRect(hwnd, ptr::null(), 0);
            }
            0
        }
        WM_SETCURSOR => {
            if wparam == hwnd as usize && (lparam & 0xFFFF) as u32 == HTCLIENT {
                let has_hover = (&*raw).hover.is_some();
                let cur = LoadCursorW(
                    ptr::null_mut(),
                    if has_hover { IDC_HAND } else { IDC_ARROW },
                );
                if !cur.is_null() {
                    SetCursor(cur);
                    return 1;
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_KEYDOWN => {
            let vk = (wparam & 0xFFFF) as u16;
            let repeat = ((lparam >> 30) & 1) != 0;
            let need_redraw = {
                let st = &mut *raw;
                let single = st.ask.decline.is_empty();
                match handle_key(vk, repeat, single, &mut st.focus, &mut st.show_focus_ring) {
                    KeyEffect::Redraw => {
                        st.dirty = true;
                        true
                    }
                    KeyEffect::Finish(ok) => {
                        st.finish(ok);
                        false
                    }
                    KeyEffect::None => false,
                }
            };
            if need_redraw {
                InvalidateRect(hwnd, ptr::null(), 0);
            }
            0
        }
        WM_DPICHANGED => {
            let new_dpi = (wparam & 0xFFFF) as u32;
            let suggested = lparam as *const RECT;
            let (win_w, win_h) = {
                let st = &mut *raw;
                st.rescale((new_dpi as f32 / 96.0).max(0.5))
            };
            let (sx, sy) = if !suggested.is_null() {
                ((*suggested).left, (*suggested).top)
            } else {
                center_on_monitor(hwnd, win_w, win_h)
            };
            let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            let (x, y) = match monitor_work_area(mon) {
                Some(wa) => clamp_to_work_area(sx, sy, win_w, win_h, wa),
                None => (sx, sy),
            };
            SetWindowPos(
                hwnd,
                ptr::null_mut(),
                x,
                y,
                win_w,
                win_h,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            InvalidateRect(hwnd, ptr::null(), 0);
            0
        }
        WM_CLOSE => {
            // No destruye todavía: el bucle modal rehabilita al dueño antes de destruir.
            (&*raw).finish(false);
            0
        }
        WM_NCDESTROY => {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            let st = Box::from_raw(raw);
            st.finish(false);
            drop(st);
            PostThreadMessageW(GetCurrentThreadId(), WM_NULL, 0, 0);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

// --- Fábrica de los avisos reales ---

pub(crate) fn usage(paths: &Paths) -> Ask {
    Ask {
        title: lang::t("Uso de tokens de este PC", "Token usage on this PC").to_string(),
        optional: false,
        body: Consent::notice_usage(paths),
        accept: lang::t("Permitir", "Allow"),
        decline: lang::t("Cerrar", "Quit"),
        danger: false,
    }
}

pub(crate) fn account() -> Ask {
    Ask {
        title: lang::t("Mostrar mi cuenta", "Show my account").to_string(),
        optional: true,
        body: Consent::notice_account().to_string(),
        accept: lang::t("Permitir", "Allow"),
        decline: lang::t("Ahora no", "Not now"),
        danger: false,
    }
}

pub(crate) fn plan(paths: &Paths) -> Ask {
    Ask {
        title: lang::t("Límites reales del plan", "Real plan limits").to_string(),
        optional: true,
        body: Consent::notice_plan(paths),
        accept: lang::t("Permitir", "Allow"),
        decline: lang::t("Ahora no", "Not now"),
        danger: false,
    }
}

pub(crate) fn gemini(paths: &Paths) -> Ask {
    Ask {
        title: lang::t("Límites y tokens de Gemini", "Gemini limits and tokens").to_string(),
        optional: true,
        body: Consent::notice_gemini(paths),
        accept: lang::t("Permitir", "Allow"),
        decline: lang::t("Ahora no", "Not now"),
        danger: false,
    }
}

pub(crate) fn names() -> Ask {
    Ask {
        title: lang::t("Nombres de proyecto y modelo", "Project and model names").to_string(),
        optional: true,
        body: Consent::notice_names().to_string(),
        accept: lang::t("Permitir", "Allow"),
        decline: lang::t("Ahora no", "Not now"),
        danger: false,
    }
}

pub(crate) fn revoke() -> Ask {
    Ask {
        title: lang::t("Revocar todos los permisos", "Revoke all permissions").to_string(),
        optional: false,
        body: lang::t(
            "El widget se cerrará y, al abrirlo de nuevo, te volverá a preguntar.",
            "The widget will quit and ask again next time you open it.",
        )
        .to_string(),
        accept: lang::t("Revocar", "Revoke"),
        decline: lang::t("Cancelar", "Cancel"),
        danger: true,
    }
}

pub(crate) fn unpin() -> Ask {
    Ask {
        title: lang::t("El widget está fijado", "The widget is pinned").to_string(),
        optional: false,
        body: lang::t(
            "Está encima de otras ventanas. Para ocultarlo hay que quitar el fijado.",
            "It stays on top of other windows. To hide it, it has to be unpinned.",
        )
        .to_string(),
        accept: lang::t("Quitar y ocultar", "Unpin and hide"),
        decline: lang::t("Cancelar", "Cancel"),
        danger: false,
    }
}

pub(crate) fn ai_notice(paths: &Paths, host: Host) -> Ask {
    let title = match host {
        Host::Claude => lang::t("Avisar a Claude Code", "Tell Claude Code"),
        Host::Antigravity => lang::t("Avisar a Antigravity", "Tell Antigravity"),
    };
    let file = ai_notice::config_file(paths, host);
    Ask {
        title: title.to_string(),
        optional: true,
        body: tr!(
            "Modifica {} (guarda antes una copia al lado).\nAl empezar una conversación, le pasa los porcentajes y fechas de renovación de tus límites de Claude y Gemini — ningún correo ni conversación. Esos porcentajes llegan a su servicio como parte de la conversación. Al apagarlo aquí o desinstalar el programa, se quita.",
            "Edits {} (saves a backup copy next to it first).\nAt the start of a conversation, it passes the percentages and reset times of your Claude and Gemini limits — no email or conversation content. Those percentages reach its service as part of the conversation. Turning it off here or uninstalling removes it.",
            file.display()
        ),
        accept: lang::t("Permitir", "Allow"),
        decline: lang::t("Ahora no", "Not now"),
        danger: false,
    }
}

pub(crate) fn ai_handoff() -> Ask {
    Ask {
        title: lang::t("Pasar el trabajo sin preguntar", "Hand off work without asking")
            .to_string(),
        optional: true,
        body: lang::t(
            "Cuando a Claude o a Gemini le sobre cupo, la IA que estés usando le mandará las tareas grandes con su programa de consola (claude o agy), sin preguntarte cada vez. Te avisará en una línea antes de hacerlo. Tu IA puede pedirte permiso para ejecutar ese programa.\nEl código de esa tarea llega a Anthropic o a Google, y la IA que lo recibe podrá cambiar archivos y ejecutar comandos en ese proyecto. Si el código es de trabajo o de un cliente, te preguntará antes. Vale en todos tus proyectos, desde la próxima conversación.",
            "When Claude or Gemini has spare quota, the AI you are using will send big tasks to it with its CLI (claude or agy), without asking each time. It will tell you in one line before doing so. Your AI may ask permission to run that program.\nThat task's code goes to Anthropic or Google, and the receiving AI can edit files and run commands in that project. If the code is for work or a client, it will ask first. Applies across all your projects, starting with the next conversation.",
        )
        .to_string(),
        accept: lang::t("Permitir", "Allow"),
        decline: lang::t("Ahora no", "Not now"),
        danger: false,
    }
}

pub(crate) fn ai_other(file: &std::path::Path) -> Ask {
    Ask {
        title: lang::t("Avisar a otra IA o editor", "Tell another AI or editor").to_string(),
        optional: true,
        body: tr!(
            "Crea {} con los porcentajes y fechas de renovación de tus límites de Claude y Gemini — ningún correo ni conversación.\nAl permitirlo se copia al portapapeles una instrucción breve para pegarla en las reglas de tu IA o editor (por ejemplo AGENTS.md o User Rules de Cursor). Para copiarla otra vez, apaga y vuelve a encender esta opción. Al apagarlo o revocar permisos, el archivo se borra.",
            "Creates {} with the percentages and reset times of your Claude and Gemini limits — no email or conversation content.\nAllowing copies a short instruction to the clipboard to paste into your AI or editor rules (for example AGENTS.md or Cursor User Rules). To copy it again, turn this option off and back on. Turning it off or revoking permissions deletes the file.",
            file.display()
        ),
        accept: lang::t("Permitir", "Allow"),
        decline: lang::t("Ahora no", "Not now"),
        danger: false,
    }
}

pub(crate) fn ai_copy_failed() -> Ask {
    Ask {
        title: lang::t(
            "No se pudo copiar la instrucción",
            "Could not copy the instruction",
        )
        .to_string(),
        optional: false,
        body: lang::t(
            "No se pudo copiar la instrucción. Apaga y enciende esta opción para intentarlo otra vez.",
            "Could not copy the instruction. Turn this option off and back on to try again.",
        )
        .to_string(),
        accept: lang::t("Cerrar", "Close"),
        decline: "",
        danger: false,
    }
}

pub(crate) fn ai_notice_failed(file: &std::path::Path, err: &std::io::Error) -> Ask {
    let detail = match err.kind() {
        std::io::ErrorKind::NotFound => lang::t(
            "No se encontró esa IA en este PC.",
            "That AI was not found on this PC.",
        )
        .to_string(),
        std::io::ErrorKind::InvalidData => lang::t(
            "El archivo no es JSON válido o tiene un formato inesperado.",
            "The file is not valid JSON or has an unexpected format.",
        )
        .to_string(),
        std::io::ErrorKind::InvalidInput => lang::t(
            "Instala AI Quota Bar para usar esta opción: esta copia tiene otro nombre.",
            "Install AI Quota Bar to use this option: this copy has a different name.",
        )
        .to_string(),
        _ => err.to_string(),
    };
    Ask {
        title: lang::t("No se pudo cambiar el ajuste", "Could not change setting").to_string(),
        optional: false,
        body: tr!(
            "No se pudo cambiar {}. No se modificó nada.\n{}",
            "Could not update {}. Nothing was changed.\n{}",
            file.display(),
            detail
        ),
        accept: lang::t("Cerrar", "Close"),
        decline: "",
        danger: false,
    }
}

pub(crate) fn update_failed(err: crate::version::UpdateError) -> Ask {
    let body = match err {
        crate::version::UpdateError::Download => lang::t(
            "No se pudo descargar la versión nueva. No se instaló nada.",
            "The new version could not be downloaded. Nothing was installed.",
        ),
        crate::version::UpdateError::Damaged => lang::t(
            "La descarga llegó dañada. No se instaló nada.",
            "The download is damaged. Nothing was installed.",
        ),
        crate::version::UpdateError::Installer => lang::t(
            "No se pudo abrir el instalador. No se instaló nada.",
            "The installer could not be opened. Nothing was installed.",
        ),
    };
    Ask {
        title: lang::t("No se pudo actualizar", "Could not update").to_string(),
        optional: false,
        body: body.to_string(),
        accept: lang::t("Abrir la página", "Open the page"),
        decline: lang::t("Cerrar", "Close"),
        danger: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::Lang;
    use crate::settings_ui::fit_ellipsis;
    use std::path::PathBuf;

    fn sample_paths() -> Paths {
        let home = PathBuf::from(r"C:\Users\Ana");
        let appdata = home.join("AppData").join("Roaming");
        let gemini_root = home.join(".gemini");
        Paths {
            conf: appdata.join("ai-quota-bar"),
            legacy_csharp_conf: appdata.join("claude-tokens-widget-csharp"),
            legacy_main_conf: appdata.join("claude-tokens-widget"),
            claude_dir: home.join(".claude"),
            claude_json: home.join(".claude.json"),
            gemini_dirs: vec![
                gemini_root.join("antigravity-cli").join("conversations"),
                gemini_root.join("antigravity").join("conversations"),
            ],
            gemini_root,
        }
    }

    fn all_asks(paths: &Paths) -> Vec<(&'static str, Ask)> {
        vec![
            ("uso", usage(paths)),
            ("cuenta", account()),
            ("plan", plan(paths)),
            ("gemini", gemini(paths)),
            ("nombres", names()),
            ("ia_claude", ai_notice(paths, Host::Claude)),
            ("ia_antigravity", ai_notice(paths, Host::Antigravity)),
            ("ia_otra", ai_other(&ai_notice::shared_file(paths))),
            ("ia_copiar_error", ai_copy_failed()),
            ("ia_delegar", ai_handoff()),
            (
                "ia_error",
                ai_notice_failed(
                    &ai_notice::config_file(paths, Host::Claude),
                    &std::io::Error::new(std::io::ErrorKind::InvalidData, "bad json"),
                ),
            ),
            (
                "ia_error_nombre",
                ai_notice_failed(
                    &ai_notice::config_file(paths, Host::Claude),
                    &std::io::Error::new(std::io::ErrorKind::InvalidInput, "bad name"),
                ),
            ),
            ("revocar", revoke()),
            ("fijado", unpin()),
            (
                "act_descarga",
                update_failed(crate::version::UpdateError::Download),
            ),
            (
                "act_danada",
                update_failed(crate::version::UpdateError::Damaged),
            ),
            (
                "act_instalador",
                update_failed(crate::version::UpdateError::Installer),
            ),
        ]
    }

    fn assert_layout_ok(tag: &str, ask: &Ask, k: f32) {
        let fonts = Fonts::new(k, "Segoe UI");
        let mut scratch = Bitmap::new(1, 1);
        let c = scratch.canvas();
        let l = layout(&c, &fonts, k, ask);
        let content_x = px(28.0, k);
        let content_right = l.width - px(28.0, k);

        assert!(
            l.body_rect.bottom() <= l.footer_rect.y + 0.5,
            "{tag} (k={k}): cuerpo ({}) pisa el pie ({})",
            l.body_rect.bottom(),
            l.footer_rect.y
        );
        for (name, r, lbl, primary) in [
            ("accept", l.accept_rect, ask.accept, true),
            ("decline", l.decline_rect, ask.decline, false),
        ] {
            if !primary && ask.decline.is_empty() {
                continue;
            }
            assert!(
                r.x >= content_x - 0.5 && r.right() <= content_right + 0.5,
                "{tag} (k={k}): botón {name} fuera del ancho ({:?})",
                r
            );
            assert!(
                r.y >= l.footer_rect.y - 0.5 && r.bottom() <= l.footer_rect.bottom() + 0.5,
                "{tag} (k={k}): botón {name} fuera del pie ({:?})",
                r
            );
            let font = if primary {
                &fonts.row_title
            } else {
                &fonts.body
            };
            let max_tw = (r.w - px(16.0, k)).max(px(12.0, k));
            assert_eq!(
                fit_ellipsis(&c, lbl, font, max_tw),
                lbl,
                "{tag} (k={k}): texto de botón {name} recortado: {:?}",
                lbl
            );
        }
        if !ask.decline.is_empty() {
            assert!(
                l.decline_rect.right() <= l.accept_rect.x + 0.5,
                "{tag} (k={k}): botones solapados: {:?} y {:?}",
                l.decline_rect,
                l.accept_rect
            );
        }
        if let Some(opt_r) = l.optional_rect {
            assert!(
                l.title_rect.right() <= opt_r.x + 0.5,
                "{tag} (k={k}): título ({:?}) tapa «Opcional» ({:?})",
                l.title_rect,
                opt_r
            );
            assert!(
                opt_r.right() <= content_right + 0.5,
                "{tag} (k={k}): «Opcional» fuera del margen ({:?})",
                opt_r
            );
        }
        let title_h = c
            .measure_wrapped(&ask.title, &fonts.title, l.title_rect.w)
            .1;
        assert!(
            title_h <= l.title_rect.h + 0.5,
            "{tag} (k={k}): título recortado"
        );
    }

    #[test]
    fn layout_fits() {
        let _token = gfx::Token::start().expect("GDI+ debe iniciar");
        let paths = sample_paths();
        for k in [1.0f32, 1.5f32] {
            for (name, ask) in all_asks(&paths) {
                assert_layout_ok(name, &ask, k);
            }
        }
    }

    #[test]
    fn key_focus_and_repeat_rules() {
        assert_eq!(initial_focus(false), Btn::Accept);
        assert_eq!(initial_focus(true), Btn::Decline);

        // Aviso normal: empieza en Aceptar sin anillo de foco.
        let mut focus = initial_focus(false);
        let mut ring = false;
        assert_eq!(
            handle_key(b'A' as u16, false, false, &mut focus, &mut ring),
            KeyEffect::None
        );
        assert_eq!((focus, ring), (Btn::Accept, false));

        // Autorrepetición en Intro/Espacio/Esc se ignora.
        for vk in [VK_RETURN, VK_SPACE, VK_ESCAPE] {
            assert_eq!(
                handle_key(vk, true, false, &mut focus, &mut ring),
                KeyEffect::None
            );
        }
        assert_eq!((focus, ring), (Btn::Accept, false));

        // Tab y flechas alternan el foco y muestran el anillo.
        assert_eq!(
            handle_key(VK_TAB, false, false, &mut focus, &mut ring),
            KeyEffect::Redraw
        );
        assert_eq!((focus, ring), (Btn::Decline, true));
        assert_eq!(
            handle_key(VK_RIGHT, false, false, &mut focus, &mut ring),
            KeyEffect::Redraw
        );
        assert_eq!((focus, ring), (Btn::Accept, true));
        assert_eq!(
            handle_key(VK_LEFT, false, false, &mut focus, &mut ring),
            KeyEffect::Redraw
        );
        assert_eq!((focus, ring), (Btn::Decline, true));

        // Intro/Espacio activan el botón con foco; Esc siempre rechaza.
        assert_eq!(
            handle_key(VK_RETURN, false, false, &mut focus, &mut ring),
            KeyEffect::Finish(false)
        );
        assert_eq!(
            handle_key(VK_SPACE, false, false, &mut focus, &mut ring),
            KeyEffect::Finish(false)
        );
        assert_eq!(
            handle_key(VK_TAB, false, false, &mut focus, &mut ring),
            KeyEffect::Redraw
        );
        assert_eq!(
            handle_key(VK_RETURN, false, false, &mut focus, &mut ring),
            KeyEffect::Finish(true)
        );
        assert_eq!(
            handle_key(VK_SPACE, false, false, &mut focus, &mut ring),
            KeyEffect::Finish(true)
        );
        assert_eq!(
            handle_key(VK_ESCAPE, false, false, &mut focus, &mut ring),
            KeyEffect::Finish(false)
        );

        // Aviso peligroso empieza en Rechazar.
        let mut danger_focus = initial_focus(true);
        let mut danger_ring = false;
        assert_eq!(
            handle_key(VK_RETURN, false, false, &mut danger_focus, &mut danger_ring),
            KeyEffect::Finish(false)
        );
    }

    #[test]
    fn clamp_keeps_window_on_screen() {
        let wa = RECT {
            left: 0,
            top: 40,
            right: 1280,
            bottom: 720,
        };
        assert_eq!(clamp_to_work_area(400, 200, 480, 220, wa), (400, 200));
        assert_eq!(clamp_to_work_area(-50, 10, 480, 220, wa), (0, 40));
        assert_eq!(clamp_to_work_area(1000, 600, 480, 220, wa), (800, 500));
        // Si el aviso supera el alto disponible, queda pegado al borde superior sin salir arriba.
        assert_eq!(clamp_to_work_area(400, -100, 480, 900, wa), (400, 40));
    }

    #[test]
    #[ignore]
    fn capture_dialogs_to_png() {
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
        let dark = mode != "claro";
        let tag = active.code();
        lang::set(active);

        let paths = sample_paths();
        let asks = all_asks(&paths);
        for k in [1.0f32, 1.5f32] {
            for (name, ask) in &asks {
                assert_layout_ok(&format!("{tag}/{name}"), ask, k);
            }
        }

        let out_dir = PathBuf::from("target/setup-captures").join(format!("{}-{}", tag, mode));
        for (name, ask) in &asks {
            let bmp = render(ask, dark, 1.0);
            assert_eq!(bmp.width(), 480);
            assert!(bmp.height() > 100);
            bmp.save_png(&out_dir.join(format!("aviso_{}.png", name)))
                .expect("guardar PNG");
        }
    }

    #[test]
    #[ignore]
    fn owner_is_restored_after_dialog() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::{Arc, Mutex};
        use std::thread;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            FindWindowW, KillTimer, PostMessageW, SendMessageW, SetTimer, WS_VISIBLE,
        };

        struct OwnedHwnd(HWND);
        impl Drop for OwnedHwnd {
            fn drop(&mut self) {
                if !self.0.is_null() && unsafe { IsWindow(self.0) } != 0 {
                    unsafe {
                        DestroyWindow(self.0);
                    }
                }
            }
        }

        struct HelperGuard {
            stop: Arc<AtomicBool>,
            handle: Option<thread::JoinHandle<()>>,
        }
        impl Drop for HelperGuard {
            fn drop(&mut self) {
                self.stop.store(true, Ordering::Release);
                if let Some(h) = self.handle.take() {
                    let _ = h.join();
                }
            }
        }

        fn wait_dialog(stop: &AtomicBool, timeout: Duration) -> Option<HWND> {
            let cls_w = wide_str(OsStr::new(CLASS_NAME));
            let deadline = Instant::now() + timeout;
            while !stop.load(Ordering::Acquire) && Instant::now() < deadline {
                let h = unsafe { FindWindowW(cls_w.as_ptr(), ptr::null()) };
                if !h.is_null() && unsafe { IsWindowVisible(h) } != 0 {
                    return Some(h);
                }
                thread::sleep(Duration::from_millis(10));
            }
            None
        }

        let _token = gfx::Token::start().expect("GDI+ debe iniciar");
        let pal = crate::setup_ui::palette(true);
        let hinst = unsafe { GetModuleHandleW(ptr::null()) };
        let static_w = wide_str(OsStr::new("STATIC"));
        let owner_raw = unsafe {
            CreateWindowExW(
                0,
                static_w.as_ptr(),
                ptr::null(),
                WS_POPUP | WS_VISIBLE,
                20,
                20,
                120,
                80,
                ptr::null_mut(),
                ptr::null_mut(),
                hinst,
                ptr::null(),
            )
        };
        assert!(!owner_raw.is_null(), "debe crear la ventana dueña");
        let owner = OwnedHwnd(owner_raw);
        let owner_id = owner.0 as isize;
        let cls_w = wide_str(OsStr::new(CLASS_NAME));

        // Caso 1: unpin() con Intro publicado -> true, dueña deshabilitada durante y rehabilitada después.
        {
            let stop = Arc::new(AtomicBool::new(false));
            let disabled = Arc::new(AtomicBool::new(false));
            let s2 = Arc::clone(&stop);
            let d2 = Arc::clone(&disabled);
            let _helper = HelperGuard {
                stop,
                handle: Some(thread::spawn(move || {
                    if let Some(dlg) = wait_dialog(&s2, Duration::from_secs(3)) {
                        let off = unsafe { IsWindowEnabled(owner_id as HWND) } == 0;
                        d2.store(off, Ordering::Release);
                        unsafe {
                            PostMessageW(dlg, WM_KEYDOWN, VK_RETURN as usize, 1);
                        }
                    }
                })),
            };
            let ok = ask(owner.0, &unpin(), pal);
            drop(_helper);
            assert!(
                disabled.load(Ordering::Acquire),
                "caso 1: dueña no estaba deshabilitada"
            );
            assert!(ok, "caso 1: unpin con Intro debe devolver true");
            assert_ne!(
                unsafe { IsWindowEnabled(owner.0) },
                0,
                "caso 1: dueña sigue deshabilitada"
            );
            assert!(unsafe { FindWindowW(cls_w.as_ptr(), ptr::null()) }.is_null());
        }

        // Caso 2: revoke() con Intro publicado -> foco inicial en Rechazar, devuelve false.
        {
            let stop = Arc::new(AtomicBool::new(false));
            let disabled = Arc::new(AtomicBool::new(false));
            let s2 = Arc::clone(&stop);
            let d2 = Arc::clone(&disabled);
            let _helper = HelperGuard {
                stop,
                handle: Some(thread::spawn(move || {
                    if let Some(dlg) = wait_dialog(&s2, Duration::from_secs(3)) {
                        let off = unsafe { IsWindowEnabled(owner_id as HWND) } == 0;
                        d2.store(off, Ordering::Release);
                        unsafe {
                            PostMessageW(dlg, WM_KEYDOWN, VK_RETURN as usize, 1);
                        }
                    }
                })),
            };
            let ok = ask(owner.0, &revoke(), pal);
            drop(_helper);
            assert!(
                disabled.load(Ordering::Acquire),
                "caso 2: dueña no estaba deshabilitada"
            );
            assert!(!ok, "caso 2: revoke con Intro debe devolver false");
            assert_ne!(
                unsafe { IsWindowEnabled(owner.0) },
                0,
                "caso 2: dueña sigue deshabilitada"
            );
            assert!(unsafe { FindWindowW(cls_w.as_ptr(), ptr::null()) }.is_null());
        }

        // Caso 3: WM_CLOSE enviado con SendMessageW -> ask debe salir con false en < 1 s.
        {
            let stop = Arc::new(AtomicBool::new(false));
            let sent_at = Arc::new(Mutex::new(None::<Instant>));
            let s2 = Arc::clone(&stop);
            let t2 = Arc::clone(&sent_at);
            let _helper = HelperGuard {
                stop,
                handle: Some(thread::spawn(move || {
                    if let Some(dlg) = wait_dialog(&s2, Duration::from_secs(3)) {
                        *t2.lock().unwrap() = Some(Instant::now());
                        unsafe {
                            SendMessageW(dlg, WM_CLOSE, 0, 0);
                        }
                    }
                })),
            };
            let ok = ask(owner.0, &unpin(), pal);
            let returned_at = Instant::now();
            drop(_helper);
            let started = sent_at
                .lock()
                .unwrap()
                .expect("caso 3: el hilo auxiliar no encontró el aviso");
            assert!(!ok, "caso 3: WM_CLOSE debe devolver false");
            assert!(
                returned_at.saturating_duration_since(started) < Duration::from_secs(1),
                "caso 3: ask tardó más de 1 s tras SendMessageW(WM_CLOSE)"
            );
            assert_ne!(
                unsafe { IsWindowEnabled(owner.0) },
                0,
                "caso 3: dueña sigue deshabilitada"
            );
            assert!(unsafe { FindWindowW(cls_w.as_ptr(), ptr::null()) }.is_null());
        }

        // Caso 4: reentrada en el mismo hilo vía SetTimer -> segundo ask devuelve false sin abrir otra ventana.
        {
            const TIMER_REENTER: usize = 77;
            thread_local! {
                static REENTER_FIRED: Cell<bool> = const { Cell::new(false) };
                static REENTER_RES: Cell<bool> = const { Cell::new(true) };
                static REENTER_SAME: Cell<bool> = const { Cell::new(false) };
            }
            REENTER_FIRED.with(|c| c.set(false));
            REENTER_RES.with(|c| c.set(true));
            REENTER_SAME.with(|c| c.set(false));

            unsafe extern "system" fn on_timer(hwnd: HWND, _msg: u32, id: usize, _t: u32) {
                KillTimer(hwnd, id);
                let cls_w = wide_str(OsStr::new(CLASS_NAME));
                let first = FindWindowW(cls_w.as_ptr(), ptr::null());
                let nested = ask(hwnd, &account(), crate::setup_ui::palette(true));
                let after = FindWindowW(cls_w.as_ptr(), ptr::null());
                REENTER_FIRED.with(|c| c.set(true));
                REENTER_RES.with(|c| c.set(nested));
                REENTER_SAME.with(|c| c.set(!first.is_null() && first == after));
                if !first.is_null() {
                    PostMessageW(first, WM_CLOSE, 0, 0);
                }
            }

            // Respaldo por si el timer no cerrara el aviso, para no colgar la prueba.
            let stop = Arc::new(AtomicBool::new(false));
            let s2 = Arc::clone(&stop);
            let _fallback = HelperGuard {
                stop,
                handle: Some(thread::spawn(move || {
                    let deadline = Instant::now() + Duration::from_secs(2);
                    while !s2.load(Ordering::Acquire) && Instant::now() < deadline {
                        thread::sleep(Duration::from_millis(20));
                    }
                    if !s2.load(Ordering::Acquire) {
                        if let Some(dlg) = wait_dialog(&s2, Duration::from_millis(200)) {
                            unsafe {
                                PostMessageW(dlg, WM_CLOSE, 0, 0);
                            }
                        }
                    }
                })),
            };

            unsafe {
                SetTimer(owner.0, TIMER_REENTER, 40, Some(on_timer));
            }
            let ok = ask(owner.0, &unpin(), pal);
            unsafe {
                KillTimer(owner.0, TIMER_REENTER);
            }
            drop(_fallback);

            assert!(
                REENTER_FIRED.with(Cell::get),
                "caso 4: no se disparó la reentrada"
            );
            assert!(
                !REENTER_RES.with(Cell::get),
                "caso 4: reentrada debe devolver false"
            );
            assert!(
                REENTER_SAME.with(Cell::get),
                "caso 4: no debe abrir una segunda ventana"
            );
            assert!(
                !ok,
                "caso 4: el primer aviso cerrado con WM_CLOSE debe devolver false"
            );
            assert_ne!(
                unsafe { IsWindowEnabled(owner.0) },
                0,
                "caso 4: dueña sigue deshabilitada"
            );
            assert!(unsafe { FindWindowW(cls_w.as_ptr(), ptr::null()) }.is_null());
        }
    }
}
