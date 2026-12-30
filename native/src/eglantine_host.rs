//! Hébergement intégré d'Eglantine (Switch / Switch 2) dans REVOLATION :
//! - Capture vidéo native sans quitter REVOLATION (Windows.Graphics.Capture D3D11 piloté par FrameArrived + secours PrintWindow)
//! - Contrôleur virtuel CemuhookUDP (DSU v1) relayant clavier, manette, Stick gauche, Stick droit et tactile
//! - Mise en pause instantanée (suspension processus + coupure session audio WASAPI) et arrêt propre par Job Object

use crate::core::libretro::{
    PadInput, JOYPAD_A, JOYPAD_B, JOYPAD_DOWN, JOYPAD_L, JOYPAD_L2, JOYPAD_L3, JOYPAD_LEFT, JOYPAD_R, JOYPAD_R2,
    JOYPAD_R3, JOYPAD_RIGHT, JOYPAD_SELECT, JOYPAD_START, JOYPAD_UP, JOYPAD_X, JOYPAD_Y,
};
use std::net::{SocketAddr, UdpSocket};
use std::path::Path;
use std::process::Child;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const DSU_MAGIC_SERVER: u32 = 0x5355_5344; // "DSUS" little-endian
const DSU_PROTOCOL_VER: u16 = 1001;
const DSU_TYPE_VERSION: u32 = 0x0010_0000;
const DSU_TYPE_PORT_INFO: u32 = 0x0010_0001;
const DSU_TYPE_PAD_DATA: u32 = 0x0010_0002;
const DSU_SERVER_ID: u32 = 0x5245_564F; // "REVO"
const DSU_MAC: [u8; 6] = [0x52, 0x45, 0x56, 0x4F, 0x00, 0x01];

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct DsuPadState {
    pub buttons: u16,
    pub lx: u8,
    pub ly: u8,
    pub rx: u8,
    pub ry: u8,
    pub touch: Option<(u16, u16)>,
}

impl Default for DsuPadState {
    fn default() -> Self {
        Self { buttons: 0, lx: 127, ly: 127, rx: 127, ry: 127, touch: None }
    }
}

fn stick_to_dsu(v: i16, invert_y: bool) -> u8 {
    let f = (v as f32 / 32767.0).clamp(-1.0, 1.0);
    let signed = if invert_y { -f } else { f };
    (127.0 + signed * 127.0).round().clamp(0.0, 254.0) as u8
}

/// Convertit un `PadInput` REVOLATION vers l'état DSU attendu par `UDPClient` d'Eglantine.
pub fn pad_to_dsu(pad: &PadInput) -> DsuPadState {
    const MAP: &[(u32, u16)] = &[
        (JOYPAD_SELECT, 0x0001), // Share -> Minus
        (JOYPAD_L3, 0x0002),     // L3
        (JOYPAD_R3, 0x0004),     // R3
        (JOYPAD_START, 0x0008),  // Options -> Plus
        (JOYPAD_UP, 0x0010),     // DUp
        (JOYPAD_RIGHT, 0x0020),  // DRight
        (JOYPAD_DOWN, 0x0040),   // DDown
        (JOYPAD_LEFT, 0x0080),   // DLeft
        (JOYPAD_L2, 0x0100),     // ZL
        (JOYPAD_R2, 0x0200),     // ZR
        (JOYPAD_L, 0x0400),      // L
        (JOYPAD_R, 0x0800),      // R
        (JOYPAD_X, 0x1000),      // Triangle -> X
        (JOYPAD_A, 0x2000),      // Circle -> A
        (JOYPAD_B, 0x4000),      // Cross -> B
        (JOYPAD_Y, 0x8000),      // Square -> Y
    ];
    let mut buttons = 0u16;
    for &(libretro_id, dsu_bit) in MAP {
        if pad.bits & (1 << libretro_id) != 0 {
            buttons |= dsu_bit;
        }
    }
    let touch = pad.touch.map(|(tx, ty)| {
        let nx = ((tx as f32 / 32700.0 + 1.0) * 0.5).clamp(0.0, 1.0);
        let ny = ((ty as f32 / 32700.0 + 1.0) * 0.5).clamp(0.0, 1.0);
        // Plage touch_device par défaut d'Eglantine : [100..1800] x [50..850].
        let px = (100.0 + nx * 1700.0).round() as u16;
        let py = (50.0 + ny * 800.0).round() as u16;
        (px, py)
    });
    DsuPadState {
        buttons,
        lx: stick_to_dsu(pad.sticks[0], false),
        ly: stick_to_dsu(pad.sticks[1], true),
        rx: stick_to_dsu(pad.sticks[2], false),
        ry: stick_to_dsu(pad.sticks[3], true),
        touch,
    }
}

