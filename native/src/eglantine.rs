//! Nintendo Switch (Eden) & Switch 2 (Eglantine) :
//! - Exécution Switch 1 via Eden (`cores/eden/`) et Switch 2 via Eglantine (`cores/eglantine/`)
//! - Installation de jeux (.nsp, .xci, .nup, .nro), mises à jour et DLC (.nsp / .nca)
//! - Import, migration depuis Lichii / Eglantine et synchronisation des clés / firmware Switch
//! - Synchronisation des réglages REVOLATION vers `user/config/sdl2-config.ini`
//! - Vérification et mise à jour automatique depuis Forgejo (Eden) et GitHub (Eglantine)

use crate::config::{bios_dir, console_bios_dir, console_params_dir, console_roms_dir, cores_dir};
use crate::n3ds::{Installed, Progress, CANCELLED};
use aes::cipher::{BlockDecrypt, KeyInit};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, Once};
use std::time::Duration;

const EDEN_RELEASES_LATEST_URL: &str = "https://git.eden-emu.dev/api/v1/repos/eden-emu/eden/releases/latest";
const EGLANTINE_RELEASES_LATEST_URL: &str = "https://api.github.com/repos/Eglantine-Community/Eglantine/releases/latest";
const CHUNK: usize = 1 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwitchEngine {
    Eden,
    Eglantine,
}

impl SwitchEngine {
    pub const ALL: [Self; 2] = [Self::Eden, Self::Eglantine];

    pub fn for_console(id: &str) -> Self {
        if id == "switch2" {
            Self::Eglantine
        } else {
            Self::Eden
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Eden => "Eden",
            Self::Eglantine => "Eglantine",
        }
    }

    pub fn console_label(self) -> &'static str {
        match self {
            Self::Eden => "Switch",
            Self::Eglantine => "Switch 2",
        }
    }

    pub fn dir_name(self) -> &'static str {
        match self {
            Self::Eden => "eden",
            Self::Eglantine => "eglantine",
        }
    }

    pub fn releases_url(self) -> &'static str {
        match self {
            Self::Eden => EDEN_RELEASES_LATEST_URL,
            Self::Eglantine => EGLANTINE_RELEASES_LATEST_URL,
        }
    }

    pub fn dir(self) -> PathBuf {
        cores_dir().join(self.dir_name())
    }

    pub fn user_dir(self) -> PathBuf {
        self.dir().join("user")
    }

    pub fn keys_dir(self) -> PathBuf {
        self.user_dir().join("keys")
    }

    pub fn nand_registered_dir(self) -> PathBuf {
        self.user_dir().join("nand/user/Contents/registered")
    }

    pub fn firmware_dir(self) -> PathBuf {
        self.user_dir().join("nand/system/Contents/registered")
    }

    pub fn log_path(self) -> PathBuf {
        self.user_dir().join(match self {
            Self::Eden => "log/eden_log.txt",
            Self::Eglantine => "log/eglantine_log.txt",
        })
    }
}

/// Dossier miroir dans `Parametres/Nintendo/Switch/eglantine/` pour conserver clés et firmware même en cas de réinstallation.
pub fn backup_params_dir() -> PathBuf {
    console_params_dir("switch").join("eglantine")
}

pub fn installed_runner(engine: SwitchEngine) -> Option<PathBuf> {
    let dir = engine.dir();
    let candidates: &[&str] = match engine {
        SwitchEngine::Eden => {
            #[cfg(windows)]
            { &["eden-cli.exe", "eden.exe"] }
            #[cfg(not(windows))]
            { &["eden-cli", "eden"] }
        }
        SwitchEngine::Eglantine => {
            #[cfg(windows)]
            { &["eden-cli.exe", "eglantine-cmd.exe", "eglantine.exe"] }
            #[cfg(not(windows))]
            { &["eden-cli", "eglantine-cmd", "eglantine"] }
        }
    };
    candidates.iter().map(|name| dir.join(name)).find(|p| p.is_file())
}

pub fn installed_version(engine: SwitchEngine) -> String {
    fs::read_to_string(engine.dir().join("version.txt"))
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

pub fn keys_ready() -> bool {
    migrate_legacy_lichii_once();
    SwitchEngine::Eden.keys_dir().join("prod.keys").is_file()
        || SwitchEngine::Eglantine.keys_dir().join("prod.keys").is_file()
        || backup_params_dir().join("keys/prod.keys").is_file()
}

pub fn title_keys_ready() -> bool {
    SwitchEngine::Eden.keys_dir().join("title.keys").is_file()
        || SwitchEngine::Eglantine.keys_dir().join("title.keys").is_file()
        || backup_params_dir().join("keys/title.keys").is_file()
}

pub fn firmware_count(engine: SwitchEngine) -> usize {
    migrate_legacy_lichii_once();
    [engine.firmware_dir(), backup_params_dir().join("nand/system/Contents/registered")]
        .into_iter()
        .filter_map(|d| fs::read_dir(d).ok())
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("nca")))
                .count()
        })
        .max()
        .unwrap_or(0)
}

fn copy_dir_missing(src: &Path, dst: &Path) {
    let Ok(rd) = fs::read_dir(src) else { return };
    for ent in rd.flatten() {
        let p = ent.path();
        let target = dst.join(ent.file_name());
        if p.is_dir() {
            copy_dir_missing(&p, &target);
        } else if p.is_file() && !target.exists() {
            if let Some(par) = target.parent() {
                let _ = fs::create_dir_all(par);
            }
            let _ = fs::copy(&p, &target);
        }
    }
}

/// Copie sans écraser clés, firmware, sauvegardes et contenus d'une ancienne installation Lichii vers Eglantine.
fn migrate_legacy_lichii_into(legacy_user: &Path, legacy_bak: &Path, new_user: &Path, new_bak: &Path) {
    if legacy_user.is_dir() {
        for sub in ["keys", "nand", "sdmc", "load", "amiibo", "play_time"] {
            let s = legacy_user.join(sub);
            if s.is_dir() {
                copy_dir_missing(&s, &new_user.join(sub));
            }
        }
    }
    if legacy_bak.is_dir() {
        copy_dir_missing(legacy_bak, new_bak);
    }
}

fn migrate_legacy_lichii_once() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let legacy_user = cores_dir().join("lichii/user");
        let legacy_bak = console_params_dir("switch").join("lichii");
        migrate_legacy_lichii_into(&legacy_user, &legacy_bak, &SwitchEngine::Eglantine.user_dir(), &backup_params_dir());
    });
}

fn migrate_switch1_to_eden_once() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let eden_dir = SwitchEngine::Eden.dir();
        if !eden_dir.is_dir() {
            return;
        }
        let egl_user = SwitchEngine::Eglantine.user_dir();
        let eden_user = SwitchEngine::Eden.user_dir();
        if egl_user.is_dir() {
            for sub in ["keys", "nand/system/Contents/registered", "nand/user/save", "nand/user/Contents/registered", "sdmc", "load", "amiibo"] {
                let s = egl_user.join(sub);
                if s.is_dir() {
                    copy_dir_missing(&s, &eden_user.join(sub));
                }
            }
        }
    });
}

fn copy_sync_pair(a: &Path, b: &Path) {
    let meta = |p: &Path| fs::metadata(p).ok().map(|m| (m.len(), m.modified().ok()));
    match (meta(a), meta(b)) {
        (Some(_), None) => {
            if let Some(p) = b.parent() {
                let _ = fs::create_dir_all(p);
            }
            let _ = fs::copy(a, b);
        }
        (None, Some(_)) => {
            if let Some(p) = a.parent() {
                let _ = fs::create_dir_all(p);
            }
            let _ = fs::copy(b, a);
        }
        (Some((la, Some(ta))), Some((lb, Some(tb)))) if la != lb || ta > tb => {
            let _ = fs::copy(a, b);
        }
        (Some((la, Some(ta))), Some((lb, Some(tb)))) if ta < tb && la != lb => {
            let _ = fs::copy(b, a);
        }
        _ => {}
    }
}

