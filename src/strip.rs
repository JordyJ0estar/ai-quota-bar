// Tira en la barra de tareas (puerto de TaskbarStrip en Barra.cs).
// Ventana popup con transparencia por píxel, dueña Shell_TrayWnd, sin robar foco.
use std::cell::RefCell;
use std::ffi::OsStr;
use std::ptr;
use std::sync::OnceLock;
use std::time::Instant;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    GetDC, GetMonitorInfoW, MonitorFromRect, ReleaseDC, AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION,
    MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows_sys::Win32::Graphics::GdiPlus::{
    GdipCreateFontFamilyFromName, GdipDeleteFontFamily, GpFontFamily,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows_sys::Win32::UI::Shell::{
    SHQueryUserNotificationState, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, FindWindowExW, FindWindowW, GetClassNameW,
    GetCursorPos, GetForegroundWindow, GetWindowRect, IsWindowVisible, KillTimer, LoadCursorW,
    RegisterClassExW, RegisterWindowMessageW, SetTimer, SetWindowPos, SetWindowTextW, ShowWindow,
    UpdateLayeredWindow, HWND_TOPMOST, IDC_ARROW, MA_NOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE, ULW_ALPHA, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_LBUTTONUP,
    WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_RBUTTONUP, WM_SETTINGCHANGE, WM_TIMER, WNDCLASSEXW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::anim::{self, Anims, FAST_MS, FRAME_MS};
use crate::app;
use crate::gfx::{self, Align, Bitmap, Canvas, Color, Font, Logo, Rect, Weight};
use crate::lang;
use crate::model::{Level, Strip, StripCell, View};
use crate::util::{self, wide_str};

const STRIP_CLASS: &str = "AIQuotaBarStrip";
const FAIL_TICKS_BEFORE_TRAY: u32 = 12; // 3 s sin ubicarse: vuelve el ícono de la bandeja
const TIMER_ANIM: usize = 1;

struct StripState {
    host: HWND,
    hwnd: HWND,
    taskbar: HWND,
    taskbar_created: u32,
    class_registered: bool,
    enabled: bool,
    shown: bool,
    hovered: bool,
    dark: bool,
    column: bool,
    dirty: bool,
    available: bool,
    fail_ticks: u32,
    scale: f32,
    bounds: RECT,
    bar_rect: RECT,
    measured: Option<(i32, i32)>,
    view: Option<View>,
    anims: Anims<()>,
    anim_timer: bool,
}

impl StripState {
    fn new() -> Self {
        Self {
            host: ptr::null_mut(),
            hwnd: ptr::null_mut(),
            taskbar: ptr::null_mut(),
            taskbar_created: 0,
            class_registered: false,
            enabled: false,
            shown: false,
            hovered: false,
            dark: true,
            column: false,
            dirty: true,
            available: true,
            fail_ticks: 0,
            scale: 1.0,
            bounds: RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            },
            bar_rect: RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            },
            measured: None,
            view: None,
            anims: Anims::new(),
            anim_timer: false,
        }
    }
}

thread_local! {
    static STRIP: RefCell<StripState> = RefCell::new(StripState::new());
}

pub fn init(host: HWND) {
    let dark = util::read_dark_theme("SystemUsesLightTheme", true);
    let msg = register_taskbar_created();
    let scale = app::scale(host);
    STRIP.with(|s| {
        let mut st = s.borrow_mut();
        st.host = host;
        st.dark = dark;
        st.taskbar_created = msg;
        st.scale = scale;
    });
}

pub fn enable() {
    let already = STRIP.with(|s| {
        let mut st = s.borrow_mut();
        if st.enabled {
            return true;
        }
        st.enabled = true;
        st.fail_ticks = 0;
        st.dirty = true;
        st.measured = None;
        false
    });
    if !already {
        tick();
    }
}

pub fn disable() {
    let (hwnd, changed_avail) = STRIP.with(|s| {
        let mut st = s.borrow_mut();
        st.enabled = false;
        let h = st.hwnd;
        st.hwnd = ptr::null_mut();
        st.taskbar = ptr::null_mut();
        st.shown = false;
        st.hovered = false;
        st.anim_timer = false;
        st.anims = Anims::new();
        let changed = !st.available;
        st.available = true;
        (h, changed)
    });
    if !hwnd.is_null() {
        unsafe {
            DestroyWindow(hwnd);
        }
    }
    if changed_avail {
        crate::widget::on_strip_availability_changed();
    }
}

pub fn set_view(view: View) {
    let (hwnd, need_render) = STRIP.with(|s| {
        let mut st = s.borrow_mut();
        st.view = Some(view);
        st.dirty = true;
        st.measured = None;
        let pos = if st.enabled && st.shown {
            Some((st.bounds.left, st.bounds.top))
        } else {
            None
        };
        (st.hwnd, pos)
    });
    if !hwnd.is_null() {
        let title_w = wide_str(OsStr::new(lang::t(
            "AI Quota Bar · barra",
            "AI Quota Bar · taskbar",
        )));
        unsafe {
            SetWindowTextW(hwnd, title_w.as_ptr());
        }
    }
    if let Some((x, y)) = need_render {
        render_at(x, y);
    }
}

