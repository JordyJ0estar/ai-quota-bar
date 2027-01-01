// Lógica de instalación, actualización y desinstalación sin interfaz gráfica.
use std::ffi::{c_void, OsStr, OsString};
use std::fs::{self, File};
use std::io::{self, Write};
use std::mem::{size_of, zeroed};
use std::os::windows::ffi::OsStringExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr;
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::core::{GUID, HRESULT};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE, S_FALSE, S_OK};
use windows_sys::Win32::Storage::FileSystem::{
    GetFileAttributesW, GetFileVersionInfoSizeW, GetFileVersionInfoW, MoveFileExW, VerQueryValueW,
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, INVALID_FILE_ATTRIBUTES,
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, SYNCHRONIZE, VS_FIXEDFILEINFO,
};
use windows_sys::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW, TerminateProcess,
    WaitForSingleObject, CREATE_NO_WINDOW, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
};
use windows_sys::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_Programs, SHGetKnownFolderPath};
use windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

use crate::config::{Paths, Startup};
use crate::lang::{self, tx, Lang, Txt};
use crate::setup_ui::{start_menu_name, COPY_ERROR, STEP_COPYING, UNINSTALL_TITLE};
use crate::util::{wide_str, write_atomic};

pub(crate) const STEP_CLOSING: Txt = tx("Cerrando el widget", "Closing the widget");
pub(crate) const STEP_SHORTCUTS: Txt = tx("Creando accesos directos", "Creating shortcuts");
pub(crate) const STEP_REMOVING: Txt = tx("Quitando archivos", "Removing files");

const APP_DESC: Txt = tx(
    "Límites de uso de IA: Claude y Gemini",
    "AI usage limits: Claude and Gemini",
);
const SHORTCUT_ERROR: Txt = tx(
    "No se pudieron crear los accesos directos.",
    "Could not create the shortcuts.",
);
const STARTUP_ERROR: Txt = tx(
    "No se pudo configurar el inicio con Windows.",
    "Could not set up Windows startup.",
);
pub(crate) const REMOVE_ERROR: Txt = tx("No se pudo borrar:", "Could not remove:");

const INSTALAR_PS1: &[u8] = include_bytes!("../instalar.ps1");
const RETRY_TIMEOUT: Duration = Duration::from_secs(3);
const RETRY_STEP: Duration = Duration::from_millis(100);
const RPC_E_CHANGED_MODE: HRESULT = 0x8001_0106u32 as i32;
const TEMP_UNINSTALL_PREFIX: &str = "AIQuotaBar-desinstalar-";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Targets {
    pub dest: PathBuf,
    pub conf: PathBuf,
    pub programs: PathBuf,
    pub desktop: PathBuf,
    pub system: bool,
}

