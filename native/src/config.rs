use crate::core_options::{self, CoreOption};
use crate::region;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

pub const APP_NAME: &str = "REVOLATION";
pub const APP_AUTHOR: &str = "KSSOSCorp";
pub const APP_VERSION: &str = "2.0.0.3";

#[derive(Clone, Debug)]
pub struct DmgPalette {
    pub id: &'static str,
    pub name: &'static str,
    pub colors: [[u8; 3]; 4],
}

pub const DMG_PALETTES: &[DmgPalette] = &[
    DmgPalette {
        id: "original",
        name: "Couleurs d'origine",
        colors: [[255, 255, 255], [170, 170, 170], [85, 85, 85], [0, 0, 0]],
    },
    DmgPalette {
        id: "revolation_cyber",
        name: "REVOLATION Cyber",
        colors: [[224, 252, 255], [72, 216, 245], [43, 76, 155], [11, 15, 38]],
    },
    DmgPalette {
        id: "classic_dmg",
        name: "Game Boy Classic (Olive)",
        colors: [[155, 188, 15], [139, 172, 15], [48, 98, 48], [15, 56, 15]],
    },
    DmgPalette {
        id: "pocket",
        name: "Game Boy Pocket",
        colors: [[232, 240, 224], [168, 184, 160], [88, 104, 88], [24, 32, 24]],
    },
    DmgPalette {
        id: "amber_crt",
        name: "Amber Gold",
        colors: [[255, 240, 194], [245, 166, 35], [143, 69, 14], [33, 13, 3]],
    },
    DmgPalette {
        id: "crimson_neon",
        name: "Crimson Neon",
        colors: [[255, 227, 236], [255, 77, 141], [122, 28, 84], [20, 6, 20]],
    },
];

pub const VIDEO_FILTERS: &[(&str, &str)] = &[
    ("pixel_perfect", "Net"),
    ("lcd_matrix", "Grille LCD"),
    ("crt_scanlines", "Lignes d'écran cathodique"),
    ("smooth", "Lissé"),
];

pub const ASPECT_RATIOS: &[(&str, &str)] = &[
    ("auto", "Format d'origine"),
    ("4:3", "4:3"),
    ("16:9", "16:9"),
    ("fill", "Plein écran (remplir)"),
];

pub fn project_root() -> PathBuf {
    #[cfg(any(test, feature = "uitest"))]
    if let Some(dir) = std::env::var_os("REVO_ROOT") {
        return PathBuf::from(dir);
    }
    #[cfg(target_os = "android")]
    if !crate::platform::data_dir().as_os_str().is_empty() {
        return crate::platform::data_dir();
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            // Si lance depuis native/target/release/revolation.exe, remonter a REVOLATION/
            if dir.join("cores").exists() || dir.join("roms").exists() {
                return dir.to_path_buf();
            }
            if let Some(p1) = dir.parent() {
                if let Some(p2) = p1.parent() {
                    if let Some(p3) = p2.parent() {
                        if p3.join("cores").exists() || p3.join("roms").exists() {
                            return p3.to_path_buf();
                        }
                    }
                }
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        if cwd.join("cores").exists() || cwd.join("roms").exists() {
            return cwd;
        }
        if let Some(parent) = cwd.parent() {
            if parent.join("cores").exists() || parent.join("roms").exists() {
                return parent.to_path_buf();
            }
        }
    }
    // Dossier de l'exécutable : l'application reste utilisable où qu'elle soit copiée.
    std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(PathBuf::from))
        .unwrap_or_default()
}

pub fn cores_dir() -> PathBuf {
    #[cfg(target_os = "android")]
    return crate::platform::lib_dir();
    #[cfg(not(target_os = "android"))]
    project_root().join("cores")
}

pub fn bios_dir() -> PathBuf {
    project_root().join("bios")
}

