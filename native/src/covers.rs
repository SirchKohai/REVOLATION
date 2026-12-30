use crate::config::covers_dir;
use md5::{Digest, Md5};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Debug, Default)]
pub struct CoverProgress {
    pub busy: bool,
    pub total: usize,
    pub processed: usize,
    pub downloaded: usize,
    pub current_title: String,
    pub status: String,
}

pub struct CoverDownloader {
    progress: Arc<Mutex<CoverProgress>>,
    pub revision: Arc<AtomicU64>,
}

impl CoverDownloader {
    pub fn new() -> Self {
        Self {
            progress: Arc::new(Mutex::new(CoverProgress::default())),
            revision: Arc::new(AtomicU64::new(0)),
        }
    }

    pub fn snapshot(&self) -> CoverProgress {
        self.progress.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn is_busy(&self) -> bool {
        self.progress.lock().map(|g| g.busy).unwrap_or(false)
    }

    /// Chemin local de la jaquette en cache pour une ROM donnee.
    pub fn cover_path_for(console_id: &str, rom_path: &Path) -> PathBuf {
        let stem = crate::discs::title(rom_path);
        let safe: String = stem
            .chars()
            .map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' || c == '_' { c } else { '_' })
            .collect();
        covers_dir().join(console_id).join(format!("{}.png", safe.trim()))
    }

    /// Retourne le chemin d'une jaquette deja telechargee si presente sur disque.
    pub fn existing_cover(console_id: &str, rom_path: &Path) -> Option<PathBuf> {
        let p = Self::cover_path_for(console_id, rom_path);
        if p.exists() && fs::metadata(&p).map(|m| m.len() > 128).unwrap_or(false) {
            Some(p)
        } else {
            None
        }
    }

    /// Copie/redimensionne une jaquette locale choisie manuellement par l'utilisateur.
    pub fn set_custom_cover(&self, console_id: &str, rom_path: &Path, img_path: &Path) -> Result<PathBuf, String> {
        let img = image::open(img_path).map_err(|e| format!("Image invalide : {}", e))?;
        let resized = img.thumbnail(420, 420);
        let dest = Self::cover_path_for(console_id, rom_path);
        if let Some(parent) = dest.parent() {
            let _ = fs::create_dir_all(parent);
        }
        resized.save(&dest).map_err(|e| format!("Sauvegarde impossible : {}", e))?;
        self.revision.fetch_add(1, Ordering::Relaxed);
        Ok(dest)
    }

    /// Lance le telechargement asynchrone des jaquettes manquantes (ou forcees).
    /// 100 % public, sans cle API et sans limite de requetes (CDN No-Intro/Redump + Libretro Thumbnails).
    pub fn start_download(&self, jobs: Vec<(String, PathBuf)>, overwrite: bool) {
        if jobs.is_empty() {
            if let Ok(mut p) = self.progress.lock() {
                p.status = "".into();
            }
            return;
        }
        {
            let Ok(mut p) = self.progress.lock() else { return; };
            if p.busy {
                return;
            }
            let pending: Vec<(String, PathBuf)> = if overwrite {
                jobs
            } else {
                jobs.into_iter()
                    .filter(|(cid, rom)| Self::existing_cover(cid, rom).is_none())
                    .collect()
            };
            if pending.is_empty() {
                p.status = "".into();
                return;
            }
            p.busy = true;
            p.total = pending.len();
            p.processed = 0;
            p.downloaded = 0;
            p.current_title.clear();
            p.status = format!("Téléchargement de {} jaquette(s)...", pending.len());

            let prog = Arc::clone(&self.progress);
            let rev = Arc::clone(&self.revision);
            std::thread::spawn(move || {
                run_scraper_worker(pending, prog, rev);
            });
        }
    }
}

/// Depot officiel Libretro Thumbnails (CDN public illimite sur raw.githubusercontent.com).
pub fn libretro_repo_for_console(console_id: &str) -> Option<&'static str> {
    match console_id {
        "gb" => Some("Nintendo_-_Game_Boy"),
        "gbc" => Some("Nintendo_-_Game_Boy_Color"),
        "nes" => Some("Nintendo_-_Nintendo_Entertainment_System"),
        "snes" => Some("Nintendo_-_Super_Nintendo_Entertainment_System"),
        "gba" => Some("Nintendo_-_Game_Boy_Advance"),
        "vb" => Some("Nintendo_-_Virtual_Boy"),
        "n64" => Some("Nintendo_-_Nintendo_64"),
        "gc" => Some("Nintendo_-_GameCube"),
        "wii" => Some("Nintendo_-_Wii"),
        "ps3" => Some("Sony_-_PlayStation_3"),
        "ps4" => Some("Sony_-_PlayStation_4"),
        "x360" => Some("Microsoft_-_Xbox_360"),
        "sms" => Some("Sega_-_Master_System_-_Mark_III"),
        "gg" => Some("Sega_-_Game_Gear"),
        "md" => Some("Sega_-_Mega_Drive_-_Genesis"),
        "mcd" => Some("Sega_-_Mega-CD_-_Sega_CD"),
        "32x" => Some("Sega_-_32X"),
        "saturn" => Some("Sega_-_Saturn"),
        "dc" => Some("Sega_-_Dreamcast"),
        "ps1" => Some("Sony_-_PlayStation"),
        "ps2" => Some("Sony_-_PlayStation_2"),
        "psp" => Some("Sony_-_PlayStation_Portable"),
        "psvita" => Some("Sony_-_PlayStation_Vita"),
        "nds" => Some("Nintendo_-_Nintendo_DS"),
        "3ds" => Some("Nintendo_-_Nintendo_3DS"),
        "xbox" => Some("Microsoft_-_Xbox"),
        _ => None,
    }
}