/// Synchronise `prod.keys`, `title.keys` et le firmware entre `Parametres/Nintendo/Switch/eglantine/`,
/// les dossiers `bios/` dédiés, `cores/eden/user/` et `cores/eglantine/user/`.
pub fn sync_system_files() {
    migrate_legacy_lichii_once();
    migrate_switch1_to_eden_once();
    for engine in SwitchEngine::ALL {
        let u = engine.user_dir();
        for rel in ["tas", "config", "nand/user/save", "nand/user/Contents/registered", "nand/system/Contents/registered", "sdmc", "cache/shader", "log", "keys"] {
            let _ = fs::create_dir_all(u.join(rel));
        }
    }
    for d in [
        console_bios_dir("switch").join("keys"),
        console_bios_dir("switch").join("firmware"),
        console_bios_dir("switch2").join("keys"),
        console_bios_dir("switch2").join("firmware"),
    ] {
        let _ = fs::create_dir_all(d);
    }

    let b_keys = backup_params_dir().join("keys");
    let _ = fs::create_dir_all(&b_keys);
    for engine in SwitchEngine::ALL {
        let u_keys = engine.keys_dir();
        let _ = fs::create_dir_all(&u_keys);
        for name in ["prod.keys", "title.keys", "title.keys_autogenerated"] {
            copy_sync_pair(&b_keys.join(name), &u_keys.join(name));
        }
    }

    // Récupère aussi les clés déposées manuellement dans `bios/` ou à la racine Switch / Switch 2.
    let key_candidates = [
        console_bios_dir("switch").join("keys"),
        console_bios_dir("switch"),
        console_bios_dir("switch2").join("keys"),
        console_bios_dir("switch2"),
        bios_dir().join("Switch"),
        bios_dir(),
        console_params_dir("switch"),
        console_params_dir("switch2"),
        console_params_dir("switch2").join("eglantine/keys"),
    ];
    for src_dir in &key_candidates {
        for name in ["prod.keys", "title.keys", "title.keys_autogenerated"] {
            let candidate = src_dir.join(name);
            if candidate.is_file() {
                copy_sync_pair(&candidate, &b_keys.join(name));
                for engine in SwitchEngine::ALL {
                    copy_sync_pair(&b_keys.join(name), &engine.keys_dir().join(name));
                }
            }
        }
    }

    let b_fw = backup_params_dir().join("nand/system/Contents/registered");
    let _ = fs::create_dir_all(&b_fw);
    let sync_nca_dir = |src: &Path, dst: &Path| {
        let Ok(rd) = fs::read_dir(src) else { return };
        for ent in rd.flatten() {
            let p = ent.path();
            if p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("nca")) {
                if let Some(fname) = p.file_name() {
                    let target = dst.join(fname);
                    if !target.exists() {
                        let _ = fs::copy(&p, &target);
                    }
                }
            }
        }
    };
    for engine in SwitchEngine::ALL {
        let u_fw = engine.firmware_dir();
        let _ = fs::create_dir_all(&u_fw);
        sync_nca_dir(&u_fw, &b_fw);
    }
    for src_dir in [
        console_bios_dir("switch").join("firmware"),
        console_bios_dir("switch"),
        console_bios_dir("switch2").join("firmware"),
        console_bios_dir("switch2"),
        console_params_dir("switch"),
        console_params_dir("switch2"),
        console_params_dir("switch2").join("eglantine/nand/system/Contents/registered"),
    ] {
        sync_nca_dir(&src_dir, &b_fw);
    }
    for engine in SwitchEngine::ALL {
        sync_nca_dir(&b_fw, &engine.firmware_dir());
        if engine.dir().is_dir() && !engine.user_dir().join("config/sdl2-config.ini").is_file() {
            sync_config_with_udp(engine, "french", true, "3", 80, None);
        }
    }
}

/// Dernière erreur critique enregistrée dans le journal d'Eden ou d'Eglantine.
pub fn last_log_error(engine: SwitchEngine) -> Option<String> {
    let txt = fs::read_to_string(engine.log_path()).ok()?;
    for line in txt.lines().rev() {
        if let Some(idx) = line.find("<Critical>").or_else(|| line.find("<Error>")) {
            let msg = line[idx..].splitn(3, ':').nth(2).unwrap_or(&line[idx..]).trim();
            if !msg.is_empty() {
                return Some(msg.chars().take(160).collect());
            }
        }
    }
    None
}

pub fn import_key_file(src: &Path, target_name: &str) -> Result<(), String> {
    if !src.is_file() {
        return Err("Le fichier sélectionné n'existe pas.".into());
    }
    let b_dst = backup_params_dir().join("keys").join(target_name);
    let mut destinations = vec![b_dst];
    for engine in SwitchEngine::ALL {
        destinations.push(engine.keys_dir().join(target_name));
    }
    for dst in &destinations {
        if let Some(par) = dst.parent() {
            fs::create_dir_all(par).map_err(|e| format!("Création dossier impossible : {e}"))?;
        }
        fs::copy(src, dst).map_err(|e| format!("Copie impossible : {e}"))?;
    }
    Ok(())
}

/// Importe un firmware Nintendo Switch depuis un dossier contenant des `.nca` ou une archive `.zip`.
pub fn import_firmware(path: &Path) -> Result<usize, String> {
    let b_fw = backup_params_dir().join("nand/system/Contents/registered");
    let count = import_firmware_into(path, &SwitchEngine::Eden.firmware_dir(), &b_fw)?;
    sync_system_files();
    Ok(count)
}

fn import_firmware_into(path: &Path, u_fw: &Path, b_fw: &Path) -> Result<usize, String> {
    fs::create_dir_all(u_fw).map_err(|e| format!("Création dossier firmware impossible : {e}"))?;
    fs::create_dir_all(b_fw).map_err(|e| format!("Création dossier sauvegarde impossible : {e}"))?;
    let mut count = 0usize;

    if path.is_dir() {
        fn walk_nca(cur: &Path, u_fw: &Path, b_fw: &Path, count: &mut usize) -> Result<(), String> {
            let Ok(rd) = fs::read_dir(cur) else { return Ok(()) };
            for ent in rd.flatten() {
                let p = ent.path();
                if p.is_dir() {
                    walk_nca(&p, u_fw, b_fw, count)?;
                } else if p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("nca")) {
                    if let Some(name) = p.file_name() {
                        fs::copy(&p, u_fw.join(name)).map_err(|e| format!("Copie .nca impossible : {e}"))?;
                        let _ = fs::copy(&p, b_fw.join(name));
                        *count += 1;
                    }
                }
            }
            Ok(())
        }
        walk_nca(path, u_fw, b_fw, &mut count)?;
    } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) {
        let file = File::open(path).map_err(|e| format!("Ouverture archive impossible : {e}"))?;
        let mut zip = zip::ZipArchive::new(file).map_err(|_| "Archive firmware .zip invalide.".to_string())?;
        for i in 0..zip.len() {
            let mut ent = zip.by_index(i).map_err(|e| format!("Archive abîmée : {e}"))?;
            if ent.is_dir() {
                continue;
            }
            let clean = ent.name().replace('\\', "/");
            if clean.split('/').any(|s| s == ".." || s.contains(':')) {
                continue;
            }
            let Some(fname) = Path::new(&clean).file_name().map(|s| s.to_os_string()) else { continue };
            if !fname.to_string_lossy().to_ascii_lowercase().ends_with(".nca") {
                continue;
            }
            let dst_u = u_fw.join(&fname);
            {
                let mut out = File::create(&dst_u).map_err(|e| format!("Écriture .nca impossible : {e}"))?;
                std::io::copy(&mut ent, &mut out).map_err(|e| format!("Extraction impossible : {e}"))?;
            }
            let _ = fs::copy(&dst_u, b_fw.join(&fname));
            count += 1;
        }
    } else if path.is_file() && path.extension().is_some_and(|e| e.eq_ignore_ascii_case("nca")) {
        if let Some(name) = path.file_name() {
            fs::copy(path, u_fw.join(name)).map_err(|e| format!("Copie .nca impossible : {e}"))?;
            let _ = fs::copy(path, b_fw.join(name));
            count += 1;
        }
    } else {
        return Err("Choisis un dossier de firmware (.nca), un fichier .nca ou une archive .zip.".into());
    }

    if count == 0 {
        return Err("Aucun fichier firmware (.nca) trouvé à cet emplacement.".into());
    }
    Ok(count)
}