/// Límites uno debajo del otro en vez de en una línea; el próximo `tick` redibuja y reubica.
pub fn set_column(on: bool) {
    STRIP.with(|s| {
        let mut st = s.borrow_mut();
        if st.column != on {
            st.column = on;
            st.dirty = true;
            st.measured = None;
        }
    });
}

pub fn on_taskbar_created() {
    STRIP.with(|s| {
        let mut st = s.borrow_mut();
        st.taskbar = ptr::null_mut();
        st.dirty = true;
        st.measured = None;
    });
}

pub fn is_shown() -> bool {
    STRIP.with(|s| s.borrow().shown)
}

/// Disponible: la barra y el área de notificación existen (aunque la tira esté oculta por pantalla completa).
pub fn is_available() -> bool {
    STRIP.with(|s| {
        let st = s.borrow();
        !st.enabled || st.available
    })
}

pub fn bounds() -> RECT {
    STRIP.with(|s| s.borrow().bounds)
}

pub fn taskbar_rect() -> RECT {
    STRIP.with(|s| s.borrow().bar_rect)
}

pub fn contains_cursor() -> bool {
    let (shown, r) = STRIP.with(|s| {
        let st = s.borrow();
        (st.shown, st.bounds)
    });
    if !shown {
        return false;
    }
    let mut pt = POINT { x: 0, y: 0 };
    if unsafe { GetCursorPos(&mut pt) } == 0 {
        return false;
    }
    pt.x >= r.left && pt.x < r.right && pt.y >= r.top && pt.y < r.bottom
}

/// Revisión periódica (250 ms): sigue a la barra, se oculta con pantalla completa/auto-hide y se recrea tras Explorer.
pub fn tick() {
    let (enabled, host) = STRIP.with(|s| {
        let st = s.borrow();
        (st.enabled, st.host)
    });
    if !enabled {
        return;
    }

    let cls_bar = wide_str(OsStr::new("Shell_TrayWnd"));
    let bar = unsafe { FindWindowW(cls_bar.as_ptr(), ptr::null()) };
    let br = if bar.is_null() {
        empty_rect()
    } else {
        window_rect(bar)
    };

    let mut tray = empty_rect();
    if !bar.is_null() {
        let cls_tray = wide_str(OsStr::new("TrayNotifyWnd"));
        let t = unsafe { FindWindowExW(bar, ptr::null_mut(), cls_tray.as_ptr(), ptr::null()) };
        if !t.is_null() && unsafe { IsWindowVisible(t) } != 0 {
            tray = window_rect(t);
        }
    }

    let vertical = rect_h(&br) > rect_w(&br);
    let tray_ok = !rect_empty(&tray)
        && rects_intersect(&br, &tray)
        && if vertical {
            tray.top > br.top
        } else {
            tray.left > br.left
        };

    if !tray_ok {
        hide();
        let became_unavailable = STRIP.with(|s| {
            let mut st = s.borrow_mut();
            st.fail_ticks = st.fail_ticks.saturating_add(1);
            if st.fail_ticks >= FAIL_TICKS_BEFORE_TRAY && st.available {
                st.available = false;
                true
            } else {
                false
            }
        });
        if became_unavailable {
            crate::widget::on_strip_availability_changed();
        }
        return;
    }

    let became_available = STRIP.with(|s| {
        let mut st = s.borrow_mut();
        st.fail_ticks = 0;
        if !st.available {
            st.available = true;
            true
        } else {
            false
        }
    });
    if became_available {
        crate::widget::on_strip_availability_changed();
    }

    let mon_scale = monitor_scale(&br);
    let need_recreate = STRIP.with(|s| {
        let mut st = s.borrow_mut();
        if (mon_scale - st.scale).abs() > 0.001 {
            st.scale = mon_scale;
            st.dirty = true;
            st.measured = None;
        }
        if !rect_eq(&br, &st.bar_rect) {
            st.bar_rect = br;
            st.dirty = true;
            st.measured = None;
        }
        st.hwnd.is_null() || bar != st.taskbar
    });
    if need_recreate {
        recreate(bar);
    }

    if unsafe { IsWindowVisible(bar) } == 0 || slid_away(&br) || fullscreen(&br, host) {
        hide();
        return;
    }

    let (w, h, scale, dirty, shown, cur_bounds, hwnd) = STRIP.with(|s| {
        let mut st = s.borrow_mut();
        let (w, h) = measure_cached(&mut st, vertical);
        (w, h, st.scale, st.dirty, st.shown, st.bounds, st.hwnd)
    });
    if hwnd.is_null() {
        return;
    }

    let gap = (4.0 * scale).round() as i32;
    let (at_x, at_y) = if vertical {
        (br.left + (rect_w(&br) - w) / 2, tray.top - h - gap)
    } else {
        (tray.left - w - gap, br.top + (rect_h(&br) - h) / 2)
    };

    let cur_w = rect_w(&cur_bounds);
    let cur_h = rect_h(&cur_bounds);
    if dirty || !shown || at_x != cur_bounds.left || at_y != cur_bounds.top || w != cur_w || h != cur_h
    {
        render_at(at_x, at_y);
        if !shown {
            unsafe {
                SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            }
            STRIP.with(|s| s.borrow_mut().shown = true);
        }
    }
}