pub fn console_brand_and_folder(sub: &str) -> (&'static str, &'static str) {
    match sub {
        "gb" => ("Nintendo", "Game Boy"),
        "gbc" => ("Nintendo", "Game Boy Color"),
        "nes" => ("Nintendo", "NES"),
        "snes" => ("Nintendo", "SNES"),
        "gba" => ("Nintendo", "Game Boy Advance"),
        "vb" => ("Nintendo", "Virtual Boy"),
        "n64" => ("Nintendo", "Nintendo 64"),
        "gc" => ("Nintendo", "GameCube"),
        "wii" => ("Nintendo", "Wii"),
        "sms" => ("SEGA", "Master System"),
        "gg" => ("SEGA", "Game Gear"),
        "md" => ("SEGA", "Mega Drive"),
        "mcd" => ("SEGA", "Mega-CD"),
        "32x" => ("SEGA", "32X"),
        "saturn" => ("SEGA", "Saturn"),
        "dc" => ("SEGA", "Dreamcast"),
        "ps1" => ("Sony", "PlayStation"),
        "ps2" => ("Sony", "PlayStation 2"),
        "ps3" => ("Sony", "PlayStation 3"),
        "ps4" => ("Sony", "PlayStation 4"),
        "psp" => ("Sony", "PSP"),
        "psvita" => ("Sony", "PS Vita"),
        "nds" => ("Nintendo", "Nintendo DS"),
        "3ds" => ("Nintendo", "Nintendo 3DS"),
        "switch" => ("Nintendo", "Switch"),
        "switch2" => ("Nintendo", "Switch 2"),
        "xbox" => ("Microsoft", "Xbox"),
        "x360" => ("Microsoft", "Xbox 360"),
        _ => ("Autres", "Divers"),
    }
}

pub fn console_roms_dir(sub: &str) -> PathBuf {
    let (brand, folder) = console_brand_and_folder(sub);
    project_root().join("ROMS").join(brand).join(folder)
}

pub fn console_saves_dir(sub: &str) -> PathBuf {
    let (brand, folder) = console_brand_and_folder(sub);
    project_root().join("SAVES").join(brand).join(folder)
}

pub fn console_params_dir(sub: &str) -> PathBuf {
    let (brand, folder) = console_brand_and_folder(sub);
    project_root().join("Parametres").join(brand).join(folder)
}

pub fn console_bios_dir(sub: &str) -> PathBuf {
    let (brand, folder) = console_brand_and_folder(sub);
    project_root().join("bios").join(brand).join(folder)
}

pub fn gb_roms_dir() -> PathBuf {
    console_roms_dir("gb")
}

pub fn gbc_roms_dir() -> PathBuf {
    console_roms_dir("gbc")
}

pub fn saves_dir() -> PathBuf {
    project_root().join("SAVES")
}

pub fn config_file() -> PathBuf {
    project_root().join("Parametres").join("settings_native.json")
}

pub fn achievements_dir() -> PathBuf {
    project_root().join("achievements")
}

pub fn covers_dir() -> PathBuf {
    project_root().join("covers")
}

pub fn music_dir() -> PathBuf {
    project_root().join("Musique")
}

pub fn themes_dir() -> PathBuf {
    project_root().join("Themes")
}

pub const CONSOLE_IDS: &[&str] = &[
    "gb", "gbc", "nes", "snes", "gba", "vb", "n64", "gc", "wii", "nds", "3ds", "sms", "gg", "md", "mcd", "32x", "saturn", "dc", "ps1", "ps2",
    "psp", "psvita", "xbox",
    // Aucun moteur PlayStation 3, PlayStation 4, Xbox 360 ou Switch 2 n'existe ici pour Android.
    #[cfg(not(target_os = "android"))]
    "ps3",
    #[cfg(not(target_os = "android"))]
    "ps4",
    #[cfg(not(target_os = "android"))]
    "x360",
    #[cfg(not(target_os = "android"))]
    "switch",
    #[cfg(not(target_os = "android"))]
    "switch2",
];

