//! Images de disque : fichiers liés (.cue, .gdi, .m3u) et reconnaissance PlayStation 1 / 2.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

fn extension(p: &Path) -> String {
    p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}

/// Fichiers du même dossier cités par une fiche .cue, .gdi ou .m3u.
pub fn companions(sheet: &Path) -> Vec<PathBuf> {
    let ext = extension(sheet);
    if !matches!(ext.as_str(), "cue" | "gdi" | "m3u") || fs::metadata(sheet).map_or(true, |m| m.len() > 256 * 1024) {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&fs::read(sheet).unwrap_or_default()).into_owned();
    let dir = sheet.parent().unwrap_or(Path::new(""));
    let mut out: Vec<PathBuf> = Vec::new();
    for line in text.lines().map(str::trim) {
        let name = if ext == "m3u" {
            line
        } else if let Some((_, rest)) = line.split_once('"') {
            rest.split('"').next().unwrap_or("")
        } else if ext == "gdi" {
            line.split_whitespace().nth(4).unwrap_or("")
        } else {
            line.strip_prefix("FILE ").and_then(|r| r.rsplit_once(' ')).map_or("", |(f, _)| f)
        };
        // Seul le nom compte : une fiche ne doit pas désigner un fichier hors de son dossier.
        let Some(name) = Path::new(name).file_name().filter(|_| !name.starts_with('#')) else { continue };
        let p = dir.join(name);
        if p.is_file() && p != sheet && !out.contains(&p) {
            out.push(p);
        }
    }
    out
}

/// Console d'un jeu rangé en dossier (PlayStation 3, PlayStation 4 ou Xbox 360).
pub fn game_folder(dir: &Path) -> Option<&'static str> {
    if crate::ps3::game_sfo(dir).is_some() {
        Some("ps3")
    } else if dir.join("eboot.bin").is_file() || dir.join("sce_sys/param.sfo").is_file() {
        Some("ps4")
    } else {
        dir.join("default.xex").is_file().then_some("x360")
    }
}

/// Dossier du jeu auquel appartient un fichier de démarrage choisi par le joueur.
pub fn folder_of(file: &Path) -> Option<PathBuf> {
    let name = file.file_name()?.to_string_lossy().to_ascii_lowercase();
    if !matches!(name.as_str(), "default.xex" | "ps3_disc.sfb" | "param.sfo" | "eboot.bin") {
        return None;
    }
    // Du plus haut au plus proche : la fiche du disque PS3 ou PS4 (sce_sys/param.sfo) est au-dessus.
    let above: Vec<&Path> = file.ancestors().skip(1).take(3).collect();
    above
        .into_iter()
        .rev()
        .find(|d| d.join("PS3_GAME").is_dir() && game_folder(d).is_some())
        .or_else(|| {
            file.ancestors()
                .skip(1)
                .take(3)
                .find(|d| game_folder(d) == Some("ps4") && !d.file_name().is_some_and(|n| n.eq_ignore_ascii_case("sce_sys")))
        })
        .or_else(|| file.ancestors().skip(1).take(2).find(|d| game_folder(d).is_some()))
        .map(Path::to_path_buf)
}

/// Fichier à donner au moteur : un jeu en dossier est désigné par son dossier dans toute l'application.
pub fn boot_file(path: &Path) -> PathBuf {
    if !path.is_dir() {
        return path.to_path_buf();
    }
    crate::ps3::boot_file(path).unwrap_or_else(|| {
        let ps4 = path.join("eboot.bin");
        if ps4.is_file() {
            ps4
        } else {
            path.join("default.xex")
        }
    })
}

/// Nom affiché d'un jeu : celui du fichier, ou celui écrit dans la fiche d'un jeu en dossier.
pub fn title(path: &Path) -> String {
    static KNOWN: Mutex<Option<HashMap<PathBuf, String>>> = Mutex::new(None);
    let stem = || path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    if path.extension().is_some_and(|e| e.len() <= 4) && !path.is_dir() {
        return stem();
    }
    let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    let map = known.get_or_insert_with(HashMap::new);
    if let Some(t) = map.get(path) {
        return t.clone();
    }
    let t = if path.is_dir() {
        crate::ps3::title(path)
            .or_else(|| fs::read(path.join("sce_sys/param.sfo")).ok().and_then(|d| crate::ps3::sfo_text(&d, "TITLE")))
            .unwrap_or_else(|| path.file_name().unwrap_or_default().to_string_lossy().into_owned())
    } else {
        stem()
    };
    map.insert(path.to_path_buf(), t.clone());
    t
}

