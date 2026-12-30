//! Thèmes de l'interface : un dossier `Themes/<id>/` contenant `theme.json` et ses fichiers.
//! Un thème se partage dans une seule archive `.revotheme` (un zip).

use crate::config::themes_dir;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

pub const IMAGE_EXT: &[&str] = &["png", "jpg", "jpeg", "webp", "gif"];
pub const VIDEO_EXT: &[&str] = &["mp4", "mkv", "avi"];
pub const AUDIO_EXT: &[&str] = &["ogg", "mp3", "wav", "flac"];

const MAX_FILES: usize = 64;
const MAX_TOTAL: u64 = 600 * 1024 * 1024;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Manifest {
    pub name: String,
    pub author: String,
    pub description: String,
    /// "carousel" (accueil classique) ou "channels" (grille de chaînes)
    pub layout: String,
    /// Couleurs « #rrggbb »
    pub accent: String,
    pub accent2: String,
    pub background: String,
    pub music: Vec<String>,
    pub sfx_hover: String,
    pub sfx_press: String,
    pub preview: String,
}

#[derive(Clone, Debug)]
pub struct Theme {
    pub id: String,
    pub dir: PathBuf,
    pub manifest: Manifest,
}

fn ext_of(name: &str) -> String {
    Path::new(name).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}

/// Nom de fichier simple, sans chemin, d'un type attendu dans un thème.
fn is_safe_name(name: &str) -> bool {
    let ext = ext_of(name);
    let known = ext == "json"
        || IMAGE_EXT.contains(&ext.as_str())
        || VIDEO_EXT.contains(&ext.as_str())
        || AUDIO_EXT.contains(&ext.as_str());
    known
        && name.len() <= 120
        && !name.starts_with('.')
        && name.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.' | '(' | ')'))
}

impl Theme {
    fn load(dir: &Path) -> Option<Self> {
        let id = dir.file_name()?.to_str()?.to_string();
        if id.starts_with('.') {
            return None;
        }
        let manifest: Manifest = serde_json::from_str(&fs::read_to_string(dir.join("theme.json")).ok()?).ok()?;
        (!manifest.name.trim().is_empty()).then(|| Self { id, dir: dir.to_path_buf(), manifest })
    }

    /// Fichier du thème, seulement s'il se trouve bien dans son dossier.
    pub fn file(&self, name: &str) -> Option<PathBuf> {
        if !is_safe_name(name) {
            return None;
        }
        let p = self.dir.join(name);
        p.is_file().then_some(p)
    }

    pub fn music(&self) -> Vec<PathBuf> {
        self.manifest.music.iter().filter_map(|m| self.file(m)).collect()
    }
}

pub fn installed() -> Vec<Theme> {
    let mut out: Vec<Theme> = fs::read_dir(themes_dir())
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| Theme::load(&e.path()))
        .collect();
    out.sort_by_key(|t| t.manifest.name.to_lowercase());
    out
}

pub fn remove(theme: &Theme) -> bool {
    theme.dir.parent() == Some(themes_dir().as_path()) && fs::remove_dir_all(&theme.dir).is_ok()
}

/// Installe un thème depuis une archive. Renvoie son identifiant.
pub fn import(archive: &Path) -> Result<String, String> {
    import_into(archive, &themes_dir())
}

