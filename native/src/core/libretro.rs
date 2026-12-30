use crate::config::{console_params_dir, console_saves_dir, DmgPalette};
use crate::core::hw_gl::{self, Api, HwGl, HW_FBO_ID};
#[cfg(not(target_os = "android"))]
use crate::core::hw_vk::{self, HwVk};
use crate::region;
use crate::net::link_cable::{CORE_ABORT, SERIAL_READY_FRAMES};
use libloading::Library;
use std::collections::VecDeque;
use std::ffi::{c_char, c_void, CStr, CString};
use std::fs;
use std::mem::ManuallyDrop;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Mutex;
use std::time::{Duration, Instant};

// Constantes officielles ABI Libretro
const RETRO_ENV_GET_CAN_DUPE: u32 = 3;
const RETRO_ENV_SET_MESSAGE: u32 = 6;
const RETRO_ENV_GET_SYSTEM_DIRECTORY: u32 = 9;
const RETRO_ENV_SET_PIXEL_FORMAT: u32 = 10;
const RETRO_ENV_SET_INPUT_DESCRIPTORS: u32 = 11;
const RETRO_ENV_SET_HW_RENDER: u32 = 14;
const RETRO_ENV_GET_VARIABLE: u32 = 15;
const RETRO_ENV_SET_VARIABLES: u32 = 16;
const RETRO_ENV_GET_VARIABLE_UPDATE: u32 = 17;
const RETRO_ENV_SET_SUPPORT_NO_GAME: u32 = 18;
const RETRO_ENV_GET_LOG_INTERFACE: u32 = 27;
const RETRO_ENV_GET_SAVE_DIRECTORY: u32 = 31;
const RETRO_ENV_SET_SYSTEM_AV_INFO: u32 = 32;
const RETRO_ENV_SET_CONTROLLER_INFO: u32 = 35;
const RETRO_ENV_SET_GEOMETRY: u32 = 37;
const RETRO_ENV_GET_LANGUAGE: u32 = 39;
const RETRO_ENV_SET_HW_SHARED_CONTEXT: u32 = 44;
const RETRO_ENV_GET_FASTFORWARDING: u32 = 49 | 0x10000;
const RETRO_ENV_GET_TARGET_REFRESH_RATE: u32 = 50 | 0x10000;
const RETRO_ENV_GET_CORE_OPTIONS_VERSION: u32 = 52;
const RETRO_ENV_GET_PREFERRED_HW_RENDER: u32 = 56;
const RETRO_ENV_GET_CORE_ASSETS_DIRECTORY: u32 = 30;
#[cfg(not(target_os = "android"))]
const RETRO_ENV_GET_HW_RENDER_INTERFACE: u32 = 41 | 0x10000;
#[cfg(not(target_os = "android"))]
const RETRO_ENV_SET_HW_NEGOTIATION: u32 = 43 | 0x10000;
#[cfg(not(target_os = "android"))]
const RETRO_ENV_GET_HW_NEGOTIATION_SUPPORT: u32 = 73;

const RETRO_PIXEL_FORMAT_0RGB1555: u32 = 0;
const RETRO_PIXEL_FORMAT_XRGB8888: u32 = 1;
const RETRO_PIXEL_FORMAT_RGB565: u32 = 2;

const RETRO_MEMORY_SAVE_RAM: u32 = 0;
const RETRO_MEMORY_SYSTEM_RAM: u32 = 2;

pub const RETRO_DEVICE_JOYPAD: u32 = 1;
const RETRO_DEVICE_ANALOG: u32 = 5;
const RETRO_DEVICE_POINTER: u32 = 6;
pub const JOYPAD_B: u32 = 0;
pub const JOYPAD_Y: u32 = 1;
pub const JOYPAD_SELECT: u32 = 2;
pub const JOYPAD_START: u32 = 3;
pub const JOYPAD_UP: u32 = 4;
pub const JOYPAD_DOWN: u32 = 5;
pub const JOYPAD_LEFT: u32 = 6;
pub const JOYPAD_RIGHT: u32 = 7;
pub const JOYPAD_A: u32 = 8;
pub const JOYPAD_X: u32 = 9;
pub const JOYPAD_L: u32 = 10;
pub const JOYPAD_R: u32 = 11;
pub const JOYPAD_L2: u32 = 12;
pub const JOYPAD_R2: u32 = 13;
pub const JOYPAD_L3: u32 = 14;
pub const JOYPAD_R3: u32 = 15;

const RETRO_HW_CONTEXT_OPENGL: u32 = 1;
const RETRO_HW_CONTEXT_OPENGLES2: u32 = 2;
const RETRO_HW_CONTEXT_OPENGL_CORE: u32 = 3;
const RETRO_HW_CONTEXT_OPENGLES3: u32 = 4;
const RETRO_HW_CONTEXT_OPENGLES_VERSION: u32 = 5;
const RETRO_HW_CONTEXT_VULKAN: u32 = 6;
const RETRO_HW_FRAME_BUFFER_VALID: usize = usize::MAX;

type HwContextResetFn = unsafe extern "C" fn();
type HwGetCurrentFramebufferFn = unsafe extern "C" fn() -> usize;
type HwGetProcAddressFn = unsafe extern "C" fn(*const c_char) -> Option<unsafe extern "C" fn()>;

#[repr(C)]
struct RetroHwRenderCallback {
    context_type: u32,
    context_reset: Option<HwContextResetFn>,
    get_current_framebuffer: Option<HwGetCurrentFramebufferFn>,
    get_proc_address: Option<HwGetProcAddressFn>,
    depth: bool,
    stencil: bool,
    bottom_left_origin: bool,
    version_major: u32,
    version_minor: u32,
    cache_context: bool,
    context_destroy: Option<HwContextResetFn>,
    debug_context: bool,
}

unsafe extern "C" fn cb_hw_get_current_framebuffer() -> usize {
    HW_FBO_ID.load(Ordering::Relaxed)
}

unsafe extern "C" fn cb_hw_get_proc_address(sym: *const c_char) -> Option<unsafe extern "C" fn()> {
    if sym.is_null() {
        return None;
    }
    hw_gl::get_proc_address(CStr::from_ptr(sym))
}

/// Manette du joueur 1 pour une image : boutons, puis sticks gauche et droit (x, y ; bas positif).
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct PadInput {
    pub bits: u16,
    pub sticks: [i16; 4],
    /// Course des gâchettes L2 et R2 (0 à 32767).
    pub triggers: [i16; 2],
    /// Doigt sur l'image du jeu, de -32767 à 32767 du haut à gauche au bas à droite.
    pub touch: Option<(i16, i16)>,
}

#[repr(C)]
struct RetroSystemInfo {
    library_name: *const c_char,
    library_version: *const c_char,
    valid_extensions: *const c_char,
    need_fullpath: bool,
    block_extract: bool,
}

#[repr(C)]
struct RetroGameGeometry {
    base_width: u32,
    base_height: u32,
    max_width: u32,
    max_height: u32,
    aspect_ratio: f32,
}

#[repr(C)]
struct RetroSystemTiming {
    fps: f64,
    sample_rate: f64,
}

#[repr(C)]
struct RetroSystemAvInfo {
    geometry: RetroGameGeometry,
    timing: RetroSystemTiming,
}

#[repr(C)]
struct RetroGameInfo {
    path: *const c_char,
    data: *const c_void,
    size: usize,
    meta: *const c_char,
}

#[repr(C)]
struct RetroVariable {
    key: *const c_char,
    value: *const c_char,
}

#[repr(C)]
struct RetroLogCallback {
    log: Option<unsafe extern "C" fn(u32, *const c_char)>,
}

static LAST_CORE_LOG: Mutex<String> = Mutex::new(String::new());

fn keep_core_log(level: u32, msg: &str) {
    let msg = msg.trim();
    if cfg!(test) && std::env::var_os("CORE_LOG").is_some() {
        eprintln!("[{level}] {msg}");
    }
    if level >= 2 && !msg.is_empty() {
        if let Ok(mut g) = LAST_CORE_LOG.try_lock() {
            *g = msg.to_string();
        }
    }
}

/// Journal du cœur. C'est une fonction C à arguments variables : sous Windows x64, chacun occupe une
/// case de 8 octets, ce qui suffit pour les passer à `vsnprintf`.
#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
unsafe extern "C" fn cb_log(level: u32, fmt: *const c_char, a: usize, b: usize, c: usize, d: usize, e: usize, f: usize) {
    extern "C" {
        fn _vsnprintf(buf: *mut c_char, len: usize, fmt: *const c_char, args: *const usize) -> i32;
    }
    if fmt.is_null() {
        return;
    }
    let args = [a, b, c, d, e, f, 0, 0];
    let mut buf = [0u8; 1024];
    _vsnprintf(buf.as_mut_ptr().cast(), buf.len() - 1, fmt, args.as_ptr());
    let end = buf.iter().position(|&x| x == 0).unwrap_or(0);
    keep_core_log(level, &String::from_utf8_lossy(&buf[..end]));
}

#[cfg(not(windows))]
unsafe extern "C" fn cb_log(level: u32, fmt: *const c_char) {
    if !fmt.is_null() {
        keep_core_log(level, &CStr::from_ptr(fmt).to_string_lossy());
    }
}

