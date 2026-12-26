// Envoltorio fino sobre la API plana de GDI+: colores, DIB premultiplicado, dibujo y texto.
use std::ffi::OsStr;
use std::io;
use std::path::Path;
use std::ptr;

use windows_sys::core::GUID;
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ,
};
use windows_sys::Win32::Graphics::GdiPlus::{
    CombineModeReplace, FillModeAlternate, FillModeWinding, FontStyleBold, FontStyleRegular,
    GdipAddPathArc, GdipAddPathBezier, GdipAddPathLine, GdipAddPathRectangle,
    GdipCloneStringFormat, GdipClosePathFigure, GdipCreateBitmapFromScan0, GdipCreateFont,
    GdipCreateFontFamilyFromName, GdipCreateLineBrushFromRect, GdipCreatePath, GdipCreatePen1,
    GdipCreateSolidFill, GdipDeleteBrush, GdipDeleteFont, GdipDeleteFontFamily,
    GdipDeleteGraphics, GdipDeletePath, GdipDeletePen, GdipDeleteStringFormat, GdipDisposeImage,
    GdipDrawEllipse, GdipDrawImageRectI, GdipDrawLine, GdipDrawPath, GdipDrawString,
    GdipFillEllipse, GdipFillPath, GdipFillRectangle, GdipGetImageEncoders,
    GdipGetImageEncodersSize, GdipGetImageGraphicsContext, GdipGetPixelOffsetMode,
    GdipGraphicsClear, GdipMeasureString, GdipResetClip, GdipSaveImageToFile, GdipSetClipRect,
    GdipSetPixelOffsetMode, GdipSetSmoothingMode, GdipSetStringFormatAlign,
    GdipSetStringFormatFlags, GdipSetStringFormatLineAlign, GdipSetStringFormatTrimming,
    GdipSetTextRenderingHint, GdipStartPathFigure, GdipStringFormatGetGenericTypographic,
    GdiplusShutdown, GdiplusStartup, GdiplusStartupInput, GpBitmap, GpBrush, GpFont, GpFontFamily,
    GpGraphics, GpImage, GpLineGradient, GpPath, GpPen, GpSolidFill, GpStringFormat,
    ImageCodecInfo, LinearGradientModeVertical, PixelOffsetModeHighQuality, RectF,
    SmoothingModeAntiAlias, StringAlignmentCenter, StringAlignmentFar, StringAlignmentNear,
    StringFormatFlagsMeasureTrailingSpaces, StringFormatFlagsNoClip,
    StringFormatFlagsNoFitBlackBox, StringFormatFlagsNoWrap, StringTrimmingNone,
    TextRenderingHintAntiAliasGridFit, TextRenderingHintClearTypeGridFit, UnitPixel,
    WrapModeTileFlipXY,
};

use crate::lang::Lang;
use crate::util::wide_str;

// PixelFormat32bppPARGB = 11 | (32 << 8) | Alpha(0x40000) | PAlpha(0x80000) | GDI(0x20000)
const PIXEL_FORMAT_32BPP_PARGB: i32 = 0x000E_200B;

/// Token de ciclo de vida de GDI+: mantener vivo mientras exista cualquier Bitmap, Canvas o Font.
pub struct Token(usize);

impl Token {
    pub fn start() -> Result<Self, i32> {
        let input = GdiplusStartupInput {
            GdiplusVersion: 1,
            DebugEventCallback: 0,
            SuppressBackgroundThread: 0,
            SuppressExternalCodecs: 0,
        };
        let mut token: usize = 0;
        let st = unsafe { GdiplusStartup(&mut token, &input, ptr::null_mut()) };
        if st == 0 {
            Ok(Self(token))
        } else {
            Err(st)
        }
    }
}

impl Drop for Token {
    fn drop(&mut self) {
        if self.0 != 0 {
            unsafe {
                GdiplusShutdown(self.0);
            }
            self.0 = 0;
        }
    }
}

/// Color ARGB de 32 bits (0xAARRGGBB), formato nativo de GDI+.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Color(pub u32);

impl Color {
    pub const TRANSPARENT: Color = Color(0x0000_0000);
    pub const BLACK: Color = Color(0xFF00_0000);
    pub const WHITE: Color = Color(0xFFFF_FFFF);

    pub const fn argb(a: u8, r: u8, g: u8, b: u8) -> Self {
        Self(((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32))
    }

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self::argb(255, r, g, b)
    }

    pub const fn with_alpha(self, a: u8) -> Self {
        Self((self.0 & 0x00FF_FFFF) | ((a as u32) << 24))
    }

    pub const fn a(self) -> u8 {
        (self.0 >> 24) as u8
    }

    pub const fn r(self) -> u8 {
        (self.0 >> 16) as u8
    }

    pub const fn g(self) -> u8 {
        (self.0 >> 8) as u8
    }

    pub const fn b(self) -> u8 {
        self.0 as u8
    }

    /// Formato COLORREF de Win32 (0x00BBGGRR) para pinceles y controles nativos.
    pub const fn to_colorref(self) -> u32 {
        ((self.b() as u32) << 16) | ((self.g() as u32) << 8) | (self.r() as u32)
    }

    /// Parsea "#RRGGBB" o "#AARRGGBB" (acepta también sin '#').
    pub fn from_hex(s: &str) -> Option<Self> {
        let hex = s.trim().strip_prefix('#').unwrap_or(s.trim());
        match hex.len() {
            6 => {
                let v = u32::from_str_radix(hex, 16).ok()?;
                Some(Self(0xFF00_0000 | v))
            }
            8 => {
                let v = u32::from_str_radix(hex, 16).ok()?;
                Some(Self(v))
            }
            _ => None,
        }
    }

    /// Mezcla lineal entre `a` (t = 0) y `b` (t = 1), igual que Look.Mix en C#.
    pub fn mix(a: Color, b: Color, t: f32) -> Color {
        let t = t.clamp(0.0, 1.0);
        let lerp = |x: u8, y: u8| -> u8 { (x as f32 + (y as f32 - x as f32) * t).round() as u8 };
        Color::argb(
            lerp(a.a(), b.a()),
            lerp(a.r(), b.r()),
            lerp(a.g(), b.g()),
            lerp(a.b(), b.b()),
        )
    }

    /// Verdadero si el fondo es oscuro (luminancia percibida < 50 %), para elegir tintes claros.
    pub const fn is_dark(self) -> bool {
        let lum = 299 * (self.r() as u32) + 587 * (self.g() as u32) + 114 * (self.b() as u32);
        lum < 128_000
    }