impl Targets {
    /// Resuelve las carpetas destino; en compilación debug respeta `AQB_SETUP_ROOT` sin tocar registro.
    pub(crate) fn resolve() -> io::Result<Self> {
        if cfg!(debug_assertions) {
            if let Some(root) = std::env::var_os("AQB_SETUP_ROOT").filter(|v| !v.is_empty()) {
                return Self::from_test_root(PathBuf::from(root));
            }
        }
        let local = std::env::var_os("LOCALAPPDATA")
            .filter(|v| !v.is_empty())
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "LOCALAPPDATA no definido"))?;
        let local_path = PathBuf::from(local);
        if !local_path.is_absolute() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "LOCALAPPDATA no es una ruta absoluta",
            ));
        }
        Ok(Self {
            dest: local_path.join("AIQuotaBar"),
            conf: Paths::resolve().conf,
            programs: known_folder(&FOLDERID_Programs)?,
            desktop: known_folder(&FOLDERID_Desktop)?,
            system: true,
        })
    }

    fn from_test_root(root: PathBuf) -> io::Result<Self> {
        if !root.is_absolute() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "AQB_SETUP_ROOT debe ser una ruta absoluta",
            ));
        }
        Ok(Self {
            dest: root.join("dest"),
            conf: root.join("conf"),
            programs: root.join("programs"),
            desktop: root.join("desktop"),
            system: false,
        })
    }

    pub(crate) fn exe_path(&self) -> PathBuf {
        self.dest.join("AIQuotaBar.exe")
    }

    pub(crate) fn desktop_link(&self) -> PathBuf {
        self.desktop.join("AI Quota Bar.lnk")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Installed {
    pub exe_exists: bool,
    pub version: Option<String>,
    pub desktop: bool,
    pub startup: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Outcome {
    pub was_running: bool,
}

/// Consulta si el programa ya está instalado, su versión incrustada y las opciones activas.
pub(crate) fn state(targets: &Targets) -> Installed {
    let exe = targets.exe_path();
    let exe_exists = exe.is_file();
    let version = if exe_exists {
        read_file_version(&exe)
    } else {
        None
    };
    let (desktop, startup) = if exe_exists {
        (
            targets.desktop_link().exists(),
            if targets.system {
                Startup::is_enabled()
            } else {
                false
            },
        )
    } else {
        (false, true)
    };
    Installed {
        exe_exists,
        version,
        desktop,
        startup,
    }
}

/// Instala o actualiza AI Quota Bar usando el idioma activo.
pub(crate) fn install(
    targets: &Targets,
    src: &Path,
    desktop: bool,
    startup: bool,
    progress: &dyn Fn(Txt, f32),
) -> Result<Outcome, String> {
    install_for(targets, src, desktop, startup, lang::current(), progress)
}

/// Variante con idioma explícito para pruebas paralelas sin tocar estado global.
pub(crate) fn install_for(
    targets: &Targets,
    src: &Path,
    desktop: bool,
    startup: bool,
    ui_lang: Lang,
    progress: &dyn Fn(Txt, f32),
) -> Result<Outcome, String> {
    let exe = targets.exe_path();
    let tmp = targets.dest.join("AIQuotaBar.exe.nuevo");
    let copy_err = |e: &io::Error| format!("{}\n{}", lang::pick_for(ui_lang, COPY_ERROR), e);

    // 1. Prepara carpeta y copia a .nuevo antes de cerrar nada para dejar intacto lo instalado si falla.
    progress(STEP_COPYING, 0.15);
    fs::create_dir_all(&targets.dest).map_err(|e| copy_err(&e))?;
    let same = same_file_path(src, &exe);
    if !same {
        let data = fs::read(src).map_err(|e| copy_err(&e))?;
        if let Err(e) = write_and_sync(&tmp, &data) {
            let _ = fs::remove_file(&tmp);
            return Err(copy_err(&e));
        }
    }

    // 2. Cierra solo el widget instalado en `dest\AIQuotaBar.exe` (por ruta exacta, seguro en pruebas).
    progress(STEP_CLOSING, 0.35);
    let was_running = close_installed_exe(&exe);
    let reopen_if_needed = || {
        if was_running {
            launch_installed(targets);
        }
    };

    // 3. Reemplaza el exe con MoveFileExW reintentando hasta 3 s.
    progress(STEP_COPYING, 0.55);
    if !same {
        if let Err(e) = move_replace_retry(&tmp, &exe, RETRY_TIMEOUT) {
            let _ = fs::remove_file(&tmp);
            reopen_if_needed();
            return Err(copy_err(&e));
        }
    }

    // 4. Conserva instalar.ps1 junto al exe para accesos antiguos con -Desinstalar.
    if let Err(e) = write_atomic(&targets.dest.join("instalar.ps1"), INSTALAR_PS1) {
        reopen_if_needed();
        return Err(copy_err(&e));
    }

    // 5. Limpia variantes de menú Inicio y crea accesos directos con IShellLinkW.
    progress(STEP_SHORTCUTS, 0.78);
    if let Err(e) = update_shortcuts(targets, &exe, desktop, ui_lang) {
        reopen_if_needed();
        return Err(format!(
            "{}\n{}",
            lang::pick_for(ui_lang, SHORTCUT_ERROR),
            e
        ));
    }

    // 6. Configura el inicio con Windows siempre apuntando a dest\AIQuotaBar.exe.
    progress(STEP_SHORTCUTS, 0.92);
    if targets.system {
        if let Err(e) = Startup::set_enabled_for(startup, &exe) {
            reopen_if_needed();
            return Err(format!("{}\n{}", lang::pick_for(ui_lang, STARTUP_ERROR), e));
        }
    }

    progress(STEP_SHORTCUTS, 1.0);
    Ok(Outcome { was_running })
}

/// Desinstala AI Quota Bar usando el idioma activo.
pub(crate) fn uninstall(
    targets: &Targets,
    wipe: bool,
    progress: &dyn Fn(Txt, f32),
) -> Result<(), String> {
    uninstall_for(targets, wipe, lang::current(), progress)
}

/// Variante de desinstalación con idioma explícito para pruebas paralelas.
pub(crate) fn uninstall_for(
    targets: &Targets,
    wipe: bool,
    ui_lang: Lang,
    progress: &dyn Fn(Txt, f32),
) -> Result<(), String> {
    let exe = targets.exe_path();
    progress(STEP_CLOSING, 0.2);
    close_installed_exe(&exe);

    progress(STEP_REMOVING, 0.4);
    if targets.system {
        let _ = Startup::set_enabled_for(false, Path::new(""));
        crate::ai_notice::remove_all(&Paths::resolve());
    }
    remove_all_shortcuts(targets);

    let mut left: Vec<String> = Vec::new();
    progress(STEP_REMOVING, 0.7);
    if let Err(path_str) =
        safe_remove_dir_retry(&targets.dest, "AIQuotaBar", "dest", targets.system)
    {
        left.push(path_str);
    }
    if wipe {
        progress(STEP_REMOVING, 0.88);
        if let Err(path_str) =
            safe_remove_dir_retry(&targets.conf, "ai-quota-bar", "conf", targets.system)
        {
            left.push(path_str);
        }
    }

    progress(STEP_REMOVING, 1.0);
    if !left.is_empty() {
        return Err(format!(
            "{}\n{}",
            lang::pick_for(ui_lang, REMOVE_ERROR),
            left.join("\n")
        ));
    }
    Ok(())
}

/// Lanza el ejecutable instalado con directorio de trabajo `dest`.
pub(crate) fn launch_installed(targets: &Targets) {
    let exe = targets.exe_path();
    if exe.is_file() {
        let _ = Command::new(&exe).current_dir(&targets.dest).spawn();
    }
}

/// Si `--desinstalar` corre desde dentro de `dest`, copia el exe a `%TEMP%` y lo relanza para poder borrar `dest`.
pub(crate) fn relaunch_from_temp_if_inside_dest() -> Result<Option<i32>, String> {
    let cur = std::env::current_exe().map_err(|e| e.to_string())?;
    let targets = Targets::resolve().map_err(|e| e.to_string())?;
    if !is_inside_dir(&cur, &targets.dest) {
        return Ok(None);
    }
    let temp = std::env::temp_dir();
    let pid = unsafe { GetCurrentProcessId() };
    let tmp_dir = temp.join(format!("{TEMP_UNINSTALL_PREFIX}{pid}"));
    fs::create_dir_all(&tmp_dir).map_err(|e| format!("{}\n{e}", lang::pick(COPY_ERROR)))?;
    let tmp_exe = tmp_dir.join("AIQuotaBar.exe");
    let data = fs::read(&cur).map_err(|e| format!("{}\n{e}", lang::pick(COPY_ERROR)))?;
    if let Err(e) = write_and_sync(&tmp_exe, &data) {
        let _ = fs::remove_dir_all(&tmp_dir);
        return Err(format!("{}\n{e}", lang::pick(COPY_ERROR)));
    }
    let child = match Command::new(&tmp_exe)
        .args(["--desinstalar", "--temporal"])
        .current_dir(&temp)
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            let _ = fs::remove_dir_all(&tmp_dir);
            return Err(format!("{}\n{e}", lang::pick(COPY_ERROR)));
        }
    };
    unsafe {
        AllowSetForegroundWindow(child.id());
    }
    Ok(Some(0))
}

