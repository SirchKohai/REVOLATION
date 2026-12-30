//! Contexte OpenGL réservé au moteur de jeu (`RETRO_ENVIRONMENT_SET_HW_RENDER`).
//!
//! Dolphin, PPSSPP, Azahar… supposent être seuls maîtres de l'état OpenGL. Partager celui de l'interface
//! mélangeait textures, samplers et shaders des deux côtés : chaque moteur a donc son propre contexte.

use eframe::glow::{self, HasContext};
use std::ffi::{c_char, c_void, CStr};
use std::sync::atomic::{AtomicUsize, Ordering};

/// FBO actif, lu par le callback C `get_current_framebuffer`.
pub static HW_FBO_ID: AtomicUsize = AtomicUsize::new(0);

pub type Proc = unsafe extern "C" fn();

/// Profil demandé par le moteur.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Api {
    Compat,
    Core,
    Gles,
}

pub fn get_proc_address(name: &CStr) -> Option<Proc> {
    os::proc_address(name)
}

/// La carte graphique sait-elle créer ce contexte ? Vérifié avant de répondre au moteur, qui peut alors
/// se rabattre sur une version plus ancienne.
pub fn supports(api: Api, version: (u32, u32)) -> bool {
    let _saved = Entered(os::Saved::current());
    os::Context::new(api, version.0, version.1, None).map(|mut c| c.destroy()).is_ok()
}

/// Rend courant le contexte du moteur, puis remet celui d'avant à la fin du bloc.
pub struct Entered(os::Saved);

impl Drop for Entered {
    fn drop(&mut self) {
        self.0.restore();
    }
}

pub struct HwGl {
    ctx: os::Context,
    gl: Option<glow::Context>,
    fbo: Option<glow::Framebuffer>,
    color: Option<glow::Texture>,
    depth: Option<glow::Renderbuffer>,
    size: (u32, u32),
    raw: Vec<u8>,
    /// Texture visible depuis l'interface (contextes partagés) : l'image n'a pas à repasser par le processeur.
    shown: Option<(glow::Texture, glow::Framebuffer, (usize, usize))>,
    shared: bool,
}

impl HwGl {
    pub fn new(api: Api, major: u32, minor: u32, width: u32, height: u32) -> Result<Self, String> {
        let saved = Entered(os::Saved::current());
        // À défaut de contexte partagé, l'image est relue puis renvoyée à la carte graphique.
        let (ctx, shared) = match os::Context::new(api, major, minor, Some(&saved.0)) {
            Ok(c) => (c, os::Saved::CAN_SHARE && saved.0.is_some()),
            Err(_) => (os::Context::new(api, major, minor, None)?, false),
        };
        ctx.make_current();
        let gl = unsafe {
            glow::Context::from_loader_function_cstr(|n| {
                get_proc_address(n).map_or(std::ptr::null(), |p| p as *const c_void)
            })
        };
        if std::env::var_os("REVO_GL_DEBUG").is_some() {
            eprintln!("[GL] {:?} {:?} {}", api, gl.version(), unsafe { gl.get_parameter_string(glow::RENDERER) });
        }
        let mut hw = Self { ctx, gl: Some(gl), fbo: None, color: None, depth: None, size: (0, 0), raw: Vec::new(), shown: None, shared };
        let res = hw.allocate(width, height);
        if let Some(fbo) = hw.fbo {
            HW_FBO_ID.store(fbo.0.get() as usize, Ordering::Relaxed);
        }
        drop(saved);
        res.map(|_| hw)
    }

    pub fn enter(&self) -> Entered {
        let saved = Entered(os::Saved::current());
        self.ctx.make_current();
        saved
    }

