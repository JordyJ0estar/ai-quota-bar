// Ventana inicial de permisos con GDI+ (sustituye a los avisos consecutivos del primer inicio).
use std::cell::RefCell;
use std::ffi::OsStr;
use std::mem::{size_of, zeroed};
use std::ptr;
use std::rc::Rc;
use std::sync::Once;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, EndPaint, InvalidateRect, MonitorFromPoint, MonitorFromWindow,
    ScreenToClient, HMONITOR, MONITOR_DEFAULTTONEAREST, PAINTSTRUCT, SRCCOPY,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
    VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_LEFT, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SHIFT,
    VK_SPACE, VK_TAB, VK_UP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW,
    GetWindowLongPtrW, IsWindow, LoadCursorW, PostQuitMessage, PostThreadMessageW,
    RegisterClassExW, SetCursor, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    TranslateMessage, CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA, HTCLIENT, IDC_ARROW, IDC_HAND, MSG,
    SWP_NOACTIVATE, SWP_NOZORDER, SW_SHOWNORMAL, WM_CAPTURECHANGED, WM_CLOSE, WM_DPICHANGED,
    WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_NCDESTROY, WM_NULL, WM_PAINT, WM_SETCURSOR, WNDCLASSEXW, WS_CAPTION, WS_EX_APPWINDOW,
    WS_EX_DLGMODALFRAME, WS_EX_TOPMOST, WS_POPUP, WS_SYSMENU,
};

use crate::config::{Consent, Paths};
use crate::dialog;
use crate::gfx::{self, Align, Bitmap, Canvas, Color, Rect};
use crate::lang;
use crate::settings_ui::{
    apply_titlebar_theme, apply_window_icon, center_on_monitor, draw_button, draw_toggle, px,
    unpack_xy, Fonts, Palette,
};
use crate::setup_ui::{button_width, draw_mark, draw_primary_button};
use crate::tray::APP_NAME;
use crate::util::wide_str;

const BASE_W: f32 = 640.0;
const CLASS_NAME: &str = "AIQuotaBarConsentWindow";
const CLICK_GUARD_MS: u64 = 250;
const SCROLL_STEP_PX: f32 = 48.0;

static CLASS_REG: Once = Once::new();

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Usage,
    Account,
    Plan,
    Gemini,
    Names,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Item {
    pub kind: Kind,
    pub title: String,
    pub body: String,
}

pub(crate) struct View {
    pub items: Vec<Item>,
    pub usage: bool,
    pub account: bool,
    pub plan: bool,
    pub gemini: bool,
    pub names: bool,
}

impl View {
    /// Crea la vista inicial con todos los interruptores apagados en orden fijo.
    pub(crate) fn new(paths: &Paths, with_gemini: bool) -> Self {
        let mut items = vec![
            item_from(Kind::Usage, dialog::usage(paths)),
            item_from(Kind::Account, dialog::account()),
            item_from(Kind::Plan, dialog::plan(paths)),
        ];
        if with_gemini {
            items.push(item_from(Kind::Gemini, dialog::gemini(paths)));
        }
        items.push(item_from(Kind::Names, dialog::names()));
        Self {
            items,
            usage: false,
            account: false,
            plan: false,
            gemini: false,
            names: false,
        }
    }

    pub(crate) fn is_on(&self, kind: Kind) -> bool {
        match kind {
            Kind::Usage => self.usage,
            Kind::Account => self.account,
            Kind::Plan => self.plan,
            Kind::Gemini => self.gemini,
            Kind::Names => self.names,
        }
    }

    pub(crate) fn toggle(&mut self, kind: Kind) {
        let slot = match kind {
            Kind::Usage => &mut self.usage,
            Kind::Account => &mut self.account,
            Kind::Plan => &mut self.plan,
            Kind::Gemini => &mut self.gemini,
            Kind::Names => &mut self.names,
        };
        *slot = !*slot;
    }

    pub(crate) fn can_continue(&self) -> bool {
        self.usage
    }

    /// Convierte el estado actual a `Consent`; cualquier permiso no mostrado queda en `false`.
    pub(crate) fn to_consent(&self) -> Consent {
        let shown = |k: Kind| self.items.iter().any(|it| it.kind == k) && self.is_on(k);
        Consent {
            usage: shown(Kind::Usage),
            account: shown(Kind::Account),
            plan: shown(Kind::Plan),
            gemini: shown(Kind::Gemini),
            names: shown(Kind::Names),
            handoff: false,
            share_file: false,
        }
    }
}