pub(crate) fn system32_dir() -> Option<PathBuf> {
    let root = std::env::var_os("SystemRoot").filter(|v| !v.is_empty())?;
    let p = PathBuf::from(root);
    if !p.is_absolute() {
        return None;
    }
    Some(p.join("System32"))
}

/// Programa el borrado diferido de la carpeta temporal de desinstalación con rutas completas de System32.
pub(crate) fn schedule_temp_cleanup() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let temp = std::env::temp_dir();
    let Some(folder) = temp_cleanup_folder(&exe, &temp) else {
        return;
    };
    let Some(sys32) = system32_dir() else {
        return;
    };
    let cmd_exe = sys32.join("cmd.exe");
    let ping_exe = sys32.join("ping.exe");
    let cmd = format!(
        "/d /c \"\"{}\" -n 3 127.0.0.1 >nul & rd /s /q {folder}\"",
        ping_exe.display()
    );
    let _ = Command::new(&cmd_exe)
        .raw_arg(cmd)
        .current_dir(&temp)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}

fn temp_cleanup_folder(exe: &Path, temp_dir: &Path) -> Option<String> {
    let parent = exe.parent()?;
    let grand = parent.parent()?;
    if normalize_path(grand) != normalize_path(temp_dir) {
        return None;
    }
    let name = parent.file_name()?.to_str()?;
    let rest = name.strip_prefix(TEMP_UNINSTALL_PREFIX)?;
    if rest.is_empty() || !rest.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(name.to_string())
}

// --- Ayudantes de archivos, rutas y procesos ---

fn write_and_sync(path: &Path, data: &[u8]) -> io::Result<()> {
    let mut f = File::create(path)?;
    f.write_all(data)?;
    f.sync_all()
}

