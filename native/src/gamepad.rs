//! Manettes : SDL3 (Xbox, PlayStation, Switch, génériques) si sa bibliothèque est présente, sinon gilrs.
//!
//! Chaque bouton a un nom unique (« South », « LeftTrigger2 », « LeftStickX+ », « Bouton 12 »…) :
//! les réglages et les menus ne connaissent que ces noms.

#[cfg(not(target_os = "android"))]
use gilrs::{Axis, EventType, Gilrs};
#[cfg(not(target_os = "android"))]
use std::sync::mpsc::Receiver;

/// Au-delà de cette course, un stick ou une gâchette compte comme un bouton enfoncé.
const PRESS: f32 = 0.5;

#[derive(Default)]
pub struct Gamepads {
    pub connected: bool,
    /// Gauche x, y puis droit x, y ; de -1 à 1, le bas est positif.
    pub sticks: [f32; 4],
    /// Course des gâchettes gauche et droite, de 0 à 1.
    pub triggers: [f32; 2],
    /// Doigt sur le pavé tactile d'une manette PS4 ou PS5, de 0 à 1.
    pub finger: Option<[f32; 2]>,
    #[cfg(not(target_os = "android"))]
    sdl: Option<Receiver<sdl::Report>>,
    #[cfg(not(target_os = "android"))]
    gilrs: Option<Gilrs>,
}

#[cfg(not(target_os = "android"))]
impl Gamepads {
    pub fn new() -> Self {
        #[cfg(feature = "uitest")]
        if let Some(kind) = std::env::var("REVO_VPAD").ok().and_then(|v| v.parse().ok()) {
            virtual_pad::KIND.store(kind, std::sync::atomic::Ordering::Relaxed);
        }
        let sdl = sdl::start();
        let gilrs = if sdl.is_none() { Gilrs::new().ok() } else { None };
        Self { sdl, gilrs, ..Default::default() }
    }

    /// Boutons enfoncés (`true`) ou relâchés (`false`) depuis le dernier appel.
    pub fn poll(&mut self) -> Vec<(String, bool)> {
        let mut out = Vec::new();
        if let Some(rx) = &self.sdl {
            while let Ok(r) = rx.try_recv() {
                (self.connected, self.sticks) = (r.connected, r.analog.sticks);
                (self.triggers, self.finger) = (r.analog.triggers, r.analog.finger);
                out.extend(r.changes);
            }
        }
        let Some(gilrs) = self.gilrs.as_mut() else { return out };
        while let Some(ev) = gilrs.next_event() {
            use gilrs::Button::Unknown;
            match ev.event {
                // Un bouton non reconnu garde son numéro, sinon tous porteraient le même nom.
                EventType::ButtonPressed(Unknown, code) => out.push((format!("Bouton {}", code.into_u32()), true)),
                EventType::ButtonReleased(Unknown, code) => out.push((format!("Bouton {}", code.into_u32()), false)),
                EventType::ButtonPressed(b, _) => out.push((format!("{b:?}"), true)),
                EventType::ButtonReleased(b, _) => out.push((format!("{b:?}"), false)),
                EventType::AxisChanged(axis, val, code) => {
                    let name = match axis {
                        Axis::Unknown => format!("Axe {}", code.into_u32()),
                        a => format!("{a:?}"),
                    };
                    match axis {
                        Axis::LeftStickX => self.sticks[0] = val,
                        Axis::LeftStickY => self.sticks[1] = -val,
                        Axis::RightStickX => self.sticks[2] = val,
                        Axis::RightStickY => self.sticks[3] = -val,
                        _ => {}
                    }
                    out.push((format!("{name}+"), val > PRESS));
                    out.push((format!("{name}-"), val < -PRESS));
                }
                EventType::Disconnected => self.sticks = [0.0; 4],
                _ => {}
            }
        }
        self.connected = gilrs.gamepads().any(|(_, g)| g.is_connected());
        out
    }
}

#[cfg(target_os = "android")]
impl Gamepads {
    pub fn new() -> Self {
        Self::default()
    }

    /// Les boutons arrivent par l'activité Java (`android_input`).
    pub fn poll(&mut self) -> Vec<(String, bool)> {
        Vec::new()
    }
}

/// Valeur envoyée au moteur, avec une zone morte de 12 % rattrapée en douceur.
pub fn stick_value(x: f32, y: f32) -> [i16; 2] {
    const DEAD: f32 = 0.12;
    let len = x.hypot(y);
    if len <= DEAD {
        return [0, 0];
    }
    let k = ((len - DEAD) / (1.0 - DEAD)).min(1.0) / len * 32767.0;
    [(x * k) as i16, (y * k) as i16]
}