    /// Devuelve el píxel premultiplicado para escribir directo en un DIB 32bppPARGB.
    pub fn to_premul(self) -> u32 {
        let a = self.a() as u32;
        if a == 255 {
            return self.0;
        }
        if a == 0 {
            return 0;
        }
        let r = (self.r() as u32 * a + 127) / 255;
        let g = (self.g() as u32 * a + 127) / 255;
        let b = (self.b() as u32 * a + 127) / 255;
        (a << 24) | (r << 16) | (g << 8) | b
    }
}

/// Puerto de ColorMath.FromHsv: h en [0, 360), s y v en [0, 1].
pub fn from_hsv(h: f64, s: f64, v: f64) -> Color {
    let h = h.rem_euclid(360.0);
    let s = s.clamp(0.0, 1.0);
    let v = v.clamp(0.0, 1.0);
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match (h / 60.0).floor() as i32 % 6 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    Color::rgb(
        ((r + m) * 255.0).round() as u8,
        ((g + m) * 255.0).round() as u8,
        ((b + m) * 255.0).round() as u8,
    )
}

/// Puerto de ColorMath.ToHsv: devuelve (h en [0, 360), s en [0, 1], v en [0, 1]).
pub fn to_hsv(c: Color) -> (f64, f64, f64) {
    let r = c.r() as f64 / 255.0;
    let g = c.g() as f64 / 255.0;
    let b = c.b() as f64 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let h = if delta == 0.0 {
        0.0
    } else if (max - r).abs() < f64::EPSILON {
        60.0 * ((g - b) / delta).rem_euclid(6.0)
    } else if (max - g).abs() < f64::EPSILON {
        60.0 * ((b - r) / delta + 2.0)
    } else {
        60.0 * ((r - g) / delta + 4.0)
    };
    let s = if max > 0.0 { delta / max } else { 0.0 };
    (h, s, max)
}

/// Puerto de ColorMath.Hex: "#RRGGBB" en mayúsculas.
pub fn to_hex(c: Color) -> String {
    format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b())
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(self) -> f32 {
        self.y + self.h
    }

    pub fn contains(self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.right() && py >= self.y && py < self.bottom()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Near,
    Center,
    Far,
}

impl Align {
    fn to_gdip(self) -> i32 {
        match self {
            Align::Near => StringAlignmentNear,
            Align::Center => StringAlignmentCenter,
            Align::Far => StringAlignmentFar,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Weight {
    Regular,
    SemiBold,
    Bold,
}

/// Fuente GDI+ creada una vez y reutilizable; cae a Segoe UI si la familia no existe.
pub struct Font {
    handle: *mut GpFont,
    pub family: String,
    pub size_px: f32,
    pub weight: Weight,
}

impl Font {
    pub fn new(family: &str, size_px: f32, weight: Weight) -> Self {
        let size = size_px.max(1.0);
        let handle = create_gdip_font(family, size, weight);
        Self {
            handle,
            family: family.to_string(),
            size_px: size,
            weight,
        }
    }
}

impl Drop for Font {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe {
                GdipDeleteFont(self.handle);
            }
            self.handle = ptr::null_mut();
        }
    }
}

fn try_create_font(family: &str, size_px: f32, style: i32) -> *mut GpFont {
    let name_w = wide_str(OsStr::new(family));
    let mut ff: *mut GpFontFamily = ptr::null_mut();
    let st = unsafe { GdipCreateFontFamilyFromName(name_w.as_ptr(), ptr::null_mut(), &mut ff) };
    if st != 0 || ff.is_null() {
        return ptr::null_mut();
    }
    let mut font: *mut GpFont = ptr::null_mut();
    let st = unsafe { GdipCreateFont(ff, size_px, style, UnitPixel, &mut font) };
    unsafe {
        GdipDeleteFontFamily(ff);
    }
    if st == 0 {
        font
    } else {
        ptr::null_mut()
    }
}

fn family_exists(family: &str) -> bool {
    let name_w = wide_str(OsStr::new(family));
    let mut ff: *mut GpFontFamily = ptr::null_mut();
    let st = unsafe { GdipCreateFontFamilyFromName(name_w.as_ptr(), ptr::null_mut(), &mut ff) };
    if st == 0 && !ff.is_null() {
        unsafe {
            GdipDeleteFontFamily(ff);
        }
        true
    } else {
        false
    }
}

/// Familia de interfaz preferida según el idioma (zh/ja/hi con sus fuentes nativas, respaldo a Segoe UI).
pub fn ui_font_family(lang: Lang) -> &'static str {
    let preferred = match lang {
        Lang::Zh => "Microsoft YaHei UI",
        Lang::Ja => "Yu Gothic UI",
        Lang::Hi => "Nirmala UI",
        _ => "Segoe UI",
    };
    if preferred != "Segoe UI" && family_exists(preferred) {
        preferred
    } else {
        "Segoe UI"
    }
}

/// Muestra representativa para medir altura de línea según la escritura del idioma activo.
pub fn line_sample(lang: Lang) -> &'static str {
    match lang {
        Lang::Zh => "Ag中",
        Lang::Ja => "Ag日",
        Lang::Hi => "Agहि",
        _ => "Ag",
    }
}

fn create_gdip_font(family: &str, size_px: f32, weight: Weight) -> *mut GpFont {
    let base = if family_exists(family) {
        family
    } else {
        "Segoe UI"
    };
    let mut f = match weight {
        Weight::Regular => try_create_font(base, size_px, FontStyleRegular),
        Weight::SemiBold => {
            // GDI+ no tiene flag SemiBold: intenta primero la familia "<base> Semibold" (ej. Segoe UI Semibold).
            let sb = format!("{} Semibold", base);
            let h = try_create_font(&sb, size_px, FontStyleRegular);
            if !h.is_null() {
                h
            } else {
                try_create_font(base, size_px, FontStyleBold)
            }
        }
        Weight::Bold => {
            let h = try_create_font(base, size_px, FontStyleBold);
            if !h.is_null() {
                h
            } else {
                try_create_font(base, size_px, FontStyleRegular)
            }
        }
    };
    if f.is_null() {
        f = try_create_font("Segoe UI", size_px, FontStyleRegular);
    }
    f
}

/// DIB section top-down 32bpp premultiplicada con su DC de memoria y vista GDI+.
/// Sirve directo para BitBlt, UpdateLayeredWindow y dibujo con Canvas.
pub struct Bitmap {
    w: i32,
    h: i32,
    dc: HDC,
    hbmp: HBITMAP,
    old_bmp: HGDIOBJ,
    bits: *mut u32,
    gp_bmp: *mut GpBitmap,
}