fn normalize_path(p: &Path) -> String {
    let full = fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let s = full.to_string_lossy().replace('/', "\\");
    let stripped = s
        .strip_prefix(r"\\?\UNC\")
        .map(|r| format!(r"\\{}", r))
        .or_else(|| s.strip_prefix(r"\\?\").map(str::to_string))
        .unwrap_or(s);
    stripped.trim_end_matches('\\').to_lowercase()
}

fn same_file_path(a: &Path, b: &Path) -> bool {
    let (Ok(ca), Ok(cb)) = (fs::canonicalize(a), fs::canonicalize(b)) else {
        return false;
    };
    normalize_path(&ca) == normalize_path(&cb)
}

fn is_inside_dir(file: &Path, dir: &Path) -> bool {
    let f = normalize_path(file);
    let d = normalize_path(dir);
    f.starts_with(&format!("{d}\\"))
}

fn move_replace_retry(src: &Path, dst: &Path, timeout: Duration) -> io::Result<()> {
    let src_w = wide_str(src.as_os_str());
    let dst_w = wide_str(dst.as_os_str());
    let deadline = Instant::now() + timeout;
    loop {
        let ok = unsafe {
            MoveFileExW(
                src_w.as_ptr(),
                dst_w.as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        };
        if ok != 0 {
            return Ok(());
        }
        let err = io::Error::last_os_error();
        if Instant::now() >= deadline {
            return Err(err);
        }
        thread::sleep(RETRY_STEP);
    }
}

fn known_folder(rfid: &GUID) -> io::Result<PathBuf> {
    let mut raw: *mut u16 = ptr::null_mut();
    let hr = unsafe { SHGetKnownFolderPath(rfid, 0, ptr::null_mut(), &mut raw) };
    if hr != 0 || raw.is_null() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("SHGetKnownFolderPath falló ({:#X})", hr),
        ));
    }
    let mut len = 0usize;
    unsafe {
        while *raw.add(len) != 0 {
            len += 1;
        }
        let slice = std::slice::from_raw_parts(raw, len);
        let path = PathBuf::from(OsString::from_wide(slice));
        CoTaskMemFree(raw as *const c_void);
        Ok(path)
    }
}

/// Lee la versión `VS_FIXEDFILEINFO` incrustada en el recurso VERSIONINFO del ejecutable.
pub(crate) fn read_file_version(path: &Path) -> Option<String> {
    let path_w = wide_str(path.as_os_str());
    let mut dummy: u32 = 0;
    let size = unsafe { GetFileVersionInfoSizeW(path_w.as_ptr(), &mut dummy) };
    if size == 0 {
        return None;
    }
    let mut buf = vec![0u8; size as usize];
    let ok =
        unsafe { GetFileVersionInfoW(path_w.as_ptr(), 0, size, buf.as_mut_ptr() as *mut c_void) };
    if ok == 0 {
        return None;
    }
    let root_w = wide_str(OsStr::new("\\"));
    let mut ptr_val: *mut c_void = ptr::null_mut();
    let mut len: u32 = 0;
    let ok = unsafe {
        VerQueryValueW(
            buf.as_ptr() as *const c_void,
            root_w.as_ptr(),
            &mut ptr_val,
            &mut len,
        )
    };
    if ok != 0 && !ptr_val.is_null() && (len as usize) >= size_of::<VS_FIXEDFILEINFO>() {
        let info = unsafe { &*(ptr_val as *const VS_FIXEDFILEINFO) };
        let maj = (info.dwFileVersionMS >> 16) & 0xFFFF;
        let min = info.dwFileVersionMS & 0xFFFF;
        let pat = (info.dwFileVersionLS >> 16) & 0xFFFF;
        let bld = info.dwFileVersionLS & 0xFFFF;
        return Some(if bld != 0 {
            format!("{maj}.{min}.{pat}.{bld}")
        } else {
            format!("{maj}.{min}.{pat}")
        });
    }
    None
}

struct OwnedHandle(HANDLE);
impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

/// Cierra solo las instancias de `AIQuotaBar.exe` cuya ruta de imagen coincida con `exe_path`.
fn close_installed_exe(exe_path: &Path) -> bool {
    let target_norm = normalize_path(exe_path);
    let my_pid = unsafe { GetCurrentProcessId() };
    let snap = OwnedHandle(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) });
    if snap.0.is_null() || snap.0 == INVALID_HANDLE_VALUE {
        return false;
    }

    let mut pe: PROCESSENTRY32W = unsafe { zeroed() };
    pe.dwSize = size_of::<PROCESSENTRY32W>() as u32;
    if unsafe { Process32FirstW(snap.0, &mut pe) } == 0 {
        return false;
    }

    let mut was_running = false;
    loop {
        let pid = pe.th32ProcessID;
        if pid != 0 && pid != my_pid && wide_slice_eq_ignore_case(&pe.szExeFile, "aiquotabar.exe") {
            let h = OwnedHandle(unsafe {
                OpenProcess(
                    PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE | SYNCHRONIZE,
                    0,
                    pid,
                )
            });
            if !h.0.is_null() {
                if let Some(proc_path) = query_process_image(h.0) {
                    if normalize_path(&proc_path) == target_norm {
                        was_running = true;
                        unsafe {
                            TerminateProcess(h.0, 0);
                            WaitForSingleObject(h.0, 5_000);
                        }
                    }
                }
            }
        }
        if unsafe { Process32NextW(snap.0, &mut pe) } == 0 {
            break;
        }
    }
    was_running
}

fn wide_slice_eq_ignore_case(buf: &[u16], ascii_lower: &str) -> bool {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    if end != ascii_lower.len() {
        return false;
    }
    buf[..end]
        .iter()
        .zip(ascii_lower.bytes())
        .all(|(&w, b)| (w as u32) < 128 && (w as u8).to_ascii_lowercase() == b)
}

fn query_process_image(h: HANDLE) -> Option<PathBuf> {
    let mut buf = vec![0u16; 1024];
    let mut len = buf.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len) };
    if ok != 0 && len > 0 {
        Some(PathBuf::from(OsString::from_wide(&buf[..len as usize])))
    } else {
        None
    }
}

// --- Borrado recursivo seguro (sin seguir enlaces ni puntos de unión) ---

fn safe_remove_dir_retry(
    path: &Path,
    expected_name: &str,
    test_name: &str,
    system: bool,
) -> Result<(), String> {
    if !is_expected_dir(path, expected_name, test_name, system) {
        return Err(path.display().to_string());
    }
    let attrs = file_attrs(path);
    if attrs == INVALID_FILE_ATTRIBUTES {
        return Ok(());
    }
    if (attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
        return Err(path.display().to_string());
    }

    let deadline = Instant::now() + RETRY_TIMEOUT;
    loop {
        match remove_tree_no_reparse(path) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == io::ErrorKind::InvalidInput => {
                return Err(path.display().to_string());
            }
            Err(_) => {
                if file_attrs(path) == INVALID_FILE_ATTRIBUTES {
                    return Ok(());
                }
                if Instant::now() >= deadline {
                    return Err(path.display().to_string());
                }
                thread::sleep(RETRY_STEP);
            }
        }
    }
}

fn is_expected_dir(path: &Path, expected_name: &str, test_name: &str, system: bool) -> bool {
    if !path.is_absolute() {
        return false;
    }
    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    if name.eq_ignore_ascii_case(expected_name) {
        return true;
    }
    !system && name.eq_ignore_ascii_case(test_name)
}

fn file_attrs(path: &Path) -> u32 {
    let w = wide_str(path.as_os_str());
    unsafe { GetFileAttributesW(w.as_ptr()) }
}

fn remove_tree_no_reparse(path: &Path) -> io::Result<()> {
    let attrs = file_attrs(path);
    if attrs == INVALID_FILE_ATTRIBUTES {
        return Ok(());
    }
    if (attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "enlace o punto de unión",
        ));
    }
    if (attrs & FILE_ATTRIBUTE_DIRECTORY) == 0 {
        return fs::remove_file(path);
    }
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        remove_tree_no_reparse(&entry.path())?;
    }
    fs::remove_dir(path)
}