/// Correspondance langue REVOLATION -> `Settings::Language` d'Eglantine (`settings_enums.h`).
fn eglantine_language_code(lang_id: &str) -> &'static str {
    match lang_id {
        "japanese" => "0",
        "english" => "1",
        "french" => "2",
        "german" => "3",
        "italian" => "4",
        "spanish" => "5",
        "portuguese" => "9",
        "russian" => "10",
        _ => "2",
    }
}

pub fn sync_config_with_udp(engine: SwitchEngine, language_id: &str, docked: bool, res_setup: &str, volume_pct: u8, udp_port: Option<u16>) {
    sync_config_with_options(engine, language_id, docked, res_setup, volume_pct, "", udp_port);
}

pub fn sync_config_with_options(
    engine: SwitchEngine,
    language_id: &str,
    docked: bool,
    res_setup: &str,
    volume_pct: u8,
    audio_device: &str,
    udp_port: Option<u16>,
) {
    let cfg_path = engine.user_dir().join("config/sdl2-config.ini");
    if let Some(par) = cfg_path.parent() {
        let _ = fs::create_dir_all(par);
    }
    let existing = fs::read_to_string(&cfg_path).unwrap_or_default();
    let vol_s = volume_pct.min(100).to_string();

    let mut sys_kvs = vec![
        ("language_index\\default", "false".into()),
        ("language_index", eglantine_language_code(language_id).into()),
        ("use_docked_mode\\default", "false".into()),
        ("use_docked_mode", if docked { "1" } else { "0" }.into()),
    ];
    let mut rnd_kvs = vec![
        ("backend\\default", "false".into()),
        ("backend", "1".into()), // Vulkan
        ("resolution_setup\\default", "false".into()),
        ("resolution_setup", res_setup.into()),
        ("fullscreen_mode\\default", "false".into()),
        ("fullscreen_mode", "0".into()),
        // Mailbox évite les blocages FIFO sur la fenêtre capturée tout en supprimant le tearing.
        ("use_vsync\\default", "false".into()),
        ("use_vsync", "1".into()),
        ("use_asynchronous_gpu_emulation\\default", "false".into()),
        ("use_asynchronous_gpu_emulation", "true".into()),
        ("use_asynchronous_shaders\\default", "false".into()),
        ("use_asynchronous_shaders", "true".into()),
        ("use_disk_shader_cache\\default", "false".into()),
        ("use_disk_shader_cache", "true".into()),
        ("scaling_filter\\default", "false".into()),
        ("scaling_filter", "5".into()), // ScaleForce
        ("anti_aliasing\\default", "false".into()),
        ("anti_aliasing", "0".into()),
    ];

    match engine {
        SwitchEngine::Eden => {
            rnd_kvs.push(("fast_gpu_time\\default", "false".into()));
            rnd_kvs.push(("fast_gpu_time", "1".into()));
        }
        SwitchEngine::Eglantine => {
            sys_kvs.push(("fast_gpu_time\\default", "false".into()));
            sys_kvs.push(("fast_gpu_time", "1".into()));
            // NVN (VTX-HLE) pour Switch 2.
            rnd_kvs.extend([
                ("graphics_path\\default", "false".into()),
                ("graphics_path", "0".into()),
                ("nx2_render_target\\default", "false".into()),
                ("nx2_render_target", "0".into()),
                ("gpu_accuracy\\default", "false".into()),
                ("gpu_accuracy", "0".into()),
                ("use_reactive_flushing\\default", "false".into()),
                ("use_reactive_flushing", "false".into()),
                ("astc_recompression\\default", "false".into()),
                ("astc_recompression", "2".into()), // Bc3
                ("vram_usage_mode\\default", "false".into()),
                ("vram_usage_mode", "0".into()), // Conservative
                ("nvn_in_pass_queries\\default", "false".into()),
                ("nvn_in_pass_queries", "true".into()),
                ("nvn_pipeline_library\\default", "false".into()),
                ("nvn_pipeline_library", "true".into()),
                ("nvn_sync_diet\\default", "false".into()),
                ("nvn_sync_diet", "true".into()),
            ]);
        }
    }

    let mut sections: Vec<(&str, Vec<(&str, String)>)> = vec![
        ("System", sys_kvs),
        ("Renderer", rnd_kvs),
        (
            "Audio",
            vec![
                ("volume\\default", "false".into()),
                ("volume", vol_s),
                (
                    "output_device\\default",
                    if audio_device.trim().is_empty() { "true" } else { "false" }.into(),
                ),
                (
                    "output_device",
                    if audio_device.trim().is_empty() {
                        "auto".into()
                    } else {
                        audio_device.trim().to_string()
                    },
                ),
            ],
        ),
    ];

    if let Some(port) = udp_port {
        let guid = "0000000000000000000000007f000001";
        let btn = |code: u32| format!("\"engine:cemuhookudp,guid:{guid},port:{port},pad:0,button:{code}\"");
        let stick = |ax: u8, ay: u8| format!("\"engine:cemuhookudp,guid:{guid},port:{port},pad:0,axis_x:{ax},axis_y:{ay}\"");
        sections.push((
            "Controls",
            vec![
                ("enable_udp_controller\\default", "false".into()),
                ("enable_udp_controller", "true".into()),
                ("udp_input_servers\\default", "false".into()),
                ("udp_input_servers", format!("127.0.0.1:{port}")),
                ("enable_joycon_driver\\default", "false".into()),
                ("enable_joycon_driver", "false".into()),
                ("player_0_connected\\default", "false".into()),
                ("player_0_connected", "true".into()),
                ("player_0_type\\default", "false".into()),
                ("player_0_type", "0".into()),
                ("player_0_profile_name\\default", "false".into()),
                ("player_0_profile_name", String::new()),
                ("player_0_button_a\\default", "false".into()),
                ("player_0_button_a", btn(8192)),
                ("player_0_button_b\\default", "false".into()),
                ("player_0_button_b", btn(16384)),
                ("player_0_button_x\\default", "false".into()),
                ("player_0_button_x", btn(4096)),
                ("player_0_button_y\\default", "false".into()),
                ("player_0_button_y", btn(32768)),
                ("player_0_button_lstick\\default", "false".into()),
                ("player_0_button_lstick", btn(2)),
                ("player_0_button_rstick\\default", "false".into()),
                ("player_0_button_rstick", btn(4)),
                ("player_0_button_l\\default", "false".into()),
                ("player_0_button_l", btn(1024)),
                ("player_0_button_r\\default", "false".into()),
                ("player_0_button_r", btn(2048)),
                ("player_0_button_zl\\default", "false".into()),
                ("player_0_button_zl", btn(256)),
                ("player_0_button_zr\\default", "false".into()),
                ("player_0_button_zr", btn(512)),
                ("player_0_button_plus\\default", "false".into()),
                ("player_0_button_plus", btn(8)),
                ("player_0_button_minus\\default", "false".into()),
                ("player_0_button_minus", btn(1)),
                ("player_0_button_dleft\\default", "false".into()),
                ("player_0_button_dleft", btn(128)),
                ("player_0_button_dup\\default", "false".into()),
                ("player_0_button_dup", btn(16)),
                ("player_0_button_dright\\default", "false".into()),
                ("player_0_button_dright", btn(32)),
                ("player_0_button_ddown\\default", "false".into()),
                ("player_0_button_ddown", btn(64)),
                ("player_0_lstick\\default", "false".into()),
                ("player_0_lstick", stick(0, 1)),
                ("player_0_rstick\\default", "false".into()),
                ("player_0_rstick", stick(2, 3)),
                ("player_1_connected\\default", "false".into()),
                ("player_1_connected", "false".into()),
            ],
        ));
    }

    let borrowed: Vec<(&str, Vec<(&str, &str)>)> = sections
        .iter()
        .map(|(sec, kvs)| (*sec, kvs.iter().map(|(k, v)| (*k, v.as_str())).collect()))
        .collect();
    let slices: Vec<(&str, &[(&str, &str)])> = borrowed.iter().map(|(sec, v)| (*sec, v.as_slice())).collect();
    let updated = patch_ini(&existing, &slices);
    let _ = fs::write(cfg_path, updated);
}