impl Bitmap {
    pub fn new(width: i32, height: i32) -> Self {
        let w = width.max(1);
        let h = height.max(1);
        let dc = unsafe { CreateCompatibleDC(ptr::null_mut()) };
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // top-down: la fila 0 es la de arriba, coincide con stride positivo de GDI+
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: [unsafe { std::mem::zeroed() }],
        };
        let mut raw_bits: *mut core::ffi::c_void = ptr::null_mut();
        let hbmp = unsafe {
            CreateDIBSection(
                dc,
                &bmi,
                DIB_RGB_COLORS,
                &mut raw_bits,
                ptr::null_mut(),
                0,
            )
        };
        let old_bmp = if !hbmp.is_null() {
            unsafe { SelectObject(dc, hbmp) }
        } else {
            ptr::null_mut()
        };
        let mut gp_bmp: *mut GpBitmap = ptr::null_mut();
        if !raw_bits.is_null() {
            unsafe {
                GdipCreateBitmapFromScan0(
                    w,
                    h,
                    w * 4,
                    PIXEL_FORMAT_32BPP_PARGB,
                    raw_bits as *const u8,
                    &mut gp_bmp,
                );
            }
        }
        Self {
            w,
            h,
            dc,
            hbmp,
            old_bmp,
            bits: raw_bits as *mut u32,
            gp_bmp,
        }
    }

    pub fn width(&self) -> i32 {
        self.w
    }

    pub fn height(&self) -> i32 {
        self.h
    }

    pub fn dc(&self) -> HDC {
        self.dc
    }

    pub fn pixels(&self) -> &[u32] {
        if self.bits.is_null() {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(self.bits, (self.w as usize) * (self.h as usize)) }
        }
    }

    pub fn pixels_mut(&mut self) -> &mut [u32] {
        if self.bits.is_null() {
            &mut []
        } else {
            unsafe {
                std::slice::from_raw_parts_mut(self.bits, (self.w as usize) * (self.h as usize))
            }
        }
    }

    pub fn canvas(&mut self) -> Canvas<'_> {
        let mut g: *mut GpGraphics = ptr::null_mut();
        if !self.gp_bmp.is_null() {
            unsafe {
                GdipGetImageGraphicsContext(self.gp_bmp as *mut GpImage, &mut g);
                if !g.is_null() {
                    GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
                    // Por defecto seguro para transparencia; clear() con color opaco activa ClearType.
                    GdipSetTextRenderingHint(g, TextRenderingHintAntiAliasGridFit);
                }
            }
        }
        Canvas {
            _bmp: self,
            g,
            opaque: false,
        }
    }

    /// Guarda el bitmap como PNG conservando el canal alfa.
    pub fn save_png(&self, path: &Path) -> io::Result<()> {
        if self.gp_bmp.is_null() {
            return Err(io::Error::new(io::ErrorKind::Other, "bitmap vacío"));
        }
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let clsid = png_encoder_clsid()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "codificador PNG no encontrado"))?;
        let path_w = wide_str(path.as_os_str());
        let st = unsafe {
            GdipSaveImageToFile(
                self.gp_bmp as *mut GpImage,
                path_w.as_ptr(),
                &clsid,
                ptr::null(),
            )
        };
        if st == 0 {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::Other,
                format!("GdipSaveImageToFile falló con estado {}", st),
            ))
        }
    }
}

impl Drop for Bitmap {
    fn drop(&mut self) {
        // Primero liberar GpBitmap mientras la memoria del DIB sigue viva; después deseleccionar y borrar el DIB.
        if !self.gp_bmp.is_null() {
            unsafe {
                GdipDisposeImage(self.gp_bmp as *mut GpImage);
            }
            self.gp_bmp = ptr::null_mut();
        }
        if !self.dc.is_null() && !self.old_bmp.is_null() {
            unsafe {
                SelectObject(self.dc, self.old_bmp);
            }
            self.old_bmp = ptr::null_mut();
        }
        if !self.hbmp.is_null() {
            unsafe {
                DeleteObject(self.hbmp);
            }
            self.hbmp = ptr::null_mut();
        }
        if !self.dc.is_null() {
            unsafe {
                DeleteDC(self.dc);
            }
            self.dc = ptr::null_mut();
        }
    }
}

fn png_encoder_clsid() -> Option<GUID> {
    let mut num: u32 = 0;
    let mut size: u32 = 0;
    let st = unsafe { GdipGetImageEncodersSize(&mut num, &mut size) };
    if st != 0 || num == 0 || size == 0 {
        return None;
    }
    let align = std::mem::align_of::<ImageCodecInfo>();
    let count = (size as usize + align - 1) / align;
    let mut buf = vec![0u64; count];
    let encoders = buf.as_mut_ptr() as *mut ImageCodecInfo;
    let st = unsafe { GdipGetImageEncoders(num, size, encoders) };
    if st != 0 {
        return None;
    }
    let target = wide_str(OsStr::new("image/png"));
    for i in 0..num as usize {
        let info = unsafe { &*encoders.add(i) };
        if !info.MimeType.is_null() && wide_eq(info.MimeType, &target) {
            return Some(info.Clsid);
        }
    }
    None
}

fn wide_eq(ptr: *const u16, target: &[u16]) -> bool {
    for (i, &ch) in target.iter().enumerate() {
        let v = unsafe { *ptr.add(i) };
        if v != ch {
            return false;
        }
    }
    true
}

/// Superficie de dibujo GDI+ sobre un Bitmap; al soltarse vuelca y libera el contexto.
pub struct Canvas<'a> {
    _bmp: &'a mut Bitmap,
    g: *mut GpGraphics,
    opaque: bool,
}

impl<'a> Canvas<'a> {
    /// Limpia todo el bitmap; con color opaco activa ClearType y con transparente usa AntiAliasGridFit.
    pub fn clear(&mut self, color: Color) {
        if self.g.is_null() {
            return;
        }
        self.set_opaque(color.a() == 255);
        unsafe {
            GdipGraphicsClear(self.g, color.0);
        }
    }

    /// Selecciona el suavizado de texto: ClearType sobre fondos opacos, AntiAliasGridFit para conservar alfa.
    pub fn set_opaque(&mut self, opaque: bool) {
        if self.g.is_null() {
            return;
        }
        self.opaque = opaque;
        let hint = if opaque {
            TextRenderingHintClearTypeGridFit
        } else {
            TextRenderingHintAntiAliasGridFit
        };
        unsafe {
            GdipSetTextRenderingHint(self.g, hint);
        }
    }

