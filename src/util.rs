// Utilidades compartidas: tiempo UTC/local con reglas DST de Windows, formato y escritura atómica.
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use windows_sys::Win32::Foundation::SYSTEMTIME;
use windows_sys::Win32::Storage::FileSystem::{
    MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, REG_DWORD,
};
use windows_sys::Win32::System::Time::{
    GetDynamicTimeZoneInformation, SystemTimeToTzSpecificLocalTimeEx,
    DYNAMIC_TIME_ZONE_INFORMATION,
};

use crate::gfx::Color;
use crate::lang::{self, tx, Lang, Txt};

/// Una respuesta del modelo: hora (ms UTC), sesión, clave de deduplicación, [input, output, cacheW, cacheR], proyecto, modelo y cacheW de 1 h.
#[derive(Clone, Debug)]
pub struct Rec {
    pub t: i64,
    pub s: Option<String>,
    pub k: Option<String>,
    pub u: [i64; 4],
    pub p: Option<Arc<str>>,
    pub m: Option<Arc<str>>,
    pub h: i64,
}

/// Tokens nuevos: entrada, salida y escritura de caché (excluye caché releída).
pub fn new_tokens(u: &[i64; 4]) -> i64 {
    u[0].saturating_add(u[1]).saturating_add(u[2])
}

/// Instante desde el que cuenta el porcentaje cuando el proveedor devuelve el cupo antes de tiempo: misma hora de
/// reinicio, pero el uso cae a la mitad o menos. `prev` es (porcentaje, reinicio, instante ya guardado).
// ponytail: subir de plan a mitad de ventana también baja el porcentaje y se toma como devolución; comparar el plan si llega a molestar.
pub fn early_reset_since(
    prev: (f64, Option<i64>, Option<i64>),
    prev_at: i64,
    pct: f64,
    reset_at: Option<i64>,
) -> Option<i64> {
    const SAME_WINDOW_MS: u64 = 30 * 60_000;
    const MIN_DROP: f64 = 3.0;
    let (prev_pct, prev_reset, since) = prev;
    if prev_reset?.abs_diff(reset_at?) >= SAME_WINDOW_MS {
        return None;
    }
    if pct <= prev_pct / 2.0 && prev_pct - pct >= MIN_DROP {
        Some(prev_at)
    } else {
        since
    }
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Formato abreviado de tokens igual que en C#: 33.9M, 120.1K, punto decimal, un decimal opcional.
pub fn fmt_tokens(n: f64) -> String {
    if !n.is_finite() {
        return "0".to_string();
    }
    if n >= 1e9 {
        fmt_scaled(n / 1e9, 'B')
    } else if n >= 1e6 {
        fmt_scaled(n / 1e6, 'M')
    } else if n >= 1e3 {
        fmt_scaled(n / 1e3, 'K')
    } else {
        let r = n.round();
        if r == 0.0 {
            "0".to_string()
        } else {
            format!("{:.0}", r)
        }
    }
}

fn fmt_scaled(v: f64, suffix: char) -> String {
    let rounded = (v * 10.0).round() / 10.0;
    let s = format!("{:.1}", rounded);
    let trimmed = s.strip_suffix(".0").unwrap_or(&s);
    format!("{}{}", trimmed, suffix)
}

/// Días desde 1970-01-01 para una fecha gregoriana (algoritmo de Hinnant).
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = y - if m <= 2 { 1 } else { 0 };
    let era = y.div_euclid(400);
    let yoe = (y - era * 400) as u64;
    let m = m as u64;
    let d = d as u64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe as i64 - 719468
}

/// Fecha gregoriana (año, mes, día) a partir de días desde 1970-01-01.
pub fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    let y = y + if m <= 2 { 1 } else { 0 };
    (y as i32, m, d)
}