/// Exécute une image du cœur. Le code généré par certains moteurs (PCSX ReARMed) écrase des registres que
/// Windows impose de préserver : sans cette protection, les calculs de l'application deviennent faux.
unsafe fn run_core(run: unsafe extern "C" fn()) {
    #[cfg(all(windows, target_arch = "x86_64"))]
    {
        let mut mxcsr = 0u32;
        std::arch::asm!("stmxcsr [{}]", in(reg) &mut mxcsr, options(nostack));
        std::arch::asm!(
            "sub rsp, 32", "call rax", "add rsp, 32",
            inout("rax") run as usize => _,
            out("xmm6") _, out("xmm7") _, out("xmm8") _, out("xmm9") _, out("xmm10") _,
            out("xmm11") _, out("xmm12") _, out("xmm13") _, out("xmm14") _, out("xmm15") _,
            clobber_abi("win64"),
        );
        std::arch::asm!("ldmxcsr [{}]", in(reg) &mxcsr, options(nostack));
    }
    #[cfg(not(all(windows, target_arch = "x86_64")))]
    run();
}

type EnvCallback = unsafe extern "C" fn(u32, *mut c_void) -> bool;
type VideoCallback = unsafe extern "C" fn(*const c_void, u32, u32, usize);
type AudioSampleCallback = unsafe extern "C" fn(i16, i16);
type AudioBatchCallback = unsafe extern "C" fn(*const i16, usize) -> usize;
type InputPollCallback = unsafe extern "C" fn();
type InputStateCallback = unsafe extern "C" fn(u32, u32, u32, u32) -> i16;

/// Rendu par la carte graphique demandé par le moteur.
#[derive(Clone, Copy)]
struct HwRequest {
    api: Api,
    version: (u32, u32),
    bottom_left: bool,
    reset: Option<HwContextResetFn>,
    destroy: Option<HwContextResetFn>,
}

// Etat global de callback Libretro (un coeur actif a la fois, protege par Mutex)
struct CallbackState {
    pixel_format: u32,
    width: usize,
    height: usize,
    rgba: Vec<u8>,
    audio_out: Vec<i16>,
    collect_audio: bool,
    pad: PadInput,
    system_dir: CString,
    save_dir: CString,
    core_vars: std::collections::HashMap<String, CString>,
    vars_dirty: bool,
    live_fps: f64,
    live_sample_rate: f64,
    message: String,
    hw: Option<HwRequest>,
    hw_max: (u32, u32),
    hw_frame: Option<(usize, usize)>,
    /// Le moteur de cette console dessine avec Vulkan.
    prefer_vulkan: bool,
    #[cfg(not(target_os = "android"))]
    vk_request: Option<VkRequest>,
    #[cfg(not(target_os = "android"))]
    vk_negotiation: Option<hw_vk::Negotiation>,
    /// Adresse de la fiche Vulkan remise au moteur.
    #[cfg(not(target_os = "android"))]
    vk_interface: usize,
}

#[cfg(not(target_os = "android"))]
#[derive(Clone, Copy)]
struct VkRequest {
    version: (u32, u32),
    reset: Option<HwContextResetFn>,
    destroy: Option<HwContextResetFn>,
}

static CB_STATE: Mutex<Option<CallbackState>> = Mutex::new(None);

fn init_cb_state(console_id: &str, options: &[(&str, String)]) {
    let cparams = console_params_dir(console_id);
    let _ = fs::create_dir_all(&cparams);
    // La Wii et la GameCube partagent les fichiers de Dolphin.
    let sys_path = if console_id == "wii" { console_params_dir("gc") } else { cparams.clone() };
    let sys_dir = CString::new(sys_path.to_string_lossy().as_ref()).unwrap_or_default();
    let csave = console_saves_dir(console_id);
    let _ = fs::create_dir_all(&csave);
    let sav_dir = CString::new(csave.to_string_lossy().as_ref()).unwrap_or_default();
    let mut core_vars = std::collections::HashMap::new();
    // Rendu logiciel compatible framebuffer + reglages optimaux pour les coeurs 5e & 6e generation
    for (k, v) in [
        ("parallel-n64-gfxplugin", "angrylion"),
        ("parallel-n64-rspplugin", "cxd4"),
        // Le recompilateur du cœur se bloque sur Android x86_64 (émulateurs, Chromebook).
        #[cfg(all(target_os = "android", target_arch = "x86_64"))]
        ("parallel-n64-cpucore", "cached_interpreter"),
        ("mupen64plus-rdp-plugin", "angrylion"),
        ("mupen64plus-rsp-plugin", "cxd4"),
        ("pcsx_rearmed_drc", "enabled"),
        ("pcsx_rearmed_spu_interpolation", "gaussian"),
        ("pcsx_rearmed_spu_reverb", "enabled"),
        ("pcsx_rearmed_frameskip_type", "disabled"),
        ("pcsx_rearmed_async_cd", "sync"),
        ("pcsx2_renderer", "OpenGL"),
        ("pcsx2_mtvu", "enabled"), // seconde unité vectorielle dans son propre fil : un tiers de temps gagné
        ("pcsx2_vu_accurate_addsub", "enabled"),
        ("pcsx2_blending_accuracy", "High"),
        ("pcsx2_round_sprite", "Full"), // n'agit qu'avec « Effacer les lignes des menus »
        ("pcsx2_enable_cheats", "disabled"),
        ("pcsx2_analog_mode1", "enabled"),
        ("dolphin_renderer", "Hardware"),
        ("dolphin_osd_enabled", "disabled"),
        ("dolphin_ir_mode", "2"), // le pointeur de la Wiimote suit celui de l'application
        ("dolphin_call_back_audio_method", "0"), // Sync (pousse chaque trame : supprime les coupures audio)
        ("dolphin_main_cpu_thread", "disabled"), // Single Core : supprime les coupures/chevauchements DSP/CPU GC/Wii
        ("dolphin_dsp_hle", "enabled"),
        ("dolphin_dsp_jit", "enabled"),
        ("dolphin_wait_for_shaders", "disabled"),
        ("rpcs3_license_area", "eu"),
        ("xenia_user_country", "France"),
        ("citra_analog_function", "c_stick"),
        ("melonds_touch_mode", "touch"),
        ("melonds_show_cursor", "disabled"),
        ("melonds_show_current_layout", "disabled"),
        ("melonds_number_of_screen_layouts", "1"),
        ("melonds_firmware_nds_path", "firmware.bin"),
        ("xemu_renderer", "opengl"),
        // Vita3K choisirait Vulkan, que l'application n'affiche pas.
        ("vita3k_backend_renderer", "OpenGL"),
        ("reicast_threaded_rendering", "enabled"),
    ] {
        if let Ok(cs) = CString::new(v) {
            core_vars.insert(k.to_string(), cs);
        }
    }

    for (k, v) in options {
        if let Ok(cs) = CString::new(v.as_str()) {
            core_vars.insert(k.to_string(), cs);
        }
    }
    if let Some((k, v)) = region::core_var(console_id, console_language()).filter(|(k, _)| !k.is_empty()) {
        core_vars.insert(k.to_string(), CString::new(v).unwrap_or_default());
    }
    #[cfg(feature = "uitest")]
    if let Ok(extra) = std::env::var("REVO_TEST_VARS") {
        for pair in extra.split(';') {
            if let Some((k, v)) = pair.split_once('=') {
                if let Ok(cs) = CString::new(v.trim()) {
                    core_vars.insert(k.trim().to_string(), cs);
                }
            }
        }
    }

    // Preparation automatique des sous-dossiers et detection du BIOS pour PS2 / Dreamcast
    if console_id == "ps2" {
        let bios_dir = cparams.join("pcsx2").join("bios");
        let _ = fs::create_dir_all(&bios_dir);
        let _ = fs::create_dir_all(cparams.join("pcsx2").join("memcards"));
        // BIOS de la région qui parle la langue choisie, copié à l'endroit attendu par le moteur.
        let language = console_language();
        if let Some(bios) = region::pick_ps2_bios(&region::ps2_bios(&cparams), language) {
            let name = bios.file_name().unwrap_or_default();
            let dst = bios_dir.join(name);
            if !dst.exists() {
                let _ = fs::copy(&bios, &dst);
            }
            if let Ok(cs) = CString::new(name.to_string_lossy().as_ref()) {
                core_vars.insert("pcsx2_bios".to_string(), cs);
            }
            region::set_ps2_language(&dst.with_extension("nvm"), language);
        }
    } else if console_id == "nds" {
        // Le moteur refuse de démarrer si un seul des trois fichiers manque ou n'a pas la bonne taille.
        let sizes: [(&str, &[u64]); 3] = [("bios7.bin", &[0x4000]), ("bios9.bin", &[0x1000]), ("firmware.bin", &[0x20000, 0x40000, 0x80000])];
        let complete = sizes.iter().all(|(name, ok)| fs::metadata(cparams.join(name)).is_ok_and(|m| ok.contains(&m.len())));
        if !complete {
            core_vars.insert("melonds_sysfile_mode".to_string(), CString::new("builtin").unwrap_or_default());
        }
    } else if console_id == "dc" {
        let dc_dir = cparams.join("dc");
        let _ = fs::create_dir_all(&dc_dir);
        for name in ["dc_boot.bin", "dc_flash.bin"] {
            let root_f = cparams.join(name);
            let sub_f = dc_dir.join(name);
            if root_f.is_file() && !sub_f.exists() {
                let _ = fs::copy(&root_f, &sub_f);
            }
        }
    } else if console_id == "3ds" {
        crate::n3ds::sync_azahar_files(None);
    }

    if let Ok(mut log_g) = LAST_CORE_LOG.try_lock() {
        log_g.clear();
    }
    let mut g = CB_STATE.lock().unwrap();
    *g = Some(CallbackState {
        pixel_format: RETRO_PIXEL_FORMAT_0RGB1555,
        width: 160,
        height: 144,
        rgba: vec![0u8; 160 * 144 * 4],
        audio_out: Vec::with_capacity(4096),
        collect_audio: true,
        pad: PadInput::default(),
        system_dir: sys_dir,
        save_dir: sav_dir,
        core_vars,
        vars_dirty: false,
        live_fps: 0.0,
        live_sample_rate: 0.0,
        message: String::new(),
        hw: None,
        hw_max: (0, 0),
        hw_frame: None,
        prefer_vulkan: console_id == "x360",
        #[cfg(not(target_os = "android"))]
        vk_request: None,
        #[cfg(not(target_os = "android"))]
        vk_negotiation: None,
        #[cfg(not(target_os = "android"))]
        vk_interface: 0,
    });
}

