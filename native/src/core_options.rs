//! Réglages propres à chaque console, tirés des options réellement exposées par son cœur.
//! La première valeur de chaque liste est celle utilisée par défaut.

pub struct CoreOption {
    pub key: &'static str,
    pub label: &'static str,
    /// Prise en compte au prochain lancement du jeu seulement.
    pub restart: bool,
    pub choices: &'static [(&'static str, &'static str)],
}

const fn opt(
    key: &'static str,
    label: &'static str,
    restart: bool,
    choices: &'static [(&'static str, &'static str)],
) -> CoreOption {
    CoreOption { key, label, restart, choices }
}

const OFF_ON: &[(&str, &str)] = &[("disabled", "Non"), ("enabled", "Oui")];
const ON_OFF: &[(&str, &str)] = &[("enabled", "Oui"), ("disabled", "Non")];

/// Réglages traités par l'application elle-même (clés `revo_`), et non par le moteur.
const ARROWS: &str = "Flèches du clavier (et croix tactile)";
const ARROWS_STICK: CoreOption = opt("revo_arrows", ARROWS, false, &[
    ("stick", "Stick gauche"), ("dpad", "Croix"), ("both", "Les deux"),
]);
const ARROWS_BOTH: CoreOption = opt("revo_arrows", ARROWS, false, &[
    ("both", "Stick et croix"), ("stick", "Stick gauche"), ("dpad", "Croix"),
]);
const TOUCH_PRESS: CoreOption = opt("revo_touch_press", "Toucher l'écran avec le pavé tactile", false, &[
    ("click", "En cliquant le pavé"), ("contact", "Dès que le doigt se pose"),
]);

/// Un seul choix pour deux options d'Azahar : la disposition, et l'écran mis en avant.
pub const LAYOUT_3DS: &str = "revo_3ds_layout";
/// Active ou désactive les patchs Pretendo (Nimbus / Luma) dans la carte SD virtuelle d'Azahar.
pub const NETWORK_3DS: &str = "revo_3ds_network";

/// Options du moteur qui correspondent à un choix de l'application.
pub fn engine_options(key: &'static str, value: &str) -> Vec<(&'static str, String)> {
    if key == NETWORK_3DS {
        return Vec::new();
    }
    if key != LAYOUT_3DS {
        return vec![(key, value.to_string())];
    }
    let (layout, swap) = value.split_once('/').unwrap_or((value, ""));
    vec![
        ("citra_layout_option", layout.to_string()),
        ("citra_swap_screen", if swap.is_empty() { "Top" } else { "Bottom" }.to_string()),
    ]
}

const PSP: &[CoreOption] = &[
    opt("ppsspp_internal_resolution", "Résolution interne", true, &[
        ("960x544", "2x (544p)"),
        ("480x272", "1x (Origine)"),
        ("1440x816", "3x (720p+)"),
        ("1920x1088", "4x (1080p)"),
        ("2880x1632", "6x (1440p+)"),
        ("3840x2176", "8x (4K)"),
    ]),
    opt("ppsspp_texture_filtering", "Filtrage des textures", false, &[
        ("Auto", "Comme la console"), ("Linear", "Lissé"), ("Nearest", "Net (image nette)"),
    ]),
    opt("ppsspp_button_preference", "Bouton de validation", true, &[("Cross", "Croix"), ("Circle", "Rond")]),
    opt("ppsspp_auto_frameskip", "Saut d'images si le jeu rame", false, OFF_ON),
    opt("ppsspp_skip_buffer_effects", "Ignorer certains effets (plus rapide)", false, OFF_ON),
    ARROWS_BOTH,
];

const PS_VITA: &[CoreOption] = &[
    opt("vita3k_resolution_multiplier", "Résolution interne", true, &[
        ("2", "2x (1080p)"), ("1", "1x (Origine)"), ("3", "3x (1440p)"), ("4", "4x (4K)"),
    ]),
    opt("vita3k_anisotropic_filtering", "Netteté des textures au loin", true, &[("1", "Origine"), ("4", "4x"), ("16", "16x")]),
    opt("vita3k_sys_button", "Bouton de validation", true, &[("1", "Croix"), ("0", "Rond")]),
    opt("vita3k_disable_surface_sync", "Accélérer l'affichage (moins fidèle)", true, OFF_ON),
    opt("vita3k_fps_hack", "Forcer 60 images par seconde", true, OFF_ON),
    opt("revo_touch", "Écran tactile", false, &[
        ("pad", "Pavé tactile PS4 / PS5"), ("both", "Pavé et joystick droit"), ("stick", "Joystick droit"),
    ]),
    TOUCH_PRESS,
    ARROWS_BOTH,
];

const NINTENDO_DS: &[CoreOption] = &[
    opt("melonds_screen_layout1", "Disposition des écrans", false, &[
        ("top-bottom", "L'un sur l'autre"), ("bottom-top", "L'un sur l'autre (inversés)"),
        ("left-right", "Côte à côte"), ("right-left", "Côte à côte (inversés)"),
        ("largescreen-top", "Grand écran du haut, petit tactile"), ("largescreen-bottom", "Grand tactile, petit écran du haut"),
        ("hybrid-top", "Grand écran du haut et les deux"), ("hybrid-bottom", "Grand tactile et les deux"),
        ("top", "Écran du haut seul"), ("bottom", "Écran tactile seul"),
    ]),
    opt("melonds_hybrid_ratio", "Taille du grand écran", false, &[("2", "2 fois le petit"), ("3", "3 fois le petit")]),
    opt("melonds_sysfile_mode", "BIOS", true, &[
        ("builtin", "Intégré (recommandé)"), ("native", "Mes fichiers (si les trois sont installés)"),
    ]),
    opt("melonds_render_mode", "Rendu 3D", true, &[("software", "Fidèle"), ("opengl", "Haute définition")]),
    opt("melonds_opengl_resolution", "Résolution 3D (haute définition)", false, &[
        ("2", "2x (HD)"), ("1", "1x (Origine)"), ("4", "4x (1080p)"), ("6", "6x (1440p)"),
    ]),
    opt("revo_touch", "Écran tactile", false, &[
        ("both", "Pavé PS4 / PS5 et joystick droit"), ("pad", "Pavé tactile PS4 / PS5"), ("stick", "Joystick droit"),
    ]),
    TOUCH_PRESS,
    opt("melonds_mic_input", "Microphone", false, &[
        ("silence", "Aucun"), ("blow", "Souffler"), ("noise", "Bruit"),
    ]),
];

