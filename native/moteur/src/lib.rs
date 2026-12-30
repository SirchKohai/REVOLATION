//! Moteur REVOLATION : émulateurs maison présentés sous la forme d'un moteur Libretro, sans aucune dépendance.
#![allow(clippy::missing_safety_doc)]

pub mod apu;
pub mod gb;
pub mod gb_apu;
pub mod nes;
pub mod nes_apu;
pub mod nes_cart;
pub mod nes_ppu;
pub mod sms;
pub mod state;
pub mod z80;

use state::Stream;
use std::ffi::{c_char, c_void, CStr};
use std::sync::Mutex;

/// Boutons, dans l'ordre de Libretro.
pub mod pad {
    pub const B: u16 = 1 << 0;
    pub const SELECT: u16 = 1 << 2;
    pub const START: u16 = 1 << 3;
    pub const UP: u16 = 1 << 4;
    pub const DOWN: u16 = 1 << 5;
    pub const LEFT: u16 = 1 << 6;
    pub const RIGHT: u16 = 1 << 7;
    pub const A: u16 = 1 << 8;
}

pub const SAMPLE_RATE: u32 = 48_000;

pub trait Machine: Send {
    /// Avance d'une image ; ajoute le son (gauche, droite) à `audio`.
    fn run_frame(&mut self, pad: u16, audio: &mut Vec<i16>);
    fn frame(&self) -> &[u32];
    fn size(&self) -> (u32, u32);
    fn aspect(&self) -> f32;
    fn fps(&self) -> f64;
    fn reset(&mut self);
    fn save_ram(&mut self) -> &mut [u8];
    fn work_ram(&mut self) -> &mut [u8];
    fn sync(&mut self, s: &mut Stream);
}

/// Choisit la console d'après l'extension du fichier et son contenu.
pub fn open(rom: &[u8], ext: &str) -> Option<Box<dyn Machine>> {
    match ext {
        "nes" => nes::Nes::new(rom).map(|m| Box::new(m) as Box<dyn Machine>),
        "sms" | "gg" => Some(Box::new(sms::Sms::new(rom, ext == "gg"))),
        "gb" | "gbc" => gb::Gb::new(rom).map(|m| Box::new(m) as Box<dyn Machine>),
        _ => None,
    }
}

type Env = unsafe extern "C" fn(u32, *mut c_void) -> bool;
type Video = unsafe extern "C" fn(*const c_void, u32, u32, usize);
type AudioBatch = unsafe extern "C" fn(*const i16, usize) -> usize;
type Poll = unsafe extern "C" fn();
type Input = unsafe extern "C" fn(u32, u32, u32, u32) -> i16;

struct Core {
    env: Option<Env>,
    video: Option<Video>,
    audio: Option<AudioBatch>,
    poll: Option<Poll>,
    input: Option<Input>,
    machine: Option<Box<dyn Machine>>,
    sound: Vec<i16>,
    state: Vec<u8>,
}

static CORE: Mutex<Core> =
    Mutex::new(Core { env: None, video: None, audio: None, poll: None, input: None, machine: None, sound: Vec::new(), state: Vec::new() });

fn core() -> std::sync::MutexGuard<'static, Core> {
    CORE.lock().unwrap_or_else(|e| e.into_inner())
}

#[repr(C)]
pub struct SystemInfo {
    name: *const c_char,
    version: *const c_char,
    extensions: *const c_char,
    need_fullpath: bool,
    block_extract: bool,
}

#[repr(C)]
pub struct AvInfo {
    base_width: u32,
    base_height: u32,
    max_width: u32,
    max_height: u32,
    aspect: f32,
    fps: f64,
    sample_rate: f64,
}

#[repr(C)]
pub struct GameInfo {
    path: *const c_char,
    data: *const c_void,
    size: usize,
    meta: *const c_char,
}

#[no_mangle]
pub extern "C" fn retro_api_version() -> u32 {
    1
}
#[no_mangle]
pub extern "C" fn retro_init() {}
#[no_mangle]
pub extern "C" fn retro_deinit() {
    core().machine = None;
}
#[no_mangle]
pub extern "C" fn retro_set_environment(cb: Env) {
    core().env = Some(cb);
}
#[no_mangle]
pub extern "C" fn retro_set_video_refresh(cb: Video) {
    core().video = Some(cb);
}
#[no_mangle]
pub extern "C" fn retro_set_audio_sample(_: *const c_void) {}
#[no_mangle]
pub extern "C" fn retro_set_audio_sample_batch(cb: AudioBatch) {
    core().audio = Some(cb);
}
#[no_mangle]
pub extern "C" fn retro_set_input_poll(cb: Poll) {
    core().poll = Some(cb);
}
#[no_mangle]
pub extern "C" fn retro_set_input_state(cb: Input) {
    core().input = Some(cb);
}
#[no_mangle]
pub extern "C" fn retro_set_controller_port_device(_: u32, _: u32) {}
#[no_mangle]
pub extern "C" fn retro_cheat_reset() {}
#[no_mangle]
pub extern "C" fn retro_cheat_set(_: u32, _: bool, _: *const c_char) {}
#[no_mangle]
pub extern "C" fn retro_get_region() -> u32 {
    0
}
#[no_mangle]
pub extern "C" fn retro_load_game_special(_: u32, _: *const GameInfo, _: usize) -> bool {
    false
}