fn days_in_month(y: i64, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

/// Parsea un timestamp ISO-8601 a milisegundos UTC (con o sin fracción y con Z, ±HH:MM, ±HHMM o sin offset).
pub fn parse_iso_ms(s: &str) -> Option<i64> {
    let b = s.trim().as_bytes();
    if b.len() < 19 {
        return None;
    }
    let y = parse_digits(&b[0..4])? as i64;
    if b[4] != b'-' {
        return None;
    }
    let mo = parse_digits(&b[5..7])?;
    if b[7] != b'-' {
        return None;
    }
    let d = parse_digits(&b[8..10])?;
    if !matches!(b[10], b'T' | b't' | b' ') {
        return None;
    }
    let hh = parse_digits(&b[11..13])?;
    if b[13] != b':' {
        return None;
    }
    let mm = parse_digits(&b[14..16])?;
    if b[16] != b':' {
        return None;
    }
    let ss = parse_digits(&b[17..19])?;

    if !(1..=12).contains(&mo)
        || d < 1
        || d > days_in_month(y, mo)
        || hh > 23
        || mm > 59
        || ss > 60
    {
        return None;
    }

    let mut pos = 19;
    let mut ms: i64 = 0;
    if pos < b.len() && (b[pos] == b'.' || b[pos] == b',') {
        pos += 1;
        let frac_start = pos;
        let mut scale = 100i64;
        while pos < b.len() && b[pos].is_ascii_digit() {
            if scale > 0 {
                ms += (b[pos] - b'0') as i64 * scale;
                scale /= 10;
            }
            pos += 1;
        }
        if pos == frac_start {
            return None;
        }
    }

    let mut offset_secs: i64 = 0;
    if pos < b.len() {
        match b[pos] {
            b'Z' | b'z' => {
                pos += 1;
            }
            b'+' | b'-' => {
                let sign = if b[pos] == b'+' { 1i64 } else { -1i64 };
                pos += 1;
                if pos + 2 > b.len() {
                    return None;
                }
                let oh = parse_digits(&b[pos..pos + 2])? as i64;
                pos += 2;
                let om = if pos < b.len() {
                    if b[pos] == b':' {
                        pos += 1;
                    }
                    if pos + 2 > b.len() {
                        return None;
                    }
                    let m_val = parse_digits(&b[pos..pos + 2])? as i64;
                    pos += 2;
                    m_val
                } else {
                    0
                };
                if oh > 23 || om > 59 {
                    return None;
                }
                offset_secs = sign * (oh * 3600 + om * 60);
            }
            _ => return None,
        }
    }
    if pos != b.len() {
        return None;
    }

    let days = days_from_civil(y, mo, d);
    let secs = days * 86400 + hh as i64 * 3600 + mm as i64 * 60 + ss.min(59) as i64 - offset_secs;
    Some(secs * 1000 + ms)
}

/// Parsea una fecha HTTP (IMF-fixdate, ej. "Wed, 21 Oct 2015 07:28:00 GMT") a ms UTC.
pub fn parse_http_date_ms(s: &str) -> Option<i64> {
    let parts: Vec<&str> = s.trim().split_whitespace().collect();
    if parts.len() < 5 {
        return None;
    }
    // IMF-fixdate: "Wed, 21 Oct 2015 07:28:00 GMT"
    let (day_s, mon_s, year_s, time_s) = if parts[0].ends_with(',') && parts.len() >= 6 {
        (parts[1], parts[2], parts[3], parts[4])
    } else {
        return None;
    };
    let d: u32 = day_s.parse().ok()?;
    let mo = match mon_s {
        "Jan" => 1,
        "Feb" => 2,
        "Mar" => 3,
        "Apr" => 4,
        "May" => 5,
        "Jun" => 6,
        "Jul" => 7,
        "Aug" => 8,
        "Sep" => 9,
        "Oct" => 10,
        "Nov" => 11,
        "Dec" => 12,
        _ => return None,
    };
    let y: i64 = year_s.parse().ok()?;
    let tb = time_s.as_bytes();
    if tb.len() != 8 || tb[2] != b':' || tb[5] != b':' {
        return None;
    }
    let hh = parse_digits(&tb[0..2])?;
    let mm = parse_digits(&tb[3..5])?;
    let ss = parse_digits(&tb[6..8])?;
    if d < 1 || d > days_in_month(y, mo) || hh > 23 || mm > 59 || ss > 60 {
        return None;
    }
    let days = days_from_civil(y, mo, d);
    let secs = days * 86400 + hh as i64 * 3600 + mm as i64 * 60 + ss.min(59) as i64;
    Some(secs * 1000)
}

fn parse_digits(b: &[u8]) -> Option<u32> {
    let mut v = 0u32;
    for &c in b {
        if !c.is_ascii_digit() {
            return None;
        }
        v = v * 10 + (c - b'0') as u32;
    }
    Some(v)
}

pub fn format_iso_utc(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let rem_ms = ms.rem_euclid(1000);
    let days = secs.div_euclid(86400);
    let sod = secs.rem_euclid(86400);
    let (y, m, d) = civil_from_days(days);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        y,
        m,
        d,
        sod / 3600,
        (sod % 3600) / 60,
        sod % 60,
        rem_ms
    )
}

