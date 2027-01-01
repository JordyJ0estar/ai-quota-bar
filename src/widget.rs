// Ventana flotante y tarjeta de la tira en Win32 puro + GDI+ (puerto de WidgetForm).
use std::cell::{Cell, RefCell};
use std::ffi::OsStr;
use std::ptr;
use std::time::Instant;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, EndPaint, GetMonitorInfoW, InvalidateRect, MonitorFromPoint,
    MonitorFromRect, ScreenToClient, UpdateWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    PAINTSTRUCT, SRCCOPY,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::RemoteDesktop::{
    WTSRegisterSessionNotification, WTSUnRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION,
};
use windows_sys::Win32::UI::Controls::{
    TOOLTIPS_CLASSW, TTF_IDISHWND, TTF_SUBCLASS, TTM_ACTIVATE, TTM_ADDTOOLW, TTM_SETMAXTIPWIDTH,
    TTM_UPDATETIPTEXTW, TTS_ALWAYSTIP, TTS_NOPREFIX, TTTOOLINFOW, WM_MOUSELEAVE,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows_sys::Win32::UI::Shell::NIN_BALLOONUSERCLICK;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyWindow, GetClientRect, GetCursorPos,
    GetWindowRect, IsWindowVisible, KillTimer, LoadCursorW, PeekMessageW,
    PostMessageW, PostQuitMessage, RegisterClassExW, RegisterWindowMessageW, SendMessageW,
    SetCursor, SetForegroundWindow, SetLayeredWindowAttributes, SetTimer, SetWindowPos, ShowWindow,
    SystemParametersInfoW, HICON, HTCAPTION, HTCLIENT, HWND_NOTOPMOST, HWND_TOPMOST, IDC_ARROW,
    IDC_HAND, LWA_ALPHA, PBT_APMRESUMEAUTOMATIC,
    PBT_APMRESUMESUSPEND, PM_REMOVE, SPI_GETWORKAREA, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE, SW_SHOW, SW_SHOWNOACTIVATE, TPM_BOTTOMALIGN,
    TPM_HORIZONTAL, TPM_LEFTALIGN, TPM_RIGHTALIGN, TPM_TOPALIGN, TPM_VERTICAL, WA_INACTIVE,
    WM_ACTIVATE, WM_APP, WM_CLOSE, WM_CONTEXTMENU, WM_DESTROY, WM_DISPLAYCHANGE, WM_DPICHANGED,
    WM_DRAWITEM, WM_ENDSESSION, WM_ENTERSIZEMOVE, WM_ERASEBKGND, WM_EXITSIZEMOVE, WM_HOTKEY,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MEASUREITEM, WM_MENUCHAR, WM_MOUSEMOVE, WM_NCLBUTTONDOWN,
    WM_PAINT, WM_POWERBROADCAST, WM_RBUTTONUP, WM_SETCURSOR, WM_SETTINGCHANGE, WM_TIMER,
    WM_WTSSESSION_CHANGE, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    WTS_SESSION_UNLOCK,
};

use crate::anim::{self, Anims, FAST_MS, FRAME_MS};
use crate::app;
use crate::config::{Paths, Settings};
use crate::gfx::{self, Align, Bitmap, Canvas, Color, Font, Logo, Rect, Weight};
use crate::hotkeys;
use crate::lang;
use crate::menu::{self, PopupAnchor};
use crate::model::{Level, Quota, Row, View};
use crate::notices::{self, Pace, SeenMap};
use crate::place;
use crate::plan::NeedsSession;
use crate::settings_ui;
use crate::strip;
use crate::tr;
use crate::tray::{self, MenuAction, Tray, APP_NAME, WM_APP_TRAY};
use crate::util::{self, now_ms, wide_str, LocalTz};
use crate::version;

pub const WM_APP_VIEW: u32 = WM_APP + 1;
pub const WM_APP_BENCH: u32 = WM_APP + 3;
pub const WM_APP_VERSION: u32 = WM_APP + 4;

const WIDGET_CLASS: &str = "AIQuotaBarWidget";
const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
const DWMWCP_ROUND: i32 = 2;

const TIMER_REFRESH: usize = 1;
const TIMER_SAVE: usize = 2;
const TIMER_STRIP: usize = 3;
const TIMER_CARD: usize = 4;
const TIMER_ANIM: usize = 5;
const TIMER_NOTICE: usize = 6;
const TIMER_PLACE: usize = 7;

#[derive(Clone, Debug)]
enum HitKind {
    Pin,
    Min,
    Hide,
    Gear,
    SessionAction(NeedsSession),
    Hint(String),
}

fn hot_key(kind: &HitKind) -> Option<u8> {
    match kind {
        HitKind::Pin => Some(0),
        HitKind::Min => Some(1),
        HitKind::Hide => Some(2),
        HitKind::Gear => Some(3),
        HitKind::SessionAction(_) => Some(4),
        HitKind::Hint(_) => None,
    }
}

struct Hit {
    rect: Rect,
    kind: HitKind,
}

pub(crate) struct Look {
    pub(crate) bg: Color,
    pub(crate) fg: Color,
    pub(crate) bar: Color,
    pub(crate) accent: Color,
    pub(crate) ok: Color,
    pub(crate) warn: Color,
    pub(crate) bad: Color,
    pub(crate) dim: Color,
    pub(crate) track: Color,
}

impl Look {
    pub(crate) fn from(s: &Settings) -> Self {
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
        Self {
            bg,
            fg,
            bar: get("bar"),
            accent: get("accent"),
            ok: get("ok"),
            warn: get("warn"),
            bad: get("bad"),
            dim: Color::mix(fg, bg, 0.4),
            track: Color::mix(bg, fg, 0.15),
        }
    }

    pub(crate) fn level_color(&self, level: Level) -> Color {
        match level {
            Level::Ok => self.ok,
            Level::Warn => self.warn,
            Level::Bad => self.bad,
            Level::None => self.fg,
        }
    }

    /// La barra usa el ajuste "bar" en estado normal o sin nivel; en aviso y crítico usa warn/bad.
    pub(crate) fn bar_color(&self, level: Level) -> Color {
        match level {
            Level::Ok | Level::None => self.bar,
            Level::Warn => self.warn,
            Level::Bad => self.bad,
        }
    }
}

struct Fonts {
    key: (String, i32),
    f: Font,
    fb: Font,
    fs: Font,
    icon: Font,
}

/// Consolas no trae chino ni japonés y Windows los pinta pixelados: con la fuente predeterminada usa la del idioma.
fn widget_font_family(family: &str) -> &str {
    let lang = lang::current();
    if family == "Consolas" && matches!(lang, lang::Lang::Zh | lang::Lang::Ja) {
        gfx::ui_font_family(lang)
    } else {
        family
    }
}

impl Fonts {
    fn build(family: &str, size_pt: f32, scale: f32) -> Self {
        // En Windows 1 pt = 96/72 px: el tamaño en Settings está en puntos igual que en C#.
        let size_px = (size_pt * (4.0 / 3.0) * scale).max(6.0);
        let family = widget_font_family(family);
        let key = (family.to_string(), (size_px * 100.0).round() as i32);
        Self {
            key,
            f: Font::new(family, size_px, Weight::Regular),
            fb: Font::new(family, size_px, Weight::Bold),
            fs: Font::new(family, (size_px * 0.85).max(5.0), Weight::Regular),
            icon: Font::new("Segoe MDL2 Assets", size_px, Weight::Regular),
        }
    }
}

struct WidgetState {
    hwnd: HWND,
    tip_hwnd: HWND,
    class_icon: HICON,
    class_icon_owned: bool,
    class_icon_sm: HICON,
    class_icon_sm_owned: bool,
    taskbar_created: u32,
    scale: f32,
    view: Option<View>,
    fonts: Option<Fonts>,
    backbuf: Option<Bitmap>,
    backbuf_dirty: bool,
    hits: Vec<Hit>,
    hot: Option<u8>,
    anims: Anims<u8>,
    anim_timer: bool,
    last_hint: Option<String>,
    tracking_mouse: bool,
    placed: bool,
    drag_from: Option<(i32, i32)>,
    first_paint: bool,
    // Estado de la tira y del modo tarjeta
    mode_taskbar: bool,
    mode_card: bool,
    card_open: bool,
    card_stuck: bool,
    hover_wait: u32,
    leave_ticks: u32,
    bench_cb: Option<fn()>,
}

thread_local! {
    static WIDGET: RefCell<Option<WidgetState>> = const { RefCell::new(None) };
    static TRAY: RefCell<Option<Tray>> = const { RefCell::new(None) };
    static NOTICE_ON: Cell<bool> = const { Cell::new(false) };
    static LAST_NOTICE_VERSION: Cell<bool> = const { Cell::new(false) };
    static VERSION_NOTIFYING: Cell<bool> = const { Cell::new(false) };
    static PLACING: Cell<bool> = const { Cell::new(false) };
    static SEEN: RefCell<Option<SeenMap>> = const { RefCell::new(None) };
    static PACE: RefCell<Pace> = RefCell::new(Pace::default());
}

/// Crea la ventana del widget, la bandeja y la tira según los ajustes iniciales.
pub fn create(initial_view: Option<View>, bench_cb: Option<fn()>) -> HWND {
    let hinst = unsafe { GetModuleHandleW(ptr::null()) };
    let (icon_big, icon_big_owned) = tray::load_app_icon(false);
    let (icon_sm, icon_sm_owned) = tray::load_app_icon(true);

    let cls_w = wide_str(OsStr::new(WIDGET_CLASS));
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: 0,
        lpfnWndProc: Some(widget_wnd_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinst,
        hIcon: icon_big,
        hCursor: unsafe { LoadCursorW(ptr::null_mut(), IDC_ARROW) },
        hbrBackground: ptr::null_mut(),
        lpszMenuName: ptr::null(),
        lpszClassName: cls_w.as_ptr(),
        hIconSm: icon_sm,
    };
    unsafe {
        RegisterClassExW(&wc);
    }

    let s = app::settings();
    let bench = app::is_bench();
    let tc_name = wide_str(OsStr::new("TaskbarCreated"));
    let taskbar_created = unsafe { RegisterWindowMessageW(tc_name.as_ptr()) };

    let title_w = wide_str(OsStr::new(APP_NAME));
    let mut ex_style = WS_EX_LAYERED | WS_EX_TOOLWINDOW;
    if s.pinned && !s.card_mode() {
        ex_style |= WS_EX_TOPMOST;
    }

    let hwnd = unsafe {
        CreateWindowExW(
            ex_style,
            cls_w.as_ptr(),
            title_w.as_ptr(),
            WS_POPUP,
            0,
            0,
            200,
            100,
            ptr::null_mut(),
            ptr::null_mut(),
            hinst,
            ptr::null(),
        )
    };
    if hwnd.is_null() {
        if icon_big_owned && !icon_big.is_null() {
            unsafe {
                DestroyIcon(icon_big);
            }
        }
        if icon_sm_owned && !icon_sm.is_null() {
            unsafe {
                DestroyIcon(icon_sm);
            }
        }
        return ptr::null_mut();
    }

    // Esquinas redondeadas en Windows 11.
    let round = DWMWCP_ROUND;
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &round as *const i32 as *const _,
            std::mem::size_of::<i32>() as u32,
        );
    }

    let scale = app::scale(hwnd);
    let tip_hwnd = create_tooltip(hwnd, hinst);

    WIDGET.with(|w| {
        *w.borrow_mut() = Some(WidgetState {
            hwnd,
            tip_hwnd,
            class_icon: icon_big,
            class_icon_owned: icon_big_owned,
            class_icon_sm: icon_sm,
            class_icon_sm_owned: icon_sm_owned,
            taskbar_created,
            scale,
            view: initial_view.clone(),
            fonts: None,
            backbuf: None,
            backbuf_dirty: true,
            hits: Vec::new(),
            hot: None,
            anims: Anims::new(),
            anim_timer: false,
            last_hint: None,
            tracking_mouse: false,
            placed: false,
            drag_from: None,
            first_paint: true,
            mode_taskbar: false,
            mode_card: false,
            card_open: false,
            card_stuck: false,
            hover_wait: 0,
            leave_ticks: 0,
            bench_cb,
        });
    });

    if !bench {
        TRAY.with(|t| {
            let mut tr = Tray::new(hwnd);
            if let Some(ref v) = initial_view {
                let _ = tr.plan_tooltip(&v.tray);
            }
            *t.borrow_mut() = Some(tr);
        });
        strip::init(hwnd);
        strip::set_column(app::settings().strip_column);
        if let Some(v) = initial_view {
            strip::set_view(v);
        }
        unsafe {
            WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION);
            SetTimer(hwnd, TIMER_REFRESH, 60_000, None);
        }
    }

    apply_look_window();
    relayout();
    place_floating();

    if !bench {
        if s.taskbar {
            WIDGET.with(|w| {
                if let Some(st) = w.borrow_mut().as_mut() {
                    st.mode_taskbar = true;
                }
            });
            strip::enable();
            unsafe {
                SetTimer(hwnd, TIMER_STRIP, 250, None);
            }
        }
        if s.card_mode() {
            WIDGET.with(|w| {
                if let Some(st) = w.borrow_mut().as_mut() {
                    st.mode_card = true;
                }
            });
        }
        update_tray_visibility();
        if !s.hidden && !s.card_mode() {
            unsafe {
                ShowWindow(hwnd, SW_SHOW);
            }
        }
        apply_hotkeys();
    } else {
        unsafe {
            ShowWindow(hwnd, SW_SHOW);
        }
    }

    hwnd
}