fn hide() {
    let info = STRIP.with(|s| {
        let mut st = s.borrow_mut();
        if !st.shown {
            return None;
        }
        st.shown = false;
        st.hovered = false;
        let stop_anim = st.anim_timer;
        st.anim_timer = false;
        st.anims = Anims::new(); // sin restos de resalte al reaparecer
        Some((st.hwnd, stop_anim))
    });
    if let Some((hwnd, stop_anim)) = info {
        if !hwnd.is_null() {
            unsafe {
                if stop_anim {
                    KillTimer(hwnd, TIMER_ANIM);
                }
                ShowWindow(hwnd, SW_HIDE);
            }
        }
    }
}

fn ensure_class() {
    let needed = STRIP.with(|s| !s.borrow().class_registered);
    if !needed {
        return;
    }
    let hinst = unsafe { GetModuleHandleW(ptr::null()) };
    let cls_w = wide_str(OsStr::new(STRIP_CLASS));
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: 0,
        lpfnWndProc: Some(strip_wnd_proc),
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
    STRIP.with(|s| s.borrow_mut().class_registered = true);
}

fn recreate(bar: HWND) {
    ensure_class();
    let old = STRIP.with(|s| {
        let mut st = s.borrow_mut();
        let h = st.hwnd;
        st.hwnd = ptr::null_mut();
        st.shown = false;
        st.hovered = false;
        st.anim_timer = false;
        st.anims = Anims::new();
        h
    });
    if !old.is_null() {
        unsafe {
            DestroyWindow(old);
        }
    }

    let hinst = unsafe { GetModuleHandleW(ptr::null()) };
    let cls_w = wide_str(OsStr::new(STRIP_CLASS));
    let title_w = wide_str(OsStr::new(lang::t(
        "AI Quota Bar · barra",
        "AI Quota Bar · taskbar",
    )));
    // WS_POPUP con Shell_TrayWnd como dueña: siempre queda encima de la barra sin ser hija de otro proceso.
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            cls_w.as_ptr(),
            title_w.as_ptr(),
            WS_POPUP,
            0,
            0,
            1,
            1,
            bar,
            ptr::null_mut(),
            hinst,
            ptr::null(),
        )
    };
    STRIP.with(|s| {
        let mut st = s.borrow_mut();
        st.hwnd = hwnd;
        st.taskbar = bar;
        st.shown = false;
        st.dirty = true;
        st.measured = None;
    });
}

fn render_at(at_x: i32, at_y: i32) {
    let anim_enabled = anim::system_enabled();
    let snap = STRIP.with(|s| {
        let mut st = s.borrow_mut();
        if st.hwnd.is_null() {
            return None;
        }
        let vertical = rect_h(&st.bar_rect) > rect_w(&st.bar_rect);
        let (w, h) = measure_cached(&mut st, vertical);
        let hover_target = if st.hovered { 1.0 } else { 0.0 };
        st.anims.begin(Instant::now(), anim_enabled);
        let hover = st.anims.value((), hover_target, FAST_MS);
        let moving = st.anims.end();
        let timer_op = if moving && !st.anim_timer {
            st.anim_timer = true;
            Some(true)
        } else if !moving && st.anim_timer {
            st.anim_timer = false;
            Some(false)
        } else {
            None
        };
        Some((
            st.hwnd,
            w,
            h,
            vertical,
            st.dark,
            st.column,
            hover,
            st.scale,
            st.bar_rect,
            st.view.clone(),
            timer_op,
        ))
    });
    let Some((hwnd, w, h, vertical, dark, column, hover, scale, bar_rect, view, timer_op)) = snap else {
        return;
    };

    let bar_h = if rect_empty(&bar_rect) {
        (48.0 * scale).round()
    } else if vertical {
        rect_w(&bar_rect) as f32
    } else {
        rect_h(&bar_rect) as f32
    };

    // Alfa 1: visualmente transparente pero recibe eventos de mouse en toda la tira.
    let bmp = render_strip_bitmap(
        view.as_ref(),
        w,
        h,
        bar_h,
        vertical,
        dark,
        column,
        hover,
        Color::argb(1, 0, 0, 0),
        scale,
    );

    let screen_dc = unsafe { GetDC(ptr::null_mut()) };
    if !screen_dc.is_null() {
        let pt = POINT { x: at_x, y: at_y };
        let sz = SIZE { cx: w, cy: h };
        let src = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        unsafe {
            UpdateLayeredWindow(
                hwnd,
                screen_dc,
                &pt,
                &sz,
                bmp.dc(),
                &src,
                0,
                &blend,
                ULW_ALPHA,
            );
            ReleaseDC(ptr::null_mut(), screen_dc);
        }
    }

    STRIP.with(|s| {
        let mut st = s.borrow_mut();
        st.bounds = RECT {
            left: at_x,
            top: at_y,
            right: at_x + w,
            bottom: at_y + h,
        };
        st.dirty = false;
    });

    match timer_op {
        Some(true) => unsafe {
            if SetTimer(hwnd, TIMER_ANIM, FRAME_MS, None) == 0 {
                STRIP.with(|s| s.borrow_mut().anim_timer = false);
            }
        },
        Some(false) => unsafe {
            KillTimer(hwnd, TIMER_ANIM);
        },
        None => {}
    }
}