pub fn ensure_dirs() {
    for d in [
        cores_dir(),
        bios_dir(),
        saves_dir(),
        covers_dir(),
        music_dir(),
        project_root().join("Parametres"),
        achievements_dir(),
        themes_dir(),
    ] {
        let _ = fs::create_dir_all(d);
    }
    for sub in CONSOLE_IDS {
        let _ = fs::create_dir_all(console_roms_dir(sub));
        let _ = fs::create_dir_all(console_saves_dir(sub));
        let _ = fs::create_dir_all(console_params_dir(sub));
        if matches!(
            *sub,
            "gb" | "gbc" | "nes" | "gba" | "sms" | "gg" | "mcd" | "saturn" | "dc" | "gc" | "nds" | "3ds" | "switch"
                | "switch2" | "ps1" | "ps2" | "ps3" | "ps4" | "psvita" | "xbox"
        ) {
            let _ = fs::create_dir_all(console_bios_dir(sub));
        }
    }
    for sub in ["switch", "switch2"] {
        let b = console_bios_dir(sub);
        let _ = fs::create_dir_all(b.join("keys"));
        let _ = fs::create_dir_all(b.join("firmware"));
    }
    let egl_bak = console_params_dir("switch").join("eglantine");
    let _ = fs::create_dir_all(egl_bak.join("keys"));
    let _ = fs::create_dir_all(egl_bak.join("nand/system/Contents/registered"));
    #[cfg(not(target_os = "android"))]
    {
        for engine_dir in ["eden", "eglantine"] {
            let root = cores_dir().join(engine_dir);
            if root.is_dir() {
                let u = root.join("user");
                let _ = fs::create_dir_all(u.join("keys"));
                let _ = fs::create_dir_all(u.join("config"));
                let _ = fs::create_dir_all(u.join("nand/system/Contents/registered"));
                let _ = fs::create_dir_all(u.join("nand/user/save"));
                let _ = fs::create_dir_all(u.join("sdmc"));
                let _ = fs::create_dir_all(u.join("tas"));
            }
        }
    }
}

pub fn default_key_bindings() -> HashMap<String, String> {
    HashMap::from([
        ("up".into(), "ArrowUp".into()),
        ("down".into(), "ArrowDown".into()),
        ("left".into(), "ArrowLeft".into()),
        ("right".into(), "ArrowRight".into()),
        ("a".into(), "K".into()),
        ("b".into(), "L".into()),
        ("x".into(), "I".into()),
        ("y".into(), "J".into()),
        ("l".into(), "U".into()),
        ("r".into(), "O".into()),
        ("l2".into(), "Y".into()),
        ("r2".into(), "P".into()),
        ("l3".into(), "N".into()),
        ("r3".into(), "M".into()),
        ("rs_up".into(), "W".into()),
        ("rs_left".into(), "A".into()),
        ("rs_down".into(), "S".into()),
        ("rs_right".into(), "D".into()),
        ("start".into(), "Enter".into()),
        ("select".into(), "Tab".into()),
        ("turbo".into(), "Space".into()),
        ("rewind".into(), "Backspace".into()),
        ("save_state".into(), "F5".into()),
        ("load_state".into(), "F8".into()),
    ])
}

pub fn azerty_key_bindings() -> HashMap<String, String> {
    HashMap::from([
        ("up".into(), "Z".into()),
        ("down".into(), "S".into()),
        ("left".into(), "Q".into()),
        ("right".into(), "D".into()),
        ("a".into(), "J".into()),
        ("b".into(), "K".into()),
        ("x".into(), "I".into()),
        ("y".into(), "U".into()),
        ("l".into(), "A".into()),
        ("r".into(), "E".into()),
        ("l2".into(), "R".into()),
        ("r2".into(), "T".into()),
        ("l3".into(), "F".into()),
        ("r3".into(), "G".into()),
        ("rs_up".into(), "ArrowUp".into()),
        ("rs_left".into(), "ArrowLeft".into()),
        ("rs_down".into(), "ArrowDown".into()),
        ("rs_right".into(), "ArrowRight".into()),
        ("start".into(), "Enter".into()),
        ("select".into(), "Tab".into()),
        ("turbo".into(), "Space".into()),
        ("rewind".into(), "Backspace".into()),
        ("save_state".into(), "F5".into()),
        ("load_state".into(), "F8".into()),
    ])
}