/// Change une option du cœur pendant la partie.
pub fn set_core_option(key: &str, value: &str) {
    let Ok(mut guard) = CB_STATE.lock() else { return };
    let (Some(st), Ok(cs)) = (guard.as_mut(), CString::new(value)) else { return };
    st.core_vars.insert(key.to_string(), cs);
    st.vars_dirty = true;
}

/// Message du moteur à montrer au joueur (installation du système, compilation des effets…).
pub fn take_core_message() -> Option<String> {
    let mut g = CB_STATE.try_lock().ok()?;
    Some(std::mem::take(&mut g.as_mut()?.message)).filter(|m| !m.is_empty())
}

/// Branche (ou débranche) à chaud le câble link réseau de Gambatte sur le proxy local.
pub fn configure_gambatte_link(port: Option<u16>) {
    let Ok(mut guard) = CB_STATE.lock() else { return; };
    let Some(st) = guard.as_mut() else { return; };
    let mut set = |k: String, v: &str| {
        if let Ok(cs) = CString::new(v) {
            st.core_vars.insert(k, cs);
        }
    };
    if let Some(port) = port {
        set("gambatte_gb_link_network_port".into(), &port.to_string());
        for (i, d) in "127000000001".chars().enumerate() {
            set(format!("gambatte_gb_link_network_server_ip_{}", i + 1), &d.to_string());
        }
    }
    set(
        "gambatte_gb_link_mode".into(),
        if port.is_some() { "Network Client" } else { "Not Connected" },
    );
    st.vars_dirty = true;
}

/// Langue de la console : rang dans `region::LANGUAGES` (0 = français).
static CONSOLE_LANG: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub fn set_console_language(id: &str) {
    let i = region::LANGUAGES.iter().position(|l| l.id == id).unwrap_or(0);
    CONSOLE_LANG.store(i, Ordering::Relaxed);
}

fn console_language() -> &'static str {
    region::LANGUAGES[CONSOLE_LANG.load(Ordering::Relaxed)].id
}

/// Mémoire du BIOS PS2 choisi ; absente avant le tout premier démarrage de la console.
fn missing_ps2_nvm(console_id: &str) -> Option<PathBuf> {
    if console_id != "ps2" {
        return None;
    }
    let g = CB_STATE.lock().ok()?;
    let bios = g.as_ref()?.core_vars.get("pcsx2_bios")?.to_string_lossy().into_owned();
    let nvm = console_params_dir("ps2").join("pcsx2/bios").join(bios).with_extension("nvm");
    (!nvm.exists()).then_some(nvm)
}

/// Proportions d'affichage annoncées par le cœur : ses pixels ne sont pas toujours carrés.
static DISPLAY_ASPECT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

fn set_display_aspect(ratio: f32) {
    DISPLAY_ASPECT.store(ratio.to_bits(), std::sync::atomic::Ordering::Relaxed);
}

pub fn display_aspect() -> Option<f32> {
    let r = f32::from_bits(DISPLAY_ASPECT.load(std::sync::atomic::Ordering::Relaxed));
    (0.4..=4.0).contains(&r).then_some(r)
}

unsafe extern "C" fn cb_environment(cmd: u32, data: *mut c_void) -> bool {
    let Ok(mut guard) = CB_STATE.lock() else {
        return false;
    };
    let Some(st) = guard.as_mut() else {
        return false;
    };
    match cmd {
        RETRO_ENV_GET_CAN_DUPE => {
            if !data.is_null() {
                *(data as *mut bool) = true;
            }
            true
        }
        RETRO_ENV_SET_PIXEL_FORMAT => {
            if !data.is_null() {
                let fmt = *(data as *const u32);
                if fmt <= RETRO_PIXEL_FORMAT_RGB565 {
                    st.pixel_format = fmt;
                    return true;
                }
            }
            false
        }
        RETRO_ENV_GET_SYSTEM_DIRECTORY | RETRO_ENV_GET_CORE_ASSETS_DIRECTORY => {
            if !data.is_null() {
                *(data as *mut *const c_char) = st.system_dir.as_ptr();
                return true;
            }
            false
        }
        RETRO_ENV_GET_SAVE_DIRECTORY => {
            if !data.is_null() {
                *(data as *mut *const c_char) = st.save_dir.as_ptr();
                return true;
            }
            false
        }
        // Le moteur annonce ses options, valeur par défaut en premier. Sans réponse à ses questions, certains
        // gardent des réglages à zéro ; une valeur inconnue (ancienne version) est ignorée.
        RETRO_ENV_SET_VARIABLES => {
            let mut v = data as *const RetroVariable;
            while !v.is_null() && !(*v).key.is_null() {
                if !(*v).value.is_null() {
                    let key = CStr::from_ptr((*v).key).to_string_lossy().into_owned();
                    let text = CStr::from_ptr((*v).value).to_string_lossy();
                    let mut values = text.split_once(';').map_or("", |x| x.1).trim_start().split('|');
                    let known = st.core_vars.get(&key).is_some_and(|c| values.clone().any(|x| x.as_bytes() == c.as_bytes()));
                    if cfg!(test) && std::env::var_os("CORE_LOG").is_some() {
                        eprintln!("[option] {key} : {text}");
                    }
                    if !known {
                        if let Some(cs) = values.next().filter(|d| !d.is_empty()).and_then(|d| CString::new(d).ok()) {
                            st.core_vars.insert(key, cs);
                        }
                    }
                }
                v = v.add(1);
            }
            true
        }
        #[cfg(test)]
        RETRO_ENV_SET_INPUT_DESCRIPTORS if std::env::var_os("CORE_LOG").is_some() => {
            let mut d = data as *const ([u32; 4], *const c_char);
            while !(*d).1.is_null() {
                eprintln!("[bouton] {:?} {}", (*d).0, CStr::from_ptr((*d).1).to_string_lossy());
                d = d.add(1);
            }
            true
        }
        RETRO_ENV_SET_INPUT_DESCRIPTORS
        | RETRO_ENV_SET_SUPPORT_NO_GAME
        | RETRO_ENV_SET_HW_SHARED_CONTEXT
        | RETRO_ENV_SET_CONTROLLER_INFO => true,
        RETRO_ENV_SET_GEOMETRY => {
            if !data.is_null() {
                let g = &*(data as *const RetroGameGeometry);
                set_display_aspect(g.aspect_ratio);
                st.hw_max = (g.base_width.max(g.max_width), g.base_height.max(g.max_height));
            }
            true
        }
        RETRO_ENV_GET_LOG_INTERFACE => {
            if !data.is_null() {
                let cb = &mut *(data as *mut RetroLogCallback);
                cb.log = Some(std::mem::transmute(cb_log as *const ()));
                return true;
            }
            false
        }
        RETRO_ENV_GET_LANGUAGE => {
            if !data.is_null() {
                *(data as *mut u32) = region::LANGUAGES[CONSOLE_LANG.load(Ordering::Relaxed)].code;
                return true;
            }
            false
        }
        RETRO_ENV_GET_FASTFORWARDING => {
            if !data.is_null() {
                *(data as *mut bool) = false;
                return true;
            }
            false
        }
        RETRO_ENV_GET_TARGET_REFRESH_RATE => {
            if !data.is_null() {
                *(data as *mut f32) = 60.0;
                return true;
            }
            false
        }
        RETRO_ENV_GET_CORE_OPTIONS_VERSION => {
            if !data.is_null() {
                *(data as *mut u32) = 0;
                return true;
            }
            false
        }
        RETRO_ENV_GET_PREFERRED_HW_RENDER => {
            if !data.is_null() {
                *(data as *mut u32) = if st.prefer_vulkan {
                    RETRO_HW_CONTEXT_VULKAN
                } else if cfg!(target_os = "android") {
                    RETRO_HW_CONTEXT_OPENGLES3
                } else {
                    RETRO_HW_CONTEXT_OPENGL_CORE
                };
                return true;
            }
            false
        }
        RETRO_ENV_SET_HW_RENDER => {
            if data.is_null() {
                return false;
            }
            let hw = &mut *(data as *mut RetroHwRenderCallback);
            #[cfg(not(target_os = "android"))]
            if hw.context_type == RETRO_HW_CONTEXT_VULKAN {
                if !hw_vk::supported() {
                    return false;
                }
                // La version est le plus souvent déjà codée au format de Vulkan (majeure << 22 | mineure << 12).
                let v = hw.version_major;
                let version = if v >= 1 << 22 { (v >> 22, v >> 12 & 0x3FF) } else { (v, hw.version_minor) };
                st.vk_request = Some(VkRequest { version, reset: hw.context_reset, destroy: hw.context_destroy });
                return true;
            }
            let (api, version) = match hw.context_type {
                RETRO_HW_CONTEXT_OPENGL_CORE => (Api::Core, (hw.version_major, hw.version_minor)),
                RETRO_HW_CONTEXT_OPENGL => (Api::Compat, (2, 1)),
                RETRO_HW_CONTEXT_OPENGLES2 => (Api::Gles, (2, 0)),
                RETRO_HW_CONTEXT_OPENGLES3 => (Api::Gles, (3, 0)),
                RETRO_HW_CONTEXT_OPENGLES_VERSION => (Api::Gles, (hw.version_major, hw.version_minor)),
                _ => return false,
            };
            if (api == Api::Gles) != cfg!(target_os = "android") || !hw_gl::supports(api, version) {
                return false;
            }
            hw.get_current_framebuffer = Some(cb_hw_get_current_framebuffer);
            hw.get_proc_address = Some(cb_hw_get_proc_address);
            st.hw = Some(HwRequest { api, version, bottom_left: hw.bottom_left_origin, reset: hw.context_reset, destroy: hw.context_destroy });
            true
        }
        #[cfg(not(target_os = "android"))]
        RETRO_ENV_SET_HW_NEGOTIATION => {
            st.vk_negotiation = hw_vk::Negotiation::read(data);
            st.vk_negotiation.is_some()
        }
        #[cfg(not(target_os = "android"))]
        RETRO_ENV_GET_HW_NEGOTIATION_SUPPORT => {
            let q = data as *mut u32;
            if q.is_null() {
                return false;
            }
            *q.add(1) = if *q == 0 { hw_vk::NEGOTIATION_VERSION } else { 0 };
            true
        }
        #[cfg(not(target_os = "android"))]
        RETRO_ENV_GET_HW_RENDER_INTERFACE => {
            if data.is_null() || st.vk_interface == 0 {
                return false;
            }
            *(data as *mut usize) = st.vk_interface;
            true
        }
        RETRO_ENV_SET_MESSAGE => {
            if let Some(m) = (data as *const *const c_char).as_ref().filter(|m| !m.is_null()) {
                st.message = CStr::from_ptr(*m).to_string_lossy().trim().to_string();
                if cfg!(test) {
                    eprintln!("[message] {}", st.message);
                }
                if crate::ps3::INSTALLING.load(Ordering::Relaxed) {
                    println!("{}", st.message);
                }
            }
            true
        }
        RETRO_ENV_GET_VARIABLE => {
            if !data.is_null() {
                let var = &mut *(data as *mut RetroVariable);
                if !var.key.is_null() {
                    let key = CStr::from_ptr(var.key).to_string_lossy();
                    if let Some(val) = st.core_vars.get(key.as_ref()) {
                        var.value = val.as_ptr();
                        return true;
                    }
                }
                var.value = std::ptr::null();
            }
            false
        }
        RETRO_ENV_GET_VARIABLE_UPDATE => {
            if !data.is_null() {
                *(data as *mut bool) = st.vars_dirty;
                st.vars_dirty = false;
            }
            true
        }
        RETRO_ENV_SET_SYSTEM_AV_INFO => {
            if !data.is_null() {
                let av = &*(data as *const RetroSystemAvInfo);
                let g = &av.geometry;
                set_display_aspect(g.aspect_ratio);
                st.hw_max = (g.base_width.max(g.max_width), g.base_height.max(g.max_height));
                if av.timing.fps > 20.0 && av.timing.fps < 120.0 {
                    st.live_fps = av.timing.fps;
                }
                if av.timing.sample_rate > 4000.0 && av.timing.sample_rate < 200000.0 {
                    st.live_sample_rate = av.timing.sample_rate;
                }
            }
            true
        }
        _ => {
            if cfg!(test) && std::env::var_os("CORE_LOG").is_some() {
                eprintln!("[env] {} non géré", cmd & 0xffff);
            }
            false
        }
    }
}