/// Base officielle No-Intro / Redump (libretro-database sur CDN public illimite, 0 limite API !).
pub fn libretro_dat_path_for_console(console_id: &str) -> Option<&'static str> {
    match console_id {
        "gb" => Some("no-intro/Nintendo%20-%20Game%20Boy.dat"),
        "gbc" => Some("no-intro/Nintendo%20-%20Game%20Boy%20Color.dat"),
        "nes" => Some("no-intro/Nintendo%20-%20Nintendo%20Entertainment%20System.dat"),
        "snes" => Some("no-intro/Nintendo%20-%20Super%20Nintendo%20Entertainment%20System.dat"),
        "gba" => Some("no-intro/Nintendo%20-%20Game%20Boy%20Advance.dat"),
        "vb" => Some("no-intro/Nintendo%20-%20Virtual%20Boy.dat"),
        "n64" => Some("no-intro/Nintendo%20-%20Nintendo%2064.dat"),
        "gc" => Some("redump/Nintendo%20-%20GameCube.dat"),
        "wii" => Some("redump/Nintendo%20-%20Wii.dat"),
        "ps3" => Some("redump/Sony%20-%20PlayStation%203.dat"),
        "x360" => Some("redump/Microsoft%20-%20Xbox%20360.dat"),
        "sms" => Some("no-intro/Sega%20-%20Master%20System%20-%20Mark%20III.dat"),
        "gg" => Some("no-intro/Sega%20-%20Game%20Gear.dat"),
        "md" => Some("no-intro/Sega%20-%20Mega%20Drive%20-%20Genesis.dat"),
        "32x" => Some("no-intro/Sega%20-%2032X.dat"),
        "mcd" => Some("redump/Sega%20-%20Mega-CD%20-%20Sega%20CD.dat"),
        "saturn" => Some("redump/Sega%20-%20Saturn.dat"),
        "dc" => Some("redump/Sega%20-%20Dreamcast.dat"),
        "ps1" => Some("redump/Sony%20-%20PlayStation.dat"),
        "ps2" => Some("redump/Sony%20-%20PlayStation%202.dat"),
        "psp" => Some("redump/Sony%20-%20PlayStation%20Portable.dat"),
        "psvita" => Some("no-intro/Sony%20-%20PlayStation%20Vita.dat"),
        "nds" => Some("no-intro/Nintendo%20-%20Nintendo%20DS.dat"),
        "3ds" => Some("no-intro/Nintendo%20-%20Nintendo%203DS.dat"),
        "xbox" => Some("redump/Microsoft%20-%20Xbox.dat"),
        _ => None,
    }
}

struct ConsoleDat {
    md5_to_name: HashMap<String, String>,
    all_names: Vec<String>,
}