fn patch_ini(raw: &str, updates: &[(&str, &[(&str, &str)])]) -> String {
    let mut section_order: Vec<String> = Vec::new();
    let mut sections: HashMap<String, Vec<String>> = HashMap::new();
    let mut current = String::new();

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') && trimmed.len() >= 2 {
            current = trimmed[1..trimmed.len() - 1].to_string();
            if !sections.contains_key(&current) {
                section_order.push(current.clone());
                sections.insert(current.clone(), Vec::new());
            }
        } else {
            if !sections.contains_key(&current) {
                section_order.push(current.clone());
                sections.insert(current.clone(), Vec::new());
            }
            sections.get_mut(&current).unwrap().push(line.to_string());
        }
    }

    for &(sec_name, kvs) in updates {
        if !sections.contains_key(sec_name) {
            section_order.push(sec_name.to_string());
            sections.insert(sec_name.to_string(), Vec::new());
        }
        let lines = sections.get_mut(sec_name).unwrap();
        for &(key, val) in kvs {
            let formatted = format!("{key}={val}");
            if let Some(slot) = lines.iter_mut().find(|l| {
                l.split_once('=').is_some_and(|(k, _)| k.trim() == key)
            }) {
                *slot = formatted;
            } else {
                lines.push(formatted);
            }
        }
    }

    let mut out = String::new();
    for sec in section_order {
        let lines = &sections[&sec];
        if !sec.is_empty() {
            if !out.is_empty() && !out.ends_with("\n\n") {
                if !out.ends_with('\n') {
                    out.push('\n');
                }
                out.push('\n');
            }
            out.push('[');
            out.push_str(&sec);
            out.push_str("]\n");
        }
        for l in lines {
            if !l.trim().is_empty() {
                out.push_str(l);
                out.push('\n');
            }
        }
    }
    out
}

pub fn spawn_embedded_process(engine: SwitchEngine, rom: &Path) -> Result<Child, String> {
    let runner = installed_runner(engine).ok_or_else(|| {
        format!(
            "Moteur {} absent. Ouvre Paramètres > {} > BIOS / Mises à jour pour télécharger {}.",
            engine.label(),
            engine.console_label(),
            engine.label()
        )
    })?;
    sync_system_files();
    if !keys_ready() {
        return Err("Clés Switch absentes : importe ton fichier prod.keys dans Paramètres > Switch / Switch 2 > BIOS.".into());
    }
    let mut cmd = Command::new(&runner);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd.current_dir(engine.dir())
        .env("SDL_VIDEO_MINIMIZE_ON_FOCUS_LOSS", "0")
        .arg("-g")
        .arg(rom)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if engine == SwitchEngine::Eglantine {
        cmd.env("EDEN_NX2_HIDE_WINDOW", "2");
    }
    cmd.spawn().map_err(|e| format!("Démarrage d'{} impossible : {e}", engine.label()))
}

// ============================================================================
//  Installateur Switch / Switch 2 (Jeux .nsp/.xci/.nup, MAJ et DLC .nsp/.nca)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwitchPackageKind {
    Game,
    Update,
    Dlc,
}

struct PfsEntry {
    name: String,
    offset: u64,
    size: u64,
}

fn parse_pfs0(f: &mut File) -> Result<(u64, Vec<PfsEntry>), String> {
    let mut head = [0u8; 16];
    f.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    f.read_exact(&mut head).map_err(|e| format!("Lecture paquet impossible : {e}"))?;
    if &head[..4] != b"PFS0" {
        return Err("Format .nsp invalide (en-tête PFS0 absent).".into());
    }
    let count = u32::from_le_bytes(head[4..8].try_into().unwrap()) as usize;
    let str_size = u32::from_le_bytes(head[8..12].try_into().unwrap()) as usize;
    if count == 0 || count > 4096 || str_size > (2 << 20) {
        return Err("Table .nsp invalide ou corrompue.".into());
    }
    let mut table = vec![0u8; count * 24];
    f.read_exact(&mut table).map_err(|e| format!("Lecture table .nsp impossible : {e}"))?;
    let mut strs = vec![0u8; str_size];
    f.read_exact(&mut strs).map_err(|e| format!("Lecture noms .nsp impossible : {e}"))?;
    let data_base = 16u64 + (count as u64) * 24 + (str_size as u64);
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let e = &table[i * 24..(i + 1) * 24];
        let offset = u64::from_le_bytes(e[0..8].try_into().unwrap());
        let size = u64::from_le_bytes(e[8..16].try_into().unwrap());
        let str_off = u32::from_le_bytes(e[16..20].try_into().unwrap()) as usize;
        if str_off >= strs.len() {
            continue;
        }
        let end = strs[str_off..].iter().position(|&b| b == 0).map_or(strs.len(), |n| str_off + n);
        let name = String::from_utf8_lossy(&strs[str_off..end]).into_owned();
        out.push(PfsEntry { name, offset, size });
    }
    Ok((data_base, out))
}

fn title_kind_from_tid(tid: u64) -> SwitchPackageKind {
    match tid & 0xFFF {
        0x000 => SwitchPackageKind::Game,
        0x800 => SwitchPackageKind::Update,
        _ => SwitchPackageKind::Dlc,
    }
}

fn parse_tid_hex(s: &str) -> Option<u64> {
    let hex: String = s.chars().take_while(|c| c.is_ascii_hexdigit()).collect();
    if hex.len() >= 16 {
        u64::from_str_radix(&hex[..16], 16).ok()
    } else {
        None
    }
}