const NINTENDO_3DS: &[CoreOption] = &[
    opt("citra_resolution_factor", "Résolution interne (1x à 6x)", true, &[
        ("2", "2x"), ("1", "1x (Origine)"), ("3", "3x (720p)"), ("4", "4x (1080p)"), ("5", "5x"), ("6", "6x (1440p)"),
    ]),
    opt("citra_texture_filter", "Filtre des textures (Anime4K)", false, &[
        ("none", "Aucun"), ("Anime4K", "Anime4K (1x-6x)"), ("Bicubic", "Bicubique"),
        ("ScaleForce", "ScaleForce"), ("xBRZ", "xBRZ"), ("MMPX", "MMPX"),
    ]),
    opt("citra_texture_sampling", "Échantillonnage des textures", false, &[
        ("GameControlled", "Selon le jeu"), ("NearestNeighbor", "Net (image nette)"), ("Linear", "Lissé"),
    ]),
    opt(LAYOUT_3DS, "Disposition des écrans", false, &[
        ("default", "L'un sur l'autre"), ("default/swap", "L'un sur l'autre (inversés)"),
        ("side_by_side", "Côte à côte"), ("side_by_side/swap", "Côte à côte (inversés)"),
        ("large_screen", "Grand écran du haut, petit tactile"), ("large_screen/swap", "Grand tactile, petit écran du haut"),
        ("single_screen", "Écran du haut seul"), ("single_screen/swap", "Écran tactile seul"),
    ]),
    opt("citra_large_screen_proportion", "Taille du grand écran", false, &[
        ("2.50", "2,5 fois le petit"), ("2.00", "2 fois le petit"), ("3.00", "3 fois le petit"), ("4.00", "4 fois le petit"),
    ]),
    TOUCH_PRESS,
    opt("citra_is_new_3ds", "Modèle", true, &[("New 3DS", "New 3DS"), ("Old 3DS", "3DS d'origine")]),
    opt(NETWORK_3DS, "Réseau en ligne (Pretendo / Nimbus)", true, &[
        ("pretendo", "Pretendo (patchs Luma si présents)"), ("nintendo", "Standard (sans patch)"),
    ]),
    opt("citra_cpu_clock_percentage", "Vitesse du processeur", false, &[("100", "Origine"), ("75", "75 %"), ("150", "150 %"), ("200", "200 %")]),
    opt("citra_shaders_accurate_mul", "Calculs graphiques exacts", true, ON_OFF),
    ARROWS_STICK,
];

const XBOX: &[CoreOption] = &[
    opt("xemu_surface_scale", "Résolution interne", true, &[
        ("2", "2x (720p+)"), ("1", "1x (Origine)"), ("3", "3x (1440p)"), ("4", "4x (4K)"),
    ]),
    opt("xemu_texture_upscaling", "Filtrage des textures", false, &[
        ("auto", "Comme le jeu"), ("nearest", "Net (image nette)"),
    ]),
    opt("xemu_video_aspect", "Format demandé à la console", true, &[("4:3", "4:3"), ("16:9", "16:9")]),
    opt("xemu_anisotropic_filtering", "Netteté des textures au loin", false, &[("1", "Origine"), ("4", "4x"), ("16", "16x")]),
    opt("xemu_memory", "Mémoire", true, &[("64", "64 Mo"), ("128", "128 Mo")]),
    opt("xemu_skip_boot_anim", "Passer l'intro de la console", true, ON_OFF),
    ARROWS_STICK,
];

const WII: &[CoreOption] = &[
    opt("dolphin_efb_scale", "Résolution interne", true, &[
        ("2", "2x (720p)"), ("1", "1x (Origine)"), ("3", "3x (1080p)"), ("4", "4x (1440p)"), ("6", "6x (4K)"),
    ]),
    opt("dolphin_disable_copy_filter", "Image nette (retirer le flou TV)", true, &[
        ("enabled", "Oui (image nette)"), ("disabled", "Non (flou d'origine)"),
    ]),
    opt("dolphin_force_texture_filtering_mode", "Filtrage des textures", true, &[
        ("0", "Comme le jeu"), ("1", "Net (Nearest)"), ("2", "Lissé"),
    ]),
    opt("dolphin_wiimote_default_device", "Manette", true, &[
        ("nunchuk", "Wiimote et Nunchuk"), ("upright", "Wiimote seule"), ("sideways", "Wiimote tenue à l'horizontale"),
        ("motionplus_nunchuk", "Wiimote Plus et Nunchuk"), ("motionplus", "Wiimote Plus"),
        ("classic", "Manette classique"), ("classic_pro", "Manette classique Pro"), ("gamecube", "Manette GameCube"),
        ("real", "Vraie Wiimote (Bluetooth)"),
    ]),
    opt("revo_touch", "Pointeur de la Wiimote", false, &[
        ("both", "Souris, pavé tactile et joystick droit"), ("pad", "Souris et pavé tactile"), ("stick", "Souris et joystick droit"),
    ]),
    opt("dolphin_ir_offset", "Hauteur du pointeur", true, &[("10", "Normale"), ("16", "Plus haut"), ("22", "Très haut"), ("0", "Plus bas")]),
    TOUCH_PRESS,
    opt("dolphin_widescreen", "Format demandé à la console", true, &[("enabled", "16:9"), ("disabled", "4:3")]),
    opt("dolphin_shader_compilation_mode", "Préparation des effets graphiques", true, &[
        ("3", "Fluide (sans attendre)"), ("0", "Exacte (petites saccades)"), ("2", "Hybride (carte graphique puissante)"),
    ]),
    opt("dolphin_anti_aliasing", "Lissage des contours", true, &[("0", "Non"), ("1", "2x"), ("2", "4x")]),
    opt("dolphin_max_anisotropy", "Netteté des textures au loin", false, &[("0", "Origine"), ("2", "4x"), ("4", "16x")]),
    opt("dolphin_efb_access_enable", "Accès CPU au framebuffer (effets / flou)", false, OFF_ON),
    ARROWS_BOTH,
];