pub fn default_pad_bindings() -> HashMap<String, String> {
    HashMap::from([
        ("up".into(), "DPadUp".into()),
        ("down".into(), "DPadDown".into()),
        ("left".into(), "DPadLeft".into()),
        ("right".into(), "DPadRight".into()),
        ("ls_up".into(), "LeftStickY+".into()),
        ("ls_down".into(), "LeftStickY-".into()),
        ("ls_left".into(), "LeftStickX-".into()),
        ("ls_right".into(), "LeftStickX+".into()),
        ("rs_up".into(), "RightStickY+".into()),
        ("rs_down".into(), "RightStickY-".into()),
        ("rs_left".into(), "RightStickX-".into()),
        ("rs_right".into(), "RightStickX+".into()),
        ("a".into(), "South".into()),
        ("b".into(), "East".into()),
        ("x".into(), "North".into()),
        ("y".into(), "West".into()),
        ("l".into(), "LeftTrigger".into()),
        ("r".into(), "RightTrigger".into()),
        ("l2".into(), "LeftTrigger2".into()),
        ("r2".into(), "RightTrigger2".into()),
        ("l3".into(), "LeftThumb".into()),
        ("r3".into(), "RightThumb".into()),
        ("start".into(), "Start".into()),
        ("select".into(), "Select".into()),
    ])
}

/// Boutons placés sur la manette du joueur au même endroit que sur celle de la console.
fn positional_pad(console_id: &str, action: &str) -> Option<&'static str> {
    match (console_id, action) {
        ("ps1" | "ps2" | "psp" | "psvita" | "ps3" | "ps4" | "dc" | "xbox" | "x360", "b") => Some("South"),
        ("ps1" | "ps2" | "psp" | "psvita" | "ps3" | "ps4" | "dc" | "xbox" | "x360", "a") => Some("East"),
        // Le B de la GameCube est à gauche du A, son X à droite.
        ("gc", "b") => Some("West"),
        ("gc", "x") => Some("East"),
        ("gc", "y") => Some("North"),
        ("n64", "b") => Some("South"),
        ("n64", "y") => Some("West"),
        _ => None,
    }
}

/// Anciennes actions qui n'existent plus sur la manette : elles volaient des boutons au jeu.
const OLD_PAD_SHORTCUTS: [&str; 4] = ["turbo", "rewind", "save_state", "load_state"];

/// Mode Lossless Scaling (génération d'images LSFG x2 / x3) pour une console.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LosslessMode {
    #[default]
    Off,
    X2,
    X3,
}

impl LosslessMode {
    pub fn multiplier(self) -> Option<u8> {
        match self {
            Self::Off => None,
            Self::X2 => Some(2),
            Self::X3 => Some(3),
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::X2,
            Self::X2 => Self::X3,
            Self::X3 => Self::Off,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Désactivé",
            Self::X2 => "Activé · x2",
            Self::X3 => "Activé · x3",
        }
    }
}

/// Réglages d'image et de confort propres à une console.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ConsoleVideo {
    pub aspect_ratio: String,
    pub video_filter: String,
    pub palette: String,
    pub rewind_enabled: bool,
    pub turbo_multiplier: u32,
    #[serde(default)]
    pub lossless_scaling: LosslessMode,
}

const FORMAT: u32 = 6;

fn first_format() -> u32 {
    0
}

fn default_true() -> bool {
    true
}

/// Place prise par l'application à l'écran.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScreenMode {
    /// Fenêtre sans bordure qui remplit l'écran : les fenêtres de Windows s'ouvrent par-dessus.
    #[default]
    Wide,
    Window,
    Full,
}

/// Limite d'images par seconde affichées lors de l'accélération rapide (Turbo).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TurboFps {
    /// S'adapte automatiquement à la fréquence de l'écran (60, 120, 144, 180, 240, 360 Hz...).
    #[default]
    Auto,
    Fps60,
    Fps120,
    Fps180,
    Fps240,
    Fps360,
    Infini,
}

