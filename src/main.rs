#![windows_subsystem = "windows"]

// Punto de entrada de AI Quota Bar: instancia única, permisos, hilo de datos, bucle de mensajes y --bench.
mod ai_notice;
mod anim;
#[allow(dead_code)]
mod app;
#[allow(dead_code)]
mod claude;
#[allow(dead_code)]
mod config;
mod consent_ui;
mod dialog;
#[allow(dead_code)]
mod gemini;
#[allow(dead_code)]
mod gfx;
mod hotkeys;
mod lang;
mod menu;
#[allow(dead_code)]
mod model;
mod notices;
mod place;
#[allow(dead_code)]
mod plan;
#[allow(dead_code)]
mod settings_ui;
mod setup;
mod setup_ui;
mod strip;
mod tray;
#[allow(dead_code)]
mod usage;
#[allow(dead_code)]
mod util;
mod version;
mod widget;

use std::cell::RefCell;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, FILETIME, HANDLE, HWND, LPARAM, WAIT_OBJECT_0,
};
use windows_sys::Win32::System::ProcessStatus::{
    K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetProcessTimes, SetEvent, INFINITE,
};

// CreateEventW/CreateMutexW están detrás de Win32_Security en windows-sys; solo pasamos null en lpAttributes.
#[link(name = "kernel32")]
extern "system" {
    fn CreateEventW(
        attrs: *const core::ffi::c_void,
        manual_reset: i32,
        initial_state: i32,
        name: *const u16,
    ) -> HANDLE;
    fn CreateMutexW(
        attrs: *const core::ffi::c_void,
        initial_owner: i32,
        name: *const u16,
    ) -> HANDLE;
}
use windows_sys::Win32::UI::Controls::{
    InitCommonControlsEx, ICC_STANDARD_CLASSES, ICC_WIN95_CLASSES, INITCOMMONCONTROLSEX,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, DispatchMessageW, MsgWaitForMultipleObjects, PeekMessageW,
    PostMessageW, TranslateMessage, ASFW_ANY, MSG, PM_REMOVE, QS_ALLINPUT, WM_CLOSE, WM_QUIT,
};

use claude::Claude;
use config::{Consent, Paths, Settings, Startup};
use gemini::Gemini;
use gfx::Color;
use model::{Level, LocalRow, Provider, Row, Show, Strip, StripCell, View};
use plan::{NeedsSession, Plan, RenewDecision, RenewResult};
use util::wide_str;

const LOGIN_POLL: Duration = Duration::from_secs(5);
const LOGIN_TIMEOUT: Duration = Duration::from_secs(5 * 60);

#[derive(Debug)]
enum WorkerCmd {
    Initial(Consent, Show, bool),
    Refresh {
        consent: Consent,
        show: Show,
        fresh: bool,
    },
    Reactivate {
        consent: Consent,
        show: Show,
    },
    Shutdown,
}

struct PendingLogin {
    child: Child,
    cred_dir: PathBuf,
    initial_mtime: Option<SystemTime>,
    deadline: Instant,
    next_check: Instant,
    consent: Consent,
    show: Show,
}

// Bits de política de Claude sincronizados desde el hilo de interfaz: 0=usage, 1=account, 2=plan, 3=show_claude.
const POL_USAGE: u8 = 1 << 0;
const POL_ACCOUNT: u8 = 1 << 1;
const POL_PLAN: u8 = 1 << 2;
const POL_CLAUDE: u8 = 1 << 3;

// REVOKED lo pone solo app::revoke (no se guardan ajustes); STOPPED, el cierre normal del hilo de trabajo.
static REVOKED: AtomicBool = AtomicBool::new(false);
static STOPPED: AtomicBool = AtomicBool::new(false);
static REACTIVATING: AtomicBool = AtomicBool::new(false);
static POLICY_BITS: AtomicU8 = AtomicU8::new(0);
static POLICY_GEN: AtomicU64 = AtomicU64::new(0);

struct BenchCtx {
    started: Instant,
    file: PathBuf,
    demo: bool,
    vencida: bool,
    initial_build_ms: f64,
    view: View,
}

thread_local! {
    static WORKER_TX: RefCell<Option<Sender<WorkerCmd>>> = const { RefCell::new(None) };
    static BENCH_CTX: RefCell<Option<BenchCtx>> = const { RefCell::new(None) };
}

/// IA visibles según los ajustes actuales (el hilo de trabajo no lee la configuración).
pub(crate) fn show_now() -> Show {
    let s = app::settings();
    Show {
        claude: s.show_claude,
        gemini: s.show_gemini,
    }
}

/// Sincroniza permisos y visibilidad de Claude desde la UI; incrementa la generación si cambian.
pub(crate) fn sync_policy() {
    version::set_enabled(app::settings().check_updates);
    let c = app::consent();
    let s = show_now();
    let next = (if c.usage { POL_USAGE } else { 0 })
        | (if c.account { POL_ACCOUNT } else { 0 })
        | (if c.plan { POL_PLAN } else { 0 })
        | (if s.claude { POL_CLAUDE } else { 0 });
    let prev = POLICY_BITS.swap(next, Ordering::AcqRel);
    if next != prev {
        POLICY_GEN.fetch_add(1, Ordering::AcqRel);
    }
}

fn plan_permitted() -> bool {
    let bits = POLICY_BITS.load(Ordering::Acquire);
    (bits & (POL_USAGE | POL_PLAN)) == (POL_USAGE | POL_PLAN)
}

fn account_permitted() -> bool {
    (POLICY_BITS.load(Ordering::Acquire) & POL_ACCOUNT) != 0
}

/// Pide al hilo de trabajo que reconstruya la vista (sin bloquear la interfaz).
pub(crate) fn request_refresh(fresh: bool) {
    sync_policy();
    if REVOKED.load(Ordering::Relaxed) || app::is_bench() {
        return;
    }
    let consent = app::consent();
    if !consent.usage {
        return;
    }
    let show = show_now();
    WORKER_TX.with(|tx| {
        if let Some(ref s) = *tx.borrow() {
            let _ = s.send(WorkerCmd::Refresh {
                consent,
                show,
                fresh,
            });
        }
    });
}