#[derive(Clone, Copy, Debug)]
pub struct LocalDateTime {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub day_of_week: u32, // 0 = domingo .. 6 = sábado
}

impl LocalDateTime {
    pub fn day_key(&self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }

    /// Clave de semana empezando el lunes, igual que en C#.
    pub fn week_key(&self) -> String {
        let back = ((self.day_of_week + 6) % 7) as i64;
        let monday = days_from_civil(self.year as i64, self.month, self.day) - back;
        let (y, m, d) = civil_from_days(monday);
        format!("{:04}-{:02}-{:02}", y, m, d)
    }

    pub fn weekday_short_for(day_of_week: u32, lang: Lang) -> &'static str {
        const DAYS: [Txt; 7] = [
            tx("dom", "Sun"),
            tx("lun", "Mon"),
            tx("mar", "Tue"),
            tx("mié", "Wed"),
            tx("jue", "Thu"),
            tx("vie", "Fri"),
            tx("sáb", "Sat"),
        ];
        let txt = DAYS.get(day_of_week as usize).copied().unwrap_or(DAYS[0]);
        lang::pick_for(lang, txt)
    }

    pub fn ddd_hhmm_for(&self, lang: Lang) -> String {
        format!(
            "{} {:02}:{:02}",
            Self::weekday_short_for(self.day_of_week, lang),
            self.hour,
            self.minute
        )
    }

    pub fn ddd_hhmm(&self) -> String {
        self.ddd_hhmm_for(lang::current())
    }
}

/// Zona horaria dinámica de Windows: respeta las reglas de DST propias de cada fecha histórica.
pub struct LocalTz {
    dtzi: Option<DYNAMIC_TIME_ZONE_INFORMATION>,
}

impl LocalTz {
    pub fn current() -> Self {
        let mut dtzi: DYNAMIC_TIME_ZONE_INFORMATION = unsafe { std::mem::zeroed() };
        let res = unsafe { GetDynamicTimeZoneInformation(&mut dtzi) };
        // TIME_ZONE_ID_INVALID = 0xFFFFFFFF
        let dtzi = if res == u32::MAX { None } else { Some(dtzi) };
        Self { dtzi }
    }