fn build_https_agent() -> Result<ureq::Agent, String> {
    crate::platform::https_agent(Duration::from_secs(12), Duration::from_secs(25))
}

/// Charge ou telecharge la base officielle No-Intro / Redump `.dat` depuis le CDN public Libretro.
/// Zéro appel a `api.github.com` = fonctionne pour un nombre illimite d'utilisateurs publics !
fn load_or_fetch_nointro_dat(agent: &ureq::Agent, console_id: &str) -> Result<ConsoleDat, String> {
    let Some(dat_rel) = libretro_dat_path_for_console(console_id) else {
        return Err(format!("Console {} non prise en charge", console_id));
    };
    let dir = covers_dir().join(console_id);
    let _ = fs::create_dir_all(&dir);
    let cache_file = dir.join("_nointro.dat");

    let text = if let Ok(cached) = fs::read_to_string(&cache_file) {
        if cached.len() > 256 {
            cached
        } else {
            fetch_dat_text(agent, dat_rel, &cache_file)?
        }
    } else {
        fetch_dat_text(agent, dat_rel, &cache_file)?
    };

    let (md5_to_name, all_names) = parse_nointro_dat(&text);
    Ok(ConsoleDat { md5_to_name, all_names })
}

fn fetch_dat_text(agent: &ureq::Agent, dat_rel: &str, cache_file: &Path) -> Result<String, String> {
    let url = format!("https://raw.githubusercontent.com/libretro/libretro-database/master/metadat/{}", dat_rel);
    let resp = agent.get(&url).call().map_err(|e| format!("CDN No-Intro: {}", e))?;
    let mut text = String::new();
    resp.into_reader()
        .take(24 * 1024 * 1024)
        .read_to_string(&mut text)
        .map_err(|e| format!("Lecture DAT: {}", e))?;
    if text.len() > 256 {
        let _ = fs::write(cache_file, &text);
    }
    Ok(text)
}

/// Parse en O(N) un fichier `.dat` No-Intro ou Redump -> (md5 -> nom officiel, liste complete des noms).
pub fn parse_nointro_dat(content: &str) -> (HashMap<String, String>, Vec<String>) {
    let mut md5_to_name = HashMap::new();
    let mut all_names = Vec::new();
    let mut seen_names = HashSet::new();

    let mut in_game = false;
    let mut current_name = String::new();

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.starts_with("game (") || line == "game (" {
            in_game = true;
            current_name.clear();
            continue;
        }
        if !in_game {
            continue;
        }
        if line == ")" {
            in_game = false;
            current_name.clear();
            continue;
        }
        if current_name.is_empty() && line.starts_with("name \"") {
            if let Some(rest) = line.strip_prefix("name \"") {
                if let Some(end) = rest.rfind('"') {
                    let gname = rest[..end].to_string();
                    if seen_names.insert(gname.clone()) {
                        all_names.push(gname.clone());
                    }
                    current_name = gname;
                }
            }
        } else if line.starts_with("rom (") && !current_name.is_empty() {
            if let Some(pos) = line.find(" md5 ") {
                let after = &line[pos + 5..];
                let hex = after.split_whitespace().next().unwrap_or("");
                if hex.len() == 32 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
                    md5_to_name.entry(hex.to_ascii_lowercase()).or_insert_with(|| current_name.clone());
                }
            }
        }
    }

    (md5_to_name, all_names)
}

/// Calcule le(s) MD5 d'une ROM (fichier complet + sans header iNES 16o pour NES / sans header copier 512o pour SNES).
/// Ignore les images CD > 64 Mo pour rester instantane.
fn compute_rom_md5_candidates(rom_path: &Path, console_id: &str) -> Vec<String> {
    let Ok(meta) = fs::metadata(rom_path) else { return Vec::new(); };
    if meta.len() == 0 || meta.len() > 64 * 1024 * 1024 {
        return Vec::new();
    }
    let Ok(bytes) = fs::read(rom_path) else { return Vec::new(); };

    let mut out = Vec::with_capacity(2);
    let md5_hex = |slice: &[u8]| -> String {
        let mut h = Md5::new();
        h.update(slice);
        format!("{:x}", h.finalize())
    };

    // NES : No-Intro hashe sans le header iNES de 16 octets ("NES\x1a")
    if console_id == "nes" && bytes.len() > 16 && &bytes[..4] == b"NES\x1a" {
        out.push(md5_hex(&bytes[16..]));
    }
    // SNES : No-Intro hashe sans le header copier de 512 octets si present
    if console_id == "snes" && bytes.len() > 512 && bytes.len() % 1024 == 512 {
        out.push(md5_hex(&bytes[512..]));
    }
    out.push(md5_hex(&bytes));
    out
}