#[cfg(not(target_os = "android"))]
mod sdl {
    use super::PRESS;
    use std::collections::{BTreeMap, BTreeSet};
    use std::ffi::{c_char, c_int, c_void, CStr};
    use std::sync::mpsc::{self, Receiver};
    use std::time::Duration;

    #[derive(Clone, Copy, Default, PartialEq)]
    pub struct Analog {
        pub sticks: [f32; 4],
        pub triggers: [f32; 2],
        pub finger: Option<[f32; 2]>,
    }

    pub struct Report {
        pub connected: bool,
        pub analog: Analog,
        pub changes: Vec<(String, bool)>,
    }

    type Ptr = *mut c_void;

    macro_rules! api {
        ($($name:ident: fn($($t:ty),*) $(-> $r:ty)?;)*) => {
            #[allow(non_snake_case)]
            struct Api { $($name: unsafe extern "C" fn($($t),*) $(-> $r)?,)* }
            impl Api {
                fn load() -> Option<Self> {
                    let file = if cfg!(windows) { "SDL3.dll" } else { "libSDL3.so.0" };
                    unsafe {
                        let lib = libloading::Library::new(crate::config::cores_dir().join(file))
                            .or_else(|_| libloading::Library::new(file))
                            .ok()?;
                        // La bibliothèque reste chargée jusqu'à la fin du programme.
                        let lib = Box::leak(Box::new(lib));
                        Some(Self { $($name: *lib.get(concat!("SDL_", stringify!($name)).as_bytes()).ok()?,)* })
                    }
                }
            }
        };
    }

    api! {
        SetMainReady: fn();
        SetHint: fn(*const c_char, *const c_char) -> bool;
        Init: fn(u32) -> bool;
        FlushEvents: fn(u32, u32);
        UpdateGamepads: fn();
        GetJoysticks: fn(*mut c_int) -> *mut u32;
        free: fn(Ptr);
        IsGamepad: fn(u32) -> bool;
        OpenGamepad: fn(u32) -> Ptr;
        CloseGamepad: fn(Ptr);
        GetGamepadButton: fn(Ptr, c_int) -> bool;
        GetGamepadAxis: fn(Ptr, c_int) -> i16;
        GetNumGamepadTouchpads: fn(Ptr) -> c_int;
        GetGamepadTouchpadFinger: fn(Ptr, c_int, c_int, *mut bool, *mut f32, *mut f32, *mut f32) -> bool;
        OpenJoystick: fn(u32) -> Ptr;
        CloseJoystick: fn(Ptr);
        GetNumJoystickAxes: fn(Ptr) -> c_int;
        GetNumJoystickButtons: fn(Ptr) -> c_int;
        GetNumJoystickHats: fn(Ptr) -> c_int;
        GetJoystickAxis: fn(Ptr, c_int) -> i16;
        GetJoystickAxisInitialState: fn(Ptr, c_int, *mut i16) -> bool;
        GetJoystickButton: fn(Ptr, c_int) -> bool;
        GetJoystickHat: fn(Ptr, c_int) -> u8;
    }

    /// Ordre de `SDL_GamepadButton`, avec les noms déjà utilisés dans les réglages.
    const BUTTONS: [&str; 21] = [
        "South", "East", "West", "North", "Select", "Mode", "Start", "LeftThumb", "RightThumb", "LeftTrigger",
        "RightTrigger", "DPadUp", "DPadDown", "DPadLeft", "DPadRight", "Bouton Capture", "Palette D1", "Palette G1",
        "Palette D2", "Palette G2", "Pavé tactile",
    ];
    /// Manette sans correspondance connue : ordre habituel des manettes PC, à ajuster par le remappage.
    const RAW_BUTTONS: [&str; 10] = [
        "South", "East", "West", "North", "LeftTrigger", "RightTrigger", "Select", "Start", "LeftThumb", "RightThumb",
    ];

    enum Pad {
        Known(Ptr),
        Raw(Ptr),
    }

    fn direction(held: &mut BTreeSet<String>, name: &str, v: f32) {
        if v.abs() > PRESS {
            held.insert(format!("{name}{}", if v > 0.0 { '+' } else { '-' }));
        }
    }

