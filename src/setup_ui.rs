// Ventana y dibujo del instalador y desinstalador de AI Quota Bar.
use std::cell::Cell;
use std::ffi::OsStr;
use std::mem::{size_of, zeroed};
use std::ptr;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver};
use std::sync::Once;
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, EndPaint, InvalidateRect, MonitorFromPoint, MonitorFromWindow,
    MONITOR_DEFAULTTONEAREST, PAINTSTRUCT, SRCCOPY,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
    VK_DOWN, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, EnableMenuItem, FindWindowW,
    GetCursorPos, GetMessageW, GetSystemMenu, GetWindowLongPtrW, IsIconic, IsWindow, KillTimer,
    LoadCursorW, PostMessageW, PostQuitMessage, PostThreadMessageW, RegisterClassExW, SetCursor,
    SetForegroundWindow, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow, TranslateMessage,
    CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA, HTCLIENT, IDC_ARROW, IDC_HAND, MF_BYCOMMAND, MF_ENABLED,
    MF_GRAYED, MSG, SC_CLOSE, SWP_NOACTIVATE, SWP_NOZORDER, SW_RESTORE, SW_SHOW, SW_SHOWNORMAL,
    WM_APP, WM_CAPTURECHANGED, WM_CLOSE, WM_DPICHANGED, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCDESTROY, WM_NULL, WM_PAINT, WM_SETCURSOR, WM_SETTINGCHANGE,
    WM_TIMER, WNDCLASSEXW, WS_CAPTION, WS_MINIMIZEBOX, WS_OVERLAPPED, WS_SYSMENU,
};

use crate::anim;
use crate::config::Settings;
use crate::dialog::{
    self, blend_caption, clamp_to_work_area, monitor_scale, monitor_work_area, outer_size,
    place_on_monitor, Ask,
};
use crate::gfx::{self, Align, Bitmap, Canvas, Color, Font, Rect};
use crate::lang::{self, tx, Lang, Txt};
use crate::settings_ui::{
    apply_titlebar_theme, apply_window_icon, center_on_monitor, draw_button, draw_focus_ring,
    draw_toggle, fit_ellipsis, px, unpack_xy, Fonts, Palette,
};
use crate::setup::{self, Targets, REMOVE_ERROR, STEP_CLOSING};
use crate::tr;
use crate::tray::APP_NAME;
use crate::util::{self, wide_str};

const BASE_W: f32 = 600.0;
const BASE_H: f32 = 400.0;
const SIDE_W: f32 = 190.0;
const APP_TITLE: &str = "AI Quota Bar";
const CLASS_NAME: &str = "AIQuotaBarSetupWindow";

const WM_APP_SETUP: u32 = WM_APP + 10;
const TIMER_WORK: usize = 1;
const MIN_WORKING_MS: u64 = 600;

const TEAL_DARK: Color = Color::rgb(0x00, 0x9C, 0xA6);
const TEAL_LIGHT: Color = Color::rgb(0x00, 0x68, 0x6F);
const DARK_INK: Color = Color::rgb(0x1F, 0x1E, 0x1D);

const TANK_BG: Color = Color::rgb(0x0B, 0x5F, 0x64);
const TANK_LEFT: Color = Color::rgb(0x00, 0xB4, 0xBF);
const TANK_RIGHT: Color = Color::rgb(0xB3, 0xE6, 0x00);

pub(crate) const STEP_COPYING: Txt = tx("Copiando archivos", "Copying files");
pub(crate) const UNINSTALL_TITLE: Txt = tx("Desinstalar AI Quota Bar", "Uninstall AI Quota Bar");
pub(crate) const COPY_ERROR: Txt = tx(
    "No se pudieron copiar los archivos. Cierra AI Quota Bar y vuelve a intentarlo.",
    "Could not copy the files. Close AI Quota Bar and try again.",
);

static CLASS_REG: Once = Once::new();

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Phase {
    Ready,
    Working { step: Txt, t: f32 },
    Done,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct View {
    pub uninstall: bool,
    pub installed: Option<String>, // versión instalada; None = instalación nueva, Some("") = sin versión legible
    pub dest: String,              // carpeta de destino
    pub conf: String,              // carpeta de permisos y ajustes
    pub desktop: bool,
    pub startup: bool,
    pub wipe: bool,
    pub phase: Phase,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ctrl {
    Desktop,
    Startup,
    Wipe,
    Primary,
    Secondary,
}

pub(crate) struct RowLayout {
    pub(crate) rect: Rect,
    pub(crate) title: String,
    pub(crate) title_rect: Rect,
    pub(crate) desc: Option<String>,
    pub(crate) desc_rect: Option<Rect>,
    pub(crate) ctrl: Option<(Ctrl, Rect)>,
    pub(crate) line: bool,
}

pub(crate) struct ButtonLayout {
    pub(crate) ctrl: Ctrl,
    pub(crate) rect: Rect,
    pub(crate) label: String,
    pub(crate) primary: bool,
    pub(crate) danger: bool,
}

pub(crate) struct Layout {
    #[allow(dead_code)]
    pub(crate) client_w: f32,
    pub(crate) client_h: f32,
    pub(crate) side_w: f32,
    pub(crate) mark_rect: Rect,
    pub(crate) brand_rect: Rect,
    pub(crate) version_rect: Rect,
    pub(crate) version_text: String,
    pub(crate) title_rect: Rect,
    pub(crate) title_text: String,
    pub(crate) para_rect: Rect,
    pub(crate) para_text: String,
    pub(crate) para_error: bool,
    pub(crate) progress_rect: Option<Rect>,
    pub(crate) rows: Vec<RowLayout>,
    pub(crate) buttons: Vec<ButtonLayout>,
    pub(crate) hits: Vec<(Ctrl, Rect)>,
    #[allow(dead_code)]
    pub(crate) content_bottom: f32,
    #[allow(dead_code)]
    pub(crate) footer_top: f32,
}

/// Nombre del acceso directo en el menú Inicio según el idioma.
pub(crate) fn start_menu_name(lang: Lang) -> &'static str {
    match lang {
        Lang::Es => "AI Quota Bar (cupo de IA)",
        Lang::En => "AI Quota Bar",
        Lang::Pt => "AI Quota Bar (cota de IA)",
        Lang::Fr => "AI Quota Bar (quota IA)",
        Lang::De => "AI Quota Bar (KI-Kontingent)",
        Lang::Ru => "AI Quota Bar (квота ИИ)",
        Lang::Zh => "AI Quota Bar (AI 配额)",
        Lang::Ja => "AI Quota Bar (AI 使用枠)",
        Lang::Hi => "AI Quota Bar (AI कोटा)",
    }
}

/// Dibuja la marca de dos depósitos con esquinas redondeadas; `fill` en 0..1 escala ambos rellenos.
pub(crate) fn draw_mark(c: &mut Canvas<'_>, rect: Rect, fill: f32) {
    let side = rect.w.min(rect.h);
    if side < 1.0 {
        return;
    }
    let ox = rect.x + (rect.w - side) * 0.5;
    let oy = rect.y + (rect.h - side) * 0.5;
    let s = side / 256.0;
    let rad = 36.0 * s;
    let f = fill.clamp(0.0, 1.0);

    // Depósito izquierdo (relleno desde y=144 -> alto 96) y derecho (desde y=80 -> alto 160).
    let tanks = [
        (16.0f32, 96.0f32, TANK_LEFT),
        (144.0f32, 160.0f32, TANK_RIGHT),
    ];
    for (tx, full_h, col) in tanks {
        let tank = Rect::new(ox + tx * s, oy + 16.0 * s, 96.0 * s, 224.0 * s);
        let fh = full_h * f * s;
        if fh <= 0.0 {
            c.fill_round(tank, rad, TANK_BG, None);
            continue;
        }
        // Recorta la parte vacía y la llena por separado para que el fondo oscuro no asome en los bordes.
        let level_y = (tank.bottom() - fh).round().clamp(tank.y, tank.bottom());
        if level_y > tank.y {
            c.clip(Rect::new(
                tank.x - 1.0,
                tank.y - 1.0,
                tank.w + 2.0,
                (level_y - tank.y) + 1.0,
            ));
            c.fill_round(tank, rad, TANK_BG, None);
            c.unclip();
        }
        if level_y < tank.bottom() {
            c.clip(Rect::new(
                tank.x - 1.0,
                level_y,
                tank.w + 2.0,
                (tank.bottom() - level_y) + 1.0,
            ));
            c.fill_round(tank, rad, col, None);
            c.unclip();
        }
    }
}

/// Paleta estándar del instalador y avisos según el modo claro u oscuro.
pub(crate) fn palette(dark: bool) -> Palette {
    let teal = if dark { TEAL_DARK } else { TEAL_LIGHT };
    Palette::for_mode(dark, teal)
}

/// Ancho de botón en instalador y avisos: texto + 40 con mínimo 96 (SemiBold en principal).
pub(crate) fn button_width(
    c: &Canvas<'_>,
    label: &str,
    fonts: &Fonts,
    primary: bool,
    k: f32,
) -> f32 {
    let font = if primary {
        &fonts.row_title
    } else {
        &fonts.body
    };
    (c.measure(label, font).0 + px(40.0, k))
        .ceil()
        .max(px(96.0, k))
}

/// Dibuja un botón principal (acento o peligro) con fuente SemiBold y anillo de foco visible.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_primary_button(
    c: &mut Canvas<'_>,
    r: Rect,
    label: &str,
    fonts: &Fonts,
    palette: Palette,
    k: f32,
    danger: bool,
    hover_t: f32,
    press_t: f32,
    focused: bool,
) {
    let base = if danger {
        palette.danger
    } else {
        palette.accent
    };
    let toward = if palette.dark {
        Color::WHITE
    } else {
        Color::BLACK
    };
    let mut bp = palette;
    bp.ctrl = base;
    bp.line = base;
    bp.hover = Color::mix(base, toward, 0.10);
    bp.active = Color::mix(base, toward, 0.20);
    bp.text = if util::contrast_ratio(Color::WHITE, base) >= util::contrast_ratio(DARK_INK, base) {
        Color::WHITE
    } else {
        DARK_INK
    };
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
        hover_t,
        press_t,
        false,
    );
    if focused {
        draw_focus_ring(c, r, px(8.0, k), palette.text);
    }
}