const PS4: &[CoreOption] = &[
    opt("shadps4_game_resolution", "Résolution de sortie", true, &[
        ("default", "Origine (selon le jeu)"), ("1280x720", "720p"), ("1920x1080", "1080p"), ("2560x1440", "1440p"), ("3840x2160", "4K"),
    ]),
    opt("shadps4_neo_mode", "Modèle de console", true, &[
        ("disabled", "PS4 standard"), ("enabled", "PS4 Pro (Neo)"),
    ]),
    opt("shadps4_fsr", "Mise à l'échelle FSR", false, OFF_ON),
    opt("shadps4_rcas", "Netteté RCAS", false, ON_OFF),
    opt("shadps4_vblank_frequency", "Fréquence d'affichage (Hz)", true, &[
        ("60", "60 Hz (origine)"), ("30", "30 Hz"), ("120", "120 Hz"), ("144", "144 Hz"),
    ]),
    opt("shadps4_shader_cache", "Cache des effets graphiques", true, &[("enabled", "Oui"), ("disabled", "Non")]),
    opt("shadps4_readbacks", "Lecture mémoire GPU", false, &[
        ("disabled", "Désactivée (rapide)"), ("relaxed", "Équilibrée"), ("precise", "Précise"),
    ]),
    opt("shadps4_confirm_button", "Bouton de validation", true, &[("cross", "Croix (×)"), ("circle", "Rond (○)")]),
    opt("shadps4_pkg_content", "Paquets .pkg au lancement", true, &[("run", "Lancer directement"), ("install", "Installer")]),
    opt("shadps4_show_splash", "Écran d'intro du jeu", true, ON_OFF),
    ARROWS_BOTH,
];

const SWITCH: &[CoreOption] = &[
    opt("revo_switch_mode", "Mode de la console", true, &[
        ("docked", "Station TV (Dockée)"), ("handheld", "Portable"),
    ]),
    opt("revo_switch_res", "Résolution interne", true, &[
        ("3", "1x (Origine)"), ("5", "1,5x (1080p)"), ("6", "2x (1440p)"), ("7", "3x (4K)"), ("8", "4x (5K)"),
    ]),
    ARROWS_STICK,
];

const PS3: &[CoreOption] = &[
    opt("rpcs3_resolution_scale", "Résolution interne", true, &[
        ("100", "1x (720p)"), ("150", "1,5x (1080p)"), ("200", "2x (1440p)"), ("300", "3x (4K)"),
    ]),
    opt("rpcs3_shader_mode", "Préparation des effets graphiques", true, &[
        ("async", "Fluide (sans attendre)"), ("async_interpreter", "Fluide et complète (carte puissante)"), ("sync", "Exacte (petites saccades)"),
    ]),
    opt("rpcs3_anisotropic_filter", "Netteté des textures au loin", true, &[("auto", "Selon le jeu"), ("4", "4x"), ("16", "16x")]),
    opt("rpcs3_msaa", "Lissage des contours", true, &[("auto", "Selon le jeu"), ("disabled", "Non (plus rapide)")]),
    opt("rpcs3_frame_limit", "Images par seconde", true, &[("auto", "Selon le jeu"), ("30", "30"), ("60", "60"), ("off", "Sans limite")]),
    opt("rpcs3_write_color_buffers", "Rétablir les effets de lumière manquants", true, OFF_ON),
    opt("rpcs3_spu_block_size", "Compilation des processeurs SPU", true, &[("safe", "Sûre"), ("mega", "Rapide"), ("giga", "Très rapide (risquée)")]),
    opt("rpcs3_enter_button", "Bouton de validation", true, &[("cross", "Croix"), ("circle", "Rond")]),
    ARROWS_BOTH,
];

const XBOX_360: &[CoreOption] = &[
    opt("xenia_draw_resolution_scale", "Résolution interne", true, &[
        ("1", "1x (720p)"), ("2", "2x (1440p)"), ("3", "3x (4K)"),
    ]),
    opt("xenia_render_target_path", "Rendu", true, &[("performance", "Rapide"), ("accuracy", "Fidèle")]),
    opt("xenia_anisotropic_filtering", "Netteté des textures au loin", true, &[("-1", "Selon le jeu"), ("4", "Élevée")]),
    opt("xenia_unlock_framerate", "Images par seconde", true, &[("disabled", "Selon le jeu"), ("30to60", "Doubler les jeux à 30"), ("uncapped", "Sans limite")]),
    opt("xenia_apply_patches", "Correctifs connus des jeux", true, ON_OFF),
    ARROWS_BOTH,
];

const BEETLE_PSX: &[CoreOption] = &[
    opt("beetle_psx_internal_resolution", "Résolution interne", true, &[
        ("2x", "2x (HD)"), ("1x(native)", "1x (Origine)"), ("4x", "4x (1080p)"), ("6x", "6x (1440p)"), ("8x", "8x (4K)"),
    ]),
    opt("beetle_psx_dither_mode", "Tramage des couleurs", false, &[("1x(native)", "Comme la console"), ("disabled", "Non")]),
    opt("beetle_psx_cd_fastload", "Vitesse du lecteur CD", false, &[("2x(native)", "Origine"), ("4x", "Doublée"), ("8x", "Quadruplée")]),
    opt("beetle_psx_skip_bios", "Passer le logo PlayStation", true, OFF_ON),
];