/// Console d'un disque, d'après sa signature ou ses fichiers.
pub fn disc_console(path: &Path) -> Option<&'static str> {
    if path.is_dir() {
        return game_folder(path);
    }
    let mut f = File::open(path).ok()?;
    let mut at = |pos: u64, len: usize| -> Option<Vec<u8>> {
        let mut b = vec![0; len];
        f.seek(SeekFrom::Start(pos)).ok()?;
        f.read_exact(&mut b).ok().map(|_| b)
    };
    match extension(path).as_str() {
        "iso" | "gcm" if nintendo_disc(&at(0x18, 8).unwrap_or_default()).is_some() => nintendo_disc(&at(0x18, 8)?),
        "ciso" => nintendo_disc(&at(0x8018, 8)?),
        "wbfs" | "wad" => Some("wii"),
        // Images compressées de Dolphin : le type du disque est écrit dans leur en-tête.
        "rvz" | "wia" => at(0x48, 4).map(|t| if t == [0, 0, 0, 2] { "wii" } else { "gc" }),
        "gcz" => at(4, 4).map(|t| if t == [1, 0, 0, 0] { "wii" } else { "gc" }),
        "dol" => fs::read(path).ok().map(|d| if wii_program(&d) { "wii" } else { "gc" }),
        "pkg" => {
            if at(0, 4).as_deref() == Some(b"\x7FCNT") {
                Some("ps4")
            } else {
                crate::ps3::package(path).map(|p| if p.ps3 { "ps3" } else { "psvita" })
            }
        }
        "bin" if path.file_name().is_some_and(|n| n.eq_ignore_ascii_case("eboot.bin")) => Some("ps4"),
        "iso" if at(0x800, 12).as_deref() == Some(b"PlayStation3") => Some("ps3"),
        "iso" if xbox_disc(&mut at).is_some() => xbox_disc(&mut at),
        "iso" if at(0x8008, 8).as_deref() == Some(b"PSP GAME") => Some("psp"),
        "pbp" => {
            let head = at(0, 40)?;
            let data = u32::from_le_bytes(head[36..40].try_into().ok()?) as u64;
            let tag = at(data, 8).unwrap_or_default();
            (head.starts_with(b"\0PBP")).then_some(if tag == b"PSISOIMG" || tag == b"PSTITLEI" { "ps1" } else { "psp" })
        }
        // Un UMD contient au plus 1,8 Go ; au-delà c'est un DVD de PS2.
        "cso" if u64::from_le_bytes(at(0, 16)?[8..16].try_into().ok()?) > 1_900_000_000 => Some("ps2"),
        _ => sony_console(path),
    }
}

/// Signatures des disques Nintendo, aux octets 0x18 (Wii) et 0x1C (GameCube).
fn nintendo_disc(b: &[u8]) -> Option<&'static str> {
    match b {
        [0x5D, 0x1C, 0x9E, 0xA3, ..] => Some("wii"),
        [_, _, _, _, 0xC2, 0x33, 0x9F, 0x3D] => Some("gc"),
        _ => None,
    }
}

/// Un programme .dol qui règle le registre HID4 est fait pour la Wii : la GameCube ne l'a pas.
fn wii_program(dol: &[u8]) -> bool {
    let word = |i: usize| dol.get(i..i + 4).map_or(0, |b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
    (0..7).any(|s| {
        let (at, len) = (word(s * 4) as usize, word(0x90 + s * 4) as usize);
        dol.get(at..at.saturating_add(len)).is_some_and(|t| t.chunks_exact(4).any(|w| u32::from_be_bytes([w[0], w[1], w[2], w[3]]) & 0xFC1F_FFFF == 0x7C13_FBA6))
    })
}

/// Disque Xbox ou Xbox 360 : même signature, seul le programme de démarrage diffère.
fn xbox_disc(at: &mut impl FnMut(u64, usize) -> Option<Vec<u8>>) -> Option<&'static str> {
    // Image extraite, ou disque complet (la partition du jeu vient après la partie vidéo).
    for start in [0u64, 0x1830_0000, 0x0FD9_0000, 0x0208_0000] {
        let Some(head) = at(start + 0x1_0000, 28).filter(|h| h.starts_with(b"MICROSOFT*XBOX*MEDIA")) else { continue };
        let u32_at = |i: usize| u32::from_le_bytes([head[i], head[i + 1], head[i + 2], head[i + 3]]) as u64;
        let root = at(start + u32_at(20) * 2048, u32_at(24).min(1 << 18) as usize).unwrap_or_default().to_ascii_lowercase();
        return Some(if root.windows(11).any(|w| w == b"default.xex") { "x360" } else { "xbox" });
    }
    None
}