/// Tras cambiar qué IA se ve: primero la vista de cachés (inmediata) y luego la consulta completa.
pub(crate) fn request_reload() {
    sync_policy();
    if REVOKED.load(Ordering::Relaxed) || app::is_bench() {
        return;
    }
    widget::refilter_view();
    let consent = app::consent();
    if !consent.usage {
        return;
    }
    let show = show_now();
    WORKER_TX.with(|tx| {
        if let Some(ref s) = *tx.borrow() {
            let _ = s.send(WorkerCmd::Initial(consent, show, false));
        }
    });
}

/// Pide al hilo de trabajo reactivar la sesión de Claude (solo tras clic del usuario).
pub(crate) fn request_reactivate() {
    sync_policy();
    if REVOKED.load(Ordering::Relaxed) || app::is_bench() {
        return;
    }
    let consent = app::consent();
    if !consent.usage || !consent.plan {
        return;
    }
    let show = show_now();
    if !show.claude {
        return;
    }
    if REACTIVATING.swap(true, Ordering::AcqRel) {
        return;
    }
    let sent = WORKER_TX.with(|tx| {
        tx.borrow()
            .as_ref()
            .is_some_and(|s| s.send(WorkerCmd::Reactivate { consent, show }).is_ok())
    });
    if !sent {
        REACTIVATING.store(false, Ordering::Release);
    }
}

/// Detiene el hilo de trabajo para que no lea ni escriba cachés tras revocar o al cerrar.
pub(crate) fn stop_worker() {
    STOPPED.store(true, Ordering::Relaxed);
    POLICY_BITS.store(0, Ordering::Release);
    POLICY_GEN.fetch_add(1, Ordering::AcqRel);
    let tx = WORKER_TX.with(|t| t.borrow_mut().take());
    if let Some(s) = tx {
        let _ = s.send(WorkerCmd::Shutdown);
    }
}

pub(crate) fn mark_revoked() {
    REVOKED.store(true, Ordering::Relaxed);
    POLICY_BITS.store(0, Ordering::Release);
    POLICY_GEN.fetch_add(1, Ordering::AcqRel);
}

pub(crate) fn is_revoked() -> bool {
    REVOKED.load(Ordering::Relaxed)
}

/// Verdadero mientras el hilo de trabajo no debe leer ni escribir cachés.
fn worker_off() -> bool {
    REVOKED.load(Ordering::Relaxed) || STOPPED.load(Ordering::Relaxed)
}