fn classify_nsp(f: &mut File, data_base: u64, entries: &[PfsEntry], path: &Path) -> SwitchPackageKind {
    for ent in entries {
        if ent.name.to_ascii_lowercase().ends_with(".cnmt.xml") && ent.size < 65_536 {
            let mut buf = vec![0u8; ent.size as usize];
            if f.seek(SeekFrom::Start(data_base + ent.offset)).is_ok() && f.read_exact(&mut buf).is_ok() {
                let xml = String::from_utf8_lossy(&buf);
                if xml.contains("<Type>Patch</Type>") {
                    return SwitchPackageKind::Update;
                }
                if xml.contains("<Type>AddOnContent</Type>") {
                    return SwitchPackageKind::Dlc;
                }
                if xml.contains("<Type>Application</Type>") {
                    return SwitchPackageKind::Game;
                }
            }
        }
    }
    for ent in entries {
        if ent.name.to_ascii_lowercase().ends_with(".tik") {
            if let Some(tid) = parse_tid_hex(&ent.name) {
                return title_kind_from_tid(tid);
            }
        }
    }
    if let Some(stem) = path.file_name().and_then(|s| s.to_str()) {
        let up = stem.to_ascii_uppercase();
        for tok in up.split(['[', ']', '(', ')', ' ', '_', '-']) {
            if tok.len() == 16 && tok.starts_with("0100") && tok.chars().all(|c| c.is_ascii_hexdigit()) {
                if let Some(tid) = parse_tid_hex(tok) {
                    return title_kind_from_tid(tid);
                }
            }
        }
        if up.contains("[UPD]") || up.contains("UPDATE") {
            return SwitchPackageKind::Update;
        }
        if up.contains("[DLC]") {
            return SwitchPackageKind::Dlc;
        }
    }
    SwitchPackageKind::Game
}

fn load_titlekeks(keys_dirs: &[&Path]) -> HashMap<u8, [u8; 16]> {
    let mut map = HashMap::new();
    for &dir in keys_dirs {
        let Ok(txt) = fs::read_to_string(dir.join("prod.keys")) else { continue };
        for line in txt.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let k = k.trim().to_ascii_lowercase();
            let Some(rev_hex) = k.strip_prefix("titlekek_") else { continue };
            let Ok(rev) = u8::from_str_radix(rev_hex, 16) else { continue };
            let hex: String = v.chars().filter(|c| !c.is_whitespace()).collect();
            if hex.len() == 32 {
                if let Ok(val) = u128::from_str_radix(&hex, 16) {
                    map.insert(rev, val.to_be_bytes());
                }
            }
        }
    }
    map
}