    impl Pad {
        unsafe fn open(api: &Api, id: u32) -> Option<Self> {
            if (api.IsGamepad)(id) {
                let p = (api.OpenGamepad)(id);
                return (!p.is_null()).then_some(Pad::Known(p));
            }
            let joy = (api.OpenJoystick)(id);
            if joy.is_null() {
                return None;
            }
            Some(Pad::Raw(joy))
        }

        unsafe fn close(self, api: &Api) {
            match self {
                Pad::Known(p) => (api.CloseGamepad)(p),
                Pad::Raw(joy) => (api.CloseJoystick)(joy),
            }
        }

        unsafe fn read(&self, api: &Api, held: &mut BTreeSet<String>, analog: &mut Analog) {
            let mut mine = [0.0f32; 4];
            match self {
                Pad::Known(p) => {
                    for (i, name) in BUTTONS.iter().enumerate() {
                        if (api.GetGamepadButton)(*p, i as c_int) {
                            held.insert(name.to_string());
                        }
                    }
                    for (i, v) in mine.iter_mut().enumerate() {
                        *v = (api.GetGamepadAxis)(*p, i as c_int) as f32 / 32767.0;
                    }
                    for (i, name) in ["LeftTrigger2", "RightTrigger2"].into_iter().enumerate() {
                        let v = (api.GetGamepadAxis)(*p, 4 + i as c_int) as f32 / 32767.0;
                        analog.triggers[i] = analog.triggers[i].max(v);
                        if v > PRESS * 0.6 {
                            held.insert(name.into());
                        }
                    }
                    if (api.GetNumGamepadTouchpads)(*p) > 0 {
                        let (mut down, mut x, mut y, mut force) = (false, 0.0, 0.0, 0.0);
                        if (api.GetGamepadTouchpadFinger)(*p, 0, 0, &mut down, &mut x, &mut y, &mut force) && down {
                            analog.finger = Some([x, y]);
                        }
                    }
                    direction(held, "RightStickX", mine[2]);
                    direction(held, "RightStickY", -mine[3]);
                }
                Pad::Raw(joy) => {
                    for b in 0..(api.GetNumJoystickButtons)(*joy) {
                        if (api.GetJoystickButton)(*joy, b) {
                            held.insert(RAW_BUTTONS.get(b as usize).map_or_else(|| format!("Bouton {}", b + 1), |n| n.to_string()));
                        }
                    }
                    for a in 0..(api.GetNumJoystickAxes)(*joy) as usize {
                        let v = (api.GetJoystickAxis)(*joy, a as c_int);
                        // Position de repos, connue au premier mouvement : gâchette en butée ou axe centré.
                        let mut rest = 0;
                        (api.GetJoystickAxisInitialState)(*joy, a as c_int, &mut rest);
                        if rest.unsigned_abs() < 24_000 {
                            rest = 0;
                        }
                        if a < 2 && rest == 0 {
                            mine[a] = v as f32 / 32767.0;
                        } else {
                            // Une gâchette parcourt toute la plage depuis sa butée.
                            let span = if rest == 0 { 32767.0 } else { 65534.0 };
                            direction(held, &format!("Axe {}", a + 1), (v as f32 - rest as f32) / span);
                        }
                    }
                    for h in 0..(api.GetNumJoystickHats)(*joy) {
                        let v = (api.GetJoystickHat)(*joy, h);
                        for (bit, name) in [(1, "DPadUp"), (2, "DPadRight"), (4, "DPadDown"), (8, "DPadLeft")] {
                            if v & bit != 0 {
                                held.insert(name.into());
                            }
                        }
                    }
                }
            }
            direction(held, "LeftStickX", mine[0]);
            direction(held, "LeftStickY", -mine[1]);
            for (s, m) in analog.sticks.iter_mut().zip(mine) {
                if m.abs() > s.abs() {
                    *s = m;
                }
            }
        }
    }

    /// Lance la surveillance des manettes ; `None` si SDL3 est absent ou refuse de démarrer.
    pub fn start() -> Option<Receiver<Report>> {
        let api = Api::load()?;
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new().name("manettes".into()).spawn(move || unsafe { watch(api, tx) }).ok()?;
        // Le premier rapport confirme l'initialisation ; sinon le canal se ferme et gilrs prend le relais.
        rx.recv_timeout(Duration::from_secs(4)).ok()?;
        Some(rx)
    }