struct OwnedHandle(HANDLE);
impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                CloseHandle(self.0);
            }
            self.0 = ptr::null_mut();
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(|s| s.as_str()) == Some("--hook") {
        ai_notice::run_hook(args.get(2).map(|s| s.as_str()));
        return;
    }
    // Cursor puede lanzar hooks de ~/.claude/settings.json ignorando args: nunca abrir el widget.
    if args.len() <= 1
        && ai_notice::should_exit_as_rogue_hook(
            false,
            std::env::var_os("CURSOR_VERSION").is_some_and(|v| !v.is_empty()),
            std::env::var_os("CLAUDE_PROJECT_DIR").is_some_and(|v| !v.is_empty()),
            ai_notice::stdin_is_pipe(),
        )
    {
        return;
    }
    lang::apply("auto");
    util::init_app_dark_mode();
    let started = Instant::now();

    if let Some(pos) = args.iter().position(|a| a == "--gfx-test") {
        let out_dir = match args.get(pos + 1) {
            Some(d) => PathBuf::from(d),
            None => std::process::exit(1),
        };
        if gfx::run_gfx_test(&out_dir).is_err() {
            std::process::exit(1);
        }
        return;
    }

    if let Some(pos) = args.iter().position(|a| a == "--inicio") {
        let val = args.get(pos + 1).map(|s| s.as_str());
        match val {
            Some("si") => {
                if Startup::set_enabled(true).is_err() {
                    std::process::exit(1);
                }
            }
            Some("no") => {
                if Startup::set_enabled(false).is_err() {
                    std::process::exit(1);
                }
            }
            _ => std::process::exit(1),
        }
        return;
    }

    let is_install = args.iter().any(|a| a == "--instalar");
    let is_uninstall = args.iter().any(|a| a == "--desinstalar");
    if is_install || is_uninstall {
        let temporal = args.iter().any(|a| a == "--temporal");
        let code = {
            let Ok(_gdip) = gfx::Token::start() else {
                std::process::exit(1);
            };
            let mut early_code = None;
            if is_uninstall && !temporal {
                loop {
                    match setup::relaunch_from_temp_if_inside_dest() {
                        Ok(Some(c)) => {
                            early_code = Some(c);
                            break;
                        }
                        Ok(None) => break,
                        Err(detail) => {
                            if !setup_ui::ask_retry(true, &detail) {
                                early_code = Some(1);
                                break;
                            }
                        }
                    }
                }
            }
            match early_code {
                Some(c) => c,
                None => setup_ui::run(is_uninstall),
            }
        };
        if is_uninstall && temporal {
            setup::schedule_temp_cleanup();
        }
        std::process::exit(code);
    }

    if let Some(pos) = args.iter().position(|a| a == "--dump") {
        let out_file = match args.get(pos + 1) {
            Some(f) => PathBuf::from(f),
            None => std::process::exit(1),
        };
        let paths = Paths::resolve();
        let consent = Consent::load(&paths);
        if !consent.usage {
            std::process::exit(1);
        }
        let mut claude = Claude::new(&paths);
        let mut gemini = Gemini::new(&paths);
        if model::dump(&mut claude, &mut gemini, &consent, &out_file).is_err() {
            std::process::exit(1);
        }
        return;
    }

    let bench_file = args
        .iter()
        .position(|a| a == "--bench")
        .and_then(|pos| args.get(pos + 1))
        .map(PathBuf::from);
    let demo = args.iter().any(|a| a == "--demo");
    let vencida = args.iter().any(|a| a == "--vencida");
    let at_startup = args.iter().any(|a| a == "--startup");
    let is_bench = bench_file.is_some();

    // Instancia única con mutex y evento auto-reset (sufijo Bench en modo medición).
    let suffix = if is_bench { "Bench" } else { "" };
    let wake_name = wide_str(OsStr::new(&format!(r"Local\AIQuotaBarShow{}", suffix)));
    let mutex_name = wide_str(OsStr::new(&format!(r"Local\AIQuotaBar{}", suffix)));
    let wake = OwnedHandle(unsafe { CreateEventW(ptr::null(), 0, 0, wake_name.as_ptr()) });
    let _mutex = OwnedHandle(unsafe { CreateMutexW(ptr::null(), 1, mutex_name.as_ptr()) });
    let already = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    if already {
        // Cede el foco y despierta a la instancia en ejecución para que pase al frente.
        unsafe {
            AllowSetForegroundWindow(ASFW_ANY);
            if !wake.0.is_null() {
                SetEvent(wake.0);
            }
        }
        return;
    }

    let paths = Paths::resolve();
    // Si ya existe settings.json (p. ej. tras revocar permisos), aplica su idioma antes de mostrar diálogos.
    let pre_settings = Settings::load(&paths.file("settings.json"));
    lang::apply(&pre_settings.language);
    // GDI+ debe estar activo antes de los avisos propios y mantenerse vivo hasta el final de main.
    let Ok(_gdip) = gfx::Token::start() else {
        return;
    };
    let consent = if is_bench && demo {
        Consent::default()
    } else {
        let mut c = Consent::load(&paths);
        if !c.usage {
            if !is_bench {
                Consent::revoke(&paths);
            }
            let pal = settings_ui::Palette::from_settings(&pre_settings);
            let Some(new) = consent_ui::run(&paths, gemini::find_agy().is_some(), pal) else {
                return;
            };
            c = new;
            if !is_bench {
                let _ = c.save(&paths);
            }
        }
        c
    };

    let mut settings = if is_bench {
        // Copia en memoria: --bench nunca modifica los ajustes del usuario ni importa a disco.
        let mut s = Settings::load(&paths.file("settings.json"));
        s.hidden = false;
        s.taskbar = false;
        s.minimized = false;
        s.style = "moderno".to_string();
        s
    } else {
        let mut s = Settings::load_or_import(&paths);
        if !at_startup && s.hidden {
            s.hidden = false;
        }
        s
    };
    if is_bench && demo {
        settings.set_theme("Turquesa");
    }

    lang::apply(&settings.language);
    app::init(settings, consent.clone(), is_bench);
    sync_policy();
    if !is_bench && consent.usage {
        if let Ok(exe) = std::env::current_exe() {
            ai_notice::refresh_paths(&paths, &exe);
        }
    }

    let icc = INITCOMMONCONTROLSEX {
        dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
        dwICC: ICC_WIN95_CLASSES | ICC_STANDARD_CLASSES,
    };
    unsafe {
        InitCommonControlsEx(&icc);
    }

    if let Some(file) = bench_file {
        let t_build = Instant::now();
        let view = if demo {
            demo_view(vencida)
        } else if consent.usage {
            let mut c = Claude::new(&paths);
            let mut p = Plan::new(&paths);
            let mut g = Gemini::new(&paths);
            model::build_cached(&paths, &mut c, &mut p, &mut g, &consent, show_now())
        } else {
            demo_view(false)
        };
        let initial_build_ms = t_build.elapsed().as_secs_f64() * 1000.0;

        BENCH_CTX.with(|b| {
            *b.borrow_mut() = Some(BenchCtx {
                started,
                file,
                demo,
                vencida,
                initial_build_ms,
                view: view.clone(),
            });
        });

        let hwnd = widget::create(Some(view), Some(run_bench));
        if !hwnd.is_null() {
            run_message_loop(wake.0);
        }
        widget::shutdown();
        return;
    }

    let hwnd = widget::create(None, None);
    if hwnd.is_null() {
        return;
    }

    // Hilo único dueño de Claude, Plan y Gemini: la interfaz nunca se bloquea en disco, red ni `agy`.
    start_worker(hwnd as isize, consent, show_now());
    run_message_loop(wake.0);

    stop_worker();
    widget::shutdown();
}

/// Fusiona dos comandos en cola sin perder `Shutdown`, `Reactivate` ni un refresco manual.
fn merge_cmd(prev: WorkerCmd, next: WorkerCmd) -> WorkerCmd {
    if matches!(prev, WorkerCmd::Shutdown) || matches!(next, WorkerCmd::Shutdown) {
        return WorkerCmd::Shutdown;
    }
    let prev_fresh = matches!(
        prev,
        WorkerCmd::Refresh { fresh: true, .. } | WorkerCmd::Initial(_, _, true)
    );
    match (prev, next) {
        (WorkerCmd::Reactivate { .. }, WorkerCmd::Refresh { consent, show, .. })
        | (WorkerCmd::Reactivate { .. }, WorkerCmd::Initial(consent, show, _))
        | (_, WorkerCmd::Reactivate { consent, show }) => WorkerCmd::Reactivate { consent, show },
        (_, WorkerCmd::Initial(consent, show, fresh)) => {
            WorkerCmd::Initial(consent, show, fresh || prev_fresh)
        }
        (_, WorkerCmd::Refresh { consent, show, fresh }) => WorkerCmd::Refresh {
            consent,
            show,
            fresh: fresh || prev_fresh,
        },
        (_, WorkerCmd::Shutdown) => WorkerCmd::Shutdown,
    }
}