const GAMBATTE_GB: &[CoreOption] = &[
    opt("gambatte_mix_frames", "Rémanence de l'écran", false, &[
        ("disabled", "Aucune"), ("mix", "Légère"), ("lcd_ghosting", "LCD d'époque"),
    ]),
    opt("gambatte_gb_hwmode", "Console émulée", true, &[
        ("Auto", "Auto"), ("GB", "Game Boy"), ("GBC", "Game Boy Color"), ("GBA", "Game Boy Advance"),
    ]),
    opt("gambatte_gb_bootloader", "Logo de démarrage (si BIOS installé)", true, ON_OFF),
];

const GAMBATTE_GBC: &[CoreOption] = &[
    opt("gambatte_gbc_color_correction", "Couleurs de l'écran d'origine", false, &[
        ("GBC only", "Oui"), ("disabled", "Non (couleurs vives)"),
    ]),
    opt("gambatte_dark_filter_level", "Assombrir les blancs", false, &[
        ("0", "Non"), ("10", "Un peu"), ("25", "Moyen"), ("40", "Beaucoup"),
    ]),
    opt("gambatte_mix_frames", "Rémanence de l'écran", false, &[
        ("disabled", "Aucune"), ("mix", "Légère"), ("lcd_ghosting", "LCD d'époque"),
    ]),
    opt("gambatte_gb_bootloader", "Logo de démarrage (si BIOS installé)", true, ON_OFF),
];

const SAMEBOY: &[CoreOption] = &[
    opt("sameboy_mono_palette", "Teinte de l'écran monochrome", false, &[
        ("greyscale", "Gris"), ("lime", "Vert clair"), ("olive", "Olive"), ("teal", "Bleu-vert"),
    ]),
    opt("sameboy_color_correction_mode", "Couleurs de l'écran", false, &[
        ("emulate hardware", "Comme la console"), ("accurate", "Exactes"), ("off", "Vives"),
    ]),
    opt("sameboy_border", "Cadre Super Game Boy", false, &[
        ("Super Game Boy only", "Auto"), ("always", "Toujours"), ("never", "Jamais"),
    ]),
];

const NES: &[CoreOption] = &[
    opt("fceumm_region", "Région", true, &[
        ("Auto", "Auto"), ("NTSC", "NTSC 60 Hz"), ("PAL", "PAL 50 Hz"), ("Dendy", "Dendy"),
    ]),
    opt("fceumm_palette", "Palette de couleurs", false, &[
        ("default", "Standard"), ("rgb", "RGB"), ("pal", "TV PAL"), ("sony-cxa2025as-us", "TV Sony"),
    ]),
    opt("fceumm_ntsc_filter", "Câble TV simulé", false, &[
        ("disabled", "Aucun"), ("composite", "Composite"), ("svideo", "S-Video"), ("rgb", "RGB"),
    ]),
    opt("fceumm_nospritelimit", "Supprimer le clignotement des sprites", false, OFF_ON),
    opt("fceumm_overclocking", "Réduire les ralentissements", false, &[
        ("disabled", "Non"), ("2x-Postrender", "Oui"), ("2x-VBlank", "Oui (alternatif)"),
    ]),
];

const SNES: &[CoreOption] = &[
    opt("snes9x_region", "Région", true, &[("auto", "Auto"), ("ntsc", "NTSC 60 Hz"), ("pal", "PAL 50 Hz")]),
    opt("snes9x_mode7_hires", "Mode 7 haute définition", false, &[
        ("disabled", "Non"), ("2x", "2x"), ("4x", "4x"),
    ]),
    opt("snes9x_blargg", "Câble TV simulé", false, &[
        ("disabled", "Aucun"), ("composite", "Composite"), ("s-video", "S-Video"), ("rgb", "RGB"),
    ]),
    opt("snes9x_overclock_superfx", "Vitesse de la puce SuperFX", false, &[
        ("100%", "Origine"), ("150%", "150 %"), ("200%", "200 %"), ("300%", "300 %"),
    ]),
    opt("snes9x_reduce_sprite_flicker", "Réduire le clignotement", false, OFF_ON),
    opt("snes9x_audio_interpolation", "Interpolation du son", false, &[
        ("gaussian", "Origine"), ("cubic", "Cubique"), ("sinc", "Sinc"), ("none", "Aucune"),
    ]),
];

const GBA: &[CoreOption] = &[
    opt("mgba_color_correction", "Couleurs de l'écran d'origine", false, &[
        ("OFF", "Non (couleurs vives)"), ("GBA", "Oui"),
    ]),
    opt("mgba_interframe_blending", "Rémanence de l'écran", false, &[
        ("OFF", "Aucune"), ("mix", "Légère"), ("mix_smart", "Intelligente"), ("lcd_ghosting", "LCD d'époque"),
    ]),
    opt("mgba_audio_low_pass_filter", "Adoucir le son", false, OFF_ON),
    opt("mgba_skip_bios", "Passer l'intro du BIOS", true, &[("OFF", "Non"), ("ON", "Oui")]),
    opt("mgba_solar_sensor_level", "Capteur solaire (Boktai)", false, &[
        ("0", "Nuit"), ("3", "Faible"), ("6", "Moyen"), ("10", "Plein soleil"),
    ]),
    opt("mgba_frameskip", "Saut d'images", false, &[("disabled", "Non"), ("auto", "Auto")]),
];