impl TurboFps {
    pub const ALL: [Self; 7] = [
        Self::Auto,
        Self::Fps60,
        Self::Fps120,
        Self::Fps180,
        Self::Fps240,
        Self::Fps360,
        Self::Infini,
    ];

    pub fn fps_cap(self, monitor_hz: u32) -> Option<f64> {
        match self {
            Self::Auto => Some(monitor_hz.max(60) as f64),
            Self::Fps60 => Some(60.0),
            Self::Fps120 => Some(120.0),
            Self::Fps180 => Some(180.0),
            Self::Fps240 => Some(240.0),
            Self::Fps360 => Some(360.0),
            Self::Infini => None,
        }
    }

    pub fn label(self, monitor_hz: u32) -> String {
        match self {
            Self::Auto => format!("Écran ({monitor_hz} Hz)"),
            Self::Fps60 => "60 FPS".into(),
            Self::Fps120 => "120 FPS".into(),
            Self::Fps180 => "180 FPS".into(),
            Self::Fps240 => "240 FPS".into(),
            Self::Fps360 => "360 FPS".into(),
            Self::Infini => "Infini".into(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    /// Version des réglages, pour convertir ceux des anciennes versions de l'application.
    #[serde(default = "first_format")]
    pub format: u32,
    pub screen: ScreenMode,
    pub theme: String,  // "classic" | "custom" | identifiant d'un thème installé
    pub custom_music: String,
    pub custom_sfx_hover: String,
    pub custom_sfx_press: String,
    pub console_video: HashMap<String, ConsoleVideo>,
    pub core_options: HashMap<String, HashMap<String, String>>,
    pub console_language: HashMap<String, String>,
    pub engines: HashMap<String, String>, // moteur choisi par console, sinon le premier de la liste
    pub palette: String,
    pub video_filter: String,
    pub aspect_ratio: String, // "auto" | "4:3" | "16:9"
    pub volume: f32,
    pub muted: bool,
    pub bgm_enabled: bool,
    pub bgm_volume: f32,
    pub bgm_track: String, // "auto" = playlist en boucle, sinon nom de fichier exact
    pub ui_sfx_enabled: bool,
    pub ui_sfx_volume: f32,
    pub rewind_enabled: bool,
    pub turbo_multiplier: u32,
    pub turbo_fps: TurboFps,
    pub lossless_path: String,
    pub player_name: String,
    pub wallpaper_path: String,
    pub ra_username: String,
    pub ra_api_key: String,
    pub ra_token: String,
    #[serde(default = "default_true")]
    pub check_updates_on_startup: bool,
    #[serde(default)]
    pub ignored_update_tag: String,
    #[serde(default)]
    pub audio_output_device: String,
    #[serde(default)]
    pub easter_egg_mask_seen: bool,
    pub recent_roms: Vec<String>,
    pub rom_folders: Vec<String>,
    pub console_folders: HashMap<String, Vec<String>>,
    pub key_bindings: HashMap<String, String>,
    pub pad_bindings: HashMap<String, String>,
    pub console_key_bindings: HashMap<String, HashMap<String, String>>,
    pub console_pad_bindings: HashMap<String, HashMap<String, String>>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            format: FORMAT,
            screen: ScreenMode::Wide,
            theme: String::new(),
            custom_music: String::new(),
            custom_sfx_hover: String::new(),
            custom_sfx_press: String::new(),
            console_video: HashMap::new(),
            core_options: HashMap::new(),
            console_language: HashMap::new(),
            engines: HashMap::new(),
            palette: "original".to_string(),
            video_filter: "lcd_matrix".to_string(),
            aspect_ratio: "auto".to_string(),
            volume: 0.80,
            muted: false,
            bgm_enabled: true,
            bgm_volume: 0.38,
            bgm_track: "auto".to_string(),
            ui_sfx_enabled: true,
            ui_sfx_volume: 0.12,
            rewind_enabled: true,
            turbo_multiplier: 4,
            turbo_fps: TurboFps::Auto,
            lossless_path: String::new(),
            player_name: "PlayerOne".to_string(),
            wallpaper_path: String::new(),
            ra_username: String::new(),
            ra_api_key: String::new(),
            ra_token: String::new(),
            check_updates_on_startup: true,
            ignored_update_tag: String::new(),
            audio_output_device: String::new(),
            easter_egg_mask_seen: false,
            recent_roms: Vec::new(),
            rom_folders: Vec::new(),
            console_folders: HashMap::new(),
            key_bindings: default_key_bindings(),
            pad_bindings: default_pad_bindings(),
            console_key_bindings: HashMap::new(),
            console_pad_bindings: HashMap::new(),
        }
    }
}

impl AppSettings {
    pub fn load() -> Self {
        ensure_dirs();
        let path = config_file();
        let mut settings = if let Ok(txt) = fs::read_to_string(&path) {
            let mut s = serde_json::from_str::<Self>(&txt).unwrap_or_default();
            s.upgrade(&txt);
            s
        } else {
            Self::default()
        };
        if settings.theme.is_empty() {
            // Anciens réglages : un fond d'écran déjà choisi est conservé dans le thème personnalisé.
            settings.theme = if settings.wallpaper_path.is_empty() { "classic" } else { "custom" }.into();
        }
        for (k, v) in default_key_bindings() {
            settings.key_bindings.entry(k).or_insert(v);
        }
        settings.drop_pad_shortcuts();
        for (k, v) in default_pad_bindings() {
            settings.pad_bindings.entry(k).or_insert(v);
        }
        settings
    }

