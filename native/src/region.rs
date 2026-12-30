//! Langue de la console : un seul réglage, limité aux langues de la région du BIOS installé,
//! puis traduit dans le vocabulaire de chaque moteur.

use crate::config::console_params_dir;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Region {
    Europe,
    Usa,
    Japan,
}

impl Region {
    pub fn label(self) -> &'static str {
        match self {
            Region::Europe => "Europe",
            Region::Usa => "USA",
            Region::Japan => "Japon",
        }
    }

    pub fn languages(self) -> &'static [&'static str] {
        match self {
            Region::Europe => &["french", "english", "spanish", "italian", "german"],
            Region::Usa => &["english", "spanish", "french", "portuguese"],
            Region::Japan => &["japanese", "english", "russian"],
        }
    }
}

pub struct Language {
    pub id: &'static str,
    pub label: &'static str,
    /// `RETRO_LANGUAGE_*`
    pub code: u32,
}

const fn lang(id: &'static str, label: &'static str, code: u32) -> Language {
    Language { id, label, code }
}

pub const LANGUAGES: &[Language] = &[
    lang("french", "Français", 2),
    lang("english", "Anglais", 0),
    lang("spanish", "Espagnol", 3),
    lang("italian", "Italien", 5),
    lang("german", "Allemand", 4),
    lang("portuguese", "Portugais", 8),
    lang("japanese", "Japonais", 1),
    lang("russian", "Russe", 9),
];

/// Option du moteur et valeur correspondant à une langue ; `None` si la console ne la connaît pas.
pub fn core_var(console: &str, language: &str) -> Option<(&'static str, &'static str)> {
    let i = LANGUAGES.iter().position(|l| l.id == language)?;
    // Même ordre que `LANGUAGES`.
    let (key, values): (_, [&str; 8]) = match console {
        "gc" | "wii" => ("dolphin_language", ["3", "1", "4", "5", "2", "", "0", ""]),
        "dc" => ("reicast_language", ["French", "English", "Spanish", "Italian", "German", "", "Japanese", ""]),
        // Aucune option : la langue est écrite dans la mémoire du BIOS (`set_ps2_language`).
        "ps2" => ("", ["2", "1", "3", "5", "4", "7", "0", "8"]),
        "psp" => ("ppsspp_language", ["French", "English", "Spanish", "Italian", "German", "Portuguese", "Japanese", "Russian"]),
        "psvita" => ("vita3k_sys_lang", ["2", "1", "3", "5", "4", "7", "0", "8"]),
        "nds" => ("melonds_firmware_language", ["fr", "en", "es", "it", "de", "", "ja", ""]),
        "3ds" => ("citra_language_value", ["French", "English", "Spanish", "Italian", "German", "Portuguese", "Japanese", "Russian"]),
        "ps3" => ("rpcs3_language", ["french", "english", "spanish", "italian", "german", "portuguese", "japanese", "russian"]),
        "ps4" => ("shadps4_console_language", ["2", "1", "3", "5", "4", "7", "0", "8"]),
        "switch" | "switch2" => ("revo_switch_lang", ["french", "english", "spanish", "italian", "german", "portuguese", "japanese", "russian"]),
        "x360" => ("xenia_user_language", ["French", "English", "Spanish", "Italian", "German", "Portuguese", "Japanese", "Russian"]),
        "xbox" => ("xemu_language", ["french", "english", "spanish", "italian", "german", "portuguese", "japanese", ""]),
        _ => return None,
    };
    (!values[i].is_empty()).then_some((key, values[i]))
}

/// Langues proposées pour une console, d'après les BIOS présents. Vide : la console n'a pas ce réglage.
pub fn languages_for(console: &str) -> Vec<&'static Language> {
    let regions = installed_regions(console);
    LANGUAGES
        .iter()
        .filter(|l| core_var(console, l.id).is_some())
        .filter(|l| regions.is_empty() || regions.iter().any(|r| r.languages().contains(&l.id)))
        .collect()
}

/// Régions des BIOS installés, lues dans leur contenu (le nom du fichier ne prouve rien).
pub fn installed_regions(console: &str) -> Vec<Region> {
    let dir = console_params_dir(console);
    let mut out = Vec::new();
    match console {
        "ps2" => out.extend(ps2_bios(&dir).into_iter().filter_map(|(_, r)| r)),
        "dc" => out.extend(
            fs::read(dir.join("dc/dc_flash.bin"))
                .or_else(|_| fs::read(dir.join("dc_flash.bin")))
                .ok()
                .and_then(|d| dreamcast_region(&d)),
        ),
        "gc" => {
            for (sub, r) in [("EUR", Region::Europe), ("USA", Region::Usa), ("JAP", Region::Japan)] {
                if dir.join("dolphin-emu/Sys/GC").join(sub).join("IPL.bin").is_file() {
                    out.push(r);
                }
            }
        }
        _ => {}
    }
    out
}

fn dreamcast_region(flash: &[u8]) -> Option<Region> {
    match flash.get(0x1A002)? {
        b'0' => Some(Region::Japan),
        b'1' => Some(Region::Usa),
        b'2' => Some(Region::Europe),
        _ => None,
    }
}