unsafe extern "C" fn cb_video_refresh(data: *const c_void, width: u32, height: u32, pitch: usize) {
    if data.is_null() || width == 0 || height == 0 {
        if cfg!(test) && std::env::var_os("CORE_LOG").is_some() && width != 160 {
            eprintln!("[vide] {width}x{height}");
        }
        return;
    }
    let Ok(mut guard) = CB_STATE.lock() else {
        return;
    };
    let Some(st) = guard.as_mut() else {
        return;
    };

    if data as usize == RETRO_HW_FRAME_BUFFER_VALID {
        st.hw_frame = Some((width as usize, height as usize));
        return;
    }

    let w = width as usize;
    let h = height as usize;
    st.width = w;
    st.height = h;
    let needed = w * h * 4;
    if st.rgba.len() != needed {
        st.rgba.resize(needed, 255);
    }

    let base = data as *const u8;
    match st.pixel_format {
        RETRO_PIXEL_FORMAT_XRGB8888 => {
            for y in 0..h {
                let row = std::slice::from_raw_parts(base.add(y * pitch) as *const u32, w);
                let dst_row = &mut st.rgba[y * w * 4..(y + 1) * w * 4];
                for (x, &px) in row.iter().enumerate() {
                    let o = x * 4;
                    dst_row[o] = ((px >> 16) & 0xFF) as u8;
                    dst_row[o + 1] = ((px >> 8) & 0xFF) as u8;
                    dst_row[o + 2] = (px & 0xFF) as u8;
                    dst_row[o + 3] = 255;
                }
            }
        }
        RETRO_PIXEL_FORMAT_RGB565 => {
            for y in 0..h {
                let row = std::slice::from_raw_parts(base.add(y * pitch) as *const u16, w);
                let dst_row = &mut st.rgba[y * w * 4..(y + 1) * w * 4];
                for (x, &px) in row.iter().enumerate() {
                    let r = ((px >> 11) & 0x1F) as u8;
                    let g = ((px >> 5) & 0x3F) as u8;
                    let b = (px & 0x1F) as u8;
                    let o = x * 4;
                    dst_row[o] = (r << 3) | (r >> 2);
                    dst_row[o + 1] = (g << 2) | (g >> 4);
                    dst_row[o + 2] = (b << 3) | (b >> 2);
                    dst_row[o + 3] = 255;
                }
            }
        }
        _ => {
            // 0RGB1555
            for y in 0..h {
                let row = std::slice::from_raw_parts(base.add(y * pitch) as *const u16, w);
                let dst_row = &mut st.rgba[y * w * 4..(y + 1) * w * 4];
                for (x, &px) in row.iter().enumerate() {
                    let r = ((px >> 10) & 0x1F) as u8;
                    let g = ((px >> 5) & 0x1F) as u8;
                    let b = (px & 0x1F) as u8;
                    let o = x * 4;
                    dst_row[o] = (r << 3) | (r >> 2);
                    dst_row[o + 1] = (g << 3) | (g >> 2);
                    dst_row[o + 2] = (b << 3) | (b >> 2);
                    dst_row[o + 3] = 255;
                }
            }
        }
    }
}

unsafe extern "C" fn cb_audio_sample(left: i16, right: i16) {
    if let Ok(mut guard) = CB_STATE.lock() {
        if let Some(st) = guard.as_mut() {
            if st.collect_audio {
                st.audio_out.push(left);
                st.audio_out.push(right);
            }
        }
    }
}

unsafe extern "C" fn cb_audio_batch(data: *const i16, frames: usize) -> usize {
    if data.is_null() || frames == 0 {
        return 0;
    }
    if let Ok(mut guard) = CB_STATE.lock() {
        if let Some(st) = guard.as_mut() {
            if st.collect_audio {
                let slice = std::slice::from_raw_parts(data, frames * 2);
                st.audio_out.extend_from_slice(slice);
            }
        }
    }
    frames
}

unsafe extern "C" fn cb_input_poll() {}

unsafe extern "C" fn cb_input_state(port: u32, device: u32, index: u32, id: u32) -> i16 {
    if port != 0 {
        return 0;
    }
    let pad = CB_STATE.lock().ok().and_then(|g| g.as_ref().map(|s| s.pad)).unwrap_or_default();
    let down = |id: u32| id < 16 && pad.bits >> id & 1 != 0;
    // Certains cœurs demandent un sous-type (DualShock…) : seul l'octet bas donne la famille.
    match (device & 0xFF, index) {
        // Tous les boutons d'un coup : PCSX2 ne lit Start et Select que de cette façon.
        (RETRO_DEVICE_JOYPAD, _) if id == 256 => pad.bits as i16,
        (RETRO_DEVICE_JOYPAD, _) => down(id) as i16,
        (RETRO_DEVICE_ANALOG, 0 | 1) if id < 2 => pad.sticks[(index * 2 + id) as usize],
        (RETRO_DEVICE_ANALOG, 2) => {
            let travel = if (JOYPAD_L2..=JOYPAD_R2).contains(&id) { pad.triggers[(id - JOYPAD_L2) as usize] } else { 0 };
            if down(id) { travel.max(if travel > 0 { 0 } else { i16::MAX }) } else { travel }
        }
        (RETRO_DEVICE_POINTER, 0) => match (id, pad.touch) {
            (0, Some((x, _))) => x,
            (1, Some((_, y))) => y,
            (2 | 3, Some(_)) => 1,
            _ => 0,
        },
        _ => 0,
    }
}

/// Exécute `retro_run` hors du fil de l'interface quand le câble link est branché : le cœur attend
/// alors l'autre console, et la fenêtre doit rester fluide pendant ce temps.
struct RunWorker {
    go: Sender<()>,
    done: Receiver<()>,
    running: bool,
}

type SerializeFns = (unsafe extern "C" fn() -> usize, unsafe extern "C" fn(*mut c_void, usize) -> bool);

/// La console attend-elle un octet (transfert série lancé en horloge externe) ? Lu dans l'état
/// sauvegardé de Gambatte : bloc « hram », registre SC (0xFF02).
fn serial_waiting(state: &[u8]) -> bool {
    state
        .windows(5)
        .position(|w| w == b"hram\0")
        .and_then(|i| state.get(i + 8 + 0x102))
        .is_some_and(|sc| sc & 0x81 == 0x80)
}