    /// Convertit les réglages d'une version antérieure.
    fn upgrade(&mut self, json: &str) {
        if self.format >= FORMAT {
            return;
        }
        let from = std::mem::replace(&mut self.format, FORMAT);
        let old: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
        if old["windowed"] == true {
            self.screen = ScreenMode::Window;
        }
        if from >= 5 {
            return;
        }
        if old["gb_core"] == "sameboy" {
            for id in ["gb", "gbc"] {
                self.engines.insert(id.into(), "sameboy".into());
            }
        }
        // Les boutons de ces consoles étaient mal reliés au moteur : leurs réglages n'ont plus de sens.
        for id in ["gc", "n64", "dc"] {
            self.console_pad_bindings.remove(id);
            self.console_key_bindings.remove(id);
        }
        // Les réglages enregistrés d'office masqueraient les nouvelles valeurs recommandées.
        for id in ["ps2", "gc"] {
            self.core_options.remove(id);
            self.console_video.remove(id);
        }
    }

    /// Réglages d'avant la 0.4.0 : retire les raccourcis de la manette et les boutons sans nom.
    fn drop_pad_shortcuts(&mut self) {
        if !OLD_PAD_SHORTCUTS.iter().any(|a| self.pad_bindings.contains_key(*a)) {
            return;
        }
        // Croix et rond étaient inversés et L2/R2/L3/R3 absents : on repart des bons réglages.
        self.console_pad_bindings.retain(|id, _| !matches!(id.as_str(), "ps1" | "ps2"));
        for map in self.console_pad_bindings.values_mut().chain([&mut self.pad_bindings]) {
            map.retain(|action, button| !OLD_PAD_SHORTCUTS.contains(&action.as_str()) && !button.starts_with("Unknown"));
        }
    }

    pub fn save(&self) {
        ensure_dirs();
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = fs::write(config_file(), json);
        }
    }

    /// Réglages d'image de la console (valeurs d'origine tant que rien n'a été modifié).
    pub fn video(&self, console_id: &str) -> ConsoleVideo {
        self.console_video.get(console_id).cloned().unwrap_or_else(|| {
            let handheld = matches!(console_id, "gb" | "gbc" | "gba" | "gg");
            // Images 3D calculées en haute définition : les agrandir sans lissage déforme les pixels.
            let modern = matches!(
                console_id,
                "gc" | "wii" | "ps2" | "ps3" | "ps4" | "switch" | "switch2" | "dc" | "n64" | "psp" | "psvita" | "3ds" | "xbox" | "x360"
            );
            ConsoleVideo {
                aspect_ratio: if matches!(console_id, "psp" | "psvita" | "nds" | "3ds" | "xbox" | "wii" | "ps3" | "x360") { "auto".into() } else { self.aspect_ratio.clone() },
                video_filter: if modern {
                    "smooth".into()
                } else if self.video_filter == "lcd_matrix" && !handheld {
                    "pixel_perfect".into()
                } else {
                    self.video_filter.clone()
                },
                palette: self.palette.clone(),
                rewind_enabled: self.rewind_enabled,
                turbo_multiplier: self.turbo_multiplier.clamp(2, 8),
                lossless_scaling: LosslessMode::Off,
            }
        })
    }