    pub fn fill_rect(&mut self, r: Rect, color: Color) {
        if self.g.is_null() || r.w <= 0.0 || r.h <= 0.0 || color.a() == 0 {
            return;
        }
        if let Some(brush) = SolidBrush::new(color) {
            unsafe {
                GdipFillRectangle(self.g, brush.as_brush(), r.x, r.y, r.w, r.h);
            }
        }
    }

    /// Rellena un rectángulo redondeado con borde opcional de 1 px (mismas guardas de tamaño 0 que Sk).
    pub fn fill_round(&mut self, r: Rect, radius: f32, color: Color, border: Option<Color>) {
        self.fill_round_ex(r, radius, color, border, 1.0);
    }

    /// Igual que fill_round pero permite ancho de borde (ej. anillo de foco de 2 px).
    pub fn fill_round_ex(
        &mut self,
        r: Rect,
        radius: f32,
        color: Color,
        border: Option<Color>,
        border_width: f32,
    ) {
        if self.g.is_null() || r.w < 1.0 || r.h < 1.0 {
            return;
        }
        let Some(path) = RoundPath::new(r, radius) else {
            return;
        };
        if color.a() > 0 {
            if let Some(brush) = SolidBrush::new(color) {
                unsafe {
                    GdipFillPath(self.g, brush.as_brush(), path.0);
                }
            }
        }
        if let Some(bc) = border {
            if bc.a() > 0 && border_width > 0.0 {
                if let Some(pen) = Pen::new(bc, border_width) {
                    unsafe {
                        GdipDrawPath(self.g, pen.0, path.0);
                    }
                }
            }
        }
    }

    pub fn fill_ellipse(&mut self, r: Rect, color: Color) {
        if self.g.is_null() || r.w <= 0.0 || r.h <= 0.0 || color.a() == 0 {
            return;
        }
        if let Some(brush) = SolidBrush::new(color) {
            unsafe {
                GdipFillEllipse(self.g, brush.as_brush(), r.x, r.y, r.w, r.h);
            }
        }
    }

    pub fn stroke_ellipse(&mut self, r: Rect, color: Color, width: f32) {
        if self.g.is_null() || r.w <= 0.0 || r.h <= 0.0 || color.a() == 0 || width <= 0.0 {
            return;
        }
        if let Some(pen) = Pen::new(color, width) {
            unsafe {
                GdipDrawEllipse(self.g, pen.0, r.x, r.y, r.w, r.h);
            }
        }
    }

    pub fn line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, color: Color, width: f32) {
        if self.g.is_null() || color.a() == 0 || width <= 0.0 {
            return;
        }
        if let Some(pen) = Pen::new(color, width) {
            unsafe {
                GdipDrawLine(self.g, pen.0, x1, y1, x2, y2);
            }
        }
    }

    /// Degradado vertical con esquinas redondeadas (usa WrapModeTileFlipXY para evitar borde repetido de 1 px).
    pub fn gradient_v(&mut self, r: Rect, radius: f32, top: Color, bottom: Color) {
        if self.g.is_null() || r.w < 1.0 || r.h < 1.0 {
            return;
        }
        let Some(path) = RoundPath::new(r, radius) else {
            return;
        };
        let gr = RectF {
            X: r.x,
            Y: r.y,
            Width: r.w,
            Height: r.h,
        };
        let mut grad: *mut GpLineGradient = ptr::null_mut();
        let st = unsafe {
            GdipCreateLineBrushFromRect(
                &gr,
                top.0,
                bottom.0,
                LinearGradientModeVertical,
                WrapModeTileFlipXY,
                &mut grad,
            )
        };
        if st == 0 && !grad.is_null() {
            unsafe {
                GdipFillPath(self.g, grad as *mut GpBrush, path.0);
                GdipDeleteBrush(grad as *mut GpBrush);
            }
        }
    }

    /// Dibuja otro bitmap 1:1 en píxeles (sin escalado por DPI).
    pub fn image(&mut self, bmp: &Bitmap, x: i32, y: i32) {
        if self.g.is_null() || bmp.gp_bmp.is_null() {
            return;
        }
        unsafe {
            GdipDrawImageRectI(
                self.g,
                bmp.gp_bmp as *mut GpImage,
                x,
                y,
                bmp.w,
                bmp.h,
            );
        }
    }

    pub fn clip(&mut self, r: Rect) {
        if self.g.is_null() {
            return;
        }
        unsafe {
            GdipSetClipRect(
                self.g,
                r.x,
                r.y,
                r.w.max(0.0),
                r.h.max(0.0),
                CombineModeReplace,
            );
        }
    }

    pub fn unclip(&mut self) {
        if self.g.is_null() {
            return;
        }
        unsafe {
            GdipResetClip(self.g);
        }
    }

    /// Mide texto en una sola línea con el mismo StringFormat que `text()`.
    pub fn measure(&self, text: &str, font: &Font) -> (f32, f32) {
        self.measure_impl(text, font, None)
    }

    /// Mide texto con salto de línea al ancho dado, usando el mismo StringFormat que `text_wrapped()`.
    pub fn measure_wrapped(&self, text: &str, font: &Font, width: f32) -> (f32, f32) {
        self.measure_impl(text, font, Some(width.max(1.0)))
    }

    fn measure_impl(&self, text: &str, font: &Font, wrap_width: Option<f32>) -> (f32, f32) {
        if self.g.is_null() || font.handle.is_null() || text.is_empty() {
            return (0.0, 0.0);
        }
        let Some(fmt) = StringFmt::new(wrap_width.is_some(), Align::Near, Align::Near) else {
            return (0.0, 0.0);
        };
        let wide: Vec<u16> = text.encode_utf16().collect();
        let layout = RectF {
            X: 0.0,
            Y: 0.0,
            Width: wrap_width.unwrap_or(0.0),
            Height: 0.0,
        };
        let mut bbox = RectF {
            X: 0.0,
            Y: 0.0,
            Width: 0.0,
            Height: 0.0,
        };
        let st = unsafe {
            GdipMeasureString(
                self.g,
                wide.as_ptr(),
                wide.len() as i32,
                font.handle,
                &layout,
                fmt.0,
                &mut bbox,
                ptr::null_mut(),
                ptr::null_mut(),
            )
        };
        if st == 0 {
            (bbox.Width.ceil(), bbox.Height.ceil())
        } else {
            (0.0, 0.0)
        }
    }

    /// Dibuja texto en una sola línea alineado dentro de `rect`.
    pub fn text(
        &mut self,
        text: &str,
        font: &Font,
        color: Color,
        rect: Rect,
        align_h: Align,
        align_v: Align,
    ) {
        self.draw_text_impl(text, font, color, rect, align_h, align_v, false);
    }

    /// Dibuja texto con salto de línea dentro de `rect`.
    pub fn text_wrapped(
        &mut self,
        text: &str,
        font: &Font,
        color: Color,
        rect: Rect,
        align_h: Align,
        align_v: Align,
    ) {
        self.draw_text_impl(text, font, color, rect, align_h, align_v, true);
    }

    fn draw_text_impl(
        &mut self,
        text: &str,
        font: &Font,
        color: Color,
        rect: Rect,
        align_h: Align,
        align_v: Align,
        wrap: bool,
    ) {
        if self.g.is_null() || font.handle.is_null() || text.is_empty() || color.a() == 0 {
            return;
        }
        let Some(fmt) = StringFmt::new(wrap, align_h, align_v) else {
            return;
        };
        let Some(brush) = SolidBrush::new(color) else {
            return;
        };
        let wide: Vec<u16> = text.encode_utf16().collect();
        let layout = RectF {
            X: rect.x,
            Y: rect.y,
            Width: rect.w.max(0.0),
            Height: rect.h.max(0.0),
        };
        unsafe {
            GdipDrawString(
                self.g,
                wide.as_ptr(),
                wide.len() as i32,
                font.handle,
                &layout,
                fmt.0,
                brush.as_brush(),
            );
        }
    }
}