fn import_into(archive: &Path, root: &Path) -> Result<String, String> {
    let file = fs::File::open(archive).map_err(|e| format!("Lecture impossible : {}", e))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|_| "Ce fichier n'est pas un thème valide.".to_string())?;
    let names: Vec<String> = zip.file_names().map(|n| n.replace('\\', "/")).collect();
    // theme.json à la racine, ou dans l'unique dossier de l'archive.
    let prefix = names
        .iter()
        .filter_map(|n| n.strip_suffix("theme.json"))
        .filter(|p| p.is_empty() || (p.ends_with('/') && p.matches('/').count() == 1))
        .min_by_key(|p| p.len())
        .ok_or("theme.json introuvable dans l'archive.")?
        .to_string();

    let mut manifest_txt = String::new();
    let mut kept: Vec<(usize, String)> = Vec::new();
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| format!("Archive abîmée : {}", e))?;
        let full = entry.name().replace('\\', "/");
        let Some(name) = full.strip_prefix(&prefix) else { continue };
        if entry.is_dir() || name.contains('/') || !is_safe_name(name) {
            continue;
        }
        if name == "theme.json" {
            entry
                .by_ref()
                .take(64 * 1024)
                .read_to_string(&mut manifest_txt)
                .map_err(|_| "theme.json illisible.".to_string())?;
        }
        kept.push((i, name.to_string()));
    }
    if kept.len() > MAX_FILES {
        return Err("Ce thème contient trop de fichiers.".into());
    }
    let manifest: Manifest = serde_json::from_str(&manifest_txt).map_err(|e| format!("theme.json invalide : {}", e))?;
    let id: String = manifest
        .name
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            c if c.is_alphanumeric() => c,
            _ => '-',
        })
        .collect::<String>()
        .split('-')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-")
        .chars()
        .take(48)
        .collect();
    if id.is_empty() || id == "classic" || id == "custom" {
        return Err("Le nom de ce thème n'est pas utilisable.".into());
    }

    // Extraction à côté, puis bascule : un import raté ne laisse jamais un thème à moitié installé.
    let tmp = root.join(format!(".import-{}", id));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let mut left = MAX_TOTAL;
    let mut extract = || -> Result<(), String> {
        for (i, name) in &kept {
            let entry = zip.by_index(*i).map_err(|e| e.to_string())?;
            let mut out = fs::File::create(tmp.join(name)).map_err(|e| e.to_string())?;
            let n = std::io::copy(&mut entry.take(left + 1), &mut out).map_err(|e| e.to_string())?;
            if n > left {
                return Err("Ce thème est trop volumineux.".into());
            }
            left -= n;
        }
        let dest = root.join(&id);
        if dest.exists() {
            fs::remove_dir_all(&dest).map_err(|e| e.to_string())?;
        }
        fs::rename(&tmp, &dest).map_err(|e| e.to_string())
    };
    let res = extract();
    if res.is_err() {
        let _ = fs::remove_dir_all(&tmp);
    }
    res.map(|_| id)
}

pub fn parse_color(hex: &str) -> Option<[u8; 3]> {
    let h = hex.strip_prefix('#')?;
    if h.len() != 6 || !h.is_ascii() {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn archive(dir: &Path, files: &[(&str, &[u8])]) -> PathBuf {
        let p = dir.join("t.revotheme");
        let mut z = zip::ZipWriter::new(fs::File::create(&p).unwrap());
        for (n, d) in files {
            z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(d).unwrap();
        }
        z.finish().unwrap();
        p
    }

    #[test]
    fn import_is_safe() {
        let root = std::env::temp_dir().join(format!("revo-themes-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let themes = root.join("Themes");
        fs::create_dir_all(&themes).unwrap();
        let json = r#"{"name":"Mon Thème !","background":"fond.png","preview":"../x.png"}"#.as_bytes();

        // Dossier unique, sortie de dossier et exécutable : seuls les fichiers sûrs sont gardés.
        let a = archive(&root, &[
            ("mon/theme.json", json), ("mon/fond.png", b"x"), ("mon/../../evil.png", b"x"),
            ("../evil2.png", b"x"), ("mon/virus.exe", b"x"), ("mon/sub/a.png", b"x"),
        ]);
        assert_eq!(import_into(&a, &themes).unwrap(), "mon-theme");
        let t = Theme::load(&themes.join("mon-theme")).unwrap();
        assert_eq!(fs::read_dir(&t.dir).unwrap().count(), 2);
        assert!(t.file("fond.png").is_some());
        assert!(t.file("../x.png").is_none() && t.file("theme.exe").is_none());
        assert!(!root.join("evil.png").exists() && !root.join("evil2.png").exists());

        let a = archive(&root, &[("theme.json", br#"{"name":"classic"}"#)]);
        assert!(import_into(&a, &themes).is_err());
        let a = archive(&root, &[("fond.png", b"x")]);
        assert!(import_into(&a, &themes).is_err());
        fs::write(root.join("faux.zip"), b"pas un zip").unwrap();
        assert!(import_into(&root.join("faux.zip"), &themes).is_err());
        assert_eq!(parse_color("#22b0E0"), Some([0x22, 0xb0, 0xe0]));
        assert_eq!(parse_color("#é0000"), None);
        fs::remove_dir_all(&root).unwrap();
    }
}