/// Regle officielle de nommage Libretro Thumbnails : `& * / : ` < > ? \ | "` -> `_`.
pub fn sanitize_libretro_name(name: &str) -> String {
    let base = name.strip_suffix(".png").unwrap_or(name);
    base.chars()
        .map(|c| match c {
            '&' | '*' | '/' | ':' | '`' | '<' | '>' | '?' | '\\' | '|' | '"' => '_',
            _ => c,
        })
        .collect()
}

fn run_scraper_worker(jobs: Vec<(String, PathBuf)>, prog: Arc<Mutex<CoverProgress>>, rev: Arc<AtomicU64>) {
    let agent = match build_https_agent() {
        Ok(a) => a,
        Err(e) => {
            if let Ok(mut p) = prog.lock() {
                p.busy = false;
                p.status = format!("Erreur HTTPS : {}", e);
            }
            return;
        }
    };

    let mut dat_cache: HashMap<String, ConsoleDat> = HashMap::new();
    let mut downloaded = 0usize;

    for (i, (console_id, rom_path)) in jobs.iter().enumerate() {
        let rom_stem = if console_id == "3ds" { crate::n3ds::clean_name(rom_path) } else { crate::discs::title(rom_path) };
        if let Ok(mut p) = prog.lock() {
            p.processed = i;
            p.current_title = rom_stem.clone();
            p.status = format!("[{}/{}] Identification : {}...", i + 1, jobs.len(), rom_stem);
        }

        let Some(repo) = libretro_repo_for_console(console_id) else {
            continue;
        };

        if !dat_cache.contains_key(console_id) {
            if let Ok(mut p) = prog.lock() {
                p.status = format!("Téléchargement base officielle {} (No-Intro/Redump)...", console_id.to_uppercase());
            }
            match load_or_fetch_nointro_dat(&agent, console_id) {
                Ok(dat) => {
                    dat_cache.insert(console_id.clone(), dat);
                }
                Err(e) => {
                    if let Ok(mut p) = prog.lock() {
                        p.status = format!("Base {} indisponible ({})", console_id, e);
                    }
                    continue;
                }
            }
        }

        let Some(dat) = dat_cache.get(console_id) else { continue; };

        // ETAPE 1 : Identification exacte par empreinte MD5 No-Intro / Redump
        // (fonctionne meme si l'utilisateur a renomme le fichier n'importe comment !)
        let mut candidate_names: Vec<String> = Vec::new();
        let mut seen_cands = HashSet::new();
        let mut push_cand = |name: String| {
            let clean = sanitize_libretro_name(&name);
            if !clean.is_empty() && seen_cands.insert(clean.clone()) {
                candidate_names.push(clean);
            }
        };

        let mut md5_title: Option<String> = None;
        for hash in compute_rom_md5_candidates(rom_path, console_id) {
            if let Some(official) = dat.md5_to_name.get(&hash) {
                md5_title = Some(official.clone());
                push_cand(official.clone());
                // Si le titre officiel a un tag (Rev 1)/(SGB Enhanced), ajouter aussi sa version sans revision
                let no_rev = strip_rev_tag(official);
                if no_rev != *official {
                    push_cand(no_rev);
                }
                break;
            }
        }

        // ETAPE 2 : Candidats fuzzy sur le catalogue officiel No-Intro/Redump
        // (pour les ROM hacks, traductions FR ou dumps dont le MD5 differe)
        let query = md5_title.as_deref().unwrap_or(&rom_stem);
        for best in find_best_boxarts(query, &dat.all_names, 4) {
            push_cand(best.to_string());
        }
        if md5_title.is_some() {
            for best in find_best_boxarts(&rom_stem, &dat.all_names, 2) {
                push_cand(best.to_string());
            }
        }

        // ETAPE 3 : Telechargement sur CDN Libretro Thumbnails :
        // Cascade Named_Boxarts -> Named_Titles -> Named_Snaps (avec suivi automatique des symlinks Git!)
        let mut found_bytes: Option<Vec<u8>> = None;
        'outer: for folder in ["Named_Boxarts", "Named_Titles", "Named_Snaps"] {
            for cname in &candidate_names {
                let fname = format!("{}.png", cname);
                if let Some(bytes) = fetch_libretro_png_follow_symlink(&agent, repo, folder, &fname, 2) {
                    found_bytes = Some(bytes);
                    break 'outer;
                }
            }
        }

        // Jeu PlayStation 3 ou PlayStation 4 inconnu du catalogue : l'icône qu'il porte dans son dossier.
        if found_bytes.is_none() && rom_path.is_dir() {
            found_bytes = ["PS3_GAME/ICON0.PNG", "ICON0.PNG", "sce_sys/icon0.png"].iter().find_map(|n| fs::read(rom_path.join(n)).ok());
        }

        if let Some(bytes) = found_bytes {
            let dest = CoverDownloader::cover_path_for(console_id, rom_path);
            if let Some(parent) = dest.parent() {
                let _ = fs::create_dir_all(parent);
            }
            if let Ok(img) = image::load_from_memory(&bytes) {
                if img.thumbnail(420, 420).save(&dest).is_ok() {
                    downloaded += 1;
                    rev.fetch_add(1, Ordering::Relaxed);
                    if let Ok(mut p) = prog.lock() {
                        p.downloaded = downloaded;
                    }
                }
            }
        }
    }

    if let Ok(mut p) = prog.lock() {
        p.busy = false;
        p.processed = jobs.len();
        p.downloaded = downloaded;
        p.current_title.clear();
        p.status = format!("Terminé : {}/{} jaquette(s) téléchargée(s) !", downloaded, jobs.len());
    }
    rev.fetch_add(1, Ordering::Relaxed);
}