impl Drop for Canvas<'_> {
    fn drop(&mut self) {
        if !self.g.is_null() {
            unsafe {
                GdipDeleteGraphics(self.g);
            }
            self.g = ptr::null_mut();
        }
    }
}

/// Proveedor con logotipo vectorial propio (los terceros como Antigravity no tienen).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Logo {
    Claude,
    Gemini,
}

impl Logo {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "Claude" => Some(Self::Claude),
            "Gemini" => Some(Self::Gemini),
            _ => None,
        }
    }
}

/// Dibuja el logotipo vectorial del proveedor centrado en `rect` usando trazados GDI+ suavizados.
pub fn draw_logo(canvas: &mut Canvas<'_>, logo: Logo, rect: Rect, dark: bool) {
    let s = rect.w.min(rect.h);
    if canvas.g.is_null() || s < 1.0 {
        return;
    }
    let cx = rect.x + rect.w * 0.5;
    let cy = rect.y + rect.h * 0.5;
    let r = s * 0.48;

    let mut path: *mut GpPath = ptr::null_mut();
    let st = unsafe { GdipCreatePath(FillModeWinding, &mut path) };
    if st != 0 || path.is_null() {
        return;
    }

    let color = match logo {
        Logo::Claude => {
            build_claude_starburst(path, cx, cy, r);
            Color::rgb(0xD9, 0x77, 0x57)
        }
        Logo::Gemini => {
            build_gemini_star(path, cx, cy, r);
            if dark {
                Color::rgb(0x8A, 0xB4, 0xF8)
            } else {
                Color::rgb(0x4C, 0x8D, 0xF6)
            }
        }
    };

    if let Some(brush) = SolidBrush::new(color) {
        unsafe {
            // PixelOffsetModeHighQuality centra el trazado sin desplazamiento de medio píxel en tamaños chicos.
            let mut prev_offset = 0i32;
            GdipGetPixelOffsetMode(canvas.g, &mut prev_offset);
            GdipSetPixelOffsetMode(canvas.g, PixelOffsetModeHighQuality);
            GdipFillPath(canvas.g, brush.as_brush(), path);
            GdipSetPixelOffsetMode(canvas.g, prev_offset);
        }
    }
    unsafe {
        GdipDeletePath(path);
    }
}

fn build_claude_starburst(path: *mut GpPath, cx: f32, cy: f32, r: f32) {
    // 11 rayos afilados con punta redondeada y longitudes ligeramente irregulares.
    const RAYS: [(f32, f32); 11] = [
        (-86.0, 0.98),
        (-53.0, 0.85),
        (-20.0, 1.00),
        (13.0, 0.84),
        (46.0, 0.96),
        (79.0, 0.87),
        (112.0, 0.99),
        (144.0, 0.83),
        (177.0, 1.00),
        (210.0, 0.86),
        (242.0, 0.95),
    ];
    const KAPPA: f32 = 0.5522848;
    let base_hw = r * 0.086;
    let tip_r = r * 0.065;

    for (deg, len_f) in RAYS {
        let rad = deg.to_radians();
        let dx = rad.cos();
        let dy = rad.sin();
        let px = -dy;
        let py = dx;

        let len = (r * len_f - tip_r).max(tip_r);
        let b0x = cx + px * base_hw;
        let b0y = cy + py * base_hw;
        let b1x = cx - px * base_hw;
        let b1y = cy - py * base_hw;

        let tcx = cx + dx * len;
        let tcy = cy + dy * len;
        let s0x = tcx + px * tip_r;
        let s0y = tcy + py * tip_r;
        let s1x = tcx - px * tip_r;
        let s1y = tcy - py * tip_r;
        let ax = tcx + dx * tip_r;
        let ay = tcy + dy * tip_r;

        let kr = tip_r * KAPPA;
        unsafe {
            GdipStartPathFigure(path);
            GdipAddPathLine(path, b0x, b0y, s0x, s0y);
            GdipAddPathBezier(
                path,
                s0x,
                s0y,
                s0x + dx * kr,
                s0y + dy * kr,
                ax + px * kr,
                ay + py * kr,
                ax,
                ay,
            );
            GdipAddPathBezier(
                path,
                ax,
                ay,
                ax - px * kr,
                ay - py * kr,
                s1x + dx * kr,
                s1y + dy * kr,
                s1x,
                s1y,
            );
            GdipAddPathLine(path, s1x, s1y, b1x, b1y);
            GdipClosePathFigure(path);
        }
    }
}

fn build_gemini_star(path: *mut GpPath, cx: f32, cy: f32, r: f32) {
    // Estrella de 4 puntas con lados cóncavos: cada cuadrante entra tangente a los ejes.
    let k = r * 0.40;
    unsafe {
        GdipStartPathFigure(path);
        GdipAddPathBezier(path, cx, cy - r, cx, cy - k, cx + k, cy, cx + r, cy);
        GdipAddPathBezier(path, cx + r, cy, cx + k, cy, cx, cy + k, cx, cy + r);
        GdipAddPathBezier(path, cx, cy + r, cx, cy + k, cx - k, cy, cx - r, cy);
        GdipAddPathBezier(path, cx - r, cy, cx - k, cy, cx, cy - k, cx, cy - r);
        GdipClosePathFigure(path);
    }
}