    /// Agrandit la cible si le moteur annonce une image plus grande (contexte déjà courant).
    pub fn allocate(&mut self, width: u32, height: u32) -> Result<(), String> {
        let gl = self.gl.as_ref().ok_or("Contexte OpenGL fermé")?;
        unsafe {
            let max = gl.get_parameter_i32(glow::MAX_TEXTURE_SIZE).max(1024) as u32;
            let w = width.clamp(64, max).max(self.size.0);
            let h = height.clamp(64, max).max(self.size.1);
            if (w, h) == self.size {
                return Ok(());
            }
            if self.fbo.is_none() {
                self.fbo = Some(gl.create_framebuffer()?);
                self.color = Some(gl.create_texture()?);
                self.depth = Some(gl.create_renderbuffer()?);
            }
            let old_tex = gl.get_parameter_texture(glow::TEXTURE_BINDING_2D);
            let old_rbo = gl.get_parameter_renderbuffer(glow::RENDERBUFFER_BINDING);
            let old_draw = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
            let old_read = gl.get_parameter_framebuffer(glow::READ_FRAMEBUFFER_BINDING);
            let old_unpack = gl.get_parameter_buffer(glow::PIXEL_UNPACK_BUFFER_BINDING);
            gl.bind_buffer(glow::PIXEL_UNPACK_BUFFER, None);
            gl.bind_texture(glow::TEXTURE_2D, self.color);
            gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, w as i32, h as i32, 0, glow::RGBA, glow::UNSIGNED_BYTE, None);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
            gl.bind_renderbuffer(glow::RENDERBUFFER, self.depth);
            gl.renderbuffer_storage(glow::RENDERBUFFER, glow::DEPTH24_STENCIL8, w as i32, h as i32);
            gl.bind_framebuffer(glow::FRAMEBUFFER, self.fbo);
            gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, self.color, 0);
            gl.framebuffer_renderbuffer(glow::FRAMEBUFFER, glow::DEPTH_STENCIL_ATTACHMENT, glow::RENDERBUFFER, self.depth);
            let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
            gl.bind_texture(glow::TEXTURE_2D, old_tex);
            gl.bind_renderbuffer(glow::RENDERBUFFER, old_rbo);
            gl.bind_buffer(glow::PIXEL_UNPACK_BUFFER, old_unpack);
            // Au premier passage, la cible reste liée : le moteur la trouve prête.
            if self.size != (0, 0) {
                gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, old_draw);
                gl.bind_framebuffer(glow::READ_FRAMEBUFFER, old_read);
            }
            if status != glow::FRAMEBUFFER_COMPLETE {
                return Err(format!("Image OpenGL refusée par la carte graphique (0x{status:x})"));
            }
            self.size = (w, h);
        }
        Ok(())
    }

    pub fn is_shared(&self) -> bool {
        self.shared
    }

    /// Copie l'image du moteur dans la texture montrée par l'interface, première ligne en haut et sans transparence.
    pub fn present(&mut self, w: usize, h: usize, bottom_left: bool, smooth: bool) -> Option<(glow::Texture, usize, usize)> {
        let (w, h) = (w.min(self.size.0 as usize), h.min(self.size.1 as usize));
        let gl = self.gl.as_ref().filter(|_| w > 0 && h > 0)?;
        unsafe {
            let old_draw = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
            let old_read = gl.get_parameter_framebuffer(glow::READ_FRAMEBUFFER_BINDING);
            let caps = [glow::SCISSOR_TEST, glow::FRAMEBUFFER_SRGB].map(|c| (c, gl.is_enabled(c)));
            for (c, _) in caps {
                gl.disable(c);
            }
            if self.shown.is_none() {
                self.shown = Some((gl.create_texture().ok()?, gl.create_framebuffer().ok()?, (0, 0)));
            }
            let (tex, fbo, size) = self.shown.as_mut()?;
            let old_tex = gl.get_parameter_texture(glow::TEXTURE_BINDING_2D);
            let old_unpack = gl.get_parameter_buffer(glow::PIXEL_UNPACK_BUFFER_BINDING);
            gl.bind_texture(glow::TEXTURE_2D, Some(*tex));
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(*fbo));
            if *size != (w, h) {
                *size = (w, h);
                gl.bind_buffer(glow::PIXEL_UNPACK_BUFFER, None);
                // egui attend des couleurs sRGB : le format le dit, la copie ne les convertit pas.
                gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::SRGB8_ALPHA8 as i32, w as i32, h as i32, 0, glow::RGBA, glow::UNSIGNED_BYTE, None);
                // Le moteur laisse n'importe quoi dans l'alpha : l'image est toujours opaque.
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_SWIZZLE_A, glow::ONE as i32);
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
                gl.framebuffer_texture_2d(glow::DRAW_FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(*tex), 0);
                gl.bind_buffer(glow::PIXEL_UNPACK_BUFFER, old_unpack);
            }
            let filter = if smooth { glow::LINEAR } else { glow::NEAREST } as i32;
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, filter);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, filter);
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, self.fbo);
            gl.read_buffer(glow::COLOR_ATTACHMENT0);
            let (w, h) = (w as i32, h as i32);
            let (y0, y1) = if bottom_left { (h, 0) } else { (0, h) };
            gl.blit_framebuffer(0, y0, w, y1, 0, 0, w, h, glow::COLOR_BUFFER_BIT, glow::NEAREST);
            gl.bind_texture(glow::TEXTURE_2D, old_tex);
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, old_draw);
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, old_read);
            for (c, on) in caps {
                if on {
                    gl.enable(c);
                }
            }
            gl.flush();
            Some((*tex, w as usize, h as usize))
        }
    }

    /// Copie l'image du moteur (contexte déjà courant) en RGBA, première ligne en haut.
    pub fn read_rgba(&mut self, w: usize, h: usize, bottom_left: bool, out: &mut Vec<u8>) -> (usize, usize) {
        let (w, h) = (w.min(self.size.0 as usize), h.min(self.size.1 as usize));
        let Some(gl) = self.gl.as_ref().filter(|_| w > 0 && h > 0) else { return (0, 0) };
        let stride = w * 4;
        self.raw.resize(stride * h, 0);
        unsafe {
            let old_read = gl.get_parameter_framebuffer(glow::READ_FRAMEBUFFER_BINDING);
            let old_pack = gl.get_parameter_buffer(glow::PIXEL_PACK_BUFFER_BINDING);
            let params = [glow::PACK_ALIGNMENT, glow::PACK_ROW_LENGTH, glow::PACK_SKIP_PIXELS, glow::PACK_SKIP_ROWS];
            let old = params.map(|p| gl.get_parameter_i32(p));
            gl.bind_buffer(glow::PIXEL_PACK_BUFFER, None);
            for (p, v) in params.into_iter().zip([4, 0, 0, 0]) {
                gl.pixel_store_i32(p, v);
            }
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, self.fbo);
            gl.read_buffer(glow::COLOR_ATTACHMENT0);
            gl.read_pixels(0, 0, w as i32, h as i32, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelPackData::Slice(&mut self.raw));
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, old_read);
            gl.bind_buffer(glow::PIXEL_PACK_BUFFER, old_pack);
            for (p, v) in params.into_iter().zip(old) {
                gl.pixel_store_i32(p, v);
            }
        }
        out.resize(stride * h, 255);
        for (y, dst) in out.chunks_exact_mut(stride).enumerate() {
            let sy = if bottom_left { h - 1 - y } else { y };
            let src = &self.raw[sy * stride..(sy + 1) * stride];
            // Le moteur laisse n'importe quoi dans l'alpha : l'image affichée est toujours opaque.
            for (d, s) in dst.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
                d.copy_from_slice(&[s[0], s[1], s[2], 255]);
            }
        }
        (w, h)
    }
}

