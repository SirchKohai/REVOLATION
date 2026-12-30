//! Vérification automatique et installation des mises à jour REVOLATION depuis GitHub Releases (`SirchKohai/REVOLATION`).

use crate::config::project_root;
use serde_json::Value;
use std::fs::{self, File};
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const RELEASES_URL: &str = "https://api.github.com/repos/SirchKohai/REVOLATION/releases?per_page=10";
pub const RELEASES_PAGE: &str = "https://github.com/SirchKohai/REVOLATION/releases";

#[derive(Clone, Debug, PartialEq)]
pub struct AppUpdateInfo {
    pub tag: String,
    pub title: String,
    pub prerelease: bool,
    pub body: String,
    pub html_url: String,
    pub download_url: String,
    pub asset_name: String,
    pub asset_size: u64,
}

impl AppUpdateInfo {
    pub fn can_auto_install(&self) -> bool {
        let low = self.asset_name.to_ascii_lowercase();
        cfg!(windows) && (low.ends_with(".zip") || low.ends_with(".exe")) && !self.download_url.is_empty()
    }
}

#[derive(Clone, PartialEq)]
pub enum AppUpdateState {
    Idle,
    Checking,
    UpToDate(String),
    Available(AppUpdateInfo),
    Downloading(f32, String),
    ReadyToRestart(String),
    Failed(String),
}

/// Convertit une chaîne de version (`"v2.0.0.2"`, `"Ver 2.0.0.3"`, `"2.1.0"`) en 4 composantes comparables.
pub fn parse_version(s: &str) -> [u32; 4] {
    let Some(start) = s.find(|c: char| c.is_ascii_digit()) else {
        return [0; 4];
    };
    let tail: String = s[start..]
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let mut out = [0u32; 4];
    for (i, part) in tail.split('.').filter(|p| !p.is_empty()).take(4).enumerate() {
        out[i] = part.parse::<u32>().unwrap_or(0);
    }
    out
}

pub fn is_newer_version(remote: &str, current: &str) -> bool {
    parse_version(remote) > parse_version(current)
}

fn clean_url(raw: &str) -> String {
    raw.trim_end_matches(|c: char| matches!(c, ')' | ']' | '>' | '"' | '\'' | ',' | ';' | '.'))
        .to_string()
}

/// Extrait le meilleur lien de téléchargement depuis la description GitHub (Drive, Mega, MediaFire, etc.).
pub fn extract_download_link(body: &str, html_url: &str) -> String {
    let mut fallback_http = None;
    for token in body.split_whitespace() {
        let Some(pos) = token.find("https://").or_else(|| token.find("http://")) else {
            continue;
        };
        let url = clean_url(&token[pos..]);
        let low = url.to_ascii_lowercase();
        if low.contains("paypal.me") || low.ends_with("/issues") || low.contains("/issues/new") {
            continue;
        }
        if low.contains("drive.google.com")
            || low.contains("mega.nz")
            || low.contains("mediafire.com")
            || low.contains("1fichier.com")
            || low.contains("gofile.io")
            || low.contains("/releases/download/")
        {
            return url;
        }
        if fallback_http.is_none() && !low.contains("img.shields.io") {
            fallback_http = Some(url);
        }
    }
    fallback_http.unwrap_or_else(|| html_url.to_string())
}