// --- Envoltorios RAII internos para que ningún handle de GDI+ quede suelto ---

struct SolidBrush(*mut GpSolidFill);
impl SolidBrush {
    fn new(color: Color) -> Option<Self> {
        let mut b: *mut GpSolidFill = ptr::null_mut();
        let st = unsafe { GdipCreateSolidFill(color.0, &mut b) };
        if st == 0 && !b.is_null() {
            Some(Self(b))
        } else {
            None
        }
    }
    fn as_brush(&self) -> *mut GpBrush {
        self.0 as *mut GpBrush
    }
}
impl Drop for SolidBrush {
    fn drop(&mut self) {
        unsafe {
            GdipDeleteBrush(self.0 as *mut GpBrush);
        }
    }
}

struct Pen(*mut GpPen);
impl Pen {
    fn new(color: Color, width: f32) -> Option<Self> {
        let mut p: *mut GpPen = ptr::null_mut();
        let st = unsafe { GdipCreatePen1(color.0, width, UnitPixel, &mut p) };
        if st == 0 && !p.is_null() {
            Some(Self(p))
        } else {
            None
        }
    }
}
impl Drop for Pen {
    fn drop(&mut self) {
        unsafe {
            GdipDeletePen(self.0);
        }
    }
}

struct RoundPath(*mut GpPath);
impl RoundPath {
    fn new(r: Rect, radius: f32) -> Option<Self> {
        let mut path: *mut GpPath = ptr::null_mut();
        let st = unsafe { GdipCreatePath(FillModeAlternate, &mut path) };
        if st != 0 || path.is_null() {
            return None;
        }
        let d = (radius * 2.0).min(r.w.min(r.h));
        unsafe {
            if d < 1.0 {
                // GDI+ falla con arcos de tamaño 0: usa rectángulo liso como Sk.Round.
                GdipAddPathRectangle(path, r.x, r.y, r.w, r.h);
            } else {
                GdipAddPathArc(path, r.x, r.y, d, d, 180.0, 90.0);
                GdipAddPathArc(path, r.right() - d, r.y, d, d, 270.0, 90.0);
                GdipAddPathArc(path, r.right() - d, r.bottom() - d, d, d, 0.0, 90.0);
                GdipAddPathArc(path, r.x, r.bottom() - d, d, d, 90.0, 90.0);
                GdipClosePathFigure(path);
            }
        }
        Some(Self(path))
    }
}
impl Drop for RoundPath {
    fn drop(&mut self) {
        unsafe {
            GdipDeletePath(self.0);
        }
    }
}

struct StringFmt(*mut GpStringFormat);
impl StringFmt {
    fn new(wrap: bool, align_h: Align, align_v: Align) -> Option<Self> {
        let mut generic: *mut GpStringFormat = ptr::null_mut();
        let st = unsafe { GdipStringFormatGetGenericTypographic(&mut generic) };
        if st != 0 || generic.is_null() {
            return None;
        }
        let mut fmt: *mut GpStringFormat = ptr::null_mut();
        let st = unsafe { GdipCloneStringFormat(generic, &mut fmt) };
        unsafe {
            GdipDeleteStringFormat(generic);
        }
        if st != 0 || fmt.is_null() {
            return None;
        }
        // Mismo formato para medir y dibujar: sin relleno extra ni LineLimit que corte la última línea.
        let mut flags = StringFormatFlagsNoFitBlackBox
            | StringFormatFlagsNoClip
            | StringFormatFlagsMeasureTrailingSpaces;
        if !wrap {
            flags |= StringFormatFlagsNoWrap;
        }
        unsafe {
            GdipSetStringFormatFlags(fmt, flags);
            GdipSetStringFormatTrimming(fmt, StringTrimmingNone);
            GdipSetStringFormatAlign(fmt, align_h.to_gdip());
            GdipSetStringFormatLineAlign(fmt, align_v.to_gdip());
        }
        Some(Self(fmt))
    }
}
impl Drop for StringFmt {
    fn drop(&mut self) {
        unsafe {
            GdipDeleteStringFormat(self.0);
        }
    }
}

/// Genera dos PNG de prueba visual (fondo opaco y transparente) en `dir` para --gfx-test.
pub fn run_gfx_test(dir: &Path) -> io::Result<()> {
    let _token = Token::start()
        .map_err(|e| io::Error::new(io::ErrorKind::Other, format!("GdiplusStartup: {}", e)))?;

    let opaque = render_test_scene(Color::from_hex("#262624").unwrap());
    opaque.save_png(&dir.join("opaque.png"))?;

    let transparent = render_test_scene(Color::TRANSPARENT);
    transparent.save_png(&dir.join("transparent.png"))?;

    Ok(())
}