fn crc32_ieee(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in bytes {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn build_dsu_packet(pkt_type: u32, payload: &[u8]) -> Vec<u8> {
    let mut buf = Vec::with_capacity(20 + payload.len());
    buf.extend_from_slice(&DSU_MAGIC_SERVER.to_le_bytes());
    buf.extend_from_slice(&DSU_PROTOCOL_VER.to_le_bytes());
    buf.extend_from_slice(&((payload.len() + 4) as u16).to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&DSU_SERVER_ID.to_le_bytes());
    buf.extend_from_slice(&pkt_type.to_le_bytes());
    buf.extend_from_slice(payload);
    let crc = crc32_ieee(&buf);
    buf[8..12].copy_from_slice(&crc.to_le_bytes());
    buf
}

fn port_info_bytes(slot: u8) -> [u8; 12] {
    if slot == 0 {
        [0, 2, 2, 1, DSU_MAC[0], DSU_MAC[1], DSU_MAC[2], DSU_MAC[3], DSU_MAC[4], DSU_MAC[5], 5, 1]
    } else {
        [slot, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
    }
}

fn pad_data_packet(state: DsuPadState, counter: u32, timestamp_us: u64) -> Vec<u8> {
    let mut p = [0u8; 80];
    p[..12].copy_from_slice(&port_info_bytes(0));
    p[12..16].copy_from_slice(&counter.to_le_bytes());
    p[16..18].copy_from_slice(&state.buttons.to_le_bytes());
    p[20] = state.lx;
    p[21] = state.ly;
    p[22] = state.rx;
    p[23] = state.ry;
    // Boutons analogiques correspondants (L1/R1/L2/R2 + flèches + façade).
    let analog_bits: &[(usize, u16)] = &[
        (24, 0x0080), (25, 0x0040), (26, 0x0020), (27, 0x0010),
        (28, 0x8000), (29, 0x4000), (30, 0x2000), (31, 0x1000),
        (32, 0x0800), (33, 0x0400), (34, 0x0200), (35, 0x0100),
    ];
    for &(idx, mask) in analog_bits {
        if state.buttons & mask != 0 {
            p[idx] = 255;
        }
    }
    if let Some((tx, ty)) = state.touch {
        p[36] = 1;
        p[37] = 1;
        p[38..40].copy_from_slice(&tx.to_le_bytes());
        p[40..42].copy_from_slice(&ty.to_le_bytes());
    }
    p[48..56].copy_from_slice(&timestamp_us.to_le_bytes());
    p[60..64].copy_from_slice(&(-1.0f32).to_le_bytes());
    build_dsu_packet(DSU_TYPE_PAD_DATA, &p)
}

#[derive(Default)]
pub struct CapturedFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub seq: u64,
}

#[cfg(not(target_os = "android"))]
pub struct Session {
    child: Child,
    stop: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    audio_muted: Arc<AtomicBool>,
    audio_vol_bits: Arc<std::sync::atomic::AtomicU32>,
    pad_state: Arc<Mutex<DsuPadState>>,
    latest_frame: Arc<Mutex<(CapturedFrame, bool)>>,
    last_frame_seq: u64,
    was_paused: bool,
    frame_signal: Arc<(Mutex<bool>, Condvar)>,
    udp_thread: Option<JoinHandle<()>>,
    capture_thread: Option<JoinHandle<()>>,
    #[cfg(windows)]
    win_handles: platform_win::ProcessHandles,
}

#[cfg(not(target_os = "android"))]
impl Session {
    pub fn launch(
        engine: crate::eglantine::SwitchEngine,
        rom: &Path,
        language_id: &str,
        docked: bool,
        res_setup: &str,
        muted: bool,
        volume: f32,
        audio_device: &str,
        repaint: impl Fn() + Send + 'static,
    ) -> Result<Self, String> {
        let udp_sock = UdpSocket::bind("127.0.0.1:0").map_err(|e| format!("Socket manette UDP impossible : {e}"))?;
        let udp_port = udp_sock.local_addr().map_err(|e| e.to_string())?.port();
        let _ = udp_sock.set_read_timeout(Some(Duration::from_millis(8)));

        let vol_pct = if muted { 0 } else { (volume * 100.0).round().clamp(0.0, 100.0) as u8 };
        crate::eglantine::sync_config_with_options(engine, language_id, docked, res_setup, vol_pct, audio_device, Some(udp_port));

        let child = crate::eglantine::spawn_embedded_process(engine, rom)?;
        let pid = child.id();

        #[cfg(windows)]
        let win_handles = platform_win::attach_process(&child);

        let max_capture_w: i32 = if res_setup.parse::<u32>().unwrap_or(3) > 3 { 1920 } else { 1280 };
        let stop = Arc::new(AtomicBool::new(false));
        let paused = Arc::new(AtomicBool::new(false));
        let audio_muted = Arc::new(AtomicBool::new(muted));
        let audio_vol_bits = Arc::new(std::sync::atomic::AtomicU32::new(volume.clamp(0.0, 1.0).to_bits()));
        let pad_state = Arc::new(Mutex::new(DsuPadState::default()));
        let latest_frame = Arc::new(Mutex::new((CapturedFrame::default(), false)));
        let frame_signal = Arc::new((Mutex::new(false), Condvar::new()));

        let udp_thread = {
            let stop = Arc::clone(&stop);
            let paused = Arc::clone(&paused);
            let pad_state = Arc::clone(&pad_state);
            thread::Builder::new()
                .name("eglantine_udp".into())
                .spawn(move || run_udp_server(udp_sock, stop, paused, pad_state))
                .ok()
        };

        let capture_thread = {
            let stop = Arc::clone(&stop);
            let paused = Arc::clone(&paused);
            let audio_muted = Arc::clone(&audio_muted);
            let audio_vol_bits = Arc::clone(&audio_vol_bits);
            let latest_frame = Arc::clone(&latest_frame);
            let frame_signal = Arc::clone(&frame_signal);
            thread::Builder::new()
                .name("eglantine_capture".into())
                .spawn(move || {
                    #[cfg(windows)]
                    platform_win::capture_loop(
                        pid,
                        max_capture_w,
                        stop,
                        paused,
                        audio_muted,
                        audio_vol_bits,
                        latest_frame,
                        frame_signal,
                        repaint,
                    );
                    #[cfg(not(windows))]
                    let _ = (pid, max_capture_w, stop, paused, audio_muted, audio_vol_bits, latest_frame, frame_signal, repaint);
                })
                .ok()
        };

        Ok(Self {
            child,
            stop,
            paused,
            audio_muted,
            audio_vol_bits,
            pad_state,
            latest_frame,
            last_frame_seq: 0,
            was_paused: false,
            frame_signal,
            udp_thread,
            capture_thread,
            #[cfg(windows)]
            win_handles,
        })
    }

    pub fn send_pad(&mut self, pad: &PadInput) {
        let next = pad_to_dsu(pad);
        if let Ok(mut g) = self.pad_state.lock() {
            *g = next;
        }
    }

    pub fn set_paused(&mut self, pause: bool) {
        if pause == self.was_paused {
            return;
        }
        self.was_paused = pause;
        self.paused.store(pause, Ordering::Release);
        #[cfg(windows)]
        {
            if pause {
                if let Ok(mut g) = self.pad_state.lock() {
                    *g = DsuPadState::default();
                }
                platform_win::set_process_audio(self.child.id(), true, 0.0);
                self.win_handles.suspend();
            } else {
                self.win_handles.resume();
                let muted = self.audio_muted.load(Ordering::Acquire);
                let vol = f32::from_bits(self.audio_vol_bits.load(Ordering::Acquire));
                platform_win::set_process_audio(self.child.id(), muted, vol);
            }
        }
    }

    pub fn set_audio(&mut self, muted: bool, volume: f32) {
        self.audio_muted.store(muted, Ordering::Release);
        self.audio_vol_bits.store(volume.clamp(0.0, 1.0).to_bits(), Ordering::Release);
    }

    /// Récupère la dernière image capturée en réutilisant le tampon `dst` (zéro allocation par image).
    pub fn take_frame(&mut self, dst: &mut Vec<u8>) -> Option<(u32, u32)> {
        let Ok(mut g) = self.latest_frame.lock() else { return None };
        if !g.1 || g.0.seq == self.last_frame_seq || g.0.width == 0 || g.0.height == 0 {
            return None;
        }
        g.1 = false;
        self.last_frame_seq = g.0.seq;
        std::mem::swap(&mut g.0.rgba, dst);
        Some((g.0.width, g.0.height))
    }

    pub fn try_wait_code(&mut self) -> Option<(bool, Option<i32>)> {
        self.child.try_wait().ok().flatten().map(|s| (s.success(), s.code()))
    }
}

#[cfg(not(target_os = "android"))]
impl Drop for Session {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.paused.store(false, Ordering::Release);
        #[cfg(windows)]
        self.win_handles.resume();
        let (lock, cv) = &*self.frame_signal;
        if let Ok(mut g) = lock.lock() {
            *g = true;
            cv.notify_all();
        }
        // Arrête la capture WGC avant de tuer le processus enfant (évite tout blocage WinRT sur HWND détruit).
        if let Some(t) = self.capture_thread.take() {
            let _ = t.join();
        }
        if let Some(t) = self.udp_thread.take() {
            let _ = t.join();
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn run_udp_server(
    sock: UdpSocket,
    stop: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    pad_state: Arc<Mutex<DsuPadState>>,
) {
    let start = Instant::now();
    let mut rx = [0u8; 128];
    let mut peer: Option<SocketAddr> = None;
    let mut counter: u32 = 0;
    let mut last_state = DsuPadState::default();
    let mut last_send = Instant::now();

    while !stop.load(Ordering::Acquire) {
        match sock.recv_from(&mut rx) {
            Ok((n, src)) if n >= 20 && &rx[0..4] == b"DSUC" => {
                peer = Some(src);
                let pkt_type = u32::from_le_bytes([rx[16], rx[17], rx[18], rx[19]]);
                match pkt_type {
                    DSU_TYPE_VERSION => {
                        let pkt = build_dsu_packet(DSU_TYPE_VERSION, &DSU_PROTOCOL_VER.to_le_bytes());
                        let _ = sock.send_to(&pkt, src);
                    }
                    DSU_TYPE_PORT_INFO => {
                        let count = if n >= 24 { u32::from_le_bytes([rx[20], rx[21], rx[22], rx[23]]).min(4) } else { 1 };
                        for i in 0..count as usize {
                            let slot = if n > 24 + i { rx[24 + i] } else { i as u8 };
                            let pkt = build_dsu_packet(DSU_TYPE_PORT_INFO, &port_info_bytes(slot));
                            let _ = sock.send_to(&pkt, src);
                        }
                    }
                    DSU_TYPE_PAD_DATA => {
                        let st = if paused.load(Ordering::Acquire) {
                            DsuPadState::default()
                        } else {
                            *pad_state.lock().unwrap_or_else(|e| e.into_inner())
                        };
                        counter = counter.wrapping_add(1);
                        let pkt = pad_data_packet(st, counter, start.elapsed().as_micros() as u64);
                        let _ = sock.send_to(&pkt, src);
                        last_state = st;
                        last_send = Instant::now();
                    }
                    _ => {}
                }
            }
            _ => {}
        }

        let Some(dst) = peer else { continue };
        let st = if paused.load(Ordering::Acquire) {
            DsuPadState::default()
        } else {
            *pad_state.lock().unwrap_or_else(|e| e.into_inner())
        };
        if st != last_state || last_send.elapsed() >= Duration::from_millis(8) {
            counter = counter.wrapping_add(1);
            let pkt = pad_data_packet(st, counter, start.elapsed().as_micros() as u64);
            let _ = sock.send_to(&pkt, dst);
            last_state = st;
            last_send = Instant::now();
        }
    }
}

#[cfg(windows)]
mod platform_win {
    use super::CapturedFrame;
    use std::ffi::c_void;
    use std::os::windows::io::AsRawHandle;
    use std::process::Child;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::sync::{Arc, Condvar, Mutex};
    use std::thread;
    use std::time::{Duration, Instant};
    use windows::core::{BOOL, Interface, HSTRING};
    use windows::Foundation::TypedEventHandler;
    use windows::Graphics::Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession};
    use windows::Graphics::DirectX::DirectXPixelFormat;
    use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
    use windows::Graphics::SizeInt32;
    use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, RECT};
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
    use windows::Win32::Graphics::Direct3D11::{
        D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Resource, ID3D11Texture2D, D3D11_CPU_ACCESS_READ,
        D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_READ, D3D11_SDK_VERSION,
        D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
    };
    use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_TRANSITIONS_FORCEDISABLED};
    use windows::Win32::Graphics::Dxgi::IDXGIDevice;
    use windows::Win32::Graphics::Gdi::{
        BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC,
        SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
    };
    use windows::Win32::Media::Audio::{
        eMultimedia, eRender, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator, ISimpleAudioVolume,
        MMDeviceEnumerator,
    };
    use windows::Win32::Media::{timeBeginPeriod, timeEndPeriod};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED};
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    use windows::Win32::System::WinRT::Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess};
    use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
    use windows::Win32::System::WinRT::{RoGetActivationFactory, RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, GetWindow, GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, IsIconic,
        IsWindow, IsWindowVisible, SetWindowLongW, SetWindowPos, ShowWindow, GWL_EXSTYLE, GWL_STYLE, GW_HWNDNEXT,
        SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SW_SHOWNOACTIVATE, WS_CAPTION, WS_EX_APPWINDOW,
        WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU,
        WS_THICKFRAME,
    };

    #[link(name = "ntdll")]
    extern "system" {
        fn NtSuspendProcess(process_handle: *mut c_void) -> i32;
        fn NtResumeProcess(process_handle: *mut c_void) -> i32;
    }

    extern "system" {
        fn PrintWindow(hwnd: HWND, hdc: windows::Win32::Graphics::Gdi::HDC, n_flags: u32) -> BOOL;
    }

    struct HiResTimerGuard;

    impl HiResTimerGuard {
        fn new() -> Self {
            unsafe { timeBeginPeriod(1) };
            Self
        }
    }

    impl Drop for HiResTimerGuard {
        fn drop(&mut self) {
            unsafe { timeEndPeriod(1) };
        }
    }

    pub struct ProcessHandles {
        job: HANDLE,
        proc_raw: usize,
        suspended: bool,
    }

    impl ProcessHandles {
        pub fn suspend(&mut self) {
            if !self.suspended && self.proc_raw != 0 {
                unsafe { NtSuspendProcess(self.proc_raw as *mut c_void) };
                self.suspended = true;
            }
        }

        pub fn resume(&mut self) {
            if self.suspended && self.proc_raw != 0 {
                unsafe { NtResumeProcess(self.proc_raw as *mut c_void) };
                self.suspended = false;
            }
        }
    }

    impl Drop for ProcessHandles {
        fn drop(&mut self) {
            self.resume();
            unsafe {
                if !self.job.is_invalid() && !self.job.0.is_null() {
                    let _ = CloseHandle(self.job);
                }
            }
        }
    }

    pub fn attach_process(child: &Child) -> ProcessHandles {
        let proc_raw = child.as_raw_handle() as usize;
        let mut job = HANDLE::default();
        unsafe {
            if let Ok(j) = CreateJobObjectW(None, None) {
                let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                if SetInformationJobObject(
                    j,
                    JobObjectExtendedLimitInformation,
                    &info as *const _ as *const c_void,
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                )
                .is_ok()
                {
                    let _ = AssignProcessToJobObject(j, HANDLE(proc_raw as *mut c_void));
                    job = j;
                } else {
                    let _ = CloseHandle(j);
                }
            }
        }
        ProcessHandles { job, proc_raw, suspended: false }
    }

    pub fn set_process_audio(pid: u32, muted: bool, volume: f32) {
        unsafe {
            let co = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            if let Ok(enumr) = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) {
                if let Ok(dev) = enumr.GetDefaultAudioEndpoint(eRender, eMultimedia) {
                    if let Ok(mgr) = dev.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) {
                        if let Ok(list) = mgr.GetSessionEnumerator() {
                            if let Ok(cnt) = list.GetCount() {
                                for i in 0..cnt {
                                    if let Ok(ctrl) = list.GetSession(i) {
                                        if let Ok(c2) = ctrl.cast::<IAudioSessionControl2>() {
                                            if c2.GetProcessId().ok() == Some(pid) {
                                                if let Ok(vol) = ctrl.cast::<ISimpleAudioVolume>() {
                                                    let _ = vol.SetMute(muted, std::ptr::null());
                                                    let _ = vol.SetMasterVolume(volume.clamp(0.0, 1.0), std::ptr::null());
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if co {
                CoUninitialize();
            }
        }
    }

    fn find_process_window(pid: u32) -> Option<HWND> {
        struct Search {
            pid: u32,
            found: HWND,
        }
        unsafe extern "system" fn cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let st = &mut *(lparam.0 as *mut Search);
            let mut w_pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut w_pid));
            if w_pid != st.pid {
                return BOOL(1);
            }
            let mut cls = [0u16; 64];
            let clen = GetClassNameW(hwnd, &mut cls) as usize;
            let cls_name = String::from_utf16_lossy(&cls[..clen]);
            // Eglantine crée la fenêtre `SDL_app` en mode caché (`EDEN_NX2_HIDE_WINDOW=2`),
            // tout en ignorant les fenêtres techniques (`NVOpenGLPbuffer`, IME).
            let is_render_win = cls_name == "SDL_app"
                || (IsWindowVisible(hwnd).as_bool() && !cls_name.contains("IME") && !cls_name.contains("Pbuffer"));
            if !is_render_win {
                return BOOL(1);
            }
            let mut r = RECT::default();
            if GetWindowRect(hwnd, &mut r).is_ok() && (r.right - r.left) >= 200 && (r.bottom - r.top) >= 150 {
                st.found = hwnd;
                return BOOL(0);
            }
            BOOL(1)
        }
        let mut s = Search { pid, found: HWND::default() };
        unsafe {
            let _ = EnumWindows(Some(cb), LPARAM(&mut s as *mut Search as isize));
        }
        (!s.found.0.is_null()).then_some(s.found)
    }

    fn style_and_place_behind(
        hwnd: HWND,
        rev_hwnd: HWND,
        max_capture_w: i32,
        initialized: &mut bool,
        last_rect: &mut [i32; 4],
        last_z_check: &mut Instant,
    ) {
        unsafe {
            if !IsWindow(Some(hwnd)).as_bool() {
                return;
            }
            let rev_ok = !rev_hwnd.0.is_null() && IsWindow(Some(rev_hwnd)).as_bool();
            let mut target_rect: Option<[i32; 4]> = None;
            if rev_ok && !IsIconic(rev_hwnd).as_bool() {
                let mut rev_r = RECT::default();
                if GetWindowRect(rev_hwnd, &mut rev_r).is_ok() {
                    let rw = (rev_r.right - rev_r.left).max(320);
                    let rh = (rev_r.bottom - rev_r.top).max(180);
                    let mut w = (rw - 8).clamp(320, max_capture_w);
                    let mut h = (w * 9 / 16).min((rh - 8).max(180));
                    w = (h * 16 / 9).max(320);
                    h = (w * 9 / 16).max(180);
                    let x = rev_r.left + (rw - w) / 2;
                    let y = rev_r.top + (rh - h) / 2;
                    target_rect = Some([x, y, w, h]);
                }
            }

            if !*initialized {
                let disable: i32 = 1;
                let _ = DwmSetWindowAttribute(hwnd, DWMWA_TRANSITIONS_FORCEDISABLED, &disable as *const _ as *const c_void, 4);
                let style = GetWindowLongW(hwnd, GWL_STYLE);
                let clean_style = (style
                    & !(WS_CAPTION.0 | WS_THICKFRAME.0 | WS_MINIMIZEBOX.0 | WS_MAXIMIZEBOX.0 | WS_SYSMENU.0) as i32)
                    | (WS_POPUP.0 as i32);
                SetWindowLongW(hwnd, GWL_STYLE, clean_style);
                let ex = GetWindowLongW(hwnd, GWL_EXSTYLE);
                let clean_ex = (ex & !(WS_EX_APPWINDOW.0 as i32))
                    | (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0 | WS_EX_TRANSPARENT.0) as i32;
                SetWindowLongW(hwnd, GWL_EXSTYLE, clean_ex);
                if let Some(next @ [x, y, w, h]) = target_rect {
                    let _ = SetWindowPos(hwnd, Some(rev_hwnd), x, y, w, h, SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_FRAMECHANGED);
                    *last_rect = next;
                    *last_z_check = Instant::now();
                }
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                *initialized = true;
                return;
            }

            if !IsWindowVisible(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }

            if let Some(next @ [x, y, w, h]) = target_rect {
                let moved = next != *last_rect;
                let need_z = if moved || last_z_check.elapsed() >= Duration::from_millis(250) {
                    *last_z_check = Instant::now();
                    moved || GetWindow(rev_hwnd, GW_HWNDNEXT).ok() != Some(hwnd)
                } else {
                    false
                };
                if moved || need_z {
                    let mut flags = SWP_NOACTIVATE | SWP_NOOWNERZORDER;
                    if moved {
                        flags |= SWP_FRAMECHANGED;
                        *last_rect = next;
                    }
                    let _ = SetWindowPos(hwnd, Some(rev_hwnd), x, y, w, h, flags);
                }
            }
        }
    }

    fn bgra_to_rgba(src: &[u8], pitch: usize, w: u32, h: u32, out: &mut Vec<u8>) {
        let uw = w as usize;
        let uh = h as usize;
        out.resize(uw * uh * 4, 255);
        for y in 0..uh {
            let row_src = &src[y * pitch..y * pitch + uw * 4];
            let row_dst = &mut out[y * uw * 4..(y + 1) * uw * 4];
            for (s, d) in row_src.chunks_exact(4).zip(row_dst.chunks_exact_mut(4)) {
                let px = u32::from_le_bytes([s[0], s[1], s[2], s[3]]);
                let rgba = 0xFF00_0000 | ((px & 0x00FF_0000) >> 16) | (px & 0x0000_FF00) | ((px & 0x0000_00FF) << 16);
                d.copy_from_slice(&rgba.to_le_bytes());
            }
        }
    }

    struct WgcCapturer {
        d3d_device: ID3D11Device,
        d3d_ctx: ID3D11DeviceContext,
        winrt_dev: IDirect3DDevice,
        _item: GraphicsCaptureItem,
        pool: Direct3D11CaptureFramePool,
        pool_size: SizeInt32,
        session: GraphicsCaptureSession,
        staging: Option<(u32, u32, ID3D11Texture2D)>,
        frame_signal: Arc<(Mutex<bool>, Condvar)>,
        arrived_token: Option<i64>,
    }

    impl WgcCapturer {
        fn new(hwnd: HWND, frame_signal: Arc<(Mutex<bool>, Condvar)>) -> Result<Self, ()> {
            unsafe {
                let mut d3d_device: Option<ID3D11Device> = None;
                let mut d3d_ctx: Option<ID3D11DeviceContext> = None;
                D3D11CreateDevice(
                    None,
                    D3D_DRIVER_TYPE_HARDWARE,
                    Default::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    None,
                    D3D11_SDK_VERSION,
                    Some(&mut d3d_device),
                    None,
                    Some(&mut d3d_ctx),
                )
                .map_err(|_| ())?;
                let d3d_device = d3d_device.ok_or(())?;
                let d3d_ctx = d3d_ctx.ok_or(())?;
                let dxgi_dev: IDXGIDevice = d3d_device.cast().map_err(|_| ())?;
                let insp = CreateDirect3D11DeviceFromDXGIDevice(&dxgi_dev).map_err(|_| ())?;
                let winrt_dev: IDirect3DDevice = insp.cast().map_err(|_| ())?;
                let interop: IGraphicsCaptureItemInterop =
                    RoGetActivationFactory(&HSTRING::from("Windows.Graphics.Capture.GraphicsCaptureItem")).map_err(|_| ())?;
                let item: GraphicsCaptureItem = interop.CreateForWindow(hwnd).map_err(|_| ())?;
                let sz = item.Size().map_err(|_| ())?;
                if sz.Width <= 0 || sz.Height <= 0 {
                    return Err(());
                }
                let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
                    &winrt_dev,
                    DirectXPixelFormat::B8G8R8A8UIntNormalized,
                    2,
                    sz,
                )
                .map_err(|_| ())?;

                let sig_cb = Arc::clone(&frame_signal);
                let arrived_token = pool
                    .FrameArrived(&TypedEventHandler::new(move |_, _| {
                        let (lock, cv) = &*sig_cb;
                        if let Ok(mut ready) = lock.lock() {
                            *ready = true;
                            cv.notify_one();
                        }
                        Ok(())
                    }))
                    .ok();

                let session = pool.CreateCaptureSession(&item).map_err(|_| ())?;
                let _ = session.SetIsBorderRequired(false);
                let _ = session.SetIsCursorCaptureEnabled(false);
                session.StartCapture().map_err(|_| ())?;
                Ok(Self {
                    d3d_device,
                    d3d_ctx,
                    winrt_dev,
                    _item: item,
                    pool,
                    pool_size: sz,
                    session,
                    staging: None,
                    frame_signal,
                    arrived_token,
                })
            }
        }

        fn wait_next(&self, timeout: Duration) {
            let (lock, cv) = &*self.frame_signal;
            if let Ok(mut guard) = lock.lock() {
                if !*guard {
                    if let Ok((g, _)) = cv.wait_timeout(guard, timeout) {
                        guard = g;
                    } else {
                        return;
                    }
                }
                *guard = false;
            }
        }

        fn grab(&mut self, scratch: &mut Vec<u8>) -> Option<(u32, u32)> {
            // Vide le pool pour ne garder que la toute dernière image prête (latence minimale).
            let mut latest = None;
            while let Ok(f) = self.pool.TryGetNextFrame() {
                latest = Some(f);
            }
            let frame = latest?;
            let size = frame.ContentSize().ok()?;
            if size.Width <= 0 || size.Height <= 0 {
                return None;
            }
            if size.Width != self.pool_size.Width || size.Height != self.pool_size.Height {
                let _ = self.pool.Recreate(&self.winrt_dev, DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, size);
                self.pool_size = size;
            }
            let w = size.Width as u32;
            let h = size.Height as u32;
            let surface = frame.Surface().ok()?;
            let access: IDirect3DDxgiInterfaceAccess = surface.cast().ok()?;
            let tex: ID3D11Texture2D = unsafe { access.GetInterface() }.ok()?;
            let mut desc = Default::default();
            unsafe { tex.GetDesc(&mut desc) };

            let recreate = self.staging.as_ref().is_none_or(|(sw, sh, _)| *sw != desc.Width || *sh != desc.Height);
            if recreate {
                let st_desc = D3D11_TEXTURE2D_DESC {
                    Width: desc.Width,
                    Height: desc.Height,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: desc.Format,
                    SampleDesc: desc.SampleDesc,
                    Usage: D3D11_USAGE_STAGING,
                    BindFlags: 0,
                    CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                    MiscFlags: 0,
                };
                let mut st_tex: Option<ID3D11Texture2D> = None;
                unsafe { self.d3d_device.CreateTexture2D(&st_desc, None, Some(&mut st_tex)) }.ok()?;
                self.staging = Some((desc.Width, desc.Height, st_tex?));
            }
            let (_, _, st_tex) = self.staging.as_ref()?;
            let cw = w.min(desc.Width);
            let ch = h.min(desc.Height);
            unsafe {
                let dst_res: ID3D11Resource = st_tex.cast().ok()?;
                let src_res: ID3D11Resource = tex.cast().ok()?;
                self.d3d_ctx.CopyResource(&dst_res, &src_res);
                let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                self.d3d_ctx.Map(&dst_res, 0, D3D11_MAP_READ, 0, Some(&mut mapped)).ok()?;
                let row_pitch = mapped.RowPitch as usize;
                let total_bytes = row_pitch * (ch as usize);
                let raw = std::slice::from_raw_parts(mapped.pData as *const u8, total_bytes);
                bgra_to_rgba(raw, row_pitch, cw, ch, scratch);
                self.d3d_ctx.Unmap(&dst_res, 0);
            }
            Some((cw, ch))
        }
    }

    impl Drop for WgcCapturer {
        fn drop(&mut self) {
            if let Some(tok) = self.arrived_token.take() {
                let _ = self.pool.RemoveFrameArrived(tok);
            }
            let _ = self.session.Close();
            let _ = self.pool.Close();
        }
    }

    fn print_window_grab(hwnd: HWND, scratch: &mut Vec<u8>) -> Option<(u32, u32)> {
        const PW_RENDERFULLCONTENT: u32 = 2;
        unsafe {
            let mut r = RECT::default();
            GetWindowRect(hwnd, &mut r).ok()?;
            let w = (r.right - r.left).max(0) as u32;
            let h = (r.bottom - r.top).max(0) as u32;
            if w < 16 || h < 16 {
                return None;
            }
            let scr_dc = GetDC(None);
            let mem_dc = CreateCompatibleDC(Some(scr_dc));
            let bmp = CreateCompatibleBitmap(scr_dc, w as i32, h as i32);
            let old = SelectObject(mem_dc, bmp.into());
            let ok = PrintWindow(hwnd, mem_dc, PW_RENDERFULLCONTENT).as_bool()
                || BitBlt(mem_dc, 0, 0, w as i32, h as i32, Some(scr_dc), r.left, r.top, windows::Win32::Graphics::Gdi::SRCCOPY).is_ok();
            let mut got = None;
            if ok {
                let mut bi = BITMAPINFO::default();
                bi.bmiHeader = BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w as i32,
                    biHeight: -(h as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                };
                let mut bgra = vec![0u8; (w * h * 4) as usize];
                if GetDIBits(mem_dc, bmp, 0, h, Some(bgra.as_mut_ptr() as *mut c_void), &mut bi, DIB_RGB_COLORS) > 0 {
                    bgra_to_rgba(&bgra, (w * 4) as usize, w, h, scratch);
                    got = Some((w, h));
                }
            }
            let _ = SelectObject(mem_dc, old);
            let _ = DeleteObject(bmp.into());
            let _ = DeleteDC(mem_dc);
            let _ = ReleaseDC(None, scr_dc);
            got
        }
    }

    pub fn capture_loop(
        pid: u32,
        max_capture_w: i32,
        stop: Arc<AtomicBool>,
        paused: Arc<AtomicBool>,
        audio_muted: Arc<AtomicBool>,
        audio_vol_bits: Arc<AtomicU32>,
        latest_frame: Arc<Mutex<(CapturedFrame, bool)>>,
        frame_signal: Arc<(Mutex<bool>, Condvar)>,
        repaint: impl Fn() + Send + 'static,
    ) {
        let _timer = HiResTimerGuard::new();
        let ro_ok = unsafe { RoInitialize(RO_INIT_MULTITHREADED).is_ok() };
        let start = Instant::now();
        let mut target_hwnd: Option<HWND> = None;
        let mut initialized = false;
        let mut last_rect = [0i32; 4];
        let mut last_z_check = Instant::now() - Duration::from_secs(1);
        let mut wgc: Option<WgcCapturer> = None;
        let mut wgc_attempts = 0u32;
        let mut scratch = Vec::new();
        let mut seq = 0u64;
        let mut last_audio_sync = Instant::now() - Duration::from_secs(5);
        let mut last_audio_state = (false, -1.0f32);

        while !stop.load(Ordering::Acquire) {
            if target_hwnd.is_none() {
                if let Some(hwnd) = find_process_window(pid) {
                    target_hwnd = Some(hwnd);
                } else {
                    if start.elapsed() > Duration::from_secs(15) {
                        break;
                    }
                    thread::sleep(Duration::from_millis(1));
                    continue;
                }
            }

            let hwnd = target_hwnd.unwrap();
            let rev_hwnd = HWND(crate::platform::main_window_raw() as *mut c_void);
            style_and_place_behind(hwnd, rev_hwnd, max_capture_w, &mut initialized, &mut last_rect, &mut last_z_check);

            if paused.load(Ordering::Acquire) {
                thread::sleep(Duration::from_millis(20));
                continue;
            }

            let cur_muted = audio_muted.load(Ordering::Acquire);
            let cur_vol = f32::from_bits(audio_vol_bits.load(Ordering::Acquire));
            if (cur_muted, cur_vol) != last_audio_state || last_audio_sync.elapsed() >= Duration::from_secs(2) {
                set_process_audio(pid, cur_muted, cur_vol);
                last_audio_state = (cur_muted, cur_vol);
                last_audio_sync = Instant::now();
            }

            if wgc.is_none() && wgc_attempts < 60 && unsafe { IsWindowVisible(hwnd).as_bool() } {
                wgc_attempts += 1;
                wgc = WgcCapturer::new(hwnd, Arc::clone(&frame_signal)).ok();
            }

            let got = match wgc.as_mut() {
                Some(cap) => cap.grab(&mut scratch),
                None => print_window_grab(hwnd, &mut scratch),
            };
            if let Some((w, h)) = got {
                seq += 1;
                if let Ok(mut g) = latest_frame.lock() {
                    g.0.width = w;
                    g.0.height = h;
                    std::mem::swap(&mut g.0.rgba, &mut scratch);
                    g.0.seq = seq;
                    g.1 = true;
                }
                repaint();
                if let Some(cap) = wgc.as_ref() {
                    cap.wait_next(Duration::from_millis(6));
                } else {
                    thread::sleep(Duration::from_millis(4));
                }
            } else if let Some(cap) = wgc.as_ref() {
                cap.wait_next(Duration::from_millis(6));
            } else {
                thread::sleep(Duration::from_millis(8));
            }
        }

        drop(wgc);
        if ro_ok {
            unsafe { RoUninitialize() };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pad_to_dsu_maps_face_buttons_arrows_and_dual_sticks() {
        let pad = PadInput {
            bits: (1 << JOYPAD_A) | (1 << JOYPAD_START) | (1 << JOYPAD_UP) | (1 << JOYPAD_L2),
            sticks: [-32767, -32767, 32767, 32767], // Gauche+Haut / Droite+Bas
            triggers: [0, 0],
            touch: Some((0, 0)),
        };
        let dsu = pad_to_dsu(&pad);
        assert_eq!(dsu.buttons, 0x2000 | 0x0008 | 0x0010 | 0x0100);
        assert_eq!((dsu.lx, dsu.ly), (0, 254));
        assert_eq!((dsu.rx, dsu.ry), (254, 0));
        assert_eq!(dsu.touch, Some((950, 450)));

        let pkt = pad_data_packet(dsu, 1, 123_456);
        assert_eq!(pkt.len(), 100);
        assert_eq!(&pkt[0..4], b"DSUS");
        let saved_crc = u32::from_le_bytes([pkt[8], pkt[9], pkt[10], pkt[11]]);
        let mut check = pkt.clone();
        check[8..12].fill(0);
        assert_eq!(saved_crc, crc32_ieee(&check));
    }

    #[test]
    #[ignore]
    #[cfg(not(target_os = "android"))]
    fn captures_real_eglantine_frames() {
        let Some(rom_env) = std::env::var_os("REVO_SWITCH2_TEST_ROM") else {
            return;
        };
        let rom = Path::new(&rom_env);
        if !rom.is_file() {
            return;
        }
        let mut sess = Session::launch(crate::eglantine::SwitchEngine::Eglantine, rom, "french", true, "3", true, 0.0, "", || {}).expect("launch eglantine");
        let mut buf = Vec::new();
        let start = Instant::now();
        let mut frames = 0usize;
        let mut non_black_frames = 0usize;
        let mut last_dims = (0u32, 0u32);
        while start.elapsed() < Duration::from_secs(12) && non_black_frames < 15 {
            if let Some((w, h)) = sess.take_frame(&mut buf) {
                frames += 1;
                last_dims = (w, h);
                let non_black = buf.chunks_exact(4).take(40_000).filter(|px| px[0] > 4 || px[1] > 4 || px[2] > 4).count();
                if non_black > 50 {
                    non_black_frames += 1;
                }
            }
            thread::sleep(Duration::from_millis(8));
        }
        eprintln!("Captured total={frames}, non_black={non_black_frames}, dims={last_dims:?}, elapsed={:.2}s", start.elapsed().as_secs_f32());
        let drop_start = Instant::now();
        drop(sess);
        let drop_ms = drop_start.elapsed().as_millis();
        eprintln!("Session dropped cleanly in {drop_ms} ms");
        assert!(frames > 0, "no frames captured at all");
        assert!(non_black_frames > 0, "all captured frames were black");
        assert!(drop_ms < 5000, "session drop hung: {drop_ms} ms");
    }
}
