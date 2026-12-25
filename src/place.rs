// Posición del widget flotante por monitor, con recuperación al desconectar o reconectar pantallas.
use std::mem::{size_of, zeroed};
use std::ptr;

use windows_sys::Win32::Foundation::{LPARAM, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    EnumDisplayDevicesW, EnumDisplayMonitors, GetMonitorInfoW, DISPLAY_DEVICEW,
    DISPLAY_DEVICE_ACTIVE, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;

const EDD_GET_DEVICE_INTERFACE_NAME: u32 = 1;

pub const MAX_SAVED: usize = 4;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedPos {
    pub monitor: String,
    pub right: i32,
    pub bottom: i32,
}

#[derive(Clone)]
pub struct Monitor {
    pub id: String,
    pub bounds: RECT,
    pub work: RECT,
    pub primary: bool,
}

/// Extrae el modelo (segundo segmento `#`) de un id de interfaz de dispositivo.
fn monitor_model(id: &str) -> Option<&str> {
    let mut parts = id.split('#');
    let _prefix = parts.next()?;
    let model = parts.next()?;
    parts.next()?;
    if model.is_empty() {
        None
    } else {
        Some(model)
    }
}

/// Busca un monitor por id exacto o, si es único, por modelo.
pub fn find<'a>(id: &str, monitors: &'a [Monitor]) -> Option<&'a Monitor> {
    if let Some(m) = monitors.iter().find(|m| m.id == id) {
        return Some(m);
    }
    // La misma pantalla puede recibir otro id de instancia en otro puerto o conexión.
    let model = monitor_model(id)?;
    let mut matches = monitors
        .iter()
        .filter(|m| monitor_model(&m.id) == Some(model));
    let first = matches.next()?;
    if matches.next().is_some() {
        None
    } else {
        Some(first)
    }
}

fn clamp_axis(pos: i64, min: i32, max_edge: i32, size: i32) -> i32 {
    let lo = min as i64;
    let hi = max_edge as i64 - size as i64;
    pos.min(hi).max(lo) as i32
}

/// Resuelve las coordenadas (x, y) donde ubicar el widget flotante según las posiciones guardadas.
pub fn resolve(
    saved: &[SavedPos],
    monitors: &[Monitor],
    w: i32,
    h: i32,
    margin: i32,
) -> Option<(i32, i32)> {
    if monitors.is_empty() {
        return None;
    }
    for entry in saved {
        if let Some(mon) = find(&entry.monitor, monitors) {
            let x = clamp_axis(
                mon.bounds.right as i64 - entry.right as i64 - w as i64,
                mon.bounds.left,
                mon.bounds.right,
                w,
            );
            let y = clamp_axis(
                mon.bounds.bottom as i64 - entry.bottom as i64 - h as i64,
                mon.bounds.top,
                mon.bounds.bottom,
                h,
            );
            return Some((x, y));
        }
    }
    let mon = monitors.iter().find(|m| m.primary).unwrap_or(&monitors[0]);
    let x = mon.work.right - w - margin;
    let y = mon.work.bottom - h - margin;
    Some((x, y))
}

/// Guarda la posición en `mon` conservando prioridad para monitores ausentes.
pub fn remember(saved: &mut Vec<SavedPos>, monitors: &[Monitor], win: RECT, mon: &Monitor) {
    saved.retain(|p| find(&p.monitor, monitors).is_none());
    saved.push(SavedPos {
        monitor: mon.id.clone(),
        right: mon.bounds.right - win.right,
        bottom: mon.bounds.bottom - win.bottom,
    });
    while saved.len() > MAX_SAVED {
        saved.remove(0);
    }
}

/// Devuelve el monitor con mayor área de intersección con `rect`.
pub fn monitor_at<'a>(rect: RECT, monitors: &'a [Monitor]) -> Option<&'a Monitor> {
    let mut best: Option<(&Monitor, i64)> = None;
    for m in monitors {
        let ix0 = rect.left.max(m.bounds.left);
        let iy0 = rect.top.max(m.bounds.top);
        let ix1 = rect.right.min(m.bounds.right);
        let iy1 = rect.bottom.min(m.bounds.bottom);
        if ix1 > ix0 && iy1 > iy0 {
            let area = (ix1 - ix0) as i64 * (iy1 - iy0) as i64;
            if best.is_none_or(|(_, a)| area > a) {
                best = Some((m, area));
            }
        }
    }
    best.map(|(m, _)| m)
}