    pub fn utc_ms_to_local(&self, ms: i64) -> LocalDateTime {
        let secs = ms.div_euclid(1000);
        let rem_ms = ms.rem_euclid(1000) as u16;
        let days = secs.div_euclid(86400);
        let sod = secs.rem_euclid(86400) as u32;
        let (y, m, d) = civil_from_days(days);
        let hour = sod / 3600;
        let minute = (sod % 3600) / 60;
        let second = sod % 60;
        // 1970-01-01 fue jueves (4).
        let utc_dow = (days + 4).rem_euclid(7) as u32;

        if (1601..=30827).contains(&y) {
            let utc_st = SYSTEMTIME {
                wYear: y as u16,
                wMonth: m as u16,
                wDayOfWeek: utc_dow as u16,
                wDay: d as u16,
                wHour: hour as u16,
                wMinute: minute as u16,
                wSecond: second as u16,
                wMilliseconds: rem_ms,
            };
            let mut local_st: SYSTEMTIME = unsafe { std::mem::zeroed() };
            let tz_ptr = self
                .dtzi
                .as_ref()
                .map(|z| z as *const DYNAMIC_TIME_ZONE_INFORMATION)
                .unwrap_or(std::ptr::null());
            let ok = unsafe { SystemTimeToTzSpecificLocalTimeEx(tz_ptr, &utc_st, &mut local_st) };
            if ok != 0 {
                return LocalDateTime {
                    year: local_st.wYear as i32,
                    month: local_st.wMonth as u32,
                    day: local_st.wDay as u32,
                    hour: local_st.wHour as u32,
                    minute: local_st.wMinute as u32,
                    day_of_week: local_st.wDayOfWeek as u32,
                };
            }
        }
        LocalDateTime {
            year: y,
            month: m,
            day: d,
            hour,
            minute,
            day_of_week: utc_dow,
        }
    }
}