pub fn pick_latest_update(list: &Value, current_version: &str) -> Option<AppUpdateInfo> {
    let arr = list.as_array()?;
    let cur = parse_version(current_version);
    let mut best: Option<([u32; 4], AppUpdateInfo)> = None;

    for rel in arr {
        if rel["draft"].as_bool() == Some(true) {
            continue;
        }
        let tag = rel["tag_name"].as_str().unwrap_or_default().trim().to_string();
        let name = rel["name"].as_str().unwrap_or(&tag).trim().to_string();
        let ver = {
            let tv = parse_version(&tag);
            if tv != [0; 4] { tv } else { parse_version(&name) }
        };
        if ver <= cur {
            continue;
        }
        let html_url = rel["html_url"].as_str().unwrap_or(RELEASES_PAGE).to_string();
        let body = rel["body"].as_str().unwrap_or_default().to_string();
        let prerelease = rel["prerelease"].as_bool().unwrap_or(false);

        let mut asset_name = String::new();
        let mut asset_size = 0u64;
        let mut asset_url = String::new();
        if let Some(assets) = rel["assets"].as_array() {
            for a in assets {
                let aname = a["name"].as_str().unwrap_or_default();
                let low = aname.to_ascii_lowercase();
                if low.contains("windows") && (low.ends_with(".zip") || low.ends_with(".exe") || low.ends_with(".7z")) {
                    asset_name = aname.to_string();
                    asset_size = a["size"].as_u64().unwrap_or(0);
                    asset_url = a["browser_download_url"].as_str().unwrap_or_default().to_string();
                    break;
                }
            }
            if asset_url.is_empty() {
                if let Some(first) = assets.first() {
                    let aname = first["name"].as_str().unwrap_or_default();
                    let url = first["browser_download_url"].as_str().unwrap_or_default();
                    if !url.is_empty() {
                        asset_name = aname.to_string();
                        asset_size = first["size"].as_u64().unwrap_or(0);
                        asset_url = url.to_string();
                    }
                }
            }
        }
        let download_url = if !asset_url.is_empty() {
            asset_url
        } else {
            extract_download_link(&body, &html_url)
        };
        let info = AppUpdateInfo {
            tag: tag.clone(),
            title: if name.is_empty() { tag } else { name },
            prerelease,
            body,
            html_url,
            download_url,
            asset_name,
            asset_size,
        };
        if best.as_ref().is_none_or(|(bv, _)| ver > *bv) {
            best = Some((ver, info));
        }
    }
    best.map(|(_, info)| info)
}

pub fn check_updates(
    current_version: String,
    manual: bool,
    repaint: impl Fn() + Send + 'static,
) -> Arc<Mutex<AppUpdateState>> {
    let state = Arc::new(Mutex::new(AppUpdateState::Checking));
    let shared = Arc::clone(&state);
    std::thread::spawn(move || {
        let next = match fetch_releases() {
            Ok(json) => match pick_latest_update(&json, &current_version) {
                Some(info) => AppUpdateState::Available(info),
                None => AppUpdateState::UpToDate(current_version),
            },
            Err(err) => {
                if manual {
                    AppUpdateState::Failed(err)
                } else {
                    AppUpdateState::Idle
                }
            }
        };
        if let Ok(mut g) = shared.lock() {
            *g = next;
        }
        repaint();
    });
    state
}

fn fetch_releases() -> Result<Value, String> {
    let agent = crate::platform::https_agent(Duration::from_secs(6), Duration::from_secs(12))?;
    let resp = agent
        .get(RELEASES_URL)
        .set("Accept", "application/vnd.github+json")
        .call()
        .map_err(|_| "Impossible de vérifier les mises à jour sur GitHub.".to_string())?;
    serde_json::from_reader(resp.into_reader()).map_err(|e| format!("Réponse GitHub invalide : {e}"))
}

pub fn install_update(info: AppUpdateInfo, repaint: impl Fn() + Send + 'static) -> Arc<Mutex<AppUpdateState>> {
    let state = Arc::new(Mutex::new(AppUpdateState::Downloading(0.0, "Téléchargement de la mise à jour…".into())));
    let shared = Arc::clone(&state);
    std::thread::spawn(move || {
        let res = run_self_update(&info, &|frac, msg| {
            if let Ok(mut g) = shared.lock() {
                *g = AppUpdateState::Downloading(frac, msg);
            }
            repaint();
        });
        if let Ok(mut g) = shared.lock() {
            *g = match res {
                Ok(()) => AppUpdateState::ReadyToRestart(info.title),
                Err(e) => AppUpdateState::Failed(e),
            };
        }
        repaint();
    });
    state
}