    unsafe fn watch(api: Api, tx: mpsc::Sender<Report>) {
        for (k, v) in [
            (c"SDL_JOYSTICK_ALLOW_BACKGROUND_EVENTS", c"1"), // SDL n'a pas de fenêtre ici
            (c"SDL_JOYSTICK_THREAD", c"1"),
            (c"SDL_NO_SIGNAL_HANDLERS", c"1"),
        ] {
            let (k, v): (&CStr, &CStr) = (k, v);
            (api.SetHint)(k.as_ptr(), v.as_ptr());
        }
        (api.SetMainReady)();
        if !(api.Init)(0x200 | 0x2000) {
            return; // SDL_INIT_JOYSTICK | SDL_INIT_GAMEPAD
        }
        let mut pads: BTreeMap<u32, Pad> = BTreeMap::new();
        let mut held = BTreeSet::new();
        let mut last = (Analog::default(), false);
        let mut first = true;
        #[cfg(any(test, feature = "uitest"))]
        let virtual_pad = virtual_pad::VirtualPad::attach();
        loop {
            #[cfg(any(test, feature = "uitest"))]
            virtual_pad.apply(&pads);
            (api.UpdateGamepads)();
            (api.FlushEvents)(0, 0xFFFF);
            let mut n = 0;
            let list = (api.GetJoysticks)(&mut n);
            let ids: Vec<u32> = if list.is_null() { Vec::new() } else { std::slice::from_raw_parts(list, n as usize).to_vec() };
            (api.free)(list as Ptr);
            let gone: Vec<u32> = pads.keys().filter(|id| !ids.contains(id)).copied().collect();
            for id in gone {
                pads.remove(&id).unwrap().close(&api);
            }
            for id in ids {
                if !pads.contains_key(&id) {
                    if let Some(p) = Pad::open(&api, id) {
                        pads.insert(id, p);
                    }
                }
            }
            let (mut now, mut analog) = (BTreeSet::new(), Analog::default());
            for p in pads.values() {
                p.read(&api, &mut now, &mut analog);
            }
            let mut changes: Vec<(String, bool)> = held.difference(&now).map(|b: &String| (b.clone(), false)).collect();
            changes.extend(now.difference(&held).map(|b| (b.clone(), true)));
            held = now;
            let state = (analog, !pads.is_empty());
            if first || !changes.is_empty() || state != last {
                if tx.send(Report { connected: state.1, analog, changes }).is_err() {
                    return;
                }
                if first {
                    // `start` consomme le premier rapport : le suivant répète l'état complet.
                    held.clear();
                    first = false;
                    continue;
                }
                last = state;
            }
            std::thread::sleep(Duration::from_millis(4));
        }
    }

    /// Manette fictive créée par SDL lui-même : permet de tester toute la chaîne sans matériel.
    #[cfg(any(test, feature = "uitest"))]
    pub mod virtual_pad {
        use super::*;
        use std::sync::Mutex;

        /// (boutons enfoncés, axes), numérotation SDL.
        pub static STATE: Mutex<(u32, [i16; 6])> = Mutex::new((0, [0, 0, 0, 0, -32768, -32768]));
        /// Doigt sur le pavé tactile.
        pub static FINGER: Mutex<Option<[f32; 2]>> = Mutex::new(None);
        /// 1 = manette reconnue, 2 = manette inconnue (joystick brut).
        pub static KIND: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(0);

        #[repr(C)]
        struct Desc {
            version: u32,
            kind: u16,
            pad: u16,
            vendor: u16,
            product: u16,
            naxes: u16,
            nbuttons: u16,
            nballs: u16,
            nhats: u16,
            ntouchpads: u16,
            nsensors: u16,
            pad2: [u16; 2],
            button_mask: u32,
            axis_mask: u32,
            name: *const c_char,
            touchpads: *const [u16; 4],
            rest: [usize; 10],
        }

        pub struct VirtualPad {
            id: u32,
            lib: Option<libloading::Library>,
        }

        impl VirtualPad {
            pub unsafe fn attach() -> Self {
                let kind = KIND.load(std::sync::atomic::Ordering::Relaxed);
                if kind == 0 {
                    return Self { id: 0, lib: None };
                }
                let lib = libloading::Library::new(crate::config::cores_dir().join("SDL3.dll")).unwrap();
                let d = Desc {
                    version: std::mem::size_of::<Desc>() as u32,
                    kind: if kind == 1 { 1 } else { 0 },
                    pad: 0,
                    vendor: 0x1234,
                    product: kind,
                    naxes: 6,
                    nbuttons: 21,
                    nballs: 0,
                    nhats: 0,
                    ntouchpads: 1,
                    nsensors: 0,
                    pad2: [0; 2],
                    button_mask: if kind == 1 { 0x1F_FFFF } else { 0 },
                    axis_mask: if kind == 1 { 0x3F } else { 0 },
                    name: c"Manette de test".as_ptr(),
                    touchpads: &[1, 0, 0, 0],
                    rest: [0; 10],
                };
                let id = lib.get::<unsafe extern "C" fn(*const Desc) -> u32>(b"SDL_AttachVirtualJoystick").unwrap()(&d);
                assert_ne!(id, 0, "manette fictive refusée");
                Self { id, lib: Some(lib) }
            }