/// Renderiza la tira horizontal fuera de pantalla sobre un fondo sólido (usado por --bench).
pub fn render_offscreen(view: &View, dark: bool, column: bool, bg: Color, scale: f32) -> Bitmap {
    let bar_h = (48.0 * scale).round();
    let (w, h) = {
        let mut scratch = Bitmap::new(1, 1);
        let c = scratch.canvas();
        layout_and_draw(None, &c, Some(view), bar_h, false, dark, column, 0.0, scale)
    };
    render_strip_bitmap(Some(view), w, h, bar_h, false, dark, column, 0.0, bg, scale)
}

#[allow(clippy::too_many_arguments)]
fn render_strip_bitmap(
    view: Option<&View>,
    w: i32,
    h: i32,
    bar_h: f32,
    vertical: bool,
    dark: bool,
    column: bool,
    hover: f32,
    bg: Color,
    scale: f32,
) -> Bitmap {
    let mut bmp = Bitmap::new(w, h);
    let mut scratch = Bitmap::new(1, 1);
    let mc = scratch.canvas();
    let mut c = bmp.canvas();
    c.clear(bg);
    layout_and_draw(
        Some(&mut c),
        &mc,
        view,
        bar_h,
        vertical,
        dark,
        column,
        hover,
        scale,
    );
    drop(c);
    bmp
}

fn measure_cached(st: &mut StripState, vertical: bool) -> (i32, i32) {
    if !st.dirty {
        if let Some(sz) = st.measured {
            return sz;
        }
    }
    let bar_h = if rect_empty(&st.bar_rect) {
        (48.0 * st.scale).round()
    } else if vertical {
        rect_w(&st.bar_rect) as f32
    } else {
        rect_h(&st.bar_rect) as f32
    };
    let mut scratch = Bitmap::new(1, 1);
    let mc = scratch.canvas();
    let sz = layout_and_draw(
        None,
        &mc,
        st.view.as_ref(),
        bar_h,
        vertical,
        st.dark,
        st.column,
        0.0,
        st.scale,
    );
    st.measured = Some(sz);
    sz
}

fn strip_font_family() -> &'static str {
    let cur = lang::current();
    if matches!(cur, lang::Lang::Zh | lang::Lang::Ja | lang::Lang::Hi) {
        return gfx::ui_font_family(cur);
    }
    static FAMILY: OnceLock<&'static str> = OnceLock::new();
    FAMILY.get_or_init(|| {
        let name = wide_str(OsStr::new("Segoe UI Variable Text"));
        let mut ff: *mut GpFontFamily = ptr::null_mut();
        let st = unsafe { GdipCreateFontFamilyFromName(name.as_ptr(), ptr::null_mut(), &mut ff) };
        if st == 0 && !ff.is_null() {
            unsafe {
                GdipDeleteFontFamily(ff);
            }
            "Segoe UI Variable Text"
        } else {
            "Segoe UI"
        }
    })
}

fn strip_level_color(level: Level, dark: bool, fg: Color) -> Color {
    match level {
        Level::Ok => {
            if dark {
                Color::rgb(0x6C, 0xCB, 0x5F)
            } else {
                Color::rgb(0x0F, 0x7B, 0x0F)
            }
        }
        Level::Warn => {
            if dark {
                Color::rgb(0xFC, 0xE1, 0x00)
            } else {
                Color::rgb(0x9D, 0x5D, 0x00)
            }
        }
        Level::Bad => {
            if dark {
                Color::rgb(0xFF, 0x99, 0xA4)
            } else {
                Color::rgb(0xC4, 0x2B, 0x1C)
            }
        }
        Level::None => fg,
    }
}