fn run_self_update(info: &AppUpdateInfo, progress: &dyn Fn(f32, String)) -> Result<(), String> {
    #[cfg(not(windows))]
    {
        let _ = (info, progress);
        return Err("Mise à jour automatique réservée à Windows.".into());
    }
    #[cfg(windows)]
    {
        let work = std::env::temp_dir().join("revolation_self_update");
        let _ = fs::remove_dir_all(&work);
        fs::create_dir_all(&work).map_err(|e| format!("Dossier temporaire impossible : {e}"))?;

        let pkg_path = work.join(if info.asset_name.is_empty() { "update.zip" } else { &info.asset_name });
        let agent = crate::platform::https_agent(Duration::from_secs(12), Duration::from_secs(45))?;
        let resp = agent
            .get(&info.download_url)
            .call()
            .map_err(|_| "Téléchargement de la mise à jour interrompu.".to_string())?;
        let total = resp
            .header("Content-Length")
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(info.asset_size)
            .max(1);
        let mut reader = resp.into_reader();
        {
            let mut out = BufWriter::with_capacity(1 << 18, File::create(&pkg_path).map_err(|e| e.to_string())?);
            let mut buf = vec![0u8; 1 << 16];
            let mut done = 0u64;
            loop {
                let n = reader.read(&mut buf).map_err(|_| "Connexion coupée pendant le téléchargement.".to_string())?;
                if n == 0 {
                    break;
                }
                out.write_all(&buf[..n]).map_err(|e| format!("Écriture disque impossible : {e}"))?;
                done += n as u64;
                progress((done as f32 / total as f32).min(0.88), format!("Téléchargement ({} Mo)…", done >> 20));
            }
            out.flush().map_err(|e| e.to_string())?;
        }

        let stage = work.join("stage");
        fs::create_dir_all(&stage).map_err(|e| e.to_string())?;
        let low = pkg_path.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
        if low == "zip" {
            progress(0.92, "Extraction sécurisée de l'archive…".into());
            extract_preserving_user_data(&pkg_path, &stage)?;
        } else if low == "exe" {
            fs::copy(&pkg_path, stage.join("REVOLATION.exe")).map_err(|e| format!("Copie .exe impossible : {e}"))?;
        } else {
            return Err("Format de mise à jour non pris en charge pour l'installation automatique.".into());
        }

        let app_root = project_root();
        let exe = std::env::current_exe().unwrap_or_else(|_| app_root.join("REVOLATION.exe"));
        let cmd_path = work.join("apply_update.cmd");
        let pid = std::process::id();
        let script = format!(
            "@echo off\r\n\
             setlocal\r\n\
             :waitloop\r\n\
             tasklist /FI \"PID eq {pid}\" 2>NUL | find /I \"{pid}\" >NUL\r\n\
             if not errorlevel 1 (\r\n\
                 timeout /t 1 /nobreak >NUL\r\n\
                 goto waitloop\r\n\
             )\r\n\
             xcopy \"{src}\\*\" \"{dst}\\\" /E /Y /I /Q >NUL\r\n\
             start \"\" \"{exe}\"\r\n",
            pid = pid,
            src = stage.display(),
            dst = app_root.display(),
            exe = exe.display(),
        );
        fs::write(&cmd_path, script).map_err(|e| format!("Script de mise à jour impossible : {e}"))?;

        use std::os::windows::process::CommandExt;
        std::process::Command::new("cmd")
            .args(["/C", &cmd_path.to_string_lossy()])
            .creation_flags(0x0800_0000)
            .spawn()
            .map_err(|e| format!("Lancement de l'installateur impossible : {e}"))?;

        progress(1.0, "Mise à jour prête — redémarrage…".into());
        Ok(())
    }
}

fn is_protected_rel(rel: &str) -> bool {
    let low = rel.to_ascii_lowercase();
    for pref in ["roms/", "saves/", "bios/", "parametres/", "covers/", "musique/", "themes/", "achievements/"] {
        if low.starts_with(pref) {
            return true;
        }
    }
    low.starts_with("cores/eden/user/")
        || low.starts_with("cores/eglantine/user/")
        || low.ends_with(".keys")
        || low.ends_with(".nca")
}