impl RunWorker {
    fn spawn(run: unsafe extern "C" fn(), ser: Option<SerializeFns>) -> Self {
        let (go, go_rx) = mpsc::channel::<()>();
        let (done_tx, done) = mpsc::channel::<()>();
        std::thread::spawn(move || {
            while go_rx.recv().is_ok() {
                unsafe { run_core(run) };
                let waiting = ser.is_some_and(|(size, write)| unsafe {
                    let mut buf = vec![0u8; size()];
                    write(buf.as_mut_ptr() as *mut c_void, buf.len()) && serial_waiting(&buf)
                });
                if waiting {
                    SERIAL_READY_FRAMES.fetch_add(1, Ordering::Relaxed);
                } else {
                    SERIAL_READY_FRAMES.store(0, Ordering::Relaxed);
                }
                if done_tx.send(()).is_err() {
                    break;
                }
            }
        });
        Self { go, done, running: false }
    }
}

pub struct LibretroCore {
    lib: ManuallyDrop<Library>,
    worker: Option<RunWorker>,
    linked: bool,
    saved_sram: Vec<u8>,
    pub console_id: String,
    pub core_name: String,
    pub core_version: String,
    pub rom_path: PathBuf,
    pub rom_title: String,
    pub sample_rate: f64,
    pub fps: f64,
    /// Part de `last_frame_ms` passée dans le moteur, sans la relecture de l'image.
    pub run_ms: f64,
    pub last_frame_ms: f64,
    /// Image restée dans la carte graphique : texture, largeur, hauteur.
    pub gpu_frame: Option<(eframe::glow::Texture, usize, usize)>,
    /// Image agrandie en douceur plutôt qu'en gros pixels.
    pub smooth: bool,
    pub frames_executed: u64,
    rewind_buf: VecDeque<Vec<u8>>,
    rewind_stride: u32,
    rewind_counter: u32,
    hw: Option<(HwGl, HwRequest)>,
    #[cfg(not(target_os = "android"))]
    vk: Option<(HwVk, VkRequest)>,
    _rom_bytes: Vec<u8>,
    loaded: bool,
}

fn load_core_library(dll_path: &Path) -> Result<Library, libloading::Error> {
    #[cfg(windows)]
    {
        // LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS (0x1100)
        if let Ok(lib) = unsafe { libloading::os::windows::Library::load_with_flags(dll_path, 0x0000_1100) } {
            return Ok(Library::from(lib));
        }
    }
    unsafe { Library::new(dll_path) }
}

impl LibretroCore {
    #[cfg(test)]
    pub fn load(dll_path: &Path, rom_path: &Path) -> Result<Self, String> {
        let ext = rom_path.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
        let cid = match ext.as_str() {
            "gb" => "gb",
            "gbc" => "gbc",
            "nes" | "fds" | "unf" => "nes",
            "sfc" | "smc" | "fig" => "snes",
            "gba" => "gba",
            "vb" | "vboy" => "vb",
            "z64" | "n64" | "v64" => "n64",
            "sms" => "sms",
            "gg" => "gg",
            "md" | "gen" | "smd" => "md",
            "32x" => "32x",
            "pbp" | "m3u" => "ps1",
            _ => "gb",
        };
        Self::load_for_console(dll_path, rom_path, cid, &[])
    }

    pub fn load_for_console(
        dll_path: &Path,
        rom_path: &Path,
        console_id: &str,
        options: &[(&str, String)],
    ) -> Result<Self, String> {
        init_cb_state(console_id, options);
        let first_nvm = missing_ps2_nvm(console_id);

        // Verification prealable des BIOS strictement requis (message explicite au lieu d'un echec silencieux)
        if console_id == "ps2" {
            let has_bios = CB_STATE
                .lock()
                .ok()
                .and_then(|g| g.as_ref().map(|st| st.core_vars.contains_key("pcsx2_bios")))
                .unwrap_or(false);
            if !has_bios {
                return Err("BIOS PS2 manquant. Ouvre la PS2, puis Paramètres > BIOS pour charger ton BIOS (.bin).".into());
            }
        }

        unsafe {
            let lib = load_core_library(dll_path)
                .map_err(|e| format!("Chargement DLL {} impossible: {}", dll_path.display(), e))?;

            // Lire les infos du coeur
            let get_sys_info: libloading::Symbol<unsafe extern "C" fn(*mut RetroSystemInfo)> =
                lib.get(b"retro_get_system_info").map_err(|e| e.to_string())?;
            let mut sys_info = RetroSystemInfo {
                library_name: std::ptr::null(),
                library_version: std::ptr::null(),
                valid_extensions: std::ptr::null(),
                need_fullpath: false,
                block_extract: false,
            };
            get_sys_info(&mut sys_info);
            let core_name = if !sys_info.library_name.is_null() {
                CStr::from_ptr(sys_info.library_name).to_string_lossy().to_string()
            } else {
                dll_path.file_stem().unwrap_or_default().to_string_lossy().to_string()
            };
            let core_version = if !sys_info.library_version.is_null() {
                CStr::from_ptr(sys_info.library_version).to_string_lossy().to_string()
            } else {
                String::new()
            };

            let rom_bytes = if sys_info.need_fullpath {
                Vec::new()
            } else {
                fs::read(crate::discs::boot_file(rom_path)).map_err(|e| format!("Lecture ROM impossible: {}", e))?
            };

            // Brancher les 6 callbacks C Libretro
            let set_env: libloading::Symbol<unsafe extern "C" fn(EnvCallback)> =
                lib.get(b"retro_set_environment").map_err(|e| e.to_string())?;
            let set_video: libloading::Symbol<unsafe extern "C" fn(VideoCallback)> =
                lib.get(b"retro_set_video_refresh").map_err(|e| e.to_string())?;
            let set_audio_s: libloading::Symbol<unsafe extern "C" fn(AudioSampleCallback)> =
                lib.get(b"retro_set_audio_sample").map_err(|e| e.to_string())?;
            let set_audio_b: libloading::Symbol<unsafe extern "C" fn(AudioBatchCallback)> =
                lib.get(b"retro_set_audio_sample_batch").map_err(|e| e.to_string())?;
            let set_in_poll: libloading::Symbol<unsafe extern "C" fn(InputPollCallback)> =
                lib.get(b"retro_set_input_poll").map_err(|e| e.to_string())?;
            let set_in_state: libloading::Symbol<unsafe extern "C" fn(InputStateCallback)> =
                lib.get(b"retro_set_input_state").map_err(|e| e.to_string())?;

            set_env(cb_environment);
            set_video(cb_video_refresh);
            set_audio_s(cb_audio_sample);
            set_audio_b(cb_audio_batch);
            set_in_poll(cb_input_poll);
            set_in_state(cb_input_state);

            let retro_init: libloading::Symbol<unsafe extern "C" fn()> =
                lib.get(b"retro_init").map_err(|e| e.to_string())?;
            retro_init();

            let c_path = CString::new(crate::discs::boot_file(rom_path).to_string_lossy().as_ref()).unwrap_or_default();
            let game_info = RetroGameInfo {
                path: c_path.as_ptr(),
                data: if rom_bytes.is_empty() { std::ptr::null() } else { rom_bytes.as_ptr() as *const c_void },
                size: rom_bytes.len(),
                meta: std::ptr::null(),
            };
            let retro_load_game: libloading::Symbol<unsafe extern "C" fn(*const RetroGameInfo) -> bool> =
                lib.get(b"retro_load_game").map_err(|e| e.to_string())?;
            if !retro_load_game(&game_info) {
                let retro_deinit: libloading::Symbol<unsafe extern "C" fn()> =
                    lib.get(b"retro_deinit").map_err(|e| e.to_string())?;
                retro_deinit();
                let core_log = LAST_CORE_LOG.lock().map(|g| g.clone()).unwrap_or_default();
                if !core_log.is_empty() {
                    return Err(format!("{} : {}", core_name, core_log));
                }
                return Err(format!("Le moteur {} a refusé ce jeu.", core_name));
            }

            if crate::ps3::INSTALLING.load(Ordering::Relaxed) {
                // Le paquet est installé pendant le chargement ; il n'y a rien à afficher.
                crate::platform::quit_now();
                std::process::exit(0);
            }

            if matches!(console_id, "ps2" | "gc" | "wii") {
                if let Ok(set_dev) = lib.get::<unsafe extern "C" fn(u32, u32)>(b"retro_set_controller_port_device") {
                    set_dev(0, RETRO_DEVICE_JOYPAD);
                }
            }

            let get_av: libloading::Symbol<unsafe extern "C" fn(*mut RetroSystemAvInfo)> =
                lib.get(b"retro_get_system_av_info").map_err(|e| e.to_string())?;
            let mut av = RetroSystemAvInfo {
                geometry: RetroGameGeometry {
                    base_width: 160,
                    base_height: 144,
                    max_width: 160,
                    max_height: 144,
                    aspect_ratio: 160.0 / 144.0,
                },
                timing: RetroSystemTiming {
                    fps: 59.7275,
                    sample_rate: 48000.0,
                },
            };
            get_av(&mut av);
            set_display_aspect(av.geometry.aspect_ratio);

            let request = CB_STATE.lock().ok().and_then(|g| g.as_ref().and_then(|st| st.hw));
            let hw = match request {
                Some(req) => {
                    let g = &av.geometry;
                    let gl = HwGl::new(req.api, req.version.0, req.version.1, g.max_width.max(g.base_width).max(640), g.max_height.max(g.base_height).max(480))?;
                    {
                        let _ctx = gl.enter();
                        if let Some(reset) = req.reset {
                            reset();
                        }
                    }
                    Some((gl, req))
                }
                None => None,
            };

            #[cfg(not(target_os = "android"))]
            let vk = {
                let asked = CB_STATE.lock().ok().and_then(|g| g.as_ref().and_then(|st| Some((st.vk_request?, st.vk_negotiation))));
                match asked {
                    Some((req, negotiation)) => {
                        let vk = HwVk::new(negotiation, req.version)?;
                        if let Ok(mut g) = CB_STATE.lock() {
                            if let Some(st) = g.as_mut() {
                                st.vk_interface = vk.interface() as usize;
                            }
                        }
                        if let Some(reset) = req.reset {
                            reset();
                        }
                        Some((vk, req))
                    }
                    None => None,
                }
            };

            // Titre propre : header GB uniquement pour .gb/.gbc, sinon nom du fichier
            let ext_lower = rom_path.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
            let is_gb = ext_lower == "gb" || ext_lower == "gbc";
            let rom_title = if is_gb && rom_bytes.len() > 0x0143 {
                let slice = &rom_bytes[0x0134..0x0143];
                let s: String = slice
                    .iter()
                    .take_while(|&&b| b != 0)
                    .filter(|&&b| (32..=126).contains(&b))
                    .map(|&b| b as char)
                    .collect();
                if s.trim().is_empty() {
                    crate::discs::title(rom_path)
                } else {
                    s.trim().to_string()
                }
            } else {
                crate::discs::title(rom_path)
            };

            let mut core = Self {
                lib: ManuallyDrop::new(lib),
                worker: None,
                linked: false,
                saved_sram: Vec::new(),
                console_id: console_id.to_string(),
                core_name,
                core_version,
                rom_path: rom_path.to_path_buf(),
                rom_title,
                sample_rate: av.timing.sample_rate,
                fps: av.timing.fps,
                last_frame_ms: 0.0,
                gpu_frame: None,
                smooth: true,
                run_ms: 0.0,
                frames_executed: 0,
                rewind_buf: VecDeque::with_capacity(360),
                rewind_stride: 2,
                rewind_counter: 0,
                hw,
                #[cfg(not(target_os = "android"))]
                vk,
                _rom_bytes: rom_bytes,
                loaded: true,
            };
            if console_id == "ps1" {
                // DualShock : sticks et L2/R2/L3/R3. Les jeux plus anciens le voient en mode numérique.
                if let Ok(set) = core.lib.get::<unsafe extern "C" fn(u32, u32)>(b"retro_set_controller_port_device") {
                    set(0, 2 << 8 | RETRO_DEVICE_ANALOG);
                }
            }
            core.load_sram();
            core.saved_sram = core.read_sram();
            // Première PS2 démarrée : on laisse le BIOS créer sa mémoire, on y écrit la langue, puis on repart.
            if let Some(nvm) = first_nvm {
                for _ in 0..120 {
                    core.step_frame(false, false);
                    if nvm.exists() {
                        break;
                    }
                }
                if region::set_ps2_language(&nvm, console_language()) {
                    drop(core);
                    return Self::load_for_console(dll_path, rom_path, console_id, options);
                }
            }
            Ok(core)
        }
    }