#[allow(clippy::too_many_arguments)]
fn layout_and_draw(
    mut target: Option<&mut Canvas<'_>>,
    mc: &Canvas<'_>,
    view: Option<&View>,
    bar_h: f32,
    vertical: bool,
    dark: bool,
    column: bool,
    hover: f32,
    scale: f32,
) -> (i32, i32) {
    let fam = strip_font_family();
    let f = Font::new(fam, 12.0 * scale, Weight::Regular);
    let fb = Font::new(fam, 12.0 * scale, Weight::Bold);

    let pad = (8.0 * scale).round();
    // Solo estas escrituras necesitan más alto; el resto conserva los 16 px de siempre.
    let mut row_h = (16.0 * scale).round();
    if matches!(lang::current(), lang::Lang::Zh | lang::Lang::Ja | lang::Lang::Hi) {
        row_h = row_h.max(mc.measure(gfx::line_sample(lang::current()), &f).1);
    }
    let fg = if dark {
        Color::WHITE
    } else {
        Color::rgb(0x1C, 0x1C, 0x1C)
    };
    let dim = if dark {
        Color::argb(0xC0, 255, 255, 255)
    } else {
        Color::argb(0xB0, 0, 0, 0)
    };
    let hover_bg = if dark {
        Color::argb(0x1C, 255, 255, 255)
    } else {
        Color::argb(0x14, 0, 0, 0)
    };
    let hover_a = (hover_bg.a() as f32 * hover.clamp(0.0, 1.0)).round() as u8;
    let hover_fill = hover_bg.with_alpha(hover_a);

    let rows: &[Strip] = match view {
        Some(v) if !v.strip.is_empty() => &v.strip[..v.strip.len().min(2)],
        _ => &[],
    };

    if vertical {
        // Barra vertical: columna con el nombre de cada proveedor y su valor de 5 h.
        let gap_v = (4.0 * scale).round();
        let entries: Vec<(&str, &str, Level)> = if rows.is_empty() {
            vec![("Claude", "…", Level::None)]
        } else {
            rows.iter()
                .map(|r| {
                    let cell = r
                        .cells
                        .iter()
                        .find(|c| c.label == "5h")
                        .or_else(|| r.cells.first());
                    match cell {
                        Some(c) => (r.name.as_str(), c.text.as_str(), c.level),
                        None => (r.name.as_str(), "–", Level::None),
                    }
                })
                .collect()
        };

        let mut max_w = 0.0f32;
        for (name, val, _) in &entries {
            max_w = max_w.max(mc.measure(name, &f).0).max(mc.measure(val, &fb).0);
        }
        let w = (bar_h - (4.0 * scale).round())
            .min(max_w + (8.0 * scale).round())
            .max((24.0 * scale).round());
        let h = pad
            + entries.len() as f32 * (2.0 * row_h)
            + (entries.len().saturating_sub(1) as f32) * gap_v
            + pad;

        if let Some(c) = target.as_deref_mut() {
            if hover > 0.0 && hover_a > 0 {
                let inset = (4.0 * scale).round();
                c.fill_round(
                    Rect::new(0.0, inset, w, (h - 2.0 * inset).max(1.0)),
                    (4.0 * scale).round(),
                    hover_fill,
                    None,
                );
            }
            let mut y = pad;
            for (name, val, lvl) in &entries {
                c.text(
                    name,
                    &f,
                    dim,
                    Rect::new(0.0, y, w, row_h),
                    Align::Center,
                    Align::Center,
                );
                c.text(
                    val,
                    &fb,
                    strip_level_color(*lvl, dark, fg),
                    Rect::new(0.0, y + row_h, w, row_h),
                    Align::Center,
                    Align::Center,
                );
                y += 2.0 * row_h + gap_v;
            }
        }
        return (w.ceil() as i32, h.ceil() as i32);
    }

    // Barra horizontal: antes de los primeros datos muestra el logo de Claude y "…".
    let logo_sz = (14.0 * scale).round();
    if rows.is_empty() {
        let dots_w = mc.measure("…", &fb).0;
        let sp = (4.0 * scale).round();
        let w = (pad + logo_sz + sp + dots_w + pad).ceil();
        let h = bar_h.max(row_h + (8.0 * scale).round()).ceil();
        if let Some(c) = target.as_deref_mut() {
            if hover > 0.0 && hover_a > 0 {
                let inset = (4.0 * scale).round();
                c.fill_round(
                    Rect::new(0.0, inset, w, (h - 2.0 * inset).max(1.0)),
                    (4.0 * scale).round(),
                    hover_fill,
                    None,
                );
            }
            let y = ((h - row_h) / 2.0).round();
            let ly = y + ((row_h - logo_sz) / 2.0).round();
            gfx::draw_logo(c, Logo::Claude, Rect::new(pad, ly, logo_sz, logo_sz), dark);
            c.text(
                "…",
                &fb,
                fg,
                Rect::new(pad + logo_sz + sp, y, dots_w, row_h),
                Align::Near,
                Align::Center,
            );
        }
        return (w as i32, h as i32);
    }

    // Medición de columnas compartidas entre las líneas (hasta 2 proveedores) para alinear todo.
    let name_gap = (8.0 * scale).round();
    let lv_gap = (4.0 * scale).round();
    let cell_gap = (10.0 * scale).round();
    // Mini medidor de 24x4 como en Barra.cs; el hueco se reserva también sin porcentaje.
    let meter_w = (24.0 * scale).round();
    let meter_h = (4.0 * scale).round().max(3.0);
    let track = if dark {
        Color::argb(0x50, 255, 255, 255)
    } else {
        Color::argb(0x38, 0, 0, 0)
    };

    let mut name_w = 0.0f32;
    let mut time_w = 0.0f32;
    let mut max_cells = 0usize;
    for r in rows {
        let nw = if Logo::from_name(&r.name).is_some() {
            logo_sz
        } else {
            mc.measure(&r.name, &f).0
        };
        name_w = name_w.max(nw);
        if !r.time.is_empty() {
            time_w = time_w.max(mc.measure(&r.time, &fb).0);
        }
        max_cells = max_cells.max(r.cells.len());
    }
    let mut lbl_w = vec![0.0f32; max_cells];
    // El valor siempre cabe "100%" para que las columnas no cambien de ancho al actualizar.
    let mut val_w = vec![mc.measure("100%", &fb).0; max_cells];
    for r in rows {
        for (j, cell) in r.cells.iter().enumerate() {
            lbl_w[j] = lbl_w[j].max(mc.measure(&cell.label, &f).0);
            val_w[j] = val_w[j].max(mc.measure(&cell.text, &fb).0);
        }
    }

    let draw_cell = |c: &mut Canvas<'_>, cell: &StripCell, mut x: f32, y: f32, lbl_w: f32, val_w: f32| {
        c.text(
            &cell.label,
            &f,
            dim,
            Rect::new(x, y, lbl_w, row_h),
            Align::Near,
            Align::Center,
        );
        x += lbl_w + lv_gap;
        if let Some(p) = cell.pct {
            let my = y + ((row_h - meter_h) / 2.0).round();
            let level = strip_level_color(cell.level, dark, fg);
            c.fill_round(Rect::new(x, my, meter_w, meter_h), meter_h / 2.0, track, None);
            let fill_w = (meter_w * (p as f32 / 100.0).clamp(0.0, 1.0)).round();
            if fill_w > 0.0 {
                let fw = fill_w.max(meter_h);
                c.fill_round(Rect::new(x, my, fw, meter_h), meter_h / 2.0, level, None);
            }
        }
        x += meter_w + lv_gap;
        c.text(
            &cell.text,
            &fb,
            strip_level_color(cell.level, dark, fg),
            Rect::new(x, y, val_w, row_h),
            Align::Far,
            Align::Center,
        );
    };

    if column {
        // Una IA al lado de otra: logo y tiempo, una raya fina, y los límites uno debajo del otro (como Barra.cs).
        let group_gap = (16.0 * scale).round();
        let line_w = scale.round().max(1.0);
        let lbl_w = lbl_w.iter().copied().fold(0.0, f32::max);
        let val_w = val_w.iter().copied().fold(0.0, f32::max);
        let cell_w = lbl_w + lv_gap + meter_w + lv_gap + val_w;
        let lead_w = |r: &Strip| {
            let logo_w = if Logo::from_name(&r.name).is_some() {
                logo_sz
            } else {
                mc.measure(&r.name, &f).0
            };
            let time_w = if r.time.is_empty() {
                0.0
            } else {
                name_gap + mc.measure(&r.time, &fb).0
            };
            (logo_w, time_w)
        };
        let content_w: f32 = rows
            .iter()
            .map(|r| {
                let (logo_w, time_w) = lead_w(r);
                logo_w + time_w + cell_gap + cell_w
            })
            .sum::<f32>()
            + (rows.len() - 1) as f32 * group_gap;
        let w = (pad + content_w + pad).ceil();
        let h = bar_h.max(max_cells as f32 * row_h + (4.0 * scale).round()).ceil();
        if let Some(c) = target {
            if hover_a > 0 {
                let inset = (4.0 * scale).round();
                c.fill_round(
                    Rect::new(0.0, inset, w, (h - 2.0 * inset).max(1.0)),
                    (4.0 * scale).round(),
                    hover_fill,
                    None,
                );
            }
            let mid = ((h - row_h) / 2.0).round();
            let mut x = pad;
            for r in rows {
                let (logo_w, time_w) = lead_w(r);
                if let Some(logo) = Logo::from_name(&r.name) {
                    let ly = ((h - logo_sz) / 2.0).round();
                    gfx::draw_logo(c, logo, Rect::new(x.round(), ly, logo_sz, logo_sz), dark);
                } else {
                    c.text(
                        &r.name,
                        &f,
                        dim,
                        Rect::new(x, mid, logo_w, row_h),
                        Align::Near,
                        Align::Center,
                    );
                }
                x += logo_w;
                if time_w > 0.0 {
                    c.text(
                        &r.time,
                        &fb,
                        fg,
                        Rect::new(x + name_gap, mid, time_w - name_gap, row_h),
                        Align::Near,
                        Align::Center,
                    );
                    x += time_w;
                }
                let line_h = 2.0 * row_h - (4.0 * scale).round();
                c.fill_round(
                    Rect::new(
                        (x + (cell_gap - line_w) / 2.0).round(),
                        ((h - line_h) / 2.0).round(),
                        line_w,
                        line_h,
                    ),
                    0.0,
                    track,
                    None,
                );
                x += cell_gap;
                let top = ((h - r.cells.len() as f32 * row_h) / 2.0).round();
                for (j, cell) in r.cells.iter().enumerate() {
                    draw_cell(c, cell, x, top + j as f32 * row_h, lbl_w, val_w);
                }
                x += cell_w + group_gap;
            }
        }
        return (w as i32, h as i32);
    }

    let mut content_w = name_w;
    if time_w > 0.0 {
        content_w += name_gap + time_w;
    }
    for j in 0..max_cells {
        content_w += cell_gap + lbl_w[j] + lv_gap + meter_w + lv_gap + val_w[j];
    }
    let w = (pad + content_w + pad).ceil();
    let h = bar_h.max(rows.len() as f32 * row_h + (4.0 * scale).round()).ceil();

    if let Some(c) = target.as_deref_mut() {
        if hover > 0.0 && hover_a > 0 {
            let inset = (4.0 * scale).round();
            c.fill_round(
                Rect::new(0.0, inset, w, (h - 2.0 * inset).max(1.0)),
                (4.0 * scale).round(),
                hover_fill,
                None,
            );
        }
        let top = ((h - rows.len() as f32 * row_h) / 2.0).round();
        for (i, r) in rows.iter().enumerate() {
            let y = top + i as f32 * row_h;
            let mut x = pad;
            if let Some(logo) = Logo::from_name(&r.name) {
                let lx = x + ((name_w - logo_sz) / 2.0).round();
                let ly = y + ((row_h - logo_sz) / 2.0).round();
                gfx::draw_logo(c, logo, Rect::new(lx, ly, logo_sz, logo_sz), dark);
            } else {
                c.text(
                    &r.name,
                    &f,
                    dim,
                    Rect::new(x, y, name_w, row_h),
                    Align::Near,
                    Align::Center,
                );
            }
            x += name_w;
            if time_w > 0.0 {
                x += name_gap;
                c.text(
                    &r.time,
                    &fb,
                    fg,
                    Rect::new(x, y, time_w, row_h),
                    Align::Near,
                    Align::Center,
                );
                x += time_w;
            }
            for (j, cell) in r.cells.iter().enumerate() {
                x += cell_gap;
                draw_cell(c, cell, x, y, lbl_w[j], val_w[j]);
                x += lbl_w[j] + lv_gap + meter_w + lv_gap + val_w[j];
            }
        }
    }

    (w as i32, h as i32)
}