// --- Accesos directos .lnk mediante COM (IShellLinkW + IPersistFile) ---

const CLSID_SHELL_LINK: GUID = GUID {
    data1: 0x0002_1401,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};
const IID_ISHELL_LINK_W: GUID = GUID {
    data1: 0x0002_14F9,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};
const IID_IPERSIST_FILE: GUID = GUID {
    data1: 0x0000_010B,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};

#[repr(C)]
struct IShellLinkWVtbl {
    query_interface:
        unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    get_path: unsafe extern "system" fn(*mut c_void, *mut u16, i32, *mut c_void, u32) -> HRESULT,
    _get_id_list: *const c_void,
    _set_id_list: *const c_void,
    _get_description: *const c_void,
    set_description: unsafe extern "system" fn(*mut c_void, *const u16) -> HRESULT,
    _get_working_directory: *const c_void,
    set_working_directory: unsafe extern "system" fn(*mut c_void, *const u16) -> HRESULT,
    get_arguments: unsafe extern "system" fn(*mut c_void, *mut u16, i32) -> HRESULT,
    set_arguments: unsafe extern "system" fn(*mut c_void, *const u16) -> HRESULT,
    _get_hotkey: *const c_void,
    _set_hotkey: *const c_void,
    _get_show_cmd: *const c_void,
    _set_show_cmd: *const c_void,
    _get_icon_location: *const c_void,
    set_icon_location: unsafe extern "system" fn(*mut c_void, *const u16, i32) -> HRESULT,
    _set_relative_path: *const c_void,
    _resolve: *const c_void,
    set_path: unsafe extern "system" fn(*mut c_void, *const u16) -> HRESULT,
}

#[repr(C)]
struct IShellLinkW {
    vtbl: *const IShellLinkWVtbl,
}

#[repr(C)]
struct IPersistFileVtbl {
    query_interface:
        unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    _get_class_id: *const c_void,
    _is_dirty: *const c_void,
    load: unsafe extern "system" fn(*mut c_void, *const u16, u32) -> HRESULT,
    save: unsafe extern "system" fn(*mut c_void, *const u16, i32) -> HRESULT,
    _save_completed: *const c_void,
    _get_cur_file: *const c_void,
}

#[repr(C)]
struct IPersistFile {
    vtbl: *const IPersistFileVtbl,
}

struct ComGuard {
    should_uninit: bool,
}

impl ComGuard {
    fn init() -> io::Result<Self> {
        let hr = unsafe { CoInitializeEx(ptr::null(), COINIT_APARTMENTTHREADED as u32) };
        if hr == S_OK || hr == S_FALSE {
            Ok(Self {
                should_uninit: true,
            })
        } else if hr == RPC_E_CHANGED_MODE {
            Ok(Self {
                should_uninit: false,
            })
        } else {
            Err(com_err("CoInitializeEx", hr))
        }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

struct ShellLink(*mut IShellLinkW);
impl Drop for ShellLink {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                ((*(*self.0).vtbl).release)(self.0 as *mut c_void);
            }
        }
    }
}

struct PersistFile(*mut IPersistFile);
impl Drop for PersistFile {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                ((*(*self.0).vtbl).release)(self.0 as *mut c_void);
            }
        }
    }
}

fn com_err(op: &str, hr: HRESULT) -> io::Error {
    io::Error::new(
        io::ErrorKind::Other,
        format!("{op} falló ({:#010X})", hr as u32),
    )
}

fn check_hr(op: &str, hr: HRESULT) -> io::Result<()> {
    if hr >= 0 {
        Ok(())
    } else {
        Err(com_err(op, hr))
    }
}

fn create_shell_link() -> io::Result<(ShellLink, PersistFile)> {
    let mut sl_raw: *mut c_void = ptr::null_mut();
    let hr = unsafe {
        CoCreateInstance(
            &CLSID_SHELL_LINK,
            ptr::null_mut(),
            CLSCTX_INPROC_SERVER,
            &IID_ISHELL_LINK_W,
            &mut sl_raw,
        )
    };
    check_hr("CoCreateInstance", hr)?;
    let sl = ShellLink(sl_raw as *mut IShellLinkW);

    let mut pf_raw: *mut c_void = ptr::null_mut();
    let hr = unsafe {
        ((*(*sl.0).vtbl).query_interface)(sl.0 as *mut c_void, &IID_IPERSIST_FILE, &mut pf_raw)
    };
    check_hr("QueryInterface(IPersistFile)", hr)?;
    let pf = PersistFile(pf_raw as *mut IPersistFile);
    Ok((sl, pf))
}