impl Drop for HwGl {
    fn drop(&mut self) {
        HW_FBO_ID.store(0, Ordering::Relaxed);
        {
            let _saved = self.enter();
            // Contexte partagé : ces objets survivraient au moteur.
            if let Some(gl) = self.gl.take() {
                unsafe {
                    if let Some((tex, fbo, _)) = self.shown.take() {
                        gl.delete_framebuffer(fbo);
                        gl.delete_texture(tex);
                    }
                    self.fbo.take().map(|f| gl.delete_framebuffer(f));
                    self.color.take().map(|t| gl.delete_texture(t));
                    self.depth.take().map(|d| gl.delete_renderbuffer(d));
                }
            }
        }
        self.ctx.destroy(); // libère aussi textures et FBO
    }
}

#[cfg(windows)]
mod os {
    use super::*;
    use std::ptr::null_mut;
    type Ptr = *mut c_void;

    #[link(name = "opengl32")]
    extern "system" {
        fn wglGetCurrentContext() -> Ptr;
        fn wglGetCurrentDC() -> Ptr;
        fn wglMakeCurrent(dc: Ptr, rc: Ptr) -> i32;
        fn wglCreateContext(dc: Ptr) -> Ptr;
        fn wglDeleteContext(rc: Ptr) -> i32;
        fn wglGetProcAddress(name: *const c_char) -> Ptr;
    }
    #[link(name = "gdi32")]
    extern "system" {
        fn ChoosePixelFormat(dc: Ptr, pfd: *const Pfd) -> i32;
        fn SetPixelFormat(dc: Ptr, fmt: i32, pfd: *const Pfd) -> i32;
    }
    #[link(name = "user32")]
    extern "system" {
        fn CreateWindowExW(ex: u32, class: *const u16, title: *const u16, style: u32, x: i32, y: i32, w: i32, h: i32, parent: Ptr, menu: Ptr, inst: Ptr, param: Ptr) -> Ptr;
        fn DestroyWindow(w: Ptr) -> i32;
        fn GetDC(w: Ptr) -> Ptr;
        fn ReleaseDC(w: Ptr, dc: Ptr) -> i32;
    }
    extern "system" {
        fn GetModuleHandleA(name: *const c_char) -> Ptr;
        fn GetProcAddress(h: Ptr, name: *const c_char) -> Ptr;
    }