const VIRTUAL_BOY: &[CoreOption] = &[
    opt("vb_color_mode", "Couleur de l'écran", false, &[
        ("black & red", "Rouge (origine)"), ("black & white", "Blanc"), ("black & blue", "Bleu"),
        ("black & green", "Vert"), ("black & yellow", "Jaune"),
    ]),
    opt("vb_3dmode", "Relief 3D", true, &[
        ("anaglyph", "Lunettes / 2D"), ("side-by-side", "Côte à côte"), ("cyberscope", "CyberScope"),
    ]),
    opt("vb_anaglyph_preset", "Lunettes 3D", false, &[
        ("disabled", "Sans lunettes"), ("red & cyan", "Rouge / cyan"), ("red & blue", "Rouge / bleu"),
        ("green & magenta", "Vert / magenta"),
    ]),
    opt("vb_cpu_emulation", "Précision du processeur", true, &[("fast", "Rapide"), ("accurate", "Exacte")]),
];

const N64: &[CoreOption] = &[
    opt("parallel-n64-angrylion-vioverlay", "Lissage de l'image", false, &[
        ("Filtered", "Comme la console"), ("AA+Blur", "Doux"), ("AA only", "Contours seulement"), ("Unfiltered", "Aucun"),
    ]),
    opt("parallel-n64-pak1", "Accessoire de la manette 1", false, &[
        ("none", "Aucun"), ("memory", "Carte mémoire"), ("rumble", "Vibration"),
    ]),
    opt("parallel-n64-angrylion-sync", "Synchronisation du rendu", false, &[
        ("Low", "Rapide"), ("Medium", "Équilibrée"), ("High", "Exacte"),
    ]),
    opt("parallel-n64-angrylion-overscan", "Rogner les bords", false, OFF_ON),
    opt("parallel-n64-astick-sensitivity", "Sensibilité du stick", false, &[
        ("100", "Normale"), ("75", "Faible"), ("125", "Forte"), ("150", "Très forte"),
    ]),
    ARROWS_STICK,
];

/// N64 par la carte graphique (GLideN64) : plus fin, un peu moins fidèle.
const N64_HD: &[CoreOption] = &[
    opt("mupen64plus-43screensize", "Résolution interne", true, &[
        ("1280x960", "2x (720p+)"), ("640x480", "1x (Origine)"), ("1440x1080", "3x (1080p)"), ("1920x1440", "4x (1440p)"), ("2880x2160", "6x (4K)"),
    ]),
    opt("mupen64plus-MultiSampling", "Lissage des contours", true, &[("0", "Non"), ("2", "2x"), ("4", "4x")]),
    opt("mupen64plus-BilinearMode", "Filtrage des textures", false, &[("3point", "Comme la console"), ("standard", "Lissé")]),
    opt("mupen64plus-pak1", "Accessoire de la manette 1", false, &[
        ("memory", "Carte mémoire"), ("rumble", "Vibration"), ("none", "Aucun"),
    ]),
    opt("mupen64plus-Framerate", "Fluidité", true, &[("Original", "Origine"), ("Fullspeed", "Maximale")]),
    ARROWS_STICK,
];

const GAMECUBE: &[CoreOption] = &[
    opt("dolphin_efb_scale", "Résolution interne", true, &[
        ("2", "2x (720p)"), ("1", "1x (Origine)"), ("3", "3x (1080p)"), ("4", "4x (1440p)"), ("6", "6x (4K)"),
    ]),
    opt("dolphin_disable_copy_filter", "Image nette (retirer le flou TV)", true, &[
        ("enabled", "Oui (image nette)"), ("disabled", "Non (flou d'origine)"),
    ]),
    opt("dolphin_force_texture_filtering_mode", "Filtrage des textures", true, &[
        ("0", "Comme le jeu"), ("1", "Net (Nearest)"), ("2", "Lissé"),
    ]),
    opt("dolphin_shader_compilation_mode", "Préparation des effets graphiques", true, &[
        ("3", "Fluide (sans attendre)"), ("0", "Exacte (petites saccades)"), ("2", "Hybride (carte graphique puissante)"),
    ]),
    opt("dolphin_anti_aliasing", "Lissage des contours", true, &[("0", "Non"), ("1", "2x"), ("2", "4x")]),
    opt("dolphin_max_anisotropy", "Netteté des textures au loin", false, &[("0", "Origine"), ("2", "4x"), ("4", "16x")]),
    opt("dolphin_texture_cache_accuracy", "Précision du cache textures", false, &[
        ("128", "Équilibrée (défaut Dolphin)"), ("0", "Exacte"), ("512", "Rapide"),
    ]),
    opt("dolphin_efb_to_texture", "Copie EFB en mémoire vidéo (rapide)", false, &[
        ("enabled", "Activée (défaut Dolphin)"), ("disabled", "Désactivée (plus fidèle)"),
    ]),
    opt("dolphin_efb_emulate_format_changes", "Émuler les changements de format EFB", false, OFF_ON),
    opt("dolphin_efb_access_enable", "Accès CPU au framebuffer (effets / flou)", false, OFF_ON),
    opt("dolphin_skip_gc_bios", "Passer l'intro de la console", true, ON_OFF),
    opt("dolphin_widescreen_hack", "Forcer le 16:9", false, OFF_ON),
    opt("dolphin_fast_disc_speed", "Chargements accélérés", true, OFF_ON),
    ARROWS_STICK,
];

const MASTER_SYSTEM: &[CoreOption] = &[
    opt("genesis_plus_gx_region_detect", "Région", true, &[
        ("auto", "Auto"), ("pal", "Europe 50 Hz"), ("ntsc-u", "USA 60 Hz"), ("ntsc-j", "Japon 60 Hz"),
    ]),
    opt("genesis_plus_gx_ym2413", "Son FM (Master System japonaise)", true, &[
        ("auto", "Auto"), ("enabled", "Oui"), ("disabled", "Non"),
    ]),
    opt("genesis_plus_gx_left_border", "Masquer la bande de gauche", false, &[
        ("disabled", "Non"), ("left border", "Oui"), ("left & right borders", "Des deux côtés"),
    ]),
    opt("genesis_plus_gx_no_sprite_limit", "Supprimer le clignotement des sprites", false, OFF_ON),
];

