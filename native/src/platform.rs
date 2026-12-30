//! Ce qui change d'un système à l'autre : HTTPS, cœurs, choix de fichiers, saisie, arrière-plan.

#[cfg(windows)]
use crate::config::ScreenMode;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Sur téléphone, les commandes tactiles sont visibles dès le départ.
pub const TOUCH_FIRST: bool = cfg!(target_os = "android");

pub fn https_agent(connect: Duration, read: Duration) -> Result<ureq::Agent, String> {
    let b = ureq::AgentBuilder::new().timeout_connect(connect).timeout_read(read).user_agent("REVOLATION/0.7");
    #[cfg(windows)]
    let b = b.tls_connector(std::sync::Arc::new(
        native_tls::TlsConnector::new().map_err(|e| format!("Connexion sécurisée impossible : {}", e))?,
    ));
    Ok(b.build())
}

/// Fichier du cœur sur ce système, à partir de son nom Libretro (« gambatte »).
pub fn core_file(name: &str) -> PathBuf {
    let dir = crate::config::cores_dir();
    if cfg!(windows) {
        dir.join(format!("{name}_libretro.dll"))
    } else if cfg!(target_os = "android") {
        // Android n'installe que les bibliothèques nommées lib*.so.
        dir.join(format!("lib{name}_libretro.so"))
    } else {
        dir.join(format!("{name}_libretro.so"))
    }
}

/// Jour de la semaine (0 = dimanche), jour, mois, heure, minute.
pub fn local_time() -> (u16, u16, u16, u16, u16) {
    #[cfg(windows)]
    {
        let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        (t.wDayOfWeek, t.wDay, t.wMonth, t.wHour, t.wMinute)
    }
    #[cfg(unix)]
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut t: libc::tm = std::mem::zeroed();
        libc::localtime_r(&now, &mut t);
        (t.tm_wday as u16, t.tm_mday as u16, t.tm_mon as u16 + 1, t.tm_hour as u16, t.tm_min as u16)
    }
}

pub fn open_folder(dir: &Path) {
    let cmd = if cfg!(windows) { "explorer" } else { "xdg-open" };
    let _ = std::process::Command::new(cmd).arg(dir).spawn();
}

pub fn open_url(url: &str) {
    let trimmed = url.trim();
    if !(trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
        return;
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", trimmed])
            .creation_flags(0x0800_0000)
            .spawn();
    }
    #[cfg(not(windows))]
    {
        let cmd = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
        let _ = std::process::Command::new(cmd).arg(trimmed).spawn();
    }
}

/// Résolution physique de l'écran principal (en pixels), si disponible.
pub fn primary_monitor_size() -> Option<(u32, u32)> {
    #[cfg(windows)]
    {
        extern "system" {
            fn GetSystemMetrics(n_index: i32) -> i32;
        }
        let w = unsafe { GetSystemMetrics(0) };
        let h = unsafe { GetSystemMetrics(1) };
        if w > 0 && h > 0 {
            return Some((w as u32, h as u32));
        }
    }
    None
}

/// Termine le programme sans repasser par les moteurs déjà fermés : Dolphin bloquait la fermeture et laissait
/// un processus invisible.
#[cfg(windows)]
pub fn quit_now() {
    extern "system" {
        fn GetCurrentProcess() -> *mut std::ffi::c_void;
        fn TerminateProcess(process: *mut std::ffi::c_void, code: u32) -> i32;
    }
    unsafe { TerminateProcess(GetCurrentProcess(), 0) };
}

#[cfg(not(windows))]
pub fn quit_now() {}