            pub(super) unsafe fn apply(&self, pads: &BTreeMap<u32, Pad>) {
                let (Some(lib), Some(pad)) = (&self.lib, pads.get(&self.id)) else { return };
                let joy = match pad {
                    Pad::Known(p) => lib.get::<unsafe extern "C" fn(Ptr) -> Ptr>(b"SDL_GetGamepadJoystick").unwrap()(*p),
                    Pad::Raw(joy) => *joy,
                };
                let (buttons, axes) = *STATE.lock().unwrap();
                let set = lib.get::<unsafe extern "C" fn(Ptr, c_int, bool) -> bool>(b"SDL_SetJoystickVirtualButton").unwrap();
                for b in 0..21 {
                    set(joy, b, buttons >> b & 1 != 0);
                }
                let set = lib.get::<unsafe extern "C" fn(Ptr, c_int, i16) -> bool>(b"SDL_SetJoystickVirtualAxis").unwrap();
                for (a, v) in axes.iter().enumerate() {
                    set(joy, a as c_int, *v);
                }
                type SetFinger = unsafe extern "C" fn(Ptr, c_int, c_int, bool, f32, f32, f32) -> bool;
                let finger = *FINGER.lock().unwrap();
                let [x, y] = finger.unwrap_or_default();
                lib.get::<SetFinger>(b"SDL_SetJoystickVirtualTouchpad").unwrap()(joy, 0, 0, finger.is_some(), x, y, 1.0);
            }
        }
    }
}

#[cfg(all(feature = "uitest", not(target_os = "android")))]
pub use sdl::virtual_pad;

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn wait_for(p: &mut Gamepads, name: &str, down: bool) {
        let t = Instant::now();
        let mut seen = Vec::new();
        while t.elapsed() < Duration::from_secs(3) {
            seen.extend(p.poll());
            if seen.iter().any(|(n, d)| n == name && *d == down) {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("{name} {down} jamais reçu : {seen:?}");
    }

    #[test]
    fn sdl_reports_known_and_unknown_pads() {
        use sdl::virtual_pad::{KIND, STATE};
        use std::sync::atomic::Ordering;
        let set = |b: u32, axes: [i16; 6]| *STATE.lock().unwrap() = (b, axes);
        const REST: [i16; 6] = [0, 0, 0, 0, -32768, -32768];
        KIND.store(1, Ordering::Relaxed);
        let mut p = Gamepads::new();
        assert!(p.sdl.is_some(), "SDL3 absent");
        for (i, name) in [(0, "South"), (3, "North"), (9, "LeftTrigger"), (8, "RightThumb"), (11, "DPadUp")] {
            set(1 << i, REST);
            wait_for(&mut p, name, true);
            assert!(p.connected);
            set(0, REST);
            wait_for(&mut p, name, false);
        }
        set(0, [20000, 0, 0, -32768, -32768, 32767]);
        wait_for(&mut p, "RightTrigger2", true);
        let t = Instant::now();
        while p.sticks[0] < 0.5 && t.elapsed() < Duration::from_secs(1) {
            p.poll();
        }
        assert!((p.sticks[0] - 0.61).abs() < 0.02 && p.sticks[3] < -0.95, "{:?}", p.sticks);
        assert!(p.triggers[1] > 0.95 && p.triggers[0] < 0.05, "{:?}", p.triggers);
        *sdl::virtual_pad::FINGER.lock().unwrap() = Some([0.25, 0.75]);
        while p.finger.is_none() && t.elapsed() < Duration::from_secs(3) {
            p.poll();
        }
        assert_eq!(p.finger, Some([0.25, 0.75]));
        set(0, REST);
        wait_for(&mut p, "RightTrigger2", false);
        drop(p);

        assert_eq!(stick_value(0.05, 0.05), [0, 0]);
        assert_eq!(stick_value(1.0, 0.0), [32767, 0]);
        assert!(stick_value(-0.5, 0.0)[0] < -13000);
    }
}
