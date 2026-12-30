#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod achievements;
mod audio;
mod background;
mod badges;
mod bgm;
mod config;
mod core;
mod core_options;
mod covers;
mod discs;
mod eglantine;
mod eglantine_host;
mod firmware;
mod gamepad;
mod lossless;
mod n3ds;
mod ps3;
mod net;
mod platform;
mod racheevos;
mod region;
mod themes;
mod ui;
mod updater;

#[cfg(not(target_os = "android"))]
use {eframe::egui, std::sync::Arc};
use ui::app::RevolationNativeApp;

#[cfg(not(target_os = "android"))]
const APP_LOGO_PNG: &[u8] = include_bytes!("../assets/logo.png");

#[cfg(not(target_os = "android"))]
fn load_window_icon() -> Option<Arc<egui::IconData>> {
    let img = image::load_from_memory(APP_LOGO_PNG).ok()?;
    let resized = img.resize_exact(128, 128, image::imageops::FilterType::Lanczos3).to_rgba8();
    let (width, height) = resized.dimensions();
    Some(Arc::new(egui::IconData {
        rgba: resized.into_raw(),
        width,
        height,
    }))
}

#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(app: winit::platform::android::activity::AndroidApp) {
    use winit::platform::android::EventLoopBuilderExtAndroid;
    platform::init(&app);
    let options = eframe::NativeOptions {
        event_loop_builder: Some(Box::new(move |b| {
            b.with_android_app(app);
        })),
        ..Default::default()
    };
    if let Err(e) = eframe::run_native("REVOLATION", options, Box::new(|cc| Ok(Box::new(RevolationNativeApp::new(cc))))) {
        eprintln!("REVOLATION : {e}");
    }
    platform::quit();
}

#[cfg(target_os = "android")]
fn main() {}

#[cfg(not(target_os = "android"))]
fn main() -> eframe::Result<()> {
    let mut args = std::env::args_os().skip(1);
    if args.next().is_some_and(|a| a == ps3::INSTALL_ARG) {
        if let Some(pkg) = args.next() {
            ps3::run_installer(std::path::Path::new(&pkg));
        }
        return Ok(());
    }
    // Sans console, un plantage serait muet : sa cause est gardée dans un fichier.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = std::fs::write(config::project_root().join("Parametres").join("plantage.txt"), format!("REVOLATION {}\n{info}\n", config::APP_VERSION));
        default_hook(info);
    }));
    let windowed = config::AppSettings::load().screen == config::ScreenMode::Window;
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("REVOLATION")
        .with_inner_size([1280.0, 720.0])
        .with_min_inner_size([1024.0, 640.0])
        .with_resizable(true)
        .with_decorations(windowed)
        .with_drag_and_drop(true); // l'écran entier est demandé une fois la fenêtre affichée
    if let Some(icon) = load_window_icon() {
        viewport = viewport.with_icon(icon);
    }

    let run = |multisampling| {
        let options = eframe::NativeOptions {
            viewport: viewport.clone(),
            vsync: true,
            multisampling,
            persist_window: false,
            ..Default::default()
        };
        eframe::run_native("REVOLATION", options, Box::new(|cc| Ok(Box::new(RevolationNativeApp::new(cc)))))
    };
    match run(4) {
        // Carte graphique sans lissage 4x : la fenêtre s'ouvre quand même.
        Err(eframe::Error::NoGlutinConfigs(..)) => run(0),
        r => r,
    }
}