const GAME_GEAR: &[CoreOption] = &[
    opt("genesis_plus_gx_lcd_filter", "Rémanence de l'écran LCD", false, OFF_ON),
    opt("genesis_plus_gx_gg_extra", "Écran étendu", false, OFF_ON),
    opt("genesis_plus_gx_no_sprite_limit", "Supprimer le clignotement des sprites", false, OFF_ON),
];

const MEGA_DRIVE: &[CoreOption] = &[
    opt("genesis_plus_gx_region_detect", "Région", true, &[
        ("auto", "Auto"), ("pal", "Europe 50 Hz"), ("ntsc-u", "USA 60 Hz"), ("ntsc-j", "Japon 60 Hz"),
    ]),
    opt("genesis_plus_gx_ym2612", "Puce sonore FM", false, &[
        ("mame (ym2612)", "Mega Drive 1"), ("mame (asic ym3438)", "Mega Drive 2"), ("nuked (ym2612)", "Ultra précise"),
    ]),
    opt("genesis_plus_gx_blargg_ntsc_filter", "Câble TV simulé", false, &[
        ("disabled", "Aucun"), ("composite", "Composite"), ("svideo", "S-Video"), ("rgb", "RGB"),
    ]),
    opt("genesis_plus_gx_overclock", "Vitesse du processeur", false, &[
        ("100", "Origine"), ("125", "125 %"), ("150", "150 %"), ("200", "200 %"),
    ]),
    opt("genesis_plus_gx_no_sprite_limit", "Supprimer le clignotement des sprites", false, OFF_ON),
];

const MEGA_CD: &[CoreOption] = &[
    opt("genesis_plus_gx_region_detect", "Région", true, &[
        ("auto", "Auto"), ("pal", "Europe 50 Hz"), ("ntsc-u", "USA 60 Hz"), ("ntsc-j", "Japon 60 Hz"),
    ]),
    opt("genesis_plus_gx_system_bram", "Mémoire de sauvegarde", true, &[
        ("per bios", "Partagée"), ("per game", "Une par jeu"),
    ]),
    opt("genesis_plus_gx_cd_latency", "Vitesse du lecteur CD", false, &[
        ("enabled", "Origine"), ("disabled", "Accélérée"),
    ]),
    opt("genesis_plus_gx_cd_precache", "Charger le CD en mémoire", true, OFF_ON),
    opt("genesis_plus_gx_cdda_volume", "Volume des musiques CD", false, &[
        ("100", "100 %"), ("75", "75 %"), ("50", "50 %"), ("25", "25 %"),
    ]),
];

const SEGA_32X: &[CoreOption] = &[
    opt("picodrive_region", "Région", true, &[
        ("Auto", "Auto"), ("Europe", "Europe"), ("US", "USA"), ("Japan NTSC", "Japon"),
    ]),
    opt("picodrive_renderer", "Rendu vidéo", false, &[("accurate", "Exact"), ("good", "Bon"), ("fast", "Rapide")]),
    opt("picodrive_input1", "Manette", false, &[("3 button pad", "3 boutons"), ("6 button pad", "6 boutons")]),
    opt("picodrive_overclk68k", "Accélérer le processeur", false, &[
        ("disabled", "Non"), ("+25%", "+25 %"), ("+50%", "+50 %"), ("+100%", "+100 %"),
    ]),
    opt("picodrive_audio_filter", "Adoucir le son", false, &[("disabled", "Non"), ("low-pass", "Oui")]),
];

const SATURN: &[CoreOption] = &[
    opt("yabause_addon_cartridge", "Cartouche mémoire", true, &[
        ("none", "Aucune"), ("1M_ram", "1 Mo"), ("4M_ram", "4 Mo"),
    ]),
    opt("yabause_force_hle_bios", "Jouer sans BIOS", true, OFF_ON),
    opt("yabause_frameskip", "Saut d'images", false, OFF_ON),
    opt("yabause_numthreads", "Cœurs du processeur utilisés", true, &[("4", "4"), ("2", "2"), ("8", "8")]),
];

const DREAMCAST: &[CoreOption] = &[
    opt("reicast_region", "Région", true, &[("Europe", "Europe"), ("USA", "USA"), ("Japan", "Japon")]),
    opt("reicast_internal_resolution", "Résolution interne", true, &[
        ("1280x960", "2x (720p+)"), ("640x480", "1x (Origine)"), ("1440x1080", "3x (1080p)"), ("1920x1440", "4x (1440p)"), ("2880x2160", "6x (4K)"),
    ]),
    opt("reicast_cable_type", "Câble", true, &[
        ("TV (Composite)", "Composite"), ("TV (RGB)", "RGB"), ("VGA", "VGA"),
    ]),
    opt("reicast_hle_bios", "Jouer sans BIOS", true, OFF_ON),
    opt("reicast_gdrom_fast_loading", "Chargements accélérés", false, OFF_ON),
    ARROWS_BOTH,
];

const PS1: &[CoreOption] = &[
    opt("pcsx_rearmed_neon_enhancement_enable", "Résolution doublée", false, OFF_ON),
    opt("pcsx_rearmed_dithering", "Tramage des couleurs", false, &[
        ("enabled", "Comme la console"), ("disabled", "Non"), ("force", "Toujours"),
    ]),
    opt("pcsx_rearmed_show_bios_bootlogo", "Logo PlayStation au démarrage", true, OFF_ON),
    opt("pcsx_rearmed_region", "Région", true, &[("auto", "Auto"), ("PAL", "Europe 50 Hz"), ("NTSC", "USA / Japon 60 Hz")]),
    opt("pcsx_rearmed_spu_reverb", "Réverbération", false, ON_OFF),
    opt("pcsx_rearmed_memcard2", "Carte mémoire 2", true, &[("shared", "Partagée"), ("serial", "Une par jeu"), ("none", "Aucune")]),
];