pub fn hwnd() -> HWND {
    WIDGET.with(|w| w.borrow().as_ref().map_or(ptr::null_mut(), |s| s.hwnd))
}

/// Registra en Windows los atajos globales configurados.
pub fn apply_hotkeys() {
    if app::is_bench() {
        return;
    }
    let h = hwnd();
    if !h.is_null() {
        hotkeys::register_all(h, &app::settings().hotkeys);
    }
}

/// Suspende temporalmente los atajos globales mientras se captura una combinación.
pub fn suspend_hotkeys() {
    let h = hwnd();
    if !h.is_null() {
        hotkeys::unregister_all(h);
    }
}

pub fn current_scale() -> f32 {
    WIDGET.with(|w| w.borrow().as_ref().map_or(1.0, |s| s.scale))
}

/// Aplica a la vista actual un cambio de IA visibles, sin esperar al hilo de datos.
pub fn refilter_view() {
    let view = WIDGET.with(|w| w.borrow().as_ref().and_then(|st| st.view.clone()));
    if let Some(v) = view {
        set_view(v);
    }
}

pub fn set_view(mut view: View) {
    if let Some(usage) = view.usage.take() {
        settings_ui::set_usage(Some(usage));
    }
    // Una vista atrasada sin ninguna IA visible no reemplaza a la actual.
    let has_view = WIDGET.with(|w| w.borrow().as_ref().is_some_and(|st| st.view.is_some()));
    if !app::is_bench() && !view.keep(crate::show_now()) && has_view {
        return;
    }
    let tray_text = view.tray.clone();
    let bench = app::is_bench();
    WIDGET.with(|w| {
        if let Some(st) = w.borrow_mut().as_mut() {
            st.view = Some(view.clone());
            st.backbuf_dirty = true;
        }
    });
    if !bench {
        let op = TRAY.with(|t| {
            t.borrow_mut()
                .as_mut()
                .and_then(|tr| tr.plan_tooltip(&tray_text))
        });
        tray::apply_op(op);
        strip::set_view(view);
    }
    relayout();
}

/// Repinta de inmediato la ventana (usado por --bench para medir tiempos reales de pintado).
pub fn force_paint() {
    let h = hwnd();
    if !h.is_null() {
        unsafe {
            UpdateWindow(h);
        }
    }
}

/// Captura el estado actual del widget en un Bitmap fuera de pantalla (usado por --bench).
pub fn render_snapshot() -> Bitmap {
    let s = app::settings();
    let look = Look::from(&s);
    WIDGET.with(|w| {
        let mut borrow = w.borrow_mut();
        let Some(st) = borrow.as_mut() else {
            return Bitmap::new(1, 1);
        };
        let card_mode = s.card_mode() && !app::is_bench();
        ensure_fonts(st, &s);
        let fonts = st.fonts.as_ref().unwrap();
        let (bw, bh) = {
            let mut scratch = Bitmap::new(1, 1);
            let mc = scratch.canvas();
            let mut dummy = Vec::new();
            layout_and_draw(
                None,
                &mc,
                st.view.as_ref(),
                &s,
                &look,
                fonts,
                st.scale,
                card_mode,
                &mut dummy,
            )
        };
        let mut bmp = Bitmap::new(bw, bh);
        let mut scratch = Bitmap::new(1, 1);
        let mc = scratch.canvas();
        let mut c = bmp.canvas();
        c.clear(look.bg);
        let mut dummy = Vec::new();
        layout_and_draw(
            Some(&mut c),
            &mc,
            st.view.as_ref(),
            &s,
            &look,
            fonts,
            st.scale,
            card_mode,
            &mut dummy,
        );
        drop(c);
        bmp
    })
}

/// Efecto de app::change: aplica apariencia, recalcula tamaño, cambia modo y programa guardado a 400 ms.
pub fn on_settings_changed() {
    crate::sync_policy();
    let h = hwnd();
    if h.is_null() {
        return;
    }
    apply_look_window();
    relayout();
    apply_mode();
    if !app::is_bench() {
        unsafe {
            SetTimer(h, TIMER_SAVE, 400, None);
        }
    }
}