fn mark_fill(view: &View) -> f32 {
    match (&view.phase, view.uninstall) {
        (Phase::Working { t, .. }, false) => t.clamp(0.0, 1.0),
        (Phase::Working { t, .. }, true) => (1.0 - t).clamp(0.0, 1.0),
        (Phase::Done, true) => 0.0,
        _ => 1.0,
    }
}

/// Recorta un texto envuelto para que su alto no supere `max_h`, añadiendo puntos suspensivos.
fn fit_wrapped_lines(c: &Canvas<'_>, text: &str, font: &Font, width: f32, max_h: f32) -> String {
    if c.measure_wrapped(text, font, width).1 <= max_h {
        return text.to_string();
    }
    let indices: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    let mut lo = 0usize;
    let mut hi = indices.len();
    let mut best = "…".to_string();
    while lo < hi {
        let mid = (lo + hi + 1) / 2;
        let end = indices.get(mid).copied().unwrap_or(text.len());
        let prefix = text[..end].trim_end();
        let cand = format!("{prefix}…");
        if c.measure_wrapped(&cand, font, width).1 <= max_h {
            best = cand;
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    best
}

/// Calcula rectángulos, textos y zonas interactivas para el estado dado.
pub(crate) fn layout(c: &Canvas<'_>, fonts: &Fonts, k: f32, view: &View) -> Layout {
    let client_w = px(BASE_W, k);
    let client_h = px(BASE_H, k);
    let side_w = px(SIDE_W, k);

    // --- Banda lateral izquierda ---
    let mark_side = px(104.0, k);
    let mark_rect = Rect::new(
        ((side_w - mark_side) / 2.0).round(),
        px(92.0, k),
        mark_side,
        mark_side,
    );
    let side_pad = px(12.0, k);
    let side_tw = (side_w - 2.0 * side_pad).max(1.0);
    let brand_h = c.measure(APP_TITLE, &fonts.group).1;
    let brand_rect = Rect::new(side_pad, mark_rect.bottom() + px(18.0, k), side_tw, brand_h);
    let version_text = tr!("Versión {}", "Version {}", env!("CARGO_PKG_VERSION"));
    let ver_h = c.measure(&version_text, &fonts.small).1;
    let version_rect = Rect::new(side_pad, brand_rect.bottom() + px(4.0, k), side_tw, ver_h);

    // --- Textos y botones según estado ---
    let cur_ver = env!("CARGO_PKG_VERSION");
    let (title_text, mut para_text, para_error) = match (view.uninstall, &view.phase) {
        (false, Phase::Ready) => match view.installed.as_deref() {
            None => (
                lang::t("Instalar AI Quota Bar", "Install AI Quota Bar").to_string(),
                lang::t(
                    "Tus límites de Claude y Gemini, siempre a la vista. No necesita permisos de administrador.",
                    "Your Claude and Gemini limits, always in view. No administrator rights needed.",
                )
                .to_string(),
                false,
            ),
            Some(v) => {
                let p = if v.is_empty() {
                    lang::t(
                        "Ya está instalado. Tus permisos y ajustes se conservan.",
                        "Already installed. Your permissions and settings are kept.",
                    )
                    .to_string()
                } else if v == cur_ver {
                    lang::t(
                        "Ya tienes esta versión. Se instala de nuevo; tus permisos y ajustes se conservan.",
                        "You already have this version. It will be installed again; your permissions and settings are kept.",
                    )
                    .to_string()
                } else {
                    tr!(
                        "Tienes la versión {}. Tus permisos y ajustes se conservan.",
                        "You have version {}. Your permissions and settings are kept.",
                        v
                    )
                };
                (
                    lang::t("Actualizar AI Quota Bar", "Update AI Quota Bar").to_string(),
                    p,
                    false,
                )
            }
        },
        (false, Phase::Working { step, .. }) => {
            let title = if view.installed.is_some() {
                lang::t("Actualizando…", "Updating…")
            } else {
                lang::t("Instalando…", "Installing…")
            };
            (title.to_string(), lang::pick(*step).to_string(), false)
        }
        (false, Phase::Done) => (
            lang::t("Listo", "All set").to_string(),
            tr!(
                "Lo encuentras en el menú Inicio como «{}». Ahí mismo está «{}», por si algún día lo quieres quitar.",
                "Find it in the Start menu as “{}”. “{}” is there too, in case you ever want to remove it.",
                start_menu_name(lang::current()),
                lang::pick(UNINSTALL_TITLE)
            ),
            false,
        ),
        (false, Phase::Failed(msg)) => (
            lang::t("No se pudo instalar", "Could not install").to_string(),
            msg.clone(),
            true,
        ),
        (true, Phase::Ready) => (
            lang::pick(UNINSTALL_TITLE).to_string(),
            lang::t(
                "Se quitan el programa, sus accesos directos y el inicio con Windows.",
                "This removes the app, its shortcuts, and Windows startup.",
            )
            .to_string(),
            false,
        ),
        (true, Phase::Working { step, .. }) => (
            lang::t("Desinstalando…", "Uninstalling…").to_string(),
            lang::pick(*step).to_string(),
            false,
        ),
        (true, Phase::Done) => {
            let p = if view.wipe {
                lang::t("No quedó nada en tu PC.", "Nothing was left on your PC.")
            } else {
                lang::t(
                    "Tus permisos y ajustes siguen guardados por si vuelves.",
                    "Your permissions and settings are still saved in case you come back.",
                )
            };
            (
                lang::t("Se desinstaló", "Uninstalled").to_string(),
                p.to_string(),
                false,
            )
        }
        (true, Phase::Failed(msg)) => (
            lang::t("Quedó algo por borrar", "Some files could not be removed").to_string(),
            msg.clone(),
            true,
        ),
    };

    // --- Pie de botones (calculado antes para limitar mensajes largos de error) ---
    let btn_h = px(36.0, k);
    let btn_y = client_h - px(24.0, k) - btn_h;
    let footer_top = btn_y;

    // --- Columna derecha ---
    let margin_x = px(28.0, k);
    let content_x = side_w + margin_x;
    let content_w = (client_w - side_w - 2.0 * margin_x).max(1.0);
    let mut y = px(30.0, k);

    let title_h = c.measure_wrapped(&title_text, &fonts.title, content_w).1;
    let title_rect = Rect::new(content_x, y, content_w, title_h);
    y = title_rect.bottom() + px(8.0, k);

    let line_h_min = c.measure(gfx::line_sample(lang::current()), &fonts.desc).1;
    if para_error {
        let max_para_h = (footer_top - px(16.0, k) - y).max(line_h_min);
        para_text = fit_wrapped_lines(c, &para_text, &fonts.desc, content_w, max_para_h);
    }
    let para_h = c.measure_wrapped(&para_text, &fonts.desc, content_w).1;
    let para_rect = Rect::new(content_x, y, content_w, para_h);
    let mut content_bottom = para_rect.bottom();

    let mut progress_rect = None;
    let mut rows = Vec::new();
    let mut hits = Vec::new();

    match &view.phase {
        Phase::Working { .. } => {
            let bar_h = px(6.0, k).max(2.0);
            let bar = Rect::new(
                content_x,
                para_rect.bottom() + px(18.0, k),
                content_w,
                bar_h,
            );
            content_bottom = bar.bottom();
            progress_rect = Some(bar);
        }
        Phase::Ready => {
            let mut specs: Vec<(&str, Option<&str>, Option<Ctrl>)> = Vec::new();
            if view.uninstall {
                specs.push((
                    lang::t(
                        "Borrar también mis permisos y ajustes",
                        "Also delete my permissions and settings",
                    ),
                    Some(view.conf.as_str()),
                    Some(Ctrl::Wipe),
                ));
            } else {
                specs.push((lang::t("Carpeta", "Folder"), Some(view.dest.as_str()), None));
                specs.push((
                    lang::t("Acceso directo en el escritorio", "Desktop shortcut"),
                    None,
                    Some(Ctrl::Desktop),
                ));
                specs.push((
                    lang::t("Abrir al iniciar sesión", "Start at sign-in"),
                    None,
                    Some(Ctrl::Startup),
                ));
            }

            let top_pad = px(16.0, k);
            let desc_gap = px(3.0, k);
            let toggle_w = px(42.0, k);
            let toggle_h = px(24.0, k);
            let ctrl_gap = px(24.0, k);

            let mut ry = para_rect.bottom() + px(12.0, k);
            let count = specs.len();
            for (i, (r_title, r_desc, ctrl)) in specs.into_iter().enumerate() {
                let text_w = if ctrl.is_some() {
                    (content_w - toggle_w - ctrl_gap).max(px(120.0, k))
                } else {
                    content_w
                };
                let t_h = c.measure_wrapped(r_title, &fonts.row_title, text_w).1;
                let ch = if ctrl.is_some() { toggle_h } else { 0.0 };

                let (h, title_rect, desc, desc_rect) = if let Some(raw_d) = r_desc {
                    let shown = fit_ellipsis(c, raw_d, &fonts.desc, text_w);
                    let d_h = c.measure(&shown, &fonts.desc).1.max(line_h_min);
                    let h = (top_pad * 2.0 + t_h + desc_gap + d_h).max(ch + top_pad * 2.0);
                    let tr = Rect::new(content_x, ry + top_pad, text_w, t_h);
                    let dr = Rect::new(content_x, tr.bottom() + desc_gap, text_w, d_h);
                    (h, tr, Some(shown), Some(dr))
                } else {
                    let h = (top_pad * 2.0 + t_h).max(ch + top_pad * 2.0);
                    let ty = ry + ((h - t_h) / 2.0).round();
                    let tr = Rect::new(content_x, ty, text_w, t_h);
                    (h, tr, None, None)
                };

                let row_rect = Rect::new(content_x, ry, content_w, h);
                let ctrl_info = ctrl.map(|id| {
                    let cr = Rect::new(
                        content_x + content_w - toggle_w,
                        ry + ((h - toggle_h) / 2.0).round(),
                        toggle_w,
                        toggle_h,
                    );
                    hits.push((id, cr));
                    (id, cr)
                });
                rows.push(RowLayout {
                    rect: row_rect,
                    title: r_title.to_string(),
                    title_rect,
                    desc,
                    desc_rect,
                    ctrl: ctrl_info,
                    line: i + 1 < count,
                });
                ry += h;
                content_bottom = ry;
            }
        }
        Phase::Done | Phase::Failed(_) => {}
    }

    let btn_gap = px(8.0, k);
    let (sec_label, pri_label, pri_danger): (Option<&str>, Option<&str>, bool) =
        match (view.uninstall, &view.phase) {
            (false, Phase::Ready) => {
                let pri = if view.installed.is_some() {
                    lang::t("Actualizar", "Update")
                } else {
                    lang::t("Instalar", "Install")
                };
                (Some(lang::t("Cancelar", "Cancel")), Some(pri), false)
            }
            (false, Phase::Working { .. }) | (true, Phase::Working { .. }) => (None, None, false),
            (false, Phase::Done) => (
                Some(lang::t("Cerrar", "Close")),
                Some(lang::t("Abrir", "Open")),
                false,
            ),
            (false, Phase::Failed(_)) | (true, Phase::Failed(_)) => (
                Some(lang::t("Cerrar", "Close")),
                Some(lang::t("Reintentar", "Try again")),
                false,
            ),
            (true, Phase::Ready) => (
                Some(lang::t("Cancelar", "Cancel")),
                Some(lang::t("Desinstalar", "Uninstall")),
                true,
            ),
            (true, Phase::Done) => (None, Some(lang::t("Cerrar", "Close")), false),
        };

    let mut buttons = Vec::new();
    let mut right_edge = content_x + content_w;
    if let Some(lbl) = pri_label {
        let w = button_width(c, lbl, fonts, true, k);
        let r = Rect::new(right_edge - w, btn_y, w, btn_h);
        right_edge = r.x - btn_gap;
        hits.push((Ctrl::Primary, r));
        buttons.push(ButtonLayout {
            ctrl: Ctrl::Primary,
            rect: r,
            label: lbl.to_string(),
            primary: true,
            danger: pri_danger,
        });
    }
    if let Some(lbl) = sec_label {
        let w = button_width(c, lbl, fonts, false, k);
        let r = Rect::new(right_edge - w, btn_y, w, btn_h);
        hits.push((Ctrl::Secondary, r));
        buttons.push(ButtonLayout {
            ctrl: Ctrl::Secondary,
            rect: r,
            label: lbl.to_string(),
            primary: false,
            danger: false,
        });
    }

    Layout {
        client_w,
        client_h,
        side_w,
        mark_rect,
        brand_rect,
        version_rect,
        version_text,
        title_rect,
        title_text,
        para_rect,
        para_text,
        para_error,
        progress_rect,
        rows,
        buttons,
        hits,
        content_bottom,
        footer_top,
    }
}

/// Pinta toda la ventana del instalador a partir del layout calculado.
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

    // --- Banda lateral ---
    c.fill_rect(Rect::new(0.0, 0.0, l.side_w, l.client_h), palette.side);
    draw_mark(c, l.mark_rect, mark_fill(view));
    c.text(
        APP_TITLE,
        &fonts.group,
        palette.text,
        l.brand_rect,
        Align::Center,
        Align::Near,
    );
    c.text(
        &l.version_text,
        &fonts.small,
        palette.muted,
        l.version_rect,
        Align::Center,
        Align::Near,
    );

    // --- Encabezado y párrafo ---
    c.text_wrapped(
        &l.title_text,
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
    let para_col = if l.para_error {
        palette.error
    } else {
        palette.muted
    };
    c.text_wrapped(
        &l.para_text,
        &fonts.desc,
        para_col,
        Rect::new(
            l.para_rect.x,
            l.para_rect.y,
            l.para_rect.w,
            l.para_rect.h + 2.0,
        ),
        Align::Near,
        Align::Near,
    );

    // --- Barra de progreso ---
    if let (Some(bar), Phase::Working { t, .. }) = (l.progress_rect, &view.phase) {
        let rad = bar.h / 2.0;
        c.fill_round(bar, rad, palette.line, None);
        let fw = (bar.w * t.clamp(0.0, 1.0)).round();
        if fw >= 1.0 {
            c.clip(Rect::new(bar.x, bar.y, fw, bar.h));
            c.fill_round(bar, rad, palette.accent, None);
            c.unclip();
        }
    }

    // --- Filas ---
    for row in &l.rows {
        c.text_wrapped(
            &row.title,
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
        if let (Some(ref desc), Some(dr)) = (&row.desc, row.desc_rect) {
            c.text(
                desc,
                &fonts.desc,
                palette.muted,
                Rect::new(dr.x, dr.y, dr.w + 2.0, dr.h + 2.0),
                Align::Near,
                Align::Near,
            );
        }
        if let Some((ctrl, cr)) = row.ctrl {
            let on = match ctrl {
                Ctrl::Desktop => view.desktop,
                Ctrl::Startup => view.startup,
                Ctrl::Wipe => view.wipe,
                _ => false,
            };
            let ht = if hover == Some(ctrl) { 1.0 } else { 0.0 };
            let focused = focus == Some(ctrl);
            draw_toggle(
                c,
                cr,
                if on { 1.0 } else { 0.0 },
                true,
                ht,
                palette,
                k,
                focused,
            );
        }
        if row.line {
            c.line(
                row.rect.x,
                row.rect.bottom() - 1.0,
                row.rect.right(),
                row.rect.bottom() - 1.0,
                palette.line,
                1.0,
            );
        }
    }

    // --- Botones del pie ---
    for btn in &l.buttons {
        let ht = if hover == Some(btn.ctrl) { 1.0 } else { 0.0 };
        let pt = if pressed == Some(btn.ctrl) { 1.0 } else { 0.0 };
        let focused = focus == Some(btn.ctrl);
        if btn.primary {
            draw_primary_button(
                c, btn.rect, &btn.label, fonts, palette, k, btn.danger, ht, pt, focused,
            );
        } else {
            draw_button(
                c,
                btn.rect,
                &btn.label,
                None,
                &fonts.body,
                &fonts.glyph,
                palette,
                k,
                false,
                false,
                ht,
                pt,
                focused,
            );
        }
    }
}

#[cfg(test)]
/// Renderiza la ventana completa a un bitmap en memoria (600x400 escalado por `k`).
pub(crate) fn render(view: &View, dark: bool, k: f32) -> Bitmap {
    let w = px(BASE_W, k) as i32;
    let h = px(BASE_H, k) as i32;
    let palette = palette(dark);
    let fonts = Fonts::new(k, "Segoe UI");
    let mut bmp = Bitmap::new(w, h);
    {
        let mut c = bmp.canvas();
        let l = layout(&c, &fonts, k, view);
        paint(&mut c, &l, view, &fonts, palette, k, None, None, None);
    }
    bmp
}

// --- Ventana interactiva del instalador ---

enum WorkMsg {
    Step(Txt, f32),
    Done { was_running: bool },
    Failed(String),
}

enum UiCmd {
    None,
    Redraw,
    StartWork,
    Close { exit_code: i32, launch: bool },
}

struct SetupWin {
    targets: Targets,
    view: View,
    palette: Palette,
    scale: f32,
    fonts: Fonts,
    layout: Layout,
    backbuf: Bitmap,
    dirty: bool,
    style: u32,
    hover: Option<Ctrl>,
    pressed: Option<Ctrl>,
    focus: Option<Ctrl>,
    show_focus_ring: bool,
    tracking_mouse: bool,
    work_rx: Option<Receiver<WorkMsg>>,
    work_started: Option<Instant>,
    work_target_t: f32,
    work_display_t: f32,
    work_pending_end: Option<Result<bool, String>>,
    was_running: bool,
    timer_on: bool,
    exit_code: Rc<Cell<i32>>,
}

impl SetupWin {
    fn hit_test(&self, x: f32, y: f32) -> Option<Ctrl> {
        self.layout
            .hits
            .iter()
            .find(|(_, r)| r.contains(x, y))
            .map(|&(c, _)| c)
    }

    fn relayout(&mut self) {
        let mut scratch = Bitmap::new(1, 1);
        let sc = scratch.canvas();
        self.layout = layout(&sc, &self.fonts, self.scale, &self.view);
        self.dirty = true;
    }

    fn rescale(&mut self, new_scale: f32) -> (i32, i32) {
        self.scale = new_scale;
        self.fonts = Fonts::new(new_scale, "Segoe UI");
        let cw = px(BASE_W, new_scale) as i32;
        let ch = px(BASE_H, new_scale) as i32;
        self.backbuf = Bitmap::new(cw, ch);
        self.relayout();
        let dpi = (new_scale * 96.0).round().max(48.0) as u32;
        outer_size(cw, ch, self.style, 0, dpi)
    }

    fn activate(&mut self, ctrl: Ctrl) -> UiCmd {
        match ctrl {
            Ctrl::Desktop => {
                self.view.desktop = !self.view.desktop;
                self.dirty = true;
                UiCmd::Redraw
            }
            Ctrl::Startup => {
                self.view.startup = !self.view.startup;
                self.dirty = true;
                UiCmd::Redraw
            }
            Ctrl::Wipe => {
                self.view.wipe = !self.view.wipe;
                self.dirty = true;
                UiCmd::Redraw
            }
            Ctrl::Primary => match &self.view.phase {
                Phase::Ready | Phase::Failed(_) => UiCmd::StartWork,
                Phase::Done => UiCmd::Close {
                    exit_code: 0,
                    launch: !self.view.uninstall,
                },
                Phase::Working { .. } => UiCmd::None,
            },
            Ctrl::Secondary => self.close_command(),
        }
    }

    fn close_command(&self) -> UiCmd {
        match &self.view.phase {
            Phase::Working { .. } => UiCmd::None,
            Phase::Ready => UiCmd::Close {
                exit_code: 2,
                launch: false,
            },
            Phase::Done => UiCmd::Close {
                exit_code: 0,
                launch: !self.view.uninstall && self.was_running,
            },
            Phase::Failed(_) => UiCmd::Close {
                exit_code: 1,
                launch: false,
            },
        }
    }

    fn advance_work(&mut self) -> (bool, bool) {
        let Some(started) = self.work_started else {
            return (false, false);
        };
        let smooth = anim::system_enabled();
        let prev = self.work_display_t;
        if smooth {
            let diff = (self.work_target_t - self.work_display_t).max(0.0);
            if diff < 0.005 {
                self.work_display_t = self.work_target_t;
            } else {
                self.work_display_t =
                    (self.work_display_t + (diff * 0.22).max(0.025)).min(self.work_target_t);
            }
        } else {
            self.work_display_t = self.work_target_t;
        }
        if let Phase::Working { ref mut t, .. } = self.view.phase {
            *t = self.work_display_t;
        }

        let redraw = (self.work_display_t - prev).abs() > 1e-4;
        let elapsed = started.elapsed();
        let ready_to_end = match &self.work_pending_end {
            Some(Ok(_)) => {
                elapsed >= Duration::from_millis(MIN_WORKING_MS)
                    && (!smooth || self.work_display_t >= 0.995)
            }
            Some(Err(_)) => elapsed >= Duration::from_millis(MIN_WORKING_MS),
            None => false,
        };
        if ready_to_end {
            let ended = self.work_pending_end.take().unwrap();
            self.work_rx = None;
            self.work_started = None;
            match ended {
                Ok(was_running) => {
                    self.was_running = was_running;
                    self.view.phase = Phase::Done;
                }
                Err(msg) => {
                    self.view.phase = Phase::Failed(msg);
                }
            }
            self.hover = None;
            self.pressed = None;
            self.focus = default_focus(&self.view);
            self.relayout();
            return (true, true);
        }
        if redraw {
            self.dirty = true;
        }
        (redraw, false)
    }
}

fn focus_order(view: &View) -> Vec<Ctrl> {
    match (&view.phase, view.uninstall) {
        (Phase::Ready, false) => vec![Ctrl::Desktop, Ctrl::Startup, Ctrl::Secondary, Ctrl::Primary],
        (Phase::Ready, true) => vec![Ctrl::Wipe, Ctrl::Secondary, Ctrl::Primary],
        (Phase::Done, false) => vec![Ctrl::Secondary, Ctrl::Primary],
        (Phase::Done, true) => vec![Ctrl::Primary],
        (Phase::Failed(_), _) => vec![Ctrl::Secondary, Ctrl::Primary],
        (Phase::Working { .. }, _) => Vec::new(),
    }
}

fn default_focus(view: &View) -> Option<Ctrl> {
    match (&view.phase, view.uninstall) {
        (Phase::Working { .. }, _) => None,
        (Phase::Ready, true) => Some(Ctrl::Secondary),
        _ => Some(Ctrl::Primary),
    }
}

fn step_focus(order: &[Ctrl], current: Option<Ctrl>, back: bool) -> Option<Ctrl> {
    if order.is_empty() {
        return None;
    }
    let idx = current.and_then(|c| order.iter().position(|&x| x == c));
    let next = match (idx, back) {
        (Some(i), false) => (i + 1) % order.len(),
        (Some(i), true) => (i + order.len() - 1) % order.len(),
        (None, false) => 0,
        (None, true) => order.len() - 1,
    };
    Some(order[next])
}

fn register_class(hinst: *mut core::ffi::c_void) {
    CLASS_REG.call_once(|| {
        let cls_w = wide_str(OsStr::new(CLASS_NAME));
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(setup_wnd_proc),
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

fn set_close_enabled(hwnd: HWND, enabled: bool) {
    unsafe {
        let menu = GetSystemMenu(hwnd, 0);
        if !menu.is_null() {
            let flag = MF_BYCOMMAND | if enabled { MF_ENABLED } else { MF_GRAYED };
            EnableMenuItem(menu, SC_CLOSE, flag);
        }
    }
}

/// Aviso previo a la ventana principal cuando falla la preparación; true si el usuario pide reintentar.
pub(crate) fn ask_retry(uninstall: bool, detail: &str) -> bool {
    let title = if uninstall {
        lang::t("Quedó algo por borrar", "Some files could not be removed")
    } else {
        lang::t("No se pudo instalar", "Could not install")
    };
    let ask = Ask {
        title: title.to_string(),
        optional: false,
        body: detail.to_string(),
        accept: lang::t("Reintentar", "Try again"),
        decline: lang::t("Cerrar", "Close"),
        danger: false,
    };
    dialog::ask(ptr::null_mut(), &ask, palette(util::app_is_dark()))
}

/// Abre la ventana del instalador o desinstalador; devuelve 0 terminado, 1 falló, 2 cancelado.
pub(crate) fn run(uninstall: bool) -> i32 {
    let cls_w = wide_str(OsStr::new(CLASS_NAME));
    let existing = unsafe { FindWindowW(cls_w.as_ptr(), ptr::null()) };
    if !existing.is_null() {
        unsafe {
            if IsIconic(existing) != 0 {
                ShowWindow(existing, SW_RESTORE);
            } else {
                ShowWindow(existing, SW_SHOW);
            }
            SetForegroundWindow(existing);
        }
        return 2;
    }

    let targets = loop {
        match Targets::resolve() {
            Ok(t) => break t,
            Err(e) => {
                if !ask_retry(uninstall, &e.to_string()) {
                    return 1;
                }
            }
        }
    };
    let settings = Settings::load(&targets.conf.join("settings.json"));
    lang::apply(&settings.language);
    let dark = util::init_app_dark_mode();
    let pal = palette(dark);

    let st = setup::state(&targets);
    let view = View {
        uninstall,
        installed: if st.exe_exists {
            Some(st.version.unwrap_or_default())
        } else {
            None
        },
        dest: targets.dest.display().to_string(),
        conf: targets.conf.display().to_string(),
        desktop: st.desktop,
        startup: st.startup,
        wipe: false,
        phase: Phase::Ready,
    };

    let mut pt: POINT = unsafe { zeroed() };
    let hmon = unsafe {
        GetCursorPos(&mut pt);
        MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST)
    };
    let scale = monitor_scale(hmon, ptr::null_mut());
    let fonts = Fonts::new(scale, "Segoe UI");
    let mut scratch = Bitmap::new(1, 1);
    let l = {
        let sc = scratch.canvas();
        let (mw, mh) = sc.measure("A", &fonts.body);
        if mw <= 0.0 || mh <= 0.0 {
            return 1;
        }
        layout(&sc, &fonts, scale, &view)
    };

    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
    let cw = px(BASE_W, scale) as i32;
    let ch = px(BASE_H, scale) as i32;
    let init_dpi = (scale * 96.0).round().max(48.0) as u32;
    let (win_w, win_h) = outer_size(cw, ch, style, 0, init_dpi);
    let (x, y) = place_on_monitor(hmon, ptr::null_mut(), win_w, win_h);

    let exit_code = Rc::new(Cell::new(2));
    let init_focus = default_focus(&view);
    let mut win = Box::new(SetupWin {
        targets,
        view,
        palette: pal,
        scale,
        fonts,
        layout: l,
        backbuf: Bitmap::new(cw, ch),
        dirty: true,
        style,
        hover: None,
        pressed: None,
        focus: init_focus,
        show_focus_ring: false,
        tracking_mouse: false,
        work_rx: None,
        work_started: None,
        work_target_t: 0.0,
        work_display_t: 0.0,
        work_pending_end: None,
        was_running: false,
        timer_on: false,
        exit_code: Rc::clone(&exit_code),
    });

    let hinst = unsafe { GetModuleHandleW(ptr::null()) };
    register_class(hinst);
    let title_w = wide_str(OsStr::new(APP_NAME));
    let hwnd = unsafe {
        CreateWindowExW(
            0,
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
        return 1;
    }

    let real_dpi = unsafe { GetDpiForWindow(hwnd) };
    if real_dpi > 0 && real_dpi != init_dpi {
        let (rw, rh) = win.rescale(real_dpi as f32 / 96.0);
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

    apply_titlebar_theme(hwnd, pal.dark, false);
    blend_caption(hwnd, pal);
    apply_window_icon(hwnd, ptr::null_mut(), hinst);

    let raw_win = Box::into_raw(win);
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, raw_win as isize);
        ShowWindow(hwnd, SW_SHOWNORMAL);
        SetForegroundWindow(hwnd);
        SetFocus(hwnd);
    }

    let mut msg: MSG = unsafe { zeroed() };
    while unsafe { IsWindow(hwnd) } != 0 {
        let gm = unsafe { GetMessageW(&mut msg, ptr::null_mut(), 0, 0) };
        if gm <= 0 {
            break;
        }
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    exit_code.get()
}

unsafe fn execute_cmd(hwnd: HWND, raw: *mut SetupWin, cmd: UiCmd) {
    match cmd {
        UiCmd::None => {}
        UiCmd::Redraw => {
            InvalidateRect(hwnd, ptr::null(), 0);
        }
        UiCmd::StartWork => {
            let (targets, uninstall, desktop, startup, wipe) = {
                let st = &mut *raw;
                let init_step = if st.view.uninstall {
                    STEP_CLOSING
                } else {
                    STEP_COPYING
                };
                st.view.phase = Phase::Working {
                    step: init_step,
                    t: 0.0,
                };
                st.hover = None;
                st.pressed = None;
                st.focus = None;
                st.work_started = Some(Instant::now());
                st.work_target_t = 0.0;
                st.work_display_t = 0.0;
                st.work_pending_end = None;
                st.relayout();
                (
                    st.targets.clone(),
                    st.view.uninstall,
                    st.view.desktop,
                    st.view.startup,
                    st.view.wipe,
                )
            };
            let (tx, rx) = mpsc::channel::<WorkMsg>();
            {
                let st = &mut *raw;
                st.work_rx = Some(rx);
                st.timer_on = true;
            }
            set_close_enabled(hwnd, false);
            SetTimer(hwnd, TIMER_WORK, anim::FRAME_MS, None);
            InvalidateRect(hwnd, ptr::null(), 0);

            let hwnd_raw = hwnd as isize;
            let spawned = thread::Builder::new()
                .name("setup-worker".to_string())
                .spawn(move || {
                    let notify = || {
                        PostMessageW(hwnd_raw as HWND, WM_APP_SETUP, 0, 0);
                    };
                    let progress = |step: Txt, t: f32| {
                        let _ = tx.send(WorkMsg::Step(step, t));
                        notify();
                    };
                    let end = if uninstall {
                        setup::uninstall(&targets, wipe, &progress)
                            .map(|()| WorkMsg::Done { was_running: false })
                            .unwrap_or_else(WorkMsg::Failed)
                    } else {
                        match std::env::current_exe() {
                            Ok(src) => setup::install(&targets, &src, desktop, startup, &progress)
                                .map(|out| WorkMsg::Done {
                                    was_running: out.was_running,
                                })
                                .unwrap_or_else(WorkMsg::Failed),
                            Err(e) => WorkMsg::Failed(format!("{}\n{}", lang::pick(COPY_ERROR), e)),
                        }
                    };
                    let _ = tx.send(end);
                    notify();
                });
            if let Err(e) = spawned {
                KillTimer(hwnd, TIMER_WORK);
                set_close_enabled(hwnd, true);
                let base = if uninstall {
                    lang::pick(REMOVE_ERROR)
                } else {
                    lang::pick(COPY_ERROR)
                };
                {
                    let st = &mut *raw;
                    st.work_rx = None;
                    st.work_started = None;
                    st.work_pending_end = None;
                    st.timer_on = false;
                    st.view.phase = Phase::Failed(format!("{base}\n{e}"));
                    st.focus = default_focus(&st.view);
                    st.relayout();
                }
                InvalidateRect(hwnd, ptr::null(), 0);
            }
        }
        UiCmd::Close { exit_code, launch } => {
            let targets = {
                let st = &*raw;
                st.exit_code.set(exit_code);
                if launch {
                    Some(st.targets.clone())
                } else {
                    None
                }
            };
            if let Some(t) = targets {
                setup::launch_installed(&t);
            }
            DestroyWindow(hwnd);
        }
    }
}

unsafe extern "system" fn setup_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_ERASEBKGND {
        return 1;
    }

    let raw = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SetupWin;
    if raw.is_null() {
        if msg == WM_NCDESTROY {
            PostThreadMessageW(GetCurrentThreadId(), WM_NULL, 0, 0);
            PostQuitMessage(0);
        }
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
                        let press = st.pressed.filter(|&c| st.hover == Some(c));
                        let foc = if st.show_focus_ring { st.focus } else { None };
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
                if let Some(hit) = st.hit_test(x, y) {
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
            let (release, cmd) = {
                let st = &mut *raw;
                if let Some(pressed) = st.pressed.take() {
                    let hit = st.hit_test(x, y);
                    st.hover = hit;
                    st.dirty = true;
                    let cmd = if hit == Some(pressed) {
                        st.activate(pressed)
                    } else {
                        UiCmd::Redraw
                    };
                    (true, cmd)
                } else {
                    (false, UiCmd::None)
                }
            };
            if release {
                ReleaseCapture();
            }
            execute_cmd(hwnd, raw, cmd);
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
            let shift = (GetKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0;
            let cmd = {
                let st = &mut *raw;
                match vk {
                    VK_TAB | VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN => {
                        let back = (vk == VK_TAB && shift) || vk == VK_LEFT || vk == VK_UP;
                        let order = focus_order(&st.view);
                        if let Some(next) = step_focus(&order, st.focus, back) {
                            st.focus = Some(next);
                            st.show_focus_ring = true;
                            st.dirty = true;
                            UiCmd::Redraw
                        } else {
                            UiCmd::None
                        }
                    }
                    VK_RETURN | VK_SPACE => {
                        if repeat {
                            UiCmd::None
                        } else if let Some(ctrl) = st.focus {
                            st.activate(ctrl)
                        } else {
                            UiCmd::None
                        }
                    }
                    VK_ESCAPE => {
                        if repeat {
                            UiCmd::None
                        } else {
                            st.close_command()
                        }
                    }
                    _ => UiCmd::None,
                }
            };
            execute_cmd(hwnd, raw, cmd);
            0
        }
        WM_APP_SETUP => {
            let (redraw, finished) = {
                let st = &mut *raw;
                let mut step_changed = false;
                if let Some(ref rx) = st.work_rx {
                    while let Ok(m) = rx.try_recv() {
                        match m {
                            WorkMsg::Step(step, t) => {
                                st.work_target_t = t.clamp(0.0, 1.0);
                                if let Phase::Working {
                                    step: ref mut s, ..
                                } = st.view.phase
                                {
                                    if *s != step {
                                        *s = step;
                                        step_changed = true;
                                    }
                                }
                            }
                            WorkMsg::Done { was_running } => {
                                st.work_target_t = 1.0;
                                st.work_pending_end = Some(Ok(was_running));
                            }
                            WorkMsg::Failed(msg) => {
                                st.work_pending_end = Some(Err(msg));
                            }
                        }
                    }
                }
                if step_changed {
                    st.relayout();
                }
                let (r, fin) = st.advance_work();
                if fin {
                    st.timer_on = false;
                }
                (r || step_changed, fin)
            };
            if finished {
                KillTimer(hwnd, TIMER_WORK);
                set_close_enabled(hwnd, true);
            }
            if redraw {
                InvalidateRect(hwnd, ptr::null(), 0);
            }
            0
        }
        WM_TIMER if wparam == TIMER_WORK => {
            let (redraw, finished) = {
                let st = &mut *raw;
                let (r, fin) = st.advance_work();
                if fin {
                    st.timer_on = false;
                }
                (r, fin)
            };
            if finished {
                KillTimer(hwnd, TIMER_WORK);
                set_close_enabled(hwnd, true);
            }
            if redraw {
                InvalidateRect(hwnd, ptr::null(), 0);
            }
            0
        }
        WM_SETTINGCHANGE => {
            if util::refresh_app_dark_mode() {
                let pal = palette(util::app_is_dark());
                {
                    let st = &mut *raw;
                    st.palette = pal;
                    st.dirty = true;
                }
                apply_titlebar_theme(hwnd, pal.dark, true);
                blend_caption(hwnd, pal);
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
            let cmd = (&*raw).close_command();
            execute_cmd(hwnd, raw, cmd);
            0
        }
        WM_NCDESTROY => {
            KillTimer(hwnd, TIMER_WORK);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            drop(Box::from_raw(raw));
            PostThreadMessageW(GetCurrentThreadId(), WM_NULL, 0, 0);
            PostQuitMessage(0);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn sample_view(uninstall: bool, installed: Option<&str>, wipe: bool, phase: Phase) -> View {
        View {
            uninstall,
            installed: installed.map(str::to_string),
            dest: r"C:\Users\Ana\AppData\Local\AIQuotaBar".to_string(),
            conf: r"C:\Users\Ana\AppData\Roaming\ai-quota-bar".to_string(),
            desktop: false,
            startup: true,
            wipe,
            phase,
        }
    }

    fn all_views() -> Vec<(&'static str, View)> {
        let err = lang::pick(COPY_ERROR).to_string();
        let long_err = (1..=25)
            .map(|i| format!(r"C:\Users\Ana\AppData\Local\AIQuotaBar\archivo_bloqueado_{i}.dll"))
            .collect::<Vec<_>>()
            .join("\n");
        vec![
            (
                "install_ready",
                sample_view(false, None, false, Phase::Ready),
            ),
            (
                "update_ready",
                sample_view(false, Some("1.0.0"), false, Phase::Ready),
            ),
            (
                "update_unknown_ver",
                sample_view(false, Some(""), false, Phase::Ready),
            ),
            (
                "reinstall_ready",
                sample_view(false, Some(env!("CARGO_PKG_VERSION")), false, Phase::Ready),
            ),
            (
                "install_working",
                sample_view(
                    false,
                    None,
                    false,
                    Phase::Working {
                        step: STEP_COPYING,
                        t: 0.6,
                    },
                ),
            ),
            (
                "update_working",
                sample_view(
                    false,
                    Some("1.0.0"),
                    false,
                    Phase::Working {
                        step: STEP_COPYING,
                        t: 0.6,
                    },
                ),
            ),
            ("install_done", sample_view(false, None, false, Phase::Done)),
            (
                "install_failed",
                sample_view(false, None, false, Phase::Failed(err.clone())),
            ),
            (
                "install_failed_long",
                sample_view(false, None, false, Phase::Failed(long_err.clone())),
            ),
            (
                "uninstall_ready",
                sample_view(true, Some("1.0.0"), false, Phase::Ready),
            ),
            (
                "uninstall_working",
                sample_view(
                    true,
                    Some("1.0.0"),
                    false,
                    Phase::Working {
                        step: STEP_COPYING,
                        t: 0.6,
                    },
                ),
            ),
            (
                "uninstall_done_keep",
                sample_view(true, Some("1.0.0"), false, Phase::Done),
            ),
            (
                "uninstall_done_wipe",
                sample_view(true, Some("1.0.0"), true, Phase::Done),
            ),
            (
                "uninstall_failed",
                sample_view(true, Some("1.0.0"), false, Phase::Failed(err)),
            ),
            (
                "uninstall_failed_long",
                sample_view(true, Some("1.0.0"), false, Phase::Failed(long_err)),
            ),
        ]
    }

    fn assert_layout_ok(tag: &str, view: &View, k: f32, check_no_clip: bool) {
        let fonts = Fonts::new(k, "Segoe UI");
        let mut bmp = Bitmap::new(px(BASE_W, k) as i32, px(BASE_H, k) as i32);
        let c = bmp.canvas();
        let l = layout(&c, &fonts, k, view);
        let content_x = l.side_w + px(28.0, k);
        let content_right = l.client_w - px(28.0, k);

        assert!(
            l.content_bottom <= l.footer_top + 0.5,
            "{tag} (k={k}): contenido ({}) pisa el pie ({})",
            l.content_bottom,
            l.footer_top
        );

        for b in &l.buttons {
            assert!(
                b.rect.x >= content_x - 0.5 && b.rect.right() <= content_right + 0.5,
                "{tag} (k={k}): botón {:?} fuera de la columna ({:?})",
                b.label,
                b.rect
            );
            assert!(
                b.rect.y >= 0.0 && b.rect.bottom() <= l.client_h + 0.5,
                "{tag} (k={k}): botón {:?} fuera del alto ({:?})",
                b.label,
                b.rect
            );
        }
        for i in 0..l.buttons.len() {
            for j in (i + 1)..l.buttons.len() {
                let a = l.buttons[i].rect;
                let b = l.buttons[j].rect;
                let sep = a.right() <= b.x + 0.5
                    || b.right() <= a.x + 0.5
                    || a.bottom() <= b.y + 0.5
                    || b.bottom() <= a.y + 0.5;
                assert!(sep, "{tag} (k={k}): botones solapados: {:?} y {:?}", a, b);
            }
        }

        if check_no_clip {
            assert!(
                c.measure(APP_TITLE, &fonts.group).0 <= l.brand_rect.w + 0.5,
                "{tag} (k={k}): marca recortada"
            );
            assert!(
                c.measure(&l.version_text, &fonts.small).0 <= l.version_rect.w + 0.5,
                "{tag} (k={k}): versión recortada: {:?}",
                l.version_text
            );
            let title_w = c.measure(&l.title_text, &fonts.title).0;
            let title_wrap_h = c
                .measure_wrapped(&l.title_text, &fonts.title, l.title_rect.w)
                .1;
            assert!(
                title_w <= l.title_rect.w + 0.5 && title_wrap_h <= l.title_rect.h + 0.5,
                "{tag} (k={k}): título {:?} recortado (w={title_w} > {})",
                l.title_text,
                l.title_rect.w
            );
            for b in &l.buttons {
                let max_tw = (b.rect.w - px(16.0, k)).max(px(12.0, k));
                let font = if b.primary {
                    &fonts.row_title
                } else {
                    &fonts.body
                };
                assert_eq!(
                    fit_ellipsis(&c, &b.label, font, max_tw),
                    b.label,
                    "{tag} (k={k}): texto de botón recortado: {:?}",
                    b.label
                );
            }
            for row in &l.rows {
                let wrap_h = c
                    .measure_wrapped(&row.title, &fonts.row_title, row.title_rect.w)
                    .1;
                assert!(
                    wrap_h <= row.title_rect.h + 0.5,
                    "{tag} (k={k}): título de fila recortado: {:?}",
                    row.title
                );
                if let Some((_, cr)) = row.ctrl {
                    assert!(
                        row.title_rect.right() <= cr.x + 0.5,
                        "{tag} (k={k}): título de fila pisa interruptor: {:?}",
                        row.title
                    );
                }
                if let Some(dr) = row.desc_rect {
                    assert!(
                        row.title_rect.bottom() <= dr.y + 0.5
                            && dr.bottom() <= row.rect.bottom() + 0.5,
                        "{tag} (k={k}): descripción fuera de fila: {:?}",
                        row.title
                    );
                } else {
                    assert!(
                        row.title_rect.bottom() <= row.rect.bottom() + 0.5,
                        "{tag} (k={k}): título fuera de fila: {:?}",
                        row.title
                    );
                }
            }
        }
    }

    #[test]
    fn layout_fits() {
        let _token = gfx::Token::start().expect("GDI+ debe iniciar");
        for k in [1.0f32, 1.5f32] {
            for (tag, view) in all_views() {
                assert_layout_ok(tag, &view, k, false);
            }
        }
    }

    #[test]
    fn focus_order_and_step_cover_all_phases() {
        let ready_in = sample_view(false, None, false, Phase::Ready);
        assert_eq!(default_focus(&ready_in), Some(Ctrl::Primary));
        let ord = focus_order(&ready_in);
        assert_eq!(
            step_focus(&ord, Some(Ctrl::Primary), false),
            Some(Ctrl::Desktop)
        );
        assert_eq!(
            step_focus(&ord, Some(Ctrl::Desktop), true),
            Some(Ctrl::Primary)
        );

        let ready_un = sample_view(true, Some("1.0.0"), false, Phase::Ready);
        assert_eq!(default_focus(&ready_un), Some(Ctrl::Secondary));

        let working = sample_view(
            false,
            None,
            false,
            Phase::Working {
                step: STEP_COPYING,
                t: 0.5,
            },
        );
        assert!(focus_order(&working).is_empty());
        assert_eq!(default_focus(&working), None);
        assert_eq!(step_focus(&focus_order(&working), None, false), None);
    }

    #[test]
    #[ignore]
    fn capture_setup_to_png() {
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

        for k in [1.0f32, 1.5f32] {
            for (name, view) in all_views() {
                assert_layout_ok(&format!("{tag}/{name}"), &view, k, true);
            }
        }

        let err = lang::pick(COPY_ERROR).to_string();
        let captures = [
            (
                "1_instalar.png",
                sample_view(false, None, false, Phase::Ready),
            ),
            (
                "2_actualizar.png",
                sample_view(false, Some("1.0.0"), false, Phase::Ready),
            ),
            (
                "3_avance.png",
                sample_view(
                    false,
                    None,
                    false,
                    Phase::Working {
                        step: STEP_COPYING,
                        t: 0.6,
                    },
                ),
            ),
            ("4_listo.png", sample_view(false, None, false, Phase::Done)),
            (
                "5_error.png",
                sample_view(false, None, false, Phase::Failed(err)),
            ),
            (
                "6_desinstalar.png",
                sample_view(true, Some("1.0.0"), false, Phase::Ready),
            ),
            (
                "7_desinstalado.png",
                sample_view(true, Some("1.0.0"), false, Phase::Done),
            ),
        ];

        let out_dir = PathBuf::from("target/setup-captures").join(format!("{}-{}", tag, mode));
        for (file, view) in captures {
            let bmp = render(&view, dark, 1.0);
            assert_eq!(bmp.width(), 600);
            assert_eq!(bmp.height(), 400);
            bmp.save_png(&out_dir.join(file)).expect("guardar PNG");
        }
    }
}