    pub fn set_pad(&self, pad: PadInput) {
        if let Ok(mut g) = CB_STATE.lock() {
            if let Some(st) = g.as_mut() {
                st.pad = pad;
            }
        }
    }

    /// Bascule entre l'exécution directe et l'exécution déportée (câble link branché).
    pub fn set_linked(&mut self, linked: bool) {
        self.linked = linked;
        if linked && self.worker.is_none() {
            CORE_ABORT.store(false, Ordering::Relaxed);
            unsafe {
                let ser = match (self.lib.get(b"retro_serialize_size"), self.lib.get(b"retro_serialize")) {
                    (Ok(a), Ok(b)) => Some((*a, *b)),
                    _ => None,
                };
                if let Ok(run) = self.lib.get::<unsafe extern "C" fn()>(b"retro_run") {
                    self.worker = Some(RunWorker::spawn(*run, ser));
                }
            }
        }
    }

    /// Les états des consoles CD/3D sont trop gros pour être enregistrés en continu.
    pub fn supports_rewind(console_id: &str) -> bool {
        matches!(console_id, "gb" | "gbc" | "nes" | "snes" | "gba" | "vb" | "sms" | "gg" | "md" | "32x")
    }

    pub fn is_linked(&self) -> bool {
        self.linked
    }

    /// Le cœur est-il en train d'attendre l'autre console dans son propre fil ?
    fn busy(&self) -> bool {
        self.worker.as_ref().is_some_and(|w| w.running)
    }

    fn wait_worker(&mut self, limit: Duration) -> bool {
        match self.worker.as_mut() {
            Some(w) if w.running => {
                if w.done.recv_timeout(limit).is_ok() {
                    w.running = false;
                }
                !w.running
            }
            _ => true,
        }
    }

    /// Avance d'une image. `None` : le cœur attend encore l'autre console (câble link).
    pub fn step_frame(&mut self, collect_audio: bool, record_rewind: bool) -> Option<Vec<i16>> {
        if self.busy() {
            return self.wait_worker(Duration::from_millis(8)).then(|| self.finish_frame());
        }
        let record_rewind = record_rewind && !self.linked;
        // Ne pas serialiser le rewind en direct sur les grosses consoles CD/DVD/3D (> 512 Ko/state = freeze audio!)
        let lightweight_rewind = Self::supports_rewind(&self.console_id);
        if record_rewind && lightweight_rewind {
            self.rewind_counter += 1;
            if self.rewind_counter >= self.rewind_stride {
                self.rewind_counter = 0;
                if let Some(state) = self.serialize_ram() {
                    if state.len() <= 512 * 1024 {
                        if self.rewind_buf.len() >= 360 {
                            self.rewind_buf.pop_front();
                        }
                        self.rewind_buf.push_back(state);
                    }
                }
            }
        }

        if let Ok(mut g) = CB_STATE.lock() {
            if let Some(st) = g.as_mut() {
                st.audio_out.clear();
                st.collect_audio = collect_audio;
                st.hw_frame = None;
            }
        }

        let t0 = Instant::now();
        if self.linked {
            if let Some(w) = self.worker.as_mut() {
                w.running = w.go.send(()).is_ok();
            }
            if !self.wait_worker(Duration::from_millis(12)) {
                return None;
            }
            self.last_frame_ms = t0.elapsed().as_secs_f64() * 1000.0;
            return Some(self.finish_frame());
        }
        let ctx = self.hw.as_ref().map(|(gl, _)| gl.enter());
        unsafe {
            if let Ok(retro_run) = self.lib.get::<unsafe extern "C" fn()>(b"retro_run") {
                run_core(*retro_run);
            }
        }
        self.run_ms = t0.elapsed().as_secs_f64() * 1000.0;
        self.read_hw_frame();
        drop(ctx);
        self.last_frame_ms = t0.elapsed().as_secs_f64() * 1000.0;
        Some(self.finish_frame())
    }

    /// Récupère l'image dessinée par la carte graphique (contexte du moteur courant).
    fn read_hw_frame(&mut self) {
        #[cfg(not(target_os = "android"))]
        if let Some((vk, _)) = self.vk.as_mut() {
            let Ok(mut g) = CB_STATE.lock() else { return };
            let Some(st) = g.as_mut() else { return };
            let frame = st.hw_frame.take();
            match vk.present(frame, &mut st.rgba) {
                Ok(true) => (st.width, st.height) = frame.unwrap_or_default(),
                Ok(false) => {}
                Err(e) => st.message = e,
            }
            return;
        }
        let Some((gl, req)) = self.hw.as_mut() else { return };
        let Ok(mut g) = CB_STATE.lock() else { return };
        let Some(st) = g.as_mut() else { return };
        if gl.is_shared() {
            if let Some((w, h)) = st.hw_frame.take() {
                self.gpu_frame = gl.present(w, h, req.bottom_left, self.smooth).or(self.gpu_frame);
            }
        } else if let Some((w, h)) = st.hw_frame.take() {
            let (w, h) = gl.read_rgba(w, h, req.bottom_left, &mut st.rgba);
            (st.width, st.height) = (w, h);
        }
        if st.hw_max != (0, 0) {
            let _ = gl.allocate(st.hw_max.0, st.hw_max.1);
        }
    }

    fn finish_frame(&mut self) -> Vec<i16> {
        self.frames_executed += 1;
        // Sauvegarde cartouche au fil de l'eau : un plantage ne fait plus perdre la partie.
        if self.frames_executed % 600 == 0 {
            self.autosave_sram();
        }

        if let Ok(mut g) = CB_STATE.lock() {
            if let Some(st) = g.as_mut() {
                // Mettre a jour FPS et sample_rate si le coeur (ex: PS1 PAL/NTSC) les a changes a chaud
                if st.live_fps > 20.0 {
                    self.fps = st.live_fps;
                }
                if st.live_sample_rate > 4000.0 {
                    self.sample_rate = st.live_sample_rate;
                }
                return std::mem::take(&mut st.audio_out);
            }
        }
        Vec::new()
    }

    pub fn rewind_step(&mut self) -> bool {
        let Some(state) = self.rewind_buf.pop_back() else {
            return false;
        };
        if self.unserialize_ram(&state) {
            let _ = self.step_frame(false, false);
            true
        } else {
            false
        }
    }

    pub fn rewind_ratio(&self) -> f32 {
        (self.rewind_buf.len() as f32 / 360.0).clamp(0.0, 1.0)
    }