    pub fn edit_video(&mut self, console_id: &str, edit: impl FnOnce(&mut ConsoleVideo)) {
        let mut v = self.video(console_id);
        edit(&mut v);
        self.console_video.insert(console_id.to_string(), v);
        self.save();
    }

    /// Valeur choisie pour une option du cœur, sinon sa valeur par défaut.
    pub fn core_option(&self, console_id: &str, opt: &CoreOption) -> String {
        self.core_options
            .get(console_id)
            .and_then(|m| m.get(opt.key))
            .filter(|v| opt.choices.iter().any(|(c, _)| c == v))
            .cloned()
            .unwrap_or_else(|| opt.choices[0].0.to_string())
    }

    pub fn set_core_option(&mut self, console_id: &str, key: &str, value: &str) {
        self.core_options.entry(console_id.to_string()).or_default().insert(key.to_string(), value.to_string());
        self.save();
    }

    /// Moteur choisi pour la console (nom de fichier), parmi ceux de `core_options::engines`.
    pub fn engine_for(&self, console_id: &str) -> &'static str {
        let list = core_options::engines(console_id);
        let wanted = self.engines.get(console_id).map_or("", String::as_str);
        list.iter().find(|e| e.file == wanted).or(list.first()).map_or("", |e| e.file)
    }

    pub fn options_of(&self, console_id: &str) -> &'static [CoreOption] {
        core_options::for_console(console_id, self.engine_for(console_id))
    }

    /// Valeur d'une option d'après sa clé (chaîne vide si la console ne l'a pas).
    pub fn option_value(&self, console_id: &str, key: &str) -> String {
        self.options_of(console_id).iter().find(|o| o.key == key).map(|o| self.core_option(console_id, o)).unwrap_or_default()
    }

    /// Toutes les options à transmettre au cœur au lancement d'un jeu.
    pub fn core_vars(&self, console_id: &str) -> Vec<(&'static str, String)> {
        self.options_of(console_id).iter().flat_map(|o| core_options::engine_options(o.key, &self.core_option(console_id, o))).collect()
    }

    /// Langue choisie, ou la première que le BIOS installé propose.
    pub fn language_for(&self, console_id: &str) -> &'static str {
        let list = region::languages_for(console_id);
        let wanted = self.console_language.get(console_id).map_or("french", String::as_str);
        list.iter().find(|l| l.id == wanted).or(list.first()).map_or("french", |l| l.id)
    }

    pub fn set_language_for(&mut self, console_id: &str, lang_id: &str) {
        self.console_language.insert(console_id.to_string(), lang_id.to_string());
        self.save();
    }

    pub fn key_for(&self, console_id: &str, action: &str) -> String {
        if let Some(cmap) = self.console_key_bindings.get(console_id) {
            if let Some(v) = cmap.get(action) {
                return v.clone();
            }
        }
        self.key_bindings.get(action).cloned().unwrap_or_default()
    }

    pub fn pad_for(&self, console_id: &str, action: &str) -> String {
        if let Some(cmap) = self.console_pad_bindings.get(console_id) {
            if let Some(v) = cmap.get(action) {
                return v.clone();
            }
        }
        positional_pad(console_id, action)
            .map(String::from)
            .or_else(|| self.pad_bindings.get(action).cloned())
            .unwrap_or_default()
    }

    pub fn set_key_for(&mut self, console_id: &str, action: &str, val: String) {
        self.console_key_bindings
            .entry(console_id.to_string())
            .or_default()
            .insert(action.to_string(), val);
    }

    /// Assigne un bouton ; s'il servait déjà à une autre action de cette console, les deux s'échangent.
    pub fn assign_pad(&mut self, console_id: &str, actions: &[(&str, &str)], action: &str, button: String) {
        let old = self.pad_for(console_id, action);
        for (other, _) in actions {
            if *other != action && self.pad_for(console_id, other) == button {
                self.set_pad_for(console_id, other, old.clone());
            }
        }
        self.set_pad_for(console_id, action, button);
    }

    pub fn set_pad_for(&mut self, console_id: &str, action: &str, val: String) {
        self.console_pad_bindings
            .entry(console_id.to_string())
            .or_default()
            .insert(action.to_string(), val);
    }

    pub fn apply_console_key_preset(&mut self, console_id: &str, azerty: bool) {
        let map = if azerty { azerty_key_bindings() } else { default_key_bindings() };
        self.console_key_bindings.insert(console_id.to_string(), map);
    }

    pub fn reset_console_pad(&mut self, console_id: &str) {
        let mut map = default_pad_bindings();
        for (action, button) in map.iter_mut() {
            if let Some(b) = positional_pad(console_id, action) {
                *button = b.into();
            }
        }
        self.console_pad_bindings.insert(console_id.to_string(), map);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_window_setting_is_kept() {
        let load = |json: &str| {
            let mut s: AppSettings = serde_json::from_str(json).unwrap();
            s.upgrade(json);
            s
        };
        let s = load(r#"{"format": 5, "windowed": true, "core_options": {"ps2": {"pcsx2_upscale_multiplier": "4x"}}, "console_video": {"ps2": {"aspect_ratio": "16:9", "video_filter": "smooth", "palette": "original", "rewind_enabled": true, "turbo_multiplier": 4}}}"#);
        assert_eq!((s.screen, s.core_options["ps2"].len()), (ScreenMode::Window, 1));
        assert_eq!(s.video("ps2").lossless_scaling, LosslessMode::Off);
        assert_eq!(s.video("ps2").aspect_ratio, "16:9");
        assert_eq!(load(r#"{"format": 5, "windowed": false}"#).screen, ScreenMode::Wide);
        assert_eq!(load(r#"{"format": 6, "screen": "full"}"#).screen, ScreenMode::Full);
        assert_eq!(load(r#"{"format": 6}"#).turbo_fps, TurboFps::Auto);
        assert_eq!(TurboFps::Auto.fps_cap(144), Some(144.0));
        assert_eq!(TurboFps::Fps240.fps_cap(60), Some(240.0));
        assert_eq!(TurboFps::Infini.fps_cap(144), None);
    }

    #[test]
    fn pad_settings_are_cleaned_and_swapped() {
        let mut s: AppSettings = serde_json::from_str(
            r#"{"pad_bindings": {"a": "South", "turbo": "RightTrigger", "save_state": "West", "x": "Unknown"},
                "console_pad_bindings": {"ps2": {"b": "East"}, "gb": {"a": "East", "b": "South"}}}"#,
        )
        .unwrap();
        s.drop_pad_shortcuts();
        for (k, v) in default_pad_bindings() {
            s.pad_bindings.entry(k).or_insert(v);
        }
        assert_eq!(s.pad_for("gb", "a"), "East");
        assert_eq!(s.pad_for("gb", "turbo"), "");
        assert_eq!((s.pad_for("ps2", "b"), s.pad_for("ps2", "a")), ("South".into(), "East".into()));
        assert_eq!((s.pad_for("ps1", "x"), s.pad_for("ps1", "l2")), ("North".into(), "LeftTrigger2".into()));
        s.assign_pad("ps1", &[("a", ""), ("b", "")], "a", "South".into());
        assert_eq!((s.pad_for("ps1", "a"), s.pad_for("ps1", "b")), ("South".into(), "East".into()));
        // Un second chargement ne doit plus toucher aux choix du joueur.
        s.drop_pad_shortcuts();
        assert_eq!(s.pad_for("ps1", "a"), "South");
    }
}
