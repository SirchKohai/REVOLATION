//! PlayStation 3 : jeux en dossier, fiches PARAM.SFO et paquets .pkg installés par RPCS3.

use crate::config::console_params_dir;
use crate::n3ds::{Installed, Progress, CANCELLED};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

/// Argument qui transforme l'application en installateur : RPCS3 bloque le fil qui le charge.
pub const INSTALL_ARG: &str = "--installer-ps3";

/// Vrai dans le processus installateur : les messages du moteur y sont écrits sur la sortie standard.
pub static INSTALLING: AtomicBool = AtomicBool::new(false);

/// Dossier de travail de RPCS3 (disque dur de la console, sauvegardes, système installé).
fn data_dir() -> PathBuf {
    console_params_dir("ps3").join("rpcs3")
}

fn games_dir() -> PathBuf {
    data_dir().join("dev_hdd0/game")
}

fn licences_dir() -> PathBuf {
    data_dir().join("dev_hdd0/home/00000001/exdata")
}

/// Texte d'une fiche PARAM.SFO (`TITLE`, `TITLE_ID`, `CATEGORY`…).
pub fn sfo_text(data: &[u8], wanted: &str) -> Option<String> {
    let u32_at = |i: usize| Some(u32::from_le_bytes(data.get(i..i + 4)?.try_into().ok()?) as usize);
    let u16_at = |i: usize| Some(u16::from_le_bytes(data.get(i..i + 2)?.try_into().ok()?) as usize);
    if !data.starts_with(b"\0PSF") {
        return None;
    }
    let (keys, values, count) = (u32_at(8)?, u32_at(12)?, u32_at(16)?);
    for i in 0..count.min(256) {
        let e = 20 + i * 16;
        let name = data.get(keys + u16_at(e)?..)?.split(|&b| b == 0).next()?;
        if name == wanted.as_bytes() {
            let at = values + u32_at(e + 12)?;
            let raw = data.get(at..at + u32_at(e + 4)?)?;
            let text = String::from_utf8_lossy(raw.split(|&b| b == 0).next()?).split_whitespace().collect::<Vec<_>>().join(" ");
            return (!text.is_empty()).then_some(text);
        }
    }
    None
}

/// Fiche d'un jeu rangé en dossier : disque copié (`PS3_GAME`) ou jeu installé (`USRDIR`).
pub fn game_sfo(dir: &Path) -> Option<PathBuf> {
    ["PS3_GAME", ""].iter().map(|sub| dir.join(sub)).find(|d| d.join("USRDIR").is_dir() && d.join("PARAM.SFO").is_file()).map(|d| d.join("PARAM.SFO"))
}

/// Fichier à donner au moteur pour lancer un jeu en dossier.
pub fn boot_file(dir: &Path) -> Option<PathBuf> {
    let sfo = game_sfo(dir)?;
    let disc = dir.join("PS3_DISC.SFB");
    Some(if disc.is_file() { disc } else { sfo })
}

pub fn title(dir: &Path) -> Option<String> {
    sfo_text(&fs::read(game_sfo(dir)?).ok()?, "TITLE")
}

/// Jeux installés sur le disque dur de la console (sans les mises à jour ni les données d'autres jeux).
pub fn installed_games() -> Vec<PathBuf> {
    let entries = fs::read_dir(games_dir()).into_iter().flatten().flatten().map(|e| e.path());
    entries
        .filter(|d| d.join("USRDIR/EBOOT.BIN").is_file())
        .filter(|d| fs::read(d.join("PARAM.SFO")).ok().and_then(|s| sfo_text(&s, "CATEGORY")).is_some_and(|c| c != "GD"))
        .collect()
}

pub struct Package {
    /// Faux pour les paquets PSP et PS Vita, qui portent la même extension.
    pub ps3: bool,
    pub title_id: String,
    /// Jeu complet, et non mise à jour ou contenu supplémentaire.
    pub game: bool,
}

pub fn package(path: &Path) -> Option<Package> {
    let mut f = File::open(path).ok()?;
    let mut head = [0u8; 0x80];
    f.read_exact(&mut head).ok()?;
    if !head.starts_with(b"\x7FPKG") {
        return None;
    }
    let u32_at = |b: &[u8], i: usize| u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    let ps3 = head[7] == 1;
    // Identifiant de contenu : « EP0001-BLES01234_00-NOM… ».
    let title_id: String = head[0x30 + 7..0x30 + 16].iter().map(|&b| b as char).filter(char::is_ascii_alphanumeric).collect();
    let mut content = 0;
    f.seek(SeekFrom::Start(u32_at(&head, 8) as u64)).ok()?;
    for _ in 0..u32_at(&head, 12).min(64) {
        let mut h = [0u8; 8];
        f.read_exact(&mut h).ok()?;
        let mut data = vec![0u8; u32_at(&h, 4).min(4096) as usize];
        f.read_exact(&mut data).ok()?;
        if u32_at(&h, 0) == 2 && data.len() >= 4 {
            content = u32_at(&data, 0);
        }
    }
    Some(Package { ps3, title_id, game: content != 4 })
}