    /// Retourne la frame RGBA (avec recolorisation DMG optionnelle si palette != original).
    pub fn copy_frame_rgba(&self, palette: Option<&DmgPalette>) -> (usize, usize, Vec<u8>) {
        let Ok(g) = CB_STATE.lock() else {
            return (160, 144, vec![0; 160 * 144 * 4]);
        };
        let Some(st) = g.as_ref() else {
            return (160, 144, vec![0; 160 * 144 * 4]);
        };
        if st.width == 0 || st.height == 0 || st.rgba.len() != st.width * st.height * 4 {
            return (1, 1, vec![0, 0, 0, 255]);
        }
        let mut buf = st.rgba.clone();
        if let Some(pal) = palette {
            if pal.id != "original" {
                for px in buf.chunks_exact_mut(4) {
                    // Appliquer uniquement si niveau de gris / DMG ou teinte uniforme
                    let lum = (px[0] as u32 * 299 + px[1] as u32 * 587 + px[2] as u32 * 114) / 1000;
                    let idx = if lum > 200 {
                        0
                    } else if lum > 130 {
                        1
                    } else if lum > 60 {
                        2
                    } else {
                        3
                    };
                    let c = pal.colors[idx];
                    px[0] = c[0];
                    px[1] = c[1];
                    px[2] = c[2];
                }
            }
        }
        (st.width, st.height, buf)
    }

    /// Lit la WRAM Game Boy (0xC000..0xDFFF) pour RetroAchievements.
    pub fn read_wram(&self) -> Vec<u8> {
        if self.busy() {
            return Vec::new();
        }
        unsafe {
            let Ok(get_data) = self
                .lib
                .get::<unsafe extern "C" fn(u32) -> *mut c_void>(b"retro_get_memory_data")
            else {
                return Vec::new();
            };
            let Ok(get_size) = self
                .lib
                .get::<unsafe extern "C" fn(u32) -> usize>(b"retro_get_memory_size")
            else {
                return Vec::new();
            };
            let ptr = get_data(RETRO_MEMORY_SYSTEM_RAM);
            let sz = get_size(RETRO_MEMORY_SYSTEM_RAM);
            if ptr.is_null() || sz == 0 {
                return Vec::new();
            }
            std::slice::from_raw_parts(ptr as *const u8, sz).to_vec()
        }
    }

    /// Lit la SRAM cartouche Game Boy (0xA000..0xBFFF) pour RetroAchievements.
    pub fn read_sram(&self) -> Vec<u8> {
        if self.busy() {
            return Vec::new();
        }
        unsafe {
            let Ok(get_data) = self
                .lib
                .get::<unsafe extern "C" fn(u32) -> *mut c_void>(b"retro_get_memory_data")
            else {
                return Vec::new();
            };
            let Ok(get_size) = self
                .lib
                .get::<unsafe extern "C" fn(u32) -> usize>(b"retro_get_memory_size")
            else {
                return Vec::new();
            };
            let ptr = get_data(RETRO_MEMORY_SAVE_RAM);
            let sz = get_size(RETRO_MEMORY_SAVE_RAM);
            if ptr.is_null() || sz == 0 {
                return Vec::new();
            }
            std::slice::from_raw_parts(ptr as *const u8, sz).to_vec()
        }
    }

    pub fn serialize_ram(&self) -> Option<Vec<u8>> {
        if self.busy() {
            return None;
        }
        let _ctx = self.hw.as_ref().map(|(gl, _)| gl.enter());
        unsafe {
            let sz_fn = self.lib.get::<unsafe extern "C" fn() -> usize>(b"retro_serialize_size").ok()?;
            let ser_fn = self
                .lib
                .get::<unsafe extern "C" fn(*mut c_void, usize) -> bool>(b"retro_serialize")
                .ok()?;
            let sz = sz_fn();
            if sz == 0 {
                return None;
            }
            let mut buf = vec![0u8; sz];
            if ser_fn(buf.as_mut_ptr() as *mut c_void, sz) {
                Some(buf)
            } else {
                None
            }
        }
    }

    pub fn unserialize_ram(&self, data: &[u8]) -> bool {
        if self.busy() {
            return false;
        }
        let _ctx = self.hw.as_ref().map(|(gl, _)| gl.enter());
        unsafe {
            let Ok(unser_fn) = self
                .lib
                .get::<unsafe extern "C" fn(*const c_void, usize) -> bool>(b"retro_unserialize")
            else {
                return false;
            };
            unser_fn(data.as_ptr() as *const c_void, data.len())
        }
    }