pub fn wide_str(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

/// Escribe en un temporal y reemplaza de una vez: si el proceso se corta a medias, el archivo previo no se daña.
pub fn write_atomic(path: &Path, data: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut tmp = path.as_os_str().to_os_string();
    tmp.push(".tmp");
    let tmp_path = std::path::PathBuf::from(tmp);
    fs::write(&tmp_path, data)?;

    let src = wide_str(tmp_path.as_os_str());
    let dst = wide_str(path.as_os_str());
    let ok = unsafe {
        MoveFileExW(
            src.as_ptr(),
            dst.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if ok == 0 {
        let err = io::Error::last_os_error();
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    Ok(())
}

/// Añade prefijo \\?\ para rutas absolutas de más de 260 caracteres (las carpetas de subagentes las superan).
pub fn extended_path(path: &Path) -> std::path::PathBuf {
    if !path.is_absolute() {
        return path.to_path_buf();
    }
    // Con \\?\ Windows no normaliza barras inclinadas; se convierten antes de añadir el prefijo.
    let s = path.as_os_str().to_string_lossy().replace('/', "\\");
    if s.starts_with(r"\\?\") {
        std::path::PathBuf::from(s)
    } else if let Some(rest) = s.strip_prefix(r"\\") {
        std::path::PathBuf::from(format!(r"\\?\UNC\{}", rest))
    } else {
        std::path::PathBuf::from(format!(r"\\?\{}", s))
    }
}

/// Lee un DWORD en Themes\Personalize (0 = oscuro, distinto de 0 = claro); usa `fallback` si falta.
pub fn read_dark_theme(value_name: &str, fallback: bool) -> bool {
    let sub = wide_str(OsStr::new(
        r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
    ));
    let mut key: HKEY = ptr::null_mut();
    let rc = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, sub.as_ptr(), 0, KEY_READ, &mut key) };
    if rc != 0 || key.is_null() {
        return fallback;
    }
    let name = wide_str(OsStr::new(value_name));
    let mut ty: u32 = 0;
    let mut val: u32 = 0;
    let mut len: u32 = std::mem::size_of::<u32>() as u32;
    let rc = unsafe {
        RegQueryValueExW(
            key,
            name.as_ptr(),
            ptr::null_mut(),
            &mut ty,
            &mut val as *mut u32 as *mut u8,
            &mut len,
        )
    };
    unsafe {
        RegCloseKey(key);
    }
    if rc == 0 && ty == REG_DWORD {
        val == 0
    } else {
        fallback
    }
}

// Caché del modo de aplicaciones de Windows (AppsUseLightTheme): 0 = sin leer, 1 = claro, 2 = oscuro.
static APP_DARK: AtomicU8 = AtomicU8::new(0);

/// Lee AppsUseLightTheme y lo guarda en caché (si falta, claro = valor por defecto de Windows).
pub fn init_app_dark_mode() -> bool {
    let dark = read_dark_theme("AppsUseLightTheme", false);
    APP_DARK.store(if dark { 2 } else { 1 }, Ordering::Release);
    dark
}

/// Modo de aplicaciones de Windows en caché; si aún no se leyó, lo consulta una vez.
pub fn app_is_dark() -> bool {
    match APP_DARK.load(Ordering::Acquire) {
        1 => false,
        2 => true,
        _ => init_app_dark_mode(),
    }
}

/// Relee AppsUseLightTheme y devuelve true solo si cambió respecto al valor en caché.
pub fn refresh_app_dark_mode() -> bool {
    let next = if read_dark_theme("AppsUseLightTheme", false) {
        2
    } else {
        1
    };
    let prev = APP_DARK.swap(next, Ordering::AcqRel);
    prev != 0 && prev != next
}

/// Luminancia relativa sRGB según WCAG 2.1.
pub fn rel_luminance(c: Color) -> f64 {
    let lin = |ch: u8| {
        let s = ch as f64 / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
}

/// Relación de contraste WCAG entre dos colores opacos (de 1.0 a 21.0).
pub fn contrast_ratio(a: Color, b: Color) -> f64 {
    let la = rel_luminance(a);
    let lb = rel_luminance(b);
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// Si `accent` no llega a `min_ratio` sobre `bg`, lo mezcla hacia `toward` en pasos chicos hasta lograrlo.
pub fn readable_accent_min(accent: Color, bg: Color, toward: Color, min_ratio: f64) -> Color {
    if contrast_ratio(accent, bg) >= min_ratio {
        return accent;
    }
    const STEPS: u32 = 40;
    for step in 1..=STEPS {
        let cand = Color::mix(accent, toward, step as f32 / STEPS as f32);
        if contrast_ratio(cand, bg) >= min_ratio {
            return cand;
        }
    }
    toward
}

/// Si `accent` no llega a 3:1 sobre `bg`, lo mezcla hacia `toward` en pasos chicos hasta lograrlo.
pub fn readable_accent(accent: Color, bg: Color, toward: Color) -> Color {
    readable_accent_min(accent, bg, toward, 3.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn early_reset_only_on_a_big_drop_in_the_same_window() {
        let reset = Some(100 * 3_600_000);
        // Caso real: Gemini pasó de 30 % a 0 % usado con la misma renovación.
        assert_eq!(early_reset_since((30.0, reset, None), 5, 0.0, reset), Some(5));
        // Las consultas siguientes lo conservan; otra devolución lo mueve.
        assert_eq!(early_reset_since((0.0, reset, Some(5)), 9, 23.0, reset), Some(5));
        assert_eq!(early_reset_since((23.0, reset, Some(5)), 9, 1.0, reset), Some(9));
        // Bajas chicas o parciales no cuentan, y una ventana nueva lo borra.
        assert_eq!(early_reset_since((2.0, reset, None), 5, 0.0, reset), None);
        assert_eq!(early_reset_since((30.0, reset, None), 5, 25.0, reset), None);
        assert_eq!(early_reset_since((30.0, reset, Some(5)), 9, 0.0, Some(200 * 3_600_000)), None);
        assert_eq!(early_reset_since((30.0, reset, Some(5)), 9, 0.0, None), None);
    }

    #[test]
    fn parse_iso_variants() {
        let base = parse_iso_ms("2026-12-30T22:25:39Z").unwrap();
        assert_eq!(parse_iso_ms("2026-12-30T22:25:39"), Some(base));
        assert_eq!(parse_iso_ms("2026-12-30T22:25:39.000Z"), Some(base));
        assert_eq!(parse_iso_ms("2026-12-30T22:25:39.123Z"), Some(base + 123));
        assert_eq!(
            parse_iso_ms("2026-12-30T22:25:39.123456+00:00"),
            Some(base + 123)
        );
        assert_eq!(
            parse_iso_ms("2026-12-30T19:25:39-03:00"),
            Some(base)
        );
        assert_eq!(
            parse_iso_ms("2026-12-31T00:25:39.5+02:00"),
            Some(base + 500)
        );
        assert_eq!(parse_iso_ms("2026-12-30T19:25:39-0300"), Some(base));
        assert_eq!(parse_iso_ms("no-es-fecha"), None);
        assert_eq!(parse_iso_ms("2026-02-30T00:00:00Z"), None);
        assert_eq!(parse_iso_ms("2026-12-30T22:25:39.Z"), None);
    }

    #[test]
    fn fmt_tokens_matches_csharp() {
        assert_eq!(fmt_tokens(0.0), "0");
        assert_eq!(fmt_tokens(999.0), "999");
        assert_eq!(fmt_tokens(1_000.0), "1K");
        assert_eq!(fmt_tokens(120_100.0), "120.1K");
        assert_eq!(fmt_tokens(33_900_000.0), "33.9M");
        assert_eq!(fmt_tokens(1_000_000.0), "1M");
        assert_eq!(fmt_tokens(2_500_000_000.0), "2.5B");
    }

    #[test]
    fn http_date_parsing() {
        // 2015-10-21T07:28:00Z
        let expected = parse_iso_ms("2015-10-21T07:28:00Z").unwrap();
        assert_eq!(
            parse_http_date_ms("Wed, 21 Oct 2015 07:28:00 GMT"),
            Some(expected)
        );
    }

    #[test]
    fn extended_path_normalizes_forward_slashes() {
        assert_eq!(
            extended_path(Path::new("C:/Users/demo/sub")),
            std::path::PathBuf::from(r"\\?\C:\Users\demo\sub")
        );
        assert_eq!(
            extended_path(Path::new("//srv/share/dir")),
            std::path::PathBuf::from(r"\\?\UNC\srv\share\dir")
        );
        assert_eq!(
            extended_path(Path::new("rel/path")),
            std::path::PathBuf::from("rel/path")
        );
    }

    #[test]
    fn readable_accent_handles_extremes_in_both_modes() {
        let dark_bg = Color::rgb(0x26, 0x26, 0x24);
        let dark_text = Color::rgb(0xF5, 0xF4, 0xEF);
        let light_bg = Color::rgb(0xFA, 0xF9, 0xF5);
        let light_text = Color::rgb(0x1F, 0x1E, 0x1D);

        // Turquesa oscuro conserva su color exacto (#009CA6).
        let teal = Color::rgb(0x00, 0x9C, 0xA6);
        assert_eq!(readable_accent(teal, dark_bg, dark_text), teal);

        let yellow = Color::rgb(0xFF, 0xFF, 0x00);
        for (bg, text) in [(dark_bg, dark_text), (light_bg, light_text)] {
            for sample in [Color::WHITE, Color::BLACK, yellow] {
                let adj = readable_accent(sample, bg, text);
                assert!(
                    contrast_ratio(adj, bg) >= 3.0,
                    "contraste insuficiente para {sample:?} sobre {bg:?}: {:.2}",
                    contrast_ratio(adj, bg)
                );
                let adj_aa = readable_accent_min(sample, bg, text, 4.5);
                assert!(
                    contrast_ratio(adj_aa, bg) >= 4.5,
                    "contraste AA insuficiente para {sample:?} sobre {bg:?}: {:.2}",
                    contrast_ratio(adj_aa, bg)
                );
            }
        }
    }
}