/// Paquets déjà installés : un nom de fichier et sa taille par ligne.
fn ledger() -> PathBuf {
    data_dir().join("paquets_installes.txt")
}

fn ledger_line(pkg: &Path) -> String {
    format!("{}|{}", fs::metadata(pkg).map_or(0, |m| m.len()), pkg.file_name().unwrap_or_default().to_string_lossy())
}

pub fn is_installed(pkg: &Path) -> bool {
    let line = ledger_line(pkg);
    fs::read_to_string(ledger()).is_ok_and(|t| t.lines().any(|l| l == line))
        && package(pkg).is_none_or(|p| games_dir().join(p.title_id).is_dir())
}

/// Range une licence (.rap ou .edat) de l'utilisateur là où le moteur la cherche.
pub fn add_licence(file: &Path) -> std::io::Result<()> {
    fs::create_dir_all(licences_dir())?;
    fs::copy(file, licences_dir().join(file.file_name().unwrap_or_default())).map(|_| ())
}

/// Fait installer un paquet par RPCS3 dans un second processus, sans figer la fenêtre.
pub fn install(pkg: &Path, progress: &Progress) -> Result<Installed, String> {
    let info = package(pkg).filter(|p| p.ps3).ok_or("ce fichier .pkg n'est pas un paquet PlayStation 3")?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut cmd = Command::new(exe);
    cmd.arg(INSTALL_ARG).arg(pkg).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // sans fenêtre de console
    }
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    progress.total.store(100, Ordering::Relaxed);
    let (tx, lines) = std::sync::mpsc::channel();
    let out = child.stdout.take().ok_or("sortie absente")?;
    std::thread::spawn(move || {
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            let _ = tx.send(line);
        }
    });
    let mut last = String::new();
    loop {
        if progress.cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(CANCELLED.into());
        }
        match lines.recv_timeout(std::time::Duration::from_millis(200)) {
            Ok(line) => {
                if let Some(p) = line.trim_end_matches('%').rsplit(' ').next().and_then(|n| n.parse::<u64>().ok()).filter(|_| line.ends_with('%')) {
                    progress.done.store(p.min(100), Ordering::Relaxed);
                }
                last = line;
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(_) => break,
        }
    }
    let _ = child.wait();
    let dir = games_dir().join(&info.title_id);
    if !last.starts_with("PKG installed") {
        return Err(if last.is_empty() { "l'installation a échoué".into() } else { last });
    }
    let mut done = fs::read_to_string(ledger()).unwrap_or_default();
    done.push_str(&ledger_line(pkg));
    done.push('\n');
    let _ = fs::write(ledger(), done);
    Ok(if info.game && game_sfo(&dir).is_some() { Installed::Game(dir) } else { Installed::Extra })
}

/// Processus installateur : charge le moteur, qui installe le paquet, puis s'arrête.
#[cfg(not(target_os = "android"))]
pub fn run_installer(pkg: &Path) {
    INSTALLING.store(true, Ordering::Relaxed);
    let dll = crate::platform::core_file("rpcs3");
    if let Err(e) = crate::core::libretro::LibretroCore::load_for_console(&dll, pkg, "ps3", &[]) {
        println!("{e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_param_sfo() {
        let mut d = b"\0PSF\x01\x01\0\0".to_vec();
        for v in [52u32, 72, 2] {
            d.extend(v.to_le_bytes());
        }
        for (key, len, at) in [(0u16, 3u32, 0u32), (9, 12, 4)] {
            d.extend(key.to_le_bytes());
            d.extend([4, 2]);
            for v in [len, len, at] {
                d.extend(v.to_le_bytes());
            }
        }
        d.extend(b"CATEGORY\0TITLE\0");
        d.resize(72, 0);
        d.extend(b"HG\0\0Jeu\nd'essai\0");
        assert_eq!(sfo_text(&d, "CATEGORY").as_deref(), Some("HG"));
        assert_eq!(sfo_text(&d, "TITLE").as_deref(), Some("Jeu d'essai"));
        assert_eq!(sfo_text(&d, "VERSION"), None);
        assert_eq!(sfo_text(&d[..60], "TITLE"), None);
    }
}