fn hex_16_bytes(hex32: &str) -> Option<[u8; 16]> {
    if hex32.len() < 32 || !hex32[..32].chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = [0u8; 16];
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = u8::from_str_radix(&hex32[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

fn bytes_to_hex(b: &[u8]) -> String {
    let mut s = String::with_capacity(b.len() * 2);
    for &x in b {
        use std::fmt::Write as _;
        let _ = write!(&mut s, "{x:02x}");
    }
    s
}

/// Chemin relatif attendu par `RegisteredCache::GetRelativePathFromNcaID` dans Eglantine (`000000XX/<id>.nca`).
fn registered_rel_path(nca_id: &[u8; 16], is_cnmt: bool) -> PathBuf {
    let h = Sha256::digest(nca_id);
    let sub = format!("000000{:02X}", h[0]);
    let name = if is_cnmt {
        format!("{}.cnmt.nca", bytes_to_hex(nca_id))
    } else {
        format!("{}.nca", bytes_to_hex(nca_id))
    };
    PathBuf::from(sub).join(name)
}

fn copy_stream(src: &mut File, len: u64, dest: &Path, p: &Progress) -> Result<(), String> {
    if let Some(par) = dest.parent() {
        fs::create_dir_all(par).map_err(|e| format!("Création dossier impossible : {e}"))?;
    }
    let mut tmp_name = dest.file_name().unwrap_or_default().to_os_string();
    tmp_name.push(".part");
    let tmp = dest.with_file_name(tmp_name);
    let write_res = File::create(&tmp)
        .map_err(|e| format!("Écriture impossible : {e}"))
        .and_then(|f| {
            let mut out = BufWriter::with_capacity(CHUNK, f);
            let mut buf = vec![0u8; CHUNK];
            let mut left = len;
            while left > 0 {
                let n = left.min(CHUNK as u64) as usize;
                src.read_exact(&mut buf[..n]).map_err(|e| format!("Lecture impossible : {e}"))?;
                out.write_all(&buf[..n]).map_err(|e| format!("Écriture impossible : {e}"))?;
                left -= n as u64;
                p.done.fetch_add(n as u64, Ordering::Relaxed);
                if p.cancel.load(Ordering::Relaxed) {
                    return Err(CANCELLED.into());
                }
            }
            out.flush().map_err(|e| format!("Écriture impossible : {e}"))
        });
    let fin = write_res.and_then(|_| fs::rename(&tmp, dest).map_err(|e| format!("Finalisation impossible : {e}")));
    if fin.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    fin
}

fn append_ticket_key(tik: &[u8], titlekeks: &HashMap<u8, [u8; 16]>, title_keys_file: &Path) {
    if tik.len() < 0x2C0 || tik[0x1C1] != 0 {
        return;
    }
    let key_gen = tik[0x2C0.min(tik.len() - 1)];
    let rev = tik[0x285].max(key_gen).saturating_sub(1);
    let Some(tkek) = titlekeks.get(&rev).or_else(|| titlekeks.get(&0)) else { return };
    let mut enc_tkey: [u8; 16] = tik[0x180..0x190].try_into().unwrap();
    if enc_tkey == [0u8; 16] {
        return;
    }
    let Ok(cipher) = aes::Aes128::new_from_slice(tkek) else { return };
    cipher.decrypt_block(aes::Block::from_mut_slice(&mut enc_tkey));
    let rights_hex = bytes_to_hex(&tik[0x2A0..0x2B0]);
    if rights_hex.chars().all(|c| c == '0') {
        return;
    }
    let key_hex = bytes_to_hex(&enc_tkey);
    let existing = fs::read_to_string(title_keys_file).unwrap_or_default();
    if existing.lines().any(|l| l.starts_with(&rights_hex)) {
        return;
    }
    if let Some(par) = title_keys_file.parent() {
        let _ = fs::create_dir_all(par);
    }
    let mut line = format!("{rights_hex}={key_hex}\n");
    if !existing.is_empty() && !existing.ends_with('\n') {
        line.insert(0, '\n');
    }
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(title_keys_file) {
        let _ = f.write_all(line.as_bytes());
    }
}

/// Installe un jeu Switch/Switch 2 (.nsp, .xci, .nup, .nro), une MAJ ou un DLC (.nsp/.nca) dans Eden/Eglantine ou la bibliothèque.
pub fn install(src: &Path, target_console: &str, p: &Progress) -> Result<Installed, String> {
    let engine = SwitchEngine::for_console(target_console);
    install_into(
        src,
        &console_roms_dir(target_console),
        &engine.nand_registered_dir(),
        &engine.keys_dir(),
        &backup_params_dir().join("keys"),
        p,
    )
}

fn install_into(
    src: &Path,
    games_dir: &Path,
    registered_dir: &Path,
    u_keys_dir: &Path,
    b_keys_dir: &Path,
    p: &Progress,
) -> Result<Installed, String> {
    let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    if ext == "nca" {
        let mut f = File::open(src).map_err(|e| format!("Lecture .nca impossible : {e}"))?;
        let size = f.metadata().map_err(|e| e.to_string())?.len();
        p.total.store(size, Ordering::Relaxed);
        let mut first_mb = vec![0u8; size.min(1 << 20) as usize];
        f.read_exact(&mut first_mb).map_err(|e| format!("Lecture .nca impossible : {e}"))?;
        let nca_id: [u8; 16] = Sha256::digest(&first_mb)[..16].try_into().unwrap();
        let is_cnmt = src.file_name().and_then(|s| s.to_str()).is_some_and(|n| n.to_ascii_lowercase().ends_with(".cnmt.nca"));
        let dest = registered_dir.join(registered_rel_path(&nca_id, is_cnmt));
        f.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
        copy_stream(&mut f, size, &dest, p)?;
        return Ok(Installed::Extra);
    }

    if ext == "nsp" {
        let mut f = File::open(src).map_err(|e| format!("Lecture .nsp impossible : {e}"))?;
        if let Ok((data_base, entries)) = parse_pfs0(&mut f) {
            let kind = classify_nsp(&mut f, data_base, &entries, src);
            if kind != SwitchPackageKind::Game {
                let nca_entries: Vec<&PfsEntry> = entries.iter().filter(|e| e.name.to_ascii_lowercase().ends_with(".nca")).collect();
                if !nca_entries.is_empty() {
                    let total: u64 = nca_entries.iter().map(|e| e.size).sum();
                    p.total.store(total, Ordering::Relaxed);
                    let titlekeks = load_titlekeks(&[u_keys_dir, b_keys_dir]);
                    let auto_keys = u_keys_dir.join("title.keys_autogenerated");
                    for tik in entries.iter().filter(|e| e.name.to_ascii_lowercase().ends_with(".tik") && e.size <= 4096) {
                        let mut buf = vec![0u8; tik.size as usize];
                        if f.seek(SeekFrom::Start(data_base + tik.offset)).is_ok() && f.read_exact(&mut buf).is_ok() {
                            append_ticket_key(&buf, &titlekeks, &auto_keys);
                        }
                    }
                    for ent in nca_entries {
                        let low = ent.name.to_ascii_lowercase();
                        let is_cnmt = low.ends_with(".cnmt.nca");
                        let nca_id = if let Some(id) = hex_16_bytes(&low) {
                            id
                        } else {
                            f.seek(SeekFrom::Start(data_base + ent.offset)).map_err(|e| e.to_string())?;
                            let mut first = vec![0u8; ent.size.min(1 << 20) as usize];
                            f.read_exact(&mut first).map_err(|e| e.to_string())?;
                            Sha256::digest(&first)[..16].try_into().unwrap()
                        };
                        let dest = registered_dir.join(registered_rel_path(&nca_id, is_cnmt));
                        f.seek(SeekFrom::Start(data_base + ent.offset)).map_err(|e| e.to_string())?;
                        copy_stream(&mut f, ent.size, &dest, p)?;
                    }
                    return Ok(if kind == SwitchPackageKind::Update { Installed::Update } else { Installed::Extra });
                }
            }
        }
    }

    if matches!(ext.as_str(), "nsp" | "xci" | "nup" | "nro" | "nso") {
        let fname = src.file_name().ok_or("Nom de fichier invalide.")?;
        let dest = games_dir.join(fname);
        if src != dest && !dest.exists() {
            let size = fs::metadata(src).map_err(|e| e.to_string())?.len();
            p.total.store(size, Ordering::Relaxed);
            if size > (32 << 20) && fs::create_dir_all(games_dir).is_ok() && fs::hard_link(src, &dest).is_ok() {
                p.done.store(size, Ordering::Relaxed);
            } else {
                let mut f = File::open(src).map_err(|e| format!("Lecture impossible : {e}"))?;
                copy_stream(&mut f, size, &dest, p)?;
            }
        }
        return Ok(Installed::Game(dest));
    }

    Err("Format Switch non pris en charge (utilise .nsp, .xci, .nup, .nro ou .nca).".into())
}

pub struct Installer {
    pub progress: Arc<Progress>,
    results: std::sync::mpsc::Receiver<(PathBuf, Result<Installed, String>)>,
}

impl Installer {
    pub fn start(files: Vec<PathBuf>, target_console: &'static str) -> Self {
        let progress = Arc::new(Progress::default());
        let (tx, results) = std::sync::mpsc::channel();
        let p = progress.clone();
        std::thread::spawn(move || {
            sync_system_files();
            let count = files.len();
            for (i, file) in files.into_iter().enumerate() {
                if p.cancel.load(Ordering::Relaxed) {
                    break;
                }
                let name = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                let rank = if count > 1 { format!(" ({}/{count})", i + 1) } else { String::new() };
                p.done.store(0, Ordering::Relaxed);
                p.total.store(0, Ordering::Relaxed);
                *p.label.lock().unwrap() = format!("Switch{rank} : {name}");
                let res = install(&file, target_console, &p);
                let _ = tx.send((file, res));
            }
        });
        Self { progress, results }
    }

    pub fn poll(&self) -> (Vec<(PathBuf, Result<Installed, String>)>, bool) {
        let mut out = Vec::new();
        loop {
            match self.results.try_recv() {
                Ok(r) => out.push(r),
                Err(e) => return (out, e == std::sync::mpsc::TryRecvError::Disconnected),
            }
        }
    }
}

// ============================================================================
//  Mise à jour automatique Switch (Eden via git.eden-emu.dev) & Switch 2 (Eglantine via GitHub)
// ============================================================================

#[derive(Clone, Debug, PartialEq)]
pub struct ReleaseInfo {
    pub tag: String,
    pub name: String,
    pub zip_url: String,
    pub pgo_zip_url: String,
    pub size: u64,
    pub pgo_size: u64,
}

#[derive(Clone, PartialEq)]
pub enum UpdateState {
    Idle,
    Checking,
    Available(ReleaseInfo),
    UpToDate(String),
    Downloading(f32, String),
    Done(String),
    Failed(String),
}

pub fn check_update(engine: SwitchEngine, repaint: impl Fn() + Send + 'static) -> Arc<Mutex<UpdateState>> {
    let state = Arc::new(Mutex::new(UpdateState::Checking));
    let shared = Arc::clone(&state);
    std::thread::spawn(move || {
        let res = fetch_latest_release(engine);
        *shared.lock().unwrap() = match res {
            Ok(info) => {
                let cur = installed_version(engine);
                if installed_runner(engine).is_some() && !cur.is_empty() && cur == info.tag {
                    UpdateState::UpToDate(cur)
                } else {
                    UpdateState::Available(info)
                }
            }
            Err(e) => UpdateState::Failed(e),
        };
        repaint();
    });
    state
}

fn parse_release_json(engine: SwitchEngine, v: &Value) -> Result<ReleaseInfo, String> {
    let tag = v["tag_name"].as_str().unwrap_or_default().to_string();
    let name = v["name"].as_str().unwrap_or(&tag).to_string();
    let mut zip_url = String::new();
    let mut msvc_zip_url = String::new();
    let mut pgo_zip_url = String::new();
    let mut size = 0u64;
    let mut msvc_size = 0u64;
    let mut pgo_size = 0u64;
    if let Some(assets) = v["assets"].as_array() {
        for a in assets {
            let aname = a["name"].as_str().unwrap_or_default().to_ascii_lowercase();
            let url = a["browser_download_url"].as_str().unwrap_or_default();
            let sz = a["size"].as_u64().unwrap_or(0);
            if !aname.contains("windows") || !aname.ends_with(".zip") || aname.contains("arm64") || aname.contains("rog-ally") {
                continue;
            }
            if aname.contains("pgo") {
                if pgo_zip_url.is_empty() || aname.contains("amd64") {
                    pgo_zip_url = url.to_string();
                    pgo_size = sz;
                }
            } else if aname.contains("msvc") {
                msvc_zip_url = url.to_string();
                msvc_size = sz;
            } else if zip_url.is_empty() || aname.contains("amd64") {
                zip_url = url.to_string();
                size = sz;
            }
        }
    }
    if !msvc_zip_url.is_empty() {
        zip_url = msvc_zip_url;
        size = msvc_size;
    }
    if zip_url.is_empty() && pgo_zip_url.is_empty() {
        return Err(format!("Aucune version Windows (.zip) trouvée dans la dernière release d'{}.", engine.label()));
    }
    if zip_url.is_empty() {
        zip_url = pgo_zip_url.clone();
        size = pgo_size;
    }
    Ok(ReleaseInfo { tag, name, zip_url, pgo_zip_url, size, pgo_size })
}

fn fetch_latest_release(engine: SwitchEngine) -> Result<ReleaseInfo, String> {
    let agent = crate::platform::https_agent(Duration::from_secs(12), Duration::from_secs(20))?;
    let resp = agent
        .get(engine.releases_url())
        .set("Accept", "application/json")
        .call()
        .map_err(|_| format!("Impossible de contacter le serveur de mise à jour pour {}.", engine.label()))?;
    let v: Value = serde_json::from_reader(resp.into_reader()).map_err(|e| format!("Réponse de mise à jour invalide : {e}"))?;
    parse_release_json(engine, &v)
}

pub fn install_update(
    engine: SwitchEngine,
    url: String,
    tag: String,
    total_hint: u64,
    repaint: impl Fn() + Send + 'static,
) -> Arc<Mutex<UpdateState>> {
    let state = Arc::new(Mutex::new(UpdateState::Downloading(0.0, format!("Téléchargement d'{}…", engine.label()))));
    let shared = Arc::clone(&state);
    std::thread::spawn(move || {
        let r = run_install_update(engine, &url, &tag, total_hint, &|frac, msg| {
            *shared.lock().unwrap() = UpdateState::Downloading(frac, msg);
            repaint();
        });
        *shared.lock().unwrap() = match r {
            Ok(()) => UpdateState::Done(tag),
            Err(e) => UpdateState::Failed(e),
        };
        repaint();
    });
    state
}

fn run_install_update(
    engine: SwitchEngine,
    url: &str,
    tag: &str,
    total_hint: u64,
    progress: &dyn Fn(f32, String),
) -> Result<(), String> {
    let dir = engine.dir();
    let label = engine.label();
    fs::create_dir_all(&dir).map_err(|e| format!("Création dossier {label} impossible : {e}"))?;
    let zip_tmp = dir.join(format!("{}_update.zip.part", engine.dir_name()));
    let agent = crate::platform::https_agent(Duration::from_secs(15), Duration::from_secs(60))?;
    let resp = agent.get(url).call().map_err(|_| format!("Téléchargement d'{label} interrompu."))?;
    let header_len = resp.header("Content-Length").and_then(|s| s.parse::<u64>().ok());
    let has_len = total_hint > 0 || header_len.is_some();
    let content_len = header_len.unwrap_or(total_hint).max(1);
    let mut reader = resp.into_reader();
    {
        let mut out = BufWriter::with_capacity(CHUNK, File::create(&zip_tmp).map_err(|e| e.to_string())?);
        let mut buf = vec![0u8; 1 << 17];
        let mut done = 0u64;
        loop {
            let n = reader.read(&mut buf).map_err(|_| "Connexion coupée pendant le téléchargement.".to_string())?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n]).map_err(|e| format!("Écriture disque impossible : {e}"))?;
            done += n as u64;
            let frac = if has_len {
                (done as f32 / content_len as f32).min(0.95)
            } else {
                0.5
            };
            progress(frac, format!("Téléchargement d'{label} ({} Mo)…", done >> 20));
        }
        out.flush().map_err(|e| e.to_string())?;
    }
    progress(0.96, "Extraction et préservation des sauvegardes…".into());
    extract_update_zip(&zip_tmp, &dir, tag, label)?;
    let _ = fs::remove_file(&zip_tmp);
    sync_system_files();
    progress(1.0, format!("{label} {tag} prêt !"));
    Ok(())
}

/// Extrait une archive Eden / Eglantine dans `dest` en préservant `user/` et un fichier `nx2_switches.txt` déjà présent.
fn extract_update_zip(zip_path: &Path, dest: &Path, tag: &str, label: &str) -> Result<(), String> {
    let mut zip = zip::ZipArchive::new(File::open(zip_path).map_err(|e| e.to_string())?)
        .map_err(|_| format!("Archive {label} téléchargée invalide."))?;
    let mut top_roots: HashSet<String> = HashSet::new();
    for i in 0..zip.len() {
        if let Ok(ent) = zip.by_index(i) {
            let clean = ent.name().replace('\\', "/");
            if let Some(first) = clean.split('/').find(|s| !s.is_empty()) {
                top_roots.insert(first.to_string());
                if top_roots.len() > 1 {
                    break;
                }
            }
        }
    }
    let strip_prefix = if top_roots.len() == 1 {
        let only = top_roots.into_iter().next().unwrap();
        let has_slash = (0..zip.len()).any(|i| zip.by_index(i).is_ok_and(|e| e.name().replace('\\', "/").starts_with(&format!("{only}/"))));
        has_slash.then_some(only)
    } else {
        None
    };

    for i in 0..zip.len() {
        let mut ent = zip.by_index(i).map_err(|e| format!("Extraction abîmée : {e}"))?;
        if ent.is_dir() {
            continue;
        }
        let clean = ent.name().replace('\\', "/");
        if clean.split('/').any(|s| s == ".." || s.contains(':')) {
            continue;
        }
        let rel = if let Some(pref) = &strip_prefix {
            clean.strip_prefix(&format!("{pref}/")).unwrap_or(clean.as_str())
        } else {
            clean.as_str()
        };
        if rel.is_empty() || rel.eq_ignore_ascii_case("user") || rel.to_ascii_lowercase().starts_with("user/") {
            continue;
        }
        let out_path = dest.join(rel);
        if rel.eq_ignore_ascii_case("nx2_switches.txt") && out_path.exists() {
            continue;
        }
        if let Some(par) = out_path.parent() {
            fs::create_dir_all(par).map_err(|e| e.to_string())?;
        }
        let mut out = File::create(&out_path).map_err(|e| format!("Mise à jour impossible (ferme {label} s'il tourne) : {e}"))?;
        std::io::copy(&mut ent, &mut out).map_err(|e| format!("Extraction impossible : {e}"))?;
    }
    fs::write(dest.join("version.txt"), tag).map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("revo_eglantine_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn make_nsp(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut str_tbl = Vec::new();
        let mut offs = Vec::with_capacity(entries.len());
        for (name, _) in entries {
            offs.push(str_tbl.len() as u32);
            str_tbl.extend_from_slice(name.as_bytes());
            str_tbl.push(0);
        }
        while str_tbl.len() % 16 != 0 {
            str_tbl.push(0);
        }
        let mut out = Vec::new();
        out.extend_from_slice(b"PFS0");
        out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
        out.extend_from_slice(&(str_tbl.len() as u32).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        let mut cursor = 0u64;
        for (i, (_, data)) in entries.iter().enumerate() {
            out.extend_from_slice(&cursor.to_le_bytes());
            out.extend_from_slice(&(data.len() as u64).to_le_bytes());
            out.extend_from_slice(&offs[i].to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            cursor += data.len() as u64;
        }
        out.extend_from_slice(&str_tbl);
        for (_, data) in entries {
            out.extend_from_slice(data);
        }
        out
    }

    #[test]
    fn ini_sync_preserves_controls_and_updates_settings() {
        let orig = "[Controls]\nplayer_0_button_a=code:75\n\n[Renderer]\nresolution_setup=3\n";
        let out = patch_ini(
            orig,
            &[
                ("System", &[("language_index", "2"), ("use_docked_mode", "1")]),
                ("Renderer", &[("backend", "1"), ("graphics_path", "0"), ("resolution_setup", "6"), ("use_vsync", "1")]),
            ],
        );
        assert!(out.contains("[Controls]\nplayer_0_button_a=code:75"));
        assert!(out.contains("resolution_setup=6"));
        assert!(out.contains("graphics_path=0"));
        assert!(out.contains("use_vsync=1"));
        assert!(out.contains("backend=1"));
        assert!(!out.contains("resolution_setup=3"));
        assert!(out.contains("[System]\nlanguage_index=2\nuse_docked_mode=1"));
        assert_eq!(eglantine_language_code("portuguese"), "9");
        assert_eq!(eglantine_language_code("russian"), "10");
    }

    #[test]
    fn switch_nsp_update_and_base_game_install_cleanly() {
        let dir = temp("nsp");
        let (games, reg, u_keys, b_keys) = (dir.join("roms"), dir.join("reg"), dir.join("uk"), dir.join("bk"));
        let nca_id = [0xABu8; 16];
        let nca_name = format!("{}.nca", bytes_to_hex(&nca_id));
        let upd_nsp = dir.join("Zelda_Update.nsp");
        fs::write(
            &upd_nsp,
            make_nsp(&[
                (&nca_name, b"NCA3_UPDATE_DATA"),
                ("meta.cnmt.xml", b"<ContentMeta><Type>Patch</Type></ContentMeta>"),
                ("01000000000018000000000000000001.tik", &vec![0u8; 0x300]),
            ]),
        )
        .unwrap();
        let res = install_into(&upd_nsp, &games, &reg, &u_keys, &b_keys, &Progress::default()).unwrap();
        assert_eq!(res, Installed::Update);
        let expected_nca = reg.join(registered_rel_path(&nca_id, false));
        assert_eq!(fs::read(expected_nca).unwrap(), b"NCA3_UPDATE_DATA");

        let base_nsp = dir.join("Mario_Base [01006A800016E000].nsp");
        fs::write(&base_nsp, make_nsp(&[("game.nca", b"GAME")])).unwrap();
        let res_g = install_into(&base_nsp, &games, &reg, &u_keys, &b_keys, &Progress::default()).unwrap();
        assert_eq!(res_g, Installed::Game(games.join("Mario_Base [01006A800016E000].nsp")));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn update_zip_preserves_user_keys_and_custom_switches() {
        let dir = temp("upd_zip");
        let egl = dir.join("eglantine");
        fs::create_dir_all(egl.join("user/keys")).unwrap();
        fs::write(egl.join("user/keys/prod.keys"), "KEEP_ME").unwrap();
        fs::write(egl.join("nx2_switches.txt"), "CUSTOM_SWITCH=1").unwrap();

        let zpath = dir.join("release.zip");
        {
            let mut z = zip::ZipWriter::new(File::create(&zpath).unwrap());
            let opts = zip::write::SimpleFileOptions::default();
            z.start_file("eden-cli.exe", opts).unwrap();
            z.write_all(b"NEW_EXE").unwrap();
            z.start_file("nx2_switches.txt", opts).unwrap();
            z.write_all(b"DEFAULT").unwrap();
            z.start_file("user/keys/prod.keys", opts).unwrap();
            z.write_all(b"OVERWRITE").unwrap();
            z.finish().unwrap();
        }
        extract_update_zip(&zpath, &egl, "v1.2.1", "Eglantine").unwrap();
        assert_eq!(fs::read_to_string(egl.join("eden-cli.exe")).unwrap(), "NEW_EXE");
        assert_eq!(fs::read_to_string(egl.join("version.txt")).unwrap(), "v1.2.1");
        assert_eq!(fs::read_to_string(egl.join("user/keys/prod.keys")).unwrap(), "KEEP_ME");
        assert_eq!(fs::read_to_string(egl.join("nx2_switches.txt")).unwrap(), "CUSTOM_SWITCH=1");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn switch1_routes_to_eden_and_parses_windows_amd64_releases() {
        assert_eq!(SwitchEngine::for_console("switch"), SwitchEngine::Eden);
        assert_eq!(SwitchEngine::for_console("switch2"), SwitchEngine::Eglantine);
        assert!(SwitchEngine::Eden.log_path().ends_with("eden_log.txt"));
        assert!(SwitchEngine::Eglantine.log_path().ends_with("eglantine_log.txt"));

        let v: Value = serde_json::json!({
            "tag_name": "v0.2.1",
            "name": "Eden v0.2.1",
            "assets": [
                {"name": "Eden-Windows-v0.2.1-arm64-clang-pgo.zip", "size": 0, "browser_download_url": "https://example.invalid/arm64-pgo.zip"},
                {"name": "Eden-Windows-v0.2.1-rog-ally-clang-pgo.zip", "size": 0, "browser_download_url": "https://example.invalid/rog-pgo.zip"},
                {"name": "Eden-Windows-v0.2.1-amd64-clang-pgo.zip", "size": 36943177, "browser_download_url": "https://stable.eden-emu.dev/v0.2.1/Eden-Windows-v0.2.1-amd64-clang-pgo.zip"},
                {"name": "Eden-Windows-v0.2.1-amd64-gcc-standard.zip", "size": 0, "browser_download_url": "https://stable.eden-emu.dev/v0.2.1/Eden-Windows-v0.2.1-amd64-gcc-standard.zip"},
                {"name": "Eden-Windows-v0.2.1-amd64-msvc-standard.zip", "size": 31319001, "browser_download_url": "https://stable.eden-emu.dev/v0.2.1/Eden-Windows-v0.2.1-amd64-msvc-standard.zip"}
            ]
        });
        let info = parse_release_json(SwitchEngine::Eden, &v).expect("valid Eden release");
        assert_eq!(info.tag, "v0.2.1");
        assert!(info.pgo_zip_url.ends_with("amd64-clang-pgo.zip"));
        assert!(info.zip_url.ends_with("amd64-msvc-standard.zip"));
    }

    #[test]
    fn legacy_lichii_migration_copies_keys_and_saves_without_ini_or_cache() {
        let dir = temp("migrate");
        let (l_user, l_bak, e_user, e_bak) = (
            dir.join("lichii/user"),
            dir.join("bak_l"),
            dir.join("eglantine/user"),
            dir.join("bak_e"),
        );
        fs::create_dir_all(l_user.join("keys")).unwrap();
        fs::create_dir_all(l_user.join("nand/user/save")).unwrap();
        fs::create_dir_all(l_user.join("config")).unwrap();
        fs::create_dir_all(l_user.join("cache/shader")).unwrap();
        fs::create_dir_all(&l_bak).unwrap();
        fs::write(l_user.join("keys/prod.keys"), "MIGRATED_KEY").unwrap();
        fs::write(l_user.join("nand/user/save/account.sav"), "SAVE_BYTES").unwrap();
        fs::write(l_user.join("config/sdl2-config.ini"), "OLD_INI").unwrap();
        fs::write(l_user.join("cache/shader/old.bin"), "OLD_CACHE").unwrap();
        fs::write(l_bak.join("prod.keys"), "BAK_KEY").unwrap();

        migrate_legacy_lichii_into(&l_user, &l_bak, &e_user, &e_bak);
        assert_eq!(fs::read_to_string(e_user.join("keys/prod.keys")).unwrap(), "MIGRATED_KEY");
        assert_eq!(fs::read_to_string(e_user.join("nand/user/save/account.sav")).unwrap(), "SAVE_BYTES");
        assert_eq!(fs::read_to_string(e_bak.join("prod.keys")).unwrap(), "BAK_KEY");
        assert!(!e_user.join("config/sdl2-config.ini").exists());
        assert!(!e_user.join("cache/shader/old.bin").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn import_single_nca_firmware_copies_to_user_and_backup() {
        let dir = temp("nca_single");
        let src = dir.join("0000000000000000.nca");
        let (u_fw, b_fw) = (dir.join("u_fw"), dir.join("b_fw"));
        fs::write(&src, b"NCA_TEST").unwrap();
        let n = import_firmware_into(&src, &u_fw, &b_fw).unwrap();
        assert_eq!(n, 1);
        assert_eq!(fs::read(u_fw.join("0000000000000000.nca")).unwrap(), b"NCA_TEST");
        assert_eq!(fs::read(b_fw.join("0000000000000000.nca")).unwrap(), b"NCA_TEST");
        fs::remove_dir_all(&dir).unwrap();
    }
}