    #[repr(C)]
    #[derive(Default)]
    struct Pfd {
        size: u16,
        version: u16,
        flags: u32,
        pixel_type: u8,
        color_bits: u8,
        rgb: [u8; 6],
        alpha: [u8; 2],
        accum: [u8; 5],
        depth: u8,
        stencil: u8,
        aux: u8,
        layer: u8,
        reserved: u8,
        masks: [u32; 3],
    }

    pub struct Saved(Ptr, Ptr);
    impl Saved {
        pub const CAN_SHARE: bool = true;
        pub fn is_some(&self) -> bool {
            !self.1.is_null()
        }
        pub fn current() -> Self {
            unsafe { Self(wglGetCurrentDC(), wglGetCurrentContext()) }
        }
        pub fn restore(&self) {
            unsafe { wglMakeCurrent(self.0, self.1) };
        }
    }

    pub struct Context {
        window: Ptr,
        dc: Ptr,
        rc: Ptr,
    }

    impl Context {
        pub fn new(api: Api, major: u32, minor: u32, share: Option<&Saved>) -> Result<Self, String> {
            let share = share.map_or(null_mut(), |s| s.1);
            unsafe {
                let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
                let window = CreateWindowExW(0, class.as_ptr(), class.as_ptr(), 0, 0, 0, 16, 16, null_mut(), null_mut(), null_mut(), null_mut());
                if window.is_null() {
                    return Err("Fenêtre OpenGL impossible à créer".into());
                }
                let dc = GetDC(window);
                let mut s = Self { window, dc, rc: null_mut() };
                // PFD_DRAW_TO_WINDOW | PFD_SUPPORT_OPENGL | PFD_DOUBLEBUFFER
                let pfd = Pfd { size: std::mem::size_of::<Pfd>() as u16, version: 1, flags: 0x25, color_bits: 32, depth: 24, stencil: 8, ..Default::default() };
                SetPixelFormat(dc, ChoosePixelFormat(dc, &pfd), &pfd);
                let basic = wglCreateContext(dc);
                if basic.is_null() || wglMakeCurrent(dc, basic) == 0 {
                    s.destroy();
                    return Err("La carte graphique ne fournit pas OpenGL".into());
                }
                type Create = unsafe extern "system" fn(Ptr, Ptr, *const i32) -> Ptr;
                let create = wglGetProcAddress(c"wglCreateContextAttribsARB".as_ptr());
                if !create.is_null() {
                    let create: Create = std::mem::transmute(create);
                    let profile = match api {
                        Api::Core => 1,
                        Api::Compat => 2,
                        Api::Gles => 4,
                    };
                    let mut versions = vec![(major.max(1) as i32, minor as i32)];
                    if api != Api::Gles {
                        versions.splice(0..0, [(4, 6), (4, 5), (4, 3), (4, 1), (3, 3)].into_iter().filter(|v| *v > (major as i32, minor as i32)));
                    }
                    for (ma, mi) in versions {
                        s.rc = create(dc, share, [0x2091, ma, 0x2092, mi, 0x9126, profile, 0].as_ptr());
                        if !s.rc.is_null() {
                            break;
                        }
                    }
                }
                if s.rc.is_null() && api == Api::Compat && share.is_null() {
                    s.rc = basic;
                } else {
                    wglMakeCurrent(null_mut(), null_mut());
                    wglDeleteContext(basic);
                }
                if s.rc.is_null() {
                    s.destroy();
                    return Err(format!("OpenGL {major}.{minor} n'est pas pris en charge par la carte graphique"));
                }
                Ok(s)
            }
        }
        pub fn make_current(&self) {
            unsafe { wglMakeCurrent(self.dc, self.rc) };
        }
        pub fn destroy(&mut self) {
            unsafe {
                if !self.rc.is_null() {
                    wglDeleteContext(self.rc);
                }
                ReleaseDC(self.window, self.dc);
                DestroyWindow(self.window);
            }
            (self.rc, self.dc, self.window) = (null_mut(), null_mut(), null_mut());
        }
    }