fn strip_rev_tag(name: &str) -> String {
    let mut s = name.to_string();
    while let Some(start) = s.find(" (Rev ") {
        if let Some(end_rel) = s[start + 1..].find(')') {
            s.replace_range(start..(start + 1 + end_rel + 1), "");
        } else {
            break;
        }
    }
    s.trim().to_string()
}

/// Telecharge un PNG sur le CDN public Libretro Thumbnails et suit automatiquement les symlinks Git.
fn fetch_libretro_png_follow_symlink(
    agent: &ureq::Agent,
    repo: &str,
    folder: &str,
    filename: &str,
    depth: u8,
) -> Option<Vec<u8>> {
    let encoded = encode_url_path_segment(filename);
    let raw_url = format!(
        "https://raw.githubusercontent.com/libretro-thumbnails/{}/master/{}/{}",
        repo, folder, encoded
    );
    let resp = agent.get(&raw_url).call().ok()?;
    let mut bytes = Vec::new();
    resp.into_reader().take(8 * 1024 * 1024).read_to_end(&mut bytes).ok()?;

    // Suivi automatique des symlinks Git (ex: "(Rev 1).png" contenant le nom du vrai .png)
    if bytes.len() > 4 && bytes.len() < 512 && depth > 0 {
        if let Ok(txt) = std::str::from_utf8(&bytes) {
            let target = txt.trim().trim_start_matches("./");
            if target.ends_with(".png") && !target.contains('\n') && target != filename {
                let target_name = target.rsplit('/').next().unwrap_or(target);
                return fetch_libretro_png_follow_symlink(agent, repo, folder, target_name, depth - 1);
            }
        }
    }

    let is_png = bytes.len() > 24 && &bytes[..4] == b"\x89PNG";
    let is_jpg = bytes.len() > 24 && bytes[0] == 0xFF && bytes[1] == 0xD8;
    if is_png || is_jpg {
        Some(bytes)
    } else {
        None
    }
}

fn strip_brackets(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut depth_p = 0i32;
    let mut depth_b = 0i32;
    for ch in s.chars() {
        match ch {
            '(' => depth_p += 1,
            ')' => depth_p = (depth_p - 1).max(0),
            '[' => depth_b += 1,
            ']' => depth_b = (depth_b - 1).max(0),
            _ if depth_p == 0 && depth_b == 0 => out.push(ch),
            _ => {}
        }
    }
    out
}