const PS2: &[CoreOption] = &[
    opt("pcsx2_upscale_multiplier", "Résolution interne", true, &[
        ("2x", "2x (720p+)"),
        ("1x (Native)", "1x (Origine)"),
        ("4x", "4x (1440p / 4K)"),
        ("8x", "8x (8K)"),
    ]),
    opt("pcsx2_renderer", "Rendu vidéo", true, &[
        ("OpenGL", "Carte graphique"),
        ("Software (SW)", "Processeur (exact, sans haute définition)"),
    ]),
    opt("pcsx2_vu_accurate_addsub", "Précision VU1 (calculs flottants)", false, ON_OFF),
    opt("pcsx2_blending_accuracy", "Précision du rendu et des effets", false, &[
        ("High", "Élevée"),
        ("Basic", "Basique (rapide)"),
        ("Medium", "Moyenne"),
        ("Full", "Complète"),
        ("Maximum", "Maximale"),
    ]),
    opt("pcsx2_hw_download_mode", "Synchronisation du framebuffer", false, &[
        ("Accurate", "Précise"),
        ("Disable Readbacks", "Sans lecture"),
        ("Unsynchronized", "Non synchronisée"),
    ]),
    opt("pcsx2_texture_filtering", "Filtrage des textures", false, &[
        ("Bilinear (PS2)", "PS2 d'origine"),
        ("Nearest", "Net (image nette)"),
        ("Bilinear (Forced)", "Lissé forcé"),
        ("Bilinear (Forced excluding sprite)", "Lissé (hors sprites)"),
    ]),
    // Remplace les correctifs propres à chaque jeu : à réserver aux jeux qui montrent des lignes.
    opt("pcsx2_enable_hw_hacks", "Effacer les lignes des menus (si le jeu en montre)", false, OFF_ON),
    opt("pcsx2_analog_mode1", "Manette en mode analogique au démarrage", true, ON_OFF),
    opt("pcsx2_analog_combo1", "Raccourci mode analogique", false, &[
        ("disabled", "Aucun"),
        ("L1 + R1 + Select", "L1 + R1 + Select"),
        ("L1 + R1 + Start", "L1 + R1 + Start"),
        ("L1 + R1 + L3 + R3", "L1 + R1 + L3 + R3"),
        ("L3 + R3", "L3 + R3"),
    ]),
    opt("pcsx2_hint_language_unlock", "Déverrouiller la langue système", true, ON_OFF),
    opt("pcsx2_fastboot", "Logo PlayStation 2 au démarrage", true, &[("enabled", "Non"), ("disabled", "Oui")]),
    opt("pcsx2_sw_renderer_threads", "Processeurs pour l'image", true, &[("4", "4"), ("2", "2"), ("3", "3"), ("6", "6"), ("8", "8")]),
    opt("pcsx2_ee_cycle_skip", "Allègement si le jeu rame", false, &[
        ("disabled", "Non"), ("Mild Underclock", "Léger"), ("Moderate Underclock", "Moyen"), ("Maximum Underclock", "Fort"),
    ]),
    opt("pcsx2_ee_cycle_rate", "Vitesse du processeur", false, &[
        ("100% (Normal Speed)", "Comme la console"), ("75% (Underclock)", "75 %"), ("50% (Underclock)", "50 %"),
        ("130% (Overclock)", "130 %"), ("180% (Overclock)", "180 %"),
    ]),
    opt("pcsx2_fastcdvd", "Chargements accélérés", true, OFF_ON),
    opt("pcsx2_deinterlace_mode", "Désentrelacement", false, &[
        ("Automatic", "Auto"), ("Off", "Non"), ("Bob TFF", "Fluide"), ("Blend TFF", "Fondu"), ("Weave TFF", "Net"),
    ]),
    opt("pcsx2_widescreen_hint", "Correctif 16:9 des jeux", true, &[("disabled", "Non"), ("enabled (16:9)", "Oui")]),
];

pub struct Engine {
    /// Nom du fichier, sans `_libretro`.
    pub file: &'static str,
    /// Libellé du choix proposé au joueur.
    pub label: &'static str,
    /// Nom court affiché dans la bibliothèque.
    pub badge: &'static str,
}

/// Moteur maison écrit en Rust (`native/moteur`).
pub const RUST_ENGINE: &str = "revolation";
/// Émulateur autonome Eden pour Nintendo Switch 1 (`cores/eden/`).
pub const EDEN_ENGINE: &str = "eden";
/// Lanceur autonome Eglantine pour Nintendo Switch 2 (`cores/eglantine/`).
pub const EGLANTINE_ENGINE: &str = "eglantine";
const OWN: Engine = Engine { file: RUST_ENGINE, label: "REVOLATION · Rust", badge: "REVOLATION RUST" };