    fn slot_path(&self, slot: u8) -> PathBuf {
        let stem: String = crate::discs::title(&self.rom_path)
            .chars()
            .map(|c| if c.is_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
            .collect();
        let dir = console_saves_dir(&self.console_id).join("states").join(stem);
        let _ = fs::create_dir_all(&dir);
        dir.join(format!("slot_{}.state", slot))
    }

    pub fn save_state_slot(&self, slot: u8) -> Result<PathBuf, String> {
        let data = self.serialize_ram().ok_or("ce moteur ne gère pas les sauvegardes instantanées, utilise celles du jeu")?;
        let p = self.slot_path(slot);
        fs::write(&p, data).map_err(|e| e.to_string())?;
        Ok(p)
    }

    pub fn load_state_slot(&mut self, slot: u8) -> bool {
        let p = self.slot_path(slot);
        let Ok(data) = fs::read(&p) else {
            return false;
        };
        if self.unserialize_ram(&data) {
            let _ = self.step_frame(false, false);
            true
        } else {
            false
        }
    }

    pub fn slot_exists(&self, slot: u8) -> bool {
        self.slot_path(slot).exists()
    }

    fn sram_path(&self) -> PathBuf {
        let stem: String = crate::discs::title(&self.rom_path).chars().map(|c| if "\\/:*?\"<>|".contains(c) { '_' } else { c }).collect();
        let dir = console_saves_dir(&self.console_id);
        let _ = fs::create_dir_all(&dir);
        dir.join(format!("{}.srm", stem))
    }

    fn load_sram(&self) {
        let Ok(saved) = fs::read(self.sram_path()) else {
            return;
        };
        unsafe {
            let Ok(get_data) = self
                .lib
                .get::<unsafe extern "C" fn(u32) -> *mut c_void>(b"retro_get_memory_data")
            else {
                return;
            };
            let Ok(get_size) = self
                .lib
                .get::<unsafe extern "C" fn(u32) -> usize>(b"retro_get_memory_size")
            else {
                return;
            };
            let ptr = get_data(RETRO_MEMORY_SAVE_RAM);
            let sz = get_size(RETRO_MEMORY_SAVE_RAM);
            if !ptr.is_null() && sz > 0 {
                let copy_len = sz.min(saved.len());
                std::ptr::copy_nonoverlapping(saved.as_ptr(), ptr as *mut u8, copy_len);
            }
        }
    }

    pub fn save_sram(&self) {
        let ram = self.read_sram();
        if !ram.is_empty() {
            let _ = fs::write(self.sram_path(), ram);
        }
    }

    fn autosave_sram(&mut self) {
        let ram = self.read_sram();
        if !ram.is_empty() && ram != self.saved_sram && fs::write(self.sram_path(), &ram).is_ok() {
            self.saved_sram = ram;
        }
    }

    #[cfg(test)]
    pub fn peek_wram(&self, at: usize) -> u8 {
        self.read_wram().get(at).copied().unwrap_or(0)
    }
}

impl Drop for LibretroCore {
    fn drop(&mut self) {
        // Libérer d'abord un cœur qui attendrait l'autre console, sinon on déchargerait sa DLL en
        // pleine exécution.
        CORE_ABORT.store(true, Ordering::Relaxed);
        if !self.wait_worker(Duration::from_secs(4)) {
            return; // mieux vaut garder la DLL en mémoire que planter
        }
        self.worker = None;
        SERIAL_READY_FRAMES.store(0, Ordering::Relaxed);
        if self.loaded {
            self.save_sram();
            let _ctx = self.hw.as_ref().map(|(gl, req)| {
                let ctx = gl.enter();
                if let Some(destroy) = req.destroy {
                    unsafe { destroy() };
                }
                ctx
            });
            unsafe {
                if let Ok(unload) = self.lib.get::<unsafe extern "C" fn()>(b"retro_unload_game") {
                    unload();
                }
                // Après la fin du jeu : Xenia relancerait un jeu dont on retire la carte graphique en route.
                #[cfg(not(target_os = "android"))]
                if let Some(destroy) = self.vk.as_ref().and_then(|(_, req)| req.destroy) {
                    destroy();
                }
                if let Ok(deinit) = self.lib.get::<unsafe extern "C" fn()>(b"retro_deinit") {
                    deinit();
                }
            }
            self.loaded = false;
        }
        self.hw = None;
        #[cfg(not(target_os = "android"))]
        {
            self.vk = None;
        }
        unsafe { ManuallyDrop::drop(&mut self.lib) };
    }
}

/// Options annoncées par un cœur, avec leurs valeurs possibles.
#[cfg(test)]
pub fn declared_options(dll: &Path) -> std::collections::HashMap<String, Vec<String>> {
    static FOUND: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());
    unsafe extern "C" fn env(cmd: u32, data: *mut c_void) -> bool {
        match cmd {
            RETRO_ENV_GET_CORE_OPTIONS_VERSION => {
                *(data as *mut u32) = 0;
                true
            }
            RETRO_ENV_SET_VARIABLES => {
                let mut v = data as *const RetroVariable;
                let mut out = FOUND.lock().unwrap();
                while !(*v).key.is_null() {
                    out.push((
                        CStr::from_ptr((*v).key).to_string_lossy().into(),
                        CStr::from_ptr((*v).value).to_string_lossy().into(),
                    ));
                    v = v.add(1);
                }
                true
            }
            _ => false,
        }
    }
    unsafe extern "C" fn env_with_dirs(cmd: u32, data: *mut c_void) -> bool {
        env(cmd, data) || (cmd != RETRO_ENV_SET_VARIABLES && cb_environment(cmd, data))
    }
    FOUND.lock().unwrap().clear();
    unsafe {
        let lib = ManuallyDrop::new(Library::new(dll).expect("DLL"));
        lib.get::<unsafe extern "C" fn(EnvCallback)>(b"retro_set_environment").unwrap()(env);
        if FOUND.lock().unwrap().is_empty() {
            // PCSX2 n'annonce ses options qu'à l'initialisation, avec le dossier de ses BIOS.
            init_cb_state("ps2", &[]);
            lib.get::<unsafe extern "C" fn(EnvCallback)>(b"retro_set_environment").unwrap()(env_with_dirs);
            lib.get::<unsafe extern "C" fn()>(b"retro_init").unwrap()();
        }
    }
    let found = FOUND.lock().unwrap();
    found
        .iter()
        .map(|(k, v)| {
            let values = v.split_once("; ").map_or("", |x| x.1).split('|').map(String::from).collect();
            (k.clone(), values)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::gb_roms_dir;

    #[test]
    fn test_native_cores_gambatte_and_sameboy() {
        let rom = gb_roms_dir().join("REVOLATION_DEMO.gb");
        eprintln!("[TEST] rom={}", rom.display());
        if !rom.exists() {
            return eprintln!("[TEST] ignoré : ROM de démonstration absente");
        }

        for name in ["gambatte", "sameboy"] {
            let dll = crate::platform::core_file(name);
            eprintln!("[TEST] loading {}", dll.display());
            assert!(dll.exists(), "DLL absente: {}", dll.display());
            let mut core = LibretroCore::load(&dll, &rom).expect("Chargement core KO");
            eprintln!("[TEST] loaded {} sr={} fps={}", core.core_name, core.sample_rate, core.fps);
            let mut audio_samples = 0usize;
            for i in 0..30 {
                let pcm = core.step_frame(true, true);
                audio_samples += pcm.as_ref().map_or(0, |p| p.len());
                if i == 0 {
                    eprintln!("[TEST] frame 0 OK");
                }
            }
            let (w, h, rgba) = core.copy_frame_rgba(None);
            eprintln!("[TEST] copy_frame {}x{}", w, h);
            assert_eq!((w, h), (160, 144));
            assert_eq!(rgba.len(), 160 * 144 * 4);
            let wram = core.read_wram();
            assert!(!wram.is_empty());
            assert!(audio_samples > 0, "Aucun sample audio genere!");
        }
    }

    /// `CORE_ROM`, `CORE_CONSOLE`, `CORE_DLL` et `CORE_OUT` : fait tourner un programme et enregistre des images.
    #[test]
    #[ignore]
    fn runs_rom() {
        let var = |k: &str| std::env::var(k).ok();
        let (rom, cid) = (var("CORE_ROM").unwrap(), var("CORE_CONSOLE").unwrap());
        let opts: Vec<(String, String)> = var("CORE_OPTS")
            .map(|s| s.split(';').filter_map(|p| p.split_once('=')).map(|(a, b)| (a.into(), b.into())).collect())
            .unwrap_or_default();
        let opts: Vec<(&str, String)> = opts.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
        let dll = crate::platform::core_file(&var("CORE_DLL").unwrap());
        let t0 = Instant::now();
        let mut core = LibretroCore::load_for_console(&dll, Path::new(&rom), &cid, &opts).expect("chargement");
        eprintln!("chargé en {:?} : {} fps={} sr={}", t0.elapsed(), core.core_name, core.fps, core.sample_rate);
        let hold: u16 = var("CORE_HOLD").and_then(|v| v.parse().ok()).unwrap_or(0);
        // `CORE_KEYS=étape:touches,…` : change les touches au fil de l'essai.
        let keys: Vec<(i32, u16)> = var("CORE_KEYS")
            .map(|s| s.split(',').filter_map(|p| p.split_once(':')).map(|(a, b)| (a.parse().unwrap(), b.parse().unwrap())).collect())
            .unwrap_or_default();
        let frames: u32 = var("CORE_FRAMES").and_then(|v| v.parse().ok()).unwrap_or(120);
        // Reprend une partie enregistrée par un essai précédent (`CORE_SAVE`).
        if let Some(state) = var("CORE_LOAD").and_then(|p| fs::read(p).ok()) {
            for _ in 0..60 {
                core.step_frame(false, false);
            }
            eprintln!("état repris : {}", core.unserialize_ram(&state));
        }
        let first: i32 = if var("CORE_LOAD").is_some() { 1 } else { 3 }; // première étape où l'on appuie
        for step in 0..var("CORE_STEPS").and_then(|v| v.parse().ok()).unwrap_or(6) {
            let (t1, mut pcm, mut run, mut worst) = (Instant::now(), 0, 0.0, 0.0f64);
            let (mut a_zero, mut a_min, mut a_max, mut a_jumps) = (0u32, usize::MAX, 0usize, 0u32);
            let mut prev_lr = (0i32, 0i32);
            let mut wav_all: Vec<i16> = Vec::new();
            let dump_wav = var("CORE_WAV").is_some();
            let hold = keys.iter().rev().find(|(s, _)| *s <= step).map_or(hold, |k| k.1);
            let pad = if step >= first { PadInput { bits: hold, sticks: [20000, -20000, -10000, 10000], ..Default::default() } } else { PadInput::default() };
            // `CORE_TOUCH=x:y,…` : pointeur (−100 à 100), une position par étape.
            let at = var("CORE_TOUCH").and_then(|v| v.split(',').nth(step as usize).and_then(|p| p.split_once(':')).map(|(x, y)| (x.parse::<i16>().unwrap() * 327, y.parse::<i16>().unwrap() * 327)));
            for n in 0..frames {
                if var("CORE_REALTIME").is_some() {
                    std::thread::sleep(Duration::from_millis(16));
                }
                core.set_pad(PadInput { touch: at, ..if n / 20 % 2 == 0 { pad } else { PadInput::default() } }); // appuis répétés
                if let Some(p) = core.step_frame(true, false) {
                    pcm += p.len();
                    if p.is_empty() {
                        a_zero += 1;
                    } else {
                        a_min = a_min.min(p.len());
                        a_max = a_max.max(p.len());
                        if let Some((&l, &r)) = p.first().zip(p.get(1)) {
                            if (l as i32 - prev_lr.0).abs() > 6000 || (r as i32 - prev_lr.1).abs() > 6000 {
                                a_jumps += 1;
                            }
                        }
                        if p.len() >= 2 {
                            prev_lr = (p[p.len() - 2] as i32, p[p.len() - 1] as i32);
                        }
                        if dump_wav {
                            wav_all.extend_from_slice(&p);
                        }
                    }
                }
                run += core.run_ms;
                worst = worst.max(core.last_frame_ms);
            }
            if a_min == usize::MAX {
                a_min = 0;
            }
            let (w, h, rgba) = core.copy_frame_rgba(None);
            let lit = rgba.chunks(4).filter(|p| p[0] as u32 + p[1] as u32 + p[2] as u32 > 30).count();
            eprintln!("étape {step} : {w}x{h} {:.1} ms/image (moteur {:.1}, pire {worst:.0}) {:.1} im/s sr={} son={pcm} (zeros={a_zero} min={a_min} max={a_max} jumps={a_jumps}) pixels allumés={lit}", t1.elapsed().as_secs_f64() * 1000.0 / frames as f64, run / frames as f64, core.fps, core.sample_rate);
            if dump_wav && !wav_all.is_empty() {
                let path = format!("{}{step}.wav", var("CORE_OUT").unwrap());
                let bytes: Vec<u8> = wav_all.iter().flat_map(|s| s.to_le_bytes()).collect();
                let mut hdr = Vec::with_capacity(44 + bytes.len());
                let sr = core.sample_rate.round() as u32;
                let data_len = bytes.len() as u32;
                hdr.extend_from_slice(b"RIFF");
                hdr.extend_from_slice(&(36 + data_len).to_le_bytes());
                hdr.extend_from_slice(b"WAVEfmt ");
                hdr.extend_from_slice(&16u32.to_le_bytes());
                hdr.extend_from_slice(&1u16.to_le_bytes());
                hdr.extend_from_slice(&2u16.to_le_bytes());
                hdr.extend_from_slice(&sr.to_le_bytes());
                hdr.extend_from_slice(&(sr * 4).to_le_bytes());
                hdr.extend_from_slice(&4u16.to_le_bytes());
                hdr.extend_from_slice(&16u16.to_le_bytes());
                hdr.extend_from_slice(b"data");
                hdr.extend_from_slice(&data_len.to_le_bytes());
                hdr.extend_from_slice(&bytes);
                let _ = fs::write(&path, hdr);
            }
            image::save_buffer(format!("{}{step}.png", var("CORE_OUT").unwrap()), &rgba, w as u32, h as u32, image::ColorType::Rgba8).unwrap();
        }
        if let (Some(p), Some(state)) = (var("CORE_SAVE"), core.serialize_ram()) {
            fs::write(p, state).unwrap();
        }
        eprintln!("journal : {}", LAST_CORE_LOG.lock().unwrap());
        drop(core);
        crate::platform::quit_now();
    }
}

#[cfg(test)]
mod dump {
    /// Liste les options d'un moteur : `CORE_DLL=nom python tools/build.py test dump_options -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn dump_options() {
        let mut v: Vec<_> = super::declared_options(&crate::platform::core_file(&std::env::var("CORE_DLL").unwrap())).into_iter().collect();
        v.sort();
        for (k, vals) in v {
            println!("OPT {k} = {}", vals.join(" | "));
        }
        crate::platform::quit_now();
    }
}