fn fold_accents(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'à' | 'á' | 'â' | 'ä' | 'ã' | 'å' => 'a',
            'è' | 'é' | 'ê' | 'ë' => 'e',
            'ì' | 'í' | 'î' | 'ï' => 'i',
            'ò' | 'ó' | 'ô' | 'ö' | 'õ' => 'o',
            'ù' | 'ú' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            _ => c,
        })
        .collect()
}

fn normalize_tokens(name: &str) -> Vec<String> {
    let base = name.strip_suffix(".png").unwrap_or(name);
    let clean = strip_brackets(base).to_lowercase();
    let clean = fold_accents(&clean);
    let spaced: String = clean
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' })
        .collect();
    let stop: HashSet<&str> = ["the", "le", "la", "les", "de", "du", "des", "version", "edition", "rom"].into_iter().collect();
    spaced
        .split_whitespace()
        .filter(|t| !stop.contains(*t))
        .map(|t| t.to_string())
        .collect()
}

fn expand_fr_en_variants(tokens: &[String]) -> Vec<Vec<String>> {
    let mut variants = vec![tokens.to_vec()];
    let mut translated = Vec::with_capacity(tokens.len());
    let mut changed = false;
    for t in tokens {
        let mapped = match t.as_str() {
            "rouge" => "red",
            "bleu" | "bleue" => "blue",
            "jaune" => "yellow",
            "or" => "gold",
            "argent" => "silver",
            "cristal" => "crystal",
            "rubis" => "ruby",
            "saphir" => "sapphire",
            "emeraude" => "emerald",
            "vert" | "verte" => "green",
            "feu" => "fire",
            "feuille" => "leaf",
            other => other,
        };
        if mapped != t {
            changed = true;
        }
        translated.push(mapped.to_string());
    }
    if changed {
        variants.push(translated);
    }
    variants
}

fn main_title_prefix(name: &str) -> String {
    let base = name.strip_suffix(".png").unwrap_or(name);
    let clean = fold_accents(&strip_brackets(base).to_lowercase());
    let head = clean.split(" - ").next().unwrap_or(&clean);
    let head = head.split(':').next().unwrap_or(head);
    head.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn find_best_boxarts<'a>(rom_stem: &str, candidates: &'a [String], limit: usize) -> Vec<&'a str> {
    let rom_tokens = normalize_tokens(rom_stem);
    if rom_tokens.is_empty() {
        return Vec::new();
    }
    let rom_variants = expand_fr_en_variants(&rom_tokens);
    let rom_lower = fold_accents(&strip_brackets(rom_stem).to_lowercase());
    let rom_prefix = main_title_prefix(rom_stem);

    let mut scored: Vec<(f32, usize, &'a str)> = Vec::new();

    for cand in candidates {
        let cand_tokens = normalize_tokens(cand);
        if cand_tokens.is_empty() {
            continue;
        }
        let cand_set: HashSet<&str> = cand_tokens.iter().map(|s| s.as_str()).collect();

        let mut best_sim = 0.0_f32;
        for rv in &rom_variants {
            let rset: HashSet<&str> = rv.iter().map(|s| s.as_str()).collect();
            let inter = rset.intersection(&cand_set).count() as f32;
            if inter == 0.0 {
                continue;
            }
            let union = (rset.len() + cand_set.len()) as f32 - inter;
            let jaccard = inter / union.max(1.0);
            let coverage = inter / (rset.len() as f32).max(1.0);
            let mut sim = jaccard * 0.65 + coverage * 0.35;
            if coverage >= 0.999 {
                sim += 0.14;
            }
            if sim > best_sim {
                best_sim = sim;
            }
        }

        let cand_prefix = main_title_prefix(cand);
        if !rom_prefix.is_empty() && rom_prefix.len() >= 4 && rom_prefix == cand_prefix {
            best_sim += 0.34;
        }

        if best_sim < 0.42 {
            continue;
        }

        let cand_clean = fold_accents(&strip_brackets(cand.strip_suffix(".png").unwrap_or(cand)).to_lowercase());
        if cand_clean.trim() == rom_lower.trim() {
            best_sim += 0.32;
        }

        if cand.contains("(France)") || cand.contains("France") {
            best_sim += 0.09;
        } else if cand.contains("(Europe)") || cand.contains("Europe") {
            best_sim += 0.06;
        } else if cand.contains("(USA)") || cand.contains("USA") {
            best_sim += 0.04;
        } else if cand.contains("(World)") {
            best_sim += 0.03;
        }

        if cand.contains("(Rev ") {
            best_sim -= 0.05;
        }
        if cand.contains("[Hack") || cand.contains("(Unl)") || cand.contains("(Pirate)") {
            best_sim -= 0.25;
        }
        if cand.contains("(Beta)") || cand.contains("(Proto)") || cand.contains("(Demo)") || cand.contains("(Sample)") {
            best_sim -= 0.15;
        } else if cand.contains("(Japan)") && !cand.contains("USA") && !cand.contains("Europe") {
            best_sim -= 0.04;
        }

        if best_sim >= 0.48 {
            scored.push((best_sim, cand.len(), cand.as_str()));
        }
    }

    scored.sort_by(|a, b| {
        b.0.partial_cmp(&a.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.1.cmp(&b.1))
    });
    scored.into_iter().take(limit).map(|(_, _, name)| name).collect()
}