fn item_from(kind: Kind, ask: dialog::Ask) -> Item {
    Item {
        kind,
        title: ask.title,
        body: ask.body,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ctrl {
    Toggle(Kind),
    Continue,
    Quit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScrollHit {
    Thumb,
    Track,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum MouseDrag {
    Press(Ctrl),
    Scroll { grab_offset: f32 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum KeyEffect {
    None,
    Redraw,
    Scroll(f32),
    Toggle(Kind),
    Finish(bool),
}

pub(crate) struct RowLayout {
    pub(crate) kind: Kind,
    pub(crate) required: bool,
    pub(crate) sep_y: f32,
    pub(crate) title_rect: Rect,
    pub(crate) tag_rect: Rect,
    pub(crate) tag_label: &'static str,
    pub(crate) toggle_rect: Rect,
    pub(crate) body_rect: Rect,
}

pub(crate) struct Layout {
    pub(crate) width: f32,
    pub(crate) height: f32,
    pub(crate) content_x: f32,
    pub(crate) content_right: f32,
    pub(crate) content_clip: Rect,
    pub(crate) max_scroll: f32,
    pub(crate) scroll: f32,
    pub(crate) scroll_thumb: Option<Rect>,
    pub(crate) scroll_track: Option<Rect>,
    pub(crate) mark_rect: Rect,
    pub(crate) title_rect: Rect,
    pub(crate) title_text: &'static str,
    pub(crate) subtitle_rect: Rect,
    pub(crate) subtitle_text: &'static str,
    pub(crate) rows: Vec<RowLayout>,
    pub(crate) footer_rect: Rect,
    pub(crate) hint_rect: Rect,
    pub(crate) hint_text: &'static str,
    pub(crate) quit_rect: Rect,
    pub(crate) quit_label: &'static str,
    pub(crate) continue_rect: Rect,
    pub(crate) continue_label: &'static str,
    pub(crate) hits: Vec<(Ctrl, Rect)>,
}

impl Layout {
    /// Resuelve qué control está bajo `(x, y)`; los interruptores solo cuentan dentro del clip.
    pub(crate) fn hit_test(&self, x: f32, y: f32) -> Option<Ctrl> {
        self.hits
            .iter()
            .find(|&&(ctrl, r)| {
                if matches!(ctrl, Ctrl::Toggle(_)) && !self.content_clip.contains(x, y) {
                    return false;
                }
                r.contains(x, y)
            })
            .map(|&(ctrl, _)| ctrl)
    }

    /// Comprueba impacto en la barra de desplazamiento con zona ampliada a los lados.
    fn scroll_hit(&self, x: f32, y: f32, k: f32) -> Option<ScrollHit> {
        let pad = px(4.0, k);
        if let Some(thumb) = self.scroll_thumb {
            let hit = Rect::new(thumb.x - pad, thumb.y, thumb.w + 2.0 * pad, thumb.h);
            if hit.contains(x, y) {
                return Some(ScrollHit::Thumb);
            }
        }
        if let Some(track) = self.scroll_track {
            let hit = Rect::new(track.x - pad, track.y, track.w + 2.0 * pad, track.h);
            if hit.contains(x, y) {
                return Some(ScrollHit::Track);
            }
        }
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReleaseAction {
    None,
    Toggle(Kind),
    Finish(bool),
}

/// Decide la acción al soltar el botón: solo actúa si se suelta sobre el mismo control pulsado.
fn release_action(pressed: Ctrl, under_pointer: Option<Ctrl>) -> ReleaseAction {
    if under_pointer != Some(pressed) {
        return ReleaseAction::None;
    }
    match pressed {
        Ctrl::Toggle(kind) => ReleaseAction::Toggle(kind),
        Ctrl::Quit => ReleaseAction::Finish(false),
        Ctrl::Continue => ReleaseAction::Finish(true),
    }
}

fn rect_inside_clip(r: Rect, clip: Rect) -> bool {
    r.x >= clip.x && r.y >= clip.y && r.right() <= clip.right() && r.bottom() <= clip.bottom()
}

/// Orden de foco por teclado: interruptores visibles, Salir y Continuar si está habilitado.
fn focus_order(view: &View) -> Vec<Ctrl> {
    let mut order: Vec<Ctrl> = view.items.iter().map(|it| Ctrl::Toggle(it.kind)).collect();
    order.push(Ctrl::Quit);
    if view.can_continue() {
        order.push(Ctrl::Continue);
    }
    order
}

fn step_focus(order: &[Ctrl], current: Ctrl, back: bool) -> Ctrl {
    let idx = order.iter().position(|&x| x == current);
    let next = match (idx, back) {
        (Some(i), false) => (i + 1) % order.len(),
        (Some(i), true) => (i + order.len() - 1) % order.len(),
        (None, false) => 0,
        (None, true) => order.len() - 1,
    };
    order[next]
}

/// Calcula el desplazamiento para que toda la fila (separador hasta fin del cuerpo) sea visible.
fn scroll_to_row(l: &Layout, kind: Kind) -> f32 {
    let Some(row) = l.rows.iter().find(|r| r.kind == kind) else {
        return l.scroll;
    };
    if l.max_scroll <= 0.0 {
        return 0.0;
    }
    let view_h = l.content_clip.h;
    let top = row.sep_y + l.scroll;
    let bottom = row.body_rect.bottom() + l.scroll;
    let next = if bottom - top >= view_h || top < l.scroll {
        // Si la fila supera el área visible o empieza por encima, alinea su parte superior.
        top
    } else if bottom > l.scroll + view_h {
        bottom - view_h
    } else {
        l.scroll
    };
    next.clamp(0.0, l.max_scroll)
}

/// Lógica pura de teclado: foco, activación, desplazamiento y guardas de repetición/apertura.
#[allow(clippy::too_many_arguments)]
fn handle_key(
    vk: u16,
    repeat: bool,
    shift: bool,
    guard_active: bool,
    view: &View,
    layout: &Layout,
    k: f32,
    focus: &mut Ctrl,
    show_focus_ring: &mut bool,
) -> KeyEffect {
    match vk {
        VK_TAB => {
            let order = focus_order(view);
            *focus = step_focus(&order, *focus, shift);
            *show_focus_ring = true;
            if let Ctrl::Toggle(kind) = *focus {
                let target = scroll_to_row(layout, kind);
                if (target - layout.scroll).abs() > 0.5 {
                    return KeyEffect::Scroll(target);
                }
            }
            KeyEffect::Redraw
        }
        VK_LEFT | VK_RIGHT => {
            if !view.can_continue() {
                return KeyEffect::None;
            }
            match *focus {
                Ctrl::Quit => {
                    *focus = Ctrl::Continue;
                    *show_focus_ring = true;
                    KeyEffect::Redraw
                }
                Ctrl::Continue => {
                    *focus = Ctrl::Quit;
                    *show_focus_ring = true;
                    KeyEffect::Redraw
                }
                Ctrl::Toggle(_) => KeyEffect::None,
            }
        }
        VK_SPACE => {
            if repeat || guard_active {
                return KeyEffect::None;
            }
            match *focus {
                Ctrl::Toggle(kind) => {
                    *show_focus_ring = true;
                    let visible = layout
                        .rows
                        .iter()
                        .find(|r| r.kind == kind)
                        .is_some_and(|r| rect_inside_clip(r.toggle_rect, layout.content_clip));
                    if !visible {
                        let target = scroll_to_row(layout, kind);
                        if (target - layout.scroll).abs() > 0.5 {
                            return KeyEffect::Scroll(target);
                        }
                    }
                    KeyEffect::Toggle(kind)
                }
                Ctrl::Quit => KeyEffect::Finish(false),
                Ctrl::Continue => {
                    if view.can_continue() {
                        KeyEffect::Finish(true)
                    } else {
                        *focus = Ctrl::Quit;
                        KeyEffect::Redraw
                    }
                }
            }
        }
        VK_RETURN => {
            if repeat || guard_active {
                return KeyEffect::None;
            }
            match *focus {
                Ctrl::Toggle(_) => KeyEffect::None,
                Ctrl::Quit => KeyEffect::Finish(false),
                Ctrl::Continue => {
                    if view.can_continue() {
                        KeyEffect::Finish(true)
                    } else {
                        KeyEffect::None
                    }
                }
            }
        }
        VK_ESCAPE => {
            if repeat {
                KeyEffect::None
            } else {
                KeyEffect::Finish(false)
            }
        }
        VK_UP | VK_DOWN | VK_PRIOR | VK_NEXT | VK_HOME | VK_END => {
            if layout.max_scroll <= 0.0 {
                return KeyEffect::None;
            }
            let step = px(SCROLL_STEP_PX, k);
            let page = (layout.content_clip.h - step).max(step);
            let next = match vk {
                VK_UP => (layout.scroll - step).clamp(0.0, layout.max_scroll),
                VK_DOWN => (layout.scroll + step).clamp(0.0, layout.max_scroll),
                VK_PRIOR => (layout.scroll - page).clamp(0.0, layout.max_scroll),
                VK_NEXT => (layout.scroll + page).clamp(0.0, layout.max_scroll),
                VK_HOME => 0.0,
                VK_END => layout.max_scroll,
                _ => layout.scroll,
            };
            if (next - layout.scroll).abs() > 0.5 {
                KeyEffect::Scroll(next)
            } else {
                KeyEffect::None
            }
        }
        _ => KeyEffect::None,
    }
}

/// Calcula posiciones, desplazamiento y áreas clicables para la ventana de permisos.
pub(crate) fn layout(
    c: &Canvas<'_>,
    fonts: &Fonts,
    k: f32,
    view: &View,
    max_w: f32,
    max_h: f32,
    scroll: f32,
) -> Layout {
    let width = px(BASE_W, k).min(max_w).max(1.0);
    let margin_x = px(28.0, k);
    let content_x = margin_x;
    let content_w = (width - 2.0 * margin_x).max(1.0);
    let content_right = content_x + content_w;

    // --- Encabezado ---
    let header_y = px(24.0, k);
    let mark_side = px(28.0, k);
    let mark_gap = px(12.0, k);
    let title_x = content_x + mark_side + mark_gap;
    let title_w = (content_right - title_x).max(px(80.0, k));
    let title_text = lang::t(
        "Elige qué puede leer AI Quota Bar",
        "Choose what AI Quota Bar can read",
    );
    let title_h = c.measure_wrapped(title_text, &fonts.title, title_w).1;
    let header_top_h = title_h.max(mark_side);

    let mark_raw = Rect::new(
        content_x,
        header_y + ((header_top_h - mark_side) / 2.0).round(),
        mark_side,
        mark_side,
    );
    let title_raw = Rect::new(
        title_x,
        header_y + ((header_top_h - title_h) / 2.0).round(),
        title_w,
        title_h,
    );

    let subtitle_text = lang::t(
        "Cada permiso se decide por separado y todos empiezan apagados. Los opcionales se pueden cambiar después en Ajustes › Permisos.",
        "Each permission is decided separately and all of them start off. The optional ones can be changed later in Settings › Permissions.",
    );
    let subtitle_y = header_y + header_top_h + px(8.0, k);
    let subtitle_h = c.measure_wrapped(subtitle_text, &fonts.body, content_w).1;
    let subtitle_raw = Rect::new(content_x, subtitle_y, content_w, subtitle_h);

    // --- Filas de permisos ---
    let row_pad = px(14.0, k);
    let toggle_w = px(42.0, k);
    let toggle_h = px(24.0, k);
    let ctrl_gap = px(12.0, k);
    let body_gap = px(6.0, k);
    let req_label = lang::t("Necesario", "Required");
    let opt_label = lang::t("Opcional", "Optional");
    let line1_sample_h = c
        .measure(gfx::line_sample(lang::current()), &fonts.row_title)
        .1;

    let mut y = subtitle_raw.bottom() + px(18.0, k);
    let mut rows_raw = Vec::with_capacity(view.items.len());
    for item in &view.items {
        let sep_y = y;
        let inner_y = sep_y + row_pad;

        let required = item.kind == Kind::Usage;
        let tag_label = if required { req_label } else { opt_label };
        let (tag_w, tag_h) = c.measure(tag_label, &fonts.small);

        let toggle_x = content_right - toggle_w;
        let tag_x = toggle_x - ctrl_gap - tag_w;
        let row_title_w = (tag_x - ctrl_gap - content_x).max(px(60.0, k));
        let row_title_h = c
            .measure_wrapped(&item.title, &fonts.row_title, row_title_w)
            .1;

        let line1_h = line1_sample_h.min(row_title_h);
        let head_line_h = line1_h.max(toggle_h).max(tag_h);
        let title_y = inner_y + ((head_line_h - line1_h) / 2.0).round();
        let line1_cy = title_y + line1_h / 2.0;
        let toggle_y = (line1_cy - toggle_h / 2.0).round();
        let tag_y = (line1_cy - tag_h / 2.0).round();

        let title_rect = Rect::new(content_x, title_y, row_title_w, row_title_h);
        let tag_rect = Rect::new(tag_x, tag_y, tag_w, tag_h);
        let toggle_rect = Rect::new(toggle_x, toggle_y, toggle_w, toggle_h);

        let head_bottom = title_rect
            .bottom()
            .max(toggle_rect.bottom())
            .max(tag_rect.bottom());
        let body_y = head_bottom + body_gap;
        let body_h = c.measure_wrapped(&item.body, &fonts.body, content_w).1;
        let body_rect = Rect::new(content_x, body_y, content_w, body_h);

        rows_raw.push(RowLayout {
            kind: item.kind,
            required,
            sep_y,
            title_rect,
            tag_rect,
            tag_label,
            toggle_rect,
            body_rect,
        });
        y = body_rect.bottom() + row_pad;
    }

    let content_h = y + px(10.0, k);

    // --- Franja de pie (altura fija aunque se oculte el aviso) ---
    let footer_pad_v = px(16.0, k);
    let btn_h = px(36.0, k);
    let btn_gap = px(8.0, k);
    let continue_label = lang::t("Continuar", "Continue");
    // Reutiliza la clave inglesa «Quit» (emparejada con «Cerrar» en otros módulos).
    let quit_label = lang::pick(("Salir", "Quit"));
    let hint_text = lang::t(
        "Para continuar, activa el permiso necesario.",
        "To continue, turn on the required permission.",
    );

    let continue_w = button_width(c, continue_label, fonts, true, k);
    let quit_w = button_width(c, quit_label, fonts, false, k);
    let continue_x = content_right - continue_w;
    let quit_x = continue_x - btn_gap - quit_w;
    let hint_gap = px(16.0, k);
    let hint_w = (quit_x - hint_gap - content_x).max(px(40.0, k));
    let hint_h = c.measure_wrapped(hint_text, &fonts.small, hint_w).1;

    let footer_h = btn_h.max(hint_h) + 2.0 * footer_pad_v;
    let natural_h = content_h + footer_h;
    let height = natural_h.min(max_h);
    let max_scroll = (natural_h - height).max(0.0);
    let scroll = scroll.clamp(0.0, max_scroll);

    let footer_y = height - footer_h;
    let footer_rect = Rect::new(0.0, footer_y, width, footer_h);
    let content_clip = Rect::new(0.0, 0.0, width, footer_y.max(0.0));

    let btn_y = footer_y + ((footer_h - btn_h) / 2.0).round();
    let continue_rect = Rect::new(continue_x, btn_y, continue_w, btn_h);
    let quit_rect = Rect::new(quit_x, btn_y, quit_w, btn_h);
    let hint_rect = Rect::new(
        content_x,
        footer_y + ((footer_h - hint_h) / 2.0).round(),
        hint_w,
        hint_h,
    );

    // --- Desplazamiento aplicado al contenido y áreas clicables ---
    let shift = |r: Rect| Rect::new(r.x, r.y - scroll, r.w, r.h);
    let mark_rect = shift(mark_raw);
    let title_rect = shift(title_raw);
    let subtitle_rect = shift(subtitle_raw);
    let mut rows = Vec::with_capacity(rows_raw.len());
    let mut hits = Vec::with_capacity(rows_raw.len() + 2);
    for r in rows_raw {
        let toggle_rect = shift(r.toggle_rect);
        hits.push((Ctrl::Toggle(r.kind), toggle_rect));
        rows.push(RowLayout {
            kind: r.kind,
            required: r.required,
            sep_y: r.sep_y - scroll,
            title_rect: shift(r.title_rect),
            tag_rect: shift(r.tag_rect),
            tag_label: r.tag_label,
            toggle_rect,
            body_rect: shift(r.body_rect),
        });
    }
    hits.push((Ctrl::Quit, quit_rect));
    if view.can_continue() {
        hits.push((Ctrl::Continue, continue_rect));
    }

    // Barra de desplazamiento fina a la derecha solo sobre el área de contenido.
    let (scroll_track, scroll_thumb) = if max_scroll > 0.0 {
        let track_w = px(6.0, k);
        let pad_v = px(8.0, k);
        let view_h = content_clip.h;
        let track = Rect::new(
            width - track_w - px(4.0, k),
            pad_v,
            track_w,
            (view_h - 2.0 * pad_v).max(px(24.0, k)),
        );
        let ratio = (view_h / content_h).clamp(0.08, 1.0);
        let thumb_h = (track.h * ratio).max(px(28.0, k)).min(track.h);
        let avail = (track.h - thumb_h).max(0.0);
        let frac = (scroll / max_scroll).clamp(0.0, 1.0);
        let thumb = Rect::new(track.x, track.y + avail * frac, track.w, thumb_h);
        (Some(track), Some(thumb))
    } else {
        (None, None)
    };

    Layout {
        width,
        height,
        content_x,
        content_right,
        content_clip,
        max_scroll,
        scroll,
        scroll_thumb,
        scroll_track,
        mark_rect,
        title_rect,
        title_text,
        subtitle_rect,
        subtitle_text,
        rows,
        footer_rect,
        hint_rect,
        hint_text,
        quit_rect,
        quit_label,
        continue_rect,
        continue_label,
        hits,
    }
}

/// Dibuja el botón principal deshabilitado (sin hover, pulsación ni foco).
fn draw_disabled_primary_button(
    c: &mut Canvas<'_>,
    r: Rect,
    label: &str,
    fonts: &Fonts,
    palette: Palette,
    k: f32,
) {
    let mut bp = palette;
    bp.ctrl = palette.line;
    bp.line = palette.line;
    bp.text = palette.muted;
    draw_button(
        c,
        r,
        label,
        None,
        &fonts.row_title,
        &fonts.glyph,
        bp,
        k,
        false,
        false,
        0.0,
        0.0,
        false,
    );
}

/// Pinta la ventana de permisos con recorte en el área desplazable, barra lateral y pie fijo.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint(
    c: &mut Canvas<'_>,
    l: &Layout,
    view: &View,
    fonts: &Fonts,
    palette: Palette,
    k: f32,
    hover: Option<Ctrl>,
    pressed: Option<Ctrl>,
    focus: Option<Ctrl>,
) {
    c.clear(palette.bg);

    // --- Área desplazable ---
    c.clip(l.content_clip);

    draw_mark(c, l.mark_rect, 1.0);
    // draw_mark llama a unclip() internamente; restauramos el recorte del contenido.
    c.clip(l.content_clip);
    c.text_wrapped(
        l.title_text,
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
    c.text_wrapped(
        l.subtitle_text,
        &fonts.body,
        palette.muted,
        Rect::new(
            l.subtitle_rect.x,
            l.subtitle_rect.y,
            l.subtitle_rect.w,
            l.subtitle_rect.h + 2.0,
        ),
        Align::Near,
        Align::Near,
    );

    let body_col = Color::mix(palette.text, palette.muted, 0.15);
    for (row, item) in l.rows.iter().zip(&view.items) {
        c.line(
            l.content_x,
            row.sep_y + 0.5,
            l.content_right,
            row.sep_y + 0.5,
            palette.line,
            1.0,
        );
        c.text_wrapped(
            &item.title,
            &fonts.row_title,
            palette.text,
            Rect::new(
                row.title_rect.x,
                row.title_rect.y,
                row.title_rect.w,
                row.title_rect.h + 2.0,
            ),
            Align::Near,
            Align::Near,
        );
        let tag_col = if row.required {
            palette.accent
        } else {
            palette.muted
        };
        c.text(
            row.tag_label,
            &fonts.small,
            tag_col,
            Rect::new(
                row.tag_rect.x,
                row.tag_rect.y,
                row.tag_rect.w + 1.0,
                row.tag_rect.h + 2.0,
            ),
            Align::Far,
            Align::Near,
        );

        let ctrl = Ctrl::Toggle(row.kind);
        draw_toggle(
            c,
            row.toggle_rect,
            if view.is_on(row.kind) { 1.0 } else { 0.0 },
            true,
            if hover == Some(ctrl) { 1.0 } else { 0.0 },
            palette,
            k,
            focus == Some(ctrl),
        );

        c.text_wrapped(
            &item.body,
            &fonts.body,
            body_col,
            Rect::new(
                row.body_rect.x,
                row.body_rect.y,
                row.body_rect.w,
                row.body_rect.h + 2.0,
            ),
            Align::Near,
            Align::Near,
        );
    }

    c.unclip();

    // --- Barra de desplazamiento ---
    if let Some(thumb) = l.scroll_thumb {
        c.fill_round(thumb, thumb.w / 2.0, palette.off, None);
    }

    // --- Pie fijo ---
    c.fill_rect(l.footer_rect, palette.side);
    c.line(
        0.0,
        l.footer_rect.y + 0.5,
        l.width,
        l.footer_rect.y + 0.5,
        palette.line,
        1.0,
    );

    if !view.can_continue() {
        c.text_wrapped(
            l.hint_text,
            &fonts.small,
            palette.muted,
            Rect::new(
                l.hint_rect.x,
                l.hint_rect.y,
                l.hint_rect.w,
                l.hint_rect.h + 2.0,
            ),
            Align::Near,
            Align::Near,
        );
    }

    draw_button(
        c,
        l.quit_rect,
        l.quit_label,
        None,
        &fonts.body,
        &fonts.glyph,
        palette,
        k,
        false,
        false,
        if hover == Some(Ctrl::Quit) { 1.0 } else { 0.0 },
        if pressed == Some(Ctrl::Quit) {
            1.0
        } else {
            0.0
        },
        focus == Some(Ctrl::Quit),
    );

    if view.can_continue() {
        draw_primary_button(
            c,
            l.continue_rect,
            l.continue_label,
            fonts,
            palette,
            k,
            false,
            if hover == Some(Ctrl::Continue) {
                1.0
            } else {
                0.0
            },
            if pressed == Some(Ctrl::Continue) {
                1.0
            } else {
                0.0
            },
            focus == Some(Ctrl::Continue),
        );
    } else {
        draw_disabled_primary_button(c, l.continue_rect, l.continue_label, fonts, palette, k);
    }
}

#[cfg(test)]
/// Renderiza la ventana de permisos en memoria con el tamaño calculado por `layout`.
fn render_with_focus(
    view: &View,
    dark: bool,
    k: f32,
    max_w: f32,
    max_h: f32,
    scroll: f32,
    focus: Option<Ctrl>,
) -> Bitmap {
    let palette = crate::setup_ui::palette(dark);
    let fonts = Fonts::new(k, "Segoe UI");
    let mut scratch = Bitmap::new(1, 1);
    let l = {
        let sc = scratch.canvas();
        layout(&sc, &fonts, k, view, max_w, max_h, scroll)
    };
    let mut bmp = Bitmap::new(l.width.ceil() as i32, l.height.ceil() as i32);
    {
        let mut c = bmp.canvas();
        paint(&mut c, &l, view, &fonts, palette, k, None, None, focus);
    }
    bmp
}

// --- Ventana modal Win32 ---

struct ConsentState {
    view: View,
    palette: Palette,
    scale: f32,
    fonts: Fonts,
    max_w: f32,
    max_h: f32,
    scroll: f32,
    layout: Layout,
    backbuf: Bitmap,
    dirty: bool,
    style: u32,
    ex_style: u32,
    hover: Option<Ctrl>,
    hover_scroll: bool,
    drag: Option<MouseDrag>,
    focus: Ctrl,
    show_focus_ring: bool,
    tracking_mouse: bool,
    shown_at: Instant,
    result: Rc<RefCell<Option<Option<Consent>>>>,
}

impl ConsentState {
    fn relayout(&mut self) {
        let mut scratch = Bitmap::new(1, 1);
        let sc = scratch.canvas();
        let l = layout(
            &sc,
            &self.fonts,
            self.scale,
            &self.view,
            self.max_w,
            self.max_h,
            self.scroll,
        );
        self.scroll = l.scroll;
        self.layout = l;
        self.dirty = true;
    }

    fn toggle_kind(&mut self, kind: Kind) {
        self.view.toggle(kind);
        if !self.view.can_continue() && self.focus == Ctrl::Continue {
            self.focus = Ctrl::Quit;
        }
        self.relayout();
    }

    fn finish(&self, accept: bool) {
        if accept && !self.view.can_continue() {
            return;
        }
        let mut res = self.result.borrow_mut();
        if res.is_none() {
            *res = Some(if accept {
                Some(self.view.to_consent())
            } else {
                None
            });
            drop(res);
            // Despierta GetMessageW si el cierre ocurrió durante un mensaje enviado.
            unsafe {
                PostThreadMessageW(GetCurrentThreadId(), WM_NULL, 0, 0);
            }
        }
    }

    fn rescale(&mut self, new_scale: f32, mon: HMONITOR, dpi: u32) -> (i32, i32) {
        self.scale = new_scale;
        self.fonts = Fonts::new(new_scale, "Segoe UI");
        let (mw, mh) = max_client_size(mon, self.style, self.ex_style, dpi);
        self.max_w = mw;
        self.max_h = mh;
        let mut scratch = Bitmap::new(1, 1);
        let l = {
            let sc = scratch.canvas();
            layout(
                &sc,
                &self.fonts,
                new_scale,
                &self.view,
                self.max_w,
                self.max_h,
                self.scroll,
            )
        };
        let cw = l.width.ceil() as i32;
        let ch = l.height.ceil() as i32;
        self.scroll = l.scroll;
        self.layout = l;
        self.backbuf = Bitmap::new(cw, ch);
        self.dirty = true;
        dialog::outer_size(cw, ch, self.style, self.ex_style, dpi)
    }

    fn update_hover_at(&mut self, x: f32, y: f32) {
        let hs = self.layout.scroll_hit(x, y, self.scale).is_some();
        let hit = if hs { None } else { self.layout.hit_test(x, y) };
        self.hover_scroll = hs;
        if self.hover != hit {
            self.hover = hit;
            self.dirty = true;
        }
    }
}

fn max_client_size(mon: HMONITOR, style: u32, ex_style: u32, dpi: u32) -> (f32, f32) {
    let (nc_w, nc_h) = dialog::outer_size(0, 0, style, ex_style, dpi);
    if let Some(wa) = dialog::monitor_work_area(mon) {
        let mw = ((wa.right - wa.left) - nc_w).max(200) as f32;
        let mh = ((wa.bottom - wa.top) - nc_h).max(200) as f32;
        (mw, mh)
    } else {
        (4000.0, 4000.0)
    }
}

fn register_class(hinst: *mut core::ffi::c_void) {
    CLASS_REG.call_once(|| {
        let cls_w = wide_str(OsStr::new(CLASS_NAME));
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(consent_wnd_proc),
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

/// Muestra la ventana modal de permisos del primer inicio; devuelve `Some(Consent)` solo al continuar.
pub(crate) fn run(paths: &Paths, with_gemini: bool, palette: Palette) -> Option<Consent> {
    let mut pt: POINT = unsafe { zeroed() };
    let hmon = unsafe {
        GetCursorPos(&mut pt);
        MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST)
    };

    let style = WS_POPUP | WS_CAPTION | WS_SYSMENU;
    let ex_style = WS_EX_TOPMOST | WS_EX_DLGMODALFRAME | WS_EX_APPWINDOW;
    let scale = dialog::monitor_scale(hmon, ptr::null_mut());
    let init_dpi = (scale * 96.0).round().max(48.0) as u32;
    let (max_w, max_h) = max_client_size(hmon, style, ex_style, init_dpi);

    let view = View::new(paths, with_gemini);
    let fonts = Fonts::new(scale, "Segoe UI");
    let mut scratch = Bitmap::new(1, 1);
    let l = {
        let sc = scratch.canvas();
        let (mw, mh) = sc.measure("A", &fonts.body);
        // Sin GDI+ activo nunca se abre una ventana vacía ni se conceden permisos.
        if mw <= 0.0 || mh <= 0.0 {
            return None;
        }
        layout(&sc, &fonts, scale, &view, max_w, max_h, 0.0)
    };

    let cw = l.width.ceil() as i32;
    let ch = l.height.ceil() as i32;
    let (win_w, win_h) = dialog::outer_size(cw, ch, style, ex_style, init_dpi);
    let (x, y) = dialog::place_on_monitor(hmon, ptr::null_mut(), win_w, win_h);

    let result = Rc::new(RefCell::new(None::<Option<Consent>>));
    let mut state = Box::new(ConsentState {
        view,
        palette,
        scale,
        fonts,
        max_w,
        max_h,
        scroll: l.scroll,
        layout: l,
        backbuf: Bitmap::new(cw, ch),
        dirty: true,
        style,
        ex_style,
        hover: None,
        hover_scroll: false,
        drag: None,
        focus: Ctrl::Toggle(Kind::Usage),
        show_focus_ring: false,
        tracking_mouse: false,
        shown_at: Instant::now(),
        result: Rc::clone(&result),
    });

    let hinst = unsafe { GetModuleHandleW(ptr::null()) };
    register_class(hinst);
    let cls_w = wide_str(OsStr::new(CLASS_NAME));
    let title_w = wide_str(OsStr::new(APP_NAME));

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
            ptr::null_mut(),
            ptr::null_mut(),
            hinst,
            ptr::null(),
        )
    };
    if hwnd.is_null() {
        return None;
    }

    let real_dpi = unsafe { GetDpiForWindow(hwnd) };
    if real_dpi > 0 && real_dpi != init_dpi {
        let mon_now = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
        let (rw, rh) = state.rescale(real_dpi as f32 / 96.0, mon_now, real_dpi);
        let (rx, ry) = dialog::place_on_monitor(mon_now, ptr::null_mut(), rw, rh);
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
    dialog::blend_caption(hwnd, palette);
    apply_window_icon(hwnd, ptr::null_mut(), hinst);

    state.shown_at = Instant::now();
    // A partir de aquí `hwnd` es dueño del estado y solo `WM_NCDESTROY` lo libera.
    let raw_state = Box::into_raw(state);
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, raw_state as isize);
    }

    unsafe {
        ShowWindow(hwnd, SW_SHOWNORMAL);
        SetForegroundWindow(hwnd);
        SetFocus(hwnd);
    }

    // Bucle modal propio: termina al continuar, salir, cerrarse o llegar WM_QUIT.
    let mut msg: MSG = unsafe { zeroed() };
    while result.borrow().is_none() {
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
            *result.borrow_mut() = Some(None);
            break;
        }
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    if unsafe { IsWindow(hwnd) } != 0 {
        unsafe {
            DestroyWindow(hwnd);
        }
    }

    let out = result.borrow_mut().take().flatten();
    out
}

unsafe extern "system" fn consent_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_ERASEBKGND {
        return 1;
    }

    let raw = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut ConsentState;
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
                        let press = match st.drag {
                            Some(MouseDrag::Press(ctrl)) if st.hover == Some(ctrl) => Some(ctrl),
                            _ => None,
                        };
                        let foc = if st.show_focus_ring {
                            Some(st.focus)
                        } else {
                            None
                        };
                        let mut c = st.backbuf.canvas();
                        paint(
                            &mut c, &st.layout, &st.view, &st.fonts, st.palette, st.scale,
                            st.hover, press, foc,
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
                let redraw = match st.drag {
                    Some(MouseDrag::Scroll { grab_offset }) => {
                        if let (Some(tr), Some(th)) =
                            (st.layout.scroll_track, st.layout.scroll_thumb)
                        {
                            let avail = (tr.h - th.h).max(1.0);
                            let frac = ((y - grab_offset - tr.y) / avail).clamp(0.0, 1.0);
                            let next = frac * st.layout.max_scroll;
                            if (next - st.scroll).abs() > 0.5 {
                                st.scroll = next;
                                st.relayout();
                                true
                            } else {
                                false
                            }
                        } else {
                            false
                        }
                    }
                    _ => {
                        let prev = st.hover;
                        st.update_hover_at(x, y);
                        st.hover != prev
                    }
                };
                (track, redraw)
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
                st.hover_scroll = false;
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
                } else {
                    let had_ring = st.show_focus_ring;
                    st.show_focus_ring = false;
                    match st.layout.scroll_hit(x, y, st.scale) {
                        Some(ScrollHit::Thumb) => {
                            let offset = st.layout.scroll_thumb.map(|t| y - t.y).unwrap_or(0.0);
                            st.drag = Some(MouseDrag::Scroll {
                                grab_offset: offset,
                            });
                            if had_ring {
                                st.dirty = true;
                            }
                            (true, had_ring)
                        }
                        Some(ScrollHit::Track) => {
                            if let (Some(tr), Some(th)) =
                                (st.layout.scroll_track, st.layout.scroll_thumb)
                            {
                                let avail = (tr.h - th.h).max(1.0);
                                let frac = ((y - th.h / 2.0 - tr.y) / avail).clamp(0.0, 1.0);
                                st.scroll = frac * st.layout.max_scroll;
                                st.relayout();
                                let offset = st.layout.scroll_thumb.map(|t| y - t.y).unwrap_or(0.0);
                                st.drag = Some(MouseDrag::Scroll {
                                    grab_offset: offset,
                                });
                                (true, true)
                            } else {
                                (false, had_ring)
                            }
                        }
                        None => {
                            if let Some(hit) = st.layout.hit_test(x, y) {
                                st.focus = hit;
                                st.drag = Some(MouseDrag::Press(hit));
                                st.hover = Some(hit);
                                st.dirty = true;
                                (true, true)
                            } else {
                                if had_ring {
                                    st.dirty = true;
                                }
                                (false, had_ring)
                            }
                        }
                    }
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
                if let Some(drag) = st.drag.take() {
                    st.update_hover_at(x, y);
                    st.dirty = true;
                    if let MouseDrag::Press(pressed) = drag {
                        match release_action(pressed, st.hover) {
                            ReleaseAction::None => {}
                            ReleaseAction::Toggle(kind) => {
                                st.toggle_kind(kind);
                                st.update_hover_at(x, y);
                            }
                            ReleaseAction::Finish(ok) => st.finish(ok),
                        }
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
                let had = st.drag.take().is_some();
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
        WM_MOUSEWHEEL => {
            let delta = ((wparam >> 16) as u16) as i16;
            let (release_cap, need_redraw) = {
                let st = &mut *raw;
                if st.layout.max_scroll <= 0.0 {
                    (false, false)
                } else {
                    let step = (delta as f32 / 120.0) * px(SCROLL_STEP_PX, st.scale);
                    let next = (st.scroll - step).clamp(0.0, st.layout.max_scroll);
                    if (next - st.scroll).abs() > 0.5 {
                        st.scroll = next;
                        st.relayout();
                        // Si había un control pulsado, la rueda cancela esa pulsación.
                        let cancelled = matches!(st.drag, Some(MouseDrag::Press(_)));
                        if cancelled {
                            st.drag = None;
                        }
                        let mut pt: POINT = zeroed();
                        if GetCursorPos(&mut pt) != 0 && ScreenToClient(hwnd, &mut pt) != 0 {
                            st.update_hover_at(pt.x as f32, pt.y as f32);
                        } else {
                            st.hover_scroll = false;
                            st.hover = None;
                        }
                        (cancelled, true)
                    } else {
                        (false, false)
                    }
                }
            };
            if release_cap {
                ReleaseCapture();
            }
            if need_redraw {
                InvalidateRect(hwnd, ptr::null(), 0);
            }
            0
        }
        WM_SETCURSOR => {
            if wparam == hwnd as usize && (lparam & 0xFFFF) as u32 == HTCLIENT {
                let st = &*raw;
                let hand = st.hover.is_some()
                    || st.hover_scroll
                    || matches!(st.drag, Some(MouseDrag::Scroll { .. }));
                let cur = LoadCursorW(ptr::null_mut(), if hand { IDC_HAND } else { IDC_ARROW });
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
            let shift = (GetKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0;
            let need_redraw = {
                let st = &mut *raw;
                let guard = st.shown_at.elapsed() < Duration::from_millis(CLICK_GUARD_MS);
                let eff = handle_key(
                    vk,
                    repeat,
                    shift,
                    guard,
                    &st.view,
                    &st.layout,
                    st.scale,
                    &mut st.focus,
                    &mut st.show_focus_ring,
                );
                match eff {
                    KeyEffect::None => false,
                    KeyEffect::Redraw => {
                        st.dirty = true;
                        true
                    }
                    KeyEffect::Scroll(next) => {
                        st.scroll = next;
                        st.relayout();
                        true
                    }
                    KeyEffect::Toggle(kind) => {
                        st.toggle_kind(kind);
                        true
                    }
                    KeyEffect::Finish(ok) => {
                        st.finish(ok);
                        false
                    }
                }
            };
            if need_redraw {
                InvalidateRect(hwnd, ptr::null(), 0);
            }
            0
        }
        WM_DPICHANGED => {
            let new_dpi = ((wparam & 0xFFFF) as u32).max(48);
            let suggested = lparam as *const RECT;
            let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            let (win_w, win_h) = {
                let st = &mut *raw;
                st.rescale((new_dpi as f32 / 96.0).max(0.5), mon, new_dpi)
            };
            let (sx, sy) = if !suggested.is_null() {
                ((*suggested).left, (*suggested).top)
            } else {
                center_on_monitor(hwnd, win_w, win_h)
            };
            let (x, y) = match dialog::monitor_work_area(mon) {
                Some(wa) => dialog::clamp_to_work_area(sx, sy, win_w, win_h, wa),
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

    fn assert_layout_ok(tag: &str, view: &View, k: f32) {
        let fonts = Fonts::new(k, "Segoe UI");
        let mut scratch = Bitmap::new(1, 1);
        let c = scratch.canvas();

        let max_w = 4000.0;
        let max_h = 4000.0;
        let l = layout(&c, &fonts, k, view, max_w, max_h, 0.0);

        assert!(l.width <= max_w + 0.5, "{tag} (k={k}): ancho > max_w");
        assert!(l.height <= max_h + 0.5, "{tag} (k={k}): alto > max_h");
        assert_eq!(l.max_scroll, 0.0, "{tag} (k={k}): no debe hacer scroll");
        assert!(l.scroll_track.is_none() && l.scroll_thumb.is_none());

        // Encabezado sin solapes y texto completo.
        assert!(
            l.mark_rect.right() <= l.title_rect.x + 0.5,
            "{tag} (k={k}): marca tapa título"
        );
        assert!(
            l.mark_rect.bottom().max(l.title_rect.bottom()) <= l.subtitle_rect.y + 0.5,
            "{tag} (k={k}): encabezado tapa subtítulo"
        );
        assert!(
            c.measure_wrapped(l.title_text, &fonts.title, l.title_rect.w)
                .1
                <= l.title_rect.h + 0.5,
            "{tag} (k={k}): título recortado"
        );
        assert!(
            c.measure_wrapped(l.subtitle_text, &fonts.body, l.subtitle_rect.w)
                .1
                <= l.subtitle_rect.h + 0.5,
            "{tag} (k={k}): subtítulo recortado"
        );

        // Filas: sin solapes entre título, etiqueta, interruptor, cuerpo y fila siguiente.
        assert_eq!(l.rows.len(), view.items.len());
        if let Some(first) = l.rows.first() {
            assert!(
                l.subtitle_rect.bottom() <= first.sep_y + 0.5,
                "{tag} (k={k}): subtítulo pisa primera fila"
            );
        }
        for (idx, (row, item)) in l.rows.iter().zip(&view.items).enumerate() {
            assert!(
                row.title_rect.right() <= row.tag_rect.x + 0.5,
                "{tag} (k={k}) fila {idx}: título tapa etiqueta"
            );
            assert!(
                row.tag_rect.right() <= row.toggle_rect.x + 0.5,
                "{tag} (k={k}) fila {idx}: etiqueta tapa interruptor"
            );
            assert!(
                row.toggle_rect.right() <= l.content_right + 0.5,
                "{tag} (k={k}) fila {idx}: interruptor fuera de margen"
            );
            let head_bottom = row
                .title_rect
                .bottom()
                .max(row.tag_rect.bottom())
                .max(row.toggle_rect.bottom());
            assert!(
                head_bottom <= row.body_rect.y + 0.5,
                "{tag} (k={k}) fila {idx}: cabecera de fila pisa cuerpo"
            );
            assert!(
                c.measure_wrapped(&item.title, &fonts.row_title, row.title_rect.w)
                    .1
                    <= row.title_rect.h + 0.5,
                "{tag} (k={k}) fila {idx}: título de fila recortado"
            );
            assert!(
                c.measure_wrapped(&item.body, &fonts.body, row.body_rect.w)
                    .1
                    <= row.body_rect.h + 0.5,
                "{tag} (k={k}) fila {idx}: cuerpo de fila recortado"
            );
            if let Some(next) = l.rows.get(idx + 1) {
                assert!(
                    row.body_rect.bottom() <= next.sep_y + 0.5,
                    "{tag} (k={k}) fila {idx}: cuerpo pisa siguiente fila"
                );
            }
        }
        if let Some(last) = l.rows.last() {
            assert!(
                last.body_rect.bottom() <= l.footer_rect.y + 0.5,
                "{tag} (k={k}): último cuerpo ({}) pisa el pie ({})",
                last.body_rect.bottom(),
                l.footer_rect.y
            );
        }

        // Pie: aviso completo y botones sin recorte ni solape.
        assert!(
            l.hint_rect.right() <= l.quit_rect.x + 0.5,
            "{tag} (k={k}): aviso del pie pisa Salir"
        );
        assert!(
            l.hint_rect.y >= l.footer_rect.y - 0.5
                && l.hint_rect.bottom() <= l.footer_rect.bottom() + 0.5,
            "{tag} (k={k}): aviso fuera del pie"
        );
        assert!(
            c.measure_wrapped(l.hint_text, &fonts.small, l.hint_rect.w)
                .1
                <= l.hint_rect.h + 0.5,
            "{tag} (k={k}): aviso del pie recortado"
        );
        assert!(
            l.quit_rect.right() <= l.continue_rect.x + 0.5,
            "{tag} (k={k}): botones del pie solapados"
        );
        for (name, r, lbl, primary) in [
            ("continue", l.continue_rect, l.continue_label, true),
            ("quit", l.quit_rect, l.quit_label, false),
        ] {
            assert!(
                r.x >= l.content_x - 0.5 && r.right() <= l.content_right + 0.5,
                "{tag} (k={k}): botón {name} fuera de márgenes ({:?})",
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

        // Alto reducido: requiere scroll y al final el último cuerpo queda sobre el pie.
        let low_h = 420.0 * k;
        let l_low = layout(&c, &fonts, k, view, max_w, low_h, 0.0);
        assert!(l_low.height <= low_h + 0.5, "{tag} (k={k}): alto > low_h");
        assert!(
            l_low.max_scroll > 0.0,
            "{tag} (k={k}): debe requerir scroll con max_h={low_h}"
        );
        assert!(l_low.scroll_track.is_some() && l_low.scroll_thumb.is_some());

        let l_end = layout(&c, &fonts, k, view, max_w, low_h, l_low.max_scroll);
        assert!(l_end.height <= low_h + 0.5);
        if let Some(last) = l_end.rows.last() {
            assert!(
                last.body_rect.bottom() <= l_end.footer_rect.y + 0.5,
                "{tag} (k={k}): al final del scroll el último cuerpo ({}) pisa el pie ({})",
                last.body_rect.bottom(),
                l_end.footer_rect.y
            );
        }

        // Ancho máximo restringido nunca se supera.
        let narrow_w = px(480.0, k);
        let l_narrow = layout(&c, &fonts, k, view, narrow_w, max_h, 0.0);
        assert!(
            l_narrow.width <= narrow_w + 0.5,
            "{tag} (k={k}): ancho ({}) > narrow_w ({narrow_w})",
            l_narrow.width
        );
    }

    #[test]
    fn layout_fits() {
        let _token = gfx::Token::start().expect("GDI+ debe iniciar");
        let paths = sample_paths();
        for k in [1.0f32, 1.5f32, 2.0f32] {
            for with_gemini in [false, true] {
                let view = View::new(&paths, with_gemini);
                let tag = format!("g={with_gemini}");
                assert_layout_ok(&tag, &view, k);
            }
        }
    }

    #[test]
    fn starts_all_off() {
        let _token = gfx::Token::start().expect("GDI+ debe iniciar");
        let paths = sample_paths();
        let mut view = View::new(&paths, true);
        let all_kinds = [
            Kind::Usage,
            Kind::Account,
            Kind::Plan,
            Kind::Gemini,
            Kind::Names,
        ];
        assert_eq!(view.items.len(), 5);
        for &kind in &all_kinds {
            assert!(!view.is_on(kind), "{kind:?} debe empezar apagado");
        }
        assert!(!view.can_continue());

        let fonts = Fonts::new(1.0, "Segoe UI");
        let mut scratch = Bitmap::new(1, 1);
        let c = scratch.canvas();

        let l_off = layout(&c, &fonts, 1.0, &view, 4000.0, 4000.0, 0.0);
        assert!(
            !l_off.hits.iter().any(|(ctrl, _)| *ctrl == Ctrl::Continue),
            "Continuar no debe estar en hits si el permiso necesario está apagado"
        );
        assert!(l_off.hits.iter().any(|(ctrl, _)| *ctrl == Ctrl::Quit));

        view.toggle(Kind::Usage);
        assert!(view.is_on(Kind::Usage));
        assert!(view.can_continue());
        for &kind in &[Kind::Account, Kind::Plan, Kind::Gemini, Kind::Names] {
            assert!(!view.is_on(kind), "{kind:?} debe seguir apagado");
        }

        let l_on = layout(&c, &fonts, 1.0, &view, 4000.0, 4000.0, 0.0);
        assert!(
            l_on.hits.iter().any(|(ctrl, _)| *ctrl == Ctrl::Continue),
            "Continuar debe estar en hits al activar el permiso necesario"
        );
        assert_eq!(l_off.height, l_on.height);
        assert_eq!(l_off.footer_rect, l_on.footer_rect);

        // Un interruptor fuera del clip de contenido no debe recibir clics.
        let l_low = layout(&c, &fonts, 1.0, &view, 4000.0, 420.0, 0.0);
        let last_toggle = l_low.rows.last().unwrap().toggle_rect;
        assert!(last_toggle.y >= l_low.content_clip.bottom());
        assert_ne!(
            l_low.hit_test(last_toggle.x + 2.0, last_toggle.y + 2.0),
            Some(Ctrl::Toggle(Kind::Names))
        );
    }

    #[test]
    fn keyboard_focus_and_rules() {
        let _token = gfx::Token::start().expect("GDI+ debe iniciar");
        let paths = sample_paths();
        let fonts = Fonts::new(1.0, "Segoe UI");
        let mut scratch = Bitmap::new(1, 1);
        let c = scratch.canvas();

        // Orden de foco con y sin Gemini, con uso apagado y encendido.
        let mut v_full = View::new(&paths, true);
        assert_eq!(
            focus_order(&v_full),
            vec![
                Ctrl::Toggle(Kind::Usage),
                Ctrl::Toggle(Kind::Account),
                Ctrl::Toggle(Kind::Plan),
                Ctrl::Toggle(Kind::Gemini),
                Ctrl::Toggle(Kind::Names),
                Ctrl::Quit,
            ]
        );
        v_full.toggle(Kind::Usage);
        assert_eq!(
            focus_order(&v_full),
            vec![
                Ctrl::Toggle(Kind::Usage),
                Ctrl::Toggle(Kind::Account),
                Ctrl::Toggle(Kind::Plan),
                Ctrl::Toggle(Kind::Gemini),
                Ctrl::Toggle(Kind::Names),
                Ctrl::Quit,
                Ctrl::Continue,
            ]
        );

        let mut v_no_gem = View::new(&paths, false);
        assert_eq!(
            focus_order(&v_no_gem),
            vec![
                Ctrl::Toggle(Kind::Usage),
                Ctrl::Toggle(Kind::Account),
                Ctrl::Toggle(Kind::Plan),
                Ctrl::Toggle(Kind::Names),
                Ctrl::Quit,
            ]
        );
        v_no_gem.toggle(Kind::Usage);
        assert_eq!(
            focus_order(&v_no_gem),
            vec![
                Ctrl::Toggle(Kind::Usage),
                Ctrl::Toggle(Kind::Account),
                Ctrl::Toggle(Kind::Plan),
                Ctrl::Toggle(Kind::Names),
                Ctrl::Quit,
                Ctrl::Continue,
            ]
        );

        // Intro sobre cualquier interruptor no hace nada.
        let mut view = View::new(&paths, true);
        let l = layout(&c, &fonts, 1.0, &view, 4000.0, 4000.0, 0.0);
        for kind in [
            Kind::Usage,
            Kind::Account,
            Kind::Plan,
            Kind::Gemini,
            Kind::Names,
        ] {
            let mut focus = Ctrl::Toggle(kind);
            let mut ring = false;
            assert_eq!(
                handle_key(VK_RETURN, false, false, false, &view, &l, 1.0, &mut focus, &mut ring),
                KeyEffect::None
            );
            assert_eq!((focus, ring), (Ctrl::Toggle(kind), false));
        }

        // Repetición automática de Intro, Espacio y Esc se ignora siempre.
        view.toggle(Kind::Usage);
        let l_on = layout(&c, &fonts, 1.0, &view, 4000.0, 4000.0, 0.0);
        for ctrl in [Ctrl::Toggle(Kind::Usage), Ctrl::Quit, Ctrl::Continue] {
            for vk in [VK_RETURN, VK_SPACE, VK_ESCAPE] {
                let mut focus = ctrl;
                let mut ring = true;
                assert_eq!(
                    handle_key(vk, true, false, false, &view, &l_on, 1.0, &mut focus, &mut ring),
                    KeyEffect::None
                );
            }
        }

        // Guarda de 250 ms bloquea Espacio e Intro, pero permite Esc.
        {
            let mut focus = Ctrl::Continue;
            let mut ring = true;
            assert_eq!(
                handle_key(VK_RETURN, false, false, true, &view, &l_on, 1.0, &mut focus, &mut ring),
                KeyEffect::None
            );
            assert_eq!(
                handle_key(VK_SPACE, false, false, true, &view, &l_on, 1.0, &mut focus, &mut ring),
                KeyEffect::None
            );
            assert_eq!(
                handle_key(VK_ESCAPE, false, false, true, &view, &l_on, 1.0, &mut focus, &mut ring),
                KeyEffect::Finish(false)
            );
        }

        // Con uso apagado, Intro o Espacio en Continuar nunca pueden aceptar.
        view.toggle(Kind::Usage);
        assert!(!view.can_continue());
        let l_off = layout(&c, &fonts, 1.0, &view, 4000.0, 4000.0, 0.0);
        {
            let mut focus = Ctrl::Continue;
            let mut ring = true;
            assert_eq!(
                handle_key(
                    VK_RETURN, false, false, false, &view, &l_off, 1.0, &mut focus, &mut ring
                ),
                KeyEffect::None
            );
            let eff = handle_key(
                VK_SPACE, false, false, false, &view, &l_off, 1.0, &mut focus, &mut ring,
            );
            assert_ne!(eff, KeyEffect::Finish(true));
            assert_eq!(focus, Ctrl::Quit);
        }

        // Espacio solo cambia el interruptor enfocado.
        let mut focus = Ctrl::Toggle(Kind::Plan);
        let mut ring = false;
        assert_eq!(
            handle_key(VK_SPACE, false, false, false, &view, &l_off, 1.0, &mut focus, &mut ring),
            KeyEffect::Toggle(Kind::Plan)
        );
        assert!(ring);
        view.toggle(Kind::Plan);
        assert!(view.plan && !view.usage && !view.account && !view.gemini && !view.names);

        // Izquierda/Derecha solo alternan entre Salir y Continuar cuando Continuar está activo.
        let mut focus = Ctrl::Toggle(Kind::Usage);
        let mut ring = false;
        assert_eq!(
            handle_key(VK_RIGHT, false, false, false, &view, &l_off, 1.0, &mut focus, &mut ring),
            KeyEffect::None
        );
        focus = Ctrl::Quit;
        assert_eq!(
            handle_key(VK_RIGHT, false, false, false, &view, &l_off, 1.0, &mut focus, &mut ring),
            KeyEffect::None
        );
        view.toggle(Kind::Usage);
        let l_on = layout(&c, &fonts, 1.0, &view, 4000.0, 4000.0, 0.0);
        assert_eq!(
            handle_key(VK_RIGHT, false, false, false, &view, &l_on, 1.0, &mut focus, &mut ring),
            KeyEffect::Redraw
        );
        assert_eq!(focus, Ctrl::Continue);
        assert_eq!(
            handle_key(VK_LEFT, false, false, false, &view, &l_on, 1.0, &mut focus, &mut ring),
            KeyEffect::Redraw
        );
        assert_eq!(focus, Ctrl::Quit);

        // Espacio sobre un interruptor fuera de vista primero desplaza para mostrarlo y al segundo pulsa.
        let v_scroll = View::new(&paths, true);
        let low_h = 420.0;
        let l_start = layout(&c, &fonts, 1.0, &v_scroll, 4000.0, low_h, 0.0);
        let l_bottom = layout(
            &c,
            &fonts,
            1.0,
            &v_scroll,
            4000.0,
            low_h,
            l_start.max_scroll,
        );
        let mut focus = Ctrl::Toggle(Kind::Usage);
        let mut ring = false;
        let eff1 = handle_key(
            VK_SPACE, false, false, false, &v_scroll, &l_bottom, 1.0, &mut focus, &mut ring,
        );
        assert!(ring, "el primer Espacio debe mostrar el anillo de foco");
        let KeyEffect::Scroll(scrolled) = eff1 else {
            panic!("se esperaba KeyEffect::Scroll, llegó {eff1:?}");
        };
        let l_visible = layout(&c, &fonts, 1.0, &v_scroll, 4000.0, low_h, scrolled);
        let usage_row = l_visible
            .rows
            .iter()
            .find(|r| r.kind == Kind::Usage)
            .unwrap();
        assert!(usage_row.sep_y >= -0.5);
        assert!(usage_row.body_rect.bottom() <= l_visible.content_clip.h + 0.5);
        assert!(rect_inside_clip(
            usage_row.toggle_rect,
            l_visible.content_clip
        ));
        let eff2 = handle_key(
            VK_SPACE, false, false, false, &v_scroll, &l_visible, 1.0, &mut focus, &mut ring,
        );
        assert_eq!(eff2, KeyEffect::Toggle(Kind::Usage));
    }

    #[test]
    fn mouse_release_acts_only_on_same_control() {
        let ctrls = [
            Ctrl::Toggle(Kind::Usage),
            Ctrl::Toggle(Kind::Account),
            Ctrl::Toggle(Kind::Plan),
            Ctrl::Toggle(Kind::Gemini),
            Ctrl::Toggle(Kind::Names),
            Ctrl::Quit,
            Ctrl::Continue,
        ];
        for &pressed in &ctrls {
            let expected = match pressed {
                Ctrl::Toggle(kind) => ReleaseAction::Toggle(kind),
                Ctrl::Quit => ReleaseAction::Finish(false),
                Ctrl::Continue => ReleaseAction::Finish(true),
            };
            assert_eq!(release_action(pressed, Some(pressed)), expected);
            assert_eq!(release_action(pressed, None), ReleaseAction::None);
            for &other in &ctrls {
                if other != pressed {
                    assert_eq!(release_action(pressed, Some(other)), ReleaseAction::None);
                }
            }
        }
    }

    #[test]
    fn view_to_consent_maps_each_field_and_hides_absent_gemini() {
        let paths = sample_paths();
        let all = [
            Kind::Usage,
            Kind::Account,
            Kind::Plan,
            Kind::Gemini,
            Kind::Names,
        ];
        for &target in &all {
            let mut v = View::new(&paths, true);
            v.toggle(target);
            let c = v.to_consent();
            assert_eq!(c.usage, target == Kind::Usage);
            assert_eq!(c.account, target == Kind::Account);
            assert_eq!(c.plan, target == Kind::Plan);
            assert_eq!(c.gemini, target == Kind::Gemini);
            assert_eq!(c.names, target == Kind::Names);
        }

        // Si Gemini no se muestra, siempre sale en false incluso si se alterna el campo interno.
        let mut v_no_gem = View::new(&paths, false);
        v_no_gem.toggle(Kind::Usage);
        v_no_gem.toggle(Kind::Gemini);
        v_no_gem.toggle(Kind::Names);
        let c = v_no_gem.to_consent();
        assert!(c.usage && !c.account && !c.plan && !c.gemini && c.names);
    }

    #[test]
    fn scroll_to_row_keeps_every_item_visible() {
        let _token = gfx::Token::start().expect("GDI+ debe iniciar");
        let paths = sample_paths();
        let view = View::new(&paths, true);
        let fonts = Fonts::new(1.0, "Segoe UI");
        let mut scratch = Bitmap::new(1, 1);
        let c = scratch.canvas();

        let low_h = 420.0;
        let mut scroll = 0.0f32;
        let order = [
            Kind::Usage,
            Kind::Account,
            Kind::Plan,
            Kind::Gemini,
            Kind::Names,
            Kind::Gemini,
            Kind::Plan,
            Kind::Account,
            Kind::Usage,
        ];
        for kind in order {
            let l_before = layout(&c, &fonts, 1.0, &view, 4000.0, low_h, scroll);
            scroll = scroll_to_row(&l_before, kind);
            let l_after = layout(&c, &fonts, 1.0, &view, 4000.0, low_h, scroll);
            let row = l_after.rows.iter().find(|r| r.kind == kind).unwrap();
            assert!(
                row.sep_y >= -0.5,
                "{kind:?}: separador arriba del área ({})",
                row.sep_y
            );
            assert!(
                row.body_rect.bottom() <= l_after.content_clip.h + 0.5,
                "{kind:?}: fin del cuerpo ({}) fuera del clip ({})",
                row.body_rect.bottom(),
                l_after.content_clip.h
            );
        }

        // Si una fila es más alta que el área visible, alinea su borde superior.
        let tiny_h = 180.0;
        let l_tiny = layout(&c, &fonts, 1.0, &view, 4000.0, tiny_h, 0.0);
        let next = scroll_to_row(&l_tiny, Kind::Plan);
        let l_plan = layout(&c, &fonts, 1.0, &view, 4000.0, tiny_h, next);
        let plan_row = l_plan.rows.iter().find(|r| r.kind == Kind::Plan).unwrap();
        assert!(
            plan_row.sep_y.abs() <= 0.5,
            "fila más alta que el área debe alinearse arriba (sep_y={})",
            plan_row.sep_y
        );
    }

    #[test]
    #[ignore]
    fn capture_consent_to_png() {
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
        for k in [1.0f32, 1.5f32] {
            for with_gemini in [false, true] {
                let view = View::new(&paths, with_gemini);
                assert_layout_ok(&format!("{tag}/g={with_gemini}"), &view, k);
            }
        }

        let out_dir = PathBuf::from("target/setup-captures").join(format!("{}-{}", tag, mode));

        let v_inicio = View::new(&paths, true);
        let mut v_elegidos = View::new(&paths, true);
        v_elegidos.toggle(Kind::Usage);
        v_elegidos.toggle(Kind::Plan);
        let v_sin_gemini = View::new(&paths, false);
        let mut v_baja_fin = View::new(&paths, true);
        v_baja_fin.toggle(Kind::Usage);

        let cases = [
            (
                "permisos_inicio.png",
                &v_inicio,
                1.0f32,
                4000.0f32,
                4000.0f32,
                0.0f32,
                None,
            ),
            (
                "permisos_elegidos.png",
                &v_elegidos,
                1.0,
                4000.0,
                4000.0,
                0.0,
                None,
            ),
            (
                "permisos_sin_gemini.png",
                &v_sin_gemini,
                1.0,
                4000.0,
                4000.0,
                0.0,
                None,
            ),
            (
                "permisos_baja.png",
                &v_inicio,
                1.0,
                4000.0,
                520.0,
                0.0,
                None,
            ),
            (
                "permisos_baja_fin.png",
                &v_baja_fin,
                1.0,
                4000.0,
                520.0,
                f32::MAX,
                None,
            ),
            (
                "permisos_150.png",
                &v_inicio,
                1.5,
                4000.0,
                4000.0,
                0.0,
                None,
            ),
            (
                "permisos_foco.png",
                &v_inicio,
                1.0,
                4000.0,
                4000.0,
                0.0,
                Some(Ctrl::Toggle(Kind::Plan)),
            ),
        ];

        for (file, view, k, max_w, max_h, scroll, focus) in cases {
            let bmp = render_with_focus(view, dark, k, max_w, max_h, scroll, focus);
            println!("{tag}-{mode}/{file}: {}x{}", bmp.width(), bmp.height());
            bmp.save_png(&out_dir.join(file)).expect("guardar PNG");
        }
    }

    #[test]
    #[ignore]
    fn consent_window_end_to_end() {
        use std::collections::BTreeSet;
        use std::fs;
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;
        use std::thread;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            FindWindowExW, GetClientRect, GetWindowThreadProcessId, IsWindowVisible, PostMessageW,
        };

        struct TempDirGuard(PathBuf);
        impl Drop for TempDirGuard {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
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

        fn find_own_window(my_pid: u32) -> Option<HWND> {
            let cls_w = wide_str(OsStr::new(CLASS_NAME));
            let mut prev: HWND = ptr::null_mut();
            loop {
                let h =
                    unsafe { FindWindowExW(ptr::null_mut(), prev, cls_w.as_ptr(), ptr::null()) };
                if h.is_null() {
                    return None;
                }
                let mut pid: u32 = 0;
                unsafe {
                    GetWindowThreadProcessId(h, &mut pid);
                }
                if pid == my_pid && unsafe { IsWindowVisible(h) } != 0 {
                    return Some(h);
                }
                prev = h;
            }
        }

        fn wait_own_window(my_pid: u32, stop: &AtomicBool, timeout: Duration) -> Option<HWND> {
            let deadline = Instant::now() + timeout;
            while !stop.load(Ordering::Acquire) && Instant::now() < deadline {
                if let Some(h) = find_own_window(my_pid) {
                    return Some(h);
                }
                thread::sleep(Duration::from_millis(10));
            }
            None
        }

        fn post_key(hwnd: HWND, vk: u16, repeat: bool) {
            let lparam: LPARAM = if repeat { (1isize << 30) | 1 } else { 1 };
            unsafe {
                PostMessageW(hwnd, WM_KEYDOWN, vk as usize, lparam);
            }
            thread::sleep(Duration::from_millis(20));
        }

        fn pack_xy(x: f32, y: f32) -> LPARAM {
            let xi = x.round() as i16 as u16 as usize;
            let yi = y.round() as i16 as u16 as usize;
            ((yi << 16) | xi) as LPARAM
        }

        fn post_mouse(hwnd: HWND, msg: u32, x: f32, y: f32) {
            unsafe {
                PostMessageW(hwnd, msg, 0, pack_xy(x, y));
            }
            thread::sleep(Duration::from_millis(20));
        }

        let _token = gfx::Token::start().expect("GDI+ debe iniciar");
        let my_pid = std::process::id();
        let temp_dir = std::env::temp_dir().join(format!("ai-quota-bar-consent-e2e-{my_pid}"));
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).expect("crear carpeta temporal");
        let _temp_guard = TempDirGuard(temp_dir.clone());

        let mut paths = sample_paths();
        paths.conf = temp_dir;
        let pal = crate::setup_ui::palette(true);

        // Escenario 1: Esc -> None.
        {
            let stop = Arc::new(AtomicBool::new(false));
            let s2 = Arc::clone(&stop);
            let _helper = HelperGuard {
                stop,
                handle: Some(thread::spawn(move || {
                    if let Some(win) = wait_own_window(my_pid, &s2, Duration::from_secs(3)) {
                        thread::sleep(Duration::from_millis(350));
                        post_key(win, VK_ESCAPE, false);
                    }
                })),
            };
            let res = run(&paths, true, pal);
            drop(_helper);
            assert!(res.is_none(), "escenario 1: Esc debe devolver None");
            assert!(find_own_window(my_pid).is_none());
        }

        // Escenario 2: Intro nuevo y repetido en el foco inicial no cierran; luego WM_CLOSE -> None.
        {
            let stop = Arc::new(AtomicBool::new(false));
            let still_open = Arc::new(AtomicBool::new(false));
            let s2 = Arc::clone(&stop);
            let open2 = Arc::clone(&still_open);
            let _helper = HelperGuard {
                stop,
                handle: Some(thread::spawn(move || {
                    if let Some(win) = wait_own_window(my_pid, &s2, Duration::from_secs(3)) {
                        thread::sleep(Duration::from_millis(350));
                        post_key(win, VK_RETURN, false);
                        post_key(win, VK_RETURN, true);
                        post_key(win, VK_RETURN, true);
                        thread::sleep(Duration::from_millis(80));
                        let alive = unsafe { IsWindow(win) != 0 && IsWindowVisible(win) != 0 };
                        open2.store(alive, Ordering::Release);
                        unsafe {
                            PostMessageW(win, WM_CLOSE, 0, 0);
                        }
                    }
                })),
            };
            let res = run(&paths, true, pal);
            drop(_helper);
            assert!(
                still_open.load(Ordering::Acquire),
                "escenario 2: Intro en foco inicial no debe cerrar la ventana"
            );
            assert!(res.is_none(), "escenario 2: WM_CLOSE debe devolver None");
            assert!(find_own_window(my_pid).is_none());
        }

        // Escenario 3: Espacio en uso, Tab x2 y Espacio en plan, Tab hasta Continuar, Intro -> Some.
        {
            let stop = Arc::new(AtomicBool::new(false));
            let s2 = Arc::clone(&stop);
            let _helper = HelperGuard {
                stop,
                handle: Some(thread::spawn(move || {
                    if let Some(win) = wait_own_window(my_pid, &s2, Duration::from_secs(3)) {
                        thread::sleep(Duration::from_millis(350));
                        post_key(win, VK_SPACE, false); // activa Usage
                        post_key(win, VK_TAB, false); // Account
                        post_key(win, VK_TAB, false); // Plan
                        post_key(win, VK_SPACE, false); // activa Plan
                        post_key(win, VK_TAB, false); // Gemini
                        post_key(win, VK_TAB, false); // Names
                        post_key(win, VK_TAB, false); // Quit
                        post_key(win, VK_TAB, false); // Continue
                        post_key(win, VK_RETURN, false); // acepta
                    }
                })),
            };
            let res = run(&paths, true, pal);
            drop(_helper);
            let got = res.expect("escenario 3: debe devolver Some(Consent)");
            assert!(got.usage && !got.account && got.plan && !got.gemini && !got.names);
            assert!(find_own_window(my_pid).is_none());

            got.save(&paths).expect("guardar consent.json");
            let loaded = Consent::load(&paths);
            assert_eq!(loaded.usage, got.usage);
            assert_eq!(loaded.account, got.account);
            assert_eq!(loaded.plan, got.plan);
            assert_eq!(loaded.gemini, got.gemini);
            assert_eq!(loaded.names, got.names);

            let raw = fs::read_to_string(paths.file("consent.json")).expect("leer consent.json");
            let val: serde_json::Value = serde_json::from_str(&raw).expect("JSON válido");
            let obj = val.as_object().expect("objeto JSON");
            let keys: BTreeSet<&str> = obj.keys().map(String::as_str).collect();
            let expected: BTreeSet<&str> = ["usage", "account", "plan", "gemini", "names", "at"]
                .into_iter()
                .collect();
            assert_eq!(keys, expected);
        }

        // Escenario 4: Tab hasta Salir, Intro -> None.
        {
            let stop = Arc::new(AtomicBool::new(false));
            let s2 = Arc::clone(&stop);
            let _helper = HelperGuard {
                stop,
                handle: Some(thread::spawn(move || {
                    if let Some(win) = wait_own_window(my_pid, &s2, Duration::from_secs(3)) {
                        thread::sleep(Duration::from_millis(350));
                        for _ in 0..5 {
                            post_key(win, VK_TAB, false);
                        }
                        post_key(win, VK_RETURN, false);
                    }
                })),
            };
            let res = run(&paths, true, pal);
            drop(_helper);
            assert!(
                res.is_none(),
                "escenario 4: Salir con Intro debe devolver None"
            );
            assert!(find_own_window(my_pid).is_none());
        }

        // Escenario 5: ratón (clic en uso actualiza el foco y evita que Intro acepte,
        // soltar fuera cancela Cuenta, clic en Continuar acepta solo uso).
        {
            let stop = Arc::new(AtomicBool::new(false));
            let still_open = Arc::new(AtomicBool::new(false));
            let s2 = Arc::clone(&stop);
            let open2 = Arc::clone(&still_open);
            let conf_dir = paths.conf.clone();
            let _helper = HelperGuard {
                stop,
                handle: Some(thread::spawn(move || {
                    if let Some(win) = wait_own_window(my_pid, &s2, Duration::from_secs(3)) {
                        thread::sleep(Duration::from_millis(350));
                        // Tab hasta el último interruptor (Names).
                        for _ in 0..4 {
                            post_key(win, VK_TAB, false);
                        }
                        let dpi = unsafe { GetDpiForWindow(win) };
                        let scale = if dpi > 0 { dpi as f32 / 96.0 } else { 1.0 };
                        let mut cr: RECT = unsafe { zeroed() };
                        unsafe {
                            GetClientRect(win, &mut cr);
                        }
                        let mut p = sample_paths();
                        p.conf = conf_dir;
                        let view = View::new(&p, true);
                        let fonts = Fonts::new(scale, "Segoe UI");
                        let mut scratch = Bitmap::new(1, 1);
                        let l = {
                            let sc = scratch.canvas();
                            layout(
                                &sc,
                                &fonts,
                                scale,
                                &view,
                                (cr.right - cr.left).max(1) as f32,
                                (cr.bottom - cr.top).max(1) as f32,
                                0.0,
                            )
                        };
                        if l.max_scroll > 0.0 {
                            post_key(win, VK_HOME, false);
                        }
                        let center = |r: Rect| (r.x + r.w / 2.0, r.y + r.h / 2.0);
                        let (ux, uy) = center(
                            l.rows
                                .iter()
                                .find(|r| r.kind == Kind::Usage)
                                .unwrap()
                                .toggle_rect,
                        );
                        let (ax, ay) = center(
                            l.rows
                                .iter()
                                .find(|r| r.kind == Kind::Account)
                                .unwrap()
                                .toggle_rect,
                        );
                        let (cx, cy) = center(l.continue_rect);

                        // Clic en Uso y luego Intro: el foco es el interruptor, la ventana sigue abierta.
                        post_mouse(win, WM_LBUTTONDOWN, ux, uy);
                        post_mouse(win, WM_LBUTTONUP, ux, uy);
                        post_key(win, VK_RETURN, false);
                        thread::sleep(Duration::from_millis(60));
                        let alive = unsafe { IsWindow(win) != 0 && IsWindowVisible(win) != 0 };
                        open2.store(alive, Ordering::Release);

                        // Pulsa en Cuenta y suelta fuera: no debe activarse.
                        post_mouse(win, WM_LBUTTONDOWN, ax, ay);
                        post_mouse(win, WM_LBUTTONUP, 4.0, 4.0);

                        // Clic en Continuar: acepta con solo uso activo.
                        post_mouse(win, WM_LBUTTONDOWN, cx, cy);
                        post_mouse(win, WM_LBUTTONUP, cx, cy);
                    }
                })),
            };
            let res = run(&paths, true, pal);
            drop(_helper);
            assert!(
                still_open.load(Ordering::Acquire),
                "escenario 5: Intro tras clicar en Uso no debe cerrar la ventana"
            );
            let got = res.expect("escenario 5: clic en Continuar debe devolver Some(Consent)");
            assert!(got.usage && !got.account && !got.plan && !got.gemini && !got.names);
            assert!(find_own_window(my_pid).is_none());
        }
    }
}