fn set_reactivating_note(view: &mut View) {
    if let Some(p) = view.providers.iter_mut().find(|p| p.name == "Claude") {
        p.note = Some(lang::t("Reactivando la sesión…", "Reconnecting session…").to_string());
        p.warn = false;
        p.action = None;
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_reactivate(
    hwnd_raw: isize,
    paths: &Paths,
    claude: &mut Claude,
    plan: &mut Plan,
    gemini: &mut Gemini,
    consent: Consent,
    show: Show,
    pending_login: &mut Option<PendingLogin>,
) {
    // Nunca abre una segunda consola de inicio de sesión si ya hay una vigilancia activa.
    if pending_login.is_some() {
        return;
    }
    let start_gen = POLICY_GEN.load(Ordering::Acquire);
    let cancelled = || {
        worker_off()
            || !plan_permitted()
            || (POLICY_BITS.load(Ordering::Acquire) & POL_CLAUDE) == 0
            || POLICY_GEN.load(Ordering::Acquire) != start_gen
    };

    if !consent.usage || !consent.plan || !show.claude || cancelled() {
        REACTIVATING.store(false, Ordering::Release);
        if !worker_off() && consent.usage && (!consent.plan || !show.claude) {
            let view = model::build(paths, claude, plan, gemini, &consent, show, false);
            post_view(hwnd_raw, view);
        }
        return;
    }
    plan.load_cached(consent.account);
    if plan.needs_session().is_none() {
        REACTIVATING.store(false, Ordering::Release);
        return;
    }

    let mut progress = model::build_cached(paths, claude, plan, gemini, &consent, show);
    set_reactivating_note(&mut progress);
    post_view(hwnd_raw, progress);

    // Antes de lanzar Claude Code, consulta una vez por si la sesión ya volvió a ser válida.
    plan.fetch_now_if(consent.account, cancelled);
    if cancelled() {
        REACTIVATING.store(false, Ordering::Release);
        return;
    }
    let Some(need) = plan.needs_session() else {
        REACTIVATING.store(false, Ordering::Release);
        let view = model::build_cached(paths, claude, plan, gemini, &consent, show);
        post_view(hwnd_raw, view);
        return;
    };

    let Some(exe) = plan::find_claude() else {
        if !cancelled() {
            plan.set_renew_error(plan::CLAUDE_NOT_INSTALLED_ERR, None);
            let view = model::build_cached(paths, claude, plan, gemini, &consent, show);
            post_view(hwnd_raw, view);
        }
        REACTIVATING.store(false, Ordering::Release);
        return;
    };

    if need == NeedsSession::Renew {
        let mut renew_res = plan::run_renew(&exe, cancelled);
        if renew_res == RenewResult::Failed && !cancelled() && !plan::api_reachable() {
            renew_res = RenewResult::Timeout;
        }
        if cancelled() {
            REACTIVATING.store(false, Ordering::Release);
            return;
        }
        if renew_res != RenewResult::NotFound {
            plan.fetch_now_if(consent.account, cancelled);
        }
        match plan::decide_after_renew(
            renew_res,
            plan.needs_session(),
            plan.last_err_kind(),
            cancelled(),
        ) {
            RenewDecision::Nothing => {
                REACTIVATING.store(false, Ordering::Release);
                return;
            }
            RenewDecision::Done => {
                REACTIVATING.store(false, Ordering::Release);
                let view = model::build_cached(paths, claude, plan, gemini, &consent, show);
                post_view(hwnd_raw, view);
                return;
            }
            RenewDecision::ShowError { msg, action } => {
                plan.set_renew_error(msg, action);
                REACTIVATING.store(false, Ordering::Release);
                let view = model::build_cached(paths, claude, plan, gemini, &consent, show);
                post_view(hwnd_raw, view);
                return;
            }
            RenewDecision::OpenLogin => {}
        }
    }

    if cancelled() || pending_login.is_some() {
        if pending_login.is_none() {
            REACTIVATING.store(false, Ordering::Release);
        }
        return;
    }

    let initial_mtime = plan::credentials_mtime(&paths.claude_dir);
    match plan::spawn_login(&exe) {
        Ok(child) => {
            let now_i = Instant::now();
            *pending_login = Some(PendingLogin {
                child,
                cred_dir: paths.claude_dir.clone(),
                initial_mtime,
                deadline: now_i + LOGIN_TIMEOUT,
                next_check: now_i + LOGIN_POLL,
                consent,
                show,
            });
        }
        Err(io::ErrorKind::NotFound) => {
            if !cancelled() {
                plan.set_renew_error(plan::CLAUDE_NOT_INSTALLED_ERR, None);
                let view = model::build_cached(paths, claude, plan, gemini, &consent, show);
                post_view(hwnd_raw, view);
            }
            REACTIVATING.store(false, Ordering::Release);
        }
        Err(_) => {
            REACTIVATING.store(false, Ordering::Release);
            if !cancelled() {
                let view = model::build_cached(paths, claude, plan, gemini, &consent, show);
                post_view(hwnd_raw, view);
            }
        }
    }
}

fn start_worker(hwnd_raw: isize, initial_consent: Consent, initial_show: Show) {
    let (tx, rx) = mpsc::channel::<WorkerCmd>();
    let _ = tx.send(WorkerCmd::Initial(initial_consent, initial_show, false));
    WORKER_TX.with(|slot| *slot.borrow_mut() = Some(tx));

    let _ = thread::Builder::new()
        .name("data-worker".to_string())
        .spawn(move || {
            let paths = Paths::resolve();
            let mut claude = Claude::new(&paths);
            let mut plan = Plan::new(&paths);
            let mut gemini = Gemini::new(&paths);
            let mut pending_login: Option<PendingLogin> = None;
            version::clean_leftovers();

            loop {
                let first = match pending_login.as_ref() {
                    None => match rx.recv() {
                        Ok(c) => Some(c),
                        Err(_) => break,
                    },
                    Some(pl) => {
                        let wait = pl.next_check.saturating_duration_since(Instant::now());
                        match rx.recv_timeout(wait) {
                            Ok(c) => Some(c),
                            Err(mpsc::RecvTimeoutError::Timeout) => None,
                            Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        }
                    }
                };
                if worker_off() {
                    break;
                }

                if let Some(mut cmd) = first {
                    // Fusiona peticiones acumuladas mientras se esperaba red o `agy`.
                    while let Ok(next) = rx.try_recv() {
                        cmd = merge_cmd(cmd, next);
                    }
                    if worker_off() || matches!(cmd, WorkerCmd::Shutdown) {
                        break;
                    }
                    match cmd {
                        WorkerCmd::Shutdown => break,
                        WorkerCmd::Initial(consent, show, fresh) => {
                            if !consent.usage {
                                pending_login = None;
                                REACTIVATING.store(false, Ordering::Release);
                                continue;
                            }
                            if !consent.plan {
                                pending_login = None;
                                REACTIVATING.store(false, Ordering::Release);
                            }
                            let mut cached = model::build_cached(
                                &paths, &mut claude, &mut plan, &mut gemini, &consent, show,
                            );
                            if pending_login.is_some() && !plan.has_valid_session() {
                                set_reactivating_note(&mut cached);
                            }
                            post_view(hwnd_raw, cached);
                            if worker_off() {
                                break;
                            }
                            let mut full = model::build(
                                &paths, &mut claude, &mut plan, &mut gemini, &consent, show, fresh,
                            );
                            if let Some(ref mut pl) = pending_login {
                                pl.consent = consent.clone();
                                pl.show = show;
                                if plan.has_valid_session() {
                                    pending_login = None;
                                    REACTIVATING.store(false, Ordering::Release);
                                } else {
                                    set_reactivating_note(&mut full);
                                }
                            }
                            post_view(hwnd_raw, full);
                            if worker_off() {
                                break;
                            }
                            if version::check_auto() {
                                unsafe {
                                    PostMessageW(hwnd_raw as HWND, widget::WM_APP_VERSION, 0, 0);
                                }
                            }
                        }
                        WorkerCmd::Refresh {
                            consent,
                            show,
                            fresh,
                        } => {
                            if !consent.usage {
                                pending_login = None;
                                REACTIVATING.store(false, Ordering::Release);
                                continue;
                            }
                            // Un refresco manual u otro permiso no corta la vigilancia: solo quitar `plan`.
                            if !consent.plan {
                                pending_login = None;
                                REACTIVATING.store(false, Ordering::Release);
                            }
                            if fresh && show.claude {
                                if let Some(ref pl) = pending_login {
                                    let m = plan::credentials_mtime(&pl.cred_dir);
                                    if m.is_some() && m != pl.initial_mtime {
                                        plan.fetch_now_if(account_permitted(), || {
                                            worker_off() || !plan_permitted()
                                        });
                                    }
                                }
                            }
                            let mut view = model::build(
                                &paths, &mut claude, &mut plan, &mut gemini, &consent, show, fresh,
                            );
                            if let Some(ref mut pl) = pending_login {
                                pl.consent = consent.clone();
                                pl.show = show;
                                let child_ended = !matches!(pl.child.try_wait(), Ok(None));
                                if plan.has_valid_session() {
                                    pending_login = None;
                                    REACTIVATING.store(false, Ordering::Release);
                                } else if child_ended {
                                    let pl = pending_login.take().unwrap();
                                    if pl.consent.usage
                                        && pl.consent.plan
                                        && pl.show.claude
                                        && plan_permitted()
                                    {
                                        plan.fetch_now_if(account_permitted(), || {
                                            worker_off() || !plan_permitted()
                                        });
                                        if worker_off() {
                                            break;
                                        }
                                        view = model::build_cached(
                                            &paths,
                                            &mut claude,
                                            &mut plan,
                                            &mut gemini,
                                            &pl.consent,
                                            pl.show,
                                        );
                                    }
                                    REACTIVATING.store(false, Ordering::Release);
                                } else {
                                    set_reactivating_note(&mut view);
                                }
                            }
                            post_view(hwnd_raw, view);
                            if worker_off() {
                                break;
                            }
                            if version::check_auto() {
                                unsafe {
                                    PostMessageW(hwnd_raw as HWND, widget::WM_APP_VERSION, 0, 0);
                                }
                            }
                        }
                        WorkerCmd::Reactivate { consent, show } => {
                            handle_reactivate(
                                hwnd_raw,
                                &paths,
                                &mut claude,
                                &mut plan,
                                &mut gemini,
                                consent,
                                show,
                                &mut pending_login,
                            );
                            if worker_off() {
                                break;
                            }
                        }
                    }
                    continue;
                }

                // Espera de login sin bloquear refrescos: revisa proceso y mtime cada 5 s hasta 5 min.
                if !plan_permitted() {
                    pending_login = None;
                    REACTIVATING.store(false, Ordering::Release);
                    continue;
                }
                if let Some(pl) = pending_login.as_mut() {
                    let now_i = Instant::now();
                    let child_ended = !matches!(pl.child.try_wait(), Ok(None));
                    let cur_mtime = plan::credentials_mtime(&pl.cred_dir);
                    let mtime_changed = cur_mtime.is_some() && cur_mtime != pl.initial_mtime;
                    let timed_out = now_i >= pl.deadline;

                    if mtime_changed || child_ended {
                        if pl.consent.usage && pl.consent.plan && pl.show.claude && plan_permitted()
                        {
                            plan.fetch_now_if(account_permitted(), || {
                                worker_off() || !plan_permitted()
                            });
                            if worker_off() {
                                break;
                            }
                            if !plan_permitted() {
                                pending_login = None;
                                REACTIVATING.store(false, Ordering::Release);
                                continue;
                            }
                        }
                        if plan.has_valid_session() || child_ended || timed_out {
                            let pl = pending_login.take().unwrap();
                            REACTIVATING.store(false, Ordering::Release);
                            if pl.consent.usage {
                                let view = model::build_cached(
                                    &paths,
                                    &mut claude,
                                    &mut plan,
                                    &mut gemini,
                                    &pl.consent,
                                    pl.show,
                                );
                                post_view(hwnd_raw, view);
                            }
                        } else {
                            pl.initial_mtime = cur_mtime;
                            pl.next_check = now_i + LOGIN_POLL;
                        }
                    } else if timed_out {
                        let pl = pending_login.take().unwrap();
                        REACTIVATING.store(false, Ordering::Release);
                        if pl.consent.usage {
                            let view = model::build_cached(
                                &paths,
                                &mut claude,
                                &mut plan,
                                &mut gemini,
                                &pl.consent,
                                pl.show,
                            );
                            post_view(hwnd_raw, view);
                        }
                    } else {
                        pl.next_check = now_i + LOGIN_POLL;
                    }
                }
            }
            REACTIVATING.store(false, Ordering::Release);
        });
}

fn post_view(hwnd_raw: isize, view: View) {
    let ptr = Box::into_raw(Box::new(view));
    let ok = unsafe { PostMessageW(hwnd_raw as HWND, widget::WM_APP_VIEW, 0, ptr as LPARAM) };
    if ok == 0 {
        unsafe {
            drop(Box::from_raw(ptr));
        }
    }
}

fn run_message_loop(wake_handle: HANDLE) {
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    loop {
        while unsafe { PeekMessageW(&mut msg, ptr::null_mut(), 0, 0, PM_REMOVE) } != 0 {
            if msg.message == WM_QUIT {
                return;
            }
            unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        if wake_handle.is_null() {
            unsafe {
                MsgWaitForMultipleObjects(0, ptr::null(), 0, INFINITE, QS_ALLINPUT);
            }
        } else {
            let res = unsafe {
                MsgWaitForMultipleObjects(1, &wake_handle, 0, INFINITE, QS_ALLINPUT)
            };
            if res == WAIT_OBJECT_0 {
                widget::show_front();
            }
        }
    }
}

// --- Modo medición (--bench <archivo> [--demo]) ---

fn run_bench() {
    let Some(ctx) = BENCH_CTX.with(|b| b.borrow_mut().take()) else {
        return;
    };
    let first_paint_ms = ctx.started.elapsed().as_secs_f64() * 1000.0;

    let paths = Paths::resolve();
    let consent = app::consent();
    let mut claude = Claude::new(&paths);
    let mut plan = Plan::new(&paths);
    let mut gemini = Gemini::new(&paths);

    // 5 refrescos completos
    let mut refresh_times = Vec::with_capacity(5);
    let mut last_view = ctx.view;
    for _ in 0..5 {
        let sw = Instant::now();
        last_view = if ctx.demo || !consent.usage {
            demo_view(ctx.demo && ctx.vencida)
        } else {
            model::build(&paths, &mut claude, &mut plan, &mut gemini, &consent, show_now(), false)
        };
        widget::set_view(last_view.clone());
        widget::force_paint();
        refresh_times.push(sw.elapsed().as_secs_f64() * 1000.0);
    }

    // Captura del estilo moderno antes de tocar colores
    let _ = widget::render_snapshot().save_png(&bench_sibling(&ctx.file, "-moderno.png"));

    // Medición de un cambio de color (restaurando después el tema original)
    let orig = app::settings();
    let sw_col = Instant::now();
    app::change(|s| s.set_color("bar", "#E91E63"));
    widget::force_paint();
    let color_ms = sw_col.elapsed().as_secs_f64() * 1000.0;
    app::change(|s| *s = orig);

    // Captura del estilo clásico
    let sw_style = Instant::now();
    app::change(|s| s.style = "clasico".to_string());
    widget::force_paint();
    let style_ms = sw_style.elapsed().as_secs_f64() * 1000.0;
    let _ = widget::render_snapshot().save_png(&bench_sibling(&ctx.file, "-clasico.png"));

    // Captura minimizada
    app::change(|s| {
        s.style = "moderno".to_string();
        s.minimized = true;
    });
    widget::force_paint();
    let _ = widget::render_snapshot().save_png(&bench_sibling(&ctx.file, "-mini.png"));

    // Vuelve a modo normal para el reposo de 3 s
    app::change(|s| s.minimized = false);
    widget::force_paint();

    // Capturas de la tira fuera de pantalla (oscura #202020 y clara #F3F3F3)
    let scale = widget::current_scale();
    let _ = strip::render_offscreen(
        &last_view,
        true,
        false,
        Color::from_hex("#202020").unwrap(),
        scale,
    )
    .save_png(&bench_sibling(&ctx.file, "-tira-oscura.png"));
    let _ = strip::render_offscreen(
        &last_view,
        false,
        false,
        Color::from_hex("#F3F3F3").unwrap(),
        scale,
    )
    .save_png(&bench_sibling(&ctx.file, "-tira-clara.png"));
    let _ = strip::render_offscreen(
        &last_view,
        true,
        true,
        Color::from_hex("#202020").unwrap(),
        scale,
    )
    .save_png(&bench_sibling(&ctx.file, "-tira-columna.png"));

    // Capturas de las páginas de Ajustes
    for p in 0..settings_ui::PAGES {
        let bmp = settings_ui::render_page(p, scale);
        let _ = bmp.save_png(&bench_sibling(&ctx.file, &format!("-ajustes{}.png", p)));
    }

    // Capturas del menú contextual fuera de pantalla (normal y con "Actualizar" resaltado)
    let menu_settings = app::settings();
    let menu_session = last_view
        .providers
        .iter()
        .find(|p| p.name == "Claude")
        .and_then(|p| p.action);
    let menu_items = tray::context_menu_items(&menu_settings, menu_session, None);
    let menu_pal = menu::MenuPalette::from_settings(&menu_settings);
    let _ = menu::render_offscreen(&menu_items, &menu_pal, scale, None)
        .save_png(&bench_sibling(&ctx.file, "-menu.png"));
    let _ = menu::render_offscreen(&menu_items, &menu_pal, scale, Some(tray::IDM_REFRESH))
        .save_png(&bench_sibling(&ctx.file, "-menu-hover.png"));
    let theme_items = settings_ui::theme_dropdown_items(&menu_settings);
    let theme_pal = settings_ui::dropdown_palette(&menu_settings);
    let _ = menu::render_offscreen(&theme_items, &theme_pal, scale, None)
        .save_png(&bench_sibling(&ctx.file, "-menu-temas.png"));

    // 3 s en reposo bombeando mensajes para medir memoria en estado estable
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    loop {
        while unsafe { PeekMessageW(&mut msg, ptr::null_mut(), 0, 0, PM_REMOVE) } != 0 {
            if msg.message == WM_QUIT {
                break;
            }
            unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        let rem = (deadline - now).as_millis().min(50) as u32;
        unsafe {
            MsgWaitForMultipleObjects(0, ptr::null(), 0, rem, QS_ALLINPUT);
        }
    }

    let (ws_mb, priv_mb) = query_memory_mb();
    let cpu_ms = query_cpu_ms();

    let refresh_csv = refresh_times
        .iter()
        .map(|t| format!("{:.1}", t))
        .collect::<Vec<_>>()
        .join(",");
    let report = format!(
        "primer_dibujo_ms={:.1}\narmar_vista_inicial_ms={:.1}\nactualizar_ms={}\ncambiar_color_ms={:.2}\ncambiar_estilo_ms={:.2}\nmemoria_ws_mb={:.1}\nmemoria_privada_mb={:.1}\ncpu_total_ms={:.0}\n",
        first_paint_ms,
        ctx.initial_build_ms,
        refresh_csv,
        color_ms,
        style_ms,
        ws_mb,
        priv_mb,
        cpu_ms,
    );
    if let Some(parent) = ctx.file.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = fs::create_dir_all(parent);
        }
    }
    let _ = fs::write(&ctx.file, report);

    let h = widget::hwnd();
    if !h.is_null() {
        unsafe {
            PostMessageW(h, WM_CLOSE, 0, 0);
        }
    }
}

fn bench_sibling(base: &Path, suffix: &str) -> PathBuf {
    let mut os = OsString::from(base.as_os_str());
    os.push(suffix);
    PathBuf::from(os)
}

fn query_memory_mb() -> (f64, f64) {
    let mut pmc: PROCESS_MEMORY_COUNTERS_EX = unsafe { std::mem::zeroed() };
    pmc.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    let ok = unsafe {
        K32GetProcessMemoryInfo(
            GetCurrentProcess(),
            &mut pmc as *mut PROCESS_MEMORY_COUNTERS_EX as *mut PROCESS_MEMORY_COUNTERS,
            pmc.cb,
        )
    };
    if ok != 0 {
        (
            pmc.WorkingSetSize as f64 / 1_048_576.0,
            pmc.PrivateUsage as f64 / 1_048_576.0,
        )
    } else {
        (0.0, 0.0)
    }
}

fn query_cpu_ms() -> f64 {
    let mut create = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let mut exit = create;
    let mut kernel = create;
    let mut user = create;
    let ok = unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &mut create,
            &mut exit,
            &mut kernel,
            &mut user,
        )
    };
    if ok == 0 {
        return 0.0;
    }
    let to_u64 = |ft: FILETIME| ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64);
    (to_u64(kernel).saturating_add(to_u64(user))) as f64 / 10_000.0
}