fn utf16z(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

unsafe extern "system" fn enum_mon_proc(
    hmon: HMONITOR,
    _hdc: HDC,
    _rc: *mut RECT,
    data: LPARAM,
) -> i32 {
    let out = &mut *(data as *mut Vec<Monitor>);
    let mut mi: MONITORINFOEXW = zeroed();
    mi.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if GetMonitorInfoW(hmon, &mut mi as *mut MONITORINFOEXW as *mut MONITORINFO) == 0 {
        return 1;
    }

    let mut id = String::new();
    let mut dev_num = 0u32;
    loop {
        let mut dd: DISPLAY_DEVICEW = zeroed();
        dd.cb = size_of::<DISPLAY_DEVICEW>() as u32;
        if EnumDisplayDevicesW(
            mi.szDevice.as_ptr(),
            dev_num,
            &mut dd,
            EDD_GET_DEVICE_INTERFACE_NAME,
        ) == 0
        {
            break;
        }
        if (dd.StateFlags & DISPLAY_DEVICE_ACTIVE) != 0 {
            let cand = utf16z(&dd.DeviceID);
            if !cand.is_empty() {
                id = cand;
                break;
            }
        }
        dev_num += 1;
    }
    if id.is_empty() {
        id = utf16z(&mi.szDevice);
    }

    out.push(Monitor {
        id,
        bounds: mi.monitorInfo.rcMonitor,
        work: mi.monitorInfo.rcWork,
        primary: (mi.monitorInfo.dwFlags & MONITORINFOF_PRIMARY) != 0,
    });
    1
}

/// Enumera los monitores conectados con sus áreas e identificador estable.
pub fn monitors() -> Vec<Monitor> {
    let mut out = Vec::new();
    unsafe {
        EnumDisplayMonitors(
            ptr::null_mut(),
            ptr::null(),
            Some(enum_mon_proc),
            &mut out as *mut Vec<Monitor> as LPARAM,
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    fn mon(id: &str, bounds: RECT, work: RECT, primary: bool) -> Monitor {
        Monitor {
            id: id.to_string(),
            bounds,
            work,
            primary,
        }
    }

    fn main_mon() -> Monitor {
        mon(
            r"\\?\DISPLAY#AUS2719#5&16a1dd77&0&UID4357#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}",
            rect(0, 0, 1920, 1080),
            rect(0, 0, 1920, 1040),
            true,
        )
    }

    fn phone_mon() -> Monitor {
        mon(
            r"\\?\DISPLAY#PHN1234#4&1a2b3c4d&0&UID100#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}",
            rect(-1440, -1114, 0, 1446),
            rect(-1440, -1114, 0, 1446),
            false,
        )
    }

    #[test]
    fn absent_monitor_falls_back_and_replug_restores_original_pos() {
        let main = main_mon();
        let phone = phone_mon();
        let mut saved = Vec::new();
        let w = 320;
        let h = 180;
        let win_on_phone = rect(-400, 100, -400 + w, 100 + h);
        remember(&mut saved, &[main.clone(), phone.clone()], win_on_phone, &phone);

        // Sin el celular: esquina inferior derecha del área de trabajo del principal.
        assert_eq!(
            resolve(&saved, &[main.clone()], w, h, 16),
            Some((1920 - w - 16, 1040 - h - 16))
        );

        // Al reconectar el celular: vuelve exactamente a su posición original.
        assert_eq!(
            resolve(&saved, &[main, phone], w, h, 16),
            Some((-400, 100))
        );
    }

    #[test]
    fn dragging_on_main_while_other_absent_preserves_absent_priority() {
        let main = main_mon();
        let phone = phone_mon();
        let mut saved = Vec::new();
        let w = 300;
        let h = 160;

        remember(
            &mut saved,
            &[main.clone(), phone.clone()],
            rect(-500, -200, -500 + w, -200 + h),
            &phone,
        );

        // Celular desconectado: el usuario arrastra el widget en el monitor principal.
        let dragged = rect(120, 80, 120 + w, 80 + h);
        remember(&mut saved, &[main.clone()], dragged, &main);
        assert_eq!(saved.len(), 2);
        assert_eq!(saved[0].monitor, phone.id);
        assert_eq!(saved[1].monitor, main.id);

        // Sin el celular resuelve a la posición arrastrada en el principal.
        assert_eq!(resolve(&saved, &[main.clone()], w, h, 16), Some((120, 80)));

        // Al reconectar el celular vuelve a tener prioridad y resuelve allí.
        assert_eq!(
            resolve(&saved, &[main, phone], w, h, 16),
            Some((-500, -200))
        );
    }

    #[test]
    fn offscreen_and_resolution_shrink_clamp_inside_bounds() {
        let main = main_mon();
        let w = 300;
        let h = 200;

        // Off-screen negativo (muy a la derecha/abajo).
        let neg = [SavedPos {
            monitor: main.id.clone(),
            right: -500,
            bottom: -400,
        }];
        assert_eq!(
            resolve(&neg, &[main.clone()], w, h, 16),
            Some((1920 - w, 1080 - h))
        );

        // Off-screen enorme (muy a la izquierda/arriba).
        let huge = [SavedPos {
            monitor: main.id.clone(),
            right: 50_000,
            bottom: 50_000,
        }];
        assert_eq!(resolve(&huge, &[main.clone()], w, h, 16), Some((0, 0)));

        // Encogimiento de resolución: posición guardada en 1920x1080 cae dentro de 1280x720.
        let mut saved = Vec::new();
        remember(&mut saved, &[main.clone()], rect(100, 100, 100 + w, 100 + h), &main);
        let shrunk = mon(&main.id, rect(0, 0, 1280, 720), rect(0, 0, 1280, 680), true);
        let (x, y) = resolve(&saved, &[shrunk], w, h, 16).unwrap();
        assert!(x >= 0 && x + w <= 1280);
        assert!(y >= 0 && y + h <= 720);
    }

    #[test]
    fn negative_coordinates_and_window_larger_than_monitor() {
        let phone = phone_mon();
        let w = 350;
        let h = 220;
        let mut saved = Vec::new();
        let win = rect(-1440, -1114, -1440 + w, -1114 + h);
        remember(&mut saved, &[phone.clone()], win, &phone);
        assert_eq!(
            resolve(&saved, &[phone.clone()], w, h, 16),
            Some((-1440, -1114))
        );

        // Ventana más grande que el monitor: gana el borde izquierdo y superior.
        let tiny = mon(
            &phone.id,
            rect(-800, -600, -400, -300),
            rect(-800, -600, -400, -300),
            false,
        );
        assert_eq!(resolve(&saved, &[tiny], 600, 500, 16), Some((-800, -600)));

        // Sin monitores devuelve None.
        assert_eq!(resolve(&saved, &[], w, h, 16), None);
    }

    #[test]
    fn model_fallback_unique_vs_ambiguous_and_plain_device_id() {
        let old_id = r"\\?\DISPLAY#AUS2719#5&16a1dd77&0&UID4357#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}";
        let new_port = mon(
            r"\\?\DISPLAY#AUS2719#5&99999999&0&UID9999#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}",
            rect(0, 0, 1920, 1080),
            rect(0, 0, 1920, 1040),
            true,
        );
        let second_same_model = mon(
            r"\\?\DISPLAY#AUS2719#5&88888888&0&UID8888#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}",
            rect(1920, 0, 3840, 1080),
            rect(1920, 0, 3840, 1040),
            false,
        );

        // Único monitor con ese modelo → coincide.
        assert_eq!(find(old_id, &[new_port.clone()]).map(|m| m.id.as_str()), Some(new_port.id.as_str()));
        // Dos monitores con ese modelo → ambiguo → None.
        assert!(find(old_id, &[new_port.clone(), second_same_model]).is_none());
        // Id sin segmentos `#` solo coincide exacto.
        let plain = mon(r"\\.\DISPLAY2", rect(0, 0, 1920, 1080), rect(0, 0, 1920, 1040), false);
        assert!(find(r"\\.\DISPLAY2", &[plain.clone()]).is_some());
        assert!(find(r"\\.\DISPLAY1", &[plain]).is_none());
    }

    #[test]
    fn max_saved_cap_drops_oldest_from_front() {
        let mut saved = Vec::new();
        for i in 0..(MAX_SAVED + 2) {
            let m = mon(
                &format!(r"\\?\DISPLAY#MOD{}#1&0&UID{}#{{guid}}", i, i),
                rect(0, 0, 1920, 1080),
                rect(0, 0, 1920, 1040),
                true,
            );
            remember(&mut saved, &[m.clone()], rect(10, 20, 210, 120), &m);
        }
        assert_eq!(saved.len(), MAX_SAVED);
        assert!(saved[0].monitor.contains("MOD2"));
        assert!(saved[MAX_SAVED - 1].monitor.contains("MOD5"));
    }

    #[test]
    fn remember_and_resolve_round_trip_and_monitor_at() {
        let main = main_mon();
        let phone = phone_mon();
        let mons = [main.clone(), phone.clone()];
        let w = 280;
        let h = 150;

        // Ventana cruzando ambos monitores con mayor área en `phone`.
        let win = rect(-200, 300, -200 + w, 300 + h);
        let chosen = monitor_at(win, &mons).unwrap();
        assert_eq!(chosen.id, phone.id);

        // Fuera de todos los monitores → None.
        assert!(monitor_at(rect(5000, 5000, 5200, 5100), &mons).is_none());

        // Round-trip dentro del monitor devuelve exactamente (x, y).
        let exact = rect(-1000, 50, -1000 + w, 50 + h);
        let mut saved = Vec::new();
        remember(&mut saved, &mons, exact, &phone);
        assert_eq!(resolve(&saved, &mons, w, h, 16), Some((-1000, 50)));
    }
}