fn create_shortcut(
    lnk_path: &Path,
    target: &Path,
    args: &str,
    workdir: &Path,
    icon_exe: &Path,
    desc: &str,
) -> io::Result<()> {
    let (sl, pf) = create_shell_link()?;
    let target_w = wide_str(target.as_os_str());
    let args_w = wide_str(OsStr::new(args));
    let work_w = wide_str(workdir.as_os_str());
    let icon_w = wide_str(icon_exe.as_os_str());
    let desc_w = wide_str(OsStr::new(desc));
    let lnk_w = wide_str(lnk_path.as_os_str());

    unsafe {
        let v = &*(*sl.0).vtbl;
        check_hr(
            "SetPath",
            (v.set_path)(sl.0 as *mut c_void, target_w.as_ptr()),
        )?;
        check_hr(
            "SetArguments",
            (v.set_arguments)(sl.0 as *mut c_void, args_w.as_ptr()),
        )?;
        check_hr(
            "SetWorkingDirectory",
            (v.set_working_directory)(sl.0 as *mut c_void, work_w.as_ptr()),
        )?;
        check_hr(
            "SetIconLocation",
            (v.set_icon_location)(sl.0 as *mut c_void, icon_w.as_ptr(), 0),
        )?;
        check_hr(
            "SetDescription",
            (v.set_description)(sl.0 as *mut c_void, desc_w.as_ptr()),
        )?;
        check_hr(
            "Save",
            ((*(*pf.0).vtbl).save)(pf.0 as *mut c_void, lnk_w.as_ptr(), 1),
        )?;
    }
    Ok(())
}

#[cfg(test)]
fn read_shortcut(lnk_path: &Path) -> io::Result<(String, String)> {
    use windows_sys::Win32::Foundation::MAX_PATH;
    let _com = ComGuard::init()?;
    let (sl, pf) = create_shell_link()?;
    let lnk_w = wide_str(lnk_path.as_os_str());
    unsafe {
        check_hr(
            "Load",
            ((*(*pf.0).vtbl).load)(pf.0 as *mut c_void, lnk_w.as_ptr(), 0),
        )?;
        let v = &*(*sl.0).vtbl;
        let mut path_buf = vec![0u16; MAX_PATH as usize * 4];
        check_hr(
            "GetPath",
            (v.get_path)(
                sl.0 as *mut c_void,
                path_buf.as_mut_ptr(),
                path_buf.len() as i32,
                ptr::null_mut(),
                0,
            ),
        )?;
        let mut args_buf = vec![0u16; 1024];
        check_hr(
            "GetArguments",
            (v.get_arguments)(
                sl.0 as *mut c_void,
                args_buf.as_mut_ptr(),
                args_buf.len() as i32,
            ),
        )?;
        let p_end = path_buf
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(path_buf.len());
        let a_end = args_buf
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(args_buf.len());
        Ok((
            OsString::from_wide(&path_buf[..p_end])
                .to_string_lossy()
                .into_owned(),
            OsString::from_wide(&args_buf[..a_end])
                .to_string_lossy()
                .into_owned(),
        ))
    }
}

fn start_menu_variants(programs: &Path) -> Vec<PathBuf> {
    let mut paths = Vec::with_capacity(lang::LANGUAGES.len() * 2);
    for info in &lang::LANGUAGES {
        paths.push(programs.join(format!("{}.lnk", start_menu_name(info.lang))));
        paths.push(programs.join(format!(
            "{}.lnk",
            lang::pick_for(info.lang, UNINSTALL_TITLE)
        )));
    }
    paths
}

fn remove_all_shortcuts(targets: &Targets) {
    for p in start_menu_variants(&targets.programs) {
        let _ = fs::remove_file(p);
    }
    let _ = fs::remove_file(targets.desktop_link());
}

