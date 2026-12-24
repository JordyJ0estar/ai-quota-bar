// Stub de la ventana de Ajustes para el trabajo en paralelo (Etapa 2b agente B).
use windows_sys::Win32::Foundation::HWND;

use crate::gfx;

pub fn open(_owner: HWND) {}

pub fn sync() {}

pub fn render_page(_page: usize, _scale: f32) -> gfx::Bitmap {
    gfx::Bitmap::new(1, 1)
}