unsafe extern "system" fn strip_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let tc = STRIP.with(|s| s.borrow().taskbar_created);
    if tc != 0 && msg == tc {
        on_taskbar_created();
        return 0;
    }

    match msg {
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
        WM_MOUSEMOVE => {
            let became_hovered = STRIP.with(|s| {
                let mut st = s.borrow_mut();
                if st.hovered {
                    None
                } else {
                    st.hovered = true;
                    Some((st.bounds.left, st.bounds.top))
                }
            });
            if let Some((x, y)) = became_hovered {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                TrackMouseEvent(&mut tme);
                render_at(x, y);
                crate::widget::on_strip_hover_started();
            }
            0
        }
        WM_MOUSELEAVE => {
            let rerender = STRIP.with(|s| {
                let mut st = s.borrow_mut();
                st.hovered = false;
                if st.shown {
                    Some((st.bounds.left, st.bounds.top))
                } else {
                    None
                }
            });
            if let Some((x, y)) = rerender {
                render_at(x, y);
            }
            0
        }
        WM_TIMER => {
            if wparam == TIMER_ANIM {
                let pos = STRIP.with(|s| {
                    let mut st = s.borrow_mut();
                    if st.shown {
                        Some((st.bounds.left, st.bounds.top))
                    } else {
                        st.anim_timer = false;
                        None
                    }
                });
                if let Some((x, y)) = pos {
                    render_at(x, y);
                } else {
                    KillTimer(hwnd, TIMER_ANIM);
                }
            }
            0
        }
        WM_LBUTTONUP => {
            crate::widget::on_strip_clicked();
            0
        }
        WM_RBUTTONUP => {
            crate::widget::on_strip_right_clicked();
            0
        }
        WM_SETTINGCHANGE => {
            let dark = util::read_dark_theme("SystemUsesLightTheme", true);
            let rerender = STRIP.with(|s| {
                let mut st = s.borrow_mut();
                if st.dark != dark {
                    st.dark = dark;
                    st.dirty = true;
                    if st.shown {
                        return Some((st.bounds.left, st.bounds.top));
                    }
                }
                None
            });
            if let Some((x, y)) = rerender {
                render_at(x, y);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_DISPLAYCHANGE => {
            STRIP.with(|s| {
                let mut st = s.borrow_mut();
                st.dirty = true;
                st.measured = None;
            });
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_DPICHANGED => {
            let dpi = (wparam & 0xFFFF) as u32;
            if dpi > 0 {
                STRIP.with(|s| {
                    let mut st = s.borrow_mut();
                    st.scale = dpi as f32 / 96.0;
                    st.dirty = true;
                    st.measured = None;
                });
            }
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn register_taskbar_created() -> u32 {
    let name = wide_str(OsStr::new("TaskbarCreated"));
    unsafe { RegisterWindowMessageW(name.as_ptr()) }
}

/// Barra con ocultación automática: si no está entera dentro del monitor, la tira se esconde.
fn slid_away(br: &RECT) -> bool {
    let Some(mon) = monitor_rect(br) else {
        return false;
    };
    let il = br.left.max(mon.left);
    let it = br.top.max(mon.top);
    let ir = br.right.min(mon.right);
    let ib = br.bottom.min(mon.bottom);
    let iw = (ir - il).max(0);
    let ih = (ib - it).max(0);
    iw < rect_w(br) - 2 || ih < rect_h(br) - 2
}

/// App a pantalla completa en el monitor de la barra (juego, video, presentación): la tira se aparta.
fn fullscreen(br: &RECT, host: HWND) -> bool {
    let mut state: i32 = 0;
    if unsafe { SHQueryUserNotificationState(&mut state) } == 0
        && (state == QUNS_RUNNING_D3D_FULL_SCREEN || state == QUNS_PRESENTATION_MODE)
    {
        return true;
    }
    let fg = unsafe { GetForegroundWindow() };
    if fg.is_null() || fg == host {
        return false;
    }
    let cls = window_class_name(fg);
    if matches!(
        cls.as_str(),
        "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
    ) {
        return false;
    }
    let Some(mon) = monitor_rect(br) else {
        return false;
    };
    let r = window_rect(fg);
    r.left <= mon.left && r.top <= mon.top && r.right >= mon.right && r.bottom >= mon.bottom
}

fn monitor_rect(r: &RECT) -> Option<RECT> {
    let hmon = unsafe { MonitorFromRect(r, MONITOR_DEFAULTTONEAREST) };
    if hmon.is_null() {
        return None;
    }
    let mut mi: MONITORINFO = unsafe { std::mem::zeroed() };
    mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
    if unsafe { GetMonitorInfoW(hmon, &mut mi) } != 0 {
        Some(mi.rcMonitor)
    } else {
        None
    }
}

fn monitor_scale(r: &RECT) -> f32 {
    let hmon = unsafe { MonitorFromRect(r, MONITOR_DEFAULTTONEAREST) };
    if !hmon.is_null() {
        let mut dx: u32 = 0;
        let mut dy: u32 = 0;
        if unsafe { GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) } == 0 && dx > 0 {
            return dx as f32 / 96.0;
        }
    }
    app::scale(ptr::null_mut())
}

fn window_rect(hwnd: HWND) -> RECT {
    let mut r = empty_rect();
    unsafe {
        GetWindowRect(hwnd, &mut r);
    }
    r
}

fn window_class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 64];
    let n = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    if n > 0 {
        String::from_utf16_lossy(&buf[..n as usize])
    } else {
        String::new()
    }
}

fn empty_rect() -> RECT {
    RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    }
}

fn rect_w(r: &RECT) -> i32 {
    r.right - r.left
}

fn rect_h(r: &RECT) -> i32 {
    r.bottom - r.top
}

fn rect_empty(r: &RECT) -> bool {
    rect_w(r) <= 0 || rect_h(r) <= 0
}

fn rect_eq(a: &RECT, b: &RECT) -> bool {
    a.left == b.left && a.top == b.top && a.right == b.right && a.bottom == b.bottom
}

fn rects_intersect(a: &RECT, b: &RECT) -> bool {
    a.left < b.right && a.right > b.left && a.top < b.bottom && a.bottom > b.top
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gfx::Token;

    fn cell(label: &str, text: &str, level: Level, pct: Option<f64>) -> StripCell {
        StripCell {
            label: label.to_string(),
            text: text.to_string(),
            level,
            pct,
        }
    }

    #[test]
    fn strip_renders_empty_single_dual_and_vertical() {
        let _tok = Token::start().unwrap();
        let mut scratch = Bitmap::new(1, 1);
        let mc = scratch.canvas();

        // Antes de los primeros datos: "Claude …"
        let (w0, h0) = layout_and_draw(None, &mc, None, 48.0, false, true, false, 0.0, 1.0);
        assert!(w0 > 40 && h0 == 48);

        // Un proveedor y dos proveedores en horizontal + vertical
        let view = View {
            providers: Vec::new(),
            local: Vec::new(),
            context: None,
            footer: String::new(),
            mini: String::new(),
            mini_pct: String::new(),
            mini_level: Level::None,
            tray: String::new(),
            strip: vec![
                Strip {
                    name: "Claude".to_string(),
                    time: "4h 28m".to_string(),
                    cells: vec![
                        cell("5h", "59%", Level::Ok, Some(59.0)),
                        cell("Sem", "67%", Level::Warn, Some(67.0)),
                    ],
                },
                Strip {
                    name: "Gemini".to_string(),
                    time: String::new(),
                    cells: vec![
                        cell("5h", "7%", Level::Ok, Some(7.0)),
                        cell("Sem", "1.2M", Level::None, None),
                    ],
                },
            ],
            quotas: Vec::new(),
            usage: None,
        };
        let bmp = render_offscreen(&view, true, false, Color::from_hex("#202020").unwrap(), 1.0);
        assert!(bmp.width() > 100 && bmp.height() == 48);

        let (wv, hv) = layout_and_draw(None, &mc, Some(&view), 64.0, true, false, false, 0.0, 1.0);
        assert!(wv >= 24 && wv <= 60 && hv > 64);

        // Celda sin porcentaje: la tira la dibuja igual (sin medidor) y no se sale del ancho medido.
        let (wh, _) = layout_and_draw(None, &mc, Some(&view), 48.0, false, true, false, 0.0, 1.0);
        assert!(wh > 100);

        // En columna: una sola IA ocupa menos ancho que en línea y todo cabe en el alto de la barra.
        let mut one = view.clone();
        one.strip.truncate(1);
        let (row_w, _) = layout_and_draw(None, &mc, Some(&one), 48.0, false, true, false, 0.0, 1.0);
        let (col_w, col_h) = layout_and_draw(None, &mc, Some(&one), 48.0, false, true, true, 0.0, 1.0);
        assert!(col_w < row_w && col_h == 48);
        let (two_w, two_h) = layout_and_draw(None, &mc, Some(&view), 48.0, false, true, true, 0.0, 1.0);
        assert!(two_w > col_w && two_h == 48);
    }
}