/// « ps1 » ou « ps2 » selon le fichier SYSTEM.CNF du disque ; `None` si ce n'est pas un disque Sony lisible.
pub fn sony_console(path: &Path) -> Option<&'static str> {
    match extension(path).as_str() {
        "cue" => return companions(path).first().and_then(|p| sony_console(p)),
        "iso" | "bin" => {}
        _ => return None,
    }
    let mut f = File::open(path).ok()?;
    // Secteurs de 2048 octets (.iso) ou bruts de 2352 octets (.bin), données après 16 ou 24 octets d'en-tête.
    let layouts = [(2048u64, 0u64), (2352, 24), (2352, 16)];
    let mut read = |(size, skip): (u64, u64), sector: u64| -> Option<[u8; 2048]> {
        let mut buf = [0; 2048];
        f.seek(SeekFrom::Start(sector * size + skip)).ok()?;
        f.read_exact(&mut buf).ok()?;
        Some(buf)
    };
    let (layout, volume) = layouts.iter().find_map(|&l| read(l, 16).filter(|b| &b[1..6] == b"CD001").map(|b| (l, b)))?;
    let u32_at = |b: &[u8], i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]) as u64;
    let (root, len) = (u32_at(&volume, 158), u32_at(&volume, 166));
    for sector in root..root + len.div_ceil(2048).min(32) {
        let dir = read(layout, sector)?;
        let mut i = 0;
        while i + 33 < dir.len() && dir[i] != 0 {
            let name_end = i + 33 + dir[i + 32] as usize;
            if dir.get(i + 33..name_end) == Some(b"PS3_GAME") {
                return Some("ps3");
            }
            if dir.get(i + 33..name_end).is_some_and(|n| n.to_ascii_uppercase().starts_with(b"SYSTEM.CNF")) {
                let cnf = read(layout, u32_at(&dir, i + 2))?;
                let size = (u32_at(&dir, i + 10) as usize).min(2048);
                let text = String::from_utf8_lossy(&cnf[..size]).to_ascii_uppercase();
                return if text.contains("BOOT2") {
                    Some("ps2")
                } else {
                    text.contains("BOOT").then_some("ps1")
                };
            }
            i += dir[i] as usize;
        }
    }
    // Quelques jeux PS1 n'ont pas de SYSTEM.CNF : le nom du système suffit.
    volume[8..40].starts_with(b"PLAYSTATION").then_some("ps1")
}