fn render_test_scene(bg: Color) -> Bitmap {
    let mut bmp = Bitmap::new(460, 340);

    // Rueda/tira HSV en un bitmap aparte para probar pixels_mut + image().
    let mut hsv_strip = Bitmap::new(160, 22);
    {
        let px = hsv_strip.pixels_mut();
        for y in 0..22usize {
            for x in 0..160usize {
                let h = x as f64 / 159.0 * 360.0;
                let c = from_hsv(h, 0.9, 1.0);
                px[y * 160 + x] = c.to_premul();
            }
        }
    }

    let f_reg = Font::new("Segoe UI", 14.0, Weight::Regular);
    let f_semi = Font::new("Segoe UI", 14.0, Weight::SemiBold);
    let f_bold = Font::new("Segoe UI", 14.0, Weight::Bold);
    let f_fallback = Font::new("FuenteInexistenteXYZ", 12.0, Weight::Regular);

    let mut c = bmp.canvas();
    c.clear(bg);

    let fg = Color::from_hex("#F5F4EF").unwrap();
    let muted = Color::from_hex("#A3A3A3").unwrap();
    let ctrl = Color::from_hex("#30302E").unwrap();
    let line_c = Color::from_hex("#555550").unwrap();
    let accent = Color::from_hex("#009CA6").unwrap();

    // 1. Botón redondeado con texto centrado y borde.
    let btn = Rect::new(20.0, 20.0, 150.0, 36.0);
    c.fill_round(btn, 8.0, ctrl, Some(line_c));
    c.text("Restablecer", &f_semi, fg, btn, Align::Center, Align::Center);

    // Botón acento + círculo indicador + guarda de tamaño 0 (no debe fallar).
    let pill = Rect::new(186.0, 20.0, 120.0, 36.0);
    c.fill_round(pill, 18.0, accent, None);
    c.fill_ellipse(Rect::new(198.0, 33.0, 10.0, 10.0), Color::WHITE);
    c.text(
        "Activo",
        &f_bold,
        Color::WHITE,
        Rect::new(214.0, 20.0, 84.0, 36.0),
        Align::Near,
        Align::Center,
    );
    c.fill_round(Rect::new(20.0, 62.0, 0.0, 4.0), 2.0, accent, None);

    // 2. Degradado vertical HSV (brillo) y banda de tono dibujada con image().
    let top_hsv = from_hsv(185.0, 1.0, 1.0);
    c.gradient_v(Rect::new(20.0, 74.0, 24.0, 120.0), 12.0, top_hsv, Color::BLACK);
    c.fill_round(
        Rect::new(18.0, 106.0, 28.0, 8.0),
        4.0,
        Color::WHITE,
        Some(Color::BLACK),
    );
    c.image(&hsv_strip, 60, 74);

    // 3. Texto en los tres pesos + respaldo a Segoe UI.
    c.text(
        "Regular · Segoe UI 14 px",
        &f_reg,
        fg,
        Rect::new(60.0, 110.0, 240.0, 22.0),
        Align::Near,
        Align::Center,
    );
    c.text(
        "SemiBold · Segoe UI 14 px",
        &f_semi,
        fg,
        Rect::new(60.0, 136.0, 240.0, 22.0),
        Align::Near,
        Align::Center,
    );
    c.text(
        "Bold · Segoe UI 14 px",
        &f_bold,
        fg,
        Rect::new(60.0, 162.0, 240.0, 22.0),
        Align::Near,
        Align::Center,
    );
    c.text(
        "Respaldo a Segoe UI (familia inexistente)",
        &f_fallback,
        muted,
        Rect::new(60.0, 188.0, 260.0, 20.0),
        Align::Near,
        Align::Center,
    );

    // 4. Columna de porcentajes alineados a la derecha en el ancho exacto medido.
    let pcts = [
        ("5h", "8%", Color::from_hex("#6CCB5F").unwrap()),
        ("Sem", "42%", Color::from_hex("#6CCB5F").unwrap()),
        ("Hoy", "85%", Color::from_hex("#FCE100").unwrap()),
        ("Plan", "100%", Color::from_hex("#FF99A4").unwrap()),
        ("Pico", "99.9%", fg),
    ];
    let (col_w, row_h) = c.measure("99.9%", &f_bold);
    let col_x = 370.0;
    let label_x = 322.0;
    // Guías sutiles izquierda y derecha de la columna para revisar alineación y recorte.
    c.line(col_x, 20.0, col_x, 20.0 + pcts.len() as f32 * 24.0, line_c, 1.0);
    c.line(
        col_x + col_w,
        20.0,
        col_x + col_w,
        20.0 + pcts.len() as f32 * 24.0,
        accent,
        1.0,
    );
    for (i, (lbl, pct, col)) in pcts.iter().enumerate() {
        let y = 20.0 + i as f32 * 24.0;
        c.text(
            lbl,
            &f_reg,
            muted,
            Rect::new(label_x, y, 44.0, row_h.max(20.0)),
            Align::Near,
            Align::Center,
        );
        c.text(
            pct,
            &f_bold,
            *col,
            Rect::new(col_x, y, col_w, row_h.max(20.0)),
            Align::Far,
            Align::Center,
        );
    }

    // 5. Texto envuelto medido y dibujado en el mismo ancho + prueba de clip/unclip.
    let sample = "Texto envuelto en varias líneas para comprobar que measure_wrapped y text_wrapped usan exactamente el mismo formato sin recortes.";
    let wrap_w = 290.0;
    let (_, wrap_h) = c.measure_wrapped(sample, &f_reg, wrap_w);
    let wrap_box = Rect::new(20.0, 224.0, wrap_w, wrap_h);
    c.fill_round(wrap_box, 4.0, Color::TRANSPARENT, Some(line_c));
    c.text_wrapped(sample, &f_reg, muted, wrap_box, Align::Near, Align::Near);

    // Clipping: barra recortada a la mitad dentro de su caja.
    let bar_box = Rect::new(330.0, 224.0, 100.0, 14.0);
    c.fill_round(bar_box, 7.0, ctrl, Some(line_c));
    c.clip(Rect::new(330.0, 224.0, 55.0, 14.0));
    c.fill_round(bar_box, 7.0, accent, None);
    c.unclip();

    drop(c);
    bmp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_hex_mix_and_hsv_roundtrip() {
        let c = Color::from_hex("#009CA6").unwrap();
        assert_eq!((c.a(), c.r(), c.g(), c.b()), (255, 0x00, 0x9C, 0xA6));
        assert_eq!(to_hex(c), "#009CA6");

        let (h, s, v) = to_hsv(c);
        let back = from_hsv(h, s, v);
        assert!((back.r() as i32 - c.r() as i32).abs() <= 1);
        assert!((back.g() as i32 - c.g() as i32).abs() <= 1);
        assert!((back.b() as i32 - c.b() as i32).abs() <= 1);

        let mid = Color::mix(Color::BLACK, Color::WHITE, 0.5);
        assert_eq!(mid.r(), 128);
        assert_eq!(mid.g(), 128);
        assert_eq!(mid.b(), 128);
    }

    #[test]
    fn opaque_and_transparent_alpha_invariants() {
        let _token = Token::start().unwrap();
        let font = Font::new("Segoe UI", 14.0, Weight::Bold);

        // Fondo opaco: todos los píxeles siguen con alfa 255 tras dibujar texto y formas.
        let mut op = Bitmap::new(140, 40);
        {
            let mut c = op.canvas();
            c.clear(Color::from_hex("#262624").unwrap());
            c.fill_round(Rect::new(4.0, 4.0, 132.0, 32.0), 8.0, Color::from_hex("#30302E").unwrap(), Some(Color::from_hex("#3A3A38").unwrap()));
            c.text("100%", &font, Color::WHITE, Rect::new(4.0, 4.0, 132.0, 32.0), Align::Far, Align::Center);
        }
        assert!(
            op.pixels().iter().all(|&p| (p >> 24) == 255),
            "píxel en fondo opaco perdió alfa 255"
        );

        // Fondo transparente: texto mantiene alfa válido premultiplicado y esquinas vacías siguen en 0.
        let mut tr = Bitmap::new(140, 40);
        {
            let mut c = tr.canvas();
            c.clear(Color::TRANSPARENT);
            c.text("100%", &font, Color::WHITE, Rect::new(10.0, 4.0, 120.0, 32.0), Align::Near, Align::Center);
        }
        assert_eq!(tr.pixels()[0], 0, "píxel vacío debe seguir transparente");
        let lit = tr.pixels().iter().filter(|&&p| (p >> 24) > 0).count();
        assert!(lit > 20, "el texto sobre fondo transparente no pintó píxeles");
        for &p in tr.pixels() {
            let a = (p >> 24) & 0xFF;
            let r = (p >> 16) & 0xFF;
            let g = (p >> 8) & 0xFF;
            let b = p & 0xFF;
            assert!(r <= a && g <= a && b <= a, "píxel no premultiplicado: {:#010X}", p);
        }
    }

    #[test]
    fn size_zero_guards_do_not_fail() {
        let _token = Token::start().unwrap();
        let mut bmp = Bitmap::new(0, 0);
        assert_eq!((bmp.width(), bmp.height()), (1, 1));
        let mut c = bmp.canvas();
        c.fill_rect(Rect::new(0.0, 0.0, 0.0, 0.0), Color::WHITE);
        c.fill_round(Rect::new(0.0, 0.0, 0.0, 10.0), 5.0, Color::WHITE, Some(Color::BLACK));
        c.fill_round(Rect::new(0.0, 0.0, 10.0, 0.5), 5.0, Color::WHITE, None);
        c.gradient_v(Rect::new(0.0, 0.0, 0.0, 0.0), 4.0, Color::WHITE, Color::BLACK);
        c.fill_ellipse(Rect::new(0.0, 0.0, 0.0, 0.0), Color::WHITE);
    }

    #[test]
    fn font_fallback_and_measure_consistency() {
        let _token = Token::start().unwrap();
        let f_reg = Font::new("Segoe UI", 14.0, Weight::Regular);
        let f_semi = Font::new("Segoe UI", 14.0, Weight::SemiBold);
        let f_bold = Font::new("Segoe UI", 14.0, Weight::Bold);
        let f_cons_semi = Font::new("Consolas", 13.0, Weight::SemiBold);
        let f_missing = Font::new("FamiliaInexistente12345", 14.0, Weight::Regular);
        assert!(!f_reg.handle.is_null());
        assert!(!f_semi.handle.is_null());
        assert!(!f_bold.handle.is_null());
        assert!(!f_cons_semi.handle.is_null());
        assert!(!f_missing.handle.is_null());

        let mut scratch = Bitmap::new(1, 1);
        let mut opaque = Bitmap::new(200, 50);
        let (w_tr, h_tr) = {
            let c = scratch.canvas();
            c.measure("100%", &f_bold)
        };
        let (w_op, h_op) = {
            let mut c = opaque.canvas();
            c.clear(Color::from_hex("#262624").unwrap());
            c.measure("100%", &f_bold)
        };
        assert!(w_tr > 0.0 && h_tr > 0.0);
        assert_eq!((w_tr, h_tr), (w_op, h_op));

        let (w_miss, h_miss) = {
            let c = scratch.canvas();
            c.measure("Prueba", &f_missing)
        };
        assert!(w_miss > 0.0 && h_miss > 0.0);
    }

    #[test]
    fn vector_logos_paint_inside_bounds() {
        let _token = Token::start().unwrap();
        for (logo, dark) in [
            (Logo::Claude, true),
            (Logo::Gemini, true),
            (Logo::Gemini, false),
        ] {
            let mut bmp = Bitmap::new(14, 14);
            {
                let mut c = bmp.canvas();
                c.clear(Color::TRANSPARENT);
                draw_logo(&mut c, logo, Rect::new(0.0, 0.0, 14.0, 14.0), dark);
            }
            let lit = bmp.pixels().iter().filter(|&&p| (p >> 24) > 0).count();
            assert!(lit > 25 && lit < 180, "logo {:?} pintó {} píxeles", logo, lit);
        }
    }

    #[test]
    fn ui_font_and_fallback_render_all_scripts_and_wrap_cjk() {
        let _token = Token::start().unwrap();
        // Cada nombre nativo debe pintar píxeles reales tanto en su fuente de interfaz como en Segoe UI y Consolas.
        for info in &crate::lang::LANGUAGES {
            let fam = ui_font_family(info.lang);
            for family in [fam, "Segoe UI", "Consolas"] {
                let font = Font::new(family, 13.0, Weight::Regular);
                let mut bmp = Bitmap::new(220, 32);
                {
                    let mut c = bmp.canvas();
                    c.clear(Color::TRANSPARENT);
                    c.text(
                        info.native,
                        &font,
                        Color::WHITE,
                        Rect::new(0.0, 0.0, 220.0, 32.0),
                        Align::Near,
                        Align::Center,
                    );
                }
                let lit = bmp.pixels().iter().filter(|&&p| (p >> 24) > 0).count();
                assert!(
                    lit > 20,
                    "sin glifos para {:?} con familia {:?}",
                    info.native,
                    family
                );
            }
        }

        // Chino y japonés sin espacios deben partirse en varias líneas al medir con ancho fijo.
        let mut scratch = Bitmap::new(1, 1);
        let c = scratch.canvas();
        for (lang, sample) in [
            (
                Lang::Zh,
                "这是中文自动换行测试没有任何空格用来检查在较窄区域里是否能够正确断行而不超出边界",
            ),
            (
                Lang::Ja,
                "これはスペースなしの日本語折り返しテストです狭い幅の中で正しく改行されるか確認します",
            ),
        ] {
            let font = Font::new(ui_font_family(lang), 13.0, Weight::Regular);
            let (one_w, one_h) = c.measure(sample, &font);
            let max_w = 160.0;
            assert!(one_w > max_w * 2.0);
            let (wrap_w, wrap_h) = c.measure_wrapped(sample, &font, max_w);
            assert!(
                wrap_w <= max_w + 1.0,
                "{:?}: ancho envuelto {} supera {}",
                lang,
                wrap_w,
                max_w
            );
            assert!(
                wrap_h >= one_h * 2.0,
                "{:?}: alto envuelto {} no muestra salto de línea (una línea = {})",
                lang,
                wrap_h,
                one_h
            );
        }
    }
}