/// Muestra el widget y lo trae al frente (al abrir una segunda instancia o hacer clic en la bandeja).
pub fn show_front() {
    let h = hwnd();
    if h.is_null() {
        return;
    }
    let s = app::settings();
    if s.card_mode() {
        show_card(true);
        return;
    }
    if s.hidden {
        app::change(|x| x.hidden = false);
    }
    unsafe {
        ShowWindow(h, SW_SHOW);
        SetWindowPos(
            h,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE,
        );
        SetForegroundWindow(h);
        if !app::settings().pinned {
            SetWindowPos(
                h,
                HWND_NOTOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }
}

/// Limpia recursos de interfaz antes de salir del proceso.
pub fn shutdown() {
    if !crate::is_revoked() {
        app::save_settings_now();
    }
    strip::disable();
    // Sacar Tray antes de soltarlo para no tener TRAY prestado durante NIM_DELETE.
    let tray_owned = TRAY.with(|t| t.borrow_mut().take());
    drop(tray_owned);
    let h = hwnd();
    if !h.is_null() {
        unsafe {
            DestroyWindow(h);
        }
    }
    WIDGET.with(|w| {
        if let Some(st) = w.borrow_mut().take() {
            if st.class_icon_owned && !st.class_icon.is_null() {
                unsafe {
                    DestroyIcon(st.class_icon);
                }
            }
            if st.class_icon_sm_owned && !st.class_icon_sm.is_null() {
                unsafe {
                    DestroyIcon(st.class_icon_sm);
                }
            }
        }
    });
}

// --- Eventos enviados desde la tira de la barra de tareas ---

pub fn on_strip_clicked() {
    if !app::settings().card_mode() {
        show_front();
        return;
    }
    let stuck_open = WIDGET.with(|w| {
        w.borrow()
            .as_ref()
            .is_some_and(|st| st.card_open && st.card_stuck)
    });
    if stuck_open {
        hide_card();
    } else {
        show_card(true);
    }
}

pub fn on_strip_right_clicked() {
    hide_card();
    open_context_menu(true);
}

pub fn on_strip_hover_started() {
    if !app::settings().card_mode() {
        return;
    }
    let h = WIDGET.with(|w| {
        let mut borrow = w.borrow_mut();
        let st = borrow.as_mut()?;
        if st.card_open {
            return None;
        }
        st.hover_wait = 4; // 4 * 100 ms = 400 ms antes de abrir la tarjeta
        Some(st.hwnd)
    });
    if let Some(h) = h {
        unsafe {
            SetTimer(h, TIMER_CARD, 100, None);
        }
    }
}

pub fn on_strip_availability_changed() {
    update_tray_visibility();
}

// --- Lógica interna de modo tarjeta, apariencia y layout ---

fn apply_look_window() {
    let s = app::settings();
    let h = hwnd();
    if h.is_null() {
        return;
    }
    let alpha = (s.opacity.clamp(0.3, 1.0) * 255.0).round() as u8;
    unsafe {
        SetLayeredWindowAttributes(h, 0, alpha, LWA_ALPHA);
    }
    if !s.card_mode() {
        let z = if s.pinned {
            HWND_TOPMOST
        } else {
            HWND_NOTOPMOST
        };
        unsafe {
            SetWindowPos(
                h,
                z,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }
    WIDGET.with(|w| {
        if let Some(st) = w.borrow_mut().as_mut() {
            st.backbuf_dirty = true;
        }
    });
}

fn apply_mode() {
    if app::is_bench() {
        return;
    }
    let s = app::settings();
    let snap = WIDGET.with(|w| {
        let borrow = w.borrow();
        let st = borrow.as_ref()?;
        Some((st.hwnd, st.mode_taskbar, st.mode_card, st.card_open))
    });
    let Some((h, was_taskbar, was_card, card_open)) = snap else {
        return;
    };

    strip::set_column(s.strip_column);
    if s.taskbar != was_taskbar {
        WIDGET.with(|w| {
            if let Some(st) = w.borrow_mut().as_mut() {
                st.mode_taskbar = s.taskbar;
            }
        });
        if s.taskbar {
            strip::enable();
            unsafe {
                SetTimer(h, TIMER_STRIP, 250, None);
            }
        } else {
            unsafe {
                KillTimer(h, TIMER_STRIP);
            }
            strip::disable();
        }
    }

    if s.card_mode() {
        if !was_card {
            WIDGET.with(|w| {
                if let Some(st) = w.borrow_mut().as_mut() {
                    st.mode_card = true;
                }
            });
        }
        if !card_open {
            unsafe {
                ShowWindow(h, SW_HIDE);
            }
        }
    } else {
        if was_card {
            WIDGET.with(|w| {
                if let Some(st) = w.borrow_mut().as_mut() {
                    st.mode_card = false;
                    st.card_open = false;
                    st.card_stuck = false;
                }
            });
            unsafe {
                KillTimer(h, TIMER_CARD);
            }
            place_floating();
            let z = if s.pinned {
                HWND_TOPMOST
            } else {
                HWND_NOTOPMOST
            };
            unsafe {
                SetWindowPos(
                    h,
                    z,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
        unsafe {
            ShowWindow(h, if s.hidden { SW_HIDE } else { SW_SHOW });
        }
    }
    update_tray_visibility();
}

fn update_tray_visibility() {
    if app::is_bench() {
        return;
    }
    let s = app::settings();
    let visible = !s.taskbar || !strip::is_available() || NOTICE_ON.with(|n| n.get());
    let op = TRAY.with(|t| {
        t.borrow_mut()
            .as_mut()
            .and_then(|tr| tr.plan_visible(visible))
    });
    let adding = visible && op.is_some();
    if !tray::apply_op(op) && adding {
        TRAY.with(|t| {
            if let Some(tr) = t.borrow_mut().as_mut() {
                tr.mark_add_failed();
            }
        });
    }
}

/// Muestra un aviso en el globo de Windows; en modo barra enciende el ícono 60 s para alojarlo.
fn show_notice(title: &str, text: &str) -> bool {
    let h = hwnd();
    if h.is_null() {
        return false;
    }
    NOTICE_ON.with(|n| n.set(true));
    update_tray_visibility();
    let op = TRAY.with(|t| t.borrow().as_ref().and_then(|tr| tr.notice_op(title, text)));
    let ok = op.is_some() && tray::apply_op(op);
    unsafe {
        SetTimer(h, TIMER_NOTICE, 60_000, None);
    }
    ok
}

fn check_notices(quotas: &[Quota]) {
    if app::is_bench() || crate::is_revoked() {
        return;
    }
    let paths = Paths::resolve();
    let prev = match SEEN.with(|c| c.borrow().clone()) {
        Some(m) => m,
        None => {
            let m = notices::load(&paths);
            SEEN.with(|c| *c.borrow_mut() = Some(m.clone()));
            m
        }
    };
    let mut next = prev.clone();
    let s = app::settings();
    let show_for = |id: &str| {
        if id.starts_with("claude") {
            s.show_claude
        } else {
            s.show_gemini
        }
    };
    let now = now_ms();
    let mut lines = notices::evaluate(
        &mut next,
        quotas,
        |id| s.notify && show_for(id),
        s.notify_at,
        now,
    );
    let tz = LocalTz::current();
    let clock = |ms: i64| {
        let t = tz.utc_ms_to_local(ms);
        format!("{:02}:{:02}", t.hour, t.minute)
    };
    let pace_lines = PACE.with(|p| {
        notices::evaluate_pace(
            &mut p.borrow_mut(),
            &mut next,
            quotas,
            |id| s.notify_pace && show_for(id),
            now,
            clock,
        )
    });
    lines.extend(pace_lines);
    if lines.is_empty() {
        if next != prev {
            SEEN.with(|c| *c.borrow_mut() = Some(next.clone()));
            notices::save(&paths, &next);
        }
    } else if show_notice(lang::t("Límites de uso", "Usage limits"), &lines.join("\n")) {
        LAST_NOTICE_VERSION.with(|c| c.set(false));
        SEEN.with(|c| *c.borrow_mut() = Some(next.clone()));
        notices::save(&paths, &next);
    }
}

fn card_tick() {
    let (h, card_open, card_stuck) = match WIDGET.with(|w| {
        w.borrow()
            .as_ref()
            .map(|st| (st.hwnd, st.card_open, st.card_stuck))
    }) {
        Some(v) => v,
        None => return,
    };

    let over_strip = strip::contains_cursor();
    if !card_open {
        if !over_strip {
            unsafe {
                KillTimer(h, TIMER_CARD);
            }
            return;
        }
        let open_now = WIDGET.with(|w| {
            let mut borrow = w.borrow_mut();
            let Some(st) = borrow.as_mut() else {
                return false;
            };
            if st.hover_wait > 1 {
                st.hover_wait -= 1;
                false
            } else {
                st.hover_wait = 0;
                true
            }
        });
        if open_now {
            show_card(false);
        }
        return;
    }

    if card_stuck {
        unsafe {
            KillTimer(h, TIMER_CARD);
        }
        return;
    }

    let mut pt = POINT { x: 0, y: 0 };
    unsafe {
        GetCursorPos(&mut pt);
    }
    let mut r = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    unsafe {
        GetWindowRect(h, &mut r);
    }
    let over_card = pt.x >= r.left && pt.x < r.right && pt.y >= r.top && pt.y < r.bottom;
    if over_strip || over_card {
        WIDGET.with(|w| {
            if let Some(st) = w.borrow_mut().as_mut() {
                st.leave_ticks = 0;
            }
        });
    } else {
        let close_now = WIDGET.with(|w| {
            let mut borrow = w.borrow_mut();
            let Some(st) = borrow.as_mut() else {
                return false;
            };
            st.leave_ticks += 1;
            st.leave_ticks >= 3 // 3 * 100 ms = 300 ms fuera para cerrar
        });
        if close_now {
            hide_card();
        }
    }
}

fn show_card(stuck: bool) {
    let (h, is_stuck) = match WIDGET.with(|w| {
        let mut borrow = w.borrow_mut();
        let st = borrow.as_mut()?;
        st.card_stuck = st.card_stuck || stuck;
        st.card_open = true;
        Some((st.hwnd, st.card_stuck))
    }) {
        Some(v) => v,
        None => return,
    };

    relayout();
    place_card();

    if is_stuck {
        unsafe {
            KillTimer(h, TIMER_CARD);
            ShowWindow(h, SW_SHOW);
            SetWindowPos(h, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
            SetForegroundWindow(h);
        }
    } else {
        WIDGET.with(|w| {
            if let Some(st) = w.borrow_mut().as_mut() {
                st.leave_ticks = 0;
            }
        });
        unsafe {
            if IsWindowVisible(h) == 0 {
                ShowWindow(h, SW_SHOWNOACTIVATE);
            }
            SetWindowPos(
                h,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            SetTimer(h, TIMER_CARD, 100, None);
        }
    }
}

fn hide_card() {
    let info = WIDGET.with(|w| {
        let mut borrow = w.borrow_mut();
        let st = borrow.as_mut()?;
        st.card_open = false;
        st.card_stuck = false;
        st.hot = None;
        st.anims = Anims::new(); // sin restos de resalte al reaparecer
        st.backbuf_dirty = true;
        let stop_anim = st.anim_timer;
        st.anim_timer = false;
        Some((st.hwnd, stop_anim))
    });
    if let Some((h, stop_anim)) = info {
        unsafe {
            KillTimer(h, TIMER_CARD);
            if stop_anim {
                KillTimer(h, TIMER_ANIM);
            }
        }
        if app::settings().card_mode() {
            unsafe {
                ShowWindow(h, SW_HIDE);
            }
        }
    }
}

/// Ubica la tarjeta junto a la tira dentro del área de trabajo del monitor (puerto de PlaceCard).
fn place_card() {
    let (h, scale) = match WIDGET.with(|w| w.borrow().as_ref().map(|st| (st.hwnd, st.scale))) {
        Some(v) => v,
        None => return,
    };
    let mut cur = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    unsafe {
        GetWindowRect(h, &mut cur);
    }
    let w = cur.right - cur.left;
    let height = cur.bottom - cur.top;

    let on_strip = strip::is_shown();
    let anchor = if on_strip {
        strip::bounds()
    } else {
        let mut pt = POINT { x: 0, y: 0 };
        unsafe {
            GetCursorPos(&mut pt);
        }
        RECT {
            left: pt.x,
            top: pt.y,
            right: pt.x + 1,
            bottom: pt.y + 1,
        }
    };

    let hmon = unsafe { MonitorFromRect(&anchor, MONITOR_DEFAULTTONEAREST) };
    let mut mi: MONITORINFO = unsafe { std::mem::zeroed() };
    mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
    let (b, wa) = if !hmon.is_null() && unsafe { GetMonitorInfoW(hmon, &mut mi) } != 0 {
        (mi.rcMonitor, mi.rcWork)
    } else {
        let wa = primary_work_area();
        (wa, wa)
    };

    let bar = if on_strip {
        strip::taskbar_rect()
    } else {
        RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        }
    };
    let bar_w = bar.right - bar.left;
    let bar_h = bar.bottom - bar.top;
    let m = (8.0 * scale).round() as i32;

    let (mut x, mut y) = if bar_w <= 0 || bar_h <= 0 {
        (anchor.right - w, wa.bottom - height - m)
    } else if bar_w >= bar_h {
        let x = anchor.right - w;
        let y = if bar.top > b.top + (b.bottom - b.top) / 2 {
            wa.bottom.min(bar.top) - height - m
        } else {
            wa.top.max(bar.bottom) + m
        };
        (x, y)
    } else {
        let y = anchor.bottom - height;
        let x = if bar.left < b.left + (b.right - b.left) / 2 {
            wa.left.max(bar.right) + m
        } else {
            wa.right.min(bar.left) - w - m
        };
        (x, y)
    };

    x = x.min(wa.right - w - m).max(wa.left + m);
    y = y.min(wa.bottom - height - m).max(wa.top + m);

    unsafe {
        SetWindowPos(
            h,
            ptr::null_mut(),
            x,
            y,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

fn floating_pos(w: i32, h: i32, scale: f32) -> Option<(i32, i32)> {
    let s = app::settings();
    let margin = (16.0 * scale).round() as i32;
    place::resolve(&s.positions, &place::monitors(), w, h, margin)
}

struct PlacingGuard;
impl Drop for PlacingGuard {
    fn drop(&mut self) {
        PLACING.with(|p| p.set(false));
    }
}

fn place_floating() {
    if PLACING.with(|p| p.replace(true)) {
        return;
    }
    let _guard = PlacingGuard;

    for _ in 0..2 {
        let Some((h, scale)) = WIDGET.with(|w| w.borrow().as_ref().map(|st| (st.hwnd, st.scale)))
        else {
            return;
        };
        let mut r = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        unsafe {
            GetWindowRect(h, &mut r);
        }
        let w = r.right - r.left;
        let height = r.bottom - r.top;
        let Some((x, y)) = floating_pos(w, height, scale) else {
            return;
        };
        unsafe {
            SetWindowPos(
                h,
                ptr::null_mut(),
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        let mut after = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        unsafe {
            GetWindowRect(h, &mut after);
        }
        let nw = after.right - after.left;
        let nh = after.bottom - after.top;
        // Si cambiar de monitor disparó WM_DPICHANGED y cambió el tamaño, reubica una vez más.
        if nw == w && nh == height && after.left == x && after.top == y {
            break;
        }
    }
    WIDGET.with(|w| {
        if let Some(st) = w.borrow_mut().as_mut() {
            st.placed = true;
        }
    });
}

fn primary_work_area() -> RECT {
    let mut wa = RECT {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1040,
    };
    let hmon = unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTONEAREST) };
    if !hmon.is_null() {
        let mut mi: MONITORINFO = unsafe { std::mem::zeroed() };
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if unsafe { GetMonitorInfoW(hmon, &mut mi) } != 0 {
            return mi.rcWork;
        }
    }
    unsafe {
        SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut wa as *mut RECT as *mut _, 0);
    }
    wa
}

/// Recalcula tamaño usando el mismo código que dibuja y mantiene fija la esquina inferior derecha.
fn relayout() {
    relayout_ex(true);
}

fn relayout_ex(anchor_bottom_right: bool) {
    let s = app::settings();
    let look = Look::from(&s);
    let bench = app::is_bench();
    let card_mode = s.card_mode() && !bench;

    let res = WIDGET.with(|w| {
        let mut borrow = w.borrow_mut();
        let st = borrow.as_mut()?;
        ensure_fonts(st, &s);
        let fonts = st.fonts.as_ref().unwrap();
        let mut scratch = Bitmap::new(1, 1);
        let mc = scratch.canvas();
        let mut dummy = Vec::new();
        let (nw, nh) = layout_and_draw(
            None,
            &mc,
            st.view.as_ref(),
            &s,
            &look,
            fonts,
            st.scale,
            card_mode,
            &mut dummy,
        );
        st.backbuf_dirty = true;
        Some((st.hwnd, nw, nh, st.placed, st.scale, st.drag_from.is_some()))
    });

    let Some((h, nw, nh, placed, scale, dragging)) = res else {
        return;
    };

    let mut cur = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    unsafe {
        GetWindowRect(h, &mut cur);
    }
    let cur_w = cur.right - cur.left;
    let cur_h = cur.bottom - cur.top;

    if nw != cur_w || nh != cur_h {
        // Con la tarjeta sin tira, la esquina inferior derecha se mantiene y no se vuelve a ubicar junto al cursor.
        if anchor_bottom_right && placed && (!card_mode || !strip::is_shown()) {
            // Mantiene fija la esquina inferior derecha (o la guardada del monitor) al cambiar de tamaño.
            let (nx, ny) = if !card_mode && !bench && !dragging {
                floating_pos(nw, nh, scale).unwrap_or((cur.right - nw, cur.bottom - nh))
            } else {
                (cur.right - nw, cur.bottom - nh)
            };
            unsafe {
                SetWindowPos(
                    h,
                    ptr::null_mut(),
                    nx,
                    ny,
                    nw,
                    nh,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        } else {
            unsafe {
                SetWindowPos(
                    h,
                    ptr::null_mut(),
                    0,
                    0,
                    nw,
                    nh,
                    SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            if card_mode {
                place_card();
            }
        }
    }

    unsafe {
        InvalidateRect(h, ptr::null(), 0);
    }
}

fn ensure_fonts(st: &mut WidgetState, s: &Settings) {
    let size_px = (s.font_size * (4.0 / 3.0) * st.scale).max(6.0);
    let key = (widget_font_family(&s.font).to_string(), (size_px * 100.0).round() as i32);
    let matches = st.fonts.as_ref().is_some_and(|f| f.key == key);
    if !matches {
        st.fonts = Some(Fonts::build(&s.font, s.font_size, st.scale));
    }
}

// --- Dibujo y medición unificados ---

/// Tiempo hasta el reinicio y hora de reinicio, separados por " · ".
fn row_time(row: &Row) -> String {
    if row.at.is_empty() {
        row.right.clone()
    } else {
        format!("{} · {}", row.right, row.at)
    }
}

#[allow(clippy::too_many_arguments)]
fn layout_and_draw(
    mut target: Option<&mut Canvas<'_>>,
    mc: &Canvas<'_>,
    view: Option<&View>,
    s: &Settings,
    look: &Look,
    fonts: &Fonts,
    scale: f32,
    card_mode: bool,
    hits: &mut Vec<Hit>,
) -> (i32, i32) {
    hits.clear();

    let pad = (12.0 * scale).round();
    let gap = (8.0 * scale).round();
    let col_gap = (10.0 * scale).round();
    let prov_gap = (14.0 * scale).round();
    let bar_h = (5.0 * scale).round().max(2.0);
    let sample = gfx::line_sample(lang::current());
    let line_h = mc.measure(sample, &fonts.f).1.max((14.0 * scale).round());
    let small_h = mc.measure(sample, &fonts.fs).1.max((12.0 * scale).round());
    let note_two_h = mc
        .measure_wrapped(&format!("{}\n{}", sample, sample), &fonts.fs, 9999.0)
        .1
        .max((2.0 * small_h).ceil());
    let row_h = line_h + (4.0 * scale).round();
    let header_h = line_h + (4.0 * scale).round();
    let icon_w = mc
        .measure("\u{E718}", &fonts.icon)
        .0
        .max(line_h)
        + (6.0 * scale).round();

    let mini = s.minimized && !card_mode;
    let icons: &[(&str, HitKind)] = if card_mode {
        &[("\u{E713}", HitKind::Gear)]
    } else if s.minimized {
        &[
            ("\u{E718}", HitKind::Pin),
            ("\u{E923}", HitKind::Min),
            ("\u{E70D}", HitKind::Hide),
            ("\u{E713}", HitKind::Gear),
        ]
    } else {
        &[
            ("\u{E718}", HitKind::Pin),
            ("\u{E921}", HitKind::Min),
            ("\u{E70D}", HitKind::Hide),
            ("\u{E713}", HitKind::Gear),
        ]
    };
    let icons_w = icons.len() as f32 * icon_w;

    let logo_sz = (13.0 * scale).round();
    let logo_gap = (6.0 * scale).round();
    let dark_bg = look.bg.is_dark();

    // Modo minimizado: una línea con logos por proveedor y su valor, más los íconos.
    if mini {
        let (mini_text, mini_color) = match view {
            Some(v) => {
                let text = if v.mini_pct.is_empty() || v.mini_pct == "-" {
                    v.mini.clone()
                } else {
                    format!("{}  {}", v.mini, v.mini_pct)
                };
                (text, look.level_color(v.mini_level))
            }
            None => ("Claude …".to_string(), look.fg),
        };
        let parts = parse_mini_parts(&mini_text);
        let sep_w = mc.measure(" · ", &fonts.fb).0;
        let mini_logo_gap = (5.0 * scale).round();
        let mut mini_w = 0.0f32;
        for (i, (logo, txt)) in parts.iter().enumerate() {
            if i > 0 {
                mini_w += sep_w;
            }
            if logo.is_some() {
                mini_w += logo_sz + mini_logo_gap;
            }
            mini_w += mc.measure(txt, &fonts.fb).0;
        }
        let top_pad = (8.0 * scale).round();
        let width = (pad + mini_w + col_gap + icons_w + pad).ceil();
        let height = (top_pad + header_h + top_pad).ceil();

        draw_icons(
            target.as_deref_mut(),
            icons,
            width - pad - icons_w,
            top_pad,
            icon_w,
            header_h,
            s.pinned,
            look,
            &fonts.icon,
            hits,
        );
        if let Some(c) = target.as_deref_mut() {
            let mut x = pad;
            let ly = top_pad + ((header_h - logo_sz) / 2.0).round();
            for (i, (logo, txt)) in parts.iter().enumerate() {
                if i > 0 {
                    c.text(
                        " · ",
                        &fonts.fb,
                        look.dim,
                        Rect::new(x, top_pad, sep_w + 1.0, header_h),
                        Align::Near,
                        Align::Center,
                    );
                    x += sep_w;
                }
                if let Some(l) = logo {
                    gfx::draw_logo(c, *l, Rect::new(x, ly, logo_sz, logo_sz), dark_bg);
                    x += logo_sz + mini_logo_gap;
                }
                let tw = mc.measure(txt, &fonts.fb).0;
                c.text(
                    txt,
                    &fonts.fb,
                    mini_color,
                    Rect::new(x, top_pad, tw + 2.0, header_h),
                    Align::Near,
                    Align::Center,
                );
                x += tw;
            }
        }
        return (width as i32, height as i32);
    }

    // Antes de recibir los primeros datos del hilo de trabajo.
    let Some(v) = view else {
        let title_w = mc.measure(APP_NAME, &fonts.fb).0;
        let load_txt = lang::t("Cargando…", "Loading…");
        let load_w = mc.measure(load_txt, &fonts.fs).0;
        let top_pad = (10.0 * scale).round();
        let width = (pad + title_w + col_gap + icons_w + pad)
            .max(pad + load_w + pad)
            .ceil();
        let mut y = top_pad;
        draw_icons(
            target.as_deref_mut(),
            icons,
            width - pad - icons_w,
            y,
            icon_w,
            header_h,
            s.pinned,
            look,
            &fonts.icon,
            hits,
        );
        if let Some(c) = target.as_deref_mut() {
            c.text(
                APP_NAME,
                &fonts.fb,
                look.fg,
                Rect::new(pad, y, title_w + 2.0, header_h),
                Align::Near,
                Align::Center,
            );
        }
        y += header_h + (6.0 * scale).round();
        if let Some(c) = target.as_deref_mut() {
            c.text(
                load_txt,
                &fonts.fs,
                look.dim,
                Rect::new(pad, y, width - 2.0 * pad, small_h),
                Align::Near,
                Align::Center,
            );
        }
        y += small_h + pad;
        return (width as i32, y.ceil() as i32);
    };

    let classic = s.style == "clasico";

    // --- Pasada 1: medir anchos reales + mínimos razonables para que nada se corte ---
    let mut label_w = mc
        .measure(lang::t("5 horas", "5 hours"), &fonts.f)
        .0
        .max(mc.measure(lang::t("Semana", "Week"), &fonts.f).0);
    let mut pct_w = mc.measure("100%", &fonts.fb).0;
    // Columna de tokens que quedan (sin espacio si ninguna fila la tiene) y de tiempo con la hora de reinicio.
    let mut left_w = 0.0f32;
    let mut right_w = 0.0f32;
    let mut has_any_bar_row = false;

    for prov in &v.providers {
        for row in &prov.rows {
            has_any_bar_row = true;
            label_w = label_w.max(mc.measure(&row.label, &fonts.f).0);
            pct_w = pct_w.max(mc.measure(&fmt_pct(row.pct), &fonts.fb).0);
            left_w = left_w.max(mc.measure(&row.left, &fonts.f).0);
            right_w = right_w.max(mc.measure(&row_time(row), &fonts.f).0);
        }
    }
    let left_part = if left_w > 0.0 { left_w + col_gap } else { 0.0 };

    let min_bar_w = (line_h * 7.5).round().max((96.0 * scale).round());
    let rows_min_w = if has_any_bar_row {
        pad + label_w + col_gap + min_bar_w + col_gap + pct_w + col_gap + left_part + right_w + pad
    } else {
        // Sin filas de plan: ancho holgado para las 3 líneas simples (Sesión, Hoy, Semana).
        let mut plain_w = (220.0 * scale).round();
        for l in &v.local {
            let lw = mc.measure(&l.label, &fonts.f).0;
            let tw = mc.measure(&l.total, &fonts.fb).0;
            plain_w = plain_w.max(pad + lw + col_gap * 2.0 + tw + pad);
        }
        plain_w
    };

    let mut hdr_min_w = 0.0f32;
    for (i, prov) in v.providers.iter().enumerate() {
        let logo_part = if Logo::from_name(&prov.name).is_some() {
            logo_sz + logo_gap
        } else {
            0.0
        };
        let name_w = mc.measure(&prov.name, &fonts.fb).0;
        let today_w = prov
            .today
            .as_deref()
            .map_or(0.0, |t| mc.measure(t, &fonts.fs).0);
        let right_part = if i == 0 {
            (if today_w > 0.0 { today_w + gap } else { 0.0 }) + icons_w
        } else {
            today_w
        };
        let sep = if right_part > 0.0 { col_gap } else { 0.0 };
        hdr_min_w = hdr_min_w.max(pad + logo_part + name_w + sep + right_part + pad);
    }

    let ctx_w = v
        .context
        .as_deref()
        .map_or(0.0, |t| mc.measure(t, &fonts.fs).0);
    let ft_w = mc.measure(&v.footer, &fonts.fs).0;
    let footer_min_w =
        pad + ctx_w + (if ctx_w > 0.0 { col_gap * 2.0 } else { 0.0 }) + ft_w + pad;

    // Medidas de la tabla clásica (si corresponde).
    let avg_head = lang::t("Prom", "Avg");
    let tbl_heads = ["Total", avg_head, "%", "Output", avg_head];
    let mut tbl_label_w = mc
        .measure(lang::t("Sesión", "Session"), &fonts.f)
        .0
        .max(mc.measure(lang::t("Semana", "Week"), &fonts.f).0);
    let mut tbl_col_w = mc.measure("888.8M", &fonts.f).0;
    for h_txt in tbl_heads {
        tbl_col_w = tbl_col_w.max(mc.measure(h_txt, &fonts.f).0);
    }
    for l in &v.local {
        tbl_label_w = tbl_label_w.max(mc.measure(&l.label, &fonts.f).0);
        for val in [&l.total, &l.avg, &l.pct, &l.output, &l.avg_output] {
            tbl_col_w = tbl_col_w.max(mc.measure(val, &fonts.f).0);
        }
    }
    let classic_min_w = if classic && !v.local.is_empty() {
        pad + tbl_label_w + 5.0 * (gap + tbl_col_w) + pad
    } else {
        0.0
    };

    let mut act_min_w = 0.0f32;
    for prov in &v.providers {
        if let Some(act) = prov.action {
            act_min_w = act_min_w.max(pad + mc.measure(act.label(), &fonts.fs).0 + pad);
        }
    }

    let width = rows_min_w
        .max(hdr_min_w)
        .max(footer_min_w)
        .max(classic_min_w)
        .max(act_min_w)
        .ceil();
    let content_w = width - 2.0 * pad;
    let bar_w = (content_w - label_w - pct_w - left_part - right_w - 3.0 * col_gap).max(min_bar_w);

    // --- Pasada 2: layout y dibujo de cada bloque ---
    let mut y = (10.0 * scale).round();

    for (i, prov) in v.providers.iter().enumerate() {
        if i > 0 {
            y += prov_gap;
        }

        // Cabecera del proveedor: nombre en negrita, "hoy ..." a la derecha (a la izquierda de los íconos en el primero).
        let today_right = if i == 0 {
            draw_icons(
                target.as_deref_mut(),
                icons,
                width - pad - icons_w,
                y,
                icon_w,
                header_h,
                s.pinned,
                look,
                &fonts.icon,
                hits,
            );
            width - pad - icons_w - gap
        } else {
            width - pad
        };

        if let Some(ref hint) = prov.hint {
            if !hint.is_empty() {
                hits.push(Hit {
                    rect: Rect::new(pad, y, (today_right - pad).max(0.0), header_h),
                    kind: HitKind::Hint(hint.clone()),
                });
            }
        }

        if let Some(c) = target.as_deref_mut() {
            let name_w = mc.measure(&prov.name, &fonts.fb).0;
            let name_x = if let Some(logo) = Logo::from_name(&prov.name) {
                let ly = y + ((header_h - logo_sz) / 2.0).round();
                gfx::draw_logo(c, logo, Rect::new(pad, ly, logo_sz, logo_sz), dark_bg);
                pad + logo_sz + logo_gap
            } else {
                pad
            };
            c.text(
                &prov.name,
                &fonts.fb,
                look.fg,
                Rect::new(name_x, y, name_w + 2.0, header_h),
                Align::Near,
                Align::Center,
            );
            if let Some(ref today) = prov.today {
                c.text(
                    today,
                    &fonts.fs,
                    look.dim,
                    Rect::new(pad, y, (today_right - pad).max(0.0), header_h),
                    Align::Far,
                    Align::Center,
                );
            }
        }
        y += header_h + (2.0 * scale).round();

        // Nota del proveedor y acción clicable ("Reactivar" / "Iniciar sesión"), sin recortes a ningún ancho.
        let act_gap = (8.0 * scale).round();
        let draw_action = |target: &mut Option<&mut Canvas<'_>>,
                           hits: &mut Vec<Hit>,
                           act: NeedsSession,
                           ax: f32,
                           ay: f32,
                           aw: f32| {
            hits.push(Hit {
                rect: Rect::new(ax, ay, aw, small_h),
                kind: HitKind::SessionAction(act),
            });
            if let Some(c) = target.as_deref_mut() {
                c.text(
                    act.label(),
                    &fonts.fs,
                    look.accent,
                    Rect::new(ax, ay, aw + 2.0, small_h),
                    Align::Near,
                    Align::Near,
                );
                let uw = (1.0 * scale).max(1.0);
                let uy = ay + small_h - uw * 0.5;
                c.line(ax, uy, ax + aw, uy, look.accent, uw);
            }
        };

        match (prov.note.as_deref(), prov.action) {
            (Some(note), Some(act)) => {
                let act_w = mc.measure(act.label(), &fonts.fs).0;
                let note_w = mc.measure(note, &fonts.fs).0;
                let col = if prov.warn { look.warn } else { look.dim };
                if !note.contains('\n') && note_w + act_gap + act_w <= content_w {
                    if let Some(c) = target.as_deref_mut() {
                        c.text(
                            note,
                            &fonts.fs,
                            col,
                            Rect::new(pad, y, note_w + 2.0, small_h),
                            Align::Near,
                            Align::Near,
                        );
                    }
                    draw_action(&mut target, hits, act, pad + note_w + act_gap, y, act_w);
                    y += small_h + (4.0 * scale).round();
                } else {
                    let (_, raw_h) = mc.measure_wrapped(note, &fonts.fs, content_w);
                    let max_h = note_two_h;
                    let note_h = raw_h.min(max_h).max(small_h);
                    if let Some(c) = target.as_deref_mut() {
                        let r = Rect::new(pad, y, content_w, note_h);
                        if raw_h > max_h {
                            c.clip(r);
                            c.text_wrapped(note, &fonts.fs, col, r, Align::Near, Align::Near);
                            c.unclip();
                        } else {
                            c.text_wrapped(note, &fonts.fs, col, r, Align::Near, Align::Near);
                        }
                    }
                    y += note_h + (2.0 * scale).round();
                    draw_action(&mut target, hits, act, pad, y, act_w);
                    y += small_h + (4.0 * scale).round();
                }
            }
            (Some(note), None) => {
                let (_, raw_h) = mc.measure_wrapped(note, &fonts.fs, content_w);
                let max_h = note_two_h;
                let note_h = raw_h.min(max_h).max(small_h);
                if let Some(c) = target.as_deref_mut() {
                    let col = if prov.warn { look.warn } else { look.dim };
                    let r = Rect::new(pad, y, content_w, note_h);
                    if raw_h > max_h {
                        c.clip(r);
                        c.text_wrapped(note, &fonts.fs, col, r, Align::Near, Align::Near);
                        c.unclip();
                    } else {
                        c.text_wrapped(note, &fonts.fs, col, r, Align::Near, Align::Near);
                    }
                }
                y += note_h + (4.0 * scale).round();
            }
            (None, Some(act)) => {
                let act_w = mc.measure(act.label(), &fonts.fs).0;
                draw_action(&mut target, hits, act, pad, y, act_w);
                y += small_h + (4.0 * scale).round();
            }
            (None, None) => {}
        }

        if !prov.rows.is_empty() {
            for row in &prov.rows {
                if !row.hint.is_empty() {
                    hits.push(Hit {
                        rect: Rect::new(pad, y, content_w, row_h),
                        kind: HitKind::Hint(row.hint.clone()),
                    });
                }
                if let Some(c) = target.as_deref_mut() {
                    c.text(
                        &row.label,
                        &fonts.f,
                        look.fg,
                        Rect::new(pad, y, label_w + 1.0, row_h),
                        Align::Near,
                        Align::Center,
                    );
                    let bx = pad + label_w + col_gap;
                    let by = y + ((row_h - bar_h) / 2.0).floor();
                    c.fill_rect(Rect::new(bx, by, bar_w, bar_h), look.track);
                    if let Some(p) = row.pct {
                        let frac = (p.clamp(0.0, 100.0) / 100.0) as f32;
                        let fw = (bar_w * frac).round();
                        if fw > 0.0 {
                            c.fill_rect(Rect::new(bx, by, fw, bar_h), look.bar_color(row.level));
                        }
                    }
                    let px = bx + bar_w + col_gap;
                    let pct_str = fmt_pct(row.pct);
                    c.text(
                        &pct_str,
                        &fonts.fb,
                        look.level_color(row.level),
                        Rect::new(px, y, pct_w, row_h),
                        Align::Far,
                        Align::Center,
                    );
                    let mut rx = px + pct_w + col_gap;
                    if left_w > 0.0 {
                        c.text(
                            &row.left,
                            &fonts.f,
                            look.dim,
                            Rect::new(rx, y, left_w, row_h),
                            Align::Far,
                            Align::Center,
                        );
                        rx += left_w + col_gap;
                    }
                    c.text(
                        &row_time(row),
                        &fonts.f,
                        look.dim,
                        Rect::new(rx, y, right_w, row_h),
                        Align::Far,
                        Align::Center,
                    );
                }
                y += row_h;
            }
        } else if prov.name == "Claude" && prov.note.is_none() && !classic {
            // Sin permiso de plan: 3 líneas simples (Sesión, Hoy, Semana) con los totales de local, sin barras.
            for l in &v.local {
                if !l.hint.is_empty() {
                    hits.push(Hit {
                        rect: Rect::new(pad, y, content_w, row_h),
                        kind: HitKind::Hint(l.hint.clone()),
                    });
                }
                if let Some(c) = target.as_deref_mut() {
                    c.text(
                        &l.label,
                        &fonts.f,
                        look.fg,
                        Rect::new(pad, y, content_w, row_h),
                        Align::Near,
                        Align::Center,
                    );
                    c.text(
                        &l.total,
                        &fonts.fb,
                        look.fg,
                        Rect::new(pad, y, content_w, row_h),
                        Align::Far,
                        Align::Center,
                    );
                }
                y += row_h;
            }
        }
    }

    // Estilo clásico: tabla de uso local con columnas Total, Prom, %, Output, Prom.
    if classic && !v.local.is_empty() {
        y += prov_gap;
        let cols_start = width - pad - 5.0 * tbl_col_w - 4.0 * gap;
        if let Some(c) = target.as_deref_mut() {
            for (ci, head) in tbl_heads.iter().enumerate() {
                let cx = cols_start + ci as f32 * (tbl_col_w + gap);
                c.text(
                    head,
                    &fonts.f,
                    look.dim,
                    Rect::new(cx, y, tbl_col_w, row_h),
                    Align::Far,
                    Align::Center,
                );
            }
        }
        y += row_h;
        for l in &v.local {
            if !l.hint.is_empty() {
                hits.push(Hit {
                    rect: Rect::new(pad, y, content_w, row_h),
                    kind: HitKind::Hint(l.hint.clone()),
                });
            }
            if let Some(c) = target.as_deref_mut() {
                c.text(
                    &l.label,
                    &fonts.f,
                    look.fg,
                    Rect::new(pad, y, tbl_label_w + 1.0, row_h),
                    Align::Near,
                    Align::Center,
                );
                let vals = [&l.total, &l.avg, &l.pct, &l.output, &l.avg_output];
                for (ci, val) in vals.iter().enumerate() {
                    let cx = cols_start + ci as f32 * (tbl_col_w + gap);
                    let col = if ci == 2 {
                        look.level_color(l.level)
                    } else {
                        look.fg
                    };
                    c.text(
                        val,
                        &fonts.f,
                        col,
                        Rect::new(cx, y, tbl_col_w, row_h),
                        Align::Far,
                        Align::Center,
                    );
                }
            }
            y += row_h;
        }
    }

    // Línea fina sobre el pie en color track, luego Contexto (izquierda) y act. HH:MM (derecha).
    y += (8.0 * scale).round();
    if let Some(c) = target.as_deref_mut() {
        c.line(pad, y + 0.5, width - pad, y + 0.5, look.track, 1.0);
    }
    y += (7.0 * scale).round();
    if let Some(c) = target.as_deref_mut() {
        if let Some(ref ctx) = v.context {
            c.text(
                ctx,
                &fonts.fs,
                look.dim,
                Rect::new(pad, y, content_w, small_h),
                Align::Near,
                Align::Center,
            );
        }
        c.text(
            &v.footer,
            &fonts.fs,
            look.dim,
            Rect::new(pad, y, content_w, small_h),
            Align::Far,
            Align::Center,
        );
    }
    y += small_h + (10.0 * scale).round();

    (width as i32, y.ceil() as i32)
}

#[allow(clippy::too_many_arguments)]
fn draw_icons(
    mut target: Option<&mut Canvas<'_>>,
    icons: &[(&str, HitKind)],
    start_x: f32,
    y: f32,
    icon_w: f32,
    h: f32,
    pinned: bool,
    look: &Look,
    icon_font: &Font,
    hits: &mut Vec<Hit>,
) {
    for (i, (glyph, kind)) in icons.iter().enumerate() {
        let r = Rect::new(start_x + i as f32 * icon_w, y, icon_w, h);
        hits.push(Hit {
            rect: r,
            kind: kind.clone(),
        });
        if let Some(c) = target.as_deref_mut() {
            let lit = matches!(kind, HitKind::Pin) && pinned;
            if lit {
                // Relleno del pin (U+E841) para que fijado se distinga a simple vista.
                c.text(
                    "\u{E841}",
                    icon_font,
                    look.accent,
                    r,
                    Align::Center,
                    Align::Center,
                );
            }
            c.text(
                glyph,
                icon_font,
                if lit { look.accent } else { look.dim },
                r,
                Align::Center,
                Align::Center,
            );
        }
    }
}

/// Separa la línea mini ("Claude 59% · Gemini 7%") en partes con logo cuando empieza por un proveedor conocido.
fn parse_mini_parts(text: &str) -> Vec<(Option<Logo>, &str)> {
    text.split(" · ")
        .map(|seg| {
            if let Some(rest) = seg.strip_prefix("Claude ") {
                (Some(Logo::Claude), rest)
            } else if let Some(rest) = seg.strip_prefix("Gemini ") {
                (Some(Logo::Gemini), rest)
            } else {
                (None, seg)
            }
        })
        .collect()
}

fn fmt_pct(pct: Option<f64>) -> String {
    match pct {
        Some(p) => format!("{}%", p.round() as i64),
        None => "–".to_string(),
    }
}

// --- Tooltip nativo de Win32 ---

fn create_tooltip(owner: HWND, hinst: windows_sys::Win32::Foundation::HINSTANCE) -> HWND {
    let tip = unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST,
            TOOLTIPS_CLASSW,
            ptr::null(),
            WS_POPUP | TTS_NOPREFIX | TTS_ALWAYSTIP,
            0,
            0,
            0,
            0,
            owner,
            ptr::null_mut(),
            hinst,
            ptr::null(),
        )
    };
    if tip.is_null() {
        return ptr::null_mut();
    }
    let mut empty = [0u16; 1];
    let mut ti: TTTOOLINFOW = unsafe { std::mem::zeroed() };
    ti.cbSize = std::mem::size_of::<TTTOOLINFOW>() as u32;
    ti.uFlags = TTF_IDISHWND | TTF_SUBCLASS;
    ti.hwnd = owner;
    ti.uId = owner as usize;
    ti.lpszText = empty.as_mut_ptr();
    unsafe {
        SendMessageW(tip, TTM_ADDTOOLW, 0, &ti as *const TTTOOLINFOW as LPARAM);
        SendMessageW(tip, TTM_SETMAXTIPWIDTH, 0, 420);
        SendMessageW(tip, TTM_ACTIVATE, 0, 0);
    }
    tip
}

fn set_tooltip_text(owner: HWND, tip: HWND, text: Option<&str>) {
    if tip.is_null() {
        return;
    }
    let mut wide = match text {
        Some(t) if !t.is_empty() => wide_str(OsStr::new(t)),
        _ => vec![0u16],
    };
    let mut ti: TTTOOLINFOW = unsafe { std::mem::zeroed() };
    ti.cbSize = std::mem::size_of::<TTTOOLINFOW>() as u32;
    ti.hwnd = owner;
    ti.uId = owner as usize;
    ti.lpszText = wide.as_mut_ptr();
    unsafe {
        SendMessageW(
            tip,
            TTM_UPDATETIPTEXTW,
            0,
            &ti as *const TTTOOLINFOW as LPARAM,
        );
        let active = if text.is_some_and(|t| !t.is_empty()) {
            1
        } else {
            0
        };
        SendMessageW(tip, TTM_ACTIVATE, active, 0);
    }
}

// --- Acciones de usuario (siempre sin préstamos de RefCell activos) ---

fn toggle_hidden(ask: bool) {
    let clear_hot = || {
        let stop = WIDGET.with(|w| {
            let mut borrow = w.borrow_mut();
            let st = borrow.as_mut()?;
            st.hot = None;
            st.anims = Anims::new();
            st.backbuf_dirty = true;
            let was_running = st.anim_timer;
            st.anim_timer = false;
            was_running.then_some(st.hwnd)
        });
        if let Some(h) = stop {
            unsafe {
                KillTimer(h, TIMER_ANIM);
            }
        }
    };
    let s = app::settings();
    if s.hidden {
        clear_hot();
        app::change(|x| x.hidden = false);
        show_front();
        return;
    }
    if ask && s.pinned {
        let pal = settings_ui::Palette::from_settings(&s);
        if crate::dialog::ask(hwnd(), &crate::dialog::unpin(), pal) {
            clear_hot();
            app::change(|x| {
                x.pinned = false;
                x.hidden = true;
            });
        }
        return;
    }
    clear_hot();
    app::change(|x| x.hidden = true);
}

/// Calcula el ancla del menú contextual: pegado a la tira sin taparla, o en el cursor.
fn menu_anchor(hwnd: HWND, pt: POINT, from_strip: bool) -> PopupAnchor {
    if from_strip && strip::is_shown() {
        let sr = strip::bounds();
        let bar = strip::taskbar_rect();
        let hmon = unsafe { MonitorFromRect(&sr, MONITOR_DEFAULTTONEAREST) };
        let mut mi: MONITORINFO = unsafe { std::mem::zeroed() };
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        let b = if !hmon.is_null() && unsafe { GetMonitorInfoW(hmon, &mut mi) } != 0 {
            mi.rcMonitor
        } else {
            primary_work_area()
        };
        let (_, scale) = menu::dpi_at(pt, hwnd);
        let gap = (4.0 * scale).round() as i32;
        let bar_w = bar.right - bar.left;
        let bar_h = bar.bottom - bar.top;
        let (x, y, flags) = if bar_w <= 0 || bar_h <= 0 || bar_w >= bar_h {
            if bar.top > b.top + (b.bottom - b.top) / 2 {
                (pt.x, sr.top - gap, TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_VERTICAL)
            } else {
                (pt.x, sr.bottom + gap, TPM_LEFTALIGN | TPM_TOPALIGN | TPM_VERTICAL)
            }
        } else if bar.left < b.left + (b.right - b.left) / 2 {
            (sr.right + gap, pt.y, TPM_LEFTALIGN | TPM_TOPALIGN | TPM_HORIZONTAL)
        } else {
            (sr.left - gap, pt.y, TPM_RIGHTALIGN | TPM_TOPALIGN | TPM_HORIZONTAL)
        };
        return PopupAnchor {
            x,
            y,
            flags,
            exclude: Some(sr),
        };
    }
    PopupAnchor {
        x: pt.x,
        y: pt.y,
        flags: TPM_LEFTALIGN | TPM_TOPALIGN,
        exclude: None,
    }
}

fn run_menu_action(h: HWND, action: MenuAction) {
    match action {
        MenuAction::Update => {
            version::start_update(h);
            settings_ui::open(h);
        }
        MenuAction::ReactivateSession => crate::request_reactivate(),
        MenuAction::Settings => settings_ui::open(h),
        MenuAction::Refresh => crate::request_refresh(true),
        MenuAction::TogglePin => app::change(|x| x.pinned = !x.pinned),
        MenuAction::ToggleHide => toggle_hidden(true),
        MenuAction::ToggleTaskbar => app::change(|x| x.taskbar = !x.taskbar),
        MenuAction::Close => unsafe {
            PostMessageW(h, WM_CLOSE, 0, 0);
        },
    }
}

fn open_context_menu(from_strip: bool) {
    let h = hwnd();
    if h.is_null() {
        return;
    }
    let mut pt = POINT { x: 0, y: 0 };
    unsafe {
        GetCursorPos(&mut pt);
    }
    let s = app::settings();
    let session = WIDGET.with(|w| {
        w.borrow().as_ref().and_then(|st| {
            st.view
                .as_ref()?
                .providers
                .iter()
                .find(|p| p.name == "Claude")
                .and_then(|p| p.action)
        })
    });
    let anchor = menu_anchor(h, pt, from_strip);
    let update = if app::is_bench() {
        None
    } else {
        version::available()
    };
    if let Some(action) = tray::show_context_menu(h, &s, session, update.as_deref(), anchor) {
        run_menu_action(h, action);
    }
}

// --- Procedimiento de ventana ---

unsafe extern "system" fn widget_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let tc = WIDGET.with(|w| w.borrow().as_ref().map_or(0, |st| st.taskbar_created));
    if tc != 0 && msg == tc {
        let op = TRAY.with(|t| {
            t.borrow_mut()
                .as_mut()
                .and_then(|tr| tr.plan_taskbar_created())
        });
        if op.is_some() && !tray::apply_op(op) {
            TRAY.with(|t| {
                if let Some(tr) = t.borrow_mut().as_mut() {
                    tr.mark_add_failed();
                }
            });
        }
        strip::on_taskbar_created();
        return 0;
    }

    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            let mut cr = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            GetClientRect(hwnd, &mut cr);
            let cw = (cr.right - cr.left).max(1);
            let ch = (cr.bottom - cr.top).max(1);

            let s = app::settings();
            let look = Look::from(&s);
            let card_mode = s.card_mode() && !app::is_bench();
            let anim_enabled = !app::is_bench() && anim::system_enabled();

            let (trigger_bench, timer_op) = WIDGET.with(|w| {
                let mut borrow = w.borrow_mut();
                let Some(st) = borrow.as_mut() else {
                    return (false, None);
                };
                let need_new_buf = st
                    .backbuf
                    .as_ref()
                    .is_none_or(|b| b.width() != cw || b.height() != ch);
                let mut timer_op = None;
                if need_new_buf || st.backbuf_dirty {
                    ensure_fonts(st, &s);
                    let mut bmp = if need_new_buf {
                        Bitmap::new(cw, ch)
                    } else {
                        st.backbuf.take().unwrap()
                    };
                    let mut scratch = Bitmap::new(1, 1);
                    let mc = scratch.canvas();
                    let mut c = bmp.canvas();
                    c.clear(look.bg);
                    let fonts = st.fonts.as_ref().unwrap();
                    let mut hits = Vec::new();
                    layout_and_draw(
                        Some(&mut c),
                        &mc,
                        st.view.as_ref(),
                        &s,
                        &look,
                        fonts,
                        st.scale,
                        card_mode,
                        &mut hits,
                    );
                    // Resalte suave sobre íconos y acciones tras dibujar el contenido.
                    st.anims.begin(Instant::now(), anim_enabled);
                    let radius = (5.0 * st.scale).round();
                    let dark_bg = look.bg.is_dark();
                    for hit in &hits {
                        if let Some(key) = hot_key(&hit.kind) {
                            let target = if st.hot == Some(key) { 1.0 } else { 0.0 };
                            let t = st.anims.value(key, target, FAST_MS);
                            if t > 0.0 {
                                let alpha = ((if dark_bg { 30.0 } else { 24.0 }) * t)
                                    .round()
                                    .clamp(0.0, 255.0) as u8;
                                if alpha > 0 {
                                    let overlay = if dark_bg {
                                        Color::argb(alpha, 255, 255, 255)
                                    } else {
                                        Color::argb(alpha, 0, 0, 0)
                                    };
                                    c.fill_round(hit.rect, radius, overlay, None);
                                }
                            }
                        }
                    }
                    let moving = st.anims.end();
                    drop(c);
                    st.hits = hits;
                    st.backbuf = Some(bmp);
                    st.backbuf_dirty = moving;
                    if moving && !st.anim_timer {
                        st.anim_timer = true;
                        timer_op = Some(true);
                    } else if !moving && st.anim_timer {
                        st.anim_timer = false;
                        timer_op = Some(false);
                    }
                }
                if let Some(ref bmp) = st.backbuf {
                    BitBlt(hdc, 0, 0, cw, ch, bmp.dc(), 0, 0, SRCCOPY);
                }
                let trig = if st.first_paint {
                    st.first_paint = false;
                    st.bench_cb.is_some()
                } else {
                    false
                };
                (trig, timer_op)
            });
            EndPaint(hwnd, &ps);

            match timer_op {
                Some(true) => {
                    if SetTimer(hwnd, TIMER_ANIM, FRAME_MS, None) == 0 {
                        WIDGET.with(|w| {
                            if let Some(st) = w.borrow_mut().as_mut() {
                                st.anim_timer = false;
                            }
                        });
                    }
                }
                Some(false) => {
                    KillTimer(hwnd, TIMER_ANIM);
                }
                None => {}
            }
            if trigger_bench {
                PostMessageW(hwnd, WM_APP_BENCH, 0, 0);
            }
            0
        }
        WM_APP_VIEW => {
            if lparam != 0 {
                let mut view = *Box::from_raw(lparam as *mut View);
                let quotas = std::mem::take(&mut view.quotas);
                let usage = view.usage.take();
                set_view(view);
                settings_ui::set_usage(usage);
                if !app::is_bench() {
                    check_notices(&quotas);
                    crate::ai_notice::sync_shared_if_enabled();
                }
            }
            0
        }
        WM_APP_VERSION => {
            settings_ui::sync();
            if !app::is_bench() && !crate::is_revoked() {
                // Evita mostrar el mismo globo dos veces ante mensajes reentrantes.
                if !VERSION_NOTIFYING.with(|c| c.replace(true)) {
                    struct NoticeGuard;
                    impl Drop for NoticeGuard {
                        fn drop(&mut self) {
                            VERSION_NOTIFYING.with(|c| c.set(false));
                        }
                    }
                    let _guard = NoticeGuard;
                    if let Some(ver) = version::take_notice() {
                        let title = tr!(
                            "Hay una versión nueva: {}",
                            "New version available: {}",
                            &ver
                        );
                        let text = lang::t(
                            "Haz clic para abrir Ajustes y actualizar.",
                            "Click to open Settings and update.",
                        );
                        let prev = LAST_NOTICE_VERSION.with(|c| c.replace(true));
                        if show_notice(&title, text) {
                            version::mark_notified();
                        } else {
                            LAST_NOTICE_VERSION.with(|c| c.set(prev));
                        }
                    }
                }
                if !crate::dialog::is_open() {
                    if let Some(err) = version::take_failure() {
                        let s = app::settings();
                        let pal = settings_ui::Palette::from_settings(&s);
                        let owner = settings_ui::open_hwnd().unwrap_or(hwnd);
                        if crate::dialog::ask(owner, &crate::dialog::update_failed(err), pal) {
                            settings_ui::open_releases(owner);
                        }
                    }
                }
            }
            0
        }
        WM_APP_BENCH => {
            let cb = WIDGET.with(|w| w.borrow_mut().as_mut().and_then(|st| st.bench_cb.take()));
            if let Some(f) = cb {
                f();
            }
            0
        }
        WM_APP_TRAY => {
            let ev = (lparam & 0xFFFF) as u32;
            if ev == WM_LBUTTONUP {
                show_front();
            } else if ev == NIN_BALLOONUSERCLICK {
                if LAST_NOTICE_VERSION.with(Cell::get) {
                    settings_ui::open(hwnd);
                } else {
                    show_front();
                }
            } else if ev == WM_RBUTTONUP || ev == WM_CONTEXTMENU {
                open_context_menu(false);
            }
            0
        }
        WM_LBUTTONDOWN => {
            let x = (lparam as i16) as f32;
            let y = ((lparam >> 16) as i16) as f32;
            let action = WIDGET.with(|w| {
                let borrow = w.borrow();
                let st = borrow.as_ref()?;
                st.hits
                    .iter()
                    .find(|h| !matches!(h.kind, HitKind::Hint(_)) && h.rect.contains(x, y))
                    .map(|h| h.kind.clone())
            });
            match action {
                Some(HitKind::Pin) => app::change(|s| s.pinned = !s.pinned),
                Some(HitKind::Min) => app::change(|s| s.minimized = !s.minimized),
                Some(HitKind::Hide) => toggle_hidden(true),
                Some(HitKind::Gear) => settings_ui::open(hwnd),
                // Al hacer clic en la acción no se cierra ni se arrastra la tarjeta.
                Some(HitKind::SessionAction(_)) => crate::request_reactivate(),
                _ => {
                    if !app::settings().card_mode() {
                        // Arrastre nativo por cualquier área vacía en modo flotante.
                        ReleaseCapture();
                        SendMessageW(hwnd, WM_NCLBUTTONDOWN, HTCAPTION as WPARAM, 0);
                    }
                }
            }
            0
        }
        WM_SETCURSOR => {
            if wparam == hwnd as usize && (lparam & 0xFFFF) as u32 == HTCLIENT {
                let mut pt = POINT { x: 0, y: 0 };
                let over_action = GetCursorPos(&mut pt) != 0
                    && ScreenToClient(hwnd, &mut pt) != 0
                    && WIDGET.with(|w| {
                        w.borrow().as_ref().is_some_and(|st| {
                            st.hits.iter().any(|h| {
                                matches!(h.kind, HitKind::SessionAction(_))
                                    && h.rect.contains(pt.x as f32, pt.y as f32)
                            })
                        })
                    });
                let cur = LoadCursorW(
                    ptr::null_mut(),
                    if over_action { IDC_HAND } else { IDC_ARROW },
                );
                if !cur.is_null() {
                    SetCursor(cur);
                    return 1;
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_RBUTTONUP => {
            open_context_menu(false);
            0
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
        WM_MOUSEMOVE => {
            let x = (lparam as i16) as f32;
            let y = ((lparam >> 16) as i16) as f32;
            let s = app::settings();
            let (need_track, hot_changed, tip_update) = WIDGET.with(|w| {
                let mut borrow = w.borrow_mut();
                let Some(st) = borrow.as_mut() else {
                    return (false, false, None);
                };
                let track = !st.tracking_mouse;
                st.tracking_mouse = true;

                // Los íconos tienen prioridad sobre los hints de fila o cabecera.
                let hit = st
                    .hits
                    .iter()
                    .find(|h| !matches!(h.kind, HitKind::Hint(_)) && h.rect.contains(x, y))
                    .or_else(|| st.hits.iter().find(|h| h.rect.contains(x, y)));
                let next_hot = hit.and_then(|h| hot_key(&h.kind));
                let hot_changed = next_hot != st.hot;
                if hot_changed {
                    st.hot = next_hot;
                    st.backbuf_dirty = true;
                }
                let next_hint = hit.map(|h| match &h.kind {
                    HitKind::Hint(t) => t.clone(),
                    HitKind::Pin => lang::t(
                        "Fijar o soltar encima de otras ventanas",
                        "Pin or unpin on top of other windows",
                    )
                    .to_string(),
                    HitKind::Min => {
                        if s.minimized {
                            lang::t("Restaurar", "Restore").to_string()
                        } else {
                            lang::t("Minimizar", "Minimize").to_string()
                        }
                    }
                    HitKind::Hide => {
                        if s.taskbar {
                            lang::t("Ocultar widget", "Hide widget").to_string()
                        } else {
                            lang::t("Ocultar en la bandeja", "Hide to tray").to_string()
                        }
                    }
                    HitKind::Gear => lang::t("Ajustes", "Settings").to_string(),
                    HitKind::SessionAction(act) => act.tooltip().to_string(),
                });
                if next_hint != st.last_hint {
                    st.last_hint = next_hint.clone();
                    (track, hot_changed, Some((st.tip_hwnd, next_hint)))
                } else {
                    (track, hot_changed, None)
                }
            });
            if need_track {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                TrackMouseEvent(&mut tme);
            }
            if hot_changed {
                InvalidateRect(hwnd, ptr::null(), 0);
            }
            if let Some((tip_hwnd, hint)) = tip_update {
                set_tooltip_text(hwnd, tip_hwnd, hint.as_deref());
            }
            0
        }
        WM_MOUSELEAVE => {
            let (tip_hwnd, hot_changed) = WIDGET.with(|w| {
                let mut borrow = w.borrow_mut();
                let Some(st) = borrow.as_mut() else {
                    return (None, false);
                };
                st.tracking_mouse = false;
                st.last_hint = None;
                let hot_changed = st.hot.take().is_some();
                if hot_changed {
                    st.backbuf_dirty = true;
                }
                (Some(st.tip_hwnd), hot_changed)
            });
            if hot_changed {
                InvalidateRect(hwnd, ptr::null(), 0);
            }
            if let Some(tip) = tip_hwnd {
                set_tooltip_text(hwnd, tip, None);
            }
            0
        }
        WM_ACTIVATE => {
            if (wparam & 0xFFFF) as u32 == WA_INACTIVE {
                let should_hide = WIDGET.with(|w| {
                    w.borrow()
                        .as_ref()
                        .is_some_and(|st| st.card_stuck && app::settings().card_mode())
                });
                if should_hide {
                    hide_card();
                }
            }
            0
        }
        WM_ENTERSIZEMOVE => {
            let mut r = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            if GetWindowRect(hwnd, &mut r) != 0 {
                WIDGET.with(|w| {
                    if let Some(st) = w.borrow_mut().as_mut() {
                        st.drag_from = Some((r.left, r.top));
                    }
                });
            }
            0
        }
        WM_EXITSIZEMOVE => {
            let from = WIDGET.with(|w| w.borrow_mut().as_mut().and_then(|st| st.drag_from.take()));
            if let Some((fx, fy)) = from {
                if !app::settings().card_mode() && !app::is_bench() {
                    let mut r = RECT {
                        left: 0,
                        top: 0,
                        right: 0,
                        bottom: 0,
                    };
                    if GetWindowRect(hwnd, &mut r) != 0 && (r.left != fx || r.top != fy) {
                        let mons = place::monitors();
                        if let Some(mon) = place::monitor_at(r, &mons).cloned() {
                            app::change(|x| place::remember(&mut x.positions, &mons, r, &mon));
                        }
                    }
                }
            }
            0
        }
        WM_SETTINGCHANGE => {
            if util::refresh_app_dark_mode() && app::settings().mode == "auto" {
                settings_ui::sync();
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_DISPLAYCHANGE => {
            let dragging =
                WIDGET.with(|w| w.borrow().as_ref().is_some_and(|st| st.drag_from.is_some()));
            if !app::settings().card_mode() && !app::is_bench() && !dragging {
                place_floating();
                SetTimer(hwnd, TIMER_PLACE, 1000, None);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_TIMER => {
            match wparam {
                TIMER_REFRESH => crate::request_refresh(false),
                TIMER_SAVE => {
                    KillTimer(hwnd, TIMER_SAVE);
                    app::save_settings_now();
                }
                TIMER_STRIP => strip::tick(),
                TIMER_CARD => card_tick(),
                TIMER_ANIM => {
                    // Oculta no recibe WM_PAINT: se detiene aquí para no gastar CPU.
                    let visible = IsWindowVisible(hwnd) != 0;
                    if !visible {
                        KillTimer(hwnd, TIMER_ANIM);
                    }
                    WIDGET.with(|w| {
                        if let Some(st) = w.borrow_mut().as_mut() {
                            st.backbuf_dirty = true;
                            if !visible {
                                st.anim_timer = false;
                                st.anims = Anims::new();
                            }
                        }
                    });
                    InvalidateRect(hwnd, ptr::null(), 0);
                }
                TIMER_NOTICE => {
                    KillTimer(hwnd, TIMER_NOTICE);
                    NOTICE_ON.with(|n| n.set(false));
                    update_tray_visibility();
                }
                TIMER_PLACE => {
                    KillTimer(hwnd, TIMER_PLACE);
                    let dragging = WIDGET
                        .with(|w| w.borrow().as_ref().is_some_and(|st| st.drag_from.is_some()));
                    if !app::settings().card_mode() && !app::is_bench() && !dragging {
                        place_floating();
                    }
                }
                _ => {}
            }
            0
        }
        WM_DPICHANGED => {
            let dpi = (wparam & 0xFFFF) as u32;
            if dpi > 0 {
                WIDGET.with(|w| {
                    if let Some(st) = w.borrow_mut().as_mut() {
                        st.scale = dpi as f32 / 96.0;
                        st.fonts = None;
                        st.backbuf_dirty = true;
                    }
                });
                let card_mode = app::settings().card_mode();
                if lparam != 0 && !card_mode {
                    let r = *(lparam as *const RECT);
                    SetWindowPos(
                        hwnd,
                        ptr::null_mut(),
                        r.left,
                        r.top,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
                relayout_ex(false);
                let (placed, dragging) = WIDGET.with(|w| {
                    w.borrow()
                        .as_ref()
                        .map_or((false, false), |st| (st.placed, st.drag_from.is_some()))
                });
                if !card_mode && !app::is_bench() && placed && !dragging {
                    place_floating();
                }
            }
            0
        }
        WM_ENDSESSION => {
            if wparam != 0 && !crate::is_revoked() {
                app::save_settings_now();
            }
            0
        }
        WM_POWERBROADCAST => {
            if wparam == PBT_APMRESUMEAUTOMATIC as usize || wparam == PBT_APMRESUMESUSPEND as usize
            {
                crate::request_refresh(false);
            }
            1
        }
        WM_WTSSESSION_CHANGE => {
            if wparam == WTS_SESSION_UNLOCK as usize {
                crate::request_refresh(false);
            }
            0
        }
        WM_HOTKEY => {
            match wparam {
                1 => {
                    if app::settings().card_mode() {
                        on_strip_clicked();
                    } else {
                        toggle_hidden(false);
                    }
                }
                2 => run_menu_action(hwnd, MenuAction::Refresh),
                3 => run_menu_action(hwnd, MenuAction::Settings),
                4 => run_menu_action(hwnd, MenuAction::ToggleTaskbar),
                5 => {
                    if !app::settings().card_mode() {
                        run_menu_action(hwnd, MenuAction::TogglePin);
                    }
                }
                _ => {}
            }
            0
        }
        WM_CLOSE => {
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            hotkeys::unregister_all(hwnd);
            KillTimer(hwnd, TIMER_REFRESH);
            KillTimer(hwnd, TIMER_SAVE);
            KillTimer(hwnd, TIMER_STRIP);
            KillTimer(hwnd, TIMER_CARD);
            KillTimer(hwnd, TIMER_ANIM);
            KillTimer(hwnd, TIMER_NOTICE);
            KillTimer(hwnd, TIMER_PLACE);
            WTSUnRegisterSessionNotification(hwnd);

            // Drena vistas pendientes en la cola para no fugar memoria si el worker ya las publicó.
            let mut m: windows_sys::Win32::UI::WindowsAndMessaging::MSG = std::mem::zeroed();
            while PeekMessageW(&mut m, hwnd, WM_APP_VIEW, WM_APP_VIEW, PM_REMOVE) != 0 {
                if m.lParam != 0 {
                    drop(Box::from_raw(m.lParam as *mut View));
                }
            }

            // El icono de bandeja usa este HWND: se quita antes de que la ventana deje de existir.
            let tray_op = TRAY.with(|t| t.borrow_mut().as_mut().and_then(|tr| tr.plan_visible(false)));
            tray::apply_op(tray_op);

            let tip = WIDGET.with(|w| {
                let mut borrow = w.borrow_mut();
                let st = borrow.as_mut()?;
                st.hwnd = ptr::null_mut();
                let t = st.tip_hwnd;
                st.tip_hwnd = ptr::null_mut();
                Some(t)
            });
            if let Some(t) = tip {
                if !t.is_null() {
                    DestroyWindow(t);
                }
            }
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gfx::Token;
    use crate::model::{LocalRow, Provider, Row};

    #[test]
    fn bar_color_follows_level_and_falls_back_to_bar_setting() {
        let s = Settings::default();
        let look = Look::from(&s);
        assert_eq!(look.bar_color(Level::Ok), look.bar);
        assert_eq!(look.bar_color(Level::Warn), look.warn);
        assert_eq!(look.bar_color(Level::Bad), look.bad);
        assert_eq!(look.bar_color(Level::None), look.bar);
    }

    #[test]
    fn layout_caps_note_to_two_lines_and_handles_no_plan_mode() {
        let _tok = Token::start().unwrap();
        let s = Settings::default();
        let look = Look::from(&s);
        let fonts = Fonts::build(&s.font, s.font_size, 1.0);
        let mut scratch = Bitmap::new(1, 1);
        let mc = scratch.canvas();

        let make_view = |note: Option<&str>, with_rows: bool| View {
            providers: vec![Provider {
                name: "Claude".to_string(),
                today: Some("hoy 10M".to_string()),
                rows: if with_rows {
                    vec![Row {
                        label: "5 horas".to_string(),
                        short: "5h",
                        pct: Some(50.0),
                        level: Level::Ok,
                        right: "1h 00m".to_string(),
                        left: "quedan ~10M".to_string(),
                        at: "07:00".to_string(),
                        hint: "hint".to_string(),
                    }]
                } else {
                    Vec::new()
                },
                note: note.map(|t| t.to_string()),
                warn: true,
                action: None,
                hint: Some("u@example.com".to_string()),
            }],
            local: vec![
                LocalRow {
                    label: "Sesión".to_string(),
                    total: "1M".to_string(),
                    avg: "2M".to_string(),
                    pct: "50%".to_string(),
                    level: Level::Ok,
                    output: "10K".to_string(),
                    avg_output: "20K".to_string(),
                    hint: "h1".to_string(),
                },
                LocalRow {
                    label: "Hoy".to_string(),
                    total: "10M".to_string(),
                    avg: "12M".to_string(),
                    pct: "83%".to_string(),
                    level: Level::Warn,
                    output: "100K".to_string(),
                    avg_output: "120K".to_string(),
                    hint: "h2".to_string(),
                },
                LocalRow {
                    label: "Semana".to_string(),
                    total: "80M".to_string(),
                    avg: "70M".to_string(),
                    pct: "114%".to_string(),
                    level: Level::Bad,
                    output: "500K".to_string(),
                    avg_output: "450K".to_string(),
                    hint: "h3".to_string(),
                },
            ],
            context: Some("Contexto 50K".to_string()),
            footer: "act. 12:00".to_string(),
            mini: "Claude 50%".to_string(),
            mini_pct: String::new(),
            mini_level: Level::Ok,
            tray: "Claude 50%".to_string(),
            strip: Vec::new(),
            quotas: Vec::new(),
            usage: None,
        };

        let mut hits = Vec::new();
        let v_two = make_view(
            Some("nota mediana que cabe en dos líneas como máximo dentro de la tarjeta del widget"),
            true,
        );
        let (_, h_two) =
            layout_and_draw(None, &mc, Some(&v_two), &s, &look, &fonts, 1.0, false, &mut hits);
        let v_huge = make_view(Some(&"palabra larga ".repeat(40)), true);
        let (_, h_huge) =
            layout_and_draw(None, &mc, Some(&v_huge), &s, &look, &fonts, 1.0, false, &mut hits);
        assert_eq!(h_two, h_huge, "la nota no debe crecer más allá de dos líneas");

        // Sin plan: muestra las 3 líneas de local y registra sus tooltips más los 4 íconos y el correo.
        let v_no_plan = make_view(None, false);
        let (w_np, h_np) =
            layout_and_draw(None, &mc, Some(&v_no_plan), &s, &look, &fonts, 1.0, false, &mut hits);
        assert!(w_np > 150 && h_np > 80);
        // 4 íconos + 1 cabecera + 3 líneas locales = 8 zonas activas.
        assert_eq!(hits.len(), 8);
    }

    #[test]
    fn mini_parts_split_known_names() {
        let p = parse_mini_parts("Claude 59% · Gemini –");
        assert_eq!(p, vec![(Some(Logo::Claude), "59%"), (Some(Logo::Gemini), "–")]);
        assert_eq!(parse_mini_parts("Hoy 1.2M"), vec![(None, "Hoy 1.2M")]);
    }

    #[test]
    fn session_action_fits_inline_or_wraps_without_clipping() {
        let _tok = Token::start().unwrap();
        let s = Settings::default();
        let look = Look::from(&s);
        let fonts = Fonts::build(&s.font, s.font_size, 1.0);
        let mut scratch = Bitmap::new(1, 1);
        let mc = scratch.canvas();

        // Tarjeta ancha con filas: la acción queda en la misma línea tras la nota, sin salirse del ancho.
        let wide_view = View {
            providers: vec![Provider {
                name: "Claude".to_string(),
                today: Some("hoy 10M".to_string()),
                rows: vec![Row {
                    label: "5 horas".to_string(),
                    short: "5h",
                    pct: Some(59.0),
                    level: Level::Ok,
                    right: "0h 26m".to_string(),
                    left: "quedan ~8.6M".to_string(),
                    at: "jue 02:33".to_string(),
                    hint: String::new(),
                }],
                note: Some("de hace 12 min · la sesión de Claude venció".to_string()),
                warn: true,
                action: Some(NeedsSession::Renew),
                hint: None,
            }],
            local: Vec::new(),
            context: None,
            footer: "act. 12:00".to_string(),
            mini: "Claude 59%".to_string(),
            mini_pct: String::new(),
            mini_level: Level::Ok,
            tray: "Claude 59%".to_string(),
            strip: Vec::new(),
            quotas: Vec::new(),
            usage: None,
        };
        let mut hits = Vec::new();
        let (w_wide, h_wide) =
            layout_and_draw(None, &mc, Some(&wide_view), &s, &look, &fonts, 1.0, false, &mut hits);
        let act_wide = hits
            .iter()
            .find(|h| matches!(h.kind, HitKind::SessionAction(NeedsSession::Renew)))
            .expect("debe registrar HitKind::SessionAction");
        assert!(act_wide.rect.x > 12.0, "debe ir a la derecha de la nota cuando cabe");
        assert!(act_wide.rect.right() <= w_wide as f32 - 12.0 + 0.5);
        assert!(act_wide.rect.bottom() <= h_wide as f32);

        // Tarjeta angosta sin filas: la acción baja a su propia línea corta sin recortarse.
        let narrow_view = View {
            providers: vec![Provider {
                name: "Claude".to_string(),
                today: Some("hoy 10M".to_string()),
                rows: Vec::new(),
                note: Some("Sin datos del plan: no hay sesión de Claude en este equipo.".to_string()),
                warn: true,
                action: Some(NeedsSession::Login),
                hint: None,
            }],
            local: Vec::new(),
            context: None,
            footer: "act. 12:00".to_string(),
            mini: "Hoy 10M".to_string(),
            mini_pct: String::new(),
            mini_level: Level::None,
            tray: "Hoy 10M".to_string(),
            strip: Vec::new(),
            quotas: Vec::new(),
            usage: None,
        };
        let (w_nar, h_nar) = layout_and_draw(
            None,
            &mc,
            Some(&narrow_view),
            &s,
            &look,
            &fonts,
            1.0,
            false,
            &mut hits,
        );
        let act_nar = hits
            .iter()
            .find(|h| matches!(h.kind, HitKind::SessionAction(NeedsSession::Login)))
            .expect("debe registrar HitKind::SessionAction(Login)");
        assert!((act_nar.rect.x - 12.0).abs() < 0.5, "debe bajar a su propia línea");
        assert!(act_nar.rect.right() <= w_nar as f32 - 12.0 + 0.5);
        assert!(act_nar.rect.bottom() <= h_nar as f32);
    }
}