/// Moteurs utilisables pour une console, le premier par défaut.
pub fn engines(id: &str) -> &'static [Engine] {
    match id {
        "gb" | "gbc" => &[
            Engine { file: "gambatte", label: "Gambatte · câble link", badge: "GAMBATTE" }, Engine { file: "sameboy", label: "SameBoy · précision", badge: "SAMEBOY" }, OWN,
        ],
        "nes" => &[Engine { file: "fceumm", label: "FCEUmm · compatibilité", badge: "FCEUMM" }, OWN],
        "sms" | "gg" => &[Engine { file: "genesis_plus_gx", label: "Genesis Plus GX · compatibilité", badge: "GENESIS PLUS GX" }, OWN],
        "md" | "mcd" => &[Engine { file: "genesis_plus_gx", label: "", badge: "GENESIS PLUS GX" }],
        "snes" => &[Engine { file: "snes9x", label: "", badge: "SNES9X" }],
        "gba" => &[Engine { file: "mgba", label: "", badge: "MGBA" }],
        "vb" => &[Engine { file: "mednafen_vb", label: "", badge: "MEDNAFEN VB" }],
        "n64" => &[
            Engine { file: "parallel_n64", label: "ParaLLEl · fidèle", badge: "PARALLEL N64" },
            Engine { file: "mupen64plus_next", label: "Mupen64Plus · haute définition", badge: "MUPEN64PLUS" },
        ],
        "gc" | "wii" => &[Engine { file: "dolphin", label: "", badge: "DOLPHIN" }],
        "ps3" => &[Engine { file: "rpcs3", label: "", badge: "RPCS3" }],
        "ps4" => &[Engine { file: "shadps4", label: "", badge: "SHADPS4" }],
        "switch" => &[Engine { file: EDEN_ENGINE, label: "", badge: "EDEN" }],
        "switch2" => &[Engine { file: EGLANTINE_ENGINE, label: "", badge: "EGLANTINE" }],
        "x360" => &[Engine { file: "xenia_edge", label: "", badge: "XENIA" }],
        "nds" => &[Engine { file: "melondsds", label: "", badge: "MELONDS" }],
        "3ds" => &[Engine { file: "azahar", label: "", badge: "AZAHAR" }],
        "32x" => &[Engine { file: "picodrive", label: "", badge: "PICODRIVE" }],
        "saturn" => &[Engine { file: "yabause", label: "", badge: "YABAUSE" }],
        "dc" => &[Engine { file: "flycast", label: "", badge: "FLYCAST" }],
        "ps1" => &[
            Engine { file: "pcsx_rearmed", label: "PCSX ReARMed · sans BIOS", badge: "PCSX REARMED" },
            Engine { file: "mednafen_psx", label: "Beetle PSX · précision (BIOS requis)", badge: "BEETLE PSX" },
        ],
        "ps2" => &[Engine { file: "pcsx2", label: "", badge: "PCSX2" }],
        "psp" => &[Engine { file: "ppsspp", label: "", badge: "PPSSPP" }],
        "psvita" => &[Engine { file: "vita3k", label: "", badge: "VITA3K" }],
        "xbox" => &[Engine { file: "xemu", label: "", badge: "XEMU" }],
        _ => &[],
    }
}

/// Options d'une console avec le moteur `engine`.
pub fn for_console(id: &str, engine: &str) -> &'static [CoreOption] {
    match (id, engine) {
        (_, RUST_ENGINE) => return &[],
        ("gb" | "gbc", "sameboy") => return SAMEBOY,
        ("n64", "mupen64plus_next") => return N64_HD,
        ("ps1", "mednafen_psx") => return BEETLE_PSX,
        _ => {}
    }
    match id {
        "gb" => GAMBATTE_GB,
        "gbc" => GAMBATTE_GBC,
        "nes" => NES,
        "snes" => SNES,
        "gba" => GBA,
        "vb" => VIRTUAL_BOY,
        "n64" => N64,
        "gc" => GAMECUBE,
        "wii" => WII,
        "ps3" => PS3,
        "ps4" => PS4,
        "switch" | "switch2" => SWITCH,
        "x360" => XBOX_360,
        "sms" => MASTER_SYSTEM,
        "gg" => GAME_GEAR,
        "md" => MEGA_DRIVE,
        "mcd" => MEGA_CD,
        "32x" => SEGA_32X,
        "saturn" => SATURN,
        "dc" => DREAMCAST,
        "ps1" => PS1,
        "ps2" => PS2,
        "psp" => PSP,
        "psvita" => PS_VITA,
        "nds" => NINTENDO_DS,
        "3ds" => NINTENDO_3DS,
        "xbox" => XBOX,
        _ => &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Chaque option affichée doit exister dans la DLL du cœur, avec toutes ses valeurs.
    #[test]
    fn options_exist_in_cores() {
        for (id, dll) in crate::config::CONSOLE_IDS.iter().flat_map(|id| engines(id).iter().map(move |e| (id, e.file))) {
            if dll == RUST_ENGINE || dll == EDEN_ENGINE || dll == EGLANTINE_ENGINE {
                continue;
            }
            let path = crate::platform::core_file(dll);
            let known = crate::core::libretro::declared_options(&path);
            if std::env::var_os("CORE_LOG").is_some() && dll.starts_with("pcsx") {
                eprintln!("{dll} {known:#?}");
            }
            let list = for_console(id, dll);
            assert!(!list.is_empty(), "{id}");
            let sent = crate::region::LANGUAGES.iter().filter_map(|l| crate::region::core_var(id, l.id)).filter(|(k, _)| !k.is_empty());
            for (key, value) in sent {
                match known.get(key) {
                    Some(v) => assert!(v.iter().any(|x| x == value), "{id}: langue {key}={value} ({v:?})"),
                    None => assert_eq!(*id, "nds", "{key}"), // melonDS DS ne l'annonce qu'avec un jeu
                }
            }
            for (key, value) in list.iter().filter(|o| o.key == LAYOUT_3DS).flat_map(|o| o.choices).flat_map(|c| engine_options(LAYOUT_3DS, c.0)) {
                assert!(known[key].contains(&value), "{key}={value}");
            }
            for o in list.iter().filter(|o| !o.key.starts_with("revo_") && (*id != "nds" || known.contains_key(o.key))) {
                let values = known.get(o.key).unwrap_or_else(|| panic!("{id}: option inconnue {}", o.key));
                for (v, _) in o.choices {
                    assert!(values.iter().any(|k| k == v), "{id}: {} n'accepte pas {v:?} ({values:?})", o.key);
                }
            }
        }
    }
}