fn encode_url_path_segment(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 16);
    for b in s.as_bytes() {
        let ch = *b as char;
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.' | '~') {
            out.push(ch);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_nointro_dat_parser_and_sanitize() {
        let sample = r#"
game (
	name "Pingu - Sekai de 1ban Genki na Penguin (Japan)"
	region "Japan"
	rom ( name "Pingu - Sekai de 1ban Genki na Penguin (Japan).gb" size 262144 crc A8DD80C6 md5 4202E3486B95AB9A5718830B2AA9B7F6 sha1 3EE536AD6CEE67DB12DE648B60E4E71E50A072AC )
)
game (
	name "Tom & Jerry (USA)"
	rom ( name "Tom & Jerry (USA).gb" size 131072 crc 11111111 md5 0123456789ABCDEF0123456789ABCDEF )
)
"#;
        let (md5_map, names) = parse_nointro_dat(sample);
        assert_eq!(names.len(), 2);
        assert_eq!(
            md5_map.get("4202e3486b95ab9a5718830b2aa9b7f6").map(|s| s.as_str()),
            Some("Pingu - Sekai de 1ban Genki na Penguin (Japan)")
        );
        assert_eq!(sanitize_libretro_name("Tom & Jerry: Frantic Antics! (USA)"), "Tom _ Jerry_ Frantic Antics! (USA)");
        assert_eq!(strip_rev_tag("Super Mario Land (World) (Rev 1)"), "Super Mario Land (World)");
    }

    #[test]
    fn test_fuzzy_boxart_matching_fr_en() {
        let cands = vec![
            "Pokemon - Red Version (USA, Europe) (SGB Enhanced)".to_string(),
            "Pokemon - Version Rouge (France) (SGB Enhanced)".to_string(),
            "Super Mario Land (World) (Rev 1)".to_string(),
            "Super Mario Land (World)".to_string(),
            "Super Mario Land 2 - 6 Golden Coins (USA, Europe) (Rev 1)".to_string(),
            "Super Mario Land 2 - 6 Golden Coins (USA, Europe)".to_string(),
            "Pingu - Sekai de 1ban Genki na Penguin (Japan)".to_string(),
            "Sonic The Hedgehog 2 (World)".to_string(),
        ];
        assert_eq!(
            find_best_boxarts("Pokemon Rouge (F) [!]", &cands, 1).first().copied(),
            Some("Pokemon - Version Rouge (France) (SGB Enhanced)")
        );
        assert_eq!(
            find_best_boxarts("Super Mario Land", &cands, 1).first().copied(),
            Some("Super Mario Land (World)")
        );
        assert_eq!(
            find_best_boxarts("Super Mario Land 2 - 6 Golden Coins", &cands, 1).first().copied(),
            Some("Super Mario Land 2 - 6 Golden Coins (USA, Europe)")
        );
        assert_eq!(
            find_best_boxarts("Pingu - The Most Cheerful Penguin in the World", &cands, 1).first().copied(),
            Some("Pingu - Sekai de 1ban Genki na Penguin (Japan)")
        );
    }
}