/// Fenêtre principale, retrouvée une fois par son titre puis gardée.
#[cfg(windows)]
fn main_window() -> *mut std::ffi::c_void {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicPtr, Ordering};
    static WINDOW: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
    extern "system" {
        fn GetActiveWindow() -> *mut c_void;
        fn FindWindowW(cls: *const u16, title: *const u16) -> *mut c_void;
        fn GetWindowThreadProcessId(hwnd: *mut c_void, process: *mut u32) -> u32;
    }
    let known = WINDOW.load(Ordering::Acquire);
    if !known.is_null() {
        return known;
    }
    unsafe {
        let mut hwnd = GetActiveWindow();
        if hwnd.is_null() {
            let title: Vec<u16> = "REVOLATION\0".encode_utf16().collect();
            hwnd = FindWindowW(std::ptr::null(), title.as_ptr());
            // Un dossier ouvert dans l'explorateur peut porter le même titre.
            let mut process = 0;
            GetWindowThreadProcessId(hwnd, &mut process);
            if process != std::process::id() {
                return std::ptr::null_mut();
            }
        }
        WINDOW.store(hwnd, Ordering::Release);
        hwnd
    }
}

/// Place la fenêtre sur le moniteur où elle se trouve
/// (évite le bug multi-écran de winit 0.30 qui mélange les tailles d'un écran vertical et horizontal).
#[cfg(windows)]
pub fn apply_window_mode(mode: ScreenMode) {
    use std::ffi::c_void;
    #[repr(C)]
    #[derive(Copy, Clone, Default)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }
    #[repr(C)]
    struct MonitorInfo {
        cb_size: u32,
        rc_monitor: Rect,
        rc_work: Rect,
        dw_flags: u32,
    }
    extern "system" {
        fn GetDpiForWindow(hwnd: *mut c_void) -> u32;
        fn MonitorFromWindow(hwnd: *mut c_void, dw_flags: u32) -> *mut c_void;
        fn GetMonitorInfoW(hmon: *mut c_void, lpmi: *mut MonitorInfo) -> i32;
        fn GetWindowLongW(hwnd: *mut c_void, n_index: i32) -> i32;
        fn SetWindowLongW(hwnd: *mut c_void, n_index: i32, new_long: i32) -> i32;
        fn SetWindowPos(hwnd: *mut c_void, after: *mut c_void, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
    }
    const GWL_STYLE: i32 = -16;
    const WS_OVERLAPPEDWINDOW: i32 = 0x00CF_0000;
    const WS_MINIMIZEBOX: i32 = 0x0002_0000;
    const WS_POPUP: i32 = 0x8000_0000u32 as i32;
    const WS_VISIBLE: i32 = 0x1000_0000;
    const MONITOR_DEFAULTTONEAREST: u32 = 2;
    const SWP_FRAMECHANGED: u32 = 0x0020;
    const SWP_SHOWWINDOW: u32 = 0x0040;
    const HWND_TOP: *mut c_void = std::ptr::null_mut();

    unsafe {
        let hwnd = main_window();
        if hwnd.is_null() {
            return;
        }
        let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut mi = MonitorInfo {
            cb_size: std::mem::size_of::<MonitorInfo>() as u32,
            rc_monitor: Rect::default(),
            rc_work: Rect::default(),
            dw_flags: 0,
        };
        if GetMonitorInfoW(hmon, &mut mi) == 0 {
            return;
        }
        let base = GetWindowLongW(hwnd, GWL_STYLE) & !(WS_OVERLAPPEDWINDOW | WS_POPUP) | WS_VISIBLE;
        let r = mi.rc_monitor;
        let (style, x, y, w, h) = match mode {
            // Une fenêtre aux dimensions exactes de l'écran le réserve : les pilotes OpenGL cachent alors
            // les autres fenêtres. Une ligne de plus, hors de l'écran, suffit à l'éviter.
            ScreenMode::Wide => (base | WS_MINIMIZEBOX, r.left, r.top, r.right - r.left, r.bottom - r.top + 1),
            ScreenMode::Full => (base | WS_POPUP, r.left, r.top, r.right - r.left, r.bottom - r.top),
            ScreenMode::Window => {
                let r = mi.rc_work;
                let dpi = GetDpiForWindow(hwnd).max(96) as i32;
                let (w, h) = ((1280 * dpi / 96).min(r.right - r.left), (720 * dpi / 96).min(r.bottom - r.top));
                (base | WS_OVERLAPPEDWINDOW, r.left + (r.right - r.left - w) / 2, r.top + (r.bottom - r.top - h) / 2, w, h)
            }
        };
        SetWindowLongW(hwnd, GWL_STYLE, style);
        SetWindowPos(hwnd, HWND_TOP, x, y, w, h, SWP_FRAMECHANGED | SWP_SHOWWINDOW);
    }
}

/// Identifiant brut de la fenêtre principale (`HWND` sur Windows, `0` sinon).
pub fn main_window_raw() -> usize {
    #[cfg(windows)]
    {
        main_window() as usize
    }
    #[cfg(not(windows))]
    {
        0
    }
}

/// Fréquence de rafraîchissement (en Hz) du moniteur où se trouve l'application.
pub fn current_monitor_hz() -> u32 {
    #[cfg(windows)]
    unsafe {
        use windows::core::PCWSTR;
        use windows::Win32::Foundation::HWND;
        use windows::Win32::Graphics::Gdi::{
            EnumDisplaySettingsW, GetMonitorInfoW, MonitorFromWindow, DEVMODEW, ENUM_CURRENT_SETTINGS,
            MONITORINFOEXW, MONITOR_DEFAULTTONEAREST,
        };
        let mut device_buf: Option<[u16; 32]> = None;
        let hwnd = main_window();
        if !hwnd.is_null() {
            let hmon = MonitorFromWindow(HWND(hwnd as _), MONITOR_DEFAULTTONEAREST);
            if !hmon.is_invalid() {
                let mut mi = MONITORINFOEXW::default();
                mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
                if GetMonitorInfoW(hmon, &mut mi as *mut MONITORINFOEXW as *mut _).as_bool() {
                    device_buf = Some(mi.szDevice);
                }
            }
        }
        let mut dm = DEVMODEW {
            dmSize: std::mem::size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        let ok = match device_buf.as_ref() {
            Some(dev) => EnumDisplaySettingsW(PCWSTR(dev.as_ptr()), ENUM_CURRENT_SETTINGS, &mut dm).as_bool(),
            None => EnumDisplaySettingsW(PCWSTR::null(), ENUM_CURRENT_SETTINGS, &mut dm).as_bool(),
        };
        if ok && dm.dmDisplayFrequency >= 30 && dm.dmDisplayFrequency <= 1000 {
            return dm.dmDisplayFrequency;
        }
    }
    60
}

/// Active ou désactive la synchronisation verticale OpenGL (WGL) et ajuste la précision du timer Windows.
pub fn set_vsync(enabled: bool) {
    #[cfg(windows)]
    {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        type WglGetCurrentContext = unsafe extern "system" fn() -> *mut std::ffi::c_void;
        type WglGetProcAddress = unsafe extern "system" fn(*const u8) -> *const std::ffi::c_void;
        type WglSwapIntervalExt = unsafe extern "system" fn(i32) -> i32;
        static SWAP_FN: AtomicUsize = AtomicUsize::new(0);
        static HI_TIMER: AtomicBool = AtomicBool::new(false);

        let high_res = !enabled;
        if HI_TIMER.swap(high_res, Ordering::AcqRel) != high_res {
            unsafe {
                if high_res {
                    windows::Win32::Media::timeBeginPeriod(1);
                } else {
                    windows::Win32::Media::timeEndPeriod(1);
                }
            }
        }

        let cached = SWAP_FN.load(Ordering::Acquire);
        let ptr = if cached == 0 {
            unsafe {
                let Ok(lib) = libloading::Library::new("opengl32.dll") else { return };
                let Ok(cur) = lib.get::<WglGetCurrentContext>(b"wglGetCurrentContext\0") else { return };
                if cur().is_null() {
                    return;
                }
                let p = lib
                    .get::<WglGetProcAddress>(b"wglGetProcAddress\0")
                    .map(|gp| gp(b"wglSwapIntervalEXT\0".as_ptr()))
                    .unwrap_or(std::ptr::null());
                let addr = p as isize;
                if p.is_null() || matches!(addr, 1 | 2 | 3 | -1) {
                    SWAP_FN.store(1, Ordering::Release);
                    return;
                }
                std::mem::forget(lib);
                SWAP_FN.store(p as usize, Ordering::Release);
                p as usize
            }
        } else {
            cached
        };
        if ptr > 1 {
            unsafe {
                let f: WglSwapIntervalExt = std::mem::transmute(ptr);
                f(if enabled { 1 } else { 0 });
            }
        }
    }
    #[cfg(not(windows))]
    let _ = enabled;
}

/// Attend jusqu'à l'instant cible avec précision sub-milliseconde (utilisé uniquement en débridage FPS).
pub fn sleep_until(deadline: std::time::Instant) {
    loop {
        let now = std::time::Instant::now();
        if now >= deadline {
            break;
        }
        let rem = deadline - now;
        if rem > std::time::Duration::from_millis(2) {
            std::thread::sleep(rem - std::time::Duration::from_millis(2));
        } else {
            std::hint::spin_loop();
        }
    }
}

#[cfg(not(target_os = "android"))]
pub use desktop::*;

#[cfg(not(target_os = "android"))]
mod desktop {
    use super::*;

    #[cfg(windows)]
    struct Owner(raw_window_handle::Win32WindowHandle);

    #[cfg(windows)]
    impl raw_window_handle::HasWindowHandle for Owner {
        fn window_handle(&self) -> Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError> {
            Ok(unsafe { raw_window_handle::WindowHandle::borrow_raw(self.0.into()) })
        }
    }

    #[cfg(windows)]
    impl raw_window_handle::HasDisplayHandle for Owner {
        fn display_handle(&self) -> Result<raw_window_handle::DisplayHandle<'_>, raw_window_handle::HandleError> {
            Ok(raw_window_handle::DisplayHandle::windows())
        }
    }

    /// Fenêtre de choix rattachée à l'application : elle reste toujours devant elle.
    fn dialog(title: &str) -> rfd::FileDialog {
        let dialog = rfd::FileDialog::new().set_title(title);
        #[cfg(windows)]
        if let Some(hwnd) = std::num::NonZeroIsize::new(main_window() as isize) {
            return dialog.set_parent(&Owner(raw_window_handle::Win32WindowHandle::new(hwnd)));
        }
        dialog
    }

    /// Sélecteur de fichiers. `None` : la réponse arrivera par `picked_files` (Android).
    pub fn pick_files(title: &str, exts: &[&str], many: bool) -> Option<Vec<PathBuf>> {
        let dialog = dialog(title).add_filter("Fichiers compatibles", exts).add_filter("Tous les fichiers", &["*"]);
        Some(if many { dialog.pick_files().unwrap_or_default() } else { dialog.pick_file().into_iter().collect() })
    }

    pub fn pick_folder(title: &str) -> Option<PathBuf> {
        dialog(title).pick_folder()
    }

    pub fn picked_files() -> Option<Vec<PathBuf>> {
        None
    }

    pub fn in_background() -> bool {
        false
    }
}

#[cfg(target_os = "android")]
pub use android::*;

#[cfg(target_os = "android")]
mod android {
    use super::*;
    use jni::objects::{JObject, JObjectArray, JString, JValue};
    use jni::{JNIEnv, JavaVM};
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicPtr, Ordering};
    use std::sync::OnceLock;
    use winit::platform::android::activity::AndroidApp;

    /// L'activité elle-même : ndk_context ne donne que l'objet Application.
    static ACTIVITY: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
    static DIRS: OnceLock<(PathBuf, PathBuf)> = OnceLock::new();

    /// Appelle l'activité Java. Une exception Java ne doit jamais faire tomber l'application.
    fn with_activity<T>(f: impl FnOnce(&mut JNIEnv, &JObject) -> jni::errors::Result<T>) -> Option<T> {
        let ptr = ACTIVITY.load(Ordering::Acquire);
        if ptr.is_null() {
            return None;
        }
        let vm = unsafe { JavaVM::from_raw(ndk_context::android_context().vm().cast()) }.ok()?;
        let activity = unsafe { JObject::from_raw(ptr.cast()) };
        let mut env = vm.attach_current_thread_permanently().ok()?;
        let res = env.with_local_frame(32, |env| f(env, &activity));
        if env.exception_check().unwrap_or(false) {
            let _ = env.exception_describe();
            let _ = env.exception_clear();
            return None;
        }
        res.ok()
    }

    fn call_string(name: &str) -> Option<String> {
        with_activity(|env, act| {
            let obj = env.call_method(act, name, "()Ljava/lang/String;", &[])?.l()?;
            if obj.is_null() {
                return Ok(None);
            }
            let text: String = env.get_string(&JString::from(obj))?.into();
            Ok(Some(text))
        })
        .flatten()
    }

    pub fn init(app: &AndroidApp) {
        ACTIVITY.store(app.activity_as_ptr(), Ordering::Release);
        let data = call_string("dataDir").unwrap_or_default();
        let libs = call_string("libDir").unwrap_or_default();
        let _ = DIRS.set((data.into(), libs.into()));
    }

    pub fn data_dir() -> PathBuf {
        DIRS.get().map(|d| d.0.clone()).unwrap_or_default()
    }

    pub fn lib_dir() -> PathBuf {
        DIRS.get().map(|d| d.1.clone()).unwrap_or_default()
    }

    pub fn pick_files(title: &str, _exts: &[&str], many: bool) -> Option<Vec<PathBuf>> {
        with_activity(|env, act| {
            let t = env.new_string(title)?;
            let args = [JValue::Object(&t), JValue::Bool(many as u8)];
            env.call_method(act, "pickFiles", "(Ljava/lang/String;Z)V", &args)?;
            Ok(())
        });
        None
    }

    /// Fichiers choisis, déjà copiés dans l'espace de l'application. Liste vide : choix annulé.
    pub fn picked_files() -> Option<Vec<PathBuf>> {
        with_activity(|env, act| {
            let obj = env.call_method(act, "takePicked", "()[Ljava/lang/String;", &[])?.l()?;
            if obj.is_null() {
                return Ok(None);
            }
            let arr = JObjectArray::from(obj);
            let mut out = Vec::new();
            for i in 0..env.get_array_length(&arr)? {
                let s = JString::from(env.get_object_array_element(&arr, i)?);
                let path: String = env.get_string(&s)?.into();
                out.push(PathBuf::from(path));
            }
            Ok(Some(out))
        })
        .flatten()
    }

    /// Ouvre la boîte de saisie Android ; la réponse arrive par `typed_text`.
    pub fn ask_text(title: &str, current: &str, secret: bool) {
        with_activity(|env, act| {
            let (t, c) = (env.new_string(title)?, env.new_string(current)?);
            let args = [JValue::Object(&t), JValue::Object(&c), JValue::Bool(secret as u8)];
            env.call_method(act, "askText", "(Ljava/lang/String;Ljava/lang/String;Z)V", &args)?;
            Ok(())
        });
    }

    pub fn typed_text() -> Option<String> {
        call_string("takeText")
    }

    /// Événements tactiles, clavier et manette accumulés depuis la dernière image.
    pub fn poll_events() -> String {
        call_string("pollEvents").unwrap_or_default()
    }

    pub fn in_background() -> bool {
        with_activity(|env, act| env.call_method(act, "inBackground", "()Z", &[])?.z()).unwrap_or(false)
    }

    pub fn quit() -> ! {
        with_activity(|env, act| env.call_method(act, "quit", "()V", &[]).map(|_| ()));
        std::thread::sleep(Duration::from_millis(300));
        std::process::exit(0);
    }
}