fn update_shortcuts(targets: &Targets, exe: &Path, desktop: bool, ui_lang: Lang) -> io::Result<()> {
    let _com = ComGuard::init()?;
    for p in start_menu_variants(&targets.programs) {
        let _ = fs::remove_file(p);
    }
    fs::create_dir_all(&targets.programs)?;

    let desc = lang::pick_for(ui_lang, APP_DESC);
    let app_lnk = targets
        .programs
        .join(format!("{}.lnk", start_menu_name(ui_lang)));
    create_shortcut(&app_lnk, exe, "", &targets.dest, exe, desc)?;

    let uninst_lnk = targets
        .programs
        .join(format!("{}.lnk", lang::pick_for(ui_lang, UNINSTALL_TITLE)));
    let uninst_workdir = targets.dest.parent().unwrap_or(&targets.dest);
    create_shortcut(&uninst_lnk, exe, "--desinstalar", uninst_workdir, exe, desc)?;

    let desk_lnk = targets.desktop_link();
    if desktop {
        fs::create_dir_all(&targets.desktop)?;
        create_shortcut(&desk_lnk, exe, "", &targets.dest, exe, desc)?;
    } else {
        let _ = fs::remove_file(&desk_lnk);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::OpenOptions;
    use std::os::windows::fs::OpenOptionsExt;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_ID: AtomicU64 = AtomicU64::new(1);

    struct TempRoot(PathBuf);
    impl TempRoot {
        fn new(tag: &str) -> Self {
            let pid = std::process::id();
            let n = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!("aqb-setup-test-{tag}-{pid}-{n}"));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).expect("crear raíz temporal");
            Self(dir)
        }

        fn targets(&self) -> Targets {
            Targets::from_test_root(self.0.clone()).expect("targets de prueba")
        }

        fn src_file(&self, name: &str, bytes: &[u8]) -> PathBuf {
            let p = self.0.join(name);
            fs::write(&p, bytes).expect("escribir archivo origen");
            p
        }
    }

    impl Drop for TempRoot {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn install_update_and_desktop_toggle_preserve_conf() {
        let root = TempRoot::new("install-update");
        let t = root.targets();

        // Estado inicial sin instalar: desktop=false, startup=true.
        let s0 = state(&t);
        assert!(!s0.exe_exists && s0.version.is_none() && !s0.desktop && s0.startup);

        // Instalación limpia con escritorio activo.
        let src1 = root.src_file("src1.bin", b"v1-binary");
        let out = install_for(&t, &src1, true, true, Lang::Es, &|_, _| {})
            .expect("instalación inicial debe funcionar");
        assert!(!out.was_running);
        assert_eq!(fs::read(t.exe_path()).unwrap(), b"v1-binary");
        assert!(t.dest.join("instalar.ps1").is_file());
        assert!(t.desktop_link().is_file());

        let s1 = state(&t);
        assert!(s1.exe_exists && s1.version.is_none() && s1.desktop);

        // Guarda ajustes de prueba en conf y actualiza desactivando escritorio.
        fs::create_dir_all(&t.conf).unwrap();
        let cfg_file = t.conf.join("settings.json");
        fs::write(&cfg_file, br#"{"mode":"oscuro"}"#).unwrap();

        let src2 = root.src_file("src2.bin", b"v2-binary");
        install_for(&t, &src2, false, false, Lang::Es, &|_, _| {})
            .expect("actualización debe funcionar");
        assert_eq!(fs::read(t.exe_path()).unwrap(), b"v2-binary");
        assert_eq!(fs::read(&cfg_file).unwrap(), br#"{"mode":"oscuro"}"#);
        assert!(!t.desktop_link().exists());
    }

    #[test]
    fn unicode_shortcuts_ru_zh_hi_round_trip_with_ishelllink() {
        for (tag, lang) in [("ru", Lang::Ru), ("zh", Lang::Zh), ("hi", Lang::Hi)] {
            let root = TempRoot::new(tag);
            let t = root.targets();
            let src = root.src_file("dummy.bin", b"payload");
            install_for(&t, &src, false, false, lang, &|_, _| {})
                .unwrap_or_else(|e| panic!("{tag}: fallo al instalar: {e}"));

            let app_lnk = t.programs.join(format!("{}.lnk", start_menu_name(lang)));
            let uninst_lnk = t
                .programs
                .join(format!("{}.lnk", lang::pick_for(lang, UNINSTALL_TITLE)));
            assert!(app_lnk.is_file(), "{tag}: falta acceso principal");
            assert!(
                uninst_lnk.is_file(),
                "{tag}: falta acceso de desinstalación"
            );

            let (app_target, app_args) = read_shortcut(&app_lnk).expect("leer acceso principal");
            assert_eq!(
                normalize_path(Path::new(&app_target)),
                normalize_path(&t.exe_path()),
                "{tag}: destino principal distinto"
            );
            assert_eq!(
                app_args, "",
                "{tag}: argumentos principales deben estar vacíos"
            );

            let (un_target, un_args) = read_shortcut(&uninst_lnk).expect("leer acceso desinstalar");
            assert_eq!(
                normalize_path(Path::new(&un_target)),
                normalize_path(&t.exe_path()),
                "{tag}: destino desinstalar distinto"
            );
            assert_eq!(un_args, "--desinstalar", "{tag}: falta --desinstalar");
        }
    }

    #[test]
    fn uninstall_with_and_without_wipe_and_retry_when_already_gone() {
        let root = TempRoot::new("uninstall");
        let t = root.targets();
        let src = root.src_file("src.bin", b"app");
        install_for(&t, &src, true, false, Lang::Es, &|_, _| {}).unwrap();
        fs::create_dir_all(&t.conf).unwrap();
        fs::write(t.conf.join("consent.json"), b"{}").unwrap();

        // Sin wipe: borra dest y accesos, conserva conf.
        uninstall_for(&t, false, Lang::Es, &|_, _| {}).unwrap();
        assert!(!t.dest.exists());
        assert!(!t.desktop_link().exists());
        assert!(t.conf.join("consent.json").is_file());

        // Reintento cuando dest y accesos ya no existen, ahora con wipe=true: borra conf sin fallar.
        uninstall_for(&t, true, Lang::Es, &|_, _| {}).unwrap();
        assert!(!t.conf.exists());
        // Segundo reintento con todo ya borrado también debe pasar.
        uninstall_for(&t, true, Lang::Es, &|_, _| {}).unwrap();
    }

    #[test]
    fn uninstall_refuses_junction_without_following() {
        let root = TempRoot::new("junction");
        let t = root.targets();
        let real_target = root.0.join("victim");
        fs::create_dir_all(&real_target).unwrap();
        let marker = real_target.join("keep.txt");
        fs::write(&marker, b"no-borrar").unwrap();

        // Crea un punto de unión NTFS en `dest` apuntando a `victim` (no requiere admin).
        let out = Command::new("cmd.exe")
            .args(["/d", "/c", "mklink", "/J"])
            .arg(&t.dest)
            .arg(&real_target)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .expect("crear punto de unión");
        assert!(out.status.success(), "mklink /J debe funcionar");

        let res = uninstall_for(&t, false, Lang::Es, &|_, _| {});
        assert!(res.is_err(), "debe negarse ante un punto de unión");
        assert!(
            marker.is_file(),
            "no debe seguir ni borrar el destino del enlace"
        );

        // Limpia solo el punto de unión antes de soltar TempRoot.
        let _ = fs::remove_dir(&t.dest);
    }

    #[test]
    fn copy_error_when_locked_leaves_previous_exe_and_no_tmp() {
        let root = TempRoot::new("locked");
        let t = root.targets();
        let src1 = root.src_file("v1.bin", b"anterior");
        install_for(&t, &src1, false, false, Lang::Es, &|_, _| {}).unwrap();

        // Bloquea el exe destino sin permitir compartir escritura ni borrado.
        let _lock = OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(t.exe_path())
            .expect("abrir exe con bloqueo exclusivo");

        let src2 = root.src_file("v2.bin", b"nuevo");
        let err = install_for(&t, &src2, false, false, Lang::Es, &|_, _| {})
            .expect_err("debe fallar con destino bloqueado");
        assert!(
            err.contains(lang::pick_for(Lang::Es, COPY_ERROR)),
            "mensaje de error inesperado: {err}"
        );
        assert!(
            !t.dest.join("AIQuotaBar.exe.nuevo").exists(),
            "no debe quedar archivo .nuevo tras error"
        );
        drop(_lock);
        assert_eq!(fs::read(t.exe_path()).unwrap(), b"anterior");
    }

    #[test]
    fn test_root_env_and_temp_cleanup_validation() {
        let root = TempRoot::new("env");
        let t = Targets::from_test_root(root.0.clone()).unwrap();
        assert!(!t.system);
        assert_eq!(t.dest, root.0.join("dest"));
        assert_eq!(t.conf, root.0.join("conf"));
        assert_eq!(t.programs, root.0.join("programs"));
        assert_eq!(t.desktop, root.0.join("desktop"));

        // Comprueba resolución vía AQB_SETUP_ROOT en debug sin afectar a otras pruebas.
        if cfg!(debug_assertions) {
            std::env::set_var("AQB_SETUP_ROOT", &root.0);
            let resolved = Targets::resolve().expect("AQB_SETUP_ROOT debe resolver");
            std::env::remove_var("AQB_SETUP_ROOT");
            assert_eq!(resolved, t);
        }

        // El ejecutable actual debe incrustar VERSIONINFO con la versión del paquete.
        let cur_exe = std::env::current_exe().expect("current_exe");
        assert_eq!(
            read_file_version(&cur_exe),
            Some(env!("CARGO_PKG_VERSION").to_string())
        );

        // Validación estricta de la carpeta temporal para auto-borrado.
        let temp = Path::new(r"C:\Users\Ana\AppData\Local\Temp");
        assert_eq!(
            temp_cleanup_folder(
                Path::new(
                    r"C:\Users\Ana\AppData\Local\Temp\AIQuotaBar-desinstalar-4321\AIQuotaBar.exe"
                ),
                temp
            ),
            Some("AIQuotaBar-desinstalar-4321".to_string())
        );
        assert_eq!(
            temp_cleanup_folder(
                Path::new(
                    r"C:\Users\Ana\AppData\Local\Temp\sub\AIQuotaBar-desinstalar-4321\AIQuotaBar.exe"
                ),
                temp
            ),
            None
        );
        assert_eq!(
            temp_cleanup_folder(
                Path::new(
                    r"C:\Users\Ana\AppData\Local\Temp\AIQuotaBar-desinstalar-abc\AIQuotaBar.exe"
                ),
                temp
            ),
            None
        );
        assert_eq!(
            temp_cleanup_folder(
                Path::new(r"C:\Users\Ana\AppData\Local\AIQuotaBar\AIQuotaBar.exe"),
                temp
            ),
            None
        );
    }

    #[test]
    fn close_installed_exe_matches_only_exact_path_ignoring_case() {
        use std::process::{Child, Stdio};

        struct ChildGuard(Child);
        impl Drop for ChildGuard {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }

        let ping = system32_dir()
            .expect("SystemRoot debe existir")
            .join("ping.exe");
        let ping_bytes = fs::read(&ping).expect("leer ping.exe");

        let root = TempRoot::new("close-proc");
        let dir1 = root.0.join("dest");
        let dir2 = root.0.join("dest2");
        fs::create_dir_all(&dir1).unwrap();
        fs::create_dir_all(&dir2).unwrap();

        let exe1 = dir1.join("AIQuotaBar.exe");
        let exe2 = dir2.join("AIQuotaBar.exe");
        fs::write(&exe1, &ping_bytes).unwrap();
        fs::write(&exe2, &ping_bytes).unwrap();

        let mut c1 = ChildGuard(
            Command::new(&exe1)
                .args(["-n", "30", "127.0.0.1"])
                .creation_flags(CREATE_NO_WINDOW)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .expect("lanzar proceso en dest"),
        );
        let mut c2 = ChildGuard(
            Command::new(&exe2)
                .args(["-n", "30", "127.0.0.1"])
                .creation_flags(CREATE_NO_WINDOW)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .expect("lanzar proceso en dest2"),
        );

        assert!(c1.0.try_wait().unwrap().is_none(), "c1 debe estar activo");
        assert!(c2.0.try_wait().unwrap().is_none(), "c2 debe estar activo");

        // Invierte mayúsculas y minúsculas en la ruta destino para probar comparación insensible.
        let mixed: String = exe1
            .to_string_lossy()
            .chars()
            .enumerate()
            .map(|(i, ch)| {
                if i % 2 == 0 {
                    ch.to_ascii_uppercase()
                } else {
                    ch.to_ascii_lowercase()
                }
            })
            .collect();
        assert!(close_installed_exe(Path::new(&mixed)));

        assert!(
            c1.0.try_wait().unwrap().is_some(),
            "el proceso en dest debió cerrarse"
        );
        assert!(
            c2.0.try_wait().unwrap().is_none(),
            "el proceso en dest2 no debe cerrarse"
        );
    }
}