    pub fn proc_address(name: &CStr) -> Option<Proc> {
        unsafe {
            let mut p = wglGetProcAddress(name.as_ptr());
            if matches!(p as usize, 0..=3 | usize::MAX) {
                p = GetProcAddress(GetModuleHandleA(c"opengl32.dll".as_ptr()), name.as_ptr());
            }
            (!p.is_null()).then(|| std::mem::transmute::<Ptr, Proc>(p))
        }
    }
}

#[cfg(not(windows))]
mod os {
    use super::*;
    use libloading::Library;
    use std::ptr::null_mut;
    use std::sync::OnceLock;
    type Ptr = *mut c_void;

    struct Egl {
        lib: Library,
        gl: Vec<Library>,
        glx: Option<Library>,
    }

    fn egl() -> Option<&'static Egl> {
        static EGL: OnceLock<Option<Egl>> = OnceLock::new();
        EGL.get_or_init(|| unsafe {
            let open = |names: &[&str]| names.iter().find_map(|n| Library::new(n).ok());
            Some(Egl {
                lib: open(&["libEGL.so.1", "libEGL.so"])?,
                gl: ["libGL.so.1", "libOpenGL.so.0", "libGLESv3.so", "libGLESv2.so"].iter().filter_map(|n| Library::new(n).ok()).collect(),
                glx: if cfg!(target_os = "android") { None } else { open(&["libGLX.so.0", "libGL.so.1"]) },
            })
        })
        .as_ref()
    }

    macro_rules! call {
        ($lib:expr, $name:literal, ($($t:ty),*) -> $r:ty, $($a:expr),*) => {
            $lib.get::<unsafe extern "C" fn($($t),*) -> $r>($name).map(|f| f($($a),*))
        };
    }

    /// Contexte EGL ou GLX de l'interface.
    pub struct Saved {
        egl: Option<[Ptr; 4]>,
        glx: Option<[Ptr; 3]>,
    }
    impl Saved {
        pub const CAN_SHARE: bool = false;
        pub fn is_some(&self) -> bool {
            self.egl.is_some()
        }
        pub fn current() -> Self {
            let mut s = Self { egl: None, glx: None };
            let Some(e) = egl() else { return s };
            unsafe {
                let ctx = call!(e.lib, b"eglGetCurrentContext\0", () -> Ptr,).unwrap_or(null_mut());
                if !ctx.is_null() {
                    let dpy = call!(e.lib, b"eglGetCurrentDisplay\0", () -> Ptr,).unwrap_or(null_mut());
                    let draw = call!(e.lib, b"eglGetCurrentSurface\0", (i32) -> Ptr, 0x3059).unwrap_or(null_mut());
                    let read = call!(e.lib, b"eglGetCurrentSurface\0", (i32) -> Ptr, 0x305A).unwrap_or(null_mut());
                    s.egl = Some([dpy, draw, read, ctx]);
                } else if let Some(x) = &e.glx {
                    let ctx = call!(x, b"glXGetCurrentContext\0", () -> Ptr,).unwrap_or(null_mut());
                    if !ctx.is_null() {
                        let dpy = call!(x, b"glXGetCurrentDisplay\0", () -> Ptr,).unwrap_or(null_mut());
                        let draw = call!(x, b"glXGetCurrentDrawable\0", () -> Ptr,).unwrap_or(null_mut());
                        s.glx = Some([dpy, draw, ctx]);
                        // Un fil ne peut pas garder GLX et EGL courants à la fois.
                        let _ = call!(x, b"glXMakeCurrent\0", (Ptr, Ptr, Ptr) -> i32, dpy, null_mut(), null_mut());
                    }
                }
            }
            s
        }
        pub fn restore(&self) {
            let Some(e) = egl() else { return };
            unsafe {
                if let Some([dpy, draw, read, ctx]) = self.egl {
                    let _ = call!(e.lib, b"eglMakeCurrent\0", (Ptr, Ptr, Ptr, Ptr) -> u32, dpy, draw, read, ctx);
                    return;
                }
                let dpy = call!(e.lib, b"eglGetCurrentDisplay\0", () -> Ptr,).unwrap_or(null_mut());
                if !dpy.is_null() {
                    let _ = call!(e.lib, b"eglMakeCurrent\0", (Ptr, Ptr, Ptr, Ptr) -> u32, dpy, null_mut(), null_mut(), null_mut());
                }
                if let (Some([dpy, draw, ctx]), Some(x)) = (self.glx, &e.glx) {
                    let _ = call!(x, b"glXMakeCurrent\0", (Ptr, Ptr, Ptr) -> i32, dpy, draw, ctx);
                }
            }
        }
    }

    pub struct Context {
        dpy: Ptr,
        surface: Ptr,
        ctx: Ptr,
        api: u32,
    }

    impl Context {
        pub fn new(api: Api, major: u32, minor: u32, _share: Option<&Saved>) -> Result<Self, String> {
            let e = egl().ok_or("EGL est absent de ce système")?;
            let err = |_| "EGL incomplet".to_string();
            unsafe {
                let mut dpy = call!(e.lib, b"eglGetDisplay\0", (Ptr) -> Ptr, null_mut()).map_err(err)?;
                let (mut a, mut b) = (0i32, 0i32);
                if dpy.is_null() || call!(e.lib, b"eglInitialize\0", (Ptr, *mut i32, *mut i32) -> u32, dpy, &mut a, &mut b).map_err(err)? == 0 {
                    // Affichage par défaut indisponible (Wayland/X11 absents) : Mesa sans surface.
                    dpy = call!(e.lib, b"eglGetPlatformDisplay\0", (u32, Ptr, *const isize) -> Ptr, 0x31DD, null_mut(), std::ptr::null()).map_err(err)?;
                    if dpy.is_null() || call!(e.lib, b"eglInitialize\0", (Ptr, *mut i32, *mut i32) -> u32, dpy, &mut a, &mut b).map_err(err)? == 0 {
                        return Err("Affichage EGL indisponible".into());
                    }
                }
                let gles = api == Api::Gles;
                let egl_api = if gles { 0x30A0 } else { 0x30A2 };
                let _ = call!(e.lib, b"eglBindAPI\0", (u32) -> u32, egl_api);
                let renderable = if gles { 0x40 } else { 0x08 };
                let attrs = [0x3033, 0x01, 0x3040, renderable, 0x3024, 8, 0x3023, 8, 0x3022, 8, 0x3038];
                let (mut cfg, mut n) = (null_mut(), 0i32);
                call!(e.lib, b"eglChooseConfig\0", (Ptr, *const i32, *mut Ptr, i32, *mut i32) -> u32, dpy, attrs.as_ptr(), &mut cfg, 1, &mut n).map_err(err)?;
                if n == 0 {
                    return Err("Aucun format OpenGL compatible".into());
                }
                let surface = call!(e.lib, b"eglCreatePbufferSurface\0", (Ptr, Ptr, *const i32) -> Ptr, dpy, cfg, [0x3057, 16, 0x3056, 16, 0x3038].as_ptr()).map_err(err)?;
                let asked = (major.max(if gles { 3 } else { 1 }) as i32, minor as i32);
                let better: &[(i32, i32)] = if gles { &[(3, 2), (3, 1), (3, 0)] } else { &[(4, 6), (4, 5), (4, 3), (4, 1), (3, 3)] };
                let mut ctx = null_mut();
                for (ma, mi) in better.iter().copied().filter(|v| *v > asked).chain([asked]) {
                    let mut at = vec![0x3098, ma, 0x30FB, mi];
                    if !gles {
                        at.extend([0x30FD, if api == Api::Core { 1 } else { 2 }]);
                    }
                    at.push(0x3038);
                    ctx = call!(e.lib, b"eglCreateContext\0", (Ptr, Ptr, Ptr, *const i32) -> Ptr, dpy, cfg, null_mut(), at.as_ptr()).map_err(err)?;
                    if !ctx.is_null() {
                        break;
                    }
                }
                if ctx.is_null() {
                    return Err(format!("OpenGL {major}.{minor} n'est pas pris en charge par la carte graphique"));
                }
                Ok(Self { dpy, surface, ctx, api: egl_api })
            }
        }
        pub fn make_current(&self) {
            let Some(e) = egl() else { return };
            unsafe {
                let _ = call!(e.lib, b"eglBindAPI\0", (u32) -> u32, self.api);
                let _ = call!(e.lib, b"eglMakeCurrent\0", (Ptr, Ptr, Ptr, Ptr) -> u32, self.dpy, self.surface, self.surface, self.ctx);
            }
        }
        pub fn destroy(&mut self) {
            let Some(e) = egl() else { return };
            unsafe {
                let _ = call!(e.lib, b"eglDestroyContext\0", (Ptr, Ptr) -> u32, self.dpy, self.ctx);
                let _ = call!(e.lib, b"eglDestroySurface\0", (Ptr, Ptr) -> u32, self.dpy, self.surface);
            }
        }
    }

    pub fn proc_address(name: &CStr) -> Option<Proc> {
        let e = egl()?;
        unsafe {
            for lib in &e.gl {
                if let Ok(f) = lib.get::<Proc>(name.to_bytes_with_nul()) {
                    return Some(*f);
                }
            }
            call!(e.lib, b"eglGetProcAddress\0", (*const c_char) -> Option<Proc>, name.as_ptr()).ok().flatten()
        }
    }
}