/// Ajoute un fichier à la bibliothèque sans le dupliquer quand c'est possible (même disque dur).
pub fn import(src: &Path, dest: &Path) -> std::io::Result<()> {
    if src == dest {
        return Ok(());
    }
    if dest.exists() && fs::metadata(src)?.len() == fs::metadata(dest)?.len() {
        return Ok(());
    }
    let big = fs::metadata(src)?.len() > 32 << 20;
    if big && !dest.exists() && fs::hard_link(src, dest).is_ok() {
        return Ok(());
    }
    fs::copy(src, dest).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_twin_consoles_apart() {
        let dir = std::env::temp_dir().join(format!("revo_twins_{}", std::process::id()));
        fs::create_dir_all(dir.join("Jeu 1.0/PS3_GAME/USRDIR")).unwrap();
        fs::create_dir_all(dir.join("Autre")).unwrap();
        let put = |name: &str, size: usize, parts: &[(usize, &[u8])]| {
            let mut d = vec![0u8; size];
            for (at, b) in parts {
                d[*at..at + b.len()].copy_from_slice(b);
            }
            fs::write(dir.join(name), d).unwrap();
            dir.join(name)
        };
        assert_eq!(disc_console(&put("w.iso", 64, &[(0x18, &[0x5D, 0x1C, 0x9E, 0xA3])])), Some("wii"));
        assert_eq!(disc_console(&put("g.iso", 64, &[(0x1C, &[0xC2, 0x33, 0x9F, 0x3D])])), Some("gc"));
        assert_eq!(disc_console(&put("w.rvz", 96, &[(0x4B, &[2])])), Some("wii"));
        assert_eq!(disc_console(&put("g.rvz", 96, &[(0x4B, &[1])])), Some("gc"));
        let dol: [(usize, &[u8]); 3] = [(2, &[1, 0]), (0x92, &[0, 8]), (0x104, &[0x7C, 0x73, 0xFB, 0xA6])];
        assert_eq!(disc_console(&put("w.dol", 0x108, &dol)), Some("wii"));
        assert_eq!(disc_console(&put("g.dol", 0x108, &dol[..2])), Some("gc"));
        for (exe, id) in [(b"default.xbe", "xbox"), (b"Default.xex", "x360")] {
            let parts: [(usize, &[u8]); 3] = [(0x1_0000, b"MICROSOFT*XBOX*MEDIA\x21\0\0\0\0\x08\0\0"), (0x1_0800, &[0; 14]), (0x1_080E, exe)];
            assert_eq!(disc_console(&put("x.iso", 0x1_1000, &parts)), Some(id));
        }
        fs::write(dir.join("Jeu 1.0/PS3_GAME/PARAM.SFO"), "").unwrap();
        fs::write(dir.join("Jeu 1.0/PS3_DISC.SFB"), "").unwrap();
        fs::write(dir.join("Autre/default.xex"), "").unwrap();
        fs::create_dir_all(dir.join("PS4Game/sce_sys")).unwrap();
        fs::write(dir.join("PS4Game/eboot.bin"), "").unwrap();
        fs::write(dir.join("PS4Game/sce_sys/param.sfo"), "").unwrap();
        let (ps3, x360, ps4) = (dir.join("Jeu 1.0"), dir.join("Autre"), dir.join("PS4Game"));
        assert_eq!((disc_console(&ps3), disc_console(&x360), disc_console(&ps4)), (Some("ps3"), Some("x360"), Some("ps4")));
        assert_eq!((title(&ps3), title(&dir.join("Zelda 1.5.gb"))), ("Jeu 1.0".to_string(), "Zelda 1.5".to_string()));
        assert_eq!((boot_file(&ps3), boot_file(&x360), boot_file(&ps4)), (ps3.join("PS3_DISC.SFB"), x360.join("default.xex"), ps4.join("eboot.bin")));
        assert_eq!(folder_of(&ps3.join("PS3_GAME/PARAM.SFO")), Some(ps3));
        assert_eq!(folder_of(&x360.join("default.xex")), Some(x360));
        assert_eq!(folder_of(&ps4.join("eboot.bin")), Some(ps4));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn sheets_and_sony_discs() {
        let dir = std::env::temp_dir().join(format!("revo_discs_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        // Disque minimal : volume (16), dossier racine (18), SYSTEM.CNF (19).
        let disc = |size: usize, skip: usize, cnf: &[u8]| {
            let mut d = vec![0u8; size * 21];
            let mut put = |sector: usize, at: usize, b: &[u8]| {
                let i = sector * size + skip + at;
                d[i..i + b.len()].copy_from_slice(b);
            };
            put(16, 0, b"\x01CD001");
            put(16, 158, &18u32.to_le_bytes());
            put(16, 166, &2048u32.to_le_bytes());
            put(18, 0, &[46]);
            put(18, 2, &19u32.to_le_bytes());
            put(18, 10, &(cnf.len() as u32).to_le_bytes());
            put(18, 32, &[12]);
            put(18, 33, b"SYSTEM.CNF;1");
            put(19, 0, cnf);
            d
        };
        fs::write(dir.join("a.iso"), disc(2048, 0, b"BOOT2 = cdrom0:\\SLUS_1;1")).unwrap();
        fs::write(dir.join("b 1.bin"), disc(2352, 24, b"BOOT = cdrom:\\SLUS_1;1")).unwrap();
        fs::write(dir.join("vide.bin"), [0u8; 4096]).unwrap();
        fs::write(dir.join("b.cue"), "FILE \"b 1.bin\" BINARY\r\n  TRACK 01 MODE2/2352\r\nFILE \"..\\absent.bin\" BINARY").unwrap();
        assert_eq!(sony_console(&dir.join("a.iso")), Some("ps2"));
        assert_eq!(sony_console(&dir.join("b 1.bin")), Some("ps1"));
        assert_eq!(sony_console(&dir.join("b.cue")), Some("ps1"));
        assert_eq!(sony_console(&dir.join("vide.bin")), None);
        assert_eq!(companions(&dir.join("b.cue")), [dir.join("b 1.bin")]);
        fs::remove_dir_all(&dir).unwrap();
    }
}