/// Vista fija para `--bench --demo` (y con `--vencida`, Claude con sesión vencida y acción Reactivar).
fn demo_view(vencida: bool) -> View {
    let lbl_5h = lang::t("5 horas", "5 hours");
    let lbl_week = lang::t("Semana", "Week");
    let short_wk = lang::t("Sem", "Wk");
    let (claude_note, claude_warn, claude_action) = if vencida {
        (
            Some(tr!(
                "de hace {} min · {}",
                "{} min ago · {}",
                12,
                lang::t("la sesión de Claude venció", "Claude session expired")
            )),
            true,
            Some(NeedsSession::Renew),
        )
    } else {
        (None, false, None)
    };
    let providers = vec![
        Provider {
            name: "Claude".to_string(),
            today: Some(tr!("hoy {}", "today {}", "4.1M")),
            rows: vec![
                Row {
                    label: lbl_5h.to_string(),
                    short: "5h",
                    pct: Some(59.0),
                    level: Level::Ok,
                    right: "0h 26m".to_string(),
                    left: tr!("quedan ~{}", "~{} left", "1.9M"),
                    at: format!("{} 02:33", lang::t("jue", "Thu")),
                    hint: tr!("usados en este PC {}", "used on this PC {}", "2.8M"),
                },
                Row {
                    label: lbl_week.to_string(),
                    short: short_wk,
                    pct: Some(67.0),
                    level: Level::Warn,
                    right: "3 d".to_string(),
                    left: tr!("quedan ~{}", "~{} left", "12.9M"),
                    at: format!("{} 23:00", lang::t("dom", "Sun")),
                    hint: tr!("usados en este PC {}", "used on this PC {}", "26.1M"),
                },
            ],
            note: claude_note,
            warn: claude_warn,
            action: claude_action,
            hint: Some(lang::t("usuario@ejemplo.com", "user@example.com").to_string()),
        },
        Provider {
            name: "Gemini".to_string(),
            today: Some(tr!("hoy {}", "today {}", "950K")),
            rows: vec![
                Row {
                    label: lbl_5h.to_string(),
                    short: "5h",
                    pct: Some(7.0),
                    level: Level::Ok,
                    right: "3h 52m".to_string(),
                    left: tr!("quedan ~{}", "~{} left", "4.7M"),
                    at: format!("{} 06:00", lang::t("jue", "Thu")),
                    hint: tr!("usados en este PC {}", "used on this PC {}", "350K"),
                },
                Row {
                    label: lbl_week.to_string(),
                    short: short_wk,
                    pct: Some(3.0),
                    level: Level::Ok,
                    right: "6 d".to_string(),
                    left: tr!("quedan ~{}", "~{} left", "35.6M"),
                    at: format!("{} 00:00", lang::t("mié", "Wed")),
                    hint: tr!("usados en este PC {}", "used on this PC {}", "1.1M"),
                },
            ],
            note: Some(tr!(
                "de hace {} min · {}",
                "{} min ago · {}",
                12,
                lang::t("agy tardó demasiado en responder", "agy timed out")
            )),
            warn: true,
            action: None,
            hint: None,
        },
        Provider {
            name: lang::t("Claude y GPT (Antigravity)", "Claude & GPT (Antigravity)").to_string(),
            today: None,
            rows: vec![
                Row {
                    label: lbl_5h.to_string(),
                    short: "5h",
                    pct: Some(100.0),
                    level: Level::Bad,
                    right: "1h 15m".to_string(),
                    left: String::new(),
                    at: format!("{} 03:22", lang::t("jue", "Thu")),
                    hint: String::new(),
                },
                Row {
                    label: lbl_week.to_string(),
                    short: short_wk,
                    pct: Some(42.0),
                    level: Level::Ok,
                    right: "5 d".to_string(),
                    left: String::new(),
                    at: format!("{} 00:00", lang::t("mar", "Tue")),
                    hint: String::new(),
                },
            ],
            note: None,
            warn: false,
            action: None,
            hint: None,
        },
    ];

    let local = vec![
        LocalRow {
            label: lang::t("Sesión", "Session").to_string(),
            total: "2.8M".to_string(),
            avg: "4.1M".to_string(),
            pct: "68%".to_string(),
            level: Level::Ok,
            output: "84.2K".to_string(),
            avg_output: "112.5K".to_string(),
            hint: tr!("Output {} · prom {}", "Output {} · avg {}", "84.2K", "112.5K"),
        },
        LocalRow {
            label: lang::t("Hoy", "Today").to_string(),
            total: "4.1M".to_string(),
            avg: "4.6M".to_string(),
            pct: "89%".to_string(),
            level: Level::Warn,
            output: "210.4K".to_string(),
            avg_output: "240.1K".to_string(),
            hint: tr!("Output {} · prom {}", "Output {} · avg {}", "210.4K", "240.1K"),
        },
        LocalRow {
            label: lbl_week.to_string(),
            total: "26.1M".to_string(),
            avg: "22.1M".to_string(),
            pct: "118%".to_string(),
            level: Level::Bad,
            output: "1.1M".to_string(),
            avg_output: "920.5K".to_string(),
            hint: tr!("Output {} · prom {}", "Output {} · avg {}", "1.1M", "920.5K"),
        },
    ];

    let strip = vec![
        Strip {
            name: "Claude".to_string(),
            time: "0h 26m".to_string(),
            cells: vec![
                StripCell {
                    label: "5h".to_string(),
                    text: "59%".to_string(),
                    level: Level::Ok,
                    pct: Some(59.0),
                },
                StripCell {
                    label: short_wk.to_string(),
                    text: "67%".to_string(),
                    level: Level::Warn,
                    pct: Some(67.0),
                },
            ],
        },
        Strip {
            name: "Gemini".to_string(),
            time: "3h 52m".to_string(),
            cells: vec![
                StripCell {
                    label: "5h".to_string(),
                    text: "7%".to_string(),
                    level: Level::Ok,
                    pct: Some(7.0),
                },
                StripCell {
                    label: short_wk.to_string(),
                    text: "3%".to_string(),
                    level: Level::Ok,
                    pct: Some(3.0),
                },
            ],
        },
    ];

    View {
        providers,
        local,
        context: Some(tr!("Contexto {}", "Context {}", "120.1K")),
        footer: tr!("act. {}", "upd. {}", "01:33"),
        mini: "Claude 59% · Gemini 7%".to_string(),
        mini_pct: String::new(),
        mini_level: Level::Ok,
        tray: "Claude 59% · Gemini 7%".to_string(),
        strip,
        quotas: Vec::new(),
        usage: Some(usage::demo()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_cmds_keeps_reactivation_and_shutdown() {
        let c1 = Consent {
            usage: true,
            account: false,
            plan: true,
            gemini: false,
            names: false,
            handoff: false,
            share_file: false,
        };
        let c2 = Consent {
            usage: true,
            account: true,
            plan: true,
            gemini: true,
            names: false,
            handoff: false,
            share_file: false,
        };
        let s1 = Show {
            claude: true,
            gemini: false,
        };
        let s2 = Show {
            claude: true,
            gemini: true,
        };

        // Un refresco posterior no borra la reactivación en cola y actualiza consent/show.
        let m = merge_cmd(
            WorkerCmd::Reactivate {
                consent: c1.clone(),
                show: s1,
            },
            WorkerCmd::Refresh {
                consent: c2.clone(),
                show: s2,
                fresh: false,
            },
        );
        assert!(matches!(
            m,
            WorkerCmd::Reactivate {
                consent: Consent { account: true, plan: true, .. },
                show: Show { claude: true, gemini: true },
            }
        ));

        // Initial posterior tampoco borra Reactivate.
        let m2 = merge_cmd(
            WorkerCmd::Reactivate {
                consent: c1.clone(),
                show: s1,
            },
            WorkerCmd::Initial(c2.clone(), s2, true),
        );
        assert!(matches!(m2, WorkerCmd::Reactivate { .. }));

        // Reactivate tras un Refresh prevalece.
        let m3 = merge_cmd(
            WorkerCmd::Refresh {
                consent: c1.clone(),
                show: s1,
                fresh: true,
            },
            WorkerCmd::Reactivate {
                consent: c2.clone(),
                show: s2,
            },
        );
        assert!(matches!(m3, WorkerCmd::Reactivate { .. }));

        // Shutdown siempre gana.
        let m4 = merge_cmd(
            WorkerCmd::Reactivate {
                consent: c1.clone(),
                show: s1,
            },
            WorkerCmd::Shutdown,
        );
        assert!(matches!(m4, WorkerCmd::Shutdown));

        // Un refresco manual sigue conservándose entre refrescos normales.
        let m5 = merge_cmd(
            WorkerCmd::Refresh {
                consent: c1,
                show: s1,
                fresh: true,
            },
            WorkerCmd::Refresh {
                consent: c2,
                show: s2,
                fresh: false,
            },
        );
        assert!(matches!(m5, WorkerCmd::Refresh { fresh: true, .. }));
    }
}