#[no_mangle]
pub unsafe extern "C" fn retro_get_system_info(info: *mut SystemInfo) {
    *info = SystemInfo {
        name: c"REVOLATION".as_ptr(),
        version: c"0.5.0".as_ptr(),
        extensions: c"gb|gbc|nes|sms|gg".as_ptr(),
        need_fullpath: false,
        block_extract: false,
    };
}

#[no_mangle]
pub unsafe extern "C" fn retro_get_system_av_info(info: *mut AvInfo) {
    let c = core();
    let Some(m) = c.machine.as_ref() else { return };
    let (w, h) = m.size();
    *info = AvInfo {
        base_width: w,
        base_height: h,
        max_width: 256,
        max_height: 240,
        aspect: m.aspect(),
        fps: m.fps(),
        sample_rate: SAMPLE_RATE as f64,
    };
}

#[no_mangle]
pub unsafe extern "C" fn retro_load_game(game: *const GameInfo) -> bool {
    let Some(g) = game.as_ref().filter(|g| !g.data.is_null() && !g.path.is_null()) else { return false };
    let rom = std::slice::from_raw_parts(g.data as *const u8, g.size);
    let path = CStr::from_ptr(g.path).to_string_lossy().to_ascii_lowercase();
    let machine = open(rom, path.rsplit('.').next().unwrap_or(""));
    let mut c = core();
    c.machine = machine;
    if let (Some(env), true) = (c.env, c.machine.is_some()) {
        drop(c);
        let mut format = 1u32; // XRGB8888
        env(10, &mut format as *mut u32 as *mut c_void);
        return true;
    }
    false
}

#[no_mangle]
pub extern "C" fn retro_unload_game() {
    core().machine = None;
}

#[no_mangle]
pub extern "C" fn retro_reset() {
    if let Some(m) = core().machine.as_mut() {
        m.reset();
    }
}

#[no_mangle]
pub unsafe extern "C" fn retro_run() {
    let mut guard = core();
    let c = &mut *guard;
    if let Some(poll) = c.poll {
        poll();
    }
    let buttons = c.input.map_or(0, |f| (0..12).filter(|&id| f(0, 1, 0, id) != 0).fold(0u16, |b, id| b | 1 << id));
    let Some(m) = c.machine.as_mut() else { return };
    c.sound.clear();
    m.run_frame(buttons, &mut c.sound);
    let (w, h) = m.size();
    if let Some(video) = c.video {
        video(m.frame().as_ptr() as *const c_void, w, h, w as usize * 4);
    }
    if let Some(audio) = c.audio {
        audio(c.sound.as_ptr(), c.sound.len() / 2);
    }
}

#[no_mangle]
pub extern "C" fn retro_serialize_size() -> usize {
    let mut g = core();
    let c = &mut *g;
    let Some(m) = c.machine.as_mut() else { return 0 };
    c.state.clear();
    m.sync(&mut Stream::saving(&mut c.state));
    c.state.len()
}

#[no_mangle]
pub unsafe extern "C" fn retro_serialize(data: *mut c_void, size: usize) -> bool {
    let len = retro_serialize_size();
    if len == 0 || size < len {
        return false;
    }
    std::ptr::copy_nonoverlapping(core().state.as_ptr(), data as *mut u8, len);
    true
}

#[no_mangle]
pub unsafe extern "C" fn retro_unserialize(data: *const c_void, size: usize) -> bool {
    // Un état d'un autre moteur ou d'une autre version n'a pas la même taille : on le refuse.
    if size != retro_serialize_size() || size == 0 {
        return false;
    }
    let mut bytes = std::slice::from_raw_parts(data as *const u8, size).to_vec();
    if let Some(m) = core().machine.as_mut() {
        m.sync(&mut Stream::loading(&mut bytes));
    }
    true
}

fn memory(id: u32) -> (*mut c_void, usize) {
    let mut c = core();
    let Some(m) = c.machine.as_mut() else { return (std::ptr::null_mut(), 0) };
    let s = match id {
        0 => m.save_ram(),
        2 => m.work_ram(),
        _ => return (std::ptr::null_mut(), 0),
    };
    if s.is_empty() {
        return (std::ptr::null_mut(), 0);
    }
    (s.as_mut_ptr() as *mut c_void, s.len())
}

#[no_mangle]
pub extern "C" fn retro_get_memory_data(id: u32) -> *mut c_void {
    memory(id).0
}
#[no_mangle]
pub extern "C" fn retro_get_memory_size(id: u32) -> usize {
    memory(id).1
}