fn extract_preserving_user_data(zip_path: &Path, stage: &Path) -> Result<(), String> {
    let mut zip = zip::ZipArchive::new(File::open(zip_path).map_err(|e| e.to_string())?)
        .map_err(|_| "Archive de mise à jour invalide.".to_string())?;
    let strip_prefix = {
        let mut roots = std::collections::HashSet::new();
        for i in 0..zip.len() {
            if let Ok(e) = zip.by_index(i) {
                let c = e.name().replace('\\', "/");
                if let Some(r) = c.split('/').find(|s| !s.is_empty()) {
                    roots.insert(r.to_string());
                    if roots.len() > 1 {
                        break;
                    }
                }
            }
        }
        if roots.len() == 1 {
            let only = roots.into_iter().next().unwrap();
            let has_sub = (0..zip.len()).any(|i| zip.by_index(i).is_ok_and(|e| e.name().replace('\\', "/").starts_with(&format!("{only}/"))));
            has_sub.then_some(only)
        } else {
            None
        }
    };

    for i in 0..zip.len() {
        let mut ent = zip.by_index(i).map_err(|e| format!("Archive abîmée : {e}"))?;
        if ent.is_dir() {
            continue;
        }
        let clean = ent.name().replace('\\', "/");
        if clean.split('/').any(|s| s == ".." || s.contains(':')) {
            continue;
        }
        let rel = match &strip_prefix {
            Some(p) => clean.strip_prefix(&format!("{p}/")).unwrap_or(clean.as_str()),
            None => clean.as_str(),
        };
        if rel.is_empty() || is_protected_rel(rel) {
            continue;
        }
        let out_path: PathBuf = stage.join(rel);
        if let Some(par) = out_path.parent() {
            fs::create_dir_all(par).map_err(|e| e.to_string())?;
        }
        let mut out = File::create(&out_path).map_err(|e| e.to_string())?;
        std::io::copy(&mut ent, &mut out).map_err(|e| format!("Extraction impossible : {e}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_four_part_versions_cleanly() {
        assert_eq!(parse_version("v2.0.0.2"), [2, 0, 0, 2]);
        assert_eq!(parse_version("Ver 2.0.0.10"), [2, 0, 0, 10]);
        assert!(is_newer_version("v2.0.0.3", "2.0.0.2"));
        assert!(is_newer_version("Ver 2.0.0.10", "2.0.0.2"));
        assert!(is_newer_version("v2.1.0", "2.0.0.2"));
        assert!(!is_newer_version("v2.0.0.2", "2.0.0.2"));
        assert!(!is_newer_version("v2.0.0.1", "2.0.0.2"));
    }

    #[test]
    fn picks_latest_prerelease_or_asset_while_ignoring_drafts() {
        let json: Value = serde_json::json!([
            {
                "tag_name": "v2.0.0.4",
                "name": "Ver 2.0.0.4",
                "draft": true,
                "prerelease": true,
                "html_url": "https://github.com/SirchKohai/REVOLATION/releases/tag/v2.0.0.4",
                "body": "",
                "assets": []
            },
            {
                "tag_name": "v2.0.0.3",
                "name": "Ver 2.0.0.3",
                "draft": false,
                "prerelease": true,
                "html_url": "https://github.com/SirchKohai/REVOLATION/releases/tag/v2.0.0.3",
                "body": "Lien téléchargement : https://drive.google.com/file/d/abc123/view\nPayPal : https://paypal.me/SirchKssosCORP",
                "assets": []
            },
            {
                "tag_name": "v2.0.0.2",
                "name": "Ver 2.0.0.2",
                "draft": false,
                "prerelease": true,
                "html_url": "https://github.com/SirchKohai/REVOLATION/releases/tag/v2.0.0.2",
                "body": "",
                "assets": []
            }
        ]);
        let found = pick_latest_update(&json, "2.0.0.2").expect("update should be found");
        assert_eq!(found.tag, "v2.0.0.3");
        assert!(found.prerelease);
        assert_eq!(found.download_url, "https://drive.google.com/file/d/abc123/view");
        assert!(pick_latest_update(&json, "2.0.0.3").is_none());
    }

    #[test]
    fn protected_paths_are_skipped_by_updater() {
        assert!(is_protected_rel("ROMS/Nintendo/Switch/game.nsp"));
        assert!(is_protected_rel("Parametres/settings_native.json"));
        assert!(is_protected_rel("cores/eden/user/keys/prod.keys"));
        assert!(is_protected_rel("cores/eglantine/user/keys/prod.keys"));
        assert!(!is_protected_rel("REVOLATION.exe"));
        assert!(!is_protected_rel("cores/gambatte_libretro.dll"));
    }
}
