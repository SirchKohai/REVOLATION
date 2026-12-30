use crate::achievements::RetroAchievementsManager;
use crate::audio::NativeAudioEngine;
use crate::background::Background;
use crate::badges::BadgeStore;
use crate::bgm::MenuBgmPlayer;
use crate::config::{
    bios_dir, console_bios_dir, console_params_dir, console_roms_dir, ensure_dirs, AppSettings, ScreenMode, APP_AUTHOR,
    APP_VERSION, ASPECT_RATIOS, DMG_PALETTES, VIDEO_FILTERS,
};
use crate::core::libretro::{
    configure_gambatte_link, LibretroCore, PadInput, JOYPAD_A, JOYPAD_B, JOYPAD_DOWN, JOYPAD_L, JOYPAD_LEFT,
    JOYPAD_L2, JOYPAD_L3, JOYPAD_R, JOYPAD_R2, JOYPAD_R3, JOYPAD_RIGHT, JOYPAD_SELECT, JOYPAD_START, JOYPAD_UP, JOYPAD_X, JOYPAD_Y,
};
use crate::core_options;
use crate::covers::CoverDownloader;
use crate::n3ds;
use crate::net::link_cable::{LinkCableManager, LinkState};
use eframe::egui::{
    self, Color32, ColorImage, FontId, Key, Pos2, Rect, RichText, Rounding, Stroke, TextureHandle,
    TextureOptions, Vec2,
};
use crate::gamepad::{stick_value, Gamepads};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

mod pad;
mod panels;
mod play_input;
mod quick_menu;
mod themes_view;
mod touch;
#[cfg(feature = "uitest")]
mod uitest;
mod widgets;
use quick_menu::SLOTS;
use touch::TextField;
use widgets::*;

// Palette Carbone Sombre Pro (Rustation PC v3.0.3)
const BG_DEEP: Color32 = Color32::from_rgb(10, 12, 18); // #0a0c12
const BG_PANEL: Color32 = Color32::from_rgb(17, 21, 32); // #111520
const BG_CARD: Color32 = Color32::from_rgb(21, 25, 38); // #151926
const BG_CARD2: Color32 = Color32::from_rgb(27, 32, 50); // #1b2032
const LINE_SUBTLE: Color32 = Color32::from_rgb(40, 48, 70);
const ON_ACCENT: Color32 = Color32::from_rgb(8, 16, 36);
const ACCENT_OK: Color32 = Color32::from_rgb(56, 201, 138); // #38c98a
const ACCENT_GOLD: Color32 = Color32::from_rgb(226, 169, 72); // #e2a948
const ACCENT_RED: Color32 = Color32::from_rgb(229, 83, 101); // #e55365
const TEXT_MAIN: Color32 = Color32::from_rgb(241, 244, 251); // #f1f4fb
const TEXT_MUTED: Color32 = Color32::from_rgb(139, 148, 170); // #8b94aa

const ASSET_LOGO_PNG: &[u8] = include_bytes!("../../assets/logo.png");
const ASSET_GB_PNG: &[u8] = include_bytes!("../../assets/gb.png");
const ASSET_GBC_PNG: &[u8] = include_bytes!("../../assets/gbc.png");
const ASSET_GBA_PNG: &[u8] = include_bytes!("../../assets/gba.png");
const ASSET_NES_PNG: &[u8] = include_bytes!("../../assets/nes.png");
const ASSET_CTRL_GB_PNG: &[u8] = include_bytes!("../../assets/ctrl_gb.png");
const ASSET_CTRL_GBC_PNG: &[u8] = include_bytes!("../../assets/ctrl_gbc.png");
const ASSET_CTRL_GBA_PNG: &[u8] = include_bytes!("../../assets/ctrl_gba.png");
const ASSET_CTRL_NES_PNG: &[u8] = include_bytes!("../../assets/ctrl_nes.png");
const FONT_MONTSERRAT_BLACK: &[u8] = include_bytes!("../../assets/Montserrat-Black.ttf");

/// Ce que l'on fera des fichiers choisis. Sur Android, la réponse arrive plusieurs images plus tard.
enum PickFor {
    RomFolder(Option<ConsoleCategory>),
    Install(ConsoleCategory),
    Rom(bool),
    Cover(String, PathBuf),
    Bios(ConsoleCategory, BiosSpec),
    BiosMulti(ConsoleCategory),
    SwitchKey(&'static str),
    SwitchFirmwareZip,
    LosslessExe,
    Theme,
    Custom(usize),
}

#[derive(Clone, Copy)]
struct BiosSpec {
    file_name: &'static str,
    sub_dir: &'static str,
    label: &'static str,
    required: bool,
    exact_rename: bool,
}

struct ControllerHotspot {
    action: &'static str,
    label: &'static str,
    nx: f32,
    ny: f32,
    rx: f32,
    ry: f32,
}

const GB_HOTSPOTS: &[ControllerHotspot] = &[
    ControllerHotspot { action: "up", label: "Haut", nx: 0.213, ny: 0.232, rx: 0.068, ry: 0.072 },
    ControllerHotspot { action: "down", label: "Bas", nx: 0.213, ny: 0.498, rx: 0.068, ry: 0.072 },
    ControllerHotspot { action: "left", label: "Gauche", nx: 0.123, ny: 0.365, rx: 0.068, ry: 0.072 },
    ControllerHotspot { action: "right", label: "Droite", nx: 0.303, ny: 0.365, rx: 0.068, ry: 0.072 },
    ControllerHotspot { action: "b", label: "B", nx: 0.682, ny: 0.427, rx: 0.082, ry: 0.105 },
    ControllerHotspot { action: "a", label: "A", nx: 0.848, ny: 0.303, rx: 0.082, ry: 0.105 },
    ControllerHotspot { action: "select", label: "Select", nx: 0.376, ny: 0.742, rx: 0.085, ry: 0.065 },
    ControllerHotspot { action: "start", label: "Start", nx: 0.568, ny: 0.752, rx: 0.085, ry: 0.065 },
];

const GBC_HOTSPOTS: &[ControllerHotspot] = &[
    ControllerHotspot { action: "up", label: "Haut", nx: 0.208, ny: 0.258, rx: 0.068, ry: 0.072 },
    ControllerHotspot { action: "down", label: "Bas", nx: 0.208, ny: 0.496, rx: 0.068, ry: 0.072 },
    ControllerHotspot { action: "left", label: "Gauche", nx: 0.123, ny: 0.377, rx: 0.068, ry: 0.072 },
    ControllerHotspot { action: "right", label: "Droite", nx: 0.293, ny: 0.377, rx: 0.068, ry: 0.072 },
    ControllerHotspot { action: "b", label: "B", nx: 0.674, ny: 0.418, rx: 0.082, ry: 0.105 },
    ControllerHotspot { action: "a", label: "A", nx: 0.862, ny: 0.324, rx: 0.082, ry: 0.105 },
    ControllerHotspot { action: "select", label: "Select", nx: 0.438, ny: 0.808, rx: 0.075, ry: 0.055 },
    ControllerHotspot { action: "start", label: "Start", nx: 0.596, ny: 0.808, rx: 0.075, ry: 0.055 },
];

const GBA_HOTSPOTS: &[ControllerHotspot] = &[
    ControllerHotspot { action: "l", label: "L", nx: 0.129, ny: 0.070, rx: 0.095, ry: 0.050 },
    ControllerHotspot { action: "r", label: "R", nx: 0.870, ny: 0.070, rx: 0.095, ry: 0.050 },
    ControllerHotspot { action: "up", label: "Haut", nx: 0.109, ny: 0.335, rx: 0.042, ry: 0.052 },
    ControllerHotspot { action: "down", label: "Bas", nx: 0.109, ny: 0.492, rx: 0.042, ry: 0.052 },
    ControllerHotspot { action: "left", label: "Gauche", nx: 0.063, ny: 0.415, rx: 0.042, ry: 0.052 },
    ControllerHotspot { action: "right", label: "Droite", nx: 0.156, ny: 0.415, rx: 0.042, ry: 0.052 },
    ControllerHotspot { action: "start", label: "Start", nx: 0.167, ny: 0.667, rx: 0.055, ry: 0.045 },
    ControllerHotspot { action: "select", label: "Select", nx: 0.154, ny: 0.780, rx: 0.055, ry: 0.045 },
    ControllerHotspot { action: "b", label: "B", nx: 0.847, ny: 0.442, rx: 0.052, ry: 0.068 },
    ControllerHotspot { action: "a", label: "A", nx: 0.939, ny: 0.414, rx: 0.052, ry: 0.068 },
];

const NES_HOTSPOTS: &[ControllerHotspot] = &[
    ControllerHotspot { action: "up", label: "Haut", nx: 0.174, ny: 0.437, rx: 0.048, ry: 0.095 },
    ControllerHotspot { action: "down", label: "Bas", nx: 0.174, ny: 0.753, rx: 0.048, ry: 0.095 },
    ControllerHotspot { action: "left", label: "Gauche", nx: 0.107, ny: 0.595, rx: 0.048, ry: 0.095 },
    ControllerHotspot { action: "right", label: "Droite", nx: 0.241, ny: 0.595, rx: 0.048, ry: 0.095 },
    ControllerHotspot { action: "select", label: "Select", nx: 0.400, ny: 0.703, rx: 0.052, ry: 0.075 },
    ControllerHotspot { action: "start", label: "Start", nx: 0.529, ny: 0.703, rx: 0.052, ry: 0.075 },
    ControllerHotspot { action: "b", label: "B", nx: 0.703, ny: 0.705, rx: 0.056, ry: 0.115 },
    ControllerHotspot { action: "a", label: "A", nx: 0.831, ny: 0.705, rx: 0.056, ry: 0.115 },
];

const EMU_SHORTCUT_ACTIONS: &[(&str, &str)] = &[
    ("turbo", "Turbo"),
    ("rewind", "Retour en arrière"),
    ("save_state", "Sauvegarde rapide"),
    ("load_state", "Chargement rapide"),
];

#[derive(PartialEq, Eq, Clone, Copy, Debug)]
enum BrandFilter {
    All,
    Nintendo,
    Sega,
    Sony,
    Microsoft,
}

#[derive(PartialEq, Eq, Hash, Clone, Copy, Debug)]
enum ConsoleCategory {
    GameBoy,
    GameBoyColor,
    Nes,
    Snes,
    Gba,
    VirtualBoy,
    N64,
    MasterSystem,
    GameGear,
    MegaDrive,
    MegaCd,
    Sega32x,
    Saturn,
    Dreamcast,
    GameCube,
    Ps1,
    Ps2,
    Psp,
    PsVita,
    NintendoDs,
    Nintendo3ds,
    #[cfg_attr(target_os = "android", allow(dead_code))]
    Switch,
    #[cfg_attr(target_os = "android", allow(dead_code))]
    Switch2,
    Xbox,
    Wii,
    #[cfg_attr(target_os = "android", allow(dead_code))]
    Ps3,
    #[cfg_attr(target_os = "android", allow(dead_code))]
    Ps4,
    #[cfg_attr(target_os = "android", allow(dead_code))]
    Xbox360,
}

const BRANDS: [(BrandFilter, &str); 5] = [
    (BrandFilter::All, "Toutes"),
    (BrandFilter::Nintendo, "Nintendo"),
    (BrandFilter::Sega, "SEGA"),
    (BrandFilter::Sony, "Sony"),
    (BrandFilter::Microsoft, "Microsoft"),
];

const ALL_CONSOLES: &[ConsoleCategory] = &[
    ConsoleCategory::GameBoy,
    ConsoleCategory::GameBoyColor,
    ConsoleCategory::Nes,
    ConsoleCategory::Snes,
    ConsoleCategory::Gba,
    ConsoleCategory::VirtualBoy,
    ConsoleCategory::N64,
    ConsoleCategory::GameCube,
    ConsoleCategory::Wii,
    ConsoleCategory::NintendoDs,
    ConsoleCategory::Nintendo3ds,
    #[cfg(not(target_os = "android"))]
    ConsoleCategory::Switch,
    #[cfg(not(target_os = "android"))]
    ConsoleCategory::Switch2,
    ConsoleCategory::MasterSystem,
    ConsoleCategory::GameGear,
    ConsoleCategory::MegaDrive,
    ConsoleCategory::MegaCd,
    ConsoleCategory::Sega32x,
    ConsoleCategory::Saturn,
    ConsoleCategory::Dreamcast,
    ConsoleCategory::Ps1,
    ConsoleCategory::Ps2,
    // Aucun moteur PlayStation 3, PlayStation 4, Switch ou Xbox 360 n'existe pour Android.
    #[cfg(not(target_os = "android"))]
    ConsoleCategory::Ps3,
    #[cfg(not(target_os = "android"))]
    ConsoleCategory::Ps4,
    ConsoleCategory::Psp,
    ConsoleCategory::PsVita,
    ConsoleCategory::Xbox,
    #[cfg(not(target_os = "android"))]
    ConsoleCategory::Xbox360,
];

impl ConsoleCategory {
    fn id(self) -> &'static str {
        match self {
            ConsoleCategory::GameBoy => "gb",
            ConsoleCategory::GameBoyColor => "gbc",
            ConsoleCategory::Nes => "nes",
            ConsoleCategory::Snes => "snes",
            ConsoleCategory::Gba => "gba",
            ConsoleCategory::VirtualBoy => "vb",
            ConsoleCategory::N64 => "n64",
            ConsoleCategory::GameCube => "gc",
            ConsoleCategory::MasterSystem => "sms",
            ConsoleCategory::GameGear => "gg",
            ConsoleCategory::MegaDrive => "md",
            ConsoleCategory::MegaCd => "mcd",
            ConsoleCategory::Sega32x => "32x",
            ConsoleCategory::Saturn => "saturn",
            ConsoleCategory::Dreamcast => "dc",
            ConsoleCategory::Ps1 => "ps1",
            ConsoleCategory::Ps2 => "ps2",
            ConsoleCategory::Psp => "psp",
            ConsoleCategory::PsVita => "psvita",
            ConsoleCategory::NintendoDs => "nds",
            ConsoleCategory::Nintendo3ds => "3ds",
            ConsoleCategory::Switch => "switch",
            ConsoleCategory::Switch2 => "switch2",
            ConsoleCategory::Xbox => "xbox",
            ConsoleCategory::Wii => "wii",
            ConsoleCategory::Ps3 => "ps3",
            ConsoleCategory::Ps4 => "ps4",
            ConsoleCategory::Xbox360 => "x360",
        }
    }

    fn brand(self) -> BrandFilter {
        match self {
            ConsoleCategory::GameBoy
            | ConsoleCategory::GameBoyColor
            | ConsoleCategory::Nes
            | ConsoleCategory::Snes
            | ConsoleCategory::Gba
            | ConsoleCategory::VirtualBoy
            | ConsoleCategory::N64
            | ConsoleCategory::GameCube
            | ConsoleCategory::Wii
            | ConsoleCategory::NintendoDs
            | ConsoleCategory::Nintendo3ds
            | ConsoleCategory::Switch
            | ConsoleCategory::Switch2 => BrandFilter::Nintendo,
            ConsoleCategory::MasterSystem
            | ConsoleCategory::GameGear
            | ConsoleCategory::MegaDrive
            | ConsoleCategory::MegaCd
            | ConsoleCategory::Sega32x
            | ConsoleCategory::Saturn
            | ConsoleCategory::Dreamcast => BrandFilter::Sega,
            ConsoleCategory::Ps1 | ConsoleCategory::Ps2 | ConsoleCategory::Ps3 | ConsoleCategory::Ps4 | ConsoleCategory::Psp | ConsoleCategory::PsVita => BrandFilter::Sony,
            ConsoleCategory::Xbox | ConsoleCategory::Xbox360 => BrandFilter::Microsoft,
        }
    }

    fn name(self) -> &'static str {
        match self {
            ConsoleCategory::GameBoy => "Game Boy",
            ConsoleCategory::GameBoyColor => "Game Boy Color",
            ConsoleCategory::Nes => "Nintendo NES",
            ConsoleCategory::Snes => "Super Nintendo",
            ConsoleCategory::Gba => "Game Boy Advance",
            ConsoleCategory::VirtualBoy => "Virtual Boy",
            ConsoleCategory::N64 => "Nintendo 64",
            ConsoleCategory::GameCube => "Nintendo GameCube",
            ConsoleCategory::MasterSystem => "SEGA Master System",
            ConsoleCategory::GameGear => "SEGA Game Gear",
            ConsoleCategory::MegaDrive => "SEGA Mega Drive",
            ConsoleCategory::MegaCd => "SEGA Mega-CD",
            ConsoleCategory::Sega32x => "SEGA 32X",
            ConsoleCategory::Saturn => "SEGA Saturn",
            ConsoleCategory::Dreamcast => "SEGA Dreamcast",
            ConsoleCategory::Ps1 => "PlayStation",
            ConsoleCategory::Ps2 => "PlayStation 2",
            ConsoleCategory::Psp => "PlayStation Portable",
            ConsoleCategory::PsVita => "PlayStation Vita",
            ConsoleCategory::NintendoDs => "Nintendo DS",
            ConsoleCategory::Nintendo3ds => "Nintendo 3DS",
            ConsoleCategory::Switch => "Nintendo Switch",
            ConsoleCategory::Switch2 => "Nintendo Switch 2",
            ConsoleCategory::Xbox => "Microsoft Xbox",
            ConsoleCategory::Wii => "Nintendo Wii",
            ConsoleCategory::Ps3 => "PlayStation 3",
            ConsoleCategory::Ps4 => "PlayStation 4",
            ConsoleCategory::Xbox360 => "Microsoft Xbox 360",
        }
    }

    fn short_name(self) -> &'static str {
        match self {
            ConsoleCategory::GameBoy => "GB",
            ConsoleCategory::GameBoyColor => "GBC",
            ConsoleCategory::Nes => "NES",
            ConsoleCategory::Snes => "SNES",
            ConsoleCategory::Gba => "GBA",
            ConsoleCategory::VirtualBoy => "Virtual Boy",
            ConsoleCategory::N64 => "N64",
            ConsoleCategory::GameCube => "GameCube",
            ConsoleCategory::MasterSystem => "Master System",
            ConsoleCategory::GameGear => "Game Gear",
            ConsoleCategory::MegaDrive => "Mega Drive",
            ConsoleCategory::MegaCd => "Mega-CD",
            ConsoleCategory::Sega32x => "32X",
            ConsoleCategory::Saturn => "Saturn",
            ConsoleCategory::Dreamcast => "Dreamcast",
            ConsoleCategory::Ps1 => "PS1",
            ConsoleCategory::Ps2 => "PS2",
            ConsoleCategory::Psp => "PSP",
            ConsoleCategory::PsVita => "PS Vita",
            ConsoleCategory::NintendoDs => "DS",
            ConsoleCategory::Nintendo3ds => "3DS",
            ConsoleCategory::Switch => "Switch",
            ConsoleCategory::Switch2 => "Switch 2",
            ConsoleCategory::Xbox => "Xbox",
            ConsoleCategory::Wii => "Wii",
            ConsoleCategory::Ps3 => "PS3",
            ConsoleCategory::Ps4 => "PS4",
            ConsoleCategory::Xbox360 => "Xbox 360",
        }
    }

    fn extensions(self) -> &'static [&'static str] {
        match self {
            ConsoleCategory::GameBoy => &["gb"],
            ConsoleCategory::GameBoyColor => &["gbc"],
            ConsoleCategory::Nes => &["nes", "fds", "unf"],
            ConsoleCategory::Snes => &["sfc", "smc", "fig"],
            ConsoleCategory::Gba => &["gba"],
            ConsoleCategory::VirtualBoy => &["vb", "vboy"],
            ConsoleCategory::N64 => &["z64", "n64", "v64"],
            ConsoleCategory::GameCube => &["rvz", "iso", "gcm", "gcz", "ciso", "dol"],
            ConsoleCategory::MasterSystem => &["sms"],
            ConsoleCategory::GameGear => &["gg"],
            ConsoleCategory::MegaDrive => &["md", "gen", "smd", "bin"],
            ConsoleCategory::MegaCd => &["chd", "cue", "iso"],
            ConsoleCategory::Sega32x => &["32x"],
            ConsoleCategory::Saturn => &["chd", "cue", "iso", "mds"],
            ConsoleCategory::Dreamcast => &["chd", "gdi", "cdi", "cue"],
            ConsoleCategory::Ps1 => &["chd", "cue", "iso", "pbp", "bin", "m3u"],
            ConsoleCategory::Ps2 => &["iso", "chd", "cso", "bin"],
            ConsoleCategory::Psp => &["iso", "cso", "pbp", "chd", "prx"],
            ConsoleCategory::PsVita => &["vpk", "pkg"],
            ConsoleCategory::NintendoDs => &["nds", "dsi"],
            ConsoleCategory::Nintendo3ds => &["3ds", "3dsx", "cci", "cxi", "cia"],
            ConsoleCategory::Switch => &["nsp", "xci", "nro", "nca"],
            ConsoleCategory::Switch2 => &["nup", "nsp", "xci", "nca"],
            ConsoleCategory::Xbox => &["iso", "xiso"],
            ConsoleCategory::Wii => &["wbfs", "rvz", "iso", "wad", "wia", "gcz", "ciso", "dol"],
            ConsoleCategory::Ps3 => &["iso", "pkg", "sfb", "rap", "edat"],
            ConsoleCategory::Ps4 => &["bin", "pkg"],
            ConsoleCategory::Xbox360 => &["iso", "xex", "zar"],
        }
    }

    fn glow_colors(self) -> (Color32, Color32) {
        match self {
            ConsoleCategory::GameBoy => (Color32::from_rgb(110, 168, 255), Color32::from_rgb(132, 204, 22)),
            ConsoleCategory::GameBoyColor => (Color32::from_rgb(162, 92, 255), Color32::from_rgb(236, 72, 153)),
            ConsoleCategory::Nes => (Color32::from_rgb(239, 76, 86), Color32::from_rgb(200, 210, 228)),
            ConsoleCategory::Snes => (Color32::from_rgb(148, 114, 255), Color32::from_rgb(96, 165, 250)),
            ConsoleCategory::Gba => (Color32::from_rgb(99, 122, 255), Color32::from_rgb(56, 189, 248)),
            ConsoleCategory::VirtualBoy => (Color32::from_rgb(244, 63, 94), Color32::from_rgb(185, 28, 28)),
            ConsoleCategory::N64 => (Color32::from_rgb(34, 197, 94), Color32::from_rgb(239, 68, 68)),
            ConsoleCategory::GameCube => (Color32::from_rgb(139, 92, 246), Color32::from_rgb(99, 102, 241)),
            ConsoleCategory::MasterSystem => (Color32::from_rgb(56, 146, 255), Color32::from_rgb(239, 68, 68)),
            ConsoleCategory::GameGear => (Color32::from_rgb(59, 130, 246), Color32::from_rgb(34, 197, 94)),
            ConsoleCategory::MegaDrive => (Color32::from_rgb(56, 152, 255), Color32::from_rgb(234, 179, 8)),
            ConsoleCategory::MegaCd => (Color32::from_rgb(56, 189, 248), Color32::from_rgb(52, 211, 153)),
            ConsoleCategory::Sega32x => (Color32::from_rgb(245, 158, 11), Color32::from_rgb(239, 68, 68)),
            ConsoleCategory::Saturn => (Color32::from_rgb(79, 134, 255), Color32::from_rgb(129, 140, 248)),
            ConsoleCategory::Dreamcast => (Color32::from_rgb(251, 146, 60), Color32::from_rgb(56, 189, 248)),
            ConsoleCategory::Ps1 => (Color32::from_rgb(56, 189, 248), Color32::from_rgb(244, 63, 94)),
            ConsoleCategory::Ps2 => (Color32::from_rgb(59, 130, 246), Color32::from_rgb(37, 99, 235)),
            ConsoleCategory::Psp => (Color32::from_rgb(148, 163, 184), Color32::from_rgb(56, 189, 248)),
            ConsoleCategory::PsVita => (Color32::from_rgb(45, 128, 255), Color32::from_rgb(34, 211, 238)),
            ConsoleCategory::NintendoDs => (Color32::from_rgb(96, 190, 255), Color32::from_rgb(203, 213, 225)),
            ConsoleCategory::Nintendo3ds => (Color32::from_rgb(34, 211, 238), Color32::from_rgb(239, 68, 68)),
            ConsoleCategory::Switch => (Color32::from_rgb(230, 0, 18), Color32::from_rgb(0, 195, 227)),
            ConsoleCategory::Switch2 => (Color32::from_rgb(255, 72, 66), Color32::from_rgb(56, 212, 246)),
            ConsoleCategory::Xbox => (Color32::from_rgb(112, 200, 40), Color32::from_rgb(22, 163, 74)),
            ConsoleCategory::Wii => (Color32::from_rgb(56, 189, 248), Color32::from_rgb(226, 232, 240)),
            ConsoleCategory::Ps3 => (Color32::from_rgb(148, 163, 184), Color32::from_rgb(220, 60, 70)),
            ConsoleCategory::Ps4 => (Color32::from_rgb(0, 112, 209), Color32::from_rgb(56, 189, 248)),
            ConsoleCategory::Xbox360 => (Color32::from_rgb(132, 204, 22), Color32::from_rgb(226, 232, 240)),
        }
    }

    /// Proportions naturelles (largeur / hauteur) des jaquettes de cette console.
    fn cover_aspect(self) -> f32 {
        match self {
            ConsoleCategory::Switch | ConsoleCategory::Switch2 => 0.64,
            ConsoleCategory::Psp => 0.60,
            ConsoleCategory::Ps2
            | ConsoleCategory::GameCube
            | ConsoleCategory::Wii
            | ConsoleCategory::Xbox
            | ConsoleCategory::Xbox360
            | ConsoleCategory::Ps3
            | ConsoleCategory::Ps4
            | ConsoleCategory::PsVita
            | ConsoleCategory::Nes
            | ConsoleCategory::MasterSystem
            | ConsoleCategory::MegaDrive
            | ConsoleCategory::MegaCd
            | ConsoleCategory::Sega32x
            | ConsoleCategory::VirtualBoy => 0.71,
            ConsoleCategory::N64 | ConsoleCategory::Snes => 1.38,
            _ => 1.0,
        }
    }

    fn from_extension(ext: &str, fallback: ConsoleCategory) -> Option<ConsoleCategory> {
        match ext.to_ascii_lowercase().as_str() {
            "gb" => Some(ConsoleCategory::GameBoy),
            "gbc" => Some(ConsoleCategory::GameBoyColor),
            "nes" | "fds" | "unf" => Some(ConsoleCategory::Nes),
            "sfc" | "smc" | "fig" => Some(ConsoleCategory::Snes),
            "gba" => Some(ConsoleCategory::Gba),
            "vb" | "vboy" => Some(ConsoleCategory::VirtualBoy),
            "z64" | "n64" | "v64" => Some(ConsoleCategory::N64),
            "rvz" | "gcm" | "gcz" | "ciso" | "dol" => Some(ConsoleCategory::GameCube),
            "sms" => Some(ConsoleCategory::MasterSystem),
            "gg" => Some(ConsoleCategory::GameGear),
            "md" | "gen" | "smd" => Some(ConsoleCategory::MegaDrive),
            "32x" => Some(ConsoleCategory::Sega32x),
            "cdi" | "gdi" => Some(ConsoleCategory::Dreamcast),
            "nds" | "dsi" => Some(ConsoleCategory::NintendoDs),
            "3ds" | "3dsx" | "cci" | "cxi" | "cia" | "app" => Some(ConsoleCategory::Nintendo3ds),
            "nup" => Some(ConsoleCategory::Switch2),
            "nsp" | "xci" | "nro" | "nso" | "nca" => {
                if fallback == ConsoleCategory::Switch2 {
                    Some(ConsoleCategory::Switch2)
                } else {
                    Some(ConsoleCategory::Switch)
                }
            }
            "wbfs" | "wad" | "wia" => Some(ConsoleCategory::Wii),
            "xex" | "zar" => Some(ConsoleCategory::Xbox360),
            "vpk" => Some(ConsoleCategory::PsVita),
            "pkg" => match fallback {
                ConsoleCategory::Ps3 | ConsoleCategory::Ps4 | ConsoleCategory::PsVita => Some(fallback),
                _ => Some(ConsoleCategory::PsVita),
            },
            "prx" => Some(ConsoleCategory::Psp),
            "xiso" => Some(ConsoleCategory::Xbox),
            "pbp" if fallback == ConsoleCategory::Psp => Some(fallback),
            "cso" if fallback == ConsoleCategory::Psp => Some(fallback),
            "pbp" | "m3u" => Some(ConsoleCategory::Ps1),
            "cso" => Some(ConsoleCategory::Ps2),
            "bin" => {
                if matches!(fallback, ConsoleCategory::Ps1 | ConsoleCategory::Ps2 | ConsoleCategory::Ps4) {
                    Some(fallback)
                } else {
                    Some(ConsoleCategory::MegaDrive)
                }
            }
            "chd" | "cue" | "iso" | "mds" => {
                if matches!(
                    fallback,
                    ConsoleCategory::MegaCd
                        | ConsoleCategory::Saturn
                        | ConsoleCategory::Dreamcast
                        | ConsoleCategory::GameCube
                        | ConsoleCategory::Ps1
                        | ConsoleCategory::Ps2
                        | ConsoleCategory::Psp
                        | ConsoleCategory::Xbox
                        | ConsoleCategory::Wii
                        | ConsoleCategory::Ps3
                        | ConsoleCategory::Xbox360
                ) {
                    Some(fallback)
                } else {
                    Some(ConsoleCategory::Ps1)
                }
            }
            _ => None,
        }
    }

    fn buttons(self) -> &'static [(&'static str, &'static str)] {
        match self {
            ConsoleCategory::GameBoy | ConsoleCategory::GameBoyColor | ConsoleCategory::Nes => &[
                ("up", "D-Pad Haut"),
                ("down", "D-Pad Bas"),
                ("left", "D-Pad Gauche"),
                ("right", "D-Pad Droite"),
                ("b", "Bouton B"),
                ("a", "Bouton A"),
                ("select", "Select"),
                ("start", "Start"),
            ],
            ConsoleCategory::Snes => &[
                ("up", "D-Pad Haut"),
                ("down", "D-Pad Bas"),
                ("left", "D-Pad Gauche"),
                ("right", "D-Pad Droite"),
                ("b", "Bouton B"),
                ("a", "Bouton A"),
                ("y", "Bouton Y"),
                ("x", "Bouton X"),
                ("l", "Gâchette L"),
                ("r", "Gâchette R"),
                ("select", "Select"),
                ("start", "Start"),
            ],
            ConsoleCategory::Gba => &[
                ("up", "D-Pad Haut"),
                ("down", "D-Pad Bas"),
                ("left", "D-Pad Gauche"),
                ("right", "D-Pad Droite"),
                ("b", "Bouton B"),
                ("a", "Bouton A"),
                ("l", "Gâchette L"),
                ("r", "Gâchette R"),
                ("select", "Select"),
                ("start", "Start"),
            ],
            ConsoleCategory::VirtualBoy => &[
                ("up", "D-Pad G Haut"),
                ("down", "D-Pad G Bas"),
                ("left", "D-Pad G Gauche"),
                ("right", "D-Pad G Droite"),
                ("b", "Bouton B"),
                ("a", "Bouton A"),
                ("l", "Gâchette L"),
                ("r", "Gâchette R"),
                ("x", "D-Pad D Haut"),
                ("y", "D-Pad D Bas"),
                ("select", "Select"),
                ("start", "Start"),
            ],
            ConsoleCategory::MasterSystem => &[
                ("up", "D-Pad Haut"),
                ("down", "D-Pad Bas"),
                ("left", "D-Pad Gauche"),
                ("right", "D-Pad Droite"),
                ("b", "Bouton 1"),
                ("a", "Bouton 2"),
                ("start", "Pause"),
            ],
            ConsoleCategory::GameGear => &[
                ("up", "D-Pad Haut"),
                ("down", "D-Pad Bas"),
                ("left", "D-Pad Gauche"),
                ("right", "D-Pad Droite"),
                ("b", "Bouton 1"),
                ("a", "Bouton 2"),
                ("start", "Start"),
            ],
            ConsoleCategory::MegaDrive | ConsoleCategory::MegaCd | ConsoleCategory::Sega32x => &[
                ("up", "D-Pad Haut"),
                ("down", "D-Pad Bas"),
                ("left", "D-Pad Gauche"),
                ("right", "D-Pad Droite"),
                ("y", "Bouton A"),
                ("b", "Bouton B"),
                ("a", "Bouton C"),
                ("l", "Bouton X"),
                ("x", "Bouton Y"),
                ("r", "Bouton Z"),
                ("start", "Start"),
                ("select", "Mode"),
            ],
            ConsoleCategory::Saturn => &[
                ("up", "D-Pad Haut"),
                ("down", "D-Pad Bas"),
                ("left", "D-Pad Gauche"),
                ("right", "D-Pad Droite"),
                ("y", "Bouton A"),
                ("b", "Bouton B"),
                ("a", "Bouton C"),
                ("l", "Bouton X"),
                ("x", "Bouton Y"),
                ("r", "Bouton Z"),
                ("select", "Gâchette L"),
                ("start", "Start"),
            ],
            ConsoleCategory::N64 => &[
                ("up", "Croix haut"),
                ("down", "Croix bas"),
                ("left", "Croix gauche"),
                ("right", "Croix droite"),
                ("b", "Bouton A"),
                ("y", "Bouton B"),
                ("l2", "Gâchette Z"),
                ("l", "Gâchette L"),
                ("r", "Gâchette R"),
                ("start", "Start"),
                ("rs_up", "C haut"),
                ("rs_down", "C bas"),
                ("rs_left", "C gauche"),
                ("rs_right", "C droite"),
            ],
            ConsoleCategory::GameCube => &[
                ("up", "Croix haut"),
                ("down", "Croix bas"),
                ("left", "Croix gauche"),
                ("right", "Croix droite"),
                ("a", "Bouton A"),
                ("b", "Bouton B"),
                ("x", "Bouton X"),
                ("y", "Bouton Y"),
                ("l2", "Gâchette L"),
                ("r2", "Gâchette R"),
                ("r", "Bouton Z"),
                ("start", "Start"),
                ("rs_up", "Stick C haut"),
                ("rs_down", "Stick C bas"),
                ("rs_left", "Stick C gauche"),
                ("rs_right", "Stick C droite"),
            ],
            ConsoleCategory::Dreamcast => &[
                ("up", "Croix haut"),
                ("down", "Croix bas"),
                ("left", "Croix gauche"),
                ("right", "Croix droite"),
                ("b", "Bouton A"),
                ("a", "Bouton B"),
                ("y", "Bouton X"),
                ("x", "Bouton Y"),
                ("l2", "Gâchette L"),
                ("r2", "Gâchette R"),
                ("start", "Start"),
            ],
            ConsoleCategory::Psp => &[
                ("up", "Croix haut"),
                ("down", "Croix bas"),
                ("left", "Croix gauche"),
                ("right", "Croix droite"),
                ("b", "Croix (×)"),
                ("a", "Rond (○)"),
                ("y", "Carré (□)"),
                ("x", "Triangle (△)"),
                ("l", "L"),
                ("r", "R"),
                ("select", "Select"),
                ("start", "Start"),
            ],
            ConsoleCategory::PsVita => &[
                ("up", "Croix haut"),
                ("down", "Croix bas"),
                ("left", "Croix gauche"),
                ("right", "Croix droite"),
                ("b", "Croix (×)"),
                ("a", "Rond (○)"),
                ("y", "Carré (□)"),
                ("x", "Triangle (△)"),
                ("l", "L"),
                ("r", "R"),
                ("select", "Select"),
                ("start", "Start"),
                ("rs_up", "Stick droit haut"),
                ("rs_down", "Stick droit bas"),
                ("rs_left", "Stick droit gauche"),
                ("rs_right", "Stick droit droite"),
            ],
            ConsoleCategory::NintendoDs => &[
                ("up", "Croix haut"),
                ("down", "Croix bas"),
                ("left", "Croix gauche"),
                ("right", "Croix droite"),
                ("b", "Bouton B"),
                ("a", "Bouton A"),
                ("y", "Bouton Y"),
                ("x", "Bouton X"),
                ("l", "Gâchette L"),
                ("r", "Gâchette R"),
                ("select", "Select"),
                ("start", "Start"),
            ],
            ConsoleCategory::Nintendo3ds => &[
                ("up", "Croix haut"),
                ("down", "Croix bas"),
                ("left", "Croix gauche"),
                ("right", "Croix droite"),
                ("b", "Bouton B"),
                ("a", "Bouton A"),
                ("y", "Bouton Y"),
                ("x", "Bouton X"),
                ("l", "Gâchette L"),
                ("r", "Gâchette R"),
                ("l2", "ZL"),
                ("r2", "ZR"),
                ("select", "Select"),
                ("start", "Start"),
                ("rs_up", "C-stick haut"),
                ("rs_down", "C-stick bas"),
                ("rs_left", "C-stick gauche"),
                ("rs_right", "C-stick droite"),
            ],
            ConsoleCategory::Wii => &[
                ("up", "Croix haut"),
                ("down", "Croix bas"),
                ("left", "Croix gauche"),
                ("right", "Croix droite"),
                ("a", "Bouton A (2 à l'horizontale)"),
                ("b", "Bouton B (1 à l'horizontale)"),
                ("x", "C du Nunchuk, 1 ou X"),
                ("y", "Z du Nunchuk, 2 ou Y"),
                ("l", "− avec le Nunchuk"),
                ("r", "+ avec le Nunchuk"),
                ("l2", "Secouer le Nunchuk"),
                ("r2", "Secouer la Wiimote"),
                ("r3", "Home"),
                ("select", "− (2 avec le Nunchuk)"),
                ("start", "+ (1 avec le Nunchuk)"),
                ("rs_up", "Pointer plus haut"),
                ("rs_down", "Pointer plus bas"),
                ("rs_left", "Pointer à gauche"),
                ("rs_right", "Pointer à droite"),
            ],
            ConsoleCategory::Xbox360 => &[
                ("up", "Croix haut"),
                ("down", "Croix bas"),
                ("left", "Croix gauche"),
                ("right", "Croix droite"),
                ("b", "Bouton A"),
                ("a", "Bouton B"),
                ("y", "Bouton X"),
                ("x", "Bouton Y"),
                ("l", "LB"),
                ("r", "RB"),
                ("l2", "Gâchette LT"),
                ("r2", "Gâchette RT"),
                ("l3", "Stick gauche (clic)"),
                ("r3", "Stick droit (clic)"),
                ("select", "Back"),
                ("start", "Start"),
                ("rs_up", "Stick droit haut"),
                ("rs_down", "Stick droit bas"),
                ("rs_left", "Stick droit gauche"),
                ("rs_right", "Stick droit droite"),
            ],
            ConsoleCategory::Xbox => &[
                ("up", "Croix haut"),
                ("down", "Croix bas"),
                ("left", "Croix gauche"),
                ("right", "Croix droite"),
                ("b", "Bouton A"),
                ("a", "Bouton B"),
                ("y", "Bouton X"),
                ("x", "Bouton Y"),
                ("l", "Bouton blanc"),
                ("r", "Bouton noir"),
                ("l2", "Gâchette gauche"),
                ("r2", "Gâchette droite"),
                ("l3", "Stick gauche (clic)"),
                ("r3", "Stick droit (clic)"),
                ("select", "Back"),
                ("start", "Start"),
                ("rs_up", "Stick droit haut"),
                ("rs_down", "Stick droit bas"),
                ("rs_left", "Stick droit gauche"),
                ("rs_right", "Stick droit droite"),
            ],
            ConsoleCategory::Ps1 | ConsoleCategory::Ps2 | ConsoleCategory::Ps3 => &[
                ("up", "D-Pad Haut"),
                ("down", "D-Pad Bas"),
                ("left", "D-Pad Gauche"),
                ("right", "D-Pad Droite"),
                ("b", "Croix (×)"),
                ("a", "Rond (○)"),
                ("y", "Carré (□)"),
                ("x", "Triangle (△)"),
                ("l", "L1"),
                ("r", "R1"),
                ("l2", "L2"),
                ("r2", "R2"),
                ("l3", "L3"),
                ("r3", "R3"),
                ("select", "Select"),
                ("start", "Start"),
                ("rs_up", "Stick droit haut"),
                ("rs_down", "Stick droit bas"),
                ("rs_left", "Stick droit gauche"),
                ("rs_right", "Stick droit droite"),
            ],
            ConsoleCategory::Ps4 => &[
                ("up", "D-Pad Haut"),
                ("down", "D-Pad Bas"),
                ("left", "D-Pad Gauche"),
                ("right", "D-Pad Droite"),
                ("b", "Croix (×)"),
                ("a", "Rond (○)"),
                ("y", "Carré (□)"),
                ("x", "Triangle (△)"),
                ("l", "L1"),
                ("r", "R1"),
                ("l2", "L2"),
                ("r2", "R2"),
                ("l3", "L3"),
                ("r3", "R3"),
                ("select", "Share"),
                ("start", "Options"),
                ("rs_up", "Stick droit haut"),
                ("rs_down", "Stick droit bas"),
                ("rs_left", "Stick droit gauche"),
                ("rs_right", "Stick droit droite"),
            ],
            ConsoleCategory::Switch | ConsoleCategory::Switch2 => &[
                ("ls_up", "Stick gauche haut"),
                ("ls_down", "Stick gauche bas"),
                ("ls_left", "Stick gauche gauche"),
                ("ls_right", "Stick gauche droite"),
                ("up", "Croix haut"),
                ("down", "Croix bas"),
                ("left", "Croix gauche"),
                ("right", "Croix droite"),
                ("b", "Bouton B"),
                ("a", "Bouton A"),
                ("y", "Bouton Y"),
                ("x", "Bouton X"),
                ("l", "Bouton L"),
                ("r", "Bouton R"),
                ("l2", "Gâchette ZL"),
                ("r2", "Gâchette ZR"),
                ("l3", "Stick gauche (clic)"),
                ("r3", "Stick droit (clic)"),
                ("select", "Moins (−)"),
                ("start", "Plus (+)"),
                ("rs_up", "Stick droit haut"),
                ("rs_down", "Stick droit bas"),
                ("rs_left", "Stick droit gauche"),
                ("rs_right", "Stick droit droite"),
            ],
        }
    }

    fn hotspots(self) -> &'static [ControllerHotspot] {
        match self {
            ConsoleCategory::GameBoy => GB_HOTSPOTS,
            ConsoleCategory::GameBoyColor => GBC_HOTSPOTS,
            ConsoleCategory::Gba => GBA_HOTSPOTS,
            ConsoleCategory::Nes => NES_HOTSPOTS,
            _ => &[],
        }
    }

    fn default_bios_subdir(self) -> &'static str {
        match self {
            ConsoleCategory::Dreamcast => "dc",
            ConsoleCategory::Ps2 => "pcsx2/bios",
            ConsoleCategory::Ps4 => "shadPS4",
            ConsoleCategory::GameCube => "dolphin-emu/Sys/GC/EUR",
            ConsoleCategory::PsVita => "vita3k",
            ConsoleCategory::Xbox => "xemu",
            ConsoleCategory::Nintendo3ds => "azahar/sysdata",
            ConsoleCategory::Switch | ConsoleCategory::Switch2 => "eglantine/keys",
            _ => "",
        }
    }

    fn bios_specs(self) -> &'static [BiosSpec] {
        match self {
            ConsoleCategory::GameBoy => &[
                BiosSpec { file_name: "gb_bios.bin", sub_dir: "", label: "Boot ROM Game Boy (Logo Nintendo au démarrage)", required: false, exact_rename: true },
            ],
            ConsoleCategory::GameBoyColor => &[
                BiosSpec { file_name: "gbc_bios.bin", sub_dir: "", label: "Boot ROM Game Boy Color (Logo couleur au démarrage)", required: false, exact_rename: true },
            ],
            ConsoleCategory::Nes => &[
                BiosSpec { file_name: "disksys.rom", sub_dir: "", label: "BIOS Famicom Disk System (pour les jeux .fds)", required: false, exact_rename: true },
            ],
            ConsoleCategory::Gba => &[
                BiosSpec { file_name: "gba_bios.bin", sub_dir: "", label: "BIOS Game Boy Advance (Logo GBA + compatibilité max)", required: false, exact_rename: true },
            ],
            ConsoleCategory::MasterSystem => &[
                BiosSpec { file_name: "bios_E.sms", sub_dir: "", label: "BIOS Master System Europe (Optionnel)", required: false, exact_rename: true },
                BiosSpec { file_name: "bios_U.sms", sub_dir: "", label: "BIOS Master System USA (Optionnel)", required: false, exact_rename: true },
            ],
            ConsoleCategory::GameGear => &[
                BiosSpec { file_name: "bios.gg", sub_dir: "", label: "BIOS SEGA Game Gear (Optionnel)", required: false, exact_rename: true },
            ],
            ConsoleCategory::MegaCd => &[
                BiosSpec { file_name: "bios_CD_E.bin", sub_dir: "", label: "BIOS SEGA Mega-CD Europe (PAL)", required: true, exact_rename: true },
                BiosSpec { file_name: "bios_CD_U.bin", sub_dir: "", label: "BIOS SEGA CD USA (NTSC-U)", required: true, exact_rename: true },
                BiosSpec { file_name: "bios_CD_J.bin", sub_dir: "", label: "BIOS Mega-CD Japon (NTSC-J)", required: false, exact_rename: true },
            ],
            ConsoleCategory::Saturn => &[
                BiosSpec { file_name: "saturn_bios.bin", sub_dir: "", label: "BIOS SEGA Saturn (Yabause / recommandé)", required: true, exact_rename: true },
                BiosSpec { file_name: "mpr-17933.bin", sub_dir: "", label: "BIOS SEGA Saturn USA/EUR (Mednafen)", required: false, exact_rename: true },
                BiosSpec { file_name: "sega_101.bin", sub_dir: "", label: "BIOS SEGA Saturn Japon (Mednafen)", required: false, exact_rename: true },
            ],
            ConsoleCategory::Dreamcast => &[
                BiosSpec { file_name: "dc_boot.bin", sub_dir: "dc", label: "BIOS SEGA Dreamcast (Boot principal dans dc/)", required: true, exact_rename: true },
                BiosSpec { file_name: "dc_flash.bin", sub_dir: "dc", label: "Mémoire Flash Dreamcast (Réglages/Horloge dans dc/)", required: true, exact_rename: true },
            ],
            ConsoleCategory::GameCube => &[
                BiosSpec { file_name: "IPL.bin", sub_dir: "dolphin-emu/Sys/GC/EUR", label: "Menu IPL GameCube Europe (Optionnel - boot cube 3D)", required: false, exact_rename: true },
                BiosSpec { file_name: "IPL.bin", sub_dir: "dolphin-emu/Sys/GC/USA", label: "Menu IPL GameCube USA (Optionnel)", required: false, exact_rename: true },
            ],
            ConsoleCategory::Ps1 => &[
                BiosSpec { file_name: "scph5501.bin", sub_dir: "", label: "BIOS PlayStation 1 USA (recommandé)", required: false, exact_rename: true },
                BiosSpec { file_name: "scph5502.bin", sub_dir: "", label: "BIOS PlayStation 1 Europe (PAL)", required: false, exact_rename: true },
                BiosSpec { file_name: "scph5500.bin", sub_dir: "", label: "BIOS PlayStation 1 Japon (NTSC-J)", required: false, exact_rename: true },
            ],
            ConsoleCategory::Ps2 => &[
                BiosSpec { file_name: "*.bin", sub_dir: "pcsx2/bios", label: "BIOS PlayStation 2 (ex: scph39001.bin, scph70012.bin dans pcsx2/bios/)", required: true, exact_rename: false },
            ],
            ConsoleCategory::PsVita => &[
                BiosSpec { file_name: "preinst.pup", sub_dir: "vita3k", label: "Système PS Vita, première partie", required: true, exact_rename: true },
                BiosSpec { file_name: "firmware.pup", sub_dir: "vita3k", label: "Système PS Vita (PSVUPDAT.PUP)", required: true, exact_rename: true },
                BiosSpec { file_name: "font.pup", sub_dir: "vita3k", label: "Polices du système PS Vita", required: true, exact_rename: true },
            ],
            ConsoleCategory::Xbox => &[
                BiosSpec { file_name: "mcpx_1.0.bin", sub_dir: "xemu", label: "Programme de démarrage de la Xbox (512 octets)", required: true, exact_rename: true },
                BiosSpec { file_name: "Complex_4627v1.03.bin", sub_dir: "xemu", label: "BIOS Xbox (version Complex 4627)", required: true, exact_rename: true },
            ],
            ConsoleCategory::Nintendo3ds => &[
                BiosSpec { file_name: "aes_keys.txt", sub_dir: "azahar/sysdata", label: "Clés de ta console (aes_keys.txt ou keys.txt) pour déchiffrer jeux et .cia", required: false, exact_rename: true },
                BiosSpec { file_name: "seeddb.bin", sub_dir: "azahar/sysdata", label: "Complément demandé par quelques jeux chiffrés", required: false, exact_rename: true },
                BiosSpec { file_name: "ctr-common-1-cert.bin", sub_dir: "azahar/sysdata", label: "Certificat client SSL (ctrcertif / ClCertA : ctr-common-1-cert.bin)", required: false, exact_rename: true },
                BiosSpec { file_name: "ctr-common-1-key.bin", sub_dir: "azahar/sysdata", label: "Clé privée SSL ClCertA (ctr-common-1-key.bin)", required: false, exact_rename: true },
                BiosSpec { file_name: "ctrcert.bin", sub_dir: "azahar/sysdata", label: "Certificat console CTCert (ctrcert.bin, optionnel pour online/Pretendo)", required: false, exact_rename: true },
                BiosSpec { file_name: "LocalFriendCodeSeed_B", sub_dir: "azahar/nand/rw/sys", label: "Graine code ami (localseed : LocalFriendCodeSeed_B ou _A)", required: false, exact_rename: true },
                BiosSpec { file_name: "movable.sed", sub_dir: "azahar/nand/private", label: "Identité console et liste d'amis (localfriends / movable.sed)", required: false, exact_rename: true },
                BiosSpec { file_name: "SecureInfo_A", sub_dir: "azahar/nand/rw/sys", label: "Région et numéro de série NAND (SecureInfo_A ou _B)", required: false, exact_rename: true },
                BiosSpec { file_name: "00000000", sub_dir: "azahar/nand/data/00000000000000000000000000000000/sysdata/00010032", label: "Données Amis NAND (localfriends / sysdata 00010032)", required: false, exact_rename: true },
                BiosSpec { file_name: "otp.bin", sub_dir: "azahar/sysdata", label: "Empreinte matérielle OTP (otp.bin, 256 octets, lu par Azahar)", required: false, exact_rename: true },
                BiosSpec { file_name: "shared_font.bin", sub_dir: "azahar/sysdata", label: "Police système 3DS (optionnelle, pour applets et dialogues)", required: false, exact_rename: true },
            ],
            ConsoleCategory::NintendoDs => &[
                BiosSpec { file_name: "bios7.bin", sub_dir: "", label: "BIOS DS, processeur ARM7 (16 Ko)", required: false, exact_rename: true },
                BiosSpec { file_name: "bios9.bin", sub_dir: "", label: "BIOS DS, processeur ARM9 (4 Ko)", required: false, exact_rename: true },
                BiosSpec { file_name: "firmware.bin", sub_dir: "", label: "Menu et réglages de la DS (128 à 512 Ko)", required: false, exact_rename: true },
            ],
            ConsoleCategory::Ps3 => &[
                BiosSpec { file_name: "PS3UPDAT.PUP", sub_dir: "", label: "Système PlayStation 3", required: true, exact_rename: true },
            ],
            ConsoleCategory::Ps4 => &[
                BiosSpec { file_name: "pkg_keys.txt", sub_dir: "shadPS4", label: "Clés PKG PlayStation 4 (optionnel pour paquets .pkg)", required: false, exact_rename: true },
            ],
            ConsoleCategory::Switch | ConsoleCategory::Switch2 => &[],
            ConsoleCategory::Psp | ConsoleCategory::Wii | ConsoleCategory::Xbox360 => &[],
            ConsoleCategory::Snes | ConsoleCategory::VirtualBoy | ConsoleCategory::N64 | ConsoleCategory::MegaDrive | ConsoleCategory::Sega32x => &[],
        }
    }
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum ScreenView {
    Home,
    Library,
    Themes,
    Achievements,
    Play,
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum SettingsSection {
    // Paramètres généraux
    Audio,
    RetroAchievements,
    Display,
    // Paramètres d'une console
    Engine,
    Controls,
    Bios,
    Folders,
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum PauseTab {
    Game,
    Achievements,
    Link,
}

struct Toast {
    msg: String,
    color: Color32,
    until: Instant,
}

struct GameLaunchIntro {
    rom_path: PathBuf,
    console: ConsoleCategory,
    title: String,
    started_at: Instant,
    launched: bool,
}

const SPEED_MODES: &[u32] = &[1, 2, 4, 8];

pub struct RevolationNativeApp {
    settings: AppSettings,
    audio: NativeAudioEngine,
    audio_devices: Vec<String>,
    bgm: MenuBgmPlayer,
    last_hover_id: Option<egui::Id>,
    frame_hover_id: Option<egui::Id>,
    achievements: RetroAchievementsManager,
    covers: CoverDownloader,
    cover_textures: HashMap<PathBuf, TextureHandle>,
    cover_loaded_rev: u64,
    link_mgr: LinkCableManager,
    pads: Gamepads,
    pad_sticks: [f32; 4],
    fullscreen_at: Option<Instant>,
    fullscreen_done: bool,
    /// Installation de jeux 3DS et PlayStation 3 en cours.
    installer: Option<n3ds::Installer>,
    /// Installation de jeux / MAJ / DLC Switch & Switch 2 en cours.
    switch_installer: Option<(ConsoleCategory, crate::eglantine::Installer)>,
    /// État de la recherche ou du téléchargement de mise à jour Switch / Switch 2 (Eden / Eglantine).
    eglantine_update: Option<(crate::eglantine::SwitchEngine, std::sync::Arc<std::sync::Mutex<crate::eglantine::UpdateState>>)>,
    eglantine_use_pgo: bool,
    /// Vérification et téléchargement des mises à jour REVOLATION sur GitHub.
    app_update: Option<std::sync::Arc<std::sync::Mutex<crate::updater::AppUpdateState>>>,
    update_modal_open: bool,
    update_notified_tag: String,
    update_manual: bool,
    /// Session Eglantine intégrée à l'écran de jeu REVOLATION (Switch / Switch 2).
    #[cfg(not(target_os = "android"))]
    eglantine_session: Option<crate::eglantine_host::Session>,
    eglantine_title: String,
    hosted_frame_buf: Vec<u8>,
    egui_ctx: egui::Context,
    lossless_install: Option<crate::lossless::LosslessInstall>,
    lossless: crate::lossless::LosslessController,
    lossless_last_target: crate::config::LosslessMode,
    lossless_next_frame: Instant,
    /// Fichiers 3DS à déchiffrer ou à installer avant de jouer.
    locked_3ds: HashMap<PathBuf, n3ds::Kind>,
    last_3ds_error: Option<String>,
    gamepad_connected: bool,
    pad_pressed: HashSet<String>,
    pad_edge_prev: HashSet<String>,
    pad_nav_repeat_dir: Option<&'static str>,
    pad_nav_next_repeat: Instant,
    pad_drawer_idx: usize,
    pad_lib_idx: usize,
    pad_lib_sidebar: Option<usize>,
    pad_lib_scroll_offset: f32,
    pad_lib_need_scroll: bool,
    pad_pause_idx: usize,
    pad_combo_consumed: bool,

    view: ScreenView,
    paused: bool,
    pause_tab: PauseTab,

    // Tiroirs coulissants PC a droite (comme Rustation #pc-drawer et #v-settings)
    drawer_open: bool,
    drawer_anim: f32,
    settings_open: bool,
    settings_anim: f32,
    settings_section: SettingsSection,

    // Theme actif & illustrations consoles + manettes (PNG + glow)
    background: Option<Background>,
    themes: Vec<crate::themes::Theme>,
    theme_previews: HashMap<String, Option<TextureHandle>>,
    theme_delete: Option<String>,
    themes_custom_tab: bool,
    layout_channels: bool,
    channel_anim: f32,
    about_open: bool,
    tex_logo: Option<TextureHandle>,
    tex_gb: Option<TextureHandle>,
    tex_gbc: Option<TextureHandle>,
    tex_gba: Option<TextureHandle>,
    tex_nes: Option<TextureHandle>,
    tex_ctrl_gb: Option<TextureHandle>,
    tex_ctrl_gbc: Option<TextureHandle>,
    tex_ctrl_gba: Option<TextureHandle>,
    tex_ctrl_nes: Option<TextureHandle>,
    start_instant: Instant,

    // Carrousel multi-consoles (Nintendo & SEGA 8-16-32 bits) avec animation swipe spring
    brand_filter: BrandFilter,
    selected_console: ConsoleCategory,
    console_anim: f32,
    console_anim_vel: f32,
    console_select_pulse: f32,
    console_open_anim: Option<(ConsoleCategory, f32)>,
    startup_intro: Option<Instant>,
    closing_outro: Option<Instant>,
    allow_close: bool,
    game_launch_intro: Option<GameLaunchIntro>,
    library_enter_anim: f32,
    tile_hover_anims: HashMap<egui::Id, f32>,
    tile_sheen_anims: HashMap<egui::Id, f32>,
    swipe_drag_x: f32,
    swipe_dragging: bool,

    core: Option<LibretroCore>,
    active_play_console: ConsoleCategory,
    frame_tex: Option<TextureHandle>,
    /// Image du jeu restée dans la carte graphique : sa texture, son numéro pour egui et sa taille.
    frame_gpu: Option<(eframe::glow::Texture, egui::TextureId, Vec2)>,
    /// Durée moyenne entre deux images de l'écran.
    dt_avg: f64,
    roms: Vec<PathBuf>,
    roms_by_console: HashMap<ConsoleCategory, Vec<PathBuf>>,
    search_query: String,
    selected_rom: usize,
    active_slot: u8,
    speed_idx: usize,
    frame_dirty: bool,

    // Frame pacing exact a 59.7275 Hz (et debride pendant l'acceleration rapide)
    last_tick_time: Instant,
    frame_accum_secs: f64,
    fps_counter_frames: u32,
    fps_counter_start: Instant,
    measured_fps: f32,
    vsync_active: Option<bool>,
    monitor_hz: u32,
    monitor_hz_at: Instant,
    turbo_pacing_active: bool,
    next_turbo_present: Instant,
    turbo_audio_gap: bool,

    // UI states
    link_joining: bool,
    link_port: Option<u16>,
    link_code_input: String,
    ra_filter: u8, // 0=Tous, 1=Debloques, 2=Restants
    ra_password_input: String, // Memoire uniquement (jamais sauvegarde sur disque)
    /// Système d'une console en cours de téléchargement chez Sony.
    system_download: Option<(ConsoleCategory, std::sync::Arc<std::sync::Mutex<crate::firmware::State>>)>,
    language_cache: (&'static str, Vec<&'static crate::region::Language>, Vec<crate::region::Region>),
    settings_console: Option<ConsoleCategory>, // None : parametres generaux
    controls_pad_mode: bool,
    remapping: Option<(String, bool, String)>, // (console_id, is_keyboard, action_id)
    toasts: Vec<Toast>,
    badges: BadgeStore,
    cover_queue: Vec<(String, PathBuf)>,
    cover_tried: HashSet<PathBuf>,
    pad_wait_release: bool,
    pad_scroll_to: Option<Rect>,
    pad_ring: Option<egui::Id>,
    synthetic_keys: Vec<Key>,
    pending_pick: Option<PickFor>,
    pick_ready: Option<Vec<PathBuf>>,
    touch_ui: bool,
    touches: HashMap<u64, Pos2>,
    touch_held: HashSet<&'static str>,
    /// Doigt posé ailleurs que sur les boutons affichés.
    free_finger: Option<Pos2>,
    touch_screen: play_input::TouchScreen,
    #[cfg(target_os = "android")]
    touch_mouse: Option<u64>,
    #[cfg(target_os = "android")]
    text_target: Option<TextField>,
    #[cfg(target_os = "android")]
    android_pad: Vec<(String, bool)>,
    #[cfg(feature = "uitest")]
    uitest: Option<uitest::UiTest>,
}

impl RevolationNativeApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        ensure_dirs();
        ALL_CONSOLES.iter().for_each(|&c| Self::sync_bios_folder_static(c));
        let settings = AppSettings::load();
        let lossless_install = crate::lossless::detect(&settings.lossless_path);
        let audio = NativeAudioEngine::new_with_device(settings.volume, settings.muted, &settings.audio_output_device);
        let audio_devices = NativeAudioEngine::list_output_devices();
        let bgm = MenuBgmPlayer::new_with_device(
            settings.bgm_enabled && !settings.muted,
            settings.bgm_volume,
            settings.bgm_track.clone(),
            settings.ui_sfx_enabled && !settings.muted,
            settings.ui_sfx_volume,
            settings.audio_output_device.clone(),
        );
        let achievements = RetroAchievementsManager::new();
        let link_mgr = LinkCableManager::new();

        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = BG_DEEP;
        visuals.window_fill = BG_PANEL;
        visuals.window_rounding = Rounding::same(18.0);
        visuals.menu_rounding = Rounding::same(14.0);
        visuals.extreme_bg_color = Color32::from_rgb(12, 15, 24);
        visuals.widgets.inactive.bg_fill = BG_CARD2;
        visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_MAIN);
        visuals.widgets.inactive.rounding = Rounding::same(11.0);
        visuals.widgets.hovered.bg_fill = Color32::from_rgb(35, 42, 66);
        visuals.widgets.hovered.rounding = Rounding::same(11.0);
        visuals.widgets.active.bg_fill = Color32::from_rgb(44, 54, 84);
        visuals.widgets.active.rounding = Rounding::same(11.0);
        visuals.selection.bg_fill = accent();
        cc.egui_ctx.set_visuals(visuals);

        // Anti-aliasing & lissage doux des formes et bordures (combine avec 4x MSAA OpenGL)
        cc.egui_ctx.tessellation_options_mut(|opts| {
            opts.feathering = true;
            opts.feathering_size_in_pixels = 1.35;
            opts.prerasterized_discs = false;
        });

        // Police officielle Montserrat-Black calibree (centrage vertical propre + rendu aere)
        cc.egui_ctx.set_fonts(app_fonts());
        cc.egui_ctx.style_mut(|s| {
            s.spacing.button_padding = Vec2::new(12.0, 6.0);
            s.interaction.selectable_labels = false;
        });

        let initial_app_update = if !cfg!(feature = "uitest") && settings.check_updates_on_startup {
            #[cfg(not(target_os = "android"))]
            {
                let c = cc.egui_ctx.clone();
                Some(crate::updater::check_updates(APP_VERSION.to_string(), false, move || c.request_repaint()))
            }
            #[cfg(target_os = "android")]
            {
                None
            }
        } else {
            None
        };

        let mut app = Self {
            settings,
            audio,
            audio_devices,
            bgm,
            last_hover_id: None,
            frame_hover_id: None,
            achievements,
            covers: CoverDownloader::new(),
            cover_textures: HashMap::new(),
            cover_loaded_rev: 0,
            link_mgr,
            pads: Gamepads::new(),
            pad_sticks: [0.0; 4],
            fullscreen_at: None,
            fullscreen_done: false,
            installer: None,
            switch_installer: None,
            eglantine_update: None,
            eglantine_use_pgo: true,
            app_update: initial_app_update,
            update_modal_open: false,
            update_notified_tag: String::new(),
            update_manual: false,
            #[cfg(not(target_os = "android"))]
            eglantine_session: None,
            eglantine_title: String::new(),
            hosted_frame_buf: Vec::new(),
            egui_ctx: cc.egui_ctx.clone(),
            lossless_install,
            lossless: crate::lossless::LosslessController::new(),
            lossless_last_target: crate::config::LosslessMode::Off,
            lossless_next_frame: Instant::now(),
            locked_3ds: HashMap::new(),
            last_3ds_error: None,
            gamepad_connected: false,
            pad_pressed: HashSet::new(),
            pad_edge_prev: HashSet::new(),
            pad_nav_repeat_dir: None,
            pad_nav_next_repeat: Instant::now(),
            pad_drawer_idx: 0,
            pad_lib_idx: 0,
            pad_lib_sidebar: None,
            pad_lib_scroll_offset: 0.0,
            pad_lib_need_scroll: false,
            pad_pause_idx: 0,
            pad_combo_consumed: false,
            view: ScreenView::Home,
            paused: false,
            pause_tab: PauseTab::Game,
            drawer_open: false,
            drawer_anim: 0.0,
            settings_open: false,
            settings_anim: 0.0,
            settings_section: SettingsSection::Audio,
            background: None,
            themes: Vec::new(),
            theme_previews: HashMap::new(),
            theme_delete: None,
            themes_custom_tab: false,
            layout_channels: false,
            channel_anim: 0.0,
            about_open: false,
            tex_logo: load_embedded_png(&cc.egui_ctx, "revolation_logo_png", ASSET_LOGO_PNG),
            tex_gb: load_embedded_png(&cc.egui_ctx, "console_gb_png", ASSET_GB_PNG),
            tex_gbc: load_embedded_png(&cc.egui_ctx, "console_gbc_png", ASSET_GBC_PNG),
            tex_gba: load_embedded_png(&cc.egui_ctx, "console_gba_png", ASSET_GBA_PNG),
            tex_nes: load_embedded_png(&cc.egui_ctx, "console_nes_png", ASSET_NES_PNG),
            tex_ctrl_gb: load_embedded_png(&cc.egui_ctx, "ctrl_gb_png", ASSET_CTRL_GB_PNG),
            tex_ctrl_gbc: load_embedded_png(&cc.egui_ctx, "ctrl_gbc_png", ASSET_CTRL_GBC_PNG),
            tex_ctrl_gba: load_embedded_png(&cc.egui_ctx, "ctrl_gba_png", ASSET_CTRL_GBA_PNG),
            tex_ctrl_nes: load_embedded_png(&cc.egui_ctx, "ctrl_nes_png", ASSET_CTRL_NES_PNG),
            start_instant: Instant::now(),
            brand_filter: BrandFilter::All,
            selected_console: ConsoleCategory::GameBoy,
            console_anim: 0.0,
            console_anim_vel: 0.0,
            console_select_pulse: 0.0,
            console_open_anim: None,
            startup_intro: Some(Instant::now()),
            closing_outro: None,
            allow_close: false,
            game_launch_intro: None,
            library_enter_anim: 1.0,
            tile_hover_anims: HashMap::new(),
            tile_sheen_anims: HashMap::new(),
            swipe_drag_x: 0.0,
            swipe_dragging: false,
            core: None,
            active_play_console: ConsoleCategory::GameBoy,
            frame_tex: None,
            frame_gpu: None,
            dt_avg: 0.0,
            roms: Vec::new(),
            roms_by_console: HashMap::new(),
            search_query: String::new(),
            selected_rom: 0,
            active_slot: 1,
            speed_idx: 0,
            frame_dirty: false,
            last_tick_time: Instant::now(),
            frame_accum_secs: 0.0,
            fps_counter_frames: 0,
            fps_counter_start: Instant::now(),
            measured_fps: 60.0,
            vsync_active: None,
            monitor_hz: 60,
            monitor_hz_at: Instant::now() - Duration::from_secs(10),
            turbo_pacing_active: false,
            next_turbo_present: Instant::now(),
            turbo_audio_gap: false,
            link_joining: false,
            link_port: None,
            link_code_input: String::new(),
            ra_filter: 0,
            ra_password_input: String::new(),
            settings_console: None,
            system_download: None,
            language_cache: Default::default(),
            controls_pad_mode: false,
            remapping: None,
            toasts: Vec::new(),
            badges: BadgeStore::new(),
            cover_queue: Vec::new(),
            cover_tried: HashSet::new(),
            pad_wait_release: false,
            pad_scroll_to: None,
            pad_ring: None,
            synthetic_keys: Vec::new(),
            pending_pick: None,
            pick_ready: None,
            touch_ui: crate::platform::TOUCH_FIRST,
            touches: HashMap::new(),
            touch_held: HashSet::new(),
            free_finger: None,
            touch_screen: Default::default(),
            #[cfg(target_os = "android")]
            touch_mouse: None,
            #[cfg(target_os = "android")]
            text_target: None,
            #[cfg(target_os = "android")]
            android_pad: Vec::new(),
            #[cfg(feature = "uitest")]
            uitest: uitest::UiTest::from_env(),
        };
        app.refresh_roms();
        app.apply_theme(&cc.egui_ctx);
        app
    }

    fn go_to(&mut self, target: ScreenView) {
        if self.view != target && self.console_open_anim.is_none() {
            self.bgm.play_press();
        }
        self.console_open_anim = None;
        self.view = target;
        self.drawer_open = false;
        self.settings_open = false;
        self.remapping = None;
        if target == ScreenView::Library {
            self.pad_lib_idx = 0;
            self.pad_lib_sidebar = None;
            self.pad_lib_scroll_offset = 0.0;
            self.pad_lib_need_scroll = true;
            self.library_enter_anim = 0.0;
            self.tile_hover_anims.clear();
            self.tile_sheen_anims.clear();
        }
        self.about_open = false;
        self.theme_delete = None;
        if target != ScreenView::Play {
            self.bgm.set_in_game(false);
        }
        if target == ScreenView::Library || target == ScreenView::Home {
            self.refresh_roms();
        }
        if target == ScreenView::Library {
            self.queue_covers(self.selected_console);
        }
    }

    /// Met en file les jaquettes manquantes d'une console (une seule tentative par jeu et par session).
    fn queue_covers(&mut self, cat: ConsoleCategory) {
        for rom in self.roms_for_console(cat).to_vec() {
            if CoverDownloader::existing_cover(cat.id(), &rom).is_none() && self.cover_tried.insert(rom.clone()) {
                self.cover_queue.push((cat.id().to_string(), rom));
            }
        }
    }

    fn trigger_open_console(&mut self, cat: ConsoleCategory) {
        if self.console_open_anim.is_some() {
            return;
        }
        self.selected_console = cat;
        self.bgm.play_press();
        self.console_open_anim = Some((cat, 0.0));
    }

    fn toast(&mut self, msg: impl Into<String>, color: Color32) {
        let secs = if color == ACCENT_RED { 6.5 } else { 3.2 };
        self.toasts.push(Toast {
            msg: msg.into(),
            color,
            until: Instant::now() + std::time::Duration::from_secs_f32(secs),
        });
        if self.toasts.len() > 3 {
            self.toasts.remove(0);
        }
    }

    pub(super) fn is_pretendo_enabled(&self) -> bool {
        self.settings
            .options_of("3ds")
            .iter()
            .find(|o| o.key == core_options::NETWORK_3DS)
            .is_some_and(|o| self.settings.core_option("3ds", o) == "pretendo")
    }

    fn set_pretendo_enabled(&mut self, on: bool) {
        let val = if on { "pretendo" } else { "nintendo" };
        self.settings.set_core_option("3ds", core_options::NETWORK_3DS, val);
        n3ds::sync_azahar_files(Some(on));
    }

    fn visible_consoles(&self) -> Vec<ConsoleCategory> {
        ALL_CONSOLES
            .iter()
            .copied()
            .filter(|c| self.brand_filter == BrandFilter::All || c.brand() == self.brand_filter)
            .collect()
    }

    fn selected_visible_index(&self) -> usize {
        let vis = self.visible_consoles();
        vis.iter().position(|&c| c == self.selected_console).unwrap_or(0)
    }

    fn set_brand_filter(&mut self, filter: BrandFilter) {
        if self.brand_filter != filter {
            self.bgm.play_press();
        }
        self.brand_filter = filter;
        let vis = self.visible_consoles();
        if !vis.contains(&self.selected_console) {
            if let Some(&first) = vis.first() {
                self.selected_console = first;
            }
        }
        self.console_anim = self.selected_visible_index() as f32;
        self.console_anim_vel = 0.0;
        self.swipe_drag_x = 0.0;
    }

    fn refresh_roms(&mut self) {
        ensure_dirs();
        let mut map: HashMap<ConsoleCategory, Vec<PathBuf>> = HashMap::new();
        for &cat in ALL_CONSOLES {
            map.insert(cat, Vec::new());
        }
        let mut seen = HashSet::new();

        // 1. Dossiers internes roms/<id>/
        for &folder_cat in ALL_CONSOLES {
            let dir = console_roms_dir(folder_cat.id());
            let mut found = Vec::new();
            scan_games(&dir, 4, &mut found);
            for p in found {
                let key = p.to_string_lossy().to_lowercase();
                if !seen.insert(key) {
                    continue;
                }
                {
                    let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("");
                    let target_cat = if let Some(disc) = disc_category(&p) {
                        Some(disc)
                    } else if folder_cat.extensions().iter().any(|e| e.eq_ignore_ascii_case(ext)) {
                        Some(folder_cat)
                    } else {
                        ConsoleCategory::from_extension(ext, folder_cat)
                    };
                    if let Some(cat) = target_cat {
                        map.entry(cat).or_default().push(p);
                    }
                }
            }
        }

        // 2. Dossiers montes par console (sans copier les fichiers!)
        let per_console = self.settings.console_folders.clone();
        for (cid, dirs) in per_console {
            let Some(&hint_cat) = ALL_CONSOLES.iter().find(|c| c.id().eq_ignore_ascii_case(&cid)) else {
                continue;
            };
            for dir_str in dirs {
                let dir = PathBuf::from(&dir_str);
                if !dir.is_dir() {
                    continue;
                }
                let mut found = Vec::new();
                scan_games(&dir, 6, &mut found);
                for p in found {
                    let key = p.to_string_lossy().to_lowercase();
                    if !seen.insert(key) {
                        continue;
                    }
                    {
                        let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("");
                        let target_cat = if let Some(disc) = disc_category(&p) {
                            Some(disc)
                        } else if hint_cat.extensions().iter().any(|e| e.eq_ignore_ascii_case(ext)) {
                            Some(hint_cat)
                        } else {
                            detect_console_from_path(&p, hint_cat)
                        };
                        if let Some(cat) = target_cat {
                            map.entry(cat).or_default().push(p);
                        }
                    }
                }
            }
        }

        // 3. Dossiers globaux multi-consoles montes (tri automatique sur les 12 consoles, 0 copie!)
        let global_dirs = self.settings.rom_folders.clone();
        for dir_str in global_dirs {
            let dir = PathBuf::from(&dir_str);
            if !dir.is_dir() {
                continue;
            }
            let mut found = Vec::new();
            scan_games(&dir, 6, &mut found);
            for p in found {
                let key = p.to_string_lossy().to_lowercase();
                if !seen.insert(key) {
                    continue;
                }
                if let Some(cat) = disc_category(&p).or_else(|| detect_console_from_path(&p, self.selected_console)) {
                    map.entry(cat).or_default().push(p);
                }
            }
        }

        if let Some(list) = map.get_mut(&ConsoleCategory::Nintendo3ds) {
            let kinds: Vec<(PathBuf, n3ds::Kind)> = list.iter().map(|p| (p.clone(), n3ds::kind(p))).collect();
            list.retain(|p| kinds.iter().any(|(q, k)| q == p && *k == n3ds::Kind::Ready) || !n3ds::has_ready_copy(p, &kinds));
            self.locked_3ds = kinds.into_iter().filter(|(_, k)| *k != n3ds::Kind::Ready).collect();
        }

        // Un paquet PlayStation 3 installé laisse la place au jeu qu'il contenait.
        if let Some(list) = map.get_mut(&ConsoleCategory::Ps3) {
            list.retain(|p| !is_pkg(p) || !crate::ps3::is_installed(p));
            list.extend(crate::ps3::installed_games().into_iter().filter(|p| seen.insert(p.to_string_lossy().to_lowercase())));
        }

        let mut all = Vec::new();
        for &cat in ALL_CONSOLES {
            if let Some(list) = map.get_mut(&cat) {
                list.sort_by_key(|p| crate::discs::title(p).to_lowercase());
                all.extend(list.iter().cloned());
            }
        }

        self.roms_by_console = map;
        self.roms = all;
        if self.selected_rom >= self.roms.len() && !self.roms.is_empty() {
            self.selected_rom = 0;
        }
    }

    fn pick_rom_folder_dialog(&mut self, console_hint: Option<ConsoleCategory>) {
        let title = match console_hint {
            Some(c) => format!("REVOLATION - Charger un dossier de ROMs {}", c.name()),
            None => "REVOLATION - Charger un dossier de ROMs (Multi-consoles)".to_string(),
        };
        // Android ne donne pas accès aux dossiers : on y choisit directement les jeux.
        #[cfg(target_os = "android")]
        self.pick(&title, &[], true, PickFor::RomFolder(console_hint));
        #[cfg(not(target_os = "android"))]
        if let Some(dir) = self.over_window(|| crate::platform::pick_folder(&title)) {
            self.pending_pick = Some(PickFor::RomFolder(console_hint));
            self.pick_ready = Some(vec![dir]);
        }
    }

    fn pick(&mut self, title: &str, exts: &[&str], many: bool, what: PickFor) {
        self.pending_pick = Some(what);
        self.pick_ready = self.over_window(|| crate::platform::pick_files(title, exts, many));
    }

    /// Ouvre une fenêtre de Windows : le plein écran, qui la cacherait, est quitté pendant ce temps.
    fn over_window<T>(&self, open: impl FnOnce() -> T) -> T {
        #[cfg(windows)]
        if self.settings.screen == ScreenMode::Full {
            crate::platform::apply_window_mode(ScreenMode::Wide);
            let answer = open();
            crate::platform::apply_window_mode(ScreenMode::Full);
            return answer;
        }
        open()
    }

    fn custom_slot(&mut self, idx: usize) -> &mut String {
        match idx {
            0 => &mut self.settings.wallpaper_path,
            1 => &mut self.settings.custom_music,
            2 => &mut self.settings.custom_sfx_hover,
            _ => &mut self.settings.custom_sfx_press,
        }
    }

    pub(super) fn rescan_lossless(&mut self, notify: bool) {
        self.lossless_install = crate::lossless::detect(&self.settings.lossless_path);
        if notify {
            match &self.lossless_install {
                Some(_) => self.toast("Lossless Scaling détecté sur ce PC.", ACCENT_OK),
                None => self.toast("Lossless Scaling non installé sur ce PC.", ACCENT_RED),
            }
        }
    }

    fn sync_lossless(&mut self, ctx: &egui::Context) {
        #[cfg(target_os = "android")]
        let target = crate::config::LosslessMode::Off;
        #[cfg(not(target_os = "android"))]
        let target = if self.view == ScreenView::Play
            && !self.paused
            && !self.settings_open
            && !self.drawer_open
            && !self.about_open
            && self.lossless_install.is_some()
        {
            let _ = crate::platform::main_window_raw();
            self.settings.video(self.active_play_console.id()).lossless_scaling
        } else {
            crate::config::LosslessMode::Off
        };
        if target != crate::config::LosslessMode::Off && self.settings.screen == ScreenMode::Full {
            self.set_screen(ctx, ScreenMode::Wide);
            self.toast("Lossless Scaling : passage en Widescreen (sans bordure).", ACCENT_GOLD);
        }
        if target != self.lossless_last_target {
            if target != crate::config::LosslessMode::Off && self.lossless_last_target == crate::config::LosslessMode::Off {
                self.lossless_next_frame = Instant::now();
            }
            self.lossless_last_target = target;
            self.lossless.sync(self.lossless_install.as_ref(), target);
        }
    }

    fn is_lossless_pacing(&self, ctx: &egui::Context) -> bool {
        #[cfg(target_os = "android")]
        {
            let _ = ctx;
            false
        }
        #[cfg(not(target_os = "android"))]
        {
            self.view == ScreenView::Play
                && !self.paused
                && !self.settings_open
                && !self.drawer_open
                && !self.about_open
                && self.lossless_install.is_some()
                && self.lossless_last_target != crate::config::LosslessMode::Off
                && !self.is_fast_forwarding(ctx)
        }
    }

    /// Traite les fichiers choisis dès qu'ils sont disponibles.
    fn handle_picked(&mut self, ctx: &egui::Context) {
        if self.pending_pick.is_none() {
            return;
        }
        let Some(files) = self.pick_ready.take().or_else(crate::platform::picked_files) else { return };
        let Some(what) = self.pending_pick.take() else { return };
        let Some(first) = files.first().cloned() else { return };
        match what {
            PickFor::RomFolder(hint) if first.is_dir() => self.add_rom_folder(&first, hint),
            PickFor::Install(cat) => self.install_files(cat, files),
            PickFor::RomFolder(Some(cat)) => {
                let dir = console_roms_dir(cat.id());
                let done = files.iter().filter(|f| f.file_name().is_some_and(|n| fs::copy(f, dir.join(n)).is_ok())).count();
                self.refresh_roms();
                self.queue_covers(cat);
                self.toast(format!("{} fichier(s) ajouté(s) pour {}", done, cat.name()), ACCENT_OK);
            }
            PickFor::RomFolder(None) => files.iter().for_each(|f| self.import_rom_path(f, false)),
            PickFor::Rom(launch) => self.import_rom_path(&first, launch),
            PickFor::Cover(console_id, rom) => match self.covers.set_custom_cover(&console_id, &rom, &first) {
                Ok(_) => {
                    self.cover_textures.remove(&rom);
                    self.toast("Jaquette personnalisée appliquée !", ACCENT_OK);
                }
                Err(e) => self.toast(e, ACCENT_RED),
            },
            PickFor::Bios(cat, spec) => self.import_bios_spec(cat, spec, &first),
            PickFor::BiosMulti(cat) => self.import_bios_multi(cat, &files),
            PickFor::SwitchKey(target) => match crate::eglantine::import_key_file(&first, target) {
                Ok(()) => self.toast(format!("Clé {} importée (Switch / Switch 2).", target), ACCENT_OK),
                Err(e) => self.toast(e, ACCENT_RED),
            },
            PickFor::SwitchFirmwareZip => match crate::eglantine::import_firmware(&first) {
                Ok(n) => self.toast(format!("Firmware Switch importé ({} fichier(s) .nca).", n), ACCENT_OK),
                Err(e) => self.toast(e, ACCENT_RED),
            },
            PickFor::LosslessExe => {
                let valid_name = first
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.eq_ignore_ascii_case("LosslessScaling.exe"));
                if !valid_name {
                    self.toast("Sélectionne l'exécutable LosslessScaling.exe.", ACCENT_RED);
                } else {
                    let path_str = first.to_string_lossy().to_string();
                    match crate::lossless::detect(&path_str) {
                        Some(install) => {
                            self.settings.lossless_path = install.exe_path.to_string_lossy().to_string();
                            self.settings.save();
                            self.lossless_install = Some(install);
                            self.lossless_last_target = crate::config::LosslessMode::Off;
                            self.toast("Lossless Scaling détecté et configuré.", ACCENT_OK);
                        }
                        None => {
                            self.toast("Impossible de charger LosslessScaling.exe depuis ce chemin.", ACCENT_RED);
                        }
                    }
                }
            }
            PickFor::Theme => self.import_theme(ctx, &first),
            PickFor::Custom(idx) => {
                let mut kept = first;
                if cfg!(target_os = "android") {
                    // Les copies d'import sont effacées juste après : celle-ci doit rester.
                    let dir = crate::config::project_root().join("Perso");
                    let _ = fs::create_dir_all(&dir);
                    let dest = dir.join(kept.file_name().unwrap_or_default());
                    if fs::copy(&kept, &dest).is_ok() {
                        kept = dest;
                    }
                }
                *self.custom_slot(idx) = kept.to_string_lossy().to_string();
                self.use_theme(ctx, "custom");
            }
        }
        if cfg!(target_os = "android") && self.installer.is_none() {
            let _ = fs::remove_dir_all(crate::config::project_root().join("Import"));
        }
    }

    fn add_rom_folder(&mut self, dir: &Path, console_hint: Option<ConsoleCategory>) {
        if !dir.is_dir() {
            return;
        }
        let before = self.roms.len();
        let dir_str = dir.to_string_lossy().to_string();
        if let Some(cat) = console_hint {
            let entry = self.settings.console_folders.entry(cat.id().to_string()).or_default();
            if !entry.iter().any(|d| d.eq_ignore_ascii_case(&dir_str)) {
                entry.push(dir_str.clone());
            }
        } else if !self.settings.rom_folders.iter().any(|d| d.eq_ignore_ascii_case(&dir_str)) {
            self.settings.rom_folders.push(dir_str.clone());
        }
        self.settings.save();
        self.refresh_roms();
        let added = self.roms.len().saturating_sub(before);
        match console_hint {
            Some(cat) => self.queue_covers(cat),
            None => ALL_CONSOLES.iter().for_each(|&c| self.queue_covers(c)),
        }
        let folder_name = dir.file_name().and_then(|s| s.to_str()).unwrap_or(&dir_str);
        if added > 0 {
            self.toast(
                format!("Dossier '{}' charge : +{} jeu(x) (0 copie) !", folder_name, added),
                ACCENT_OK,
            );
        } else {
            self.toast(
                format!("Dossier '{}' lie ({} jeu(x) au total).", folder_name, self.roms.len()),
                accent2(),
            );
        }
    }

    fn roms_for_console(&self, cat: ConsoleCategory) -> &[PathBuf] {
        self.roms_by_console.get(&cat).map(|v| v.as_slice()).unwrap_or(&[])
    }

    fn console_texture(&self, cat: ConsoleCategory) -> Option<&TextureHandle> {
        match cat {
            ConsoleCategory::GameBoy => self.tex_gb.as_ref(),
            ConsoleCategory::GameBoyColor => self.tex_gbc.as_ref(),
            ConsoleCategory::Gba => self.tex_gba.as_ref(),
            ConsoleCategory::Nes => self.tex_nes.as_ref(),
            _ => None,
        }
    }

    fn controller_texture(&self, cat: ConsoleCategory) -> Option<&TextureHandle> {
        match cat {
            ConsoleCategory::GameBoy => self.tex_ctrl_gb.as_ref(),
            ConsoleCategory::GameBoyColor => self.tex_ctrl_gbc.as_ref(),
            ConsoleCategory::Gba => self.tex_ctrl_gba.as_ref(),
            ConsoleCategory::Nes => self.tex_ctrl_nes.as_ref(),
            _ => None,
        }
    }

    fn select_console(&mut self, cat: ConsoleCategory) {
        if self.brand_filter != BrandFilter::All && cat.brand() != self.brand_filter {
            self.brand_filter = BrandFilter::All;
        }
        let old_idx = self.selected_visible_index() as f32;
        if self.selected_console != cat {
            self.bgm.play_hover();
            self.selected_console = cat;
            let new_idx = self.selected_visible_index() as f32;
            let dir = (new_idx - old_idx).signum();
            self.console_anim_vel += dir * 2.6;
            self.console_select_pulse = 1.0;
            if self.view == ScreenView::Library {
                self.library_enter_anim = 0.0;
                self.tile_hover_anims.clear();
                self.tile_sheen_anims.clear();
                self.queue_covers(cat);
            }
        }
    }

    fn step_console(&mut self, delta: isize) {
        let vis = self.visible_consoles();
        if vis.is_empty() {
            return;
        }
        let cur = self.selected_visible_index() as isize;
        let next = (cur + delta).clamp(0, (vis.len() as isize) - 1) as usize;
        self.select_console(vis[next]);
    }

    fn engine_badge(&self, cat: ConsoleCategory) -> &'static str {
        let file = self.settings.engine_for(cat.id());
        core_options::engines(cat.id()).iter().find(|e| e.file == file).map_or("", |e| e.badge)
    }

    fn resolve_core_dll_for(&self, cat: ConsoleCategory) -> Option<PathBuf> {
        if matches!(cat, ConsoleCategory::Switch | ConsoleCategory::Switch2) {
            return crate::eglantine::installed_runner(crate::eglantine::SwitchEngine::for_console(cat.id()));
        }
        let wanted = self.settings.engine_for(cat.id());
        std::iter::once(wanted)
            .chain(core_options::engines(cat.id()).iter().map(|e| e.file))
            .map(crate::platform::core_file)
            .find(|p| p.exists())
    }

    fn detect_console_for_rom(&self, rom_path: &Path) -> ConsoleCategory {
        if let Some(cat) = disc_category(rom_path) {
            return cat;
        }
        // Priorite au dossier parent (ex: ROMS/Nintendo/Game Boy/ ou ROMS/Sony/PlayStation/)
        if let Some(parent_name) = rom_path.parent().and_then(|p| p.file_name()).and_then(|s| s.to_str()) {
            let pl = parent_name.to_ascii_lowercase();
            if let Some(&cat) = ALL_CONSOLES.iter().find(|c| {
                c.id().eq_ignore_ascii_case(&pl)
                    || c.name().eq_ignore_ascii_case(&pl)
                    || c.short_name().eq_ignore_ascii_case(&pl)
            }) {
                if let Some(ext) = rom_path.extension().and_then(|s| s.to_str()) {
                    if cat.extensions().iter().any(|e| e.eq_ignore_ascii_case(ext)) {
                        return cat;
                    }
                }
            }
        }
        if let Some(ext) = rom_path.extension().and_then(|s| s.to_str()) {
            if let Some(cat) = ConsoleCategory::from_extension(ext, self.selected_console) {
                return cat;
            }
        }
        self.selected_console
    }

    fn import_rom_dialog(&mut self, auto_launch: bool) {
        let cat = self.selected_console;
        let title = format!("REVOLATION - Ajouter une ROM {}", cat.name());
        self.pick(&title, cat.extensions(), false, PickFor::Rom(auto_launch));
    }

    fn import_rom_path(&mut self, src: &Path, auto_launch: bool) {
        let ext = src.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
        // Le fichier de démarrage d'un jeu en dossier désigne tout le dossier, qui reste où il est.
        if let Some(dir) = crate::discs::folder_of(src) {
            self.add_game_folder(&dir, auto_launch);
            return;
        }
        if matches!(ext.as_str(), "rap" | "edat") {
            match crate::ps3::add_licence(src) {
                Ok(()) => self.toast("Licence PlayStation 3 ajoutée.", ACCENT_OK),
                Err(e) => self.toast(format!("Licence non copiée : {e}"), ACCENT_RED),
            }
            return;
        }
        let Some(cat) = disc_category(src).or_else(|| ConsoleCategory::from_extension(&ext, self.selected_console)) else {
            self.toast(format!("Format .{} non pris en charge.", ext), ACCENT_RED);
            return;
        };
        if (cat == ConsoleCategory::Nintendo3ds && n3ds::kind(src) != n3ds::Kind::Ready)
            || (cat == ConsoleCategory::Ps3 && is_pkg(src))
            || (matches!(cat, ConsoleCategory::Switch | ConsoleCategory::Switch2) && (!auto_launch || ext == "nca"))
        {
            self.install_files(cat, vec![src.to_path_buf()]);
            return;
        }
        let Some(fname) = src.file_name() else { return; };
        let dest = console_roms_dir(cat.id()).join(fname);
        // Une fiche .cue ne sert à rien sans les pistes qu'elle décrit.
        let mut files = vec![src.to_path_buf()];
        files.extend(crate::discs::companions(src));
        // Clé d'un disque PlayStation 3 copié tel quel, posée à côté de l'image.
        if cat == ConsoleCategory::Ps3 {
            files.extend(["dkey", "key"].iter().map(|e| src.with_extension(e)).filter(|p| p.is_file()));
        }
        for f in &files {
            let to = dest.with_file_name(f.file_name().unwrap_or_default());
            if let Err(e) = crate::discs::import(f, &to) {
                self.toast(format!("Erreur copie ROM : {}", e), ACCENT_RED);
                return;
            }
        }
        self.select_console(cat);
        self.refresh_roms();
        if let Some(pos) = self.roms.iter().position(|p| p == &dest) {
            self.selected_rom = pos;
        }
        // Telechargement automatique de la jaquette en arriere-plan pour la ROM ajoutee
        self.cover_tried.remove(&dest);
        self.queue_covers(cat);
        self.toast(format!("Jeu ajouté ({}) : {}", cat.name(), fname.to_string_lossy()), ACCENT_OK);
        if auto_launch {
            self.start_game_intro(&dest);
        }
    }

    /// Ajoute un jeu en dossier sans le copier.
    fn add_game_folder(&mut self, dir: &Path, auto_launch: bool) {
        let Some(cat) = disc_category(dir) else { return };
        if !self.roms.iter().any(|p| p == dir) {
            self.settings.console_folders.entry(cat.id().to_string()).or_default().push(dir.to_string_lossy().into_owned());
            self.settings.save();
            self.refresh_roms();
        }
        self.select_console(cat);
        if let Some(pos) = self.roms.iter().position(|p| p == dir) {
            self.selected_rom = pos;
        }
        self.queue_covers(cat);
        self.toast(format!("Jeu ajouté ({}) : {}", cat.name(), crate::discs::title(dir)), ACCENT_OK);
        if auto_launch {
            self.start_game_intro(dir);
        }
    }

    /// Installe en arrière-plan des jeux, mises à jour ou contenus 3DS, PS3 et Switch / Switch 2.
    fn install_files(&mut self, cat: ConsoleCategory, files: Vec<PathBuf>) {
        let cat = if files.iter().any(|f| is_pkg(f)) && cat != ConsoleCategory::Switch && cat != ConsoleCategory::Switch2 {
            ConsoleCategory::Ps3
        } else {
            cat
        };
        if matches!(cat, ConsoleCategory::Switch | ConsoleCategory::Switch2) {
            if self.switch_installer.is_some() || self.installer.is_some() {
                self.toast("Une installation est déjà en cours.", ACCENT_GOLD);
                return;
            }
            self.select_console(cat);
            self.view = ScreenView::Library;
            let target = if cat == ConsoleCategory::Switch2 { "switch2" } else { "switch" };
            self.switch_installer = Some((cat, crate::eglantine::Installer::start(files, target)));
            return;
        }
        if cat == ConsoleCategory::Ps3 && !self.system_ready(cat) {
            return;
        }
        if self.installer.is_some() || self.switch_installer.is_some() {
            self.toast("Une installation est déjà en cours.", ACCENT_GOLD);
            return;
        }
        self.select_console(cat);
        self.view = ScreenView::Library;
        self.installer = Some(n3ds::Installer::start(files));
    }

    fn poll_installer(&mut self, ctx: &egui::Context) {
        if let Some((target_cat, sw_inst)) = self.switch_installer.as_ref() {
            let target_cat = *target_cat;
            let (results, finished) = sw_inst.poll();
            for (file, res) in results {
                let name = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                match res {
                    Ok(n3ds::Installed::Game(_path)) => {
                        self.refresh_roms();
                        self.toast(format!("Jeu {} prêt à jouer : {name}", target_cat.short_name()), ACCENT_OK);
                    }
                    Ok(n3ds::Installed::Update) => {
                        self.toast(format!("Mise à jour (MAJ) {} installée : {name}", target_cat.short_name()), ACCENT_OK);
                    }
                    Ok(n3ds::Installed::Extra) => {
                        self.toast(format!("DLC / contenu {} installé : {name}", target_cat.short_name()), ACCENT_OK);
                    }
                    Ok(n3ds::Installed::System(_)) => {}
                    Err(e) if e == n3ds::CANCELLED => self.toast(e, ACCENT_GOLD),
                    Err(e) => self.toast(format!("{name} : {e}"), ACCENT_RED),
                }
            }
            if finished {
                self.switch_installer = None;
            } else {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
        }

        let Some(installer) = self.installer.as_ref() else { return };
        let (results, finished) = installer.poll();
        for (file, res) in results {
            let name = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            match res {
                Ok(n3ds::Installed::Game(path)) => {
                    self.last_3ds_error = None;
                    self.refresh_roms();
                    self.cover_tried.remove(&path);
                    self.queue_covers(if is_pkg(&file) { ConsoleCategory::Ps3 } else { ConsoleCategory::Nintendo3ds });
                    let name = if path.is_dir() { crate::discs::title(&path) } else { name };
                    self.toast(format!("Prêt à jouer : {name}"), ACCENT_OK);
                }
                Ok(n3ds::Installed::Update) => {
                    self.last_3ds_error = None;
                    self.toast(format!("Mise à jour installée : {name}"), ACCENT_OK);
                }
                Ok(n3ds::Installed::Extra) => {
                    self.last_3ds_error = None;
                    self.refresh_roms();
                    self.toast(format!("Mise à jour ou contenu installé : {name}"), ACCENT_OK);
                }
                Ok(n3ds::Installed::System(title)) => {
                    self.last_3ds_error = None;
                    self.refresh_roms();
                    self.toast(format!("Élément système 3DS installé ({title:016x}) : {name}"), ACCENT_OK);
                }
                Err(e) if e == n3ds::CANCELLED => self.toast(e, ACCENT_GOLD),
                Err(e) => {
                    self.last_3ds_error = Some(format!("{name} : {e}"));
                    if e.contains("aes_keys.txt") {
                        self.open_settings(Some(ConsoleCategory::Nintendo3ds), SettingsSection::Bios);
                    }
                    self.toast(format!("{name} : {e}"), ACCENT_RED);
                }
            }
        }
        if finished {
            self.installer = None;
            if cfg!(target_os = "android") {
                let _ = fs::remove_dir_all(crate::config::project_root().join("Import"));
            }
        } else {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }

    fn poll_eglantine_update(&mut self, ctx: &egui::Context) {
        let Some((engine, ref state_arc)) = self.eglantine_update else { return };
        let engine = engine;
        let state = state_arc.lock().unwrap().clone();
        match state {
            crate::eglantine::UpdateState::Checking | crate::eglantine::UpdateState::Downloading(..) => {
                ctx.request_repaint_after(Duration::from_millis(120));
            }
            crate::eglantine::UpdateState::Done(tag) => {
                self.toast(format!("{} mis à jour vers {tag} !", engine.label()), ACCENT_OK);
                self.eglantine_update = Some((engine, std::sync::Arc::new(std::sync::Mutex::new(crate::eglantine::UpdateState::UpToDate(tag)))));
            }
            crate::eglantine::UpdateState::Failed(err) => {
                self.toast(err, ACCENT_RED);
                self.eglantine_update = None;
            }
            _ => {}
        }
    }

    fn start_app_update_check(&mut self, ctx: &egui::Context, manual: bool) {
        let c = ctx.clone();
        self.update_manual = manual;
        if manual {
            self.update_notified_tag.clear();
        }
        self.app_update = Some(crate::updater::check_updates(APP_VERSION.to_string(), manual, move || c.request_repaint()));
    }

    fn app_update_snapshot(&self) -> crate::updater::AppUpdateState {
        self.app_update
            .as_ref()
            .and_then(|s| s.lock().ok())
            .map(|g| g.clone())
            .unwrap_or(crate::updater::AppUpdateState::Idle)
    }

    fn poll_app_update(&mut self, ctx: &egui::Context) {
        let state = self.app_update_snapshot();
        match state {
            crate::updater::AppUpdateState::Checking | crate::updater::AppUpdateState::Downloading(..) => {
                ctx.request_repaint_after(Duration::from_millis(120));
            }
            crate::updater::AppUpdateState::Available(info) => {
                let ignored = !self.update_manual && self.settings.ignored_update_tag == info.tag;
                if !ignored && self.update_notified_tag != info.tag {
                    self.update_notified_tag = info.tag.clone();
                    if self.update_manual {
                        self.update_manual = false;
                        self.about_open = false;
                        self.update_modal_open = true;
                    } else {
                        self.toast(format!("Mise à jour GitHub disponible : {} !", info.title), ACCENT_OK);
                    }
                }
            }
            crate::updater::AppUpdateState::UpToDate(ver) if self.update_manual => {
                self.update_manual = false;
                self.toast(format!("REVOLATION est à jour (Ver {ver})."), ACCENT_OK);
            }
            crate::updater::AppUpdateState::ReadyToRestart(_) => {
                self.update_modal_open = false;
                self.begin_closing();
            }
            crate::updater::AppUpdateState::Failed(err) => {
                if self.update_manual {
                    self.update_manual = false;
                    self.toast(err, ACCENT_RED);
                }
                self.app_update = Some(std::sync::Arc::new(std::sync::Mutex::new(
                    crate::updater::AppUpdateState::Idle,
                )));
            }
            _ => {}
        }
    }

    fn pick_custom_cover_for(&mut self, console_id: &str, rom: &Path) {
        let what = PickFor::Cover(console_id.to_string(), rom.to_path_buf());
        self.pick("Choisir une jaquette personnalisée", &["png", "jpg", "jpeg", "webp"], false, what);
    }

    fn ensure_cover_texture(&mut self, ctx: &egui::Context, console_id: &str, rom: &Path) -> Option<egui::TextureId> {
        let rev = self.covers.revision.load(Ordering::Relaxed);
        if rev != self.cover_loaded_rev {
            self.cover_loaded_rev = rev;
            self.cover_textures.clear();
        }
        if let Some(tex) = self.cover_textures.get(rom) {
            return Some(tex.id());
        }
        // Eviter une consommation VRAM illimitee sur d'enormes bibliotheques (1000+ ROMs)
        if self.cover_textures.len() > 240 {
            self.cover_textures.clear();
        }
        let cover_path = CoverDownloader::existing_cover(console_id, rom)?;
        let img = image::open(&cover_path).ok()?;
        let rgba = img.to_rgba8();
        let size = [rgba.width() as usize, rgba.height() as usize];
        let color_img = ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
        let name = format!("cover_{}_{}", console_id, rom.file_name().unwrap_or_default().to_string_lossy());
        let handle = ctx.load_texture(name, color_img, smooth_texture_options());
        let id = handle.id();
        self.cover_textures.insert(rom.to_path_buf(), handle);
        Some(id)
    }

    fn last_played_rom(&self) -> Option<PathBuf> {
        for rec in &self.settings.recent_roms {
            let p = PathBuf::from(rec);
            let is_demo = p.file_name().and_then(|s| s.to_str()).map(|s| s.to_ascii_uppercase().starts_with("REVOLATION_DEMO")).unwrap_or(false);
            if !is_demo && p.exists() {
                return Some(p);
            }
        }
        self.roms.first().cloned()
    }

    fn begin_closing(&mut self) {
        if self.closing_outro.is_some() {
            return;
        }
        self.bgm.play_press();
        self.bgm.fade_out_for_exit();
        self.audio.clear();
        self.drawer_open = false;
        self.settings_open = false;
        self.game_launch_intro = None;
        self.startup_intro = None;
        self.closing_outro = Some(Instant::now());
    }

    /// Lance une courte intro cinematique (~1.15s) avant d'afficher le jeu (jaquette + logo + halo).
    fn start_game_intro(&mut self, rom_path: &Path) {
        if self.game_launch_intro.is_some() {
            return;
        }
        if self.locked_3ds.contains_key(rom_path) || (is_pkg(rom_path) && disc_category(rom_path) == Some(ConsoleCategory::Ps3)) {
            self.bgm.play_press();
            let cat = if is_pkg(rom_path) { ConsoleCategory::Ps3 } else { ConsoleCategory::Nintendo3ds };
            self.install_files(cat, vec![rom_path.to_path_buf()]);
            return;
        }
        let cat = self.detect_console_for_rom(rom_path);
        let title = crate::discs::title(rom_path);
        self.bgm.play_press();
        self.bgm.set_in_game(true);
        self.drawer_open = false;
        self.settings_open = false;
        self.game_launch_intro = Some(GameLaunchIntro {
            rom_path: rom_path.to_path_buf(),
            console: cat,
            title,
            started_at: Instant::now(),
            launched: false,
        });
    }

    /// Vérifie les fichiers système indispensables et ouvre la page qui les demande s'il en manque : ces
    /// moteurs démarreraient sur un écran noir sans expliquer pourquoi.
    fn system_ready(&mut self, cat: ConsoleCategory) -> bool {
        let strict = matches!(cat, ConsoleCategory::PsVita | ConsoleCategory::Xbox | ConsoleCategory::Ps3);
        if !strict || cat.bios_specs().iter().all(|&s| !s.required || bios_spec_installed(cat, s)) {
            return true;
        }
        self.bgm.set_in_game(false);
        self.view = ScreenView::Library;
        self.select_console(cat);
        self.game_launch_intro = None;
        self.open_settings(Some(cat), SettingsSection::Bios);
        self.toast(format!("Il manque des fichiers système pour la {}.", cat.short_name()), ACCENT_GOLD);
        false
    }

    fn launch_rom(&mut self, rom_path: &Path) {
        let cat = self.detect_console_for_rom(rom_path);
        #[cfg(not(target_os = "android"))]
        if matches!(cat, ConsoleCategory::Switch | ConsoleCategory::Switch2) {
            let engine = crate::eglantine::SwitchEngine::for_console(cat.id());
            let opts = self.settings.options_of(cat.id());
            let opt_val = |k: &str, default: &str| -> String {
                opts.iter()
                    .find(|o| o.key == k)
                    .map(|o| self.settings.core_option(cat.id(), o))
                    .unwrap_or_else(|| default.to_string())
            };
            let docked = opt_val("revo_switch_mode", "docked") == "docked";
            let res_setup = opt_val("revo_switch_res", "3");
            self.audio.clear();
            self.core = None;
            self.link_port = None;
            self.frame_tex = None;
            self.frame_gpu = None;
            self.eglantine_session = None;
            self.drawer_open = false;
            self.settings_open = false;
            let title = crate::discs::title(rom_path);
            let ctx = self.egui_ctx.clone();
            let repaint = move || {
                // Un délai non nul évite le « double repaint » interne d'egui (`outstanding = 1`)
                // et produit 1 seul SwapBuffers par vraie image Switch/Switch 2 pour Lossless Scaling.
                ctx.request_repaint_after(Duration::from_nanos(1));
            };
            match crate::eglantine_host::Session::launch(
                engine,
                rom_path,
                self.settings.language_for(cat.id()),
                docked,
                &res_setup,
                self.settings.muted,
                self.settings.volume,
                &self.settings.audio_output_device,
                repaint,
            ) {
                Ok(session) => {
                    self.active_play_console = cat;
                    self.eglantine_session = Some(session);
                    self.eglantine_title = title.clone();
                    self.view = ScreenView::Play;
                    self.bgm.set_in_game(true);
                    self.paused = false;
                    self.pause_tab = PauseTab::Game;
                    self.speed_idx = 0;
                    self.pad_pause_idx = 0;
                    self.last_tick_time = Instant::now();
                    self.fps_counter_frames = 0;
                    self.fps_counter_start = Instant::now();
                    self.measured_fps = 60.0;
                    let p_str = rom_path.to_string_lossy().to_string();
                    self.settings.recent_roms.retain(|x| x != &p_str);
                    self.settings.recent_roms.insert(0, p_str);
                    self.settings.recent_roms.truncate(8);
                    self.settings.save();
                    let hint = if self.touch_ui { "bouton Menu en haut" } else { "Échap : menu" };
                    self.toast(format!("{} · {}", title, hint), ACCENT_OK);
                }
                Err(e) => {
                    self.game_launch_intro = None;
                    self.view = ScreenView::Library;
                    self.bgm.set_in_game(false);
                    if e.contains("prod.keys") || e.contains("absent") {
                        self.open_settings(Some(cat), SettingsSection::Bios);
                    }
                    self.toast(e, ACCENT_RED);
                }
            }
            return;
        }
        let is_gb_family = matches!(cat, ConsoleCategory::GameBoy | ConsoleCategory::GameBoyColor);
        let link_target = if is_gb_family { self.link_mgr.gambatte_port() } else { None };
        let dll = if link_target.is_some() {
            let gamb = crate::platform::core_file("gambatte");
            if gamb.exists() { Some(gamb) } else { self.resolve_core_dll_for(cat) }
        } else {
            self.resolve_core_dll_for(cat)
        };
        let Some(mut dll) = dll else {
            self.toast(format!("Moteur introuvable pour {} dans le dossier cores.", cat.name()), ACCENT_RED);
            return;
        };
        let ext = rom_path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        if matches!(ext.as_str(), "cue" | "gdi") && crate::discs::companions(rom_path).is_empty() {
            self.bgm.set_in_game(false);
            self.view = ScreenView::Library;
            self.toast(format!("Le disque est incomplet : les fichiers .bin de la fiche .{ext} sont absents."), ACCENT_RED);
            return;
        }
        if dll == crate::platform::core_file("mednafen_psx") && !cat.bios_specs().iter().any(|&b| bios_spec_installed(cat, b)) {
            self.toast("Beetle PSX demande un BIOS PlayStation : PCSX ReARMed prend le relais.".to_string(), ACCENT_GOLD);
            dll = crate::platform::core_file("pcsx_rearmed");
        }
        if !self.system_ready(cat) {
            return;
        }
        self.sync_bios_folder_for(cat);
        if self.game_launch_intro.is_none() {
            self.bgm.play_press();
        }
        self.audio.clear();
        self.core = None;
        #[cfg(not(target_os = "android"))]
        {
            self.eglantine_session = None;
        }
        self.eglantine_title.clear();
        self.frame_tex = None;
        self.link_port = None;
        self.frame_tex = None;
        self.frame_gpu = None;
        self.drawer_open = false;
        self.settings_open = false;
        if cat == ConsoleCategory::Nintendo3ds {
            n3ds::sync_azahar_files(Some(self.is_pretendo_enabled()));
        }
        crate::core::libretro::set_console_language(self.settings.language_for(cat.id()));
        let mut loaded = LibretroCore::load_for_console(&dll, rom_path, cat.id(), &self.settings.core_vars(cat.id()));
        // Cartouche que le moteur maison ne connaît pas : le moteur habituel de la console prend le relais.
        if loaded.is_err() && dll == crate::platform::core_file(core_options::RUST_ENGINE) {
            if let Some(other) = core_options::engines(cat.id()).first().map(|e| crate::platform::core_file(e.file)).filter(|p| p.exists()) {
                loaded = LibretroCore::load_for_console(&other, rom_path, cat.id(), &[]);
            }
        }
        match loaded {
            Ok(mut c) => {
                if link_target.is_some() {
                    configure_gambatte_link(link_target);
                    c.set_linked(true);
                    self.link_port = link_target;
                }
                let _ = c.step_frame(false, false);
                let title = c.rom_title.clone();
                self.active_play_console = cat;
                self.core = Some(c);
                self.view = ScreenView::Play;
                self.bgm.set_in_game(true);
                self.paused = false;
                self.pause_tab = PauseTab::Game;
                self.speed_idx = 0;
                self.pad_pause_idx = 0;
                self.active_slot = 1;
                self.last_tick_time = Instant::now();
                self.frame_accum_secs = 0.0;
                self.turbo_pacing_active = false;
                self.monitor_hz_at = Instant::now() - Duration::from_secs(10);

                self.achievements.on_game_loaded(
                    rom_path,
                    cat.id(),
                    &self.settings.ra_username,
                    &self.settings.ra_token,
                    &self.settings.ra_api_key,
                );
                self.maybe_trigger_acnl_easter_egg(cat, rom_path);

                let p_str = rom_path.to_string_lossy().to_string();
                self.settings.recent_roms.retain(|x| x != &p_str);
                self.settings.recent_roms.insert(0, p_str);
                self.settings.recent_roms.truncate(8);
                self.settings.save();
                let hint = if self.touch_ui { "bouton Menu en haut" } else { "Échap : menu" };
                self.toast(format!("{} · {}", title, hint), ACCENT_OK);
            }
            Err(e) => {
                self.view = ScreenView::Library;
                self.bgm.set_in_game(false);
                self.toast(format!("Erreur : {}", e), ACCENT_RED);
            }
        }
    }

    fn return_from_play(&mut self) {
        if self.game_launch_intro.is_none() {
            self.bgm.play_press();
        }
        self.audio.clear();
        self.achievements.on_game_closed();
        self.core = None;
        #[cfg(not(target_os = "android"))]
        {
            self.eglantine_session = None;
        }
        self.eglantine_title.clear();
        self.frame_tex = None;
        self.link_port = None;
        self.link_mgr.disconnect();
        self.view = ScreenView::Library;
        self.refresh_roms();
        self.settings_open = false;
        self.paused = false;
        self.bgm.set_in_game(false);
    }

    fn save_state(&mut self, slot: u8) {
        let Some(core) = self.core.as_ref() else { return; };
        match core.save_state_slot(slot) {
            Ok(_) => self.toast(format!("Partie sauvegardée (n° {})", slot), ACCENT_OK),
            Err(e) => self.toast(format!("Erreur sauvegarde : {}", e), ACCENT_RED),
        }
    }

    fn load_state(&mut self, slot: u8) {
        let Some(core) = self.core.as_mut() else { return; };
        if core.load_state_slot(slot) {
            self.frame_dirty = true;
            self.audio.clear();
            self.toast(format!("Sauvegarde n° {} chargée", slot), accent2());
        } else {
            self.toast(format!("La sauvegarde n° {} est vide.", slot), ACCENT_GOLD);
        }
    }

    fn poll_gamepads(&mut self, ctx: &egui::Context) {
        let mut remap_capture: Option<String> = None;
        let mut events = self.pads.poll();
        #[cfg(not(target_os = "android"))]
        {
            let lost = self.gamepad_connected && !self.pads.connected;
            self.gamepad_connected = self.pads.connected;
            self.pad_sticks = self.pads.sticks;
            // Manette débranchée ou autre programme au premier plan : ne laisser aucun bouton enfoncé.
            let away = !cfg!(feature = "uitest") && ctx.input(|i| i.viewport().focused) == Some(false);
            if lost || away {
                events = self.pad_pressed.iter().map(|b| (b.clone(), false)).collect();
                self.pad_sticks = [0.0; 4];
                self.pads.triggers = [0.0; 2];
                self.pads.finger = None;
            }
        }
        #[cfg(target_os = "android")]
        let _ = ctx;
        #[cfg(feature = "uitest")]
        if let Some(t) = self.uitest.as_mut() {
            if std::env::var_os("REVO_VPAD").is_none() {
                self.gamepad_connected = std::env::var_os("REVO_PAD").is_some();
            }
            events.append(&mut t.pad_events);
        }
        #[cfg(target_os = "android")]
        events.append(&mut self.android_pad);
        let waiting_pad = matches!(self.remapping, Some((_, false, _)));
        for (name, down) in events {
            if !down {
                self.pad_pressed.remove(&name);
            } else if self.pad_pressed.insert(name.clone()) && waiting_pad {
                remap_capture.get_or_insert(name);
            }
        }
        if let Some(captured) = remap_capture {
            if let Some((cid, false, action_id)) = self.remapping.take() {
                let actions = ALL_CONSOLES.iter().find(|c| c.id() == cid).map_or(&[][..], |c| c.buttons());
                self.settings.assign_pad(&cid, actions, &action_id, captured.clone());
                self.settings.save();
                // Le bouton qui vient d'être assigné ne doit pas aussi piloter le menu.
                self.pad_wait_release = true;
                self.toast(format!("{} : {}", action_label(&cid, &action_id), short_key_label(&captured)), ACCENT_OK);
            }
        }
    }

    fn pad_just_pressed(&self, btn: &str) -> bool {
        self.pad_pressed.contains(btn) && !self.pad_edge_prev.contains(btn)
    }

    fn pad_dir_held(&self, dir: &str) -> bool {
        match dir {
            "left" => self.pad_pressed.contains("DPadLeft") || self.pad_pressed.contains("LeftStickX-"),
            "right" => self.pad_pressed.contains("DPadRight") || self.pad_pressed.contains("LeftStickX+"),
            "up" => self.pad_pressed.contains("DPadUp") || self.pad_pressed.contains("LeftStickY+"),
            "down" => self.pad_pressed.contains("DPadDown") || self.pad_pressed.contains("LeftStickY-"),
            _ => false,
        }
    }

    fn pad_dir_prev(&self, dir: &str) -> bool {
        match dir {
            "left" => self.pad_edge_prev.contains("DPadLeft") || self.pad_edge_prev.contains("LeftStickX-"),
            "right" => self.pad_edge_prev.contains("DPadRight") || self.pad_edge_prev.contains("LeftStickX+"),
            "up" => self.pad_edge_prev.contains("DPadUp") || self.pad_edge_prev.contains("LeftStickY+"),
            "down" => self.pad_edge_prev.contains("DPadDown") || self.pad_edge_prev.contains("LeftStickY-"),
            _ => false,
        }
    }

    /// Renvoie la direction (D-Pad / Stick gauche) declenchee a cette frame (appui initial ou repetition fluide).
    fn poll_pad_nav_dir(&mut self) -> Option<&'static str> {
        let dirs = ["left", "right", "up", "down"];
        let now = Instant::now();
        for d in dirs {
            if self.pad_dir_held(d) && !self.pad_dir_prev(d) {
                self.pad_nav_repeat_dir = Some(d);
                self.pad_nav_next_repeat = now + std::time::Duration::from_millis(260);
                return Some(d);
            }
        }
        if let Some(d) = self.pad_nav_repeat_dir {
            if self.pad_dir_held(d) {
                if now >= self.pad_nav_next_repeat {
                    self.pad_nav_next_repeat = now + std::time::Duration::from_millis(105);
                    return Some(d);
                }
            } else {
                self.pad_nav_repeat_dir = None;
            }
        }
        None
    }

    /// Navigation complete a la manette pour le salon (Accueil, Bibliotheque, Tiroirs, Parametres, Menu Pause).
    fn handle_gamepad_ui_nav(&mut self, ctx: &egui::Context) {
        if self.pad_wait_release {
            self.pad_wait_release = !self.pad_pressed.is_empty();
            return;
        }
        if self.remapping.is_some() || self.game_launch_intro.is_some() || self.closing_outro.is_some() {
            // Une touche de clavier est attendue : B permet d'abandonner sans clavier.
            if matches!(self.remapping, Some((_, true, _))) && self.pad_just_pressed("East") {
                self.remapping = None;
                self.pad_wait_release = true;
            }
            return;
        }
        if let Some(st) = self.startup_intro {
            if st.elapsed().as_secs_f32() > 0.25
                && (self.pad_just_pressed("South") || self.pad_just_pressed("Start") || self.pad_just_pressed("East"))
            {
                self.startup_intro = None;
            }
            return;
        }

        let confirm = self.pad_just_pressed("South");
        let back = self.pad_just_pressed("East");
        let btn_y = self.pad_just_pressed("North");
        let l1 = self.pad_just_pressed("LeftTrigger");
        let r1 = self.pad_just_pressed("RightTrigger");
        let start = self.pad_just_pressed("Start");
        let select = self.pad_just_pressed("Select");
        let guide = self.pad_just_pressed("Mode");

        // En jeu : Guide (bouton Xbox/PS) OU Start+Select ouvre/ferme le Menu Rapide depuis le canape !
        if self.view == ScreenView::Play {
            let combo = self.pad_pressed.contains("Start") && self.pad_pressed.contains("Select");
            let combo_trig = combo && !self.pad_combo_consumed;
            if combo {
                self.pad_combo_consumed = true;
            } else {
                self.pad_combo_consumed = false;
            }
            if guide || combo_trig {
                self.bgm.play_press();
                self.paused = !self.paused;
                if self.link_mgr.snapshot().state == LinkState::Idle {
                    self.pause_tab = PauseTab::Game;
                }
                self.settings_open = false;
                self.pad_pause_idx = 0;
                self.audio.clear();
                return;
            }
            if !self.paused {
                return;
            }
            // Navigation manette dans le Menu Rapide Pause
            if self.settings_open {
                // laisser gerer par le bloc settings ci-dessous
            } else {
                if back {
                    self.bgm.play_press();
                    self.paused = false;
                    return;
                }
                if l1 || r1 {
                    let tabs = self.pause_tabs();
                    let cur = tabs.iter().position(|&t| t == self.pause_tab).unwrap_or(0);
                    let nxt = if r1 { (cur + 1) % tabs.len() } else { (cur + tabs.len() - 1) % tabs.len() };
                    self.pause_tab = tabs[nxt];
                    self.bgm.play_hover();
                    return;
                }
                let dir = self.poll_pad_nav_dir();
                if self.pause_tab != PauseTab::Game {
                    self.pad_focus_nav(ctx, dir, confirm);
                    return;
                }
                let items = self.quick_items();
                self.pad_pause_idx = self.pad_pause_idx.min(items.len() - 1);
                match dir {
                    Some("up") => self.pad_pause_idx = (self.pad_pause_idx + items.len() - 1) % items.len(),
                    Some("down") => self.pad_pause_idx = (self.pad_pause_idx + 1) % items.len(),
                    Some("left") => self.active_slot = if self.active_slot <= 1 { SLOTS } else { self.active_slot - 1 },
                    Some("right") => self.active_slot = self.active_slot % SLOTS + 1,
                    _ => {}
                }
                if dir.is_some() {
                    self.bgm.play_hover();
                }
                if confirm {
                    self.bgm.play_press();
                    self.run_quick(items[self.pad_pause_idx]);
                }
                return;
            }
        }

        // 0. Fenetre de credits
        if self.about_open {
            if back || confirm || start {
                self.bgm.play_press();
                self.about_open = false;
            }
            return;
        }

        // 1. Panneau Parametres ouvert
        if self.settings_open {
            if back {
                self.bgm.play_press();
                self.close_settings();
                return;
            }
            if l1 || r1 {
                let secs = self.settings_sections();
                let cur = secs.iter().position(|(s, _)| *s == self.settings_section).unwrap_or(0);
                self.settings_section = secs[(cur + if r1 { 1 } else { secs.len() - 1 }) % secs.len()].0;
                self.bgm.play_hover();
                return;
            }
            let dir = self.poll_pad_nav_dir();
            self.pad_focus_nav(ctx, dir, confirm);
            return;
        }

        // 2. Tiroir Profil / Menu ouvert
        if self.drawer_open {
            if back || btn_y {
                self.bgm.play_press();
                self.drawer_open = false;
                return;
            }
            if let Some(dir) = self.poll_pad_nav_dir() {
                match dir {
                    "up" => self.pad_drawer_idx = (self.pad_drawer_idx + 2) % 3,
                    "down" => self.pad_drawer_idx = (self.pad_drawer_idx + 1) % 3,
                    _ => return,
                }
                self.bgm.play_hover();
            }
            if confirm {
                self.run_drawer_item(self.pad_drawer_idx);
            }
            return;
        }

        // 3. Navigation selon la vue active
        match self.view {
            ScreenView::Home => {
                if self.layout_channels {
                    match self.poll_pad_nav_dir() {
                        Some("left") => self.channel_step(-1, 0),
                        Some("right") => self.channel_step(1, 0),
                        Some("up") => self.channel_step(0, -1),
                        Some("down") => self.channel_step(0, 1),
                        _ => {}
                    }
                    if l1 || r1 {
                        self.channel_turn(if r1 { 1 } else { -1 });
                    }
                } else if let Some(dir) = self.poll_pad_nav_dir() {
                    if dir == "left" {
                        self.step_console(-1);
                    } else if dir == "right" {
                        self.step_console(1);
                    }
                }
                if (l1 || r1) && !self.layout_channels {
                    let brands = BRANDS.map(|(b, _)| b);
                    let cur = brands.iter().position(|&b| b == self.brand_filter).unwrap_or(0);
                    let nxt = if r1 { (cur + 1) % brands.len() } else { (cur + brands.len() - 1) % brands.len() };
                    self.set_brand_filter(brands[nxt]);
                }
                if confirm || start {
                    let cat = self.selected_console;
                    self.trigger_open_console(cat);
                } else if btn_y {
                    self.toggle_drawer();
                } else if select {
                    self.bgm.play_press();
                    self.bgm.next_track();
                }
            }
            ScreenView::Library => {
                if back {
                    self.go_to(ScreenView::Home);
                    return;
                }
                if l1 {
                    self.step_console(-1);
                    self.pad_lib_idx = 0;
                    self.pad_lib_sidebar = None;
                    self.pad_lib_need_scroll = true;
                    return;
                }
                if r1 {
                    self.step_console(1);
                    self.pad_lib_idx = 0;
                    self.pad_lib_sidebar = None;
                    self.pad_lib_need_scroll = true;
                    return;
                }
                if btn_y {
                    self.toggle_drawer();
                    return;
                }

                let cat = self.selected_console;
                let q = self.search_query.trim().to_lowercase();
                let filtered: Vec<PathBuf> = self
                    .roms_for_console(cat)
                    .iter()
                    .filter(|p| q.is_empty() || crate::discs::title(p).to_lowercase().contains(&q))
                    .cloned()
                    .collect();
                let total_cells = filtered.len() + 1;
                if self.pad_lib_idx >= total_cells {
                    self.pad_lib_idx = total_cells.saturating_sub(1);
                }

                if let Some(dir) = self.poll_pad_nav_dir() {
                    if let Some(sb) = self.pad_lib_sidebar {
                        match dir {
                            "up" => {
                                self.pad_lib_sidebar = Some(if sb == 0 { 2 } else { sb - 1 });
                                self.bgm.play_hover();
                            }
                            "down" => {
                                self.pad_lib_sidebar = Some((sb + 1) % 3);
                                self.bgm.play_hover();
                            }
                            "left" => {
                                self.pad_lib_sidebar = None;
                                self.bgm.play_hover();
                            }
                            _ => {}
                        }
                    } else {
                        let cols = 4usize;
                        let col = self.pad_lib_idx % cols;
                        match dir {
                            "left" => {
                                if self.pad_lib_idx > 0 {
                                    self.pad_lib_idx -= 1;
                                    self.pad_lib_need_scroll = true;
                                    self.bgm.play_hover();
                                }
                            }
                            "right" => {
                                if col == cols - 1 || self.pad_lib_idx + 1 >= total_cells {
                                    self.pad_lib_sidebar = Some(0);
                                    self.bgm.play_hover();
                                } else {
                                    self.pad_lib_idx += 1;
                                    self.pad_lib_need_scroll = true;
                                    self.bgm.play_hover();
                                }
                            }
                            "up" => {
                                if self.pad_lib_idx >= cols {
                                    self.pad_lib_idx -= cols;
                                    self.pad_lib_need_scroll = true;
                                    self.bgm.play_hover();
                                }
                            }
                            "down" => {
                                if self.pad_lib_idx + cols < total_cells {
                                    self.pad_lib_idx += cols;
                                    self.pad_lib_need_scroll = true;
                                    self.bgm.play_hover();
                                } else if self.pad_lib_idx + 1 < total_cells {
                                    self.pad_lib_idx = total_cells - 1;
                                    self.pad_lib_need_scroll = true;
                                    self.bgm.play_hover();
                                }
                            }
                            _ => {}
                        }
                    }
                }

                if confirm || start {
                    if let Some(sb) = self.pad_lib_sidebar {
                        self.bgm.play_press();
                        match sb {
                            0 => self.open_settings(Some(cat), SettingsSection::Controls),
                            1 => self.open_settings(Some(cat), SettingsSection::Engine),
                            2 => self.pick_rom_folder_dialog(Some(cat)),
                            _ => {}
                        }
                    } else if self.pad_lib_idx < filtered.len() {
                        let rom = filtered[self.pad_lib_idx].clone();
                        self.start_game_intro(&rom);
                    } else {
                        self.bgm.play_press();
                        self.import_rom_dialog(false);
                    }
                }
            }
            ScreenView::Themes | ScreenView::Achievements => {
                if back {
                    self.go_to(ScreenView::Home);
                    return;
                }
                if btn_y {
                    self.toggle_drawer();
                    return;
                }
                if (l1 || r1) && self.view == ScreenView::Themes {
                    self.bgm.play_hover();
                    self.themes_custom_tab = !self.themes_custom_tab;
                    return;
                }
                let dir = self.poll_pad_nav_dir();
                self.pad_focus_nav(ctx, dir, confirm);
            }
            ScreenView::Play => {}
        }
    }

    fn is_action_held_for(&self, ctx: &egui::Context, console_id: &str, action: &str) -> bool {
        let key_name = self.settings.key_for(console_id, action);
        let key_held = parse_egui_key(&key_name)
            .map(|k| ctx.input(|i| i.key_down(k)))
            .unwrap_or(false);
        let pad_name = self.settings.pad_for(console_id, action);
        let pad_held = !pad_name.is_empty() && self.pad_pressed.contains(&pad_name);
        let stick_bonus = !play_input::has_stick(console_id) && match action {
            "left" => self.pad_pressed.contains("LeftStickX-"),
            "right" => self.pad_pressed.contains("LeftStickX+"),
            "up" => self.pad_pressed.contains("LeftStickY+"),
            "down" => self.pad_pressed.contains("LeftStickY-"),
            _ => false,
        };
        key_held || pad_held || stick_bonus || self.touch_held.contains(action)
    }

    fn is_key_or_touch_held(&self, ctx: &egui::Context, action: &str) -> bool {
        let key = parse_egui_key(&self.settings.key_for(self.active_play_console.id(), action));
        key.is_some_and(|k| ctx.input(|i| i.key_down(k))) || self.touch_held.contains(action)
    }

    fn is_pad_held(&self, console_id: &str, action: &str) -> bool {
        self.pad_pressed.contains(&self.settings.pad_for(console_id, action))
    }

    fn is_action_held(&self, ctx: &egui::Context, action: &str) -> bool {
        self.is_action_held_for(ctx, self.active_play_console.id(), action)
    }

    fn is_action_just_pressed(&self, ctx: &egui::Context, action: &str) -> bool {
        let cid = self.active_play_console.id();
        let key_name = self.settings.key_for(cid, action);
        let key_p = parse_egui_key(&key_name)
            .map(|k| ctx.input(|i| i.key_pressed(k)))
            .unwrap_or(false);
        let pad_name = self.settings.pad_for(cid, action);
        let pad_now = !pad_name.is_empty() && self.pad_pressed.contains(&pad_name);
        let pad_prev = !pad_name.is_empty() && self.pad_edge_prev.contains(&pad_name);
        key_p || (pad_now && !pad_prev)
    }

    fn cached_monitor_hz(&mut self) -> u32 {
        if self.monitor_hz_at.elapsed() >= Duration::from_secs(1) {
            self.monitor_hz = crate::platform::current_monitor_hz().max(30);
            self.monitor_hz_at = Instant::now();
        }
        self.monitor_hz
    }

    /// Indique si une accélération rapide active doit débrider la cadence au-delà de 60 FPS.
    fn is_fast_forwarding(&self, ctx: &egui::Context) -> bool {
        let linked = self.core.as_ref().is_some_and(|c| c.is_linked());
        let idle = self.paused || self.settings_open;
        if self.core.is_none() || idle || linked || self.is_action_held(ctx, "rewind") {
            return false;
        }
        let cid = self.active_play_console.id();
        let turbo = self.is_action_held(ctx, "turbo");
        let mult = if turbo {
            SPEED_MODES[self.speed_idx].max(self.settings.video(cid).turbo_multiplier)
        } else {
            SPEED_MODES[self.speed_idx]
        };
        mult > 1
    }

    fn desired_play_vsync(&mut self, ctx: &egui::Context) -> bool {
        if self.is_lossless_pacing(ctx) {
            // Sur Switch/Eglantine (piloté à l'arrivée des images), garder VSync active aligne OpenGL sur DWM
            // pour une capture WGC régulière; sur Libretro, `sleep_until` cadence 1:1 sans bloquer sur 144 Hz.
            return self.eglantine_session.is_some();
        }
        if !self.is_fast_forwarding(ctx) {
            return true;
        }
        let hz = self.cached_monitor_hz() as f64;
        let Some(cap_fps) = self.settings.turbo_fps.fps_cap(self.monitor_hz) else {
            return false; // Mode Infini : VSync coupée
        };
        let cid = self.active_play_console.id();
        let mult = if self.is_action_held(ctx, "turbo") {
            SPEED_MODES[self.speed_idx].max(self.settings.video(cid).turbo_multiplier)
        } else {
            SPEED_MODES[self.speed_idx]
        };
        let core_fps = self.core.as_ref().map(|c| c.fps).unwrap_or(60.0).clamp(45.0, 75.0);
        let present_fps = cap_fps.min(core_fps * mult as f64);
        (present_fps - hz).abs() < 1.5 || ((hz % present_fps).abs() < 1.5 && present_fps <= hz)
    }

    fn sync_vsync(&mut self, want: bool) {
        if self.vsync_active != Some(want) {
            crate::platform::set_vsync(want);
            self.vsync_active = Some(want);
        }
    }

    fn step_emulation(&mut self, ctx: &egui::Context) {
        let linked = self.core.as_ref().is_some_and(|c| c.is_linked());
        // Câble branché : la console continue de tourner en pause, sinon l'ami serait bloqué.
        let idle = self.paused || self.settings_open;
        #[cfg(not(target_os = "android"))]
        if self.eglantine_session.is_some() {
            self.last_tick_time = Instant::now();
            let pad = if idle { PadInput::default() } else { self.build_pad(ctx) };
            let mut exited: Option<(bool, Option<i32>)> = None;
            let mut new_frame: Option<(u32, u32)> = None;
            let muted = self.settings.muted || idle;
            let volume = self.settings.volume;
            if let Some(session) = self.eglantine_session.as_mut() {
                session.set_paused(idle);
                session.set_audio(muted, volume);
                session.send_pad(&pad);
                if let Some(res) = session.try_wait_code() {
                    exited = Some(res);
                } else {
                    new_frame = session.take_frame(&mut self.hosted_frame_buf);
                }
            }
            if let Some((ok, code)) = exited {
                let console = self.active_play_console;
                let engine = crate::eglantine::SwitchEngine::for_console(console.id());
                self.eglantine_session = None;
                self.eglantine_title.clear();
                self.frame_tex = None;
                self.view = ScreenView::Library;
                self.paused = false;
                self.bgm.set_in_game(false);
                self.refresh_roms();
                if !ok {
                    if code == Some(-1073741515) {
                        self.toast(
                            format!("Il manque Visual C++ Runtime (x64) pour lancer {}.", engine.label()),
                            ACCENT_RED,
                        );
                    } else if let Some(err) = crate::eglantine::last_log_error(engine) {
                        let low = err.to_ascii_lowercase();
                        if low.contains("key") || low.contains("decrypt") || low.contains("firmware") {
                            self.open_settings(Some(console), SettingsSection::Bios);
                        }
                        self.toast(format!("{} s'est arrêté : {err}", engine.label()), ACCENT_RED);
                    } else {
                        self.toast(
                            format!("{} s'est fermé. Vérifie tes clés (prod.keys), le firmware ou ton pilote Vulkan.", engine.label()),
                            ACCENT_RED,
                        );
                    }
                }
                return;
            }
            if let Some((w, h)) = new_frame {
                let img = ColorImage::from_rgba_premultiplied([w as usize, h as usize], &self.hosted_frame_buf);
                let opts = if self.settings.video(self.active_play_console.id()).video_filter == "smooth" {
                    TextureOptions::LINEAR
                } else {
                    TextureOptions::NEAREST
                };
                if let Some(tex) = self.frame_tex.as_mut() {
                    tex.set(img, opts);
                } else {
                    self.frame_tex = Some(ctx.load_texture("gb_framebuffer", img, opts));
                }
                self.fps_counter_frames += 1;
                let el = self.fps_counter_start.elapsed().as_secs_f32();
                if el >= 0.5 {
                    self.measured_fps = self.fps_counter_frames as f32 / el;
                    self.fps_counter_frames = 0;
                    self.fps_counter_start = Instant::now();
                }
            }
            return;
        }
        if self.core.is_none() || (idle && !linked) {
            self.last_tick_time = Instant::now();
            self.fps_counter_start = Instant::now();
            self.fps_counter_frames = 0;
            self.turbo_pacing_active = false;
            if std::mem::take(&mut self.frame_dirty) {
                self.update_gpu_texture(ctx);
            }
            return;
        }
        let cid = self.active_play_console.id();
        let video = self.settings.video(cid);
        if !idle {
            if self.is_action_just_pressed(ctx, "save_state") {
                self.save_state(self.active_slot);
            }
            if self.is_action_just_pressed(ctx, "load_state") && !linked {
                self.load_state(self.active_slot);
            }
            for (slot, k) in [(1, Key::Num1), (2, Key::Num2), (3, Key::Num3)] {
                if ctx.input(|i| i.key_pressed(k)) {
                    self.active_slot = slot;
                    self.toast(format!("Sauvegarde {}", slot), accent2());
                }
            }
        }

        let pad = if idle { PadInput::default() } else { self.build_pad(ctx) };
        let turbo = self.is_action_held(ctx, "turbo") && !linked;
        let rewind = self.is_action_held(ctx, "rewind") && video.rewind_enabled && !linked;

        let core_fps = self.core.as_ref().map(|c| c.fps).unwrap_or(60.0).clamp(45.0, 75.0);
        let target_dt = 1.0 / core_fps;
        let mut mult = if linked { 1 } else { SPEED_MODES[self.speed_idx] };
        if turbo {
            mult = mult.max(video.turbo_multiplier);
        }

        let fast_forward = mult > 1 && !linked && !rewind && !idle;
        if fast_forward != self.turbo_pacing_active {
            self.turbo_pacing_active = fast_forward;
            self.frame_accum_secs = 0.0;
            let now = Instant::now();
            self.next_turbo_present = now;
            self.turbo_audio_gap = false;
            self.last_tick_time = now;
        }

        if fast_forward {
            let hz = self.cached_monitor_hz();
            let hz_f = hz as f64;
            let cap_fps = self.settings.turbo_fps.fps_cap(hz);
            let eval_ra = self.achievements.has_active_rules();
            let mut ran_any = false;

            if let Some(cap) = cap_fps {
                let emul_fps = core_fps * (mult as f64);
                let emul_dt = 1.0 / emul_fps;
                let present_fps = cap.min(emul_fps);
                let present_dt = 1.0 / present_fps;
                let vsync_aligned = (present_fps - hz_f).abs() < 1.5 || ((hz_f % present_fps).abs() < 1.5 && present_fps <= hz_f);
                if !vsync_aligned {
                    let now = Instant::now();
                    if self.next_turbo_present > now {
                        crate::platform::sleep_until(self.next_turbo_present);
                    }
                    let step = Duration::from_secs_f64(present_dt);
                    let floor = Instant::now().checked_sub(Duration::from_millis(5)).unwrap_or_else(Instant::now);
                    self.next_turbo_present = (self.next_turbo_present + step).max(floor);
                }

                let dt = self.last_tick_time.elapsed().as_secs_f64().min(0.05);
                self.last_tick_time = Instant::now();
                self.frame_accum_secs += dt;
                self.dt_avg = if self.dt_avg == 0.0 { dt } else { self.dt_avg * 0.95 + dt * 0.05 };

                let mut steps = (self.frame_accum_secs / emul_dt).floor() as u32;
                let snap = if vsync_aligned && (hz_f - emul_fps).abs() < 2.0 { 0.5 } else { 0.85 };
                if steps == 0 && self.frame_accum_secs >= emul_dt * snap {
                    steps = 1;
                }
                steps = steps.min(mult.saturating_mul(2)).min(16);

                if steps > 0 {
                    self.frame_accum_secs = (self.frame_accum_secs - (steps as f64) * emul_dt).max(0.0);
                    if self.frame_accum_secs > emul_dt * 4.0 {
                        self.frame_accum_secs = 0.0;
                    }
                    let mut wram_check = Vec::new();
                    let mut sram_check = Vec::new();
                    if let Some(core) = self.core.as_mut() {
                        core.set_pad(pad);
                        core.smooth = video.video_filter == "smooth";
                        for i in 0..steps {
                            let is_last = i + 1 == steps;
                            let rec_rw = is_last && video.rewind_enabled;
                            let Some(pcm) = core.step_frame(is_last, rec_rw) else {
                                break;
                            };
                            let sr = core.sample_rate;
                            if !pcm.is_empty() {
                                if self.audio.buffered_ms() < 85 {
                                    self.audio.push_i16_stereo_seam(&pcm, sr, self.turbo_audio_gap);
                                    self.turbo_audio_gap = false;
                                } else {
                                    self.turbo_audio_gap = true;
                                }
                            }
                        }
                        if eval_ra {
                            wram_check = core.read_wram();
                            sram_check = core.read_sram();
                        }
                    }
                    if eval_ra && !wram_check.is_empty() && self.achievements.eval_game_memory(&wram_check, &sram_check) {
                        self.audio.play_unlock_chime();
                    }
                    ran_any = true;
                    self.fps_counter_frames += 1;
                }
            } else {
                // Mode Infini : exécution et affichage sans plafond FPS ni attente VSync.
                self.last_tick_time = Instant::now();
                let mut wram_check = Vec::new();
                let mut sram_check = Vec::new();
                if let Some(core) = self.core.as_mut() {
                    core.set_pad(pad);
                    core.smooth = video.video_filter == "smooth";
                    let rec_rw = video.rewind_enabled;
                    if let Some(pcm) = core.step_frame(true, rec_rw) {
                        let sr = core.sample_rate;
                        if !pcm.is_empty() {
                            if self.audio.buffered_ms() < 85 {
                                self.audio.push_i16_stereo_seam(&pcm, sr, self.turbo_audio_gap);
                                self.turbo_audio_gap = false;
                            } else {
                                self.turbo_audio_gap = true;
                            }
                        }
                        ran_any = true;
                    }
                    if eval_ra && ran_any {
                        wram_check = core.read_wram();
                        sram_check = core.read_sram();
                    }
                }
                if eval_ra && !wram_check.is_empty() && self.achievements.eval_game_memory(&wram_check, &sram_check) {
                    self.audio.play_unlock_chime();
                }
                if ran_any {
                    self.fps_counter_frames += 1;
                }
            }

            if let Some(msg) = crate::core::libretro::take_core_message() {
                self.toast(msg, accent2());
            }
            if ran_any {
                self.update_gpu_texture(ctx);
                let el = self.fps_counter_start.elapsed().as_secs_f32();
                if el >= 0.5 {
                    self.measured_fps = self.fps_counter_frames as f32 / el;
                    self.fps_counter_frames = 0;
                    self.fps_counter_start = Instant::now();
                }
            }
            return;
        }

        let lossless_pacing = self.is_lossless_pacing(ctx);
        if lossless_pacing && !rewind && !linked {
            let step = Duration::from_secs_f64(target_dt);
            let now = Instant::now();
            if self.lossless_next_frame > now && (self.lossless_next_frame - now) <= step * 2 {
                crate::platform::sleep_until(self.lossless_next_frame);
            }
            let after = Instant::now();
            self.lossless_next_frame = if after > self.lossless_next_frame
                && (after - self.lossless_next_frame) > step * 2
            {
                after + step
            } else {
                let floor = after.checked_sub(step).unwrap_or(after);
                (self.lossless_next_frame + step).max(floor)
            };
            self.last_tick_time = after;
            self.frame_accum_secs = target_dt;
            self.dt_avg = target_dt;
        } else {
            let dt = self.last_tick_time.elapsed().as_secs_f64().min(0.05);
            self.last_tick_time = Instant::now();
            self.frame_accum_secs += dt;
            self.dt_avg = if self.dt_avg == 0.0 { dt } else { self.dt_avg * 0.95 + dt * 0.05 };
        }

        let mut ran_any = false;
        let mut waiting = false;
        let mut catchup = 0u32;
        // Écran et console presque à la même cadence (60 et 59,94 Hz) : une image pour une image. Sans cela,
        // le minuscule écart faisait régulièrement sauter ou répéter une image.
        if (self.dt_avg / target_dt - 1.0).abs() < 0.03 {
            self.frame_accum_secs = target_dt + (self.frame_accum_secs - target_dt) * 0.9;
        }
        // Arrondi au plus proche : les petites irrégularités de l'écran ne changent pas le nombre d'images.
        while self.frame_accum_secs >= target_dt * 0.5 && catchup < 2 {
            self.frame_accum_secs -= target_dt;
            catchup += 1;
            ran_any = true;
            if rewind {
                self.audio.clear();
                if let Some(core) = self.core.as_mut() {
                    let _ = core.rewind_step();
                }
            } else {
                let eval_ra = self.achievements.has_active_rules();
                let mut wram_check = Vec::new();
                let mut sram_check = Vec::new();
                if let Some(core) = self.core.as_mut() {
                    core.set_pad(pad);
                    core.smooth = video.video_filter == "smooth";
                    for i in 0..mult {
                        let is_last = i + 1 == mult;
                        let Some(pcm) = core.step_frame(is_last, is_last && video.rewind_enabled) else {
                            waiting = true; // l'autre console n'a pas encore répondu
                            break;
                        };
                        let sr = core.sample_rate;
                        if is_last && !pcm.is_empty() {
                            self.audio.push_i16_stereo(&pcm, sr);
                        }
                    }
                    if eval_ra && !waiting {
                        wram_check = core.read_wram();
                        sram_check = core.read_sram();
                    }
                }
                if eval_ra && !wram_check.is_empty() && self.achievements.eval_game_memory(&wram_check, &sram_check) {
                    self.audio.play_unlock_chime();
                }
            }
            if waiting {
                self.frame_accum_secs = 0.0; // rien à rattraper
                break;
            }
            self.fps_counter_frames += 1;
        }
        if self.frame_accum_secs > target_dt * 2.0 {
            self.frame_accum_secs = 0.0;
        }
        if let Some(msg) = crate::core::libretro::take_core_message() {
            self.toast(msg, accent2());
        }
        if ran_any {
            self.update_gpu_texture(ctx);
            let el = self.fps_counter_start.elapsed().as_secs_f32();
            if el >= 0.5 {
                self.measured_fps = self.fps_counter_frames as f32 / el;
                self.fps_counter_frames = 0;
                self.fps_counter_start = Instant::now();
            }
        }
    }

    /// Donne à egui la texture dessinée par le moteur, sans copie.
    fn track_gpu_frame(&mut self, frame: &mut eframe::Frame) {
        let Some((tex, w, h)) = self.core.as_ref().and_then(|c| c.gpu_frame) else { return };
        let size = Vec2::new(w as f32, h as f32);
        match self.frame_gpu.as_mut() {
            Some((t, _, s)) if *t == tex => *s = size,
            _ => self.frame_gpu = Some((tex, frame.register_native_glow_texture(tex), size)),
        }
    }

    /// Image du jeu à dessiner.
    pub(super) fn game_image(&self) -> Option<(egui::TextureId, Vec2)> {
        self.frame_gpu.map(|(_, id, size)| (id, size)).or_else(|| self.frame_tex.as_ref().map(|t| (t.id(), t.size_vec2())))
    }

    fn update_gpu_texture(&mut self, ctx: &egui::Context) {
        let Some(core) = self.core.as_ref() else { return; };
        if core.gpu_frame.is_some() {
            return; // déjà dans la carte graphique, voir `track_gpu_frame`
        }
        let video = self.settings.video(self.active_play_console.id());
        let pal = if self.active_play_console == ConsoleCategory::GameBoy {
            DMG_PALETTES.iter().find(|p| p.id == video.palette)
        } else {
            None
        };
        let (w, h, rgba) = core.copy_frame_rgba(pal);
        let img = ColorImage::from_rgba_unmultiplied([w, h], &rgba);
        let opts = if video.video_filter == "smooth" {
            TextureOptions::LINEAR
        } else {
            TextureOptions::NEAREST
        };
        if let Some(tex) = self.frame_tex.as_mut() {
            tex.set(img, opts);
        } else {
            self.frame_tex = Some(ctx.load_texture("gb_framebuffer", img, opts));
        }
    }

    // =========================================================================
    // FOND PLEIN ECRAN PC (Wallpaper personnalise ou Aurora carbone-bleu)
    // =========================================================================

    fn paint_pc_background(&mut self, painter: &egui::Painter, rect: Rect) {
        painter.rect_filled(rect, Rounding::ZERO, BG_DEEP);
        let channels = self.layout_channels && self.view == ScreenView::Home;
        if channels {
            painter.rect_filled(rect, Rounding::ZERO, Color32::from_rgb(236, 240, 245));
        }
        let wall = self.background.as_mut().and_then(|b| b.texture(painter.ctx()).cloned());
        if let Some(tex) = wall {
            // Couvrir tout l'ecran sans deformer
            let tex_sz = tex.size_vec2();
            let scale = (rect.width() / tex_sz.x).max(rect.height() / tex_sz.y);
            let draw_sz = tex_sz * scale;
            let draw_rect = Rect::from_center_size(rect.center(), draw_sz);
            painter.image(tex.id(), draw_rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
            // Voile sombre cinematique pour la lisibilite du dock et de la topbar
            if !channels {
                painter.rect_filled(rect, Rounding::ZERO, Color32::from_rgba_unmultiplied(8, 10, 18, 138));
            }
        } else if !channels {
            let t = self.start_instant.elapsed().as_secs_f32();
            let (c1, c2) = self.selected_console.glow_colors();
            let drift_x = (t * 0.25).sin() * 44.0;
            let drift_y = (t * 0.20).cos() * 24.0;
            let aura_primary = Color32::from_rgba_unmultiplied(c1.r(), c1.g(), c1.b(), 32);
            let aura_secondary = Color32::from_rgba_unmultiplied(c2.r(), c2.g(), c2.b(), 22);
            let side = rect.width().max(rect.height());
            let at = Pos2::new(rect.left() + rect.width() * 0.28 + drift_x, rect.top() + rect.height() * 0.14 + drift_y);
            paint_glow(painter, at, side * 0.62, aura_primary);
            let at = Pos2::new(rect.right() - rect.width() * 0.18 - drift_x * 0.6, rect.top() + rect.height() * 0.30 - drift_y);
            paint_glow(painter, at, side * 0.52, aura_secondary);
        }
        if channels {
            return;
        }
        // Bandeau degrade bas (pour faire ressortir le dock horizontal)
        let grad_h = rect.height() * 0.48;
        let steps = 16;
        for i in 0..steps {
            let frac0 = i as f32 / steps as f32;
            let frac1 = (i + 1) as f32 / steps as f32;
            let y0 = rect.bottom() - grad_h + grad_h * frac0;
            let y1 = rect.bottom() - grad_h + grad_h * frac1;
            let alpha = (frac1 * frac1 * 215.0) as u8;
            painter.rect_filled(
                Rect::from_min_max(Pos2::new(rect.left(), y0), Pos2::new(rect.right(), y1)),
                Rounding::ZERO,
                Color32::from_rgba_unmultiplied(8, 10, 16, alpha),
            );
        }
    }

    // =========================================================================
    // ACCUEIL PC PLEIN ECRAN (12 Consoles Nintendo & SEGA 8-16-32 bits)
    // Illustrations PNG + Vecteurs avec Glow GPU doux + Animation Swipe Spring
    // =========================================================================

    fn render_pc_home(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let t = self.start_instant.elapsed().as_secs_f32();
        let dt = ctx.input(|i| i.unstable_dt).clamp(0.001, 0.05);

        // 1. Barre superieure flottante en haut
        self.render_pc_topbar(ui);
        ui.add_space(10.0);

        // 1b. Filtre discret par constructeur (Toutes, Nintendo, SEGA…)
        ui.horizontal(|ui| {
            for (bf, name) in BRANDS {
                let count = ALL_CONSOLES.iter().filter(|c| bf == BrandFilter::All || c.brand() == bf).count();
                let lbl = format!("{name} ({count})");
                let active = self.brand_filter == bf;
                let (c1, _) = self.selected_console.glow_colors();
                let fresp = ui.add(
                    egui::Button::new(
                        RichText::new(lbl)
                            .size(12.5)
                            .strong()
                            .color(if active { ON_ACCENT } else { TEXT_MAIN }),
                    )
                    .fill(if active { c1 } else { Color32::from_rgba_unmultiplied(22, 28, 46, 200) })
                    .stroke(Stroke::new(
                        1.0_f32,
                        if active { c1 } else { Color32::from_rgba_unmultiplied(255, 255, 255, 28) },
                    ))
                    .rounding(Rounding::same(16.0))
                    .min_size(Vec2::new(104.0, 30.0)),
                );
                if fresp.hovered() {
                    self.frame_hover_id = Some(fresp.id);
                }
                if fresp.clicked() {
                    self.set_brand_filter(bf);
                }
                ui.add_space(6.0);
            }
        });

        let categories = self.visible_consoles();
        if categories.is_empty() {
            return;
        }
        let max_idx = (categories.len() - 1) as f32;

        // 2. Navigation clavier & molette pour swiper entre les consoles
        if !self.drawer_open && !self.settings_open && !self.about_open {
            if ctx.input(|i| i.key_pressed(Key::ArrowRight)) {
                self.step_console(1);
            } else if ctx.input(|i| i.key_pressed(Key::ArrowLeft)) {
                self.step_console(-1);
            } else if ctx.input(|i| i.key_pressed(Key::Enter)) {
                let cat = self.selected_console;
                self.trigger_open_console(cat);
                return;
            }
            let scroll_delta = ctx.input(|i| i.smooth_scroll_delta);
            if scroll_delta.x < -14.0 || scroll_delta.y < -20.0 {
                self.step_console(1);
            } else if scroll_delta.x > 14.0 || scroll_delta.y > 20.0 {
                self.step_console(-1);
            }
        }

        // 3. Physique ressort (spring-damper) + animations de selection/ouverture de console
        let sel_idx = self.selected_visible_index();
        let target = sel_idx as f32;
        if !self.swipe_dragging {
            let stiffness = 175.0_f32;
            let damping = 18.5_f32;
            let force = (target - self.console_anim) * stiffness - self.console_anim_vel * damping;
            self.console_anim_vel += force * dt;
            self.console_anim += self.console_anim_vel * dt;
            if (target - self.console_anim).abs() < 0.0008 && self.console_anim_vel.abs() < 0.005 {
                self.console_anim = target;
                self.console_anim_vel = 0.0;
            }
            self.swipe_drag_x *= (1.0 - dt * 16.0).max(0.0);
            if self.swipe_drag_x.abs() < 0.5 {
                self.swipe_drag_x = 0.0;
            }
        }
        if self.console_select_pulse > 0.0 {
            self.console_select_pulse = (self.console_select_pulse - dt * 1.45).max(0.0);
            ctx.request_repaint();
        }
        let mut finish_open_console = false;
        if let Some((_, ref mut p)) = self.console_open_anim {
            *p += dt * 2.4;
            ctx.request_repaint();
            if *p >= 1.0 {
                finish_open_console = true;
            }
        }
        if finish_open_console {
            self.go_to(ScreenView::Library);
            return;
        }
        let open_anim_state = self.console_open_anim;

        // 4. Zone interactive plein ecran pour le carrousel swipeable en bas
        let avail = ui.available_rect_before_wrap();
        let (stage_rect, stage_resp) = ui.allocate_exact_size(avail.size(), egui::Sense::drag());

        let finish_drag = |app: &mut Self| {
            app.swipe_dragging = false;
            if app.swipe_drag_x < -42.0 {
                app.step_console(1);
            } else if app.swipe_drag_x > 42.0 {
                app.step_console(-1);
            }
            app.console_anim = (app.console_anim - app.swipe_drag_x / 300.0).clamp(-0.25, max_idx + 0.25);
            app.swipe_drag_x = 0.0;
        };

        if stage_resp.drag_started() {
            self.swipe_dragging = true;
            self.swipe_drag_x = 0.0;
        }
        if stage_resp.dragged() {
            self.swipe_drag_x = (self.swipe_drag_x + stage_resp.drag_delta().x).clamp(-360.0, 360.0);
        }
        if stage_resp.drag_stopped() {
            finish_drag(self);
        }

        let visual_pos = (self.console_anim - self.swipe_drag_x / 300.0).clamp(-0.35, max_idx + 0.35);

        let dock_bottom_y = stage_rect.bottom() - 36.0;
        let card_spacing = 296.0_f32;
        let center_x = stage_rect.center().x;

        // Halo ambiant tres doux et diffus sous le carrousel (interpolation entre les 2 consoles voisines)
        let idx0 = (visual_pos.floor().clamp(0.0, max_idx)) as usize;
        let idx1 = (visual_pos.ceil().clamp(0.0, max_idx)) as usize;
        let frac = (visual_pos - idx0 as f32).clamp(0.0, 1.0);
        let bg_glow_c1 = lerp_color(categories[idx0].glow_colors().0, categories[idx1].glow_colors().0, frac);
        let bg_glow_c2 = lerp_color(categories[idx0].glow_colors().1, categories[idx1].glow_colors().1, frac);
        paint_console_glow(
            ui.painter(),
            Pos2::new(center_x, dock_bottom_y - 175.0),
            290.0,
            bg_glow_c1,
            bg_glow_c2,
            0.22,
            t,
        );

        let mut clicked_console: Option<ConsoleCategory> = None;

        // Ne dessiner que les cartes visibles dans la fenetre, du plus loin au plus proche
        let mut draw_order: Vec<usize> = (0..categories.len())
            .filter(|&i| ((i as f32) - visual_pos).abs() < 3.4)
            .collect();
        draw_order.sort_by(|&a, &b| {
            let fa = (1.0 - (a as f32 - visual_pos).abs()).clamp(0.0, 1.0);
            let fb = (1.0 - (b as f32 - visual_pos).abs()).clamp(0.0, 1.0);
            fa.partial_cmp(&fb).unwrap_or(std::cmp::Ordering::Equal)
        });

        for idx in draw_order {
            let cat = categories[idx];
            let delta = idx as f32 - visual_pos;
            let dist = delta.abs();
            let focus = (1.0 - dist).clamp(0.0, 1.0);
            let smooth_focus = focus * focus * (3.0 - 2.0 * focus);
            let far_fade = (1.0 - ((dist - 1.4).max(0.0) / 1.8)).clamp(0.0, 1.0);

            let card_w = lerp_f32(204.0, 308.0, smooth_focus);
            let card_h = lerp_f32(240.0, 360.0, smooth_focus);
            let is_active_cat = cat == self.selected_console;
            let pulse = if is_active_cat { self.console_select_pulse } else { 0.0 };
            // Pop elastique quand on bascule sur une nouvelle console
            let pulse_bounce = (pulse * std::f32::consts::PI).sin() * pulse;
            // Animation zoom-in cinématique quand on ouvre/valide une console
            let (open_scale, open_lift, open_flash) = match open_anim_state {
                Some((oc, p)) if oc == cat => {
                    let e = 1.0 - (1.0 - p.clamp(0.0, 1.0)).powi(3);
                    (1.0 + 0.11 * e, -16.0 * e, (p * std::f32::consts::PI).sin().max(0.0))
                }
                Some((_, p)) => {
                    let e = p.clamp(0.0, 1.0);
                    (1.0 - 0.06 * e, 8.0 * e, 0.0)
                }
                None => (1.0, 0.0, 0.0),
            };
            let eff_scale = (1.0 + 0.045 * pulse_bounce) * open_scale;
            let card_w = card_w * eff_scale;
            let card_h = card_h * eff_scale;
            let card_cx = center_x + delta * card_spacing;
            let float_y = (t * 2.1 + idx as f32 * 1.1).sin() * 4.0 * smooth_focus;
            let lift_y = lerp_f32(0.0, -14.0, smooth_focus) + float_y - 10.0 * pulse_bounce + open_lift;

            let card_rect = Rect::from_min_size(
                Pos2::new(card_cx - card_w * 0.5, dock_bottom_y - card_h + lift_y),
                Vec2::new(card_w, card_h),
            );

            let card_id = ui.make_persistent_id(format!("console_card_{}", cat.id()));
            let resp = ui.interact(card_rect, card_id, egui::Sense::click_and_drag());
            let hovered = resp.hovered();
            if hovered {
                self.frame_hover_id = Some(card_id);
            }

            if resp.drag_started() {
                self.swipe_dragging = true;
                self.swipe_drag_x = 0.0;
            }
            if resp.dragged() {
                self.swipe_drag_x = (self.swipe_drag_x + resp.drag_delta().x).clamp(-360.0, 360.0);
            }
            if resp.drag_stopped() {
                finish_drag(self);
            }

            let draw_rect = if hovered { card_rect.translate(Vec2::new(0.0, -5.0)) } else { card_rect };
            let (glow_c1, glow_c2) = cat.glow_colors();
            let p = ui.painter();

            // 0) Onde lumineuse radiale (pulse ring) quand on change ou ouvre la console
            if pulse > 0.01 {
                let ring_prog = 1.0 - pulse;
                let ring_expand = 6.0 + ring_prog * 34.0;
                let ring_alpha = (pulse * pulse * 145.0).round().clamp(0.0, 150.0) as u8;
                p.rect_stroke(
                    draw_rect.expand(ring_expand),
                    Rounding::same(28.0 + ring_expand * 0.6),
                    Stroke::new(2.2 * pulse, Color32::from_rgba_unmultiplied(glow_c1.r(), glow_c1.g(), glow_c1.b(), ring_alpha)),
                );
            }
            if open_flash > 0.01 {
                let f_expand = 8.0 + open_flash * 26.0;
                let f_alpha = (open_flash * 95.0).round().clamp(0.0, 110.0) as u8;
                p.rect_filled(
                    draw_rect.expand(f_expand),
                    Rounding::same(32.0 + f_expand * 0.5),
                    Color32::from_rgba_unmultiplied(glow_c1.r(), glow_c1.g(), glow_c1.b(), f_alpha),
                );
            }

            // 1) Halo lumineux externe ultra-doux autour de la carte selectionnee
            if smooth_focus > 0.05 || hovered {
                let strength = (smooth_focus * 0.85 + if hovered { 0.22 } else { 0.0 }).clamp(0.0, 1.0) * far_fade;
                let steps = 8;
                for s in 0..steps {
                    let s_frac = (s as f32 + 1.0) / steps as f32;
                    let expand = lerp_f32(1.5, 18.0 * smooth_focus + 5.0, s_frac);
                    let falloff = (1.0 - s_frac).powi(2);
                    let a = (falloff * 11.0 * strength).round().clamp(1.0, 14.0) as u8;
                    p.rect_filled(
                        draw_rect.expand(expand),
                        Rounding::same(lerp_f32(22.0, 28.0, smooth_focus) + expand * 0.65),
                        Color32::from_rgba_unmultiplied(glow_c1.r(), glow_c1.g(), glow_c1.b(), a),
                    );
                }
            }

            // 2) Carte verre sombre translucide + bordure lumineuse delicate
            let card_rounding = lerp_f32(22.0, 28.0, smooth_focus);
            let fill_alpha = (lerp_f32(185.0, 240.0, smooth_focus) * far_fade) as u8;
            let border_col = lerp_color(
                Color32::from_rgba_unmultiplied(255, 255, 255, (28.0 * far_fade) as u8),
                Color32::from_rgba_unmultiplied(
                    glow_c1.r(),
                    glow_c1.g(),
                    glow_c1.b(),
                    ((if hovered { 175.0 } else { 130.0 }) * far_fade) as u8,
                ),
                smooth_focus.max(if hovered { 0.45 } else { 0.0 }),
            );
            p.rect(
                draw_rect,
                Rounding::same(card_rounding),
                Color32::from_rgba_unmultiplied(20, 25, 42, fill_alpha),
                Stroke::new(lerp_f32(1.0, 1.4, smooth_focus), border_col),
            );

            // 3) GLOW GPU radial gaussien, tres smooth et leger derriere l'illustration
            let art_center = Pos2::new(draw_rect.center().x, draw_rect.top() + draw_rect.height() * 0.45);
            let glow_intensity = (lerp_f32(0.16, 0.72, smooth_focus) + if hovered { 0.14 } else { 0.0 }) * far_fade;
            paint_console_glow(
                p,
                art_center,
                draw_rect.width() * 0.48,
                glow_c1,
                glow_c2,
                glow_intensity,
                t + idx as f32 * 0.7,
            );

            // 4) Illustration console : PNG perso pour GB, GBC & GBA, vecteurs stylises pour les autres consoles
            let art_box = Rect::from_center_size(
                art_center,
                Vec2::new(draw_rect.width() * 0.62, draw_rect.height() * 0.56),
            );
            let tint_a = (lerp_f32(175.0, 255.0, smooth_focus.max(if hovered { 0.85 } else { 0.0 })) * far_fade) as u8;
            if let Some(tex) = self.console_texture(cat) {
                draw_texture_fit(p, tex, art_box, Color32::from_rgba_unmultiplied(255, 255, 255, tint_a));
            } else {
                draw_console_vector(p, art_box, cat.id(), glow_c1, glow_c2, smooth_focus > 0.45);
            }

            // 5) Badge moteur C/C++ en haut-gauche quand selectionnee
            if smooth_focus > 0.35 {
                let b_alpha = ((smooth_focus - 0.35) / 0.65 * 220.0) as u8;
                let core_badge = self.engine_badge(cat);
                let bw = (core_badge.len() as f32 * 7.0 + 22.0).max(96.0);
                let eng_rect = Rect::from_min_size(Pos2::new(draw_rect.left() + 18.0, draw_rect.top() + 16.0), Vec2::new(bw, 24.0));
                p.rect(
                    eng_rect,
                    Rounding::same(12.0),
                    Color32::from_rgba_unmultiplied(10, 14, 24, b_alpha),
                    Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(glow_c1.r(), glow_c1.g(), glow_c1.b(), b_alpha / 2)),
                );
                p.text(
                    eng_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    core_badge,
                    FontId::proportional(10.0),
                    Color32::from_rgba_unmultiplied(220, 232, 255, b_alpha),
                );
            }

            // 6) Titre console + compteur de jeux en bas de carte
            let count = self.roms_for_console(cat).len();
            let title_size = lerp_f32(16.5, 23.0, smooth_focus);
            p.text(
                Pos2::new(draw_rect.left() + 18.0, draw_rect.bottom() - lerp_f32(46.0, 60.0, smooth_focus)),
                egui::Align2::LEFT_TOP,
                if smooth_focus > 0.45 { cat.name() } else { cat.short_name() },
                FontId::proportional(title_size),
                Color32::from_rgba_unmultiplied(255, 255, 255, (lerp_f32(175.0, 255.0, smooth_focus) * far_fade) as u8),
            );
            let sub_text = if smooth_focus > 0.5 {
                format!("{} jeu(x) · Ouvrir la bibliothèque ›", count)
            } else {
                format!("{} jeu(x)", count)
            };
            p.text(
                Pos2::new(draw_rect.left() + 18.0, draw_rect.bottom() - lerp_f32(24.0, 30.0, smooth_focus)),
                egui::Align2::LEFT_TOP,
                sub_text,
                FontId::proportional(lerp_f32(11.5, 13.0, smooth_focus)),
                Color32::from_rgba_unmultiplied(215, 224, 246, (lerp_f32(135.0, 215.0, smooth_focus) * far_fade) as u8),
            );

            // 7) Reflet brillant (shine) qui glisse PAR-DESSUS toute la carte et epouse exactement ses 4 coins arrondis
            if pulse > 0.01 {
                paint_rounded_shine(p, draw_rect, card_rounding, 1.0 - pulse, 0.25, 78.0 * far_fade, glow_c1);
            } else if let Some((oc, op)) = open_anim_state {
                if oc == cat && op > 0.0 && op < 1.0 {
                    paint_rounded_shine(p, draw_rect, card_rounding, op, 0.28, 102.0, glow_c1);
                }
            }

            if resp.clicked() {
                clicked_console = Some(cat);
            }
        }

        // 5. Fleches de swipe laterales discretes (‹ et ›)
        let arrow_y = dock_bottom_y - 175.0;
        let left_arrow_rect = Rect::from_center_size(Pos2::new(stage_rect.left() + 28.0, arrow_y), Vec2::splat(44.0));
        let right_arrow_rect = Rect::from_center_size(Pos2::new(stage_rect.right() - 28.0, arrow_y), Vec2::splat(44.0));

        if sel_idx > 0 {
            let lresp = ui.interact(left_arrow_rect, ui.make_persistent_id("swipe_left_btn"), egui::Sense::click());
            let lhov = lresp.hovered();
            ui.painter().circle(
                left_arrow_rect.center(),
                22.0,
                Color32::from_rgba_unmultiplied(22, 28, 48, if lhov { 235 } else { 185 }),
                Stroke::new(1.2_f32, if lhov { bg_glow_c1 } else { Color32::from_rgba_unmultiplied(255, 255, 255, 42) }),
            );
            ui.painter().text(left_arrow_rect.center(), egui::Align2::CENTER_CENTER, "‹", FontId::proportional(24.0), Color32::WHITE);
            if lresp.clicked() {
                self.step_console(-1);
            }
        }
        if sel_idx + 1 < categories.len() {
            let rresp = ui.interact(right_arrow_rect, ui.make_persistent_id("swipe_right_btn"), egui::Sense::click());
            let rhov = rresp.hovered();
            ui.painter().circle(
                right_arrow_rect.center(),
                22.0,
                Color32::from_rgba_unmultiplied(22, 28, 48, if rhov { 235 } else { 185 }),
                Stroke::new(1.2_f32, if rhov { bg_glow_c1 } else { Color32::from_rgba_unmultiplied(255, 255, 255, 42) }),
            );
            ui.painter().text(right_arrow_rect.center(), egui::Align2::CENTER_CENTER, "›", FontId::proportional(24.0), Color32::WHITE);
            if rresp.clicked() {
                self.step_console(1);
            }
        }

        // 6. Pilules de pagination cliquables en bas pour sauter directement a n'importe quelle console
        let dot_y = stage_rect.bottom() - 12.0;
        let dot_step = 24.0_f32;
        let total_w = (categories.len() as f32 - 1.0) * dot_step;
        for (i, &cat) in categories.iter().enumerate() {
            let f = (1.0 - (i as f32 - visual_pos).abs()).clamp(0.0, 1.0);
            let w = lerp_f32(7.0, 24.0, f);
            let x = center_x - total_w * 0.5 + (i as f32) * dot_step;
            let (c1, _) = cat.glow_colors();
            let col = lerp_color(Color32::from_rgba_unmultiplied(255, 255, 255, 60), c1, f);
            let hit = Rect::from_center_size(Pos2::new(x, dot_y), Vec2::new(22.0, 16.0));
            let dresp = ui.interact(hit, ui.make_persistent_id(format!("dot_{}", cat.id())), egui::Sense::click());
            ui.painter().rect_filled(
                Rect::from_center_size(Pos2::new(x, dot_y), Vec2::new(w, 6.0)),
                Rounding::same(3.0),
                if dresp.hovered() { c1 } else { col },
            );
            if dresp.clicked() {
                clicked_console = Some(cat);
            }
        }

        // 7. Mini pilule discrete de musique de fond en bas-gauche de l'accueil
        let bgm_snap = self.bgm.snapshot();
        if !bgm_snap.tracks.is_empty() {
            let pill_h = 34.0_f32;
            let name_txt = if bgm_snap.current_name.is_empty() {
                "Musique".to_string()
            } else {
                bgm_snap.current_name.clone()
            };
            let pill_w = (name_txt.chars().count() as f32 * 7.2 + 96.0).clamp(165.0, 270.0);
            let pill_rect = Rect::from_min_size(
                Pos2::new(stage_rect.left() + 4.0, stage_rect.bottom() - pill_h - 2.0),
                Vec2::new(pill_w, pill_h),
            );
            ui.painter().rect(
                pill_rect,
                Rounding::same(17.0),
                Color32::from_rgba_unmultiplied(16, 20, 34, 210),
                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 28)),
            );
            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(pill_rect.shrink2(Vec2::new(10.0, 4.0))), |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label(
                        RichText::new(format!("♪ {}", name_txt))
                            .size(11.5)
                            .color(if bgm_snap.playing { accent2() } else { TEXT_MUTED }),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("⏭").clicked() {
                            self.bgm.play_press();
                            self.bgm.next_track();
                        }
                        if ui.small_button(if bgm_snap.playing { "⏸" } else { "▶" }).clicked() {
                            self.bgm.play_press();
                            self.bgm.toggle_play();
                        }
                    });
                });
            });
        }

        // 7b. Mini pilule discrete d'aide manette en bas-droite quand une manette est branchee (Mode Salon)
        if self.gamepad_connected {
            let hint_txt = "Croix : naviguer · A : ouvrir · L1/R1 : filtre · Y : menu · Select : musique";
            let pill_h = 34.0_f32;
            let pill_w = 438.0_f32.min(stage_rect.width() * 0.52);
            let pill_rect = Rect::from_min_size(
                Pos2::new(stage_rect.right() - pill_w - 4.0, stage_rect.bottom() - pill_h - 2.0),
                Vec2::new(pill_w, pill_h),
            );
            ui.painter().rect(
                pill_rect,
                Rounding::same(17.0),
                Color32::from_rgba_unmultiplied(16, 20, 34, 215),
                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(bg_glow_c1.r(), bg_glow_c1.g(), bg_glow_c1.b(), 110)),
            );
            ui.painter().text(
                pill_rect.center(),
                egui::Align2::CENTER_CENTER,
                hint_txt,
                FontId::proportional(11.0),
                TEXT_MAIN,
            );
        }

        if let Some(cat) = clicked_console {
            if cat == self.selected_console {
                self.trigger_open_console(cat);
            } else {
                self.select_console(cat);
            }
        }
    }

    // =========================================================================
    // PANNEAU LATERAL DROIT PARAMETRES — GEOMETRIE EXACTE (ZERO BUG / ZERO OVERLAP)
    // =========================================================================

    fn render_system_download(&mut self, ui: &mut egui::Ui, cat: ConsoleCategory) {
        use crate::firmware::State;
        let state = self.system_download.as_ref().filter(|(c, _)| *c == cat).map(|(_, s)| s.lock().unwrap().clone());
        match state {
            Some(State::Running(p)) => {
                ui.add(egui::ProgressBar::new(p).text(format!("Téléchargement du système {} : {:.0} %", cat.short_name(), p * 100.0)));
                return;
            }
            Some(State::Failed(e)) => {
                ui.label(RichText::new(format!("Téléchargement interrompu : {e}.")).size(12.5).color(ACCENT_RED));
            }
            _ => {}
        }
        if cat.bios_specs().iter().all(|&s| bios_spec_installed(cat, s)) {
            ui.label(RichText::new(if cat == ConsoleCategory::Ps3 {
                "Système installé. Chaque jeu est préparé à son premier lancement, ce qui peut prendre plusieurs minutes."
            } else {
                "Système installé. Le premier jeu lancé met environ une minute à démarrer."
            }).size(12.5).color(ACCENT_OK));
            return;
        }
        ui.label(RichText::new(format!("La {} a besoin de son système. Sony le distribue gratuitement ({} Mo).", cat.short_name(), if cat == ConsoleCategory::Ps3 { 206 } else { 250 })).size(12.5).color(TEXT_MUTED));
        ui.add_space(6.0);
        if chip(ui, "Télécharger depuis Sony", true, ACCENT_OK).clicked() {
            self.bgm.play_press();
            let ctx = ui.ctx().clone();
            self.system_download = Some((cat, crate::firmware::download(cat.id(), move || ctx.request_repaint())));
        }
    }

    /// Copie vers `Parametres/` (et `eglantine/user/`) les BIOS/clés éventuellement déposés dans `bios/`.
    fn sync_bios_folder_static(cat: ConsoleCategory) {
        if matches!(cat, ConsoleCategory::Switch | ConsoleCategory::Switch2) {
            #[cfg(not(target_os = "android"))]
            crate::eglantine::sync_system_files();
            return;
        }
        let bios_base = console_bios_dir(cat.id());
        let bios_root = bios_dir();
        if cat == ConsoleCategory::Nintendo3ds {
            let mut imported = false;
            for dir in [&bios_base, &bios_base.join("sysdata"), &bios_base.join("azahar/sysdata")] {
                if let Ok(rd) = fs::read_dir(dir) {
                    for p in rd.flatten().map(|e| e.path()).filter(|p| p.is_file()) {
                        if let Some(fname) = p.file_name().and_then(|s| s.to_str()) {
                            let rel = n3ds::classify_system_rel(fname).unwrap_or_else(|| format!("sysdata/{fname}"));
                            if !n3ds::system_file_installed(&rel) && n3ds::import_system_file(&p, &rel).is_ok() {
                                imported = true;
                            }
                        }
                    }
                }
            }
            if imported {
                n3ds::sync_azahar_files(None);
            }
            return;
        }
        let params_base = console_params_dir(cat.id());
        let specs = cat.bios_specs();
        for spec in specs {
            let target_dir = if spec.sub_dir.is_empty() {
                params_base.clone()
            } else {
                params_base.join(spec.sub_dir)
            };
            let _ = fs::create_dir_all(&target_dir);
            if spec.file_name == "*.bin" {
                for src_dir in [&bios_base, &bios_root] {
                    if let Ok(rd) = fs::read_dir(src_dir) {
                        for p in rd.flatten().map(|e| e.path()).filter(|p| p.is_file()) {
                            if let Some(ext) = p.extension().and_then(|s| s.to_str()) {
                                if matches!(ext.to_ascii_lowercase().as_str(), "bin" | "rom" | "bios")
                                    && fs::metadata(&p).map(|m| m.len() >= 16 * 1024).unwrap_or(false)
                                {
                                    if let Some(fname) = p.file_name() {
                                        let dst = target_dir.join(fname);
                                        if !dst.exists() {
                                            let _ = fs::copy(&p, &dst);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                continue;
            }
            let dst = target_dir.join(spec.file_name);
            if dst.exists() {
                continue;
            }
            let mut candidates = vec![bios_base.join(spec.file_name), bios_root.join(spec.file_name)];
            if !spec.sub_dir.is_empty() {
                candidates.insert(0, bios_base.join(spec.sub_dir).join(spec.file_name));
            }
            for src in candidates {
                if src.is_file() && fs::copy(&src, &dst).is_ok() {
                    break;
                }
            }
        }
    }

    fn sync_bios_folder_for(&self, cat: ConsoleCategory) {
        Self::sync_bios_folder_static(cat);
    }

    fn render_settings_bios(&mut self, ui: &mut egui::Ui, cat: ConsoleCategory) {
        let (accent_c, _) = cat.glow_colors();
        let is_switch = matches!(cat, ConsoleCategory::Switch | ConsoleCategory::Switch2);
        let base_dir = if is_switch {
            #[cfg(not(target_os = "android"))]
            {
                crate::eglantine::backup_params_dir().join("keys")
            }
            #[cfg(target_os = "android")]
            {
                console_params_dir(cat.id())
            }
        } else {
            console_params_dir(cat.id())
        };
        let bios_folder = console_bios_dir(cat.id());
        let _ = fs::create_dir_all(&base_dir);
        let _ = fs::create_dir_all(&bios_folder);

        ui.label(RichText::new("BIOS et firmwares").size(18.0).strong().color(accent_c));
        ui.label(
            RichText::new("Charge les fichiers BIOS / Firmware officiels pour chaque console. Ils sont copiés automatiquement au bon endroit.")
                .size(12.0)
                .color(TEXT_MUTED),
        );
        ui.add_space(8.0);

        // 2. En-tete de la console selectionnee + actions rapides (Importer plusieurs fichiers / Ouvrir dossier)
        egui::Frame::none()
            .fill(BG_CARD)
            .stroke(Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(accent_c.r(), accent_c.g(), accent_c.b(), 85)))
            .rounding(Rounding::same(14.0))
            .inner_margin(12.0)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(cat.name()).size(15.5).strong().color(Color32::WHITE));
                    ui.label(RichText::new(format!("· {}", self.engine_badge(cat))).size(12.0).color(accent_c));
                });
                ui.add_space(4.0);
                ui.label(RichText::new(format!("Dossier actif : {}", base_dir.display())).monospace().size(11.0).color(TEXT_MUTED));
                ui.label(RichText::new(format!("Dossier bios\\ : {}", bios_folder.display())).monospace().size(11.0).color(TEXT_MUTED));
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new("+ Charger fichier(s) BIOS / Firmware").strong().color(ON_ACCENT))
                                .fill(accent_c)
                                .rounding(Rounding::same(10.0))
                                .min_size(Vec2::new(245.0, 34.0)),
                        )
                        .clicked()
                    {
                        self.bgm.play_press();
                        self.pick_and_import_bios_multi(cat);
                    }
                    if !crate::platform::TOUCH_FIRST && ui
                        .add(
                            egui::Button::new(if is_switch { "Ouvrir dossier clés" } else { "Ouvrir le dossier" })
                                .fill(BG_CARD2)
                                .rounding(Rounding::same(10.0))
                                .min_size(Vec2::new(145.0, 34.0)),
                        )
                        .clicked()
                    {
                        self.bgm.play_press();
                        crate::platform::open_folder(&base_dir);
                    }
                    if !crate::platform::TOUCH_FIRST && ui
                        .add(
                            egui::Button::new("Ouvrir bios\\")
                                .fill(BG_CARD2)
                                .rounding(Rounding::same(10.0))
                                .min_size(Vec2::new(115.0, 34.0)),
                        )
                        .clicked()
                    {
                        self.bgm.play_press();
                        crate::platform::open_folder(&bios_folder);
                    }
                    #[cfg(not(target_os = "android"))]
                    if is_switch && ui
                        .add(
                            egui::Button::new("Dossier Firmware (.nca)")
                                .fill(BG_CARD2)
                                .rounding(Rounding::same(10.0))
                                .min_size(Vec2::new(165.0, 34.0)),
                        )
                        .clicked()
                    {
                        self.bgm.play_press();
                        let fw_dir = crate::eglantine::backup_params_dir().join("nand/system/Contents/registered");
                        let _ = fs::create_dir_all(&fw_dir);
                        crate::platform::open_folder(&fw_dir);
                    }
                });
            });

        ui.add_space(14.0);

        if matches!(cat, ConsoleCategory::PsVita | ConsoleCategory::Ps3) {
            self.render_system_download(ui, cat);
            ui.add_space(12.0);
        }

        let note = match cat {
            ConsoleCategory::NintendoDs => "Aucun fichier n'est nécessaire : le moteur a son propre BIOS. Jouer ainsi ne ralentit pas la console et n'abîme ni les jeux ni les sauvegardes. Les trois fichiers ci-dessous ne servent qu'à retrouver le menu d'origine de la DS.",
            ConsoleCategory::Nintendo3ds => "Aucun fichier n'est nécessaire pour les jeux déjà déchiffrés (.cci / .cxi). Pour les .cia chiffrés, les identités console (ctrcertif, LocalFriendCodeSeed_B, movable.sed, SecureInfo_A) et Pretendo (Nimbus), importe tes dumps ci-dessous : l'application n'en contient aucun.",
            ConsoleCategory::Switch | ConsoleCategory::Switch2 => "Importe manuellement tes propres clés prod.keys (obligatoire) et title.keys ainsi que ton Firmware Switch : REVOLATION ne contient aucune clé ni firmware propriétaire.",
            ConsoleCategory::Ps4 => "shadPS4 lance directement tes dossiers PlayStation 4 (eboot.bin + sce_sys) et paquets .pkg sans BIOS propriétaire obligatoire (Vulkan 1.3 et processeur AVX2 requis).",
            ConsoleCategory::Wii | ConsoleCategory::Xbox360 | ConsoleCategory::Psp => "Aucun fichier n'est nécessaire : le moteur contient tout ce qu'il faut.",
            _ => "",
        };
        if !note.is_empty() {
            ui.label(RichText::new(note).size(12.5).color(TEXT_MAIN));
            ui.add_space(10.0);
        }

        if matches!(cat, ConsoleCategory::Switch | ConsoleCategory::Switch2) {
            let engine = crate::eglantine::SwitchEngine::for_console(cat.id());
            let keys_ok = crate::eglantine::keys_ready();
            let title_keys_ok = crate::eglantine::title_keys_ready();
            let fw_count = crate::eglantine::firmware_count(engine);
            let installed_ver = crate::eglantine::installed_version(engine);
            let engine_upper = engine.label().to_ascii_uppercase();
            let console_upper = engine.console_label().to_ascii_uppercase();

            egui::Frame::none()
                .fill(BG_CARD)
                .stroke(Stroke::new(1.0_f32, LINE_SUBTLE))
                .rounding(Rounding::same(12.0))
                .inner_margin(10.0)
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(format!("{engine_upper} ({console_upper}) - CLÉS & FIRMWARE"))
                            .size(11.5)
                            .strong()
                            .color(TEXT_MUTED),
                    );
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        let pk_lbl = if keys_ok { "prod.keys : prêt" } else { "+ Importer prod.keys" };
                        if chip(ui, pk_lbl, keys_ok, accent_c).clicked() {
                            self.bgm.play_press();
                            self.pick("REVOLATION - Importer prod.keys (Switch)", &["keys", "txt"], false, PickFor::SwitchKey("prod.keys"));
                        }
                        let tk_lbl = if title_keys_ok { "title.keys : prêt" } else { "+ Importer title.keys" };
                        if chip(ui, tk_lbl, title_keys_ok, accent2()).clicked() {
                            self.bgm.play_press();
                            self.pick("REVOLATION - Importer title.keys (Switch)", &["keys", "txt"], false, PickFor::SwitchKey("title.keys"));
                        }
                        if chip(ui, "+ Firmware (.zip)", false, accent_c).clicked() {
                            self.bgm.play_press();
                            self.pick("REVOLATION - Importer Firmware Switch (.zip)", &["zip"], false, PickFor::SwitchFirmwareZip);
                        }
                        #[cfg(not(target_os = "android"))]
                        if chip(ui, "+ Firmware (dossier)", false, accent2()).clicked() {
                            self.bgm.play_press();
                            if let Some(dir) = self.over_window(|| crate::platform::pick_folder("REVOLATION - Dossier du Firmware Switch (.nca)")) {
                                match crate::eglantine::import_firmware(&dir) {
                                    Ok(n) => self.toast(format!("Firmware Switch importé ({} fichier(s) .nca).", n), ACCENT_OK),
                                    Err(e) => self.toast(e, ACCENT_RED),
                                }
                            }
                        }
                    });
                    ui.add_space(6.0);
                    let fw_txt = if fw_count > 0 {
                        format!("{} fichier(s) .nca installé(s)", fw_count)
                    } else {
                        "absent (optionnel selon les jeux)".to_string()
                    };
                    ui.label(
                        RichText::new(format!(
                            "Clés : prod.keys ({}) · title.keys ({}) · Firmware : {}",
                            if keys_ok { "présent" } else { "absent" },
                            if title_keys_ok { "présent" } else { "absent" },
                            fw_txt
                        ))
                        .size(11.5)
                        .color(if keys_ok { ACCENT_OK } else { ACCENT_GOLD }),
                    );
                });

            ui.add_space(10.0);
            egui::Frame::none()
                .fill(BG_CARD)
                .stroke(Stroke::new(1.0_f32, LINE_SUBTLE))
                .rounding(Rounding::same(12.0))
                .inner_margin(10.0)
                .show(ui, |ui| {
                    let src_host = if engine == crate::eglantine::SwitchEngine::Eden { "EDEN-EMU" } else { "GITHUB" };
                    ui.label(
                        RichText::new(format!("MISE À JOUR AUTOMATIQUE {engine_upper} ({src_host})"))
                            .size(11.5)
                            .strong()
                            .color(TEXT_MUTED),
                    );
                    ui.add_space(6.0);
                    let ver_label = if crate::eglantine::installed_runner(engine).is_some() {
                        if installed_ver.is_empty() { "installé (version inconnue)".to_string() } else { installed_ver.clone() }
                    } else {
                        "non installé".to_string()
                    };
                    let preserved = if engine == crate::eglantine::SwitchEngine::Eden {
                        "tes clés, sauvegardes et firmware sont préservés"
                    } else {
                        "tes clés, sauvegardes, firmware et nx2_switches.txt sont préservés"
                    };
                    ui.label(
                        RichText::new(format!("Version locale : {} ({preserved})", ver_label))
                            .size(11.5)
                            .color(TEXT_MAIN),
                    );
                    ui.add_space(6.0);

                    let cur_state = self
                        .eglantine_update
                        .as_ref()
                        .filter(|(e, _)| *e == engine)
                        .map(|(_, s)| s.lock().unwrap().clone())
                        .unwrap_or(crate::eglantine::UpdateState::Idle);
                    let busy = self
                        .eglantine_update
                        .as_ref()
                        .is_some_and(|(_, s)| matches!(*s.lock().unwrap(), crate::eglantine::UpdateState::Checking | crate::eglantine::UpdateState::Downloading(..)));

                    ui.horizontal_wrapped(|ui| {
                        let c = ui.ctx().clone();
                        if ui
                            .add_enabled(
                                !busy,
                                egui::Button::new(RichText::new(format!("Vérifier MAJ {}", engine.label())).size(12.0).strong().color(ON_ACCENT))
                                    .fill(accent_c)
                                    .rounding(Rounding::same(9.0))
                                    .min_size(Vec2::new(160.0, 30.0)),
                            )
                            .clicked()
                        {
                            self.bgm.play_press();
                            self.eglantine_update = Some((engine, crate::eglantine::check_update(engine, move || c.request_repaint())));
                        }
                        if chip(
                            ui,
                            if self.eglantine_use_pgo { "Version PGO (rapide)" } else { "Version Standard" },
                            self.eglantine_use_pgo,
                            accent2(),
                        )
                        .clicked()
                        {
                            self.bgm.play_press();
                            self.eglantine_use_pgo = !self.eglantine_use_pgo;
                        }
                    });

                    match cur_state {
                        crate::eglantine::UpdateState::Idle => {}
                        crate::eglantine::UpdateState::Checking => {
                            ui.add_space(6.0);
                            ui.label(RichText::new(format!("Recherche de la dernière version d'{}…", engine.label())).size(11.5).color(TEXT_MUTED));
                        }
                        crate::eglantine::UpdateState::UpToDate(tag) => {
                            ui.add_space(6.0);
                            ui.label(RichText::new(format!("{} est à jour ({tag}).", engine.label())).size(11.5).color(ACCENT_OK));
                        }
                        crate::eglantine::UpdateState::Available(info) => {
                            ui.add_space(6.0);
                            let (url, sz) = if self.eglantine_use_pgo && !info.pgo_zip_url.is_empty() {
                                (info.pgo_zip_url.clone(), info.pgo_size)
                            } else {
                                (info.zip_url.clone(), info.size)
                            };
                            let c = ui.ctx().clone();
                            let lbl = if sz > 0 {
                                format!("Installer {} {} ({} Mo)", engine.label(), info.name, (sz >> 20).max(1))
                            } else {
                                format!("Installer {} {}", engine.label(), info.name)
                            };
                            if ui
                                .add(
                                    egui::Button::new(RichText::new(lbl).size(12.5).strong().color(ON_ACCENT))
                                        .fill(ACCENT_OK)
                                        .rounding(Rounding::same(9.0))
                                        .min_size(Vec2::new(220.0, 32.0)),
                                )
                                .clicked()
                            {
                                self.bgm.play_press();
                                self.eglantine_update = Some((
                                    engine,
                                    crate::eglantine::install_update(
                                        engine,
                                        url,
                                        info.tag.clone(),
                                        sz,
                                        move || c.request_repaint(),
                                    ),
                                ));
                            }
                        }
                        crate::eglantine::UpdateState::Downloading(frac, msg) => {
                            ui.add_space(6.0);
                            ui.add(egui::ProgressBar::new(frac).desired_width(260.0).fill(accent_c).text(msg));
                        }
                        crate::eglantine::UpdateState::Done(tag) => {
                            ui.add_space(6.0);
                            ui.label(RichText::new(format!("{} {tag} installé !", engine.label())).size(11.5).color(ACCENT_OK));
                        }
                        crate::eglantine::UpdateState::Failed(err) => {
                            ui.add_space(6.0);
                            ui.label(RichText::new(err).size(11.5).color(ACCENT_RED));
                        }
                    }
                });
            ui.add_space(10.0);
        }

        if cat == ConsoleCategory::Nintendo3ds {
            if let Some(err) = &self.last_3ds_error {
                egui::Frame::none()
                    .fill(BG_CARD)
                    .stroke(Stroke::new(1.0_f32, ACCENT_RED))
                    .rounding(Rounding::same(12.0))
                    .inner_margin(10.0)
                    .show(ui, |ui| {
                        ui.label(RichText::new(err).size(12.5).strong().color(ACCENT_RED));
                    });
                ui.add_space(10.0);
            }
            let pretendo_on = self.is_pretendo_enabled();
            let patch_count = n3ds::pretendo_patch_count();
            let keys_state = n3ds::keys_health();

            egui::Frame::none()
                .fill(BG_CARD)
                .stroke(Stroke::new(1.0_f32, LINE_SUBTLE))
                .rounding(Rounding::same(12.0))
                .inner_margin(10.0)
                .show(ui, |ui| {
                    ui.label(RichText::new("PRETENDO (NIMBUS) & CLÉS 3DS").size(11.5).strong().color(TEXT_MUTED));
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        if chip(
                            ui,
                            if pretendo_on { "Pretendo : Actif" } else { "Pretendo : Désactivé" },
                            pretendo_on,
                            accent_c,
                        )
                        .clicked()
                        {
                            self.bgm.play_press();
                            self.set_pretendo_enabled(!pretendo_on);
                        }
                        if chip(ui, "Importer pack Nimbus (.zip / .ips)", false, accent2()).clicked() {
                            self.bgm.play_press();
                            self.pick_and_import_bios_multi(cat);
                        }
                        if ui
                            .add(
                                egui::Button::new(RichText::new("Installer Nimbus (.cia)").size(12.5).strong().color(ON_ACCENT))
                                    .fill(accent_c)
                                    .rounding(Rounding::same(9.0))
                                    .min_size(Vec2::new(160.0, 32.0)),
                            )
                            .clicked()
                        {
                            self.bgm.play_press();
                            self.pick("REVOLATION - Installer Nimbus / mises à jour (.cia)", &["cia"], true, PickFor::Install(ConsoleCategory::Nintendo3ds));
                        }
                    });
                    ui.add_space(6.0);
                    let status_line = format!(
                        "Clés aes_keys.txt : {} · Patchs Luma Pretendo : {}",
                        match &keys_state {
                            n3ds::KeysState::Ready => "prêtes",
                            n3ds::KeysState::Missing => "absentes",
                            n3ds::KeysState::Incomplete(_) => "incomplètes",
                        },
                        patch_count
                    );
                    ui.label(RichText::new(status_line).size(11.5).color(TEXT_MUTED));
                    ui.label(
                        RichText::new("Active Pretendo pour appliquer les patchs Luma (sdmc/luma/sysmodules/*.ips) dans Azahar avec tes identités console.")
                            .size(11.0)
                            .color(TEXT_MUTED),
                    );
                });
            ui.add_space(10.0);
        }

        // 3. Liste des BIOS / Firmwares attendus pour cette console
        let specs = cat.bios_specs();
        if specs.is_empty() && !matches!(cat, ConsoleCategory::Switch | ConsoleCategory::Switch2) {
            egui::Frame::none()
                .fill(BG_CARD)
                .stroke(Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(56, 201, 138, 70)))
                .rounding(Rounding::same(12.0))
                .inner_margin(12.0)
                .show(ui, |ui| {
                    ui.label(RichText::new("Aucun BIOS requis pour cette console !").strong().color(ACCENT_OK));
                    ui.label(
                        RichText::new("Tu peux lancer tes jeux directement, ou utiliser le bouton ci-dessus pour ajouter un fichier firmware/config optionnel.")
                            .size(12.0)
                            .color(TEXT_MUTED),
                    );
                });
        } else {
            ui.label(RichText::new("FICHIERS ATTENDUS POUR CETTE CONSOLE").size(11.5).strong().color(TEXT_MUTED));
            ui.add_space(6.0);
            for &spec in specs {
                let installed = bios_spec_installed(cat, spec);
                let key_health = if cat == ConsoleCategory::Nintendo3ds && spec.file_name == "aes_keys.txt" {
                    Some(n3ds::keys_health())
                } else {
                    None
                };
                let key_incomplete = matches!(&key_health, Some(n3ds::KeysState::Incomplete(_)));
                let badge_col = if key_incomplete {
                    ACCENT_RED
                } else if installed {
                    ACCENT_OK
                } else if spec.required {
                    ACCENT_RED
                } else {
                    ACCENT_GOLD
                };
                let badge_txt = if key_incomplete {
                    "INCOMPLET"
                } else if installed {
                    "INSTALLÉ"
                } else if spec.required {
                    "REQUIS"
                } else {
                    "OPTIONNEL"
                };

                egui::Frame::none()
                    .fill(BG_CARD)
                    .stroke(Stroke::new(
                        1.0_f32,
                        if key_incomplete {
                            Color32::from_rgba_unmultiplied(240, 92, 108, 120)
                        } else if installed {
                            Color32::from_rgba_unmultiplied(56, 201, 138, 95)
                        } else if spec.required {
                            Color32::from_rgba_unmultiplied(240, 92, 108, 85)
                        } else {
                            LINE_SUBTLE
                        },
                    ))
                    .rounding(Rounding::same(12.0))
                    .inner_margin(10.0)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(badge_txt).size(11.0).strong().color(badge_col));
                                    ui.label(RichText::new(spec.file_name).monospace().size(13.0).strong().color(Color32::WHITE));
                                });
                                ui.label(RichText::new(spec.label).size(11.5).color(TEXT_MUTED));
                                if let Some(n3ds::KeysState::Incomplete(missing)) = &key_health {
                                    ui.label(
                                        RichText::new(format!("Clé(s) manquante(s) dans le fichier : {}", missing.join(", ")))
                                            .size(11.5)
                                            .strong()
                                            .color(ACCENT_RED),
                                    );
                                }
                            });
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui
                                    .add(
                                        egui::Button::new(RichText::new(if installed { "Remplacer" } else { "Charger" }).size(12.0).strong().color(ON_ACCENT))
                                            .fill(if installed { accent2() } else { accent_c })
                                            .rounding(Rounding::same(9.0))
                                            .min_size(Vec2::new(88.0, 30.0)),
                                    )
                                    .clicked()
                                {
                                    self.bgm.play_press();
                                    self.pick_and_import_bios_spec(cat, spec);
                                }
                            });
                        });
                    });
                ui.add_space(6.0);
            }
        }

        // 4. Inventaire reel de tous les fichiers presents dans Parametres/<Marque>/<Console>/
        ui.add_space(12.0);
        ui.label(RichText::new("FICHIERS INSTALLÉS DANS CE DOSSIER").size(11.5).strong().color(TEXT_MUTED));
        ui.add_space(6.0);
        let mut installed_files = Vec::new();
        list_bios_files(&base_dir, cat, &mut installed_files);
        if installed_files.is_empty() {
            ui.label(RichText::new("Aucun fichier BIOS / Firmware chargé pour le moment.").size(12.0).color(TEXT_MUTED));
        } else {
            let mut to_delete: Option<PathBuf> = None;
            for (rel, full_path, size_bytes) in installed_files {
                let sz_lbl = if size_bytes >= 1024 * 1024 {
                    format!("{:.2} Mo", size_bytes as f64 / (1024.0 * 1024.0))
                } else {
                    format!("{:.1} Ko", size_bytes as f64 / 1024.0)
                };
                ui.horizontal(|ui| {
                    ui.label(RichText::new("•").color(ACCENT_OK));
                    ui.label(RichText::new(&rel).monospace().size(11.5).color(TEXT_MAIN));
                    ui.label(RichText::new(format!("({})", sz_lbl)).size(11.0).color(TEXT_MUTED));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button(RichText::new("Supprimer").color(ACCENT_RED)).clicked() {
                            to_delete = Some(full_path.clone());
                        }
                    });
                });
            }
            if let Some(p) = to_delete {
                self.bgm.play_press();
                if fs::remove_file(&p).is_ok() {
                    if cat == ConsoleCategory::Nintendo3ds {
                        if let Ok(rel) = p.strip_prefix(n3ds::params_azahar_dir()) {
                            let u = n3ds::azahar_user_dir();
                            let u_path = if rel.starts_with("luma") { u.join("sdmc").join(rel) } else { u.join(rel) };
                            let _ = fs::remove_file(u_path);
                            if rel == Path::new("sysdata/aes_keys.txt") {
                                let _ = fs::remove_file(u.join("sysdata/keys.txt"));
                            }
                        }
                    }
                    self.toast(
                        format!("Fichier supprimé : {}", p.file_name().unwrap_or_default().to_string_lossy()),
                        ACCENT_GOLD,
                    );
                }
            }
        }
    }

    fn pick_and_import_bios_spec(&mut self, cat: ConsoleCategory, spec: BiosSpec) {
        let title = format!("REVOLATION - Charger {} ({})", spec.file_name, cat.name());
        let exts: &[&str] = if cat == ConsoleCategory::Nintendo3ds && !spec.file_name.contains('.') {
            &["*"]
        } else {
            &["bin", "rom", "bios", "img", "elf", "dat", "nvram", "mec", "nvm", "pup", "txt", "sed"]
        };
        self.pick(&title, exts, false, PickFor::Bios(cat, spec));
    }

    fn import_bios_spec(&mut self, cat: ConsoleCategory, spec: BiosSpec, src: &Path) {
        if cat == ConsoleCategory::Nintendo3ds {
            if let Some(sub) = spec.sub_dir.strip_prefix("azahar/") {
                let rel = format!("{sub}/{}", spec.file_name);
                match n3ds::import_system_file(src, &rel) {
                    Ok(_) => {
                        if spec.file_name == "aes_keys.txt" && n3ds::keys_health() == n3ds::KeysState::Ready {
                            self.last_3ds_error = None;
                        }
                        self.toast(format!("BIOS {} installé ({}) !", spec.file_name, cat.short_name()), ACCENT_OK);
                    }
                    Err(e) => self.toast(e, ACCENT_RED),
                }
                return;
            }
        }
        let mut target_dir = console_params_dir(cat.id());
        if !spec.sub_dir.is_empty() {
            target_dir = target_dir.join(spec.sub_dir);
        }
        let _ = fs::create_dir_all(&target_dir);
        let dest_name = if spec.exact_rename {
            spec.file_name.to_string()
        } else {
            src.file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("bios.bin")
                .to_string()
        };
        let dest = target_dir.join(&dest_name);
        match fs::copy(src, &dest) {
            Ok(_) => self.toast(format!("BIOS {} installe ({}) !", dest_name, cat.short_name()), ACCENT_OK),
            Err(e) => self.toast(format!("Erreur copie BIOS : {}", e), ACCENT_RED),
        }
    }

    fn pick_and_import_bios_multi(&mut self, cat: ConsoleCategory) {
        let title = format!("REVOLATION - Importer fichier(s) BIOS / Firmware ({})", cat.name());
        let exts: &[&str] = if cat == ConsoleCategory::Nintendo3ds {
            &["*"]
        } else if matches!(cat, ConsoleCategory::Switch | ConsoleCategory::Switch2) {
            &["keys", "txt", "zip", "nca"]
        } else {
            &["bin", "rom", "bios", "img", "elf", "dat", "nvram", "mec", "nvm", "pup", "txt"]
        };
        self.pick(&title, exts, true, PickFor::BiosMulti(cat));
    }

    fn import_bios_multi(&mut self, cat: ConsoleCategory, files: &[PathBuf]) {
        if matches!(cat, ConsoleCategory::Switch | ConsoleCategory::Switch2) {
            #[cfg(not(target_os = "android"))]
            {
                let mut ok_count = 0usize;
                for src in files {
                    let fname = src.file_name().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
                    let ext = src.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
                    if matches!(ext.as_str(), "zip" | "nca") {
                        match crate::eglantine::import_firmware(src) {
                            Ok(n) => {
                                ok_count += n;
                                self.toast(format!("Firmware Switch importé ({n} fichier(s) .nca)."), ACCENT_OK);
                            }
                            Err(e) => self.toast(e, ACCENT_RED),
                        }
                    } else {
                        let target = if fname.contains("title") { "title.keys" } else { "prod.keys" };
                        match crate::eglantine::import_key_file(src, target) {
                            Ok(()) => ok_count += 1,
                            Err(e) => self.toast(e, ACCENT_RED),
                        }
                    }
                }
                crate::eglantine::sync_system_files();
                if ok_count > 0 {
                    self.toast(format!("{ok_count} fichier(s) Switch importé(s) !"), ACCENT_OK);
                }
                return;
            }
        }
        if cat == ConsoleCategory::Nintendo3ds {
            let mut ok_count = 0usize;
            let mut cia_queue = Vec::new();
            for src in files {
                let ext = src.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
                if ext == "zip" {
                    match n3ds::import_pretendo_zip(src) {
                        Ok((ips, cias)) => {
                            ok_count += ips + cias;
                            self.toast(format!("Pack Pretendo/Luma : {ips} patch(s), {cias} .cia installé(s)."), ACCENT_OK);
                        }
                        Err(e) => self.toast(e, ACCENT_RED),
                    }
                    continue;
                }
                if ext == "cia" {
                    cia_queue.push(src.clone());
                    continue;
                }
                let fname = src.file_name().and_then(|s| s.to_str()).unwrap_or("bios.bin");
                if fname.eq_ignore_ascii_case("aes_keys.txt") && n3ds::keys_health() == n3ds::KeysState::Ready {
                    if let Ok(raw) = fs::read_to_string(src) {
                        if !n3ds::keys_ready_in_text(&raw) {
                            self.toast("aes_keys.txt complet conservé (fichier sélectionné incomplet).", ACCENT_GOLD);
                            continue;
                        }
                    }
                }
                let rel = n3ds::classify_system_rel(fname).unwrap_or_else(|| format!("sysdata/{fname}"));
                if n3ds::import_system_file(src, &rel).is_ok() {
                    ok_count += 1;
                }
            }
            if !cia_queue.is_empty() {
                self.install_files(ConsoleCategory::Nintendo3ds, cia_queue);
            }
            n3ds::sync_azahar_files(Some(self.is_pretendo_enabled()));
            if ok_count > 0 {
                if n3ds::keys_health() == n3ds::KeysState::Ready {
                    self.last_3ds_error = None;
                }
                self.toast(format!("{ok_count} fichier(s) 3DS installé(s) !"), ACCENT_OK);
            }
            return;
        }
        let mut target_dir = console_params_dir(cat.id());
        let sub = cat.default_bios_subdir();
        if !sub.is_empty() {
            target_dir = target_dir.join(sub);
        }
        let _ = fs::create_dir_all(&target_dir);
        let mut ok_count = 0usize;
        for src in files {
            if let Some(fname) = src.file_name() {
                if fs::copy(src, target_dir.join(fname)).is_ok() {
                    ok_count += 1;
                }
            }
        }
        if ok_count > 0 {
            self.toast(format!("{} fichier(s) BIOS / Firmware installé(s) pour {} !", ok_count, cat.name()), ACCENT_OK);
        } else {
            self.toast("Aucun fichier BIOS copié.", ACCENT_RED);
        }
    }

    fn render_settings_audio(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new("Son des jeux").size(16.0).strong().color(accent2()));
        ui.label(RichText::new(format!("Périphérique actif : {} ({} Hz)", self.audio.device_name, self.audio.output_rate())).size(12.5).color(TEXT_MUTED));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("SORTIE AUDIO").size(11.5).strong().color(TEXT_MUTED));
            if ui.small_button("Actualiser").clicked() {
                self.bgm.play_press();
                self.audio_devices = NativeAudioEngine::list_output_devices();
            }
        });
        ui.add_space(4.0);
        let devices = self.audio_devices.clone();
        let mut chosen_device: Option<String> = None;
        ui.horizontal_wrapped(|ui| {
            if chip(ui, "Par défaut (système)", self.settings.audio_output_device.is_empty(), accent2()).clicked() {
                chosen_device = Some(String::new());
            }
            for dev in &devices {
                if chip(ui, dev, self.settings.audio_output_device == *dev, accent2()).clicked() {
                    chosen_device = Some(dev.clone());
                }
            }
        });
        if let Some(target) = chosen_device {
            self.settings.audio_output_device = target.clone();
            self.audio.set_output_device(&target);
            self.bgm.set_output_device(target);
            self.settings.save();
            self.bgm.play_press();
        }
        ui.add_space(10.0);
        let mut vol = self.settings.volume;
        if ui.add(egui::Slider::new(&mut vol, 0.0..=1.0).custom_formatter(|v, _| format!("{:.0} %", v * 100.0)).text("Volume des jeux")).changed() {
            self.settings.volume = vol;
            self.audio.set_volume(vol);
            self.settings.save();
        }
        ui.add_space(8.0);
        let mut muted = self.settings.muted;
        if ui.checkbox(&mut muted, "Couper le son des jeux").changed() {
            self.settings.muted = muted;
            self.audio.set_muted(muted);
            self.bgm.set_enabled(self.settings.bgm_enabled && !muted);
            self.bgm.set_sfx_enabled(self.settings.ui_sfx_enabled && !muted);
            self.settings.save();
        }

        ui.add_space(16.0);
        ui.separator();
        ui.add_space(12.0);

        // Musique de fond des menus + Sons UI (mouseover / press)
        let bgm_snap = self.bgm.snapshot();
        ui.label(RichText::new("Musique et sons des menus").size(16.0).strong().color(ACCENT_OK));
        ui.label(RichText::new("La musique se met en pause dès que tu lances un jeu.").size(12.0).color(TEXT_MUTED));
        ui.add_space(10.0);

        let mut bgm_en = self.settings.bgm_enabled;
        if ui.checkbox(&mut bgm_en, "Activer la musique de fond dans les menus").changed() {
            self.settings.bgm_enabled = bgm_en;
            self.bgm.set_enabled(bgm_en && !self.settings.muted);
            self.settings.save();
        }
        let mut sfx_en = self.settings.ui_sfx_enabled;
        if ui.checkbox(&mut sfx_en, "Sons de navigation").changed() {
            self.settings.ui_sfx_enabled = sfx_en;
            self.bgm.set_sfx_enabled(sfx_en && !self.settings.muted);
            self.settings.save();
            if sfx_en {
                self.bgm.play_press();
            }
        }
        ui.add_space(8.0);
        let mut bgm_vol = self.settings.bgm_volume;
        if ui.add(egui::Slider::new(&mut bgm_vol, 0.0..=1.0).custom_formatter(|v, _| format!("{:.0} %", v * 100.0)).text("Volume de la musique")).changed() {
            self.settings.bgm_volume = bgm_vol;
            self.bgm.set_volume(bgm_vol);
            self.settings.save();
        }
        let mut sfx_vol = self.settings.ui_sfx_volume;
        if ui.add(egui::Slider::new(&mut sfx_vol, 0.0..=1.0).custom_formatter(|v, _| format!("{:.0} %", v * 100.0)).text("Volume des sons")).changed() {
            self.settings.ui_sfx_volume = sfx_vol;
            self.bgm.set_sfx_volume(sfx_vol);
            self.settings.save();
        }

        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if ui.button("⏮").clicked() {
                self.bgm.play_press();
                self.bgm.prev_track();
            }
            if ui.button(if bgm_snap.playing { "⏸ Pause" } else { "▶ Lecture" }).clicked() {
                self.bgm.play_press();
                self.bgm.toggle_play();
            }
            if ui.button("⏭").clicked() {
                self.bgm.play_press();
                self.bgm.next_track();
            }
            if ui.button("Relire le dossier Musique").clicked() {
                self.bgm.play_press();
                self.bgm.reload_tracks();
            }
        });

        ui.add_space(10.0);
        ui.label(RichText::new("PISTE").size(11.5).strong().color(TEXT_MUTED));
        ui.add_space(4.0);
        if ui.selectable_label(self.settings.bgm_track == "auto", "♪ Playlist aléatoire en boucle (fondu)").clicked() {
            self.bgm.play_press();
            self.settings.bgm_track = "auto".into();
            self.bgm.select_track("auto".into());
            self.settings.save();
        }
        for tr in &bgm_snap.tracks {
            let is_sel = self.settings.bgm_track.eq_ignore_ascii_case(&tr.file_name);
            let is_now = bgm_snap.current_name == tr.display_name;
            let lbl = if is_now && bgm_snap.playing {
                format!("▶ {} (en cours)", tr.display_name)
            } else {
                format!("♪ {}", tr.display_name)
            };
            if ui.selectable_label(is_sel, lbl).clicked() {
                self.bgm.play_press();
                self.settings.bgm_track = tr.file_name.clone();
                self.bgm.select_track(tr.file_name.clone());
                self.settings.save();
            }
        }
    }

    fn render_settings_controls(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, cat: ConsoleCategory) {
        let cid = cat.id().to_string();
        let (accent_c, _) = cat.glow_colors();

        // 2. Choix Clavier / Manette + Presets propres a CETTE console
        ui.horizontal_wrapped(|ui| {
            let kb_active = !self.controls_pad_mode;
            if ui
                .add(
                    egui::Button::new(RichText::new("Clavier").size(12.5).strong().color(if kb_active { ON_ACCENT } else { TEXT_MAIN }))
                        .fill(if kb_active { accent_c } else { BG_CARD2 })
                        .rounding(Rounding::same(10.0)),
                )
                .clicked()
            {
                self.controls_pad_mode = false;
                self.remapping = None;
            }
            if ui
                .add(
                    egui::Button::new(RichText::new("Manette").size(12.5).strong().color(if !kb_active { ON_ACCENT } else { TEXT_MAIN }))
                        .fill(if !kb_active { ACCENT_OK } else { BG_CARD2 })
                        .rounding(Rounding::same(10.0)),
                )
                .clicked()
            {
                self.controls_pad_mode = true;
                self.remapping = None;
            }
            ui.add_space(8.0);
            if ui.button("Flèches").clicked() {
                self.settings.apply_console_key_preset(&cid, false);
                self.remapping = None;
                self.settings.save();
                self.toast(format!("{} : Flèches appliqué", cat.short_name()), accent_c);
            }
            if ui.button("ZQSD").clicked() {
                self.settings.apply_console_key_preset(&cid, true);
                self.remapping = None;
                self.settings.save();
                self.toast(format!("{} : ZQSD appliqué", cat.short_name()), accent_c);
            }
            if ui.button("Réinitialiser").clicked() {
                self.settings.reset_console_pad(&cid);
                self.remapping = None;
                self.settings.save();
                self.toast(format!("{} : manette réinitialisée", cat.short_name()), ACCENT_GOLD);
            }
        });

        ui.add_space(12.0);

        // 3. SCHEMA VISUEL INTERACTIF DE LA CONSOLE (ex: Game Boy ctrl_gb.png — cliquable bouton par bouton!)
        let hotspots = cat.hotspots();
        if let (Some(tex), false) = (self.controller_texture(cat).cloned(), hotspots.is_empty()) {
            let tsz = tex.size_vec2();
            let aspect = if tsz.y > 0.0 { tsz.x / tsz.y } else { 1.41 };
            let avail_w = ui
                .available_width()
                .min(if aspect > 2.0 { 600.0 } else if aspect > 1.55 { 540.0 } else { 480.0 })
                .max(280.0);
            let img_h = (avail_w / aspect).min(if aspect > 1.55 { 330.0 } else { 315.0 });
            let img_w = img_h * aspect;

            egui::Frame::none()
                .fill(Color32::from_rgba_unmultiplied(12, 16, 28, 225))
                .stroke(Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(accent_c.r(), accent_c.g(), accent_c.b(), 85)))
                .rounding(Rounding::same(18.0))
                .inner_margin(12.0)
                .show(ui, |ui| {
                    ui.vertical_centered(|ui| {
                        let mode_lbl = if self.controls_pad_mode { "MANETTE" } else { "CLAVIER" };
                        ui.label(
                            RichText::new(format!("Clique directement sur un bouton ({}) pour le remapper", mode_lbl))
                                .size(11.5)
                                .color(TEXT_MUTED),
                        );
                        ui.add_space(8.0);

                        let (rect, _) = ui.allocate_exact_size(Vec2::new(img_w, img_h), egui::Sense::hover());
                        ui.painter().image(
                            tex.id(),
                            rect,
                            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                            Color32::WHITE,
                        );

                        let is_kb = !self.controls_pad_mode;
                        let t = self.start_instant.elapsed().as_secs_f32();
                        let pulse = (t * 6.0).sin() * 0.5 + 0.5;

                        for hs in hotspots {
                            let center = Pos2::new(
                                rect.left() + rect.width() * hs.nx,
                                rect.top() + rect.height() * hs.ny,
                            );
                            let hit_sz = Vec2::new(
                                (rect.width() * hs.rx * 2.0).max(40.0),
                                (rect.height() * hs.ry * 2.0).max(28.0),
                            );
                            let hit_rect = Rect::from_center_size(center, hit_sz);
                            let hresp = ui.interact(
                                hit_rect,
                                ui.make_persistent_id(format!("ctrl_hs_{}_{}", cid, hs.action)),
                                egui::Sense::click(),
                            );
                            let hovered = hresp.hovered();
                            let waiting = self.remapping.as_ref()
                                == Some(&(cid.clone(), is_kb, hs.action.to_string()));
                            let held_live = self.is_action_held_for(ctx, &cid, hs.action);

                            let raw_bind = if is_kb {
                                self.settings.key_for(&cid, hs.action)
                            } else {
                                self.settings.pad_for(&cid, hs.action)
                            };
                            let disp_bind = if waiting {
                                "...".to_string()
                            } else {
                                short_key_label(&raw_bind)
                            };

                            let badge_w = (disp_bind.chars().count() as f32 * 8.0 + 18.0).clamp(36.0, 86.0);
                            let badge_rect = Rect::from_center_size(center, Vec2::new(badge_w, 24.0));
                            let (bg, border, fg) = if waiting {
                                let a = (190.0 + pulse * 65.0) as u8;
                                (
                                    Color32::from_rgba_unmultiplied(ACCENT_GOLD.r(), ACCENT_GOLD.g(), ACCENT_GOLD.b(), a),
                                    Color32::WHITE,
                                    ON_ACCENT,
                                )
                            } else if held_live {
                                (ACCENT_OK, Color32::WHITE, ON_ACCENT)
                            } else if hovered {
                                (accent_c, Color32::WHITE, ON_ACCENT)
                            } else {
                                (
                                    Color32::from_rgba_unmultiplied(12, 15, 26, 224),
                                    Color32::from_rgba_unmultiplied(accent_c.r(), accent_c.g(), accent_c.b(), 200),
                                    Color32::WHITE,
                                )
                            };

                            ui.painter().rect(
                                badge_rect,
                                Rounding::same(8.0),
                                bg,
                                Stroke::new(if waiting || hovered { 2.0_f32 } else { 1.2_f32 }, border),
                            );
                            ui.painter().text(
                                badge_rect.center(),
                                egui::Align2::CENTER_CENTER,
                                disp_bind,
                                FontId::proportional(11.5),
                                fg,
                            );

                            if hresp.clicked() {
                                self.remapping = Some((cid.clone(), is_kb, hs.action.to_string()));
                            }
                            let tip_bind = if raw_bind.is_empty() { "Aucune" } else { raw_bind.as_str() };
                            hresp.on_hover_text(format!("{} : {}", hs.label, tip_bind));
                        }
                    });
                });
            ui.add_space(12.0);
        }

        if let Some((ref rcid, is_kb, ref ract)) = self.remapping.clone() {
            let hint = if is_kb {
                format!(
                    "Appuie sur une touche du clavier pour « {} » (Suppr : aucune · Échap : annuler)",
                    action_label(rcid, ract)
                )
            } else {
                format!(
                    "Appuie sur un bouton de la manette pour « {} » (Échap : annuler)",
                    action_label(rcid, ract)
                )
            };
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(hint).size(12.5).strong().color(ACCENT_GOLD));
                if ui
                    .add(
                        egui::Button::new(RichText::new("Aucune (vider)").size(11.5).strong().color(Color32::WHITE))
                            .fill(Color32::from_rgb(76, 42, 52))
                            .rounding(Rounding::same(8.0)),
                    )
                    .clicked()
                {
                    if is_kb {
                        self.settings.set_key_for(rcid, ract, String::new());
                    } else {
                        self.settings.set_pad_for(rcid, ract, String::new());
                    }
                    self.settings.save();
                    self.remapping = None;
                    self.toast(format!("{} : Aucune", action_label(rcid, ract)), ACCENT_OK);
                }
            });
            ui.add_space(8.0);
        }

        // Permet de vérifier d'un coup d'œil que la manette répond.
        let status = if !self.gamepad_connected {
            "Aucune manette détectée".to_string()
        } else if self.pad_pressed.is_empty() {
            "Manette détectée".to_string()
        } else {
            let mut held: Vec<String> = self.pad_pressed.iter().map(|b| short_key_label(b)).collect();
            held.sort();
            format!("Manette détectée : {}", held.join("  "))
        };
        ui.label(RichText::new(status).size(12.0).color(if self.gamepad_connected { ACCENT_OK } else { TEXT_MUTED }));
        ui.add_space(8.0);

        // 4. Liste des touches specifiques a CETTE console (uniquement ses vrais boutons!)
        ui.label(RichText::new(format!("BOUTONS {}", cat.name().to_uppercase())).size(11.5).strong().color(TEXT_MUTED));
        ui.add_space(6.0);
        egui::Grid::new(format!("remap_grid_{}", cid)).num_columns(5).spacing([8.0, 6.0]).show(ui, |ui| {
            ui.label(RichText::new("BOUTON").size(11.0).strong().color(TEXT_MUTED));
            ui.label(RichText::new("CLAVIER").size(11.0).strong().color(accent_c));
            ui.label("");
            ui.label(RichText::new("MANETTE").size(11.0).strong().color(ACCENT_OK));
            ui.label("");
            ui.end_row();
            for &(aid, label) in cat.buttons() {
                ui.label(RichText::new(label).strong());
                let wk = self.remapping.as_ref() == Some(&(cid.clone(), true, aid.to_string()));
                let raw_k = self.settings.key_for(&cid, aid);
                let kl = if wk {
                    "Appuie...".to_string()
                } else if raw_k.is_empty() {
                    "Aucune".to_string()
                } else {
                    raw_k.clone()
                };
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(kl)
                                .monospace()
                                .strong()
                                .color(if wk {
                                    ON_ACCENT
                                } else if raw_k.is_empty() {
                                    TEXT_MUTED
                                } else {
                                    accent2()
                                }),
                        )
                        .fill(if wk { ACCENT_GOLD } else { BG_DEEP })
                        .min_size(Vec2::new(108.0, 26.0)),
                    )
                    .clicked()
                {
                    self.remapping = Some((cid.clone(), true, aid.to_string()));
                }
                if ui
                    .add_enabled(
                        !raw_k.is_empty(),
                        egui::Button::new(RichText::new("×").size(12.0).color(if raw_k.is_empty() { TEXT_MUTED } else { ACCENT_RED }))
                            .fill(BG_CARD2)
                            .min_size(Vec2::new(24.0, 26.0)),
                    )
                    .on_hover_text("Retirer la touche (Aucune)")
                    .clicked()
                {
                    self.settings.set_key_for(&cid, aid, String::new());
                    self.settings.save();
                    if wk {
                        self.remapping = None;
                    }
                    self.toast(format!("{} : Aucune", label), ACCENT_OK);
                }
                let wp = self.remapping.as_ref() == Some(&(cid.clone(), false, aid.to_string()));
                let raw_p = self.settings.pad_for(&cid, aid);
                let pl = if wp {
                    "Appuie...".to_string()
                } else if raw_p.is_empty() {
                    "Aucune".to_string()
                } else {
                    short_key_label(&raw_p)
                };
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(pl)
                                .monospace()
                                .strong()
                                .color(if wp {
                                    ON_ACCENT
                                } else if raw_p.is_empty() {
                                    TEXT_MUTED
                                } else {
                                    ACCENT_OK
                                }),
                        )
                        .fill(if wp { ACCENT_GOLD } else { BG_DEEP })
                        .min_size(Vec2::new(108.0, 26.0)),
                    )
                    .clicked()
                {
                    self.remapping = Some((cid.clone(), false, aid.to_string()));
                }
                if ui
                    .add_enabled(
                        !raw_p.is_empty(),
                        egui::Button::new(RichText::new("×").size(12.0).color(if raw_p.is_empty() { TEXT_MUTED } else { ACCENT_RED }))
                            .fill(BG_CARD2)
                            .min_size(Vec2::new(24.0, 26.0)),
                    )
                    .on_hover_text("Retirer le bouton (Aucune)")
                    .clicked()
                {
                    self.settings.set_pad_for(&cid, aid, String::new());
                    self.settings.save();
                    if wp {
                        self.remapping = None;
                    }
                    self.toast(format!("{} : Aucune", label), ACCENT_OK);
                }
                ui.end_row();
            }
        });

        ui.add_space(14.0);
        ui.separator();
        ui.add_space(8.0);

        // 5. Raccourcis de l'émulateur, au clavier uniquement
        ui.label(RichText::new("RACCOURCIS CLAVIER").size(11.5).strong().color(TEXT_MUTED));
        ui.add_space(6.0);
        egui::Grid::new(format!("remap_emu_{}", cid)).num_columns(3).spacing([8.0, 6.0]).show(ui, |ui| {
            for &(aid, label) in EMU_SHORTCUT_ACTIONS {
                ui.label(RichText::new(label).color(TEXT_MAIN));
                let wk = self.remapping.as_ref() == Some(&(cid.clone(), true, aid.to_string()));
                let raw_k = self.settings.key_for(&cid, aid);
                let kl = if wk {
                    "Appuie...".to_string()
                } else if raw_k.is_empty() {
                    "Aucune".to_string()
                } else {
                    raw_k.clone()
                };
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(kl)
                                .monospace()
                                .strong()
                                .color(if wk {
                                    ON_ACCENT
                                } else if raw_k.is_empty() {
                                    TEXT_MUTED
                                } else {
                                    accent2()
                                }),
                        )
                        .fill(if wk { ACCENT_GOLD } else { BG_DEEP })
                        .min_size(Vec2::new(108.0, 24.0)),
                    )
                    .clicked()
                {
                    self.remapping = Some((cid.clone(), true, aid.to_string()));
                }
                if ui
                    .add_enabled(
                        !raw_k.is_empty(),
                        egui::Button::new(RichText::new("×").size(12.0).color(if raw_k.is_empty() { TEXT_MUTED } else { ACCENT_RED }))
                            .fill(BG_CARD2)
                            .min_size(Vec2::new(24.0, 24.0)),
                    )
                    .on_hover_text("Retirer la touche (Aucune)")
                    .clicked()
                {
                    self.settings.set_key_for(&cid, aid, String::new());
                    self.settings.save();
                    if wk {
                        self.remapping = None;
                    }
                    self.toast(format!("{} : Aucune", label), ACCENT_OK);
                }
                ui.end_row();
            }
        });
    }

    fn render_settings_ra_inline(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new("Compte RetroAchievements.org").size(16.0).strong().color(ACCENT_GOLD));
        let has_tok = !self.settings.ra_token.is_empty() && !self.settings.ra_username.is_empty();
        if has_tok {
            ui.label(
                RichText::new(format!("Connecté ({}) — succès débloqués en direct", self.settings.ra_username))
                    .size(12.5)
                    .strong()
                    .color(ACCENT_OK),
            );
        } else {
            ui.label(
                RichText::new("Connecte-toi avec ton pseudo + mot de passe RA.org pour activer le déblocage en jeu (le mot de passe n'est jamais enregistré).")
                    .size(12.0)
                    .color(TEXT_MUTED),
            );
        }
        ui.add_space(10.0);
        ui.label("Pseudo RA.org :");
        self.text_field(ui, TextField::RaUser, "Pseudo", 340.0);
        ui.add_space(8.0);
        ui.label("Mot de passe RA.org (pour obtenir le token émulateur) :");
        self.text_field(ui, TextField::RaPassword, "Mot de passe", 340.0);
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if ui
                .add(
                    egui::Button::new(RichText::new("Se connecter à RA.org").strong().color(ON_ACCENT))
                        .fill(ACCENT_GOLD)
                        .rounding(Rounding::same(10.0)),
                )
                .clicked()
            {
                let u = self.settings.ra_username.trim().to_string();
                let p = self.ra_password_input.clone();
                if u.is_empty() || p.is_empty() {
                    self.toast("Entre ton pseudo ET ton mot de passe RA.org.", ACCENT_RED);
                } else {
                    self.settings.ra_username = u.clone();
                    self.settings.save();
                    self.achievements.login_ra_async(u, p);
                    self.ra_password_input.clear();
                    self.toast("Connexion à RetroAchievements.org...", ACCENT_GOLD);
                }
            }
            if has_tok && ui.button("Déconnecter").clicked() {
                self.settings.ra_token.clear();
                self.settings.save();
                self.toast("Déconnecté de RetroAchievements.org.", TEXT_MUTED);
            }
        });
        ui.add_space(12.0);
        ui.separator();
        ui.add_space(6.0);
        ui.label(RichText::new(format!("Web API Key optionnelle ({} car.) :", self.settings.ra_api_key.len())).size(11.5).color(TEXT_MUTED));
        self.text_field(ui, TextField::RaKey, "Web API Key", 340.0);
        ui.add_space(6.0);
        if ui.small_button("Resynchroniser le jeu actif").clicked() {
            self.settings.ra_username = self.settings.ra_username.trim().to_string();
            self.settings.ra_api_key = self.settings.ra_api_key.trim().to_string();
            self.settings.save();
            let md5 = if !self.achievements.current_rom_md5.is_empty() {
                self.achievements.current_rom_md5.clone()
            } else if let Some(r) = self.last_played_rom() {
                crate::achievements::compute_rom_md5(&r)
            } else {
                String::new()
            };
            if !self.settings.ra_username.is_empty() && (!self.settings.ra_token.is_empty() || !self.settings.ra_api_key.is_empty()) && !md5.is_empty() {
                self.achievements.sync_ra_cloud_async(
                    self.settings.ra_username.clone(),
                    self.settings.ra_token.clone(),
                    self.settings.ra_api_key.clone(),
                    md5,
                );
                self.toast("Synchronisation lancée !", ACCENT_GOLD);
            } else {
                self.toast("Connecte-toi et lance un jeu pour synchroniser.", accent2());
            }
        }
    }

    // =========================================================================
    // VUE BIBLIOTHEQUE (#v-library) — MISE EN PAGE 2 COLONNES (GRILLE 4 COLS | SIDEBAR CONSOLE)
    // =========================================================================

    fn render_library(&mut self, ui: &mut egui::Ui) {
        self.render_pc_topbar(ui);
        ui.add_space(12.0);

        let cat = self.selected_console;
        let (glow_c1, glow_c2) = cat.glow_colors();
        let t = self.start_instant.elapsed().as_secs_f32();
        let dt = ui.ctx().input(|i| i.unstable_dt).clamp(0.001, 0.05);
        if self.library_enter_anim < 1.0 {
            self.library_enter_anim = (self.library_enter_anim + dt * 2.0).min(1.0);
            ui.ctx().request_repaint();
        }
        let lib_ease = 1.0 - (1.0 - self.library_enter_anim).powi(3);
        let enter_offset_y = (1.0 - lib_ease) * 18.0;
        let cat_roms: Vec<PathBuf> = self.roms_for_console(cat).to_vec();
        let ext_label = cat.extensions().iter().map(|e| format!(".{}", e)).collect::<Vec<_>>().join(" / ");
        let ach_done = self.achievements.earned_count();
        let ach_tot = self.achievements.total_count();

        let avail = ui.available_rect_before_wrap();
        let gap = 18.0_f32;
        let sidebar_w = (avail.width() * 0.27).clamp(285.0, 340.0);
        let left_w = (avail.width() - sidebar_w - gap).max(360.0);

        let left_rect = Rect::from_min_size(avail.min, Vec2::new(left_w, avail.height()));
        let right_rect = Rect::from_min_size(
            Pos2::new(left_rect.right() + gap, avail.top()),
            Vec2::new(sidebar_w, avail.height()),
        );

        let mut to_launch: Option<PathBuf> = None;
        let mut trigger_import = false;
        let mut trigger_load_folder = false;
        let mut rescrape_single: Option<PathBuf> = None;
        let mut pick_cover_single: Option<PathBuf> = None;
        let mut open_controls = false;
        let mut open_console_settings = false;
        let mut switch_delta: isize = 0;
        let cov_prog = self.covers.snapshot();
        let ctx_clone = ui.ctx().clone();

        // ---------------------------------------------------------------------
        // COLONNE GAUCHE (~73%) : GRILLE 4 COLONNES VIRTUALISEE (60 FPS MEME AVEC 10 000 ROMs!)
        // ---------------------------------------------------------------------
        ui.painter().rect(
            left_rect,
            Rounding::same(24.0),
            Color32::from_rgba_unmultiplied(16, 20, 34, 212),
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 24)),
        );

        let left_inner = left_rect.shrink(18.0);
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(left_inner), |ui| {
            // Barre de recherche fine + Charger dossier + Telechargeur de jaquettes
            ui.horizontal(|ui| {
                let hint = format!("Rechercher un jeu {} ({})...", cat.name(), ext_label);
                let ps3 = cat == ConsoleCategory::Ps3;
                let switch = matches!(cat, ConsoleCategory::Switch | ConsoleCategory::Switch2);
                let install = ps3 || cat == ConsoleCategory::Nintendo3ds || switch;
                let buttons_w = if install { 356.0 } else { 226.0 };
                self.text_field(ui, TextField::Search, &hint, (left_inner.width() - buttons_w).max(120.0));
                if install
                    && ui
                        .add_enabled(
                            self.installer.is_none() && self.switch_installer.is_none(),
                            egui::Button::new(RichText::new("Installer").size(12.5).strong().color(ON_ACCENT))
                                .fill(glow_c1)
                                .rounding(Rounding::same(10.0))
                                .min_size(Vec2::new(122.0, 30.0)),
                        )
                        .on_hover_text(if ps3 {
                            "Jeu téléchargé, mise à jour ou contenu supplémentaire (.pkg)"
                        } else if switch {
                            "Jeu, mise à jour (MAJ) ou DLC Switch / Switch 2 (.nsp, .xci, .nup, .nro, .nca)"
                        } else {
                            "Jeu chiffré, mise à jour ou contenu supplémentaire (.3ds, .cci, .cxi, .cia)"
                        })
                        .clicked()
                {
                    self.bgm.play_press();
                    let exts: &[&str] = if ps3 {
                        &["pkg"]
                    } else if switch {
                        &["nsp", "xci", "nup", "nro", "nca"]
                    } else {
                        &["3ds", "cci", "cxi", "cia"]
                    };
                    self.pick(
                        &format!("REVOLATION - Installer un jeu, une mise à jour ou un contenu {}", cat.short_name()),
                        exts,
                        true,
                        PickFor::Install(cat),
                    );
                }
                if ui
                    .add(
                        egui::Button::new(RichText::new("Dossier").size(12.5).strong().color(Color32::WHITE))
                            .fill(BG_CARD2)
                            .stroke(Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(glow_c1.r(), glow_c1.g(), glow_c1.b(), 120)))
                            .rounding(Rounding::same(10.0))
                            .min_size(Vec2::new(112.0, 30.0)),
                    )
                    .clicked()
                {
                    trigger_load_folder = true;
                }
                if ui
                    .add(
                        egui::Button::new(RichText::new("Actualiser").size(12.5).color(TEXT_MAIN))
                            .fill(BG_CARD2)
                            .rounding(Rounding::same(10.0))
                            .min_size(Vec2::new(92.0, 30.0)),
                    )
                    .clicked()
                {
                    self.refresh_roms();
                }
            });
            if let Some(progress) = self
                .installer
                .as_ref()
                .map(|i| i.progress.clone())
                .or_else(|| self.switch_installer.as_ref().map(|(_, i)| i.progress.clone()))
            {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let label = progress.label.lock().unwrap().clone();
                    let frac = progress.fraction();
                    ui.add(egui::ProgressBar::new(frac).desired_width(220.0).fill(glow_c1).text(format!("{:.0} %", frac * 100.0)));
                    if ui.button("Annuler").clicked() {
                        progress.cancel.store(true, Ordering::Relaxed);
                    }
                    ui.add(egui::Label::new(RichText::new(label).size(12.0).color(TEXT_MAIN)).truncate());
                });
            }
            if cov_prog.busy && cov_prog.total > 0 {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let frac = cov_prog.processed as f32 / cov_prog.total as f32;
                    ui.add(egui::ProgressBar::new(frac).desired_width(140.0).fill(glow_c1));
                    ui.label(
                        RichText::new(format!("Jaquettes : {} / {}", cov_prog.processed, cov_prog.total))
                            .size(11.5)
                            .color(TEXT_MUTED),
                    );
                });
            }
            ui.add_space(12.0);

            let q = self.search_query.trim().to_lowercase();
            let filtered: Vec<PathBuf> = cat_roms
                .iter()
                .filter(|p| q.is_empty() || crate::discs::title(p).to_lowercase().contains(&q))
                .cloned()
                .collect();

            let grid_h = (left_inner.bottom() - ui.cursor().top()).max(180.0);
            let cols: usize = 4;
            let cell_gap = 14.0_f32;
            let scroll_w = (left_inner.width() - 12.0).max(320.0);
            let tile_w = ((scroll_w - cell_gap * (cols as f32 - 1.0)) / cols as f32).max(105.0);
            let tile_h = ((tile_w / cat.cover_aspect()).round() + 40.0).clamp(135.0, 360.0);
            let tile_size = Vec2::new(tile_w, tile_h);
            let total_cells = filtered.len() + 1;
            let rows = (total_cells + cols - 1) / cols;
            let row_h = tile_h + cell_gap;

            // Auto-scroll fluide vers la tuile selectionnee a la manette
            let apply_pad_scroll = self.pad_lib_need_scroll;
            if apply_pad_scroll {
                let target_row = (self.pad_lib_idx.min(total_cells.saturating_sub(1))) / cols;
                let row_top = target_row as f32 * row_h;
                let row_bot = row_top + row_h;
                if row_top < self.pad_lib_scroll_offset {
                    self.pad_lib_scroll_offset = row_top;
                } else if row_bot > self.pad_lib_scroll_offset + grid_h {
                    self.pad_lib_scroll_offset = (row_bot - grid_h).max(0.0);
                }
                self.pad_lib_need_scroll = false;
            }

            // Rendu virtualise show_rows : ne dessine QUE les lignes visibles -> fluide meme avec 10 000+ ROMs!
            ui.visuals_mut().clip_rect_margin = 14.0; // la tuile choisie dépasse un peu
            let mut sa = egui::ScrollArea::vertical()
                .id_salt("library_4col_grid")
                .max_height(grid_h)
                .auto_shrink([false, false]);
            if apply_pad_scroll {
                sa = sa.vertical_scroll_offset(self.pad_lib_scroll_offset);
            }
            let scroll_out = sa.show_rows(ui, row_h, rows, |ui, row_range| {
                    for row in row_range {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = cell_gap;
                            for col in 0..cols {
                                let idx = row * cols + col;
                                let pad_focused = self.gamepad_connected
                                    && self.pad_lib_sidebar.is_none()
                                    && !self.drawer_open
                                    && !self.settings_open
                                    && idx == self.pad_lib_idx;
                                if idx < filtered.len() {
                                    let rom = &filtered[idx];
                                    let tile_id = ui.make_persistent_id(format!("tile_{}", rom.display()));
                                    let cover_tex_id = self.ensure_cover_texture(&ctx_clone, cat.id(), rom);
                                    let prev_anim = *self.tile_hover_anims.get(&tile_id).unwrap_or(&0.0);
                                    let prev_sheen = *self.tile_sheen_anims.get(&tile_id).unwrap_or(&1.0);
                                    let (clicked, hovered_tile, req_scrape, req_pick) = self.render_game_tile(
                                        ui,
                                        rom,
                                        tile_size,
                                        cover_tex_id,
                                        pad_focused,
                                        prev_anim,
                                        prev_sheen,
                                        t,
                                        enter_offset_y,
                                    );
                                    let active = hovered_tile || pad_focused;
                                    let target_a = if active { 1.0_f32 } else { 0.0_f32 };
                                    let speed = if active { 15.0 } else { 11.0 };
                                    let next_anim = prev_anim + (target_a - prev_anim) * (dt * speed).min(1.0);
                                    let next_anim = if (target_a - next_anim).abs() < 0.005 { target_a } else { next_anim };
                                    if active && !self.tile_sheen_anims.contains_key(&tile_id) {
                                        // Declenche le reflet diagonal brillant une seule fois a l'entree sur la tuile
                                        self.tile_sheen_anims.insert(tile_id, 0.001);
                                        ctx_clone.request_repaint();
                                    } else if let Some(sp) = self.tile_sheen_anims.get_mut(&tile_id) {
                                        if *sp < 1.0 {
                                            *sp = (*sp + dt * 1.15).min(1.0);
                                            ctx_clone.request_repaint();
                                        }
                                    }
                                    if !active && next_anim <= 0.001 {
                                        self.tile_sheen_anims.remove(&tile_id);
                                    }
                                    if next_anim > 0.001 || active {
                                        self.tile_hover_anims.insert(tile_id, next_anim);
                                        if (next_anim - target_a).abs() > 0.005 || active {
                                            ctx_clone.request_repaint();
                                        }
                                    } else {
                                        self.tile_hover_anims.remove(&tile_id);
                                    }
                                    if hovered_tile {
                                        self.frame_hover_id = Some(tile_id);
                                    }
                                    if clicked {
                                        to_launch = Some(rom.clone());
                                    }
                                    if req_scrape {
                                        rescrape_single = Some(rom.clone());
                                    }
                                    if req_pick {
                                        pick_cover_single = Some(rom.clone());
                                    }
                                } else if idx == filtered.len() {
                                    let add_id = ui.make_persistent_id("tile_add_rom");
                                    let prev_anim = *self.tile_hover_anims.get(&add_id).unwrap_or(&0.0);
                                    let (rect, resp) = ui.allocate_exact_size(tile_size, egui::Sense::click());
                                    let hov = resp.hovered();
                                    let hi = hov || pad_focused;
                                    let target_a = if hi { 1.0_f32 } else { 0.0_f32 };
                                    let next_anim = prev_anim + (target_a - prev_anim) * (dt * 14.0).min(1.0);
                                    if next_anim > 0.001 || hi {
                                        self.tile_hover_anims.insert(add_id, next_anim);
                                        if (next_anim - target_a).abs() > 0.005 {
                                            ctx_clone.request_repaint();
                                        }
                                    } else {
                                        self.tile_hover_anims.remove(&add_id);
                                    }
                                    let ease = 1.0 - (1.0 - prev_anim).powi(3);
                                    if hov {
                                        self.frame_hover_id = Some(add_id);
                                    }
                                    let dr = rect
                                        .expand(tile_w * 0.028 * ease)
                                        .translate(Vec2::new(0.0, -6.0 * ease + enter_offset_y));
                                    if ease > 0.02 {
                                        ui.painter().rect_filled(
                                            dr.expand(5.0 * ease),
                                            Rounding::same(20.0),
                                            Color32::from_rgba_unmultiplied(glow_c1.r(), glow_c1.g(), glow_c1.b(), (42.0 * ease) as u8),
                                        );
                                    }
                                    ui.painter().rect(
                                        dr,
                                        Rounding::same(16.0),
                                        Color32::from_rgba_unmultiplied(22, 27, 44, lerp_f32(180.0, 240.0, ease) as u8),
                                        Stroke::new(
                                            lerp_f32(1.0, if pad_focused { 2.5 } else { 2.0 }, ease),
                                            lerp_color(Color32::from_rgba_unmultiplied(255, 255, 255, 26), glow_c1, ease),
                                        ),
                                    );
                                    ui.painter().text(
                                        Pos2::new(dr.center().x, dr.center().y - 12.0),
                                        egui::Align2::CENTER_CENTER,
                                        "+",
                                        FontId::proportional(lerp_f32(34.0, 38.0, ease)),
                                        glow_c1,
                                    );
                                    ui.painter().text(
                                        Pos2::new(dr.center().x, dr.center().y + 20.0),
                                        egui::Align2::CENTER_CENTER,
                                        "Ajouter un jeu",
                                        FontId::proportional(13.0),
                                        TEXT_MAIN,
                                    );
                                    ui.painter().text(
                                        Pos2::new(dr.center().x, dr.center().y + 38.0),
                                        egui::Align2::CENTER_CENTER,
                                        &ext_label,
                                        FontId::proportional(10.5),
                                        TEXT_MUTED,
                                    );
                                    if resp.clicked() {
                                        trigger_import = true;
                                    }
                                }
                            }
                        });
                        ui.add_space(cell_gap);
                    }
                });
            self.pad_lib_scroll_offset = scroll_out.state.offset.y;
        });

        // ---------------------------------------------------------------------
        // COLONNE DROITE (~27%) : GRANDE ILLUSTRATION CONSOLE + STATS + 3 BOUTONS
        // ---------------------------------------------------------------------
        ui.painter().rect(
            right_rect,
            Rounding::same(24.0),
            Color32::from_rgba_unmultiplied(19, 24, 40, 232),
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(glow_c1.r(), glow_c1.g(), glow_c1.b(), 85)),
        );

        let right_inner = right_rect.shrink(22.0);
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(right_inner), |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(6.0);

                // 1. Grande illustration console centree avec glow doux + animation pop d'entree + fleches ‹ / ›
                let art_h = (right_inner.height() * 0.42).clamp(165.0, 265.0);
                let (art_row_rect, _) = ui.allocate_exact_size(Vec2::new(right_inner.width(), art_h), egui::Sense::hover());
                let art_scale = lerp_f32(0.86, 1.0, lib_ease);
                let art_float = (t * 2.0).sin() * 3.5;
                let art_box = Rect::from_center_size(
                    art_row_rect.center() + Vec2::new(0.0, art_float + enter_offset_y * 0.4),
                    Vec2::new((right_inner.width() - 56.0).max(120.0) * art_scale, (art_h - 10.0) * art_scale),
                );
                paint_console_glow(ui.painter(), art_box.center(), art_box.width().max(art_box.height()) * 0.56, glow_c1, glow_c2, 0.65 * lib_ease, t);
                if let Some(tex) = self.console_texture(cat) {
                    draw_texture_fit(ui.painter(), tex, art_box, Color32::WHITE);
                } else {
                    draw_console_vector(ui.painter(), art_box, cat.id(), glow_c1, glow_c2, true);
                }

                // Fleches ‹ / › discretes pour changer de console directement depuis la sidebar
                let l_btn = Rect::from_center_size(Pos2::new(art_row_rect.left() + 14.0, art_row_rect.center().y), Vec2::splat(30.0));
                let r_btn = Rect::from_center_size(Pos2::new(art_row_rect.right() - 14.0, art_row_rect.center().y), Vec2::splat(30.0));
                let lresp = ui.interact(l_btn, ui.make_persistent_id("lib_prev_console"), egui::Sense::click());
                let rresp = ui.interact(r_btn, ui.make_persistent_id("lib_next_console"), egui::Sense::click());
                ui.painter().circle_filled(l_btn.center(), 14.0, Color32::from_rgba_unmultiplied(28, 34, 56, if lresp.hovered() { 230 } else { 150 }));
                ui.painter().text(l_btn.center(), egui::Align2::CENTER_CENTER, "‹", FontId::proportional(18.0), Color32::WHITE);
                ui.painter().circle_filled(r_btn.center(), 14.0, Color32::from_rgba_unmultiplied(28, 34, 56, if rresp.hovered() { 230 } else { 150 }));
                ui.painter().text(r_btn.center(), egui::Align2::CENTER_CENTER, "›", FontId::proportional(18.0), Color32::WHITE);
                if lresp.clicked() { switch_delta = -1; }
                if rresp.clicked() { switch_delta = 1; }

                ui.add_space(16.0);

                // 2. Titre console & stats exactement comme le schema :
                //    GAME BOY | X JEUX
                //    X/Y SUCCES
                let games_lbl = if cat_roms.len() <= 1 { "JEU" } else { "JEUX" };
                ui.label(
                    RichText::new(format!("{} | {} {}", cat.name().to_uppercase(), cat_roms.len(), games_lbl))
                        .size(16.5)
                        .strong()
                        .color(Color32::WHITE),
                );
                ui.add_space(4.0);
                let ach_line = if ach_tot > 0 {
                    format!("{}/{} SUCCÈS", ach_done, ach_tot)
                } else {
                    format!("{} · PRÊT", self.engine_badge(cat))
                };
                ui.label(
                    RichText::new(ach_line)
                        .size(13.5)
                        .strong()
                        .color(if ach_tot > 0 { ACCENT_GOLD } else { glow_c1 }),
                );

                ui.add_space(26.0);

                // 3. Les 3 boutons empiles pleine largeur (exactement comme l'illustration)
                let btn_w = (right_inner.width() - 16.0).max(180.0);
                let pad_sb = if self.gamepad_connected && !self.drawer_open && !self.settings_open {
                    self.pad_lib_sidebar
                } else {
                    None
                };
                let mut hov_sb_id: Option<egui::Id> = None;
                let mut mk_side_btn = |ui: &mut egui::Ui, idx: usize, label: &str, accent_border: bool| -> bool {
                    let focused = pad_sb == Some(idx);
                    let resp = ui.add(
                        egui::Button::new(RichText::new(label).size(15.0).strong().color(Color32::WHITE))
                            .fill(if focused {
                                Color32::from_rgba_unmultiplied(44, 54, 88, 248)
                            } else {
                                Color32::from_rgba_unmultiplied(28, 34, 54, 238)
                            })
                            .stroke(Stroke::new(
                                if focused { 2.4_f32 } else { 1.1_f32 },
                                if focused {
                                    glow_c1
                                } else if accent_border {
                                    Color32::from_rgba_unmultiplied(glow_c1.r(), glow_c1.g(), glow_c1.b(), 140)
                                } else {
                                    Color32::from_rgba_unmultiplied(255, 255, 255, 34)
                                },
                            ))
                            .rounding(Rounding::same(14.0))
                            .min_size(Vec2::new(btn_w, 46.0)),
                    );
                    if resp.hovered() {
                        hov_sb_id = Some(resp.id);
                    }
                    resp.clicked()
                };

                if mk_side_btn(ui, 0, "Touches", false) {
                    open_controls = true;
                }
                ui.add_space(12.0);
                if mk_side_btn(ui, 1, "Paramètres de la console", false) {
                    open_console_settings = true;
                }
                ui.add_space(12.0);
                if mk_side_btn(ui, 2, "Charger un dossier", true) {
                    trigger_load_folder = true;
                }
                if let Some(hid) = hov_sb_id {
                    self.frame_hover_id = Some(hid);
                }

                if self.gamepad_connected {
                    ui.add_space(14.0);
                    ui.label(
                        RichText::new("Croix : naviguer · A : lancer\nB : accueil · L1/R1 : console · Y : menu")
                            .size(10.5)
                            .color(TEXT_MUTED),
                    );
                }
            });
        });

        // Actions differees hors emprunts
        if switch_delta != 0 {
            self.step_console(switch_delta);
        } else if open_controls {
            self.bgm.play_press();
            self.open_settings(Some(cat), SettingsSection::Controls);
        } else if open_console_settings {
            self.bgm.play_press();
            self.open_settings(Some(cat), SettingsSection::Engine);
        } else if trigger_load_folder {
            self.bgm.play_press();
            self.pick_rom_folder_dialog(Some(cat));
        } else if let Some(rom) = rescrape_single {
            self.covers.start_download(vec![(cat.id().to_string(), rom)], true);
            self.toast("Téléchargement de la jaquette...", accent2());
        } else if let Some(rom) = pick_cover_single {
            self.pick_custom_cover_for(cat.id(), &rom);
        } else if trigger_import {
            self.import_rom_dialog(false);
        } else if let Some(rom) = to_launch {
            self.start_game_intro(&rom);
        }
    }

    fn maybe_trigger_acnl_easter_egg(&mut self, cat: ConsoleCategory, rom_path: &Path) {
        if cat != ConsoleCategory::Nintendo3ds || self.settings.easter_egg_mask_seen {
            return;
        }
        let Some(id) = n3ds::title_id(rom_path) else {
            return;
        };
        if !n3ds::is_acnl_title_id(id) {
            return;
        }
        self.settings.easter_egg_mask_seen = true;
        self.settings.save();
        self.achievements.popups.push(crate::achievements::AchievementPopup {
            title: "The real mask ???".into(),
            badge: String::new(),
            description: "Un secret familier sommeille derrière ce village...".into(),
            points: 0,
            is_banner: false,
            created_at: Instant::now(),
            duration_secs: 6.5,
        });
        self.audio.play_unlock_chime();
    }

    fn render_game_tile(
        &self,
        ui: &mut egui::Ui,
        rom: &Path,
        tile_size: Vec2,
        cover_tex: Option<egui::TextureId>,
        pad_focused: bool,
        hover_anim: f32,
        sheen_prog: f32,
        time_s: f32,
        enter_offset_y: f32,
    ) -> (bool, bool, bool, bool) {
        // Tuile adaptee aux proportions de la jaquette avec animation fluide
        let width = tile_size.x;
        let (rect, resp) = ui.allocate_exact_size(tile_size, egui::Sense::click());
        let hov = resp.hovered();
        let a = hover_anim.clamp(0.0, 1.0);
        let ease = 1.0 - (1.0 - a).powi(3);
        let scale_expand = width * 0.032 * ease;
        let lift_y = -6.5 * ease + enter_offset_y;
        let dr = rect.expand(scale_expand).translate(Vec2::new(0.0, lift_y));
        let painter = ui.painter();
        let (glow_c1, _) = self.selected_console.glow_colors();

        // 1) Halo lumineux respirant autour de la tuile survolee / focalisee manette
        if ease > 0.015 {
            let pulse = 0.86 + 0.14 * (time_s * 4.2).sin();
            for step in 0..4 {
                let sf = (step as f32 + 1.0) / 4.0;
                let exp = lerp_f32(2.0, 11.0, sf) * ease;
                let falloff = (1.0 - sf * 0.72).max(0.0);
                let alpha = (falloff * 36.0 * ease * pulse).round().clamp(1.0, 48.0) as u8;
                painter.rect_filled(
                    dr.expand(exp),
                    Rounding::same(16.0 + exp * 0.65),
                    Color32::from_rgba_unmultiplied(glow_c1.r(), glow_c1.g(), glow_c1.b(), alpha),
                );
            }
        }

        // 2) Carte + bordure lumineuse progressive
        let border_col = lerp_color(
            Color32::from_rgba_unmultiplied(255, 255, 255, 28),
            if pad_focused { lerp_color(glow_c1, Color32::WHITE, 0.25) } else { glow_c1 },
            ease,
        );
        painter.rect(
            dr,
            Rounding::same(16.0),
            lerp_color(BG_CARD, BG_CARD2, ease),
            Stroke::new(lerp_f32(1.0, if pad_focused { 2.6 } else { 2.1 }, ease), border_col),
        );

        let footer_h = 30.0_f32;
        let cover_rect = Rect::from_min_max(
            Pos2::new(dr.left() + 6.0, dr.top() + 6.0),
            Pos2::new(dr.right() - 6.0, (dr.bottom() - footer_h - 4.0).max(dr.top() + 30.0)),
        );
        let title = crate::discs::title(rom);
        let folder = rom.extension().is_none_or(|e| e.len() > 4) || rom.is_dir();
        let ext = if folder { "DOSSIER".to_string() } else { rom.extension().unwrap_or_default().to_string_lossy().to_uppercase() };

        if let Some(tex_id) = cover_tex {
            painter.rect_filled(cover_rect, Rounding::same(10.0), Color32::from_rgb(10, 12, 20));
            if let Some(handle) = self.cover_textures.get(rom) {
                draw_texture_fit(painter, handle, cover_rect, Color32::WHITE);
            } else {
                painter.image(tex_id, cover_rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
            }
        } else {
            draw_game_cover(painter, cover_rect, &title, &ext);
        }

        // 3) Petite pilule "▶ JOUER" en fondu en haut-droite quand la tuile est selectionnee
        if ease > 0.15 {
            let badge_a = ((ease - 0.15) / 0.85 * 235.0).round().clamp(0.0, 235.0) as u8;
            let bw = 64.0_f32;
            let bh = 21.0_f32;
            let slide_y = (1.0 - ease) * -6.0;
            let badge_rect = Rect::from_min_size(
                Pos2::new(cover_rect.right() - bw - 5.0, cover_rect.top() + 5.0 + slide_y),
                Vec2::new(bw, bh),
            );
            painter.rect_filled(
                badge_rect,
                Rounding::same(10.5),
                Color32::from_rgba_unmultiplied(glow_c1.r(), glow_c1.g(), glow_c1.b(), badge_a),
            );
            painter.text(
                badge_rect.center(),
                egui::Align2::CENTER_CENTER,
                "▶ JOUER",
                FontId::proportional(9.5),
                Color32::from_rgba_unmultiplied(ON_ACCENT.r(), ON_ACCENT.g(), ON_ACCENT.b(), badge_a),
            );
        }

        // Bandeau bas integre : NOM DU JEU | FORMAT
        let footer_rect = Rect::from_min_max(
            Pos2::new(dr.left() + 2.0, dr.bottom() - footer_h),
            Pos2::new(dr.right() - 2.0, dr.bottom() - 2.0),
        );
        painter.rect_filled(
            footer_rect,
            Rounding { nw: 0.0, ne: 0.0, sw: 14.0, se: 14.0 },
            lerp_color(
                Color32::from_rgba_unmultiplied(12, 15, 26, 232),
                Color32::from_rgba_unmultiplied(20, 26, 44, 246),
                ease,
            ),
        );

        let max_chars = ((width / 9.5) as usize).clamp(10, 22);
        let clean_title = title.to_uppercase();
        let short_title = if clean_title.chars().count() > max_chars {
            let cut: String = clean_title.chars().take(max_chars.saturating_sub(2)).collect();
            format!("{}..", cut)
        } else {
            clean_title
        };
        let state = match self.locked_3ds.get(rom) {
            Some(n3ds::Kind::Encrypted) => "CHIFFRÉ",
            Some(_) => "À INSTALLER",
            None if ext == "PKG" && self.selected_console == ConsoleCategory::Ps3 => "À INSTALLER",
            None => &ext,
        };
        let label = format!("{} | {}", short_title, state);
        painter.text(
            footer_rect.center(),
            egui::Align2::CENTER_CENTER,
            label,
            FontId::proportional(11.5),
            Color32::WHITE,
        );

        // 4) Reflet diagonal brillant (shine) PAR-DESSUS toute la tuile + ses 4 coins et bords arrondis
        if sheen_prog > 0.0 && sheen_prog < 1.0 {
            paint_rounded_shine(painter, dr, 16.0, sheen_prog, 0.26, 92.0, glow_c1);
        }

        let mut req_scrape = false;
        let mut req_pick = false;
        resp.context_menu(|ui| {
            if ui.button("Télécharger la jaquette").clicked() {
                req_scrape = true;
                ui.close_menu();
            }
            if ui.button("Choisir une image locale...").clicked() {
                req_pick = true;
                ui.close_menu();
            }
        });

        (resp.clicked(), hov, req_scrape, req_pick)
    }

    // =========================================================================
    // VUE RETROACHIEVEMENTS.ORG
    // =========================================================================

    fn render_achievements(&mut self, ui: &mut egui::Ui) {
        self.render_pc_topbar(ui);
        ui.add_space(10.0);
        let max_w = ui.available_width().min(980.0);
        let cloud = self.achievements.cloud_snapshot();
        let cnt = cloud.entries.iter().filter(|e| e.earned).count();
        let total = cloud.entries.len();
        let pts: u32 = cloud.entries.iter().filter(|e| e.earned).map(|e| e.points).sum();
        let max_pts: u32 = cloud.entries.iter().map(|e| e.points).sum();

        ui.vertical_centered(|ui| {
            ui.set_max_width(max_w);
            ui.with_layout(egui::Layout::top_down(egui::Align::LEFT), |ui| {
                egui::Frame::none()
                    .fill(Color32::from_rgba_unmultiplied(22, 24, 36, 236))
                    .stroke(Stroke::new(1.5_f32, ACCENT_GOLD))
                    .rounding(Rounding::same(18.0))
                    .inner_margin(16.0)
                    .show(ui, |ui| {
                        let header = if cloud.game_title.is_empty() {
                            "RetroAchievements.org".to_string()
                        } else {
                            format!("RetroAchievements · {}", cloud.game_title)
                        };
                        ui.label(RichText::new(header).size(24.0).strong().color(ACCENT_GOLD));
                        if total > 0 {
                            ui.label(RichText::new(format!("{} / {} PTS · {} / {} succès débloqués", pts, max_pts, cnt, total)).size(14.0).strong());
                            ui.add_space(6.0);
                            ui.add(egui::ProgressBar::new(cnt as f32 / total as f32).fill(ACCENT_GOLD).show_percentage());
                        } else {
                            ui.label(RichText::new(&cloud.status).size(13.5).color(TEXT_MUTED));
                        }
                    });

                ui.add_space(14.0);
                ui.columns(2, |cols| {
                    self.achievement_filter(&mut cols[0]);
                    cols[0].add_space(6.0);
                    egui::ScrollArea::vertical().show(&mut cols[0], |ui| {
                        let filtered = self.filtered_achievements(&cloud.entries);
                        if filtered.is_empty() {
                            egui::Frame::none()
                                .fill(BG_CARD)
                                .stroke(Stroke::new(1.0_f32, LINE_SUBTLE))
                                .rounding(Rounding::same(12.0))
                                .inner_margin(16.0)
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(if total == 0 {
                                            "Aucun succès pour l'instant. Connecte ton compte à droite, puis lance un jeu."
                                        } else {
                                            "Aucun succès dans ce filtre."
                                        })
                                        .color(TEXT_MUTED),
                                    );
                                });
                        } else {
                            for ent in &filtered {
                                self.achievement_row(ui, ent);
                            }
                        }
                    });

                    egui::Frame::none()
                        .fill(Color32::from_rgba_unmultiplied(21, 25, 38, 236))
                        .stroke(Stroke::new(1.0_f32, LINE_SUBTLE))
                        .rounding(Rounding::same(16.0))
                        .inner_margin(16.0)
                        .show(&mut cols[1], |ui| {
                            self.render_settings_ra_inline(ui);
                            ui.add_space(12.0);
                            ui.label(RichText::new(format!("MD5 : {}", if self.achievements.current_rom_md5.is_empty() { "(lance un jeu)" } else { &self.achievements.current_rom_md5 })).monospace().size(11.5).color(accent2()));
                            ui.label(RichText::new(format!("Statut : {}", cloud.status)).size(12.5).color(TEXT_MUTED));
                        });
                });
            });
        });
    }

    // =========================================================================
    // OVERLAYS : POPUPS RETROACHIEVEMENTS ANIMES & TOASTS
    // =========================================================================

    fn render_overlays(&mut self, ctx: &egui::Context) {
        if self.achievements.drain_async_popups() {
            self.audio.play_unlock_chime();
        }
        self.achievements.prune_popups();
        let now = Instant::now();
        self.toasts.retain(|t| t.until > now);

        let mut y = 64.0;
        let popups: Vec<_> = self.achievements.popups.iter().take(2).cloned().collect();
        for (idx, p) in popups.iter().enumerate() {
            let badge = self.badges.get(ctx, &p.badge, true);
            let elapsed = p.created_at.elapsed().as_secs_f32();
            let dur = p.duration_secs.max(1.0);
            let slide = if elapsed < 0.35 {
                let t = 1.0 - (elapsed / 0.35);
                t * t * t
            } else if elapsed > dur - 0.40 {
                let t = ((elapsed - (dur - 0.40)) / 0.40).clamp(0.0, 1.0);
                t * t * t
            } else {
                0.0
            };
            let remaining = (1.0 - elapsed / dur).clamp(0.0, 1.0);
            let accent_col = if p.is_banner { accent2() } else { ACCENT_GOLD };
            let header_txt = if p.is_banner { "RETROACHIEVEMENTS ACTIF" } else { "SUCCÈS DÉBLOQUÉ !" };

            egui::Area::new(egui::Id::new(format!("ach_pop_{}_{}", idx, p.title)))
                .order(egui::Order::Tooltip)
                .anchor(egui::Align2::RIGHT_TOP, Vec2::new(-18.0 + slide * 400.0, y))
                .show(ctx, |ui| {
                    egui::Frame::none()
                        .fill(Color32::from_rgb(16, 20, 32))
                        .stroke(Stroke::new(2.0_f32, accent_col))
                        .rounding(Rounding::same(14.0))
                        .inner_margin(12.0)
                        .show(ui, |ui| {
                            ui.set_min_width(345.0);
                            ui.set_max_width(360.0);
                            ui.horizontal(|ui| {
                                let (medal_rect, _) = ui.allocate_exact_size(Vec2::splat(48.0), egui::Sense::hover());
                                paint_badge(ui.painter(), medal_rect, badge, accent_col);
                                ui.add_space(6.0);
                                ui.vertical(|ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(header_txt).size(10.5).strong().color(accent_col));
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            if p.points > 0 {
                                                egui::Frame::none()
                                                    .fill(accent_col)
                                                    .rounding(Rounding::same(6.0))
                                                    .inner_margin(Vec2::new(6.0, 2.0))
                                                    .show(ui, |ui| {
                                                        ui.label(RichText::new(format!("+{} PTS", p.points)).size(10.5).strong().color(ON_ACCENT));
                                                    });
                                            }
                                        });
                                    });
                                    ui.label(RichText::new(&p.title).size(14.5).strong().color(TEXT_MAIN));
                                    ui.label(RichText::new(&p.description).size(11.5).color(TEXT_MUTED));
                                });
                            });
                            ui.add_space(6.0);
                            let (bar_rect, _) = ui.allocate_exact_size(Vec2::new(330.0, 4.0), egui::Sense::hover());
                            ui.painter().rect_filled(bar_rect, Rounding::same(2.0), BG_CARD2);
                            ui.painter().rect_filled(
                                Rect::from_min_size(bar_rect.min, Vec2::new(bar_rect.width() * remaining, bar_rect.height())),
                                Rounding::same(2.0),
                                accent_col,
                            );
                        });
                });
            y += 104.0;
        }
        if !self.achievements.popups.is_empty() {
            ctx.request_repaint();
        }

        let mut lift = 18.0;
        for (i, t) in self.toasts.iter().rev().enumerate() {
            let shown = egui::Area::new(egui::Id::new(("toast", i)))
                .order(egui::Order::Tooltip)
                .anchor(egui::Align2::RIGHT_BOTTOM, Vec2::new(-18.0, -lift))
                .show(ctx, |ui| {
                    egui::Frame::none()
                        .fill(BG_CARD)
                        .stroke(Stroke::new(1.5_f32, t.color))
                        .rounding(Rounding::same(20.0))
                        .inner_margin(Vec2::new(14.0, 10.0))
                        .show(ui, |ui| {
                            ui.set_max_width(520.0);
                            let one_line = t.msg.chars().count() < 60;
                            let label = egui::Label::new(RichText::new(&t.msg).size(13.0).strong().color(TEXT_MAIN));
                            ui.add(if one_line { label.extend() } else { label });
                        });
                });
            lift += shown.response.rect.height() + 8.0;
        }
    }

    /// Petite intro cinematique de lancement de jeu (~1.15s : halo console + jaquette + logo + fondu fluide).
    fn render_game_launch_intro(&mut self, ctx: &egui::Context) {
        let Some((rom_path, cat, title, elapsed, already_launched)) = self.game_launch_intro.as_ref().map(|g| {
            (g.rom_path.clone(), g.console, g.title.clone(), g.started_at.elapsed().as_secs_f32(), g.launched)
        }) else {
            return;
        };

        let launch_at = 1.45_f32;
        let total_dur = 2.00_f32;

        if elapsed >= launch_at && !already_launched {
            if let Some(ref mut g) = self.game_launch_intro {
                g.launched = true;
            }
            self.launch_rom(&rom_path);
        }
        if elapsed >= total_dur {
            self.game_launch_intro = None;
            return;
        }

        ctx.request_repaint();

        // Courbes d'entree et de sortie tres douces
        let fade_in = (elapsed / 0.34).clamp(0.0, 1.0);
        let fade_out = if elapsed > launch_at {
            1.0 - ((elapsed - launch_at) / (total_dur - launch_at)).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let master_a = (fade_in * fade_in * (3.0 - 2.0 * fade_in)) * (fade_out * fade_out * (3.0 - 2.0 * fade_out));
        let zoom_p = ((elapsed - 0.08) / 0.62).clamp(0.0, 1.0);
        let zoom_ease = 1.0 - (1.0 - zoom_p).powi(3);
        let (c1, c2) = cat.glow_colors();

        // Precharger la texture de jaquette si disponible
        let cover_tex_id = self.ensure_cover_texture(ctx, cat.id(), &rom_path);
        let screen = ctx.screen_rect();

        egui::Area::new(egui::Id::new("game_launch_intro_overlay"))
            .order(egui::Order::Tooltip)
            .fixed_pos(screen.min)
            .constrain(false)
            .show(ctx, |ui| {
                let (_, _) = ui.allocate_exact_size(screen.size(), egui::Sense::hover());
                let p = ui.painter();
                let center = screen.center();

                // 1) Fond sombre cinematique veloute
                p.rect_filled(
                    screen,
                    Rounding::ZERO,
                    Color32::from_rgba_unmultiplied(7, 9, 16, (242.0 * master_a) as u8),
                );

                // 2) Halo GPU radial doux aux couleurs de la console
                paint_console_glow(
                    p,
                    Pos2::new(center.x, center.y - 26.0),
                    screen.width().min(screen.height()) * 0.42 * lerp_f32(0.75, 1.05, zoom_ease),
                    c1,
                    c2,
                    0.85 * master_a,
                    elapsed * 1.4,
                );

                // 3) Onde lumineuse radiale a l'apparition
                let ring_p = (elapsed / 0.55).clamp(0.0, 1.0);
                if ring_p < 1.0 {
                    let ring_r = lerp_f32(90.0, 235.0, 1.0 - (1.0 - ring_p).powi(2));
                    let ring_a = ((1.0 - ring_p).powi(2) * 130.0 * master_a) as u8;
                    p.circle_stroke(
                        Pos2::new(center.x, center.y - 34.0),
                        ring_r,
                        Stroke::new(2.0 * (1.0 - ring_p), Color32::from_rgba_unmultiplied(c1.r(), c1.g(), c1.b(), ring_a)),
                    );
                }

                // 4) Carte jaquette centree avec zoom-in soyeux + reflet brillant
                let card_sz = lerp_f32(168.0, 212.0, zoom_ease);
                let card_rect = Rect::from_center_size(Pos2::new(center.x, center.y - 44.0), Vec2::splat(card_sz));
                let card_a = (255.0 * master_a) as u8;

                // Ombre / aura douce derriere la jaquette
                for s in 0..4 {
                    let sf = (s as f32 + 1.0) / 4.0;
                    let exp = lerp_f32(4.0, 20.0, sf);
                    let a = ((1.0 - sf * 0.72) * 34.0 * master_a) as u8;
                    p.rect_filled(
                        card_rect.expand(exp),
                        Rounding::same(22.0 + exp * 0.5),
                        Color32::from_rgba_unmultiplied(c1.r(), c1.g(), c1.b(), a),
                    );
                }

                p.rect(
                    card_rect,
                    Rounding::same(20.0),
                    Color32::from_rgba_unmultiplied(16, 20, 34, card_a),
                    Stroke::new(2.0_f32, Color32::from_rgba_unmultiplied(c1.r(), c1.g(), c1.b(), (215.0 * master_a) as u8)),
                );

                let inner_cover = card_rect.shrink(7.0);
                let tint = Color32::from_rgba_unmultiplied(255, 255, 255, card_a);
                if let Some(tex_id) = cover_tex_id {
                    p.rect_filled(inner_cover, Rounding::same(13.0), Color32::from_rgba_unmultiplied(10, 12, 20, card_a));
                    if let Some(handle) = self.cover_textures.get(&rom_path) {
                        draw_texture_fit(p, handle, inner_cover, tint);
                    } else {
                        p.image(tex_id, inner_cover, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), tint);
                    }
                } else if let Some(ctex) = self.console_texture(cat) {
                    draw_texture_fit(p, ctex, inner_cover.shrink(12.0), tint);
                } else {
                    draw_console_vector(p, inner_cover.shrink(12.0), cat.id(), c1, c2, true);
                }

                // Reflet diagonal brillant sur la carte jaquette arrondie entre 0.28s et 1.18s
                let sheen_p = ((elapsed - 0.28) / 0.90).clamp(0.0, 1.0);
                if sheen_p > 0.0 && sheen_p < 1.0 {
                    paint_rounded_shine(p, card_rect, 20.0, sheen_p, 0.28, 96.0 * master_a, c1);
                }

                // 5) Titre du jeu + badge console + logo REVOLATION
                let text_y = card_rect.bottom() + 26.0 + (1.0 - zoom_ease) * 14.0;
                p.text(
                    Pos2::new(center.x, text_y),
                    egui::Align2::CENTER_TOP,
                    title.to_uppercase(),
                    FontId::proportional(22.0),
                    Color32::from_rgba_unmultiplied(255, 255, 255, card_a),
                );

                let sub_lbl = format!("{}  ·  {}", cat.name().to_uppercase(), self.engine_badge(cat));
                p.text(
                    Pos2::new(center.x, text_y + 34.0),
                    egui::Align2::CENTER_TOP,
                    sub_lbl,
                    FontId::proportional(12.5),
                    Color32::from_rgba_unmultiplied(c1.r(), c1.g(), c1.b(), card_a),
                );

                // 6) Barre de lancement fine et lumineuse
                let bar_w = 240.0_f32;
                let bar_h = 4.5_f32;
                let bar_rect = Rect::from_center_size(Pos2::new(center.x, text_y + 66.0), Vec2::new(bar_w, bar_h));
                let prog = (elapsed / launch_at).clamp(0.0, 1.0);
                let prog_ease = 1.0 - (1.0 - prog).powi(2);
                p.rect_filled(
                    bar_rect,
                    Rounding::same(2.5),
                    Color32::from_rgba_unmultiplied(255, 255, 255, (28.0 * master_a) as u8),
                );
                p.rect_filled(
                    Rect::from_min_size(bar_rect.min, Vec2::new(bar_w * prog_ease, bar_h)),
                    Rounding::same(2.5),
                    Color32::from_rgba_unmultiplied(c1.r(), c1.g(), c1.b(), card_a),
                );

                if cat == ConsoleCategory::PsVita && !console_params_dir("psvita").join("vita3k/os0").exists() {
                    p.text(
                        Pos2::new(center.x, text_y + 88.0),
                        egui::Align2::CENTER_TOP,
                        "Installation du système PS Vita : environ une minute, une seule fois",
                        FontId::proportional(13.0),
                        Color32::from_rgba_unmultiplied(255, 255, 255, card_a),
                    );
                }

                // Petit logo REVOLATION discret en bas de l'intro
                if let Some(logo) = self.tex_logo.as_ref() {
                    let lr = Rect::from_center_size(Pos2::new(center.x, screen.bottom() - 42.0), Vec2::splat(28.0));
                    draw_texture_fit(p, logo, lr, Color32::from_rgba_unmultiplied(255, 255, 255, (185.0 * master_a) as u8));
                }
            });
    }

    /// Animation d'ouverture de REVOLATION (~1.85s : double halo + ondes + logo sheen + fondu fluide).
    fn render_startup_intro(&mut self, ctx: &egui::Context) {
        let Some(started) = self.startup_intro else {
            return;
        };
        let elapsed = started.elapsed().as_secs_f32();
        let total_dur = 3.00_f32;
        let skip = elapsed > 0.35
            && ctx.input(|i| {
                i.pointer.any_pressed()
                    || i.key_pressed(Key::Enter)
                    || i.key_pressed(Key::Space)
                    || i.key_pressed(Key::Escape)
            });
        if elapsed >= total_dur || skip {
            self.startup_intro = None;
            return;
        }
        ctx.request_repaint();

        let screen = ctx.screen_rect();
        let center = screen.center();
        let fade_out = if elapsed > 2.30 {
            1.0 - ((elapsed - 2.30) / (total_dur - 2.30)).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let master_a = fade_out * fade_out * (3.0 - 2.0 * fade_out);
        let logo_p = (elapsed / 0.92).clamp(0.0, 1.0);
        // Legere courbe elastique (overshoot doux)
        let inv = 1.0 - logo_p;
        let logo_ease = 1.0 - inv * inv * inv + (logo_p * std::f32::consts::PI).sin() * 0.045 * inv;
        let text_p = ((elapsed - 0.55) / 0.68).clamp(0.0, 1.0);
        let text_ease = 1.0 - (1.0 - text_p).powi(3);

        egui::Area::new(egui::Id::new("revolation_startup_intro"))
            .order(egui::Order::Tooltip)
            .fixed_pos(screen.min)
            .constrain(false)
            .show(ctx, |ui| {
                let (_, _) = ui.allocate_exact_size(screen.size(), egui::Sense::hover());
                let p = ui.painter();

                // 1) Fond sombre profond en fondu
                p.rect_filled(
                    screen,
                    Rounding::ZERO,
                    Color32::from_rgba_unmultiplied(7, 9, 16, (250.0 * master_a) as u8),
                );

                // 2) Double halo GPU radial cyan + violet qui s'ouvre
                let glow_r = screen.width().min(screen.height()) * 0.48 * lerp_f32(0.45, 1.05, logo_ease);
                paint_console_glow(
                    p,
                    Pos2::new(center.x, center.y - 36.0),
                    glow_r,
                    accent2(),
                    accent(),
                    0.95 * master_a,
                    elapsed * 1.3,
                );

                // 3) Double onde lumineuse concentrique
                for (delay, col) in [(0.14_f32, accent2()), (0.48_f32, accent())] {
                    let rp = ((elapsed - delay) / 1.45).clamp(0.0, 1.0);
                    if rp > 0.0 && rp < 1.0 {
                        let r = lerp_f32(55.0, 315.0, 1.0 - (1.0 - rp).powi(2));
                        let a = ((1.0 - rp).powi(2) * 125.0 * master_a) as u8;
                        p.circle_stroke(
                            Pos2::new(center.x, center.y - 42.0),
                            r,
                            Stroke::new(2.2 * (1.0 - rp), Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), a)),
                        );
                    }
                }

                // 4) Logo REVOLATION au centre avec zoom elastique + reflet brillant arrondi
                let logo_sz = 132.0 * lerp_f32(0.62, 1.0, logo_ease);
                let logo_rect = Rect::from_center_size(Pos2::new(center.x, center.y - 44.0), Vec2::splat(logo_sz));
                let logo_a = ((logo_p * 1.8).clamp(0.0, 1.0) * master_a * 255.0) as u8;
                if let Some(logo) = self.tex_logo.as_ref() {
                    draw_texture_fit(p, logo, logo_rect, Color32::from_rgba_unmultiplied(255, 255, 255, logo_a));
                } else {
                    draw_brand_mark(p, logo_rect);
                }

                // Reflet brillant diagonal epousant exactement les coins arrondis du logo
                let sheen_p = ((elapsed - 0.62) / 0.95).clamp(0.0, 1.0);
                if sheen_p > 0.0 && sheen_p < 1.0 {
                    paint_rounded_shine(p, logo_rect, logo_sz * 0.24, sheen_p, 0.28, 105.0 * master_a, accent2());
                }

                // 5) Titre REVOLATION + ligne lumineuse symetrique + sous-titre
                let ta = (text_ease * master_a * 255.0) as u8;
                let slide_y = (1.0 - text_ease) * 16.0;
                let title_y = center.y + 42.0 + slide_y;
                p.text(
                    Pos2::new(center.x, title_y),
                    egui::Align2::CENTER_TOP,
                    "REVOLATION",
                    FontId::proportional(34.0),
                    Color32::from_rgba_unmultiplied(255, 255, 255, ta),
                );

                // Barre lumineuse qui se deploie depuis le centre
                let line_w = 270.0 * text_ease;
                let line_y = title_y + 48.0;
                p.rect_filled(
                    Rect::from_center_size(Pos2::new(center.x, line_y), Vec2::new(line_w, 2.5)),
                    Rounding::same(2.0),
                    Color32::from_rgba_unmultiplied(accent2().r(), accent2().g(), accent2().b(), (190.0 * text_ease * master_a) as u8),
                );

                p.text(
                    Pos2::new(center.x, line_y + 14.0),
                    egui::Align2::CENTER_TOP,
                    "28 CONSOLES  ·  NINTENDO · SEGA · SONY · MICROSOFT",
                    FontId::proportional(11.5),
                    Color32::from_rgba_unmultiplied(185, 200, 232, (text_ease * master_a * 220.0) as u8),
                );
            });
    }

    /// Animation de fermeture fluide de REVOLATION (~0.80s : contraction douce + fondu noir + fondu audio).
    fn render_closing_outro(&mut self, ctx: &egui::Context) {
        let Some(started) = self.closing_outro else {
            return;
        };
        let elapsed = started.elapsed().as_secs_f32();
        let total_dur = 1.35_f32;
        if elapsed >= total_dur {
            self.allow_close = true;
            #[cfg(target_os = "android")]
            crate::platform::quit();
            #[cfg(not(target_os = "android"))]
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            #[allow(unreachable_code)]
            return;
        }
        ctx.request_repaint();

        let p_norm = (elapsed / total_dur).clamp(0.0, 1.0);
        let bg_a = (p_norm / 0.45).clamp(0.0, 1.0);
        let bg_ease = bg_a * bg_a * (3.0 - 2.0 * bg_a);
        // Apparition puis legere contraction vers le noir complet
        let logo_vis = if p_norm < 0.55 {
            (p_norm / 0.25).clamp(0.0, 1.0)
        } else {
            1.0 - ((p_norm - 0.55) / 0.45).clamp(0.0, 1.0)
        };
        let logo_scale = lerp_f32(1.06, 0.72, p_norm * p_norm);
        let screen = ctx.screen_rect();
        let center = screen.center();

        egui::Area::new(egui::Id::new("revolation_closing_outro"))
            .order(egui::Order::Tooltip)
            .fixed_pos(screen.min)
            .constrain(false)
            .show(ctx, |ui| {
                let (_, _) = ui.allocate_exact_size(screen.size(), egui::Sense::hover());
                let p = ui.painter();

                // Voile sombre vers le noir profond
                p.rect_filled(
                    screen,
                    Rounding::ZERO,
                    Color32::from_rgba_unmultiplied(6, 8, 14, (255.0 * bg_ease) as u8),
                );

                // Halo qui se contracte doucement
                let halo_r = screen.width().min(screen.height()) * 0.36 * (1.0 - p_norm * 0.65);
                paint_console_glow(
                    p,
                    Pos2::new(center.x, center.y - 24.0),
                    halo_r.max(10.0),
                    accent(),
                    accent2(),
                    0.8 * logo_vis,
                    elapsed * 2.0,
                );

                let la = (logo_vis * 255.0) as u8;
                let lsz = 96.0 * logo_scale;
                let lrect = Rect::from_center_size(Pos2::new(center.x, center.y - 28.0), Vec2::splat(lsz));
                if let Some(logo) = self.tex_logo.as_ref() {
                    draw_texture_fit(p, logo, lrect, Color32::from_rgba_unmultiplied(255, 255, 255, la));
                } else {
                    draw_brand_mark(p, lrect);
                }

                // Barre lumineuse qui se referme vers le centre
                let bar_w = 220.0 * (1.0 - p_norm).max(0.0);
                p.rect_filled(
                    Rect::from_center_size(Pos2::new(center.x, center.y + 42.0), Vec2::new(bar_w, 2.5)),
                    Rounding::same(2.0),
                    Color32::from_rgba_unmultiplied(accent2().r(), accent2().g(), accent2().b(), la),
                );

                p.text(
                    Pos2::new(center.x, center.y + 56.0),
                    egui::Align2::CENTER_TOP,
                    "À BIENTÔT...",
                    FontId::proportional(13.0),
                    Color32::from_rgba_unmultiplied(220, 232, 255, la),
                );
            });
    }
}

impl eframe::App for RevolationNativeApp {
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        #[cfg(feature = "uitest")]
        self.uitest_input(_ctx, raw);
        #[cfg(target_os = "android")]
        self.android_input(_ctx, raw);
        self.track_touches(raw);
        for key in self.synthetic_keys.drain(..) {
            for pressed in [true, false] {
                raw.events.push(egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                });
            }
        }
    }

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        // Le pilote garde sinon une à trois images d'avance : autant de retard entre la manette et l'écran.
        #[cfg(not(target_os = "android"))]
        if self.view == ScreenView::Play && !self.is_fast_forwarding(ctx) && !self.is_lossless_pacing(ctx) {
            if let Some(gl) = frame.gl() {
                unsafe { eframe::glow::HasContext::finish(gl.as_ref()) };
            }
        }
        // Grand écran : l'interface grandit avec lui au lieu de rester minuscule.
        let height = ctx.screen_rect().height() * ctx.zoom_factor();
        // Téléphone : elle rétrécit au contraire, pour que tout tienne à l'écran.
        let scale = if crate::platform::TOUCH_FIRST { (height / 640.0).clamp(0.5, 4.0) } else { (height / 820.0).clamp(1.0, 4.0) };
        let zoom = (scale * 20.0).round() / 20.0;
        if (zoom - ctx.zoom_factor()).abs() > 0.01 {
            ctx.set_zoom_factor(zoom);
        }
        // Intercepter la fermeture fenetre (croix X / Alt+F4) pour jouer l'animation + fondu audio
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_close {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.begin_closing();
        }

        self.handle_picked(ctx);
        #[cfg(target_os = "android")]
        {
            if self.text_target.is_some() {
                if let (Some(text), Some(field)) = (crate::platform::typed_text(), self.text_target) {
                    *self.text_slot(field) = text;
                    self.text_target = None;
                }
            }
            // Retour d'arrière-plan : la partie attend le joueur.
            if self.view == ScreenView::Play && !self.paused && self.last_tick_time.elapsed().as_secs() >= 2 {
                self.paused = true;
                self.audio.clear();
            }
        }

        self.frame_hover_id = None;
        self.update_touch_pad(ctx);
        self.poll_gamepads(ctx);
        self.handle_gamepad_ui_nav(ctx);
        self.poll_installer(ctx);
        self.poll_eglantine_update(ctx);
        self.poll_app_update(ctx);

        // Recuperer le Connect Token officiel apres login RetroAchievements (`r=login2`)
        if let Some((user, token)) = self.achievements.take_pending_login_token() {
            self.settings.ra_username = user.clone();
            self.settings.ra_token = token.clone();
            self.settings.save();
            self.toast(format!("RetroAchievements connecte ({}) !", user), ACCENT_OK);
            if !self.achievements.current_rom_md5.is_empty() {
                self.achievements.sync_ra_cloud_async(
                    user,
                    token,
                    self.settings.ra_api_key.clone(),
                    self.achievements.current_rom_md5.clone(),
                );
            }
        }

        // Câble link : brancher ou débrancher le jeu dès que l'état de la connexion change.
        let port = self.link_mgr.gambatte_port();
        if port != self.link_port && self.is_gb_game() {
            if let Some(core) = self.core.as_mut() {
                self.link_port = port;
                configure_gambatte_link(port);
                core.set_linked(port.is_some());
                self.speed_idx = 0;
                self.audio.clear();
                match port {
                    Some(_) => self.toast("Câble link branché !", ACCENT_OK),
                    None => self.toast("Câble link débranché.", ACCENT_GOLD),
                }
            }
        }
        if !self.cover_queue.is_empty() && !self.covers.is_busy() {
            self.covers.start_download(std::mem::take(&mut self.cover_queue), false);
        }
        if let Some(bg) = self.background.as_ref() {
            bg.set_paused(self.view == ScreenView::Play);
            if let Some(e) = bg.take_error() {
                self.toast(e, ACCENT_RED);
            }
        }
        // Demandé dès la création de la fenêtre, le plein écran prend une mauvaise taille quand Windows
        // agrandit l'affichage : on attend que la fenêtre soit réellement à l'écran.
        if self.settings.screen != ScreenMode::Window && !cfg!(target_os = "android") {
            let first = *self.fullscreen_at.get_or_insert_with(Instant::now);
            if !self.fullscreen_done && first.elapsed().as_millis() > 150 {
                self.fullscreen_done = true;
                self.set_screen(ctx, self.settings.screen);
            }
        }
        if ctx.input(|i| i.key_pressed(Key::F11)) && self.remapping.is_none() {
            let mode = if self.settings.screen == ScreenMode::Window { ScreenMode::Wide } else { ScreenMode::Window };
            self.set_screen(ctx, mode);
        }

        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        for p in dropped {
            if crate::discs::game_folder(&p).is_some() {
                self.add_game_folder(&p, true);
            } else if p.is_dir() {
                let hint = if self.view == ScreenView::Library {
                    Some(self.selected_console)
                } else {
                    None
                };
                self.add_rom_folder(&p, hint);
            } else if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("revotheme")) {
                self.import_theme(ctx, &p);
            } else {
                self.import_rom_path(&p, true);
            }
        }

        if self.remapping.is_some() {
            // Sans cela, Entrée ou Espace réactiveraient le bouton « remapper » au lieu d'être assignés.
            if let Some(id) = ctx.memory(|m| m.focused()) {
                ctx.memory_mut(|m| m.surrender_focus(id));
            }
        }
        if let Some((ref cid, true, ref action_id)) = self.remapping.clone() {
            let captured: Option<Key> = ctx.input(|i| {
                i.events.iter().find_map(|ev| match ev {
                    egui::Event::Key { key, pressed: true, .. } => Some(*key),
                    _ => None,
                })
            });
            if let Some(k) = captured {
                if k == Key::Escape {
                    self.remapping = None;
                } else if k == Key::Delete {
                    self.settings.set_key_for(cid, action_id, String::new());
                    self.settings.save();
                    self.remapping = None;
                    self.toast(format!("{} : Aucune", action_label(cid, action_id)), ACCENT_OK);
                } else {
                    let kname = format!("{:?}", k);
                    self.settings.set_key_for(cid, action_id, kname.clone());
                    self.settings.save();
                    self.remapping = None;
                    self.toast(format!("{} : {}", action_label(cid, action_id), kname), ACCENT_OK);
                }
            }
        } else if ctx.input(|i| i.key_pressed(Key::Escape)) {
            if self.remapping.take().is_some() {
                // Remappage manette abandonné : on reste dans le menu.
            } else if self.update_modal_open {
                self.update_modal_open = false;
            } else if self.about_open {
                self.about_open = false;
            } else if self.settings_open {
                self.close_settings();
            } else if self.drawer_open {
                self.drawer_open = false;
            } else if self.view == ScreenView::Play {
                self.paused = !self.paused;
                if self.link_mgr.snapshot().state == LinkState::Idle {
                    self.pause_tab = PauseTab::Game;
                }
                self.pad_pause_idx = 0;
                self.audio.clear();
            } else if self.view != ScreenView::Home {
                self.go_to(ScreenView::Home);
            }
        }

        self.sync_lossless(ctx);
        if self.view == ScreenView::Play {
            let lossless_pacing = self.is_lossless_pacing(ctx);
            let want_vsync = self.desired_play_vsync(ctx);
            self.sync_vsync(want_vsync);
            self.step_emulation(ctx);
            self.track_gpu_frame(frame);
            self.render_play_view(ctx);
            if lossless_pacing && self.eglantine_session.is_some() {
                // Eglantine réveille déjà `repaint()` à chaque vraie nouvelle image Switch :
                // éviter tout repaint périodique entre deux images (sinon Lossless Scaling reçoit des doublons et saccade).
                let fallback_ms = if self.frame_tex.is_some() { 500 } else { 80 };
                ctx.request_repaint_after(Duration::from_millis(fallback_ms));
            } else if lossless_pacing {
                // Evite le double repaint d'`egui::request_repaint()` (outstanding = 1) qui dupliquerait chaque image sous Lossless Scaling.
                ctx.request_repaint_after(Duration::from_nanos(1));
            } else {
                ctx.request_repaint();
            }
        } else {
            self.sync_vsync(true);
            egui::CentralPanel::default()
                .frame(egui::Frame::none().fill(BG_DEEP).inner_margin(egui::Margin::symmetric(24.0, 14.0)))
                .show(ctx, |ui| {
                    let screen = ctx.screen_rect();
                    self.paint_pc_background(ui.painter(), screen);
                    match self.view {
                        ScreenView::Home if self.layout_channels => self.render_channels_home(ui),
                        ScreenView::Home => self.render_pc_home(ui),
                        ScreenView::Library => self.render_library(ui),
                        ScreenView::Themes => self.render_themes(ui),
                        ScreenView::Achievements => self.render_achievements(ui),
                        ScreenView::Play => {}
                    }
                });
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        }

        self.render_right_drawer(ctx);
        self.render_settings_drawer(ctx);
        self.render_about(ctx);
        self.render_update_modal(ctx);
        self.paint_pad_ring(ctx);
        self.render_overlays(ctx);
        self.render_game_launch_intro(ctx);
        self.render_startup_intro(ctx);
        self.render_closing_outro(ctx);

        // Declencher le son de navigation `mouseover.ogg` uniquement lors du passage sur un nouvel element
        if self.view != ScreenView::Play {
            if self.frame_hover_id.is_some() && self.frame_hover_id != self.last_hover_id {
                self.bgm.play_hover();
            }
            self.last_hover_id = self.frame_hover_id;
        }
        self.pad_edge_prev = self.pad_pressed.clone();
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.core = None;
        #[cfg(not(target_os = "android"))]
        {
            self.eglantine_session = None;
        }
        self.lossless.shutdown();
        self.sync_vsync(true);
        self.settings.save();
        crate::platform::quit_now();
    }
}

/// Nom lisible d'un bouton de console ou d'un raccourci, pour les messages.
fn action_label(console_id: &str, action: &str) -> &'static str {
    ALL_CONSOLES
        .iter()
        .find(|c| c.id() == console_id)
        .into_iter()
        .flat_map(|c| c.buttons())
        .chain(EMU_SHORTCUT_ACTIONS)
        .find(|(id, _)| *id == action)
        .map_or("Bouton", |(_, l)| l)
}

fn bios_spec_installed(cat: ConsoleCategory, spec: BiosSpec) -> bool {
    if cat == ConsoleCategory::Nintendo3ds {
        if let Some(sub) = spec.sub_dir.strip_prefix("azahar/") {
            if spec.file_name == "aes_keys.txt" {
                return n3ds::system_file_installed("sysdata/aes_keys.txt") || n3ds::system_file_installed("sysdata/keys.txt");
            }
            return n3ds::system_file_installed(&format!("{sub}/{}", spec.file_name));
        }
    }
    let mut dir = console_params_dir(cat.id());
    if !spec.sub_dir.is_empty() {
        dir = dir.join(spec.sub_dir);
    }
    if spec.file_name == "*.bin" {
        if let Ok(entries) = fs::read_dir(&dir) {
            for ent in entries.flatten() {
                let p = ent.path();
                if p.is_file() {
                    if let Some(ext) = p.extension().and_then(|s| s.to_str()) {
                        if matches!(ext.to_ascii_lowercase().as_str(), "bin" | "rom" | "bios")
                            && fs::metadata(&p).map(|m| m.len() >= 16 * 1024).unwrap_or(false)
                        {
                            return true;
                        }
                    }
                }
            }
        }
        return false;
    }
    if let Ok(entries) = fs::read_dir(&dir) {
        for ent in entries.flatten() {
            if let Some(name) = ent.file_name().to_str() {
                if name.eq_ignore_ascii_case(spec.file_name) && ent.path().is_file() {
                    return true;
                }
            }
        }
    }
    false
}

/// BIOS présents : seulement les emplacements prévus, sans les sauvegardes ni les fichiers propres aux moteurs.
fn list_bios_files(base: &Path, cat: ConsoleCategory, out: &mut Vec<(String, PathBuf, u64)>) {
    let mut dirs = vec!["", cat.default_bios_subdir()];
    dirs.extend(cat.bios_specs().iter().map(|s| s.sub_dir));
    if cat == ConsoleCategory::Nintendo3ds {
        dirs.extend(["azahar/luma", "azahar/luma/sysmodules"]);
    }
    dirs.sort_unstable();
    dirs.dedup();
    for dir in dirs {
        let dir = if dir.is_empty() { base.to_path_buf() } else { base.join(dir) };
        for p in fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_file()) {
            let name = p.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
            let ext = name.rsplit('.').next().unwrap_or("");
            let known_3ds = cat == ConsoleCategory::Nintendo3ds
                && (matches!(ext, "sed" | "ips" | "bps" | "txt")
                    || matches!(name.as_str(), "localfriendcodeseed_b" | "secureinfo_a" | "00000000"));
            if !matches!(ext, "bin" | "rom" | "bios" | "sms" | "gg" | "pup" | "img")
                && name != "aes_keys.txt"
                && !known_3ds
                && !(cat == ConsoleCategory::Ps4 && ext == "txt")
            {
                continue;
            }
            let rel = p.strip_prefix(base).unwrap_or(&p).to_string_lossy().to_string();
            let size = fs::metadata(&p).map_or(0, |m| m.len());
            out.push((rel, p, size));
        }
    }
    out.sort_by_key(|f| f.0.to_ascii_lowercase());
}

fn is_pkg(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pkg"))
}

/// Console d'après le contenu du disque, quel que soit le dossier où il est rangé.
fn disc_category(path: &Path) -> Option<ConsoleCategory> {
    let id = crate::discs::disc_console(path)?;
    ALL_CONSOLES.iter().copied().find(|c| c.id() == id)
}

/// Jeux d'un dossier ; les pistes décrites par une fiche .cue, .gdi ou .m3u ne sont pas listées à part.
fn scan_games(root: &Path, max_depth: usize, out: &mut Vec<PathBuf>) {
    // Le dossier ajouté peut être lui-même un jeu.
    if crate::discs::game_folder(root).is_some() {
        out.push(root.to_path_buf());
        return;
    }
    scan_dir_recursive(root, max_depth, out);
    let key = |p: &Path| p.to_string_lossy().to_lowercase();
    let parts: HashSet<String> = out.iter().flat_map(|p| crate::discs::companions(p)).map(|p| key(&p)).collect();
    out.retain(|p| !parts.contains(&key(p)));
}

fn scan_dir_recursive(root: &Path, max_depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(root) else { return; };
    for ent in entries.flatten() {
        let Ok(ft) = ent.file_type() else { continue; };
        if ft.is_symlink() {
            continue;
        }
        let path = ent.path();
        let fname = ent.file_name();
        let fname_str = fname.to_string_lossy();
        if ft.is_file() {
            if fname_str.to_ascii_uppercase().starts_with("REVOLATION_DEMO") {
                continue;
            }
            if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
                let lower = ext.to_ascii_lowercase();
                if matches!(
                    lower.as_str(),
                    "gb" | "gbc" | "nes" | "fds" | "unf" | "sfc" | "smc" | "fig" | "gba" | "vb" | "vboy"
                        | "z64" | "n64" | "v64" | "rvz" | "gcm" | "gcz" | "ciso" | "dol"
                        | "sms" | "gg" | "md" | "gen" | "smd" | "bin" | "32x" | "chd" | "cue" | "iso" | "mds"
                        | "gdi" | "cdi" | "cso" | "pbp" | "m3u" | "nds" | "dsi" | "3ds" | "3dsx" | "cci" | "cxi" | "cia"
                        | "nsp" | "xci" | "nup" | "nro" | "nso"
                        | "vpk" | "pkg" | "prx" | "xiso" | "wbfs" | "wad" | "wia" | "xex" | "zar"
                ) {
                    out.push(path);
                }
            }
        } else if ft.is_dir() && max_depth > 0 {
            if !fname_str.starts_with('.')
                && !fname_str.eq_ignore_ascii_case("System Volume Information")
                && !fname_str.eq_ignore_ascii_case("$RECYCLE.BIN")
                && !fname_str.eq_ignore_ascii_case("node_modules")
            {
                // Un jeu PlayStation 3 ou Xbox 360 en dossier est un seul jeu, pas une liste de fichiers.
                if crate::discs::game_folder(&path).is_some() {
                    out.push(path);
                } else {
                    scan_dir_recursive(&path, max_depth - 1, out);
                }
            }
        }
    }
}

fn detect_console_from_path(path: &Path, fallback: ConsoleCategory) -> Option<ConsoleCategory> {
    let ext = path.extension().and_then(|s| s.to_str())?.to_ascii_lowercase();
    if matches!(ext.as_str(), "nsp" | "xci" | "nro" | "nso") {
        let full_lower = path.parent().map(|p| p.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        if full_lower.contains("switch 2") || full_lower.contains("switch2") || full_lower.contains("ns2") || full_lower.contains("nx2") {
            return Some(ConsoleCategory::Switch2);
        }
        if full_lower.contains("switch") || full_lower.contains("nsw") {
            return Some(ConsoleCategory::Switch);
        }
    }
    // Pour les formats CD/DVD/BIN ambigus, inspecter les noms des dossiers parents
    if matches!(ext.as_str(), "bin" | "chd" | "cue" | "iso" | "mds" | "cso" | "pbp" | "pkg") {
        let full_lower = path.parent().map(|p| p.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        if full_lower.contains("ps4") || full_lower.contains("playstation 4") || full_lower.contains("playstation4") {
            return Some(ConsoleCategory::Ps4);
        }
        if full_lower.contains("psp") || full_lower.contains("playstation portable") {
            return Some(ConsoleCategory::Psp);
        }
        if full_lower.contains("xbox 360") || full_lower.contains("xbox360") || full_lower.contains("x360") {
            return Some(ConsoleCategory::Xbox360);
        }
        if full_lower.contains("ps3") || full_lower.contains("playstation 3") || full_lower.contains("playstation3") {
            return Some(ConsoleCategory::Ps3);
        }
        if full_lower.contains("wii") {
            return Some(ConsoleCategory::Wii);
        }
        if full_lower.contains("xbox") {
            return Some(ConsoleCategory::Xbox);
        }
        if full_lower.contains("ps2") || full_lower.contains("playstation 2") || full_lower.contains("playstation2") {
            return Some(ConsoleCategory::Ps2);
        }
        if full_lower.contains("ps1") || full_lower.contains("psx") || full_lower.contains("playstation") {
            return Some(ConsoleCategory::Ps1);
        }
        if full_lower.contains("gamecube") || full_lower.contains("\\gc\\") || full_lower.contains("ngc") {
            return Some(ConsoleCategory::GameCube);
        }
        if full_lower.contains("dreamcast") || full_lower.contains("\\dc\\") {
            return Some(ConsoleCategory::Dreamcast);
        }
        if full_lower.contains("saturn") {
            return Some(ConsoleCategory::Saturn);
        }
        if full_lower.contains("mega-cd") || full_lower.contains("megacd") || full_lower.contains("sega cd") || full_lower.contains("segacd") || full_lower.contains("mcd") {
            return Some(ConsoleCategory::MegaCd);
        }
        if full_lower.contains("32x") {
            return Some(ConsoleCategory::Sega32x);
        }
        if full_lower.contains("megadrive") || full_lower.contains("mega drive") || full_lower.contains("genesis") || full_lower.contains("\\md\\") {
            return Some(ConsoleCategory::MegaDrive);
        }
    }
    ConsoleCategory::from_extension(&ext, fallback)
}

fn smooth_texture_options() -> TextureOptions {
    TextureOptions {
        magnification: egui::TextureFilter::Linear,
        minification: egui::TextureFilter::Linear,
        wrap_mode: egui::TextureWrapMode::ClampToEdge,
        mipmap_mode: Some(egui::TextureFilter::Linear),
    }
}

fn load_embedded_png(ctx: &egui::Context, name: &str, bytes: &[u8]) -> Option<TextureHandle> {
    let img = image::load_from_memory(bytes).ok()?;
    let rgba = img.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    let color_img = ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
    Some(ctx.load_texture(name, color_img, smooth_texture_options()))
}

fn lerp_f32(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    Color32::from_rgba_unmultiplied(
        lerp_f32(a.r() as f32, b.r() as f32, t).round().clamp(0.0, 255.0) as u8,
        lerp_f32(a.g() as f32, b.g() as f32, t).round().clamp(0.0, 255.0) as u8,
        lerp_f32(a.b() as f32, b.b() as f32, t).round().clamp(0.0, 255.0) as u8,
        lerp_f32(a.a() as f32, b.a() as f32, t).round().clamp(0.0, 255.0) as u8,
    )
}

fn paint_console_glow(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    primary: Color32,
    secondary: Color32,
    intensity: f32,
    time_s: f32,
) {
    let pulse = (time_s * 1.35).sin() * 0.5 + 0.5;
    let breath = 1.0 + 0.035 * pulse;
    let intens = intensity.clamp(0.0, 1.2);
    if intens <= 0.005 || radius <= 1.0 {
        return;
    }

    // Mesh GPU radial gaussien : interpolation materielle par pixel = zero bande, halo ultra-doux et leger
    let max_r = radius * breath;
    let peak_alpha = 68.0 * intens * (0.90 + 0.10 * pulse);
    paint_radial_gaussian_mesh(painter, center, max_r, primary, secondary, peak_alpha, pulse);

    // Subtile nuance secondaire decalee tres legere
    let sec_offset = Pos2::new(
        center.x + (time_s * 0.85).cos() * radius * 0.14,
        center.y + (time_s * 0.95).sin() * radius * 0.12,
    );
    paint_radial_gaussian_mesh(
        painter,
        sec_offset,
        max_r * 0.72,
        secondary,
        primary,
        peak_alpha * 0.32,
        1.0 - pulse,
    );
}

fn paint_radial_gaussian_mesh(
    painter: &egui::Painter,
    center: Pos2,
    max_radius: f32,
    inner_col: Color32,
    outer_col: Color32,
    peak_alpha: f32,
    pulse: f32,
) {
    let segments: u32 = 40;
    let ring_fracs: [f32; 7] = [0.14, 0.28, 0.44, 0.62, 0.78, 0.91, 1.0];
    let mut mesh = egui::epaint::Mesh::default();

    let center_a = peak_alpha.clamp(0.0, 120.0) as u8;
    mesh.vertices.push(egui::epaint::Vertex {
        pos: center,
        uv: egui::epaint::WHITE_UV,
        color: Color32::from_rgba_unmultiplied(inner_col.r(), inner_col.g(), inner_col.b(), center_a),
    });

    for &f in &ring_fracs {
        // Courbe gaussienne douce qui tombe exactement a 0 sur le bord (f = 1.0)
        let gauss = if f >= 0.999 {
            0.0
        } else {
            let g = (-3.6 * f * f).exp();
            let edge = (-3.6_f32).exp();
            ((g - edge) / (1.0 - edge)).clamp(0.0, 1.0)
        };
        let col = lerp_color(inner_col, outer_col, (f * 0.55) * (0.7 + 0.3 * pulse));
        let a = (peak_alpha * gauss).round().clamp(0.0, 120.0) as u8;
        let vcol = Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), a);
        let r = max_radius * f;
        for s in 0..segments {
            let ang = (s as f32 / segments as f32) * std::f32::consts::TAU;
            mesh.vertices.push(egui::epaint::Vertex {
                pos: Pos2::new(center.x + ang.cos() * r, center.y + ang.sin() * r),
                uv: egui::epaint::WHITE_UV,
                color: vcol,
            });
        }
    }

    // Eventail du centre vers le premier anneau
    for s in 0..segments {
        let next = (s + 1) % segments;
        mesh.add_triangle(0, 1 + s, 1 + next);
    }
    // Bandes entre anneaux successifs
    for ring in 0..(ring_fracs.len() as u32 - 1) {
        let r0 = 1 + ring * segments;
        let r1 = 1 + (ring + 1) * segments;
        for s in 0..segments {
            let next = (s + 1) % segments;
            mesh.add_triangle(r0 + s, r1 + s, r1 + next);
            mesh.add_triangle(r0 + s, r1 + next, r0 + next);
        }
    }

    painter.add(egui::Shape::mesh(mesh));
}

fn rounded_rect_polygon(rect: Rect, radius: f32, arc_steps: usize) -> Vec<Pos2> {
    let r = radius.clamp(0.0, rect.width().min(rect.height()) * 0.5);
    if r <= 0.5 {
        return vec![rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom()];
    }
    let steps = arc_steps.max(3);
    let mut pts = Vec::with_capacity(steps * 4 + 4);
    let corners = [
        (Pos2::new(rect.right() - r, rect.top() + r), -std::f32::consts::FRAC_PI_2, 0.0_f32),
        (Pos2::new(rect.right() - r, rect.bottom() - r), 0.0_f32, std::f32::consts::FRAC_PI_2),
        (Pos2::new(rect.left() + r, rect.bottom() - r), std::f32::consts::FRAC_PI_2, std::f32::consts::PI),
        (Pos2::new(rect.left() + r, rect.top() + r), std::f32::consts::PI, std::f32::consts::PI * 1.5),
    ];
    for (center, a0, a1) in corners {
        for i in 0..=steps {
            let f = i as f32 / steps as f32;
            let a = a0 + (a1 - a0) * f;
            pts.push(Pos2::new(center.x + a.cos() * r, center.y + a.sin() * r));
        }
    }
    pts
}

fn clip_convex_halfplane(poly: &[Pos2], nx: f32, ny: f32, c: f32) -> Vec<Pos2> {
    if poly.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(poly.len() + 2);
    let n = poly.len();
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        let da = nx * a.x + ny * a.y - c;
        let db = nx * b.x + ny * b.y - c;
        let a_in = da >= 0.0;
        let b_in = db >= 0.0;
        if a_in {
            out.push(a);
        }
        if a_in != b_in {
            let denom = da - db;
            if denom.abs() > 1e-6 {
                let t = (da / denom).clamp(0.0, 1.0);
                out.push(Pos2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t));
            }
        }
    }
    out
}

/// Reflet brillant diagonal (shine) qui epouse exactement les 4 coins arrondis ET glisse le long de la bordure arrondie.
fn paint_rounded_shine(
    painter: &egui::Painter,
    rect: Rect,
    rounding: f32,
    progress: f32,
    band_width_frac: f32,
    peak_alpha: f32,
    accent: Color32,
) {
    let prog = progress.clamp(0.0, 1.0);
    if prog <= 0.0 || prog >= 1.0 || rect.width() <= 4.0 || rect.height() <= 4.0 {
        return;
    }
    let env = (prog * std::f32::consts::PI).sin().max(0.0);
    if env <= 0.01 {
        return;
    }

    // Normale diagonale (~28 degres) pour la bande qui balaye la carte
    let nx = 0.88_f32;
    let ny = 0.475_f32;
    let corners = [rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom()];
    let mut min_s = f32::MAX;
    let mut max_s = f32::MIN;
    for pt in corners {
        let s = nx * pt.x + ny * pt.y;
        min_s = min_s.min(s);
        max_s = max_s.max(s);
    }

    let base_bw = rect.width().max(rect.height()) * band_width_frac;
    let center_s = lerp_f32(min_s - base_bw * 1.1, max_s + base_bw * 1.1, prog);
    let rounded_poly = rounded_rect_polygon(rect, rounding, 7);

    // 1) Halo large doux + coeur blanc brillant parfaitement clippes aux coins arrondis
    let layers = [
        (base_bw * 1.05, 0.36_f32, lerp_color(Color32::WHITE, accent, 0.30)),
        (base_bw * 0.42, 0.92_f32, Color32::WHITE),
    ];
    for (half_w, a_mul, col) in layers {
        let a = (peak_alpha * env * a_mul).round().clamp(0.0, 180.0) as u8;
        if a < 2 {
            continue;
        }
        let p1 = clip_convex_halfplane(&rounded_poly, nx, ny, center_s - half_w);
        let p2 = clip_convex_halfplane(&p1, -nx, -ny, -(center_s + half_w));
        if p2.len() >= 3 {
            painter.add(egui::Shape::convex_polygon(
                p2,
                Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), a),
                Stroke::NONE,
            ));
        }
    }

    // 2) Reflet speculaire qui glisse directement SUR les cotes et coins arrondis
    let edge_half = base_bw * 0.85;
    let n = rounded_poly.len();
    for i in 0..n {
        let a = rounded_poly[i];
        let b = rounded_poly[(i + 1) % n];
        let mid_s = nx * (a.x + b.x) * 0.5 + ny * (a.y + b.y) * 0.5;
        let dist = (mid_s - center_s).abs();
        if dist < edge_half {
            let f = 1.0 - (dist / edge_half);
            let ea = (f * f * env * (peak_alpha * 2.1)).round().clamp(0.0, 235.0) as u8;
            if ea >= 4 {
                let ecol = lerp_color(accent, Color32::WHITE, 0.72);
                painter.line_segment(
                    [a, b],
                    Stroke::new(2.2 * f.max(0.45), Color32::from_rgba_unmultiplied(ecol.r(), ecol.g(), ecol.b(), ea)),
                );
            }
        }
    }
}

fn draw_texture_fit(painter: &egui::Painter, tex: &TextureHandle, bounds: Rect, tint: Color32) {
    let sz = tex.size_vec2();
    if sz.x <= 0.0 || sz.y <= 0.0 {
        return;
    }
    let scale = (bounds.width() / sz.x).min(bounds.height() / sz.y);
    let draw_sz = sz * scale;
    let draw_rect = Rect::from_center_size(bounds.center(), draw_sz);
    painter.image(
        tex.id(),
        draw_rect,
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        tint,
    );
}

fn draw_brand_mark(painter: &egui::Painter, rect: Rect) {
    let s = rect.width() * 0.42;
    let g = rect.width() * 0.14;
    let p = rect.min;
    painter.rect_filled(Rect::from_min_size(p, Vec2::splat(s)), Rounding::same(3.0), accent());
    painter.rect_filled(Rect::from_min_size(Pos2::new(p.x + s + g, p.y), Vec2::splat(s)), Rounding::same(3.0), accent2());
    painter.rect_filled(Rect::from_min_size(Pos2::new(p.x, p.y + s + g), Vec2::splat(s)), Rounding::same(3.0), accent2());
    painter.rect_filled(Rect::from_min_size(Pos2::new(p.x + s + g, p.y + s + g), Vec2::splat(s)), Rounding::same(3.0), accent());
}

fn draw_console_vector(
    painter: &egui::Painter,
    bounds: Rect,
    id: &str,
    accent: Color32,
    secondary: Color32,
    lit: bool,
) {
    let c = bounds.center();
    let w = bounds.width();
    let h = bounds.height();
    let rim = Stroke::new(1.4_f32, if lit { accent } else { Color32::from_rgba_unmultiplied(140, 155, 190, 140) });

    match id {
        "nes" => {
            let r = Rect::from_center_size(c, Vec2::new(w * 0.94, h * 0.62));
            painter.rect(r, Rounding::same(8.0), Color32::from_rgb(206, 208, 214), rim);
            // Partie basse gris fonce
            let bot = Rect::from_min_max(Pos2::new(r.left() + 2.0, r.top() + r.height() * 0.56), Pos2::new(r.right() - 2.0, r.bottom() - 2.0));
            painter.rect_filled(bot, Rounding::same(5.0), Color32::from_rgb(108, 112, 122));
            // Bande noire verticale
            let stripe = Rect::from_min_max(Pos2::new(r.left() + r.width() * 0.64, r.top() + 2.0), Pos2::new(r.left() + r.width() * 0.80, r.bottom() - 2.0));
            painter.rect_filled(stripe, Rounding::ZERO, Color32::from_rgb(22, 24, 30));
            // Trappe cartouche + ligne rouge
            let lid = Rect::from_min_max(Pos2::new(r.left() + r.width() * 0.08, r.top() + r.height() * 0.14), Pos2::new(r.left() + r.width() * 0.58, r.top() + r.height() * 0.48));
            painter.rect(lid, Rounding::same(4.0), Color32::from_rgb(188, 190, 198), Stroke::new(1.0_f32, Color32::from_rgb(120, 124, 134)));
            painter.text(Pos2::new(lid.left() + 8.0, lid.bottom() - 10.0), egui::Align2::LEFT_CENTER, "NES", FontId::proportional(11.0), Color32::from_rgb(218, 44, 56));
            // Boutons Power / Reset + LED rouge
            painter.rect_filled(Rect::from_min_size(Pos2::new(r.left() + 14.0, bot.top() + 12.0), Vec2::new(18.0, 10.0)), Rounding::same(2.0), Color32::from_rgb(185, 190, 200));
            painter.rect_filled(Rect::from_min_size(Pos2::new(r.left() + 36.0, bot.top() + 12.0), Vec2::new(18.0, 10.0)), Rounding::same(2.0), Color32::from_rgb(185, 190, 200));
            painter.circle_filled(Pos2::new(r.left() + 8.0, bot.top() + 17.0), 3.0, Color32::from_rgb(239, 68, 68));
        }
        "snes" => {
            let r = Rect::from_center_size(c, Vec2::new(w * 0.92, h * 0.66));
            painter.rect(r, Rounding::same(16.0), Color32::from_rgb(198, 200, 210), rim);
            let inner = Rect::from_center_size(Pos2::new(c.x, c.y - r.height() * 0.05), Vec2::new(r.width() * 0.78, r.height() * 0.56));
            painter.rect_filled(inner, Rounding::same(12.0), Color32::from_rgb(142, 144, 160));
            // Slot cartouche
            painter.rect_filled(Rect::from_center_size(Pos2::new(c.x, r.top() + r.height() * 0.28), Vec2::new(r.width() * 0.56, 12.0)), Rounding::same(4.0), Color32::from_rgb(56, 58, 72));
            // Boutons violets Power / Reset
            painter.rect_filled(Rect::from_min_size(Pos2::new(r.left() + 22.0, r.bottom() - 28.0), Vec2::new(22.0, 14.0)), Rounding::same(4.0), Color32::from_rgb(122, 92, 214));
            painter.rect_filled(Rect::from_min_size(Pos2::new(r.left() + 52.0, r.bottom() - 28.0), Vec2::new(22.0, 14.0)), Rounding::same(4.0), Color32::from_rgb(156, 134, 232));
            // 4 pastilles couleur Super Famicom / PAL
            let cols = [Color32::from_rgb(239, 68, 68), Color32::from_rgb(234, 179, 8), Color32::from_rgb(59, 130, 246), Color32::from_rgb(34, 197, 94)];
            for (i, col) in cols.iter().enumerate() {
                painter.circle_filled(Pos2::new(r.right() - 48.0 + (i as f32) * 11.0, r.bottom() - 20.0), 4.0, *col);
            }
        }
        "gba" => {
            let r = Rect::from_center_size(c, Vec2::new(w * 0.96, h * 0.56));
            painter.rect(r, Rounding::same(24.0), Color32::from_rgb(82, 74, 172), rim);
            // Cadre ecran central
            let bezel = Rect::from_center_size(c, Vec2::new(r.width() * 0.54, r.height() * 0.78));
            painter.rect_filled(bezel, Rounding::same(10.0), Color32::from_rgb(28, 30, 42));
            let scr = bezel.shrink(8.0);
            painter.rect(scr, Rounding::same(4.0), Color32::from_rgb(44, 62, 108), Stroke::new(1.0_f32, accent));
            // D-Pad gauche
            let d = Pos2::new(r.left() + r.width() * 0.13, c.y);
            painter.rect_filled(Rect::from_center_size(d, Vec2::new(20.0, 6.0)), Rounding::same(2.0), Color32::from_rgb(198, 204, 218));
            painter.rect_filled(Rect::from_center_size(d, Vec2::new(6.0, 20.0)), Rounding::same(2.0), Color32::from_rgb(198, 204, 218));
            // Boutons B & A droite
            painter.circle_filled(Pos2::new(r.right() - r.width() * 0.15, c.y + 5.0), 6.0, Color32::from_rgb(198, 204, 218));
            painter.circle_filled(Pos2::new(r.right() - r.width() * 0.08, c.y - 4.0), 6.0, Color32::from_rgb(198, 204, 218));
            // LED Power verte
            painter.circle_filled(Pos2::new(bezel.right() - 7.0, bezel.top() + 8.0), 2.5, Color32::from_rgb(56, 201, 138));
        }
        "vb" => {
            // Visiere rouge Virtual Boy + trepied noir
            let visor = Rect::from_center_size(Pos2::new(c.x, c.y - h * 0.10), Vec2::new(w * 0.86, h * 0.44));
            painter.rect(visor, Rounding::same(14.0), Color32::from_rgb(196, 28, 46), rim);
            let front = Rect::from_center_size(visor.center(), Vec2::new(visor.width() * 0.72, visor.height() * 0.56));
            painter.rect_filled(front, Rounding::same(8.0), Color32::from_rgb(24, 20, 26));
            painter.circle_filled(Pos2::new(front.center().x - front.width() * 0.22, front.center().y), 11.0, Color32::from_rgb(244, 63, 94));
            painter.circle_filled(Pos2::new(front.center().x + front.width() * 0.22, front.center().y), 11.0, Color32::from_rgb(244, 63, 94));
            // Trepied
            let leg_top = Pos2::new(c.x, visor.bottom());
            painter.line_segment([leg_top, Pos2::new(c.x - w * 0.26, bounds.bottom() - 10.0)], Stroke::new(5.0_f32, Color32::from_rgb(44, 48, 60)));
            painter.line_segment([leg_top, Pos2::new(c.x + w * 0.26, bounds.bottom() - 10.0)], Stroke::new(5.0_f32, Color32::from_rgb(44, 48, 60)));
        }
        "sms" => {
            let r = Rect::from_center_size(c, Vec2::new(w * 0.94, h * 0.58));
            painter.rect(r, Rounding::same(6.0), Color32::from_rgb(28, 30, 38), rim);
            // Grille rouge/gris iconique Master System
            let panel = Rect::from_min_max(Pos2::new(r.left() + 10.0, r.top() + 10.0), Pos2::new(r.right() - 10.0, r.top() + r.height() * 0.45));
            painter.rect(panel, Rounding::same(3.0), Color32::from_rgb(42, 46, 58), Stroke::new(1.5_f32, Color32::from_rgb(220, 48, 56)));
            painter.line_segment([Pos2::new(r.left() + 10.0, r.bottom() - 16.0), Pos2::new(r.right() - 10.0, r.bottom() - 16.0)], Stroke::new(3.0_f32, accent));
            painter.text(Pos2::new(r.right() - 16.0, r.bottom() - 26.0), egui::Align2::RIGHT_CENTER, "MASTER SYSTEM", FontId::proportional(9.5), Color32::from_rgb(220, 226, 240));
        }
        "gg" => {
            let r = Rect::from_center_size(c, Vec2::new(w * 0.96, h * 0.58));
            painter.rect(r, Rounding::same(22.0), Color32::from_rgb(36, 40, 50), rim);
            let scr = Rect::from_center_size(c, Vec2::new(r.width() * 0.48, r.height() * 0.66));
            painter.rect(scr, Rounding::same(5.0), Color32::from_rgb(26, 54, 86), Stroke::new(1.5_f32, accent));
            // D-pad & 2 boutons
            let d = Pos2::new(r.left() + r.width() * 0.14, c.y + 4.0);
            painter.circle_filled(d, 11.0, Color32::from_rgb(22, 24, 30));
            painter.circle_filled(Pos2::new(r.right() - r.width() * 0.16, c.y + 6.0), 6.0, Color32::from_rgb(20, 22, 28));
            painter.circle_filled(Pos2::new(r.right() - r.width() * 0.08, c.y - 3.0), 6.0, Color32::from_rgb(20, 22, 28));
            // 3 pastilles RGB Game Gear
            painter.circle_filled(Pos2::new(r.right() - 34.0, r.bottom() - 12.0), 3.0, Color32::from_rgb(239, 68, 68));
            painter.circle_filled(Pos2::new(r.right() - 24.0, r.bottom() - 12.0), 3.0, Color32::from_rgb(34, 197, 94));
            painter.circle_filled(Pos2::new(r.right() - 14.0, r.bottom() - 12.0), 3.0, Color32::from_rgb(59, 130, 246));
        }
        "md" => {
            let r = Rect::from_center_size(c, Vec2::new(w * 0.94, h * 0.68));
            painter.rect(r, Rounding::same(10.0), Color32::from_rgb(22, 24, 32), rim);
            // Grand disque central Mega Drive + anneau dore 16-BIT
            let ring_c = Pos2::new(c.x + r.width() * 0.04, c.y + 2.0);
            let ring_r = r.height() * 0.36;
            painter.circle(ring_c, ring_r, Color32::from_rgb(32, 36, 48), Stroke::new(2.2_f32, secondary));
            painter.rect_filled(Rect::from_center_size(Pos2::new(ring_c.x, ring_c.y - 4.0), Vec2::new(ring_r * 1.35, 11.0)), Rounding::same(3.0), Color32::from_rgb(14, 16, 22));
            painter.text(Pos2::new(ring_c.x, ring_c.y + 12.0), egui::Align2::CENTER_CENTER, "16-BIT", FontId::proportional(9.5), secondary);
            // LED Power rouge + slider volume
            painter.circle_filled(Pos2::new(r.left() + 18.0, r.bottom() - 16.0), 3.2, Color32::from_rgb(239, 68, 68));
            painter.text(Pos2::new(r.right() - 14.0, r.top() + 14.0), egui::Align2::RIGHT_CENTER, "MEGA DRIVE", FontId::proportional(9.0), accent);
        }
        "mcd" => {
            let r = Rect::from_center_size(c, Vec2::new(w * 0.96, h * 0.62));
            painter.rect(r, Rounding::same(10.0), Color32::from_rgb(22, 25, 34), rim);
            // Partie gauche console + plateau CD rond a droite
            let disc_c = Pos2::new(r.right() - r.height() * 0.48, c.y);
            painter.circle(disc_c, r.height() * 0.38, Color32::from_rgb(34, 42, 62), Stroke::new(2.0_f32, accent));
            painter.circle_filled(disc_c, r.height() * 0.12, Color32::from_rgb(16, 18, 26));
            painter.circle_filled(Pos2::new(r.left() + 16.0, r.bottom() - 14.0), 3.2, Color32::from_rgb(52, 211, 153));
            painter.text(Pos2::new(r.left() + 14.0, r.top() + 16.0), egui::Align2::LEFT_CENTER, "MEGA-CD", FontId::proportional(10.5), accent);
        }
        "32x" => {
            let base = Rect::from_center_size(Pos2::new(c.x, c.y + h * 0.14), Vec2::new(w * 0.84, h * 0.36));
            painter.rect(base, Rounding::same(12.0), Color32::from_rgb(26, 28, 36), Stroke::new(1.0_f32, Color32::from_rgb(60, 66, 84)));
            let top = Rect::from_center_size(Pos2::new(c.x, c.y - h * 0.08), Vec2::new(w * 0.72, h * 0.44));
            painter.rect(top, Rounding::same(22.0), Color32::from_rgb(32, 34, 44), rim);
            painter.rect_filled(Rect::from_center_size(Pos2::new(c.x, top.top() + 16.0), Vec2::new(top.width() * 0.64, 9.0)), Rounding::same(3.0), Color32::from_rgb(14, 16, 22));
            painter.text(Pos2::new(c.x, top.center().y + 10.0), egui::Align2::CENTER_CENTER, "32X", FontId::proportional(20.0), accent);
        }
        "n64" => {
            // Silhouette Nintendo 64 courbe gris anthracite + slot cartouche + 4 couleurs N64
            let r = Rect::from_center_size(Pos2::new(c.x, c.y + 4.0), Vec2::new(w * 0.94, h * 0.58));
            painter.rect(r, Rounding::same(22.0), Color32::from_rgb(38, 42, 52), rim);
            let dome = Rect::from_center_size(Pos2::new(c.x, r.top() + r.height() * 0.36), Vec2::new(r.width() * 0.56, r.height() * 0.48));
            painter.rect_filled(dome, Rounding::same(14.0), Color32::from_rgb(26, 29, 38));
            painter.rect_filled(Rect::from_center_size(Pos2::new(c.x, dome.center().y - 3.0), Vec2::new(dome.width() * 0.72, 9.0)), Rounding::same(3.0), Color32::from_rgb(14, 16, 22));
            // 4 ports manettes en bas + LED rouge
            for i in 0..4 {
                let px = r.left() + r.width() * (0.23 + i as f32 * 0.18);
                painter.rect_filled(Rect::from_center_size(Pos2::new(px, r.bottom() - 12.0), Vec2::new(14.0, 8.0)), Rounding::same(3.0), Color32::from_rgb(18, 20, 28));
            }
            painter.circle_filled(Pos2::new(c.x, r.bottom() - 25.0), 3.2, Color32::from_rgb(239, 68, 68));
            painter.text(Pos2::new(c.x, dome.bottom() + 6.0), egui::Align2::CENTER_CENTER, "N64", FontId::proportional(11.0), accent);
        }
        "ps1" => {
            // Silhouette Sony PlayStation 1 grise + grand couvercle CD circulaire + Power / Open
            let r = Rect::from_center_size(c, Vec2::new(w * 0.94, h * 0.66));
            painter.rect(r, Rounding::same(12.0), Color32::from_rgb(184, 188, 196), rim);
            let cd = Pos2::new(c.x, c.y);
            painter.circle(cd, r.height() * 0.40, Color32::from_rgb(164, 168, 178), Stroke::new(1.8_f32, Color32::from_rgb(92, 98, 112)));
            // Boutons ronds Power (gauche) et Open (droite)
            painter.circle_filled(Pos2::new(r.left() + 20.0, r.bottom() - 20.0), 9.0, Color32::from_rgb(142, 146, 156));
            painter.circle_filled(Pos2::new(r.left() + 20.0, r.top() + 18.0), 3.0, Color32::from_rgb(56, 201, 138));
            painter.circle_filled(Pos2::new(r.right() - 20.0, r.bottom() - 20.0), 9.0, Color32::from_rgb(142, 146, 156));
            painter.text(cd, egui::Align2::CENTER_CENTER, "PS1", FontId::proportional(13.0), Color32::from_rgb(36, 44, 68));
        }
        "saturn" => {
            let r = Rect::from_center_size(c, Vec2::new(w * 0.94, h * 0.66));
            painter.rect(r, Rounding::same(14.0), Color32::from_rgb(28, 32, 44), rim);
            // Couvercle CD central Saturn + boutons ovales
            let cd = Pos2::new(c.x, c.y - 2.0);
            painter.circle(cd, r.height() * 0.35, Color32::from_rgb(40, 46, 66), Stroke::new(1.8_f32, accent));
            painter.rect_filled(Rect::from_min_size(Pos2::new(r.left() + 14.0, r.bottom() - 22.0), Vec2::new(22.0, 10.0)), Rounding::same(5.0), Color32::from_rgb(76, 86, 114));
            painter.rect_filled(Rect::from_min_size(Pos2::new(r.right() - 36.0, r.bottom() - 22.0), Vec2::new(22.0, 10.0)), Rounding::same(5.0), Color32::from_rgb(76, 86, 114));
            painter.circle_filled(Pos2::new(r.left() + 25.0, r.top() + 14.0), 3.0, Color32::from_rgb(56, 201, 138));
            painter.text(Pos2::new(cd.x, cd.y), egui::Align2::CENTER_CENTER, "SATURN", FontId::proportional(10.0), Color32::from_rgb(215, 226, 255));
        }
        "gc" => {
            // Silhouette Nintendo GameCube indigo iconique (cube + couvercle rond + 4 ports manettes)
            let cube_s = w.min(h) * 0.78;
            let r = Rect::from_center_size(Pos2::new(c.x, c.y + 4.0), Vec2::splat(cube_s));
            painter.rect(r, Rounding::same(14.0), Color32::from_rgb(92, 74, 178), rim);
            // Bande frontale gris clair avec 4 ports manettes + 2 slots Memory Card
            let front = Rect::from_min_max(Pos2::new(r.left() + 8.0, r.bottom() - cube_s * 0.34), Pos2::new(r.right() - 8.0, r.bottom() - 8.0));
            painter.rect_filled(front, Rounding::same(8.0), Color32::from_rgb(198, 202, 214));
            for i in 0..4 {
                let px = front.left() + front.width() * (0.16 + i as f32 * 0.226);
                painter.circle_filled(Pos2::new(px, front.center().y + 5.0), 5.0, Color32::from_rgb(44, 48, 62));
            }
            painter.rect_filled(Rect::from_min_size(Pos2::new(front.left() + 14.0, front.top() + 5.0), Vec2::new(26.0, 7.0)), Rounding::same(2.0), Color32::from_rgb(132, 136, 150));
            painter.rect_filled(Rect::from_min_size(Pos2::new(front.right() - 40.0, front.top() + 5.0), Vec2::new(26.0, 7.0)), Rounding::same(2.0), Color32::from_rgb(132, 136, 150));
            // Couvercle disque rond en haut + pastille centrale noire
            let lid_c = Pos2::new(c.x, r.top() + cube_s * 0.34);
            painter.circle(lid_c, cube_s * 0.24, Color32::from_rgb(76, 60, 154), Stroke::new(1.8_f32, accent));
            painter.circle_filled(lid_c, cube_s * 0.11, Color32::from_rgb(20, 22, 32));
            painter.text(lid_c, egui::Align2::CENTER_CENTER, "GC", FontId::proportional(10.0), Color32::WHITE);
            // LED orange Power
            painter.circle_filled(Pos2::new(r.left() + 16.0, r.top() + 16.0), 3.2, Color32::from_rgb(251, 146, 60));
        }
        "dc" => {
            // Silhouette SEGA Dreamcast blanc perle + couvercle rond + spirale orange + 4 ports
            let r = Rect::from_center_size(c, Vec2::new(w * 0.90, h * 0.72));
            painter.rect(r, Rounding::same(16.0), Color32::from_rgb(228, 232, 240), rim);
            let lid_c = Pos2::new(c.x, c.y - r.height() * 0.08);
            painter.circle(lid_c, r.height() * 0.34, Color32::from_rgb(212, 216, 226), Stroke::new(1.6_f32, Color32::from_rgb(148, 156, 174)));
            // Spirale orange Dreamcast stylisee
            painter.circle_stroke(lid_c, r.height() * 0.17, Stroke::new(2.6_f32, accent));
            painter.circle_stroke(lid_c, r.height() * 0.09, Stroke::new(2.2_f32, accent));
            // Triangle orange LED + 4 ports manettes en bas
            painter.circle_filled(Pos2::new(c.x, r.bottom() - 25.0), 3.5, accent);
            for i in 0..4 {
                let px = r.left() + r.width() * (0.20 + i as f32 * 0.20);
                painter.rect_filled(Rect::from_center_size(Pos2::new(px, r.bottom() - 12.0), Vec2::new(13.0, 9.0)), Rounding::same(3.0), Color32::from_rgb(184, 190, 204));
            }
        }
        "ps2" => {
            // Silhouette Sony PlayStation 2 noire striee + logo bleu PS2 + LED bleu/vert
            let r = Rect::from_center_size(c, Vec2::new(w * 0.94, h * 0.56));
            painter.rect(r, Rounding::same(8.0), Color32::from_rgb(20, 22, 30), rim);
            // Rainures horizontales caracteristiques de la PS2 Fat
            for i in 0..4 {
                let y = r.top() + 10.0 + i as f32 * 7.5;
                painter.line_segment([Pos2::new(r.left() + 8.0, y), Pos2::new(r.right() - 8.0, y)], Stroke::new(1.2_f32, Color32::from_rgb(38, 42, 56)));
            }
            // Tiroir DVD gauche + bande bleue neon
            let tray = Rect::from_min_max(Pos2::new(r.left() + 12.0, r.center().y + 4.0), Pos2::new(r.center().x + 12.0, r.bottom() - 12.0));
            painter.rect(tray, Rounding::same(3.0), Color32::from_rgb(28, 32, 44), Stroke::new(1.0_f32, accent));
            painter.text(Pos2::new(r.right() - 16.0, r.center().y + 12.0), egui::Align2::RIGHT_CENTER, "PS2", FontId::proportional(15.0), accent);
            // LED Power verte + Eject bleue
            painter.circle_filled(Pos2::new(r.right() - 18.0, r.top() + 16.0), 3.0, Color32::from_rgb(56, 201, 138));
            painter.circle_filled(Pos2::new(r.right() - 28.0, r.top() + 16.0), 3.0, Color32::from_rgb(59, 130, 246));
        }
        "psp" | "psvita" => {
            let vita = id == "psvita";
            let r = Rect::from_center_size(c, Vec2::new(w * 0.96, h * 0.52));
            painter.rect(r, Rounding::same(r.height() * if vita { 0.48 } else { 0.34 }), Color32::from_rgb(20, 22, 30), rim);
            let scr = Rect::from_center_size(c, Vec2::new(r.width() * 0.60, r.height() * 0.82));
            painter.rect(scr, Rounding::same(3.0), Color32::from_rgb(30, 48, 84), Stroke::new(1.0_f32, accent));
            painter.text(scr.center(), egui::Align2::CENTER_CENTER, if vita { "PS VITA" } else { "PSP" }, FontId::proportional(13.0), Color32::from_rgb(222, 232, 255));
            let grey = Color32::from_rgb(116, 124, 142);
            let (left, right) = (r.left() + r.width() * 0.105, r.right() - r.width() * 0.105);
            let pad = Pos2::new(left, c.y - r.height() * 0.12);
            painter.rect_filled(Rect::from_center_size(pad, Vec2::new(20.0, 6.0)), Rounding::same(2.0), grey);
            painter.rect_filled(Rect::from_center_size(pad, Vec2::new(6.0, 20.0)), Rounding::same(2.0), grey);
            for (dx, dy, col) in [(0.0, -8.0, Color32::from_rgb(52, 211, 153)), (8.0, 0.0, Color32::from_rgb(248, 113, 113)), (0.0, 8.0, Color32::from_rgb(96, 165, 250)), (-8.0, 0.0, Color32::from_rgb(244, 114, 182))] {
                painter.circle_filled(Pos2::new(right + dx, pad.y + dy), 3.4, col);
            }
            painter.circle(Pos2::new(left, c.y + r.height() * 0.24), 6.0, Color32::from_rgb(44, 48, 60), Stroke::new(1.0_f32, grey));
            if vita {
                painter.circle(Pos2::new(right, c.y + r.height() * 0.24), 6.0, Color32::from_rgb(44, 48, 60), Stroke::new(1.0_f32, grey));
            }
        }
        "nds" | "3ds" => {
            let three = id == "3ds";
            let (shell, dark) = if three {
                (Color32::from_rgb(30, 144, 168), Color32::from_rgb(18, 22, 30))
            } else {
                (Color32::from_rgb(208, 214, 224), Color32::from_rgb(52, 58, 72))
            };
            let size = Vec2::new((w * 0.74).min(h * 0.92), h * 0.42);
            let top = Rect::from_center_size(Pos2::new(c.x, c.y - size.y * 0.53), size);
            let bot = Rect::from_center_size(Pos2::new(c.x, c.y + size.y * 0.53), size);
            for r in [top, bot] {
                painter.rect(r, Rounding::same(8.0), shell, rim);
            }
            painter.rect_filled(Rect::from_center_size(c, Vec2::new(size.x * 0.62, 7.0)), Rounding::same(3.0), dark);
            let up = Rect::from_center_size(top.center(), Vec2::new(size.x * if three { 0.72 } else { 0.50 }, size.y * 0.74));
            painter.rect(up, Rounding::same(3.0), Color32::from_rgb(26, 40, 70), Stroke::new(1.0_f32, secondary));
            painter.text(up.center(), egui::Align2::CENTER_CENTER, if three { "3DS" } else { "DS" }, FontId::proportional(12.0), Color32::WHITE);
            painter.rect(Rect::from_center_size(bot.center(), Vec2::new(size.x * 0.50, size.y * 0.74)), Rounding::same(3.0), Color32::from_rgb(34, 54, 92), Stroke::new(1.0_f32, accent));
            let (l, r) = (bot.left() + size.x * 0.13, bot.right() - size.x * 0.13);
            if three {
                painter.circle_filled(Pos2::new(l, bot.center().y - size.y * 0.18), 6.5, dark);
            }
            let pad = Pos2::new(l, bot.center().y + if three { size.y * 0.2 } else { 0.0 });
            painter.rect_filled(Rect::from_center_size(pad, Vec2::new(15.0, 5.0)), Rounding::same(1.5), dark);
            painter.rect_filled(Rect::from_center_size(pad, Vec2::new(5.0, 15.0)), Rounding::same(1.5), dark);
            for (dx, dy) in [(0.0, -7.0), (7.0, 0.0), (0.0, 7.0), (-7.0, 0.0)] {
                painter.circle_filled(Pos2::new(r + dx, bot.center().y + dy), 3.0, dark);
            }
        }
        "wii" => {
            // Boîtier blanc debout sur son socle, fente du disque éclairée en bleu
            let white = Color32::from_rgb(236, 240, 246);
            let r = Rect::from_center_size(Pos2::new(c.x - w * 0.08, c.y - h * 0.05), Vec2::new(h * 0.28, h * 0.78));
            let foot = [Pos2::new(r.left() - 9.0, r.bottom() + 9.0), Pos2::new(r.right() + 9.0, r.bottom() + 9.0), Pos2::new(r.right() + 3.0, r.bottom() - 9.0), Pos2::new(r.left() - 3.0, r.bottom() - 9.0)];
            painter.add(egui::Shape::convex_polygon(foot.to_vec(), Color32::from_rgb(126, 136, 152), Stroke::NONE));
            painter.rect(r, Rounding::same(5.0), white, rim);
            let slot = Rect::from_min_max(Pos2::new(r.right() - r.width() * 0.34, r.top() + r.height() * 0.10), Pos2::new(r.right() - r.width() * 0.22, r.top() + r.height() * 0.62));
            painter.rect_filled(slot.expand(3.0), Rounding::same(4.0), Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 90));
            painter.rect_filled(slot, Rounding::same(2.0), accent);
            painter.circle_filled(Pos2::new(r.left() + r.width() * 0.3, r.top() + 12.0), 3.0, Color32::from_rgb(56, 201, 138));
            painter.text(Pos2::new(r.left() + r.width() * 0.36, r.bottom() - 16.0), egui::Align2::CENTER_CENTER, "Wii", FontId::proportional(11.0), Color32::from_rgb(120, 130, 146));
            // Wiimote
            let m = Rect::from_center_size(Pos2::new(c.x + w * 0.24, c.y + h * 0.02), Vec2::new(h * 0.15, h * 0.62));
            painter.rect(m, Rounding::same(5.0), white, rim);
            let grey = Color32::from_rgb(150, 160, 176);
            let pad = Pos2::new(m.center().x, m.top() + m.height() * 0.16);
            painter.rect_filled(Rect::from_center_size(pad, Vec2::new(11.0, 4.0)), Rounding::same(1.0), grey);
            painter.rect_filled(Rect::from_center_size(pad, Vec2::new(4.0, 11.0)), Rounding::same(1.0), grey);
            painter.circle_stroke(Pos2::new(pad.x, m.top() + m.height() * 0.34), 4.2, Stroke::new(1.4_f32, grey));
            for k in 0..2 {
                painter.circle_filled(Pos2::new(pad.x, m.top() + m.height() * (0.70 + 0.11 * k as f32)), 2.4, grey);
            }
            painter.circle_filled(Pos2::new(pad.x, m.bottom() - 6.0), 1.8, accent);
        }
        "ps3" => {
            // Coque noire bombée, fente du disque et bande argentée
            let r = Rect::from_center_size(Pos2::new(c.x, c.y + h * 0.04), Vec2::new(w * 0.92, h * 0.50));
            painter.rect(r, Rounding { nw: 46.0, ne: 46.0, sw: 10.0, se: 10.0 }, Color32::from_rgb(18, 20, 26), rim);
            let y = r.top() + r.height() * 0.46;
            painter.line_segment([Pos2::new(r.left() + 6.0, y), Pos2::new(r.right() - 6.0, y)], Stroke::new(2.4_f32, Color32::from_rgb(176, 184, 198)));
            painter.text(Pos2::new(c.x, r.top() + r.height() * 0.25), egui::Align2::CENTER_CENTER, "PLAYSTATION 3", FontId::proportional((w * 0.075).clamp(9.0, 15.0)), Color32::from_rgb(214, 220, 232));
            let slot = Rect::from_center_size(Pos2::new(r.left() + r.width() * 0.60, r.top() + r.height() * 0.66), Vec2::new(r.width() * 0.52, 4.0));
            painter.rect_filled(slot, Rounding::same(2.0), Color32::from_rgb(4, 5, 8));
            for k in 0..2 {
                let port = Rect::from_center_size(Pos2::new(r.left() + r.width() * (0.12 + 0.10 * k as f32), r.top() + r.height() * 0.84), Vec2::new(12.0, 5.0));
                painter.rect_filled(port, Rounding::same(1.0), Color32::from_rgb(70, 78, 94));
            }
            painter.circle_filled(Pos2::new(r.right() - 18.0, r.top() + r.height() * 0.84), 3.0, Color32::from_rgb(56, 201, 138));
            painter.circle_filled(Pos2::new(r.right() - 30.0, r.top() + r.height() * 0.84), 3.0, secondary);
        }
        "x360" => {
            // Coque blanche pincée au milieu, tiroir et anneau lumineux
            let white = Color32::from_rgb(232, 236, 240);
            let (hw, hh, pinch) = (w * 0.45, h * 0.30, h * 0.05);
            let mut edge = Vec::new();
            for k in 0..=16 {
                let t = k as f32 / 16.0;
                edge.push((c.x - hw + 2.0 * hw * t, hh - pinch * (1.0 - (2.0 * t - 1.0).powi(2))));
            }
            // La forme est creuse : elle se remplit par bandes, puis le contour passe par-dessus.
            for pair in edge.windows(2) {
                let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
                let quad = vec![Pos2::new(x0, c.y - y0), Pos2::new(x1, c.y - y1), Pos2::new(x1, c.y + y1), Pos2::new(x0, c.y + y0)];
                painter.add(egui::Shape::convex_polygon(quad, white, Stroke::new(0.6_f32, white)));
            }
            let mut line: Vec<Pos2> = edge.iter().map(|&(x, y)| Pos2::new(x, c.y - y)).collect();
            line.extend(edge.iter().rev().map(|&(x, y)| Pos2::new(x, c.y + y)));
            painter.add(egui::Shape::closed_line(line, rim));
            let tray = Rect::from_center_size(Pos2::new(c.x - hw * 0.24, c.y - hh * 0.10), Vec2::new(hw * 1.10, hh * 0.24));
            painter.rect(tray, Rounding::same(3.0), Color32::from_rgb(206, 212, 220), Stroke::new(1.0_f32, Color32::from_rgb(160, 168, 180)));
            painter.text(Pos2::new(c.x - hw * 0.24, c.y + hh * 0.42), egui::Align2::CENTER_CENTER, "XBOX 360", FontId::proportional(11.0), Color32::from_rgb(110, 120, 132));
            let ring = Pos2::new(c.x + hw * 0.68, c.y);
            painter.circle(ring, hh * 0.34, Color32::from_rgb(196, 202, 210), Stroke::new(3.0_f32, Color32::from_rgb(170, 178, 188)));
            for k in 0..10 {
                let a = std::f32::consts::PI * (1.05 + 0.40 * k as f32 / 9.0);
                painter.circle_filled(ring + Vec2::angled(a) * hh * 0.34, 1.9, accent);
            }
            painter.circle_filled(ring, hh * 0.13, Color32::from_rgb(232, 236, 240));
        }
        "xbox" => {
            let r = Rect::from_center_size(c, Vec2::new(w * 0.92, h * 0.64));
            painter.rect(r, Rounding::same(6.0), Color32::from_rgb(24, 26, 28), rim);
            // Le grand X moulé dans le couvercle
            let cross = Stroke::new(r.height() * 0.13, Color32::from_rgb(40, 44, 46));
            let lid = Rect::from_min_max(r.min, Pos2::new(r.right(), r.bottom() - r.height() * 0.30)).shrink(10.0);
            painter.line_segment([lid.left_top(), lid.right_bottom()], cross);
            painter.line_segment([lid.right_top(), lid.left_bottom()], cross);
            painter.circle(lid.center(), r.height() * 0.17, Color32::from_rgb(20, 40, 14), Stroke::new(2.0_f32, accent));
            painter.text(lid.center(), egui::Align2::CENTER_CENTER, "X", FontId::proportional(r.height() * 0.2), accent);
            let y = r.bottom() - r.height() * 0.15;
            painter.rect_filled(Rect::from_center_size(Pos2::new(r.left() + r.width() * 0.24, y), Vec2::new(r.width() * 0.32, 5.0)), Rounding::same(2.0), Color32::from_rgb(64, 70, 74));
            for i in 0..4 {
                painter.circle_filled(Pos2::new(r.left() + r.width() * (0.54 + i as f32 * 0.09), y), 4.5, Color32::from_rgb(70, 76, 80));
            }
            painter.circle_filled(Pos2::new(r.right() - 12.0, y), 3.6, Color32::from_rgb(56, 201, 138));
        }
        "ps4" => {
            // Boitier biseaute noir PlayStation 4 avec barre LED centrale cyan/bleu
            let hw = w * 0.44;
            let hh = h * 0.27;
            let slant = w * 0.055;
            let poly = vec![
                Pos2::new(c.x - hw + slant, c.y - hh),
                Pos2::new(c.x + hw + slant, c.y - hh),
                Pos2::new(c.x + hw - slant, c.y + hh),
                Pos2::new(c.x - hw - slant, c.y + hh),
            ];
            painter.add(egui::Shape::convex_polygon(poly.clone(), Color32::from_rgb(18, 20, 26), rim));
            // Face avant mate + barre lumineuse iconique PS4
            painter.line_segment(
                [Pos2::new(c.x - hw + slant * 0.4, c.y - 2.0), Pos2::new(c.x + hw + slant * 0.4, c.y - 2.0)],
                Stroke::new(3.0_f32, accent),
            );
            painter.line_segment(
                [Pos2::new(c.x - hw + slant * 0.4, c.y + 1.5), Pos2::new(c.x + hw + slant * 0.4, c.y + 1.5)],
                Stroke::new(1.5_f32, secondary),
            );
            painter.text(
                Pos2::new(c.x, c.y - hh * 0.48),
                egui::Align2::CENTER_CENTER,
                "PLAYSTATION 4",
                FontId::proportional((w * 0.072).clamp(9.0, 14.5)),
                Color32::from_rgb(208, 218, 236),
            );
            let slot = Rect::from_center_size(Pos2::new(c.x - hw * 0.15, c.y + hh * 0.46), Vec2::new(w * 0.44, 4.0));
            painter.rect_filled(slot, Rounding::same(2.0), Color32::from_rgb(6, 7, 10));
        }
        "switch" => {
            // Tablette centrale + Joy-Con Bleu Neon a gauche & Rouge Neon a droite
            let body = Rect::from_center_size(c, Vec2::new(w * 0.92, h * 0.46));
            let jc_w = body.width() * 0.185;
            let tablet = Rect::from_min_max(
                Pos2::new(body.left() + jc_w, body.top()),
                Pos2::new(body.right() - jc_w, body.bottom()),
            );
            let left_jc = Rect::from_min_max(body.min, Pos2::new(tablet.left(), body.bottom()));
            let right_jc = Rect::from_min_max(Pos2::new(tablet.right(), body.top()), body.max);
            painter.rect(left_jc, Rounding { nw: 18.0, ne: 2.0, sw: 18.0, se: 2.0 }, Color32::from_rgb(0, 175, 224), rim);
            painter.rect(right_jc, Rounding { nw: 2.0, ne: 18.0, sw: 2.0, se: 18.0 }, Color32::from_rgb(230, 32, 46), rim);
            painter.rect(tablet, Rounding::same(3.0), Color32::from_rgb(18, 20, 26), Stroke::new(1.5_f32, Color32::from_rgb(56, 62, 74)));
            let scr = tablet.shrink(8.0);
            painter.rect_filled(scr, Rounding::same(4.0), Color32::from_rgb(28, 34, 48));
            painter.text(scr.center(), egui::Align2::CENTER_CENTER, "SWITCH", FontId::proportional((w * 0.068).clamp(9.0, 14.0)), Color32::from_rgb(220, 226, 238));
            painter.circle_filled(Pos2::new(left_jc.center().x, left_jc.top() + jc_w * 0.55), 5.5, Color32::from_rgb(28, 32, 40));
            painter.circle_filled(Pos2::new(right_jc.center().x, right_jc.bottom() - jc_w * 0.55), 5.5, Color32::from_rgb(28, 32, 40));
        }
        "switch2" => {
            // Switch 2 : grande tablette sombre, rails magnétiques bleu/corail sous les sticks
            let body = Rect::from_center_size(c, Vec2::new(w * 0.96, h * 0.50));
            let jc_w = body.width() * 0.175;
            let tablet = Rect::from_min_max(
                Pos2::new(body.left() + jc_w, body.top()),
                Pos2::new(body.right() - jc_w, body.bottom()),
            );
            let left_jc = Rect::from_min_max(body.min, Pos2::new(tablet.left(), body.bottom()));
            let right_jc = Rect::from_min_max(Pos2::new(tablet.right(), body.top()), body.max);
            painter.rect(left_jc, Rounding { nw: 20.0, ne: 2.0, sw: 20.0, se: 2.0 }, Color32::from_rgb(32, 35, 44), rim);
            painter.rect(right_jc, Rounding { nw: 2.0, ne: 20.0, sw: 2.0, se: 20.0 }, Color32::from_rgb(32, 35, 44), rim);
            painter.line_segment([tablet.left_top(), tablet.left_bottom()], Stroke::new(3.0_f32, secondary));
            painter.line_segment([tablet.right_top(), tablet.right_bottom()], Stroke::new(3.0_f32, accent));
            painter.rect(tablet, Rounding::same(4.0), Color32::from_rgb(14, 16, 22), Stroke::new(1.4_f32, Color32::from_rgb(64, 70, 84)));
            let scr = tablet.shrink(7.0);
            painter.rect_filled(scr, Rounding::same(4.0), Color32::from_rgb(24, 30, 44));
            painter.text(scr.center(), egui::Align2::CENTER_CENTER, "SWITCH 2", FontId::proportional((w * 0.068).clamp(9.0, 14.0)), accent);
            let lstick = Pos2::new(left_jc.center().x, left_jc.top() + jc_w * 0.56);
            let rstick = Pos2::new(right_jc.center().x, right_jc.bottom() - jc_w * 0.56);
            painter.circle_filled(lstick, 7.0, secondary);
            painter.circle_filled(lstick, 5.2, Color32::from_rgb(24, 26, 32));
            painter.circle_filled(rstick, 7.0, accent);
            painter.circle_filled(rstick, 5.2, Color32::from_rgb(24, 26, 32));
        }
        _ => {
            draw_gameboy_silhouette(painter, bounds, lit);
        }
    }
}

fn draw_gameboy_silhouette(painter: &egui::Painter, rect: Rect, lit: bool) {
    let body_col = Color32::from_rgb(30, 38, 60);
    let stroke_col = if lit { accent2() } else { Color32::from_rgb(76, 92, 134) };
    painter.rect(
        rect,
        Rounding { nw: 8.0, ne: 8.0, sw: 8.0, se: 20.0 },
        body_col,
        Stroke::new(1.5_f32, stroke_col),
    );
    let scr = Rect::from_min_max(
        Pos2::new(rect.left() + rect.width() * 0.14, rect.top() + rect.height() * 0.10),
        Pos2::new(rect.right() - rect.width() * 0.14, rect.top() + rect.height() * 0.48),
    );
    painter.rect(
        scr,
        Rounding::same(5.0),
        if lit { Color32::from_rgb(24, 42, 76) } else { Color32::from_rgb(16, 22, 36) },
        Stroke::new(1.0_f32, accent()),
    );
    let cx = rect.left() + rect.width() * 0.28;
    let cy = rect.top() + rect.height() * 0.68;
    let arm = rect.width() * 0.18;
    let th = rect.width() * 0.08;
    painter.rect_filled(Rect::from_center_size(Pos2::new(cx, cy), Vec2::new(arm, th)), Rounding::same(2.0), stroke_col);
    painter.rect_filled(Rect::from_center_size(Pos2::new(cx, cy), Vec2::new(th, arm)), Rounding::same(2.0), stroke_col);
    let bx = rect.right() - rect.width() * 0.30;
    let by = rect.top() + rect.height() * 0.72;
    let ax = rect.right() - rect.width() * 0.18;
    let ay = rect.top() + rect.height() * 0.64;
    let r = rect.width() * 0.065;
    painter.circle_filled(Pos2::new(bx, by), r, accent());
    painter.circle_filled(Pos2::new(ax, ay), r, accent2());
}

fn draw_game_cover(painter: &egui::Painter, rect: Rect, title: &str, ext: &str) {
    let hash: u32 = title.bytes().fold(0u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32));
    let palette = [
        Color32::from_rgb(30, 44, 82),
        Color32::from_rgb(36, 30, 74),
        Color32::from_rgb(22, 54, 68),
        Color32::from_rgb(52, 32, 66),
    ];
    let bg = palette[(hash as usize) % palette.len()];
    painter.rect_filled(rect, Rounding::same(12.0), bg);
    let label = if title.len() > 14 { &title[..14] } else { title };
    painter.text(rect.center(), egui::Align2::CENTER_CENTER, label, FontId::proportional(12.0), Color32::WHITE);
    let b_rect = Rect::from_min_size(Pos2::new(rect.left() + 6.0, rect.bottom() - 18.0), Vec2::new(32.0, 14.0));
    painter.rect_filled(b_rect, Rounding::same(4.0), Color32::from_rgba_unmultiplied(0, 0, 0, 175));
    painter.text(b_rect.center(), egui::Align2::CENTER_CENTER, ext, FontId::proportional(9.0), accent2());
}

fn short_key_label(name: &str) -> String {
    match name {
        "" => "—".into(),
        "ArrowUp" => "↑".into(),
        "ArrowDown" => "↓".into(),
        "ArrowLeft" => "←".into(),
        "ArrowRight" => "→".into(),
        "Enter" => "ENTRÉE".into(),
        "Space" => "ESP".into(),
        "Backspace" => "RET".into(),
        "DPadUp" => "D-↑".into(),
        "DPadDown" => "D-↓".into(),
        "DPadLeft" => "D-←".into(),
        "DPadRight" => "D-→".into(),
        "South" => "A/×".into(),
        "East" => "B/○".into(),
        "West" => "X/□".into(),
        "North" => "Y/△".into(),
        "LeftTrigger" => "L1".into(),
        "RightTrigger" => "R1".into(),
        "LeftTrigger2" => "L2".into(),
        "RightTrigger2" => "R2".into(),
        "LeftThumb" => "L3".into(),
        "RightThumb" => "R3".into(),
        other if other.starts_with("Bouton ") => other.replace("Bouton ", "N°"),
        other if other.contains("Stick") => other.replace("LeftStick", "G ").replace("RightStick", "D "),
        other if other.len() > 7 && other.is_ascii() => other[..7].to_uppercase(),
        other => other.to_uppercase(),
    }
}

fn parse_egui_key(name: &str) -> Option<Key> {
    match name {
        "ArrowUp" => Some(Key::ArrowUp),
        "ArrowDown" => Some(Key::ArrowDown),
        "ArrowLeft" => Some(Key::ArrowLeft),
        "ArrowRight" => Some(Key::ArrowRight),
        "Enter" => Some(Key::Enter),
        "Space" => Some(Key::Space),
        "Backspace" => Some(Key::Backspace),
        "Tab" => Some(Key::Tab),
        "Escape" => Some(Key::Escape),
        "F1" => Some(Key::F1),
        "F2" => Some(Key::F2),
        "F3" => Some(Key::F3),
        "F4" => Some(Key::F4),
        "F5" => Some(Key::F5),
        "F6" => Some(Key::F6),
        "F7" => Some(Key::F7),
        "F8" => Some(Key::F8),
        "F9" => Some(Key::F9),
        "F10" => Some(Key::F10),
        "F11" => Some(Key::F11),
        "F12" => Some(Key::F12),
        "A" => Some(Key::A),
        "B" => Some(Key::B),
        "C" => Some(Key::C),
        "D" => Some(Key::D),
        "E" => Some(Key::E),
        "F" => Some(Key::F),
        "G" => Some(Key::G),
        "H" => Some(Key::H),
        "I" => Some(Key::I),
        "J" => Some(Key::J),
        "K" => Some(Key::K),
        "L" => Some(Key::L),
        "M" => Some(Key::M),
        "N" => Some(Key::N),
        "O" => Some(Key::O),
        "P" => Some(Key::P),
        "Q" => Some(Key::Q),
        "R" => Some(Key::R),
        "S" => Some(Key::S),
        "T" => Some(Key::T),
        "U" => Some(Key::U),
        "V" => Some(Key::V),
        "W" => Some(Key::W),
        "X" => Some(Key::X),
        "Y" => Some(Key::Y),
        "Z" => Some(Key::Z),
        "Num0" => Some(Key::Num0),
        "Num1" => Some(Key::Num1),
        "Num2" => Some(Key::Num2),
        "Num3" => Some(Key::Num3),
        "Num4" => Some(Key::Num4),
        "Num5" => Some(Key::Num5),
        "Num6" => Some(Key::Num6),
        "Num7" => Some(Key::Num7),
        "Num8" => Some(Key::Num8),
        "Num9" => Some(Key::Num9),
        _ => None,
    }
}

fn app_fonts() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    let mut montserrat = egui::FontData::from_static(FONT_MONTSERRAT_BLACK);
    montserrat.tweak.scale = 0.84;
    montserrat.tweak.y_offset_factor = 0.0;
    fonts.font_data.insert("montserrat_black".to_owned(), montserrat);
    if let Some(fam) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
        fam.insert(0, "montserrat_black".to_owned());
    }
    fonts
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un caractère absent des polices s'affiche comme un carré vide.
    #[test]
    fn every_character_has_a_glyph() {
        let ctx = egui::Context::default();
        ctx.set_fonts(app_fonts());
        let _ = ctx.run(Default::default(), |_| {});
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut stack = vec![src];
        let mut missing = std::collections::BTreeMap::new();
        while let Some(p) = stack.pop() {
            if p.is_dir() {
                stack.extend(fs::read_dir(&p).unwrap().flatten().map(|e| e.path()));
                continue;
            }
            let txt = fs::read_to_string(&p).unwrap();
            for line in txt.lines().map(|l| l.split("//").next().unwrap()) {
                for c in line.chars().filter(|c| !c.is_ascii()) {
                    if !ctx.fonts(|f| f.has_glyph(&FontId::proportional(14.0), c)) {
                        missing.entry(c).or_insert_with(|| p.file_name().unwrap().to_owned());
                    }
                }
            }
        }
        assert!(missing.is_empty(), "caractères absents : {missing:?}");
    }
}