/// BIOS PS2 présents (dossier de la console et `pcsx2/bios`), par ordre alphabétique.
pub fn ps2_bios(params: &Path) -> Vec<(PathBuf, Option<Region>)> {
    let mut out: Vec<(PathBuf, Option<Region>)> = Vec::new();
    for dir in [params.join("pcsx2/bios"), params.to_path_buf()] {
        for p in fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()) {
            let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
            let big = fs::metadata(&p).is_ok_and(|m| m.is_file() && m.len() >= 256 * 1024);
            if big && matches!(ext.as_str(), "bin" | "rom" | "bios") && !out.iter().any(|(q, _)| q.file_name() == p.file_name()) {
                let region = ps2_region(&p);
                out.push((p, region));
            }
        }
    }
    out.sort();
    out
}

impl PartialOrd for Region {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}

impl Ord for Region {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        (*self as u8).cmp(&(*o as u8))
    }
}

/// Le BIOS contient sa version sous la forme « 0230AC20080220 » : la cinquième lettre donne la région.
fn ps2_region(path: &Path) -> Option<Region> {
    let mut data = Vec::new();
    fs::File::open(path).ok()?.take(4 << 20).read_to_end(&mut data).ok()?;
    ps2_region_of(&data)
}

fn ps2_region_of(data: &[u8]) -> Option<Region> {
    data.windows(14)
        .filter(|w| w[0] == b'0' && w[..4].iter().all(u8::is_ascii_digit) && matches!(w[5], b'C' | b'D') && w[6..].iter().all(u8::is_ascii_digit))
        // Certains BIOS portent d'abord une version sans région (« 0230WC… ») : on continue de chercher.
        .find_map(|w| match w[4] {
            b'E' | b'R' => Some(Region::Europe),
            b'A' => Some(Region::Usa),
            b'J' | b'H' | b'C' | b'T' => Some(Region::Japan),
            _ => None,
        })
}

/// BIOS à démarrer pour cette langue : celui dont c'est la région d'origine, sinon un qui la propose.
pub fn pick_ps2_bios(list: &[(PathBuf, Option<Region>)], language: &str) -> Option<PathBuf> {
    let home = match language {
        "japanese" | "russian" => Region::Japan,
        "english" | "portuguese" => Region::Usa,
        _ => Region::Europe,
    };
    list.iter()
        .find(|(_, r)| *r == Some(home))
        .or_else(|| list.iter().find(|(_, r)| r.is_some_and(|r| r.languages().contains(&language))))
        .or(list.first())
        .map(|(p, _)| p.clone())
}

/// Écrit la langue dans la mémoire (`.nvm`) d'un BIOS PS2. `false` : cette mémoire n'existe pas encore.
pub fn set_ps2_language(nvm: &Path, language: &str) -> bool {
    let Ok(mut data) = fs::read(nvm) else { return false };
    let Some(code) = core_var("ps2", language).and_then(|(_, v)| v.parse().ok()) else { return true };
    if patch_nvm(&mut data, code) {
        let _ = fs::write(nvm, &data);
    }
    true
}

fn patch_nvm(data: &mut [u8], code: u8) -> bool {
    if data.len() != 1024 {
        return false;
    }
    // Bloc de réglages PS2 : 15 octets puis leur somme. BIOS 1.70 et suivants, puis BIOS plus anciens.
    let Some(at) = [0x2C0, 0x310].into_iter().find(|&at| data[at] != 0) else { return false };
    let before = data.to_vec();
    data[at + 1] = data[at + 1] & 0xE0 | code & 0x1F;
    // Sans cette somme, le BIOS juge ses réglages abîmés et repart en anglais.
    data[at + 15] = data[at..at + 15].iter().fold(0, |s: u8, b| s.wrapping_add(*b));
    let iso: &[u8; 3] = [b"jpn", b"eng", b"fre", b"spa", b"ger", b"ita", b"dut", b"por", b"rus"][code.min(8) as usize];
    if data[0x182..0x185].iter().all(u8::is_ascii_lowercase) {
        data[0x182..0x185].copy_from_slice(iso);
    }
    before != data
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ps2_language_is_written_with_its_checksum() {
        let mut d = vec![0u8; 1024];
        d[0x180..0x187].copy_from_slice(b"AAengAU");
        d[0x2C0..0x2C4].copy_from_slice(&[0x30, 0x21, 0x81, 0x0E]);
        d[0x2CF] = 0xE0;
        assert!(patch_nvm(&mut d, 2));
        assert_eq!((d[0x2C1], d[0x2CF], &d[0x180..0x187]), (0x22, 0xE1, &b"AAfreAU"[..]));
        assert!(!patch_nvm(&mut d, 2));
    }

    #[test]
    fn regions_and_languages() {
        assert_eq!(ps2_region_of(b"xx20050620-0230AC20080220zz"), Some(Region::Usa));
        assert_eq!(ps2_region_of(b"..0160EC20020319.."), Some(Region::Europe));
        assert_eq!(ps2_region_of(b"..0100JC20000117.."), Some(Region::Japan));
        assert_eq!(ps2_region_of(b"0230WC20080220....0230AC20080220"), Some(Region::Usa));
        assert_eq!(ps2_region_of(b"rien"), None);
        let list = vec![(PathBuf::from("a"), Some(Region::Usa)), (PathBuf::from("e"), Some(Region::Europe))];
        assert_eq!(pick_ps2_bios(&list, "french"), Some("e".into()));
        assert_eq!(pick_ps2_bios(&list, "portuguese"), Some("a".into()));
        assert_eq!(pick_ps2_bios(&list[..1], "french"), Some("a".into()));
        assert!(core_var("gb", "french").is_none() && core_var("gc", "russian").is_none());
    }
}
