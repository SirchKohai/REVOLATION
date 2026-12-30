//! Jeux Nintendo 3DS : reconnaît les copies chiffrées, les déchiffre avec les clés fournies par le joueur et
//! installe les mises à jour et contenus supplémentaires (fichiers .cia) là où Azahar les cherche.
//!
//! Aucune clé n'est livrée avec l'application : elles viennent du fichier `aes_keys.txt` tiré de sa propre console.

use aes::cipher::{BlockDecryptMut, KeyIvInit, StreamCipher, StreamCipherSeek};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

type Ctr = ctr::Ctr128BE<aes::Aes128>;
type Cbc = cbc::Decryptor<aes::Aes128>;
type Key = [u8; 16];

const UNIT: u64 = 0x200;
const CHUNK: usize = 1 << 20;

/// Dossier de paramètres Azahar dans REVOLATION (`sysdata/`, `nand/`, `luma/`).
pub fn params_azahar_dir() -> PathBuf {
    crate::config::console_params_dir("3ds").join("azahar")
}

/// Dossier du moteur Azahar qui contient `aes_keys.txt` et `seeddb.bin`.
pub fn keys_dir() -> PathBuf {
    params_azahar_dir().join("sysdata")
}

/// Dossier actif utilisé par `azahar_libretro.dll` (`SAVES/Nintendo/Nintendo 3DS/Azahar`).
pub fn azahar_user_dir() -> PathBuf {
    crate::config::console_saves_dir("3ds").join("Azahar")
}

/// Carte SD de la console émulée.
fn sd_titles() -> PathBuf {
    let zeros = "0".repeat(32);
    azahar_user_dir().join("sdmc").join("Nintendo 3DS").join(&zeros).join(&zeros).join("title")
}

/// Mémoire interne (NAND) de la console émulée (`00040010` / `00040030` / applets système).
fn nand_titles() -> PathBuf {
    let zeros = "0".repeat(32);
    azahar_user_dir().join("nand").join(&zeros).join("title")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Jouable telle quelle.
    Ready,
    Encrypted,
    /// Fichier d'installation : jeu, mise à jour ou contenu supplémentaire.
    Package,
}

pub fn kind(path: &Path) -> Kind {
    let read = || -> io::Result<Kind> {
        let mut f = File::open(path)?;
        let mut head = [0u8; 0x200];
        f.read_exact(&mut head)?;
        if &head[0x100..0x104] == b"NCSD" {
            let Some(&(offset, _)) = partitions(&head).first() else { return Ok(Kind::Ready) };
            f.seek(SeekFrom::Start(offset))?;
            f.read_exact(&mut head)?;
        }
        if &head[0x100..0x104] == b"NCCH" {
            return Ok(if head[0x18F] & 4 == 0 { Kind::Encrypted } else { Kind::Ready });
        }
        let is_cia = le32(&head, 0) == 0x2020 && path.extension().is_some_and(|e| e.eq_ignore_ascii_case("cia"));
        Ok(if is_cia { Kind::Package } else { Kind::Ready })
    };
    read().unwrap_or(Kind::Ready)
}

fn le32(b: &[u8], at: usize) -> u64 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as u64
}

fn be<const N: usize>(b: &[u8], at: usize) -> u64 {
    b[at..at + N].iter().fold(0, |n, &x| n << 8 | x as u64)
}

/// (début, taille) des parties d'une cartouche.
fn partitions(ncsd: &[u8]) -> Vec<(u64, u64)> {
    (0..8).map(|i| (le32(ncsd, 0x120 + i * 8) * UNIT, le32(ncsd, 0x124 + i * 8) * UNIT)).filter(|p| p.1 > 0).collect()
}

/// Clés du joueur, au format d'`aes_keys.txt` : `slot0x2CKeyX=…`, `generator=…`, `common0=…`.
#[derive(Default, Clone)]
pub struct Keys {
    named: HashMap<String, Key>,
    seeds: HashMap<u64, Key>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeysState {
    Missing,
    Incomplete(Vec<&'static str>),
    Ready,
}

impl Keys {
    pub fn load(dir: &Path) -> Self {
        let alt = azahar_user_dir().join("sysdata");
        Self::load_dirs(&[alt.as_path(), dir])
    }

    fn load_dirs(dirs: &[&Path]) -> Self {
        let mut k = Self::default();
        for &root in dirs {
            for name in ["keys.txt", "aes_keys.txt"] {
                if let Ok(txt) = fs::read_to_string(root.join(name)) {
                    k.read_text(&txt);
                }
            }
            if let Ok(db) = fs::read(root.join("seeddb.bin")) {
                for e in db.get(16..).unwrap_or_default().chunks_exact(32) {
                    k.seeds.insert(u64::from_le_bytes(e[..8].try_into().unwrap()), e[8..24].try_into().unwrap());
                }
            }
        }
        k
    }

    fn read_text(&mut self, text: &str) {
        let text = text.trim_start_matches('\u{feff}');
        for line in text.lines() {
            let line = line.split('#').next().unwrap_or_default();
            let Some((name, value)) = line.split_once('=') else { continue };
            let hex: String = value.chars().filter(|c| !c.is_whitespace()).collect();
            let hex = hex.strip_prefix("0x").or_else(|| hex.strip_prefix("0X")).unwrap_or(&hex);
            if hex.len() != 32 || !hex.is_ascii() {
                continue;
            }
            if let Ok(key) = u128::from_str_radix(hex, 16) {
                let clean = name.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}').to_ascii_lowercase();
                self.named.insert(clean, key.to_be_bytes());
            }
        }
    }

    fn has_any(&self, names: &[&str]) -> bool {
        names.iter().any(|n| self.named.contains_key(&n.to_ascii_lowercase()))
    }

    fn get(&self, names: &[&str]) -> Result<Key, String> {
        names.iter().find_map(|n| self.named.get(&n.to_ascii_lowercase())).copied().ok_or_else(|| {
            if self.named.is_empty() {
                "Clés de la 3DS absentes : ajoute ton fichier aes_keys.txt dans les paramètres de la 3DS, rubrique BIOS, ou une copie déjà déchiffrée du jeu.".into()
            } else {
                format!("Il manque la clé « {} » dans aes_keys.txt.", names[0])
            }
        })
    }

    /// Clé finale d'un emplacement, calculée comme le fait la puce de la console.
    fn normal(&self, slot: &str, y: Key) -> Result<Key, String> {
        let x = u128::from_be_bytes(self.get(&[&format!("slot0x{slot}KeyX")])?);
        let c = u128::from_be_bytes(self.get(&["generator", "generatorConstant"])?);
        Ok((x.rotate_left(2) ^ u128::from_be_bytes(y)).wrapping_add(c).rotate_left(87).to_be_bytes())
    }

    fn title_key(&self, ticket: &[u8]) -> Result<Key, String> {
        let index = ticket[0xB1];
        let common = if let Ok(pre) = self.get(&[&format!("common{index}KeyN")]) {
            pre
        } else if index == 0 && self.has_any(&["slot0x3DKeyN"]) && !self.has_any(&["generator", "generatorConstant"]) {
            self.get(&["slot0x3DKeyN"])?
        } else {
            let y = self.get(&[&format!("common{index}"), &format!("common{index}Y"), &format!("common{index}KeyY")])?;
            self.normal("3D", y)?
        };
        let mut iv = [0u8; 16];
        iv[..8].copy_from_slice(&ticket[0x9C..0xA4]);
        let mut key: Key = ticket[0x7F..0x8F].try_into().unwrap();
        cbc_decrypt(&mut Cbc::new(&common.into(), &iv.into()), &mut key);
        Ok(key)
    }
}

/// Liste des champs indispensables manquants dans un jeu de clés `Keys`.
fn missing_keys(k: &Keys) -> Vec<&'static str> {
    let mut missing = Vec::new();
    if !k.has_any(&["generator", "generatorConstant"]) {
        missing.push("generator");
    }
    for (label, alts) in [
        ("slot0x3DKeyX", &["slot0x3DKeyX"][..]),
        ("common0", &["common0", "common0Y", "common0KeyY"][..]),
        ("slot0x2CKeyX", &["slot0x2CKeyX"][..]),
        ("slot0x25KeyX", &["slot0x25KeyX"][..]),
        ("slot0x18KeyX", &["slot0x18KeyX"][..]),
        ("slot0x1BKeyX", &["slot0x1BKeyX"][..]),
    ] {
        if !k.has_any(alts) {
            missing.push(label);
        }
    }
    missing
}

/// Indique si le texte d'un fichier `aes_keys.txt` / `keys.txt` contient toutes les clés indispensables.
pub fn keys_ready_in_text(raw: &str) -> bool {
    let mut k = Keys::default();
    k.read_text(raw);
    missing_keys(&k).is_empty()
}

/// Indique si le fichier `aes_keys.txt` / `keys.txt` installé contient bien les clés nécessaires au déchiffrement.
pub fn keys_health() -> KeysState {
    let dirs = [keys_dir(), azahar_user_dir().join("sysdata")];
    let has_file = dirs.iter().any(|d| ["aes_keys.txt", "keys.txt"].iter().any(|n| d.join(n).is_file()));
    if !has_file {
        return KeysState::Missing;
    }
    let k = Keys::load(&keys_dir());
    if k.named.is_empty() {
        return KeysState::Incomplete(vec!["aes_keys.txt (aucune clé lisible)"]);
    }
    let missing = missing_keys(&k);
    if missing.is_empty() {
        KeysState::Ready
    } else {
        KeysState::Incomplete(missing)
    }
}

/// Convertit un `aes_keys.txt` (Citra) vers `keys.txt` attendu par Azahar (`generator=` -> `generatorConstant=`).
pub fn normalize_keys_for_azahar(raw: &str) -> String {
    let text = raw.trim_start_matches('\u{feff}');
    let mut out = String::with_capacity(text.len() + 16);
    for line in text.lines() {
        let (code, comment) = match line.find('#') {
            Some(i) => (&line[..i], &line[i..]),
            None => (line, ""),
        };
        if let Some((k, v)) = code.split_once('=') {
            if k.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}').eq_ignore_ascii_case("generator") {
                out.push_str("generatorConstant=");
                out.push_str(v.trim());
                if !comment.is_empty() {
                    out.push(' ');
                    out.push_str(comment);
                }
                out.push('\n');
                continue;
            }
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

fn cbc_decrypt(cipher: &mut Cbc, data: &mut [u8]) {
    for block in data.chunks_exact_mut(16) {
        cipher.decrypt_block_mut(aes::Block::from_mut_slice(block));
    }
}

/// Morceau à déchiffrer dans une partie : `start..end`, compteur commun à toute la zone commençant à `zone`.
struct Span {
    start: u64,
    end: u64,
    zone: u64,
    key: Key,
    iv: Key,
}

/// Déchiffrement d'une partie de jeu (NCCH).
struct Ncch {
    spans: Vec<Span>,
    /// Sommes de contrôle connues d'avance : elles révèlent aussitôt une mauvaise clé.
    checks: Vec<(u64, u64, [u8; 32])>,
}

impl Ncch {
    /// `head` : en-tête de la partie, corrigé pour annoncer un contenu déchiffré. `exefs_head` : table des
    /// fichiers de l'ExeFS, encore chiffrée.
    fn prepare(head: &mut [u8], exefs_head: &[u8], keys: &Keys) -> Result<Option<Self>, String> {
        let (method, flags) = (head[0x18B], head[0x18F]);
        if &head[0x100..0x104] != b"NCCH" || flags & 4 != 0 {
            return Ok(None);
        }
        let y: Key = head[..16].try_into().unwrap();
        let (first, second) = if flags & 1 != 0 {
            // Clé fixe de certains logiciels : des zéros.
            ([0; 16], [0; 16])
        } else {
            let slot = match method {
                0 => "2C",
                1 => "25",
                0x0A => "18",
                0x0B => "1B",
                m => return Err(format!("Protection inconnue ({m:#x}).")),
            };
            let mut y2 = y;
            if flags & 0x20 != 0 {
                let program = u64::from_le_bytes(head[0x118..0x120].try_into().unwrap());
                let seed = keys.seeds.get(&program).ok_or("Ce jeu demande aussi le fichier seeddb.bin, à ajouter au même endroit qu'aes_keys.txt.")?;
                y2 = Sha256::new().chain_update(y).chain_update(seed).finalize()[..16].try_into().unwrap();
            }
            (keys.normal("2C", y)?, keys.normal(slot, y2)?)
        };

        let (partition, version): (Key, u8) = {
            let mut p = [0u8; 16];
            p[..8].copy_from_slice(&head[0x108..0x110]);
            (p, head[0x112])
        };
        let iv = |zone: u8, offset: u64| {
            let mut iv = partition;
            if version == 1 {
                iv[12..].copy_from_slice(&(offset as u32).to_be_bytes());
            } else {
                iv[..8].reverse();
                iv[8] = zone;
            }
            iv
        };
        let hash = |at: usize| -> [u8; 32] { head[at..at + 0x20].try_into().unwrap() };
        let mut n = Self { spans: Vec::new(), checks: Vec::new() };
        if le32(head, 0x180) > 0 {
            n.spans.push(Span { start: 0x200, end: 0xA00, zone: 0x200, key: first, iv: iv(1, 0x200) });
            n.checks.push((0x200, 0x600, hash(0x160)));
        }
        let (exefs, exefs_len) = (le32(head, 0x1A0) * UNIT, le32(head, 0x1A4) * UNIT);
        if exefs_len > 0 {
            let iv = iv(2, exefs);
            let mut table = exefs_head.to_vec();
            Ctr::new(&first.into(), &iv.into()).apply_keystream(&mut table);
            // Seuls les fichiers « icon » et « banner » gardent la première clé.
            let mut files: Vec<(u64, u64, bool)> = table[..160]
                .chunks_exact(16)
                .filter(|e| le32(e, 12) > 0)
                .map(|e| (exefs + 0x200 + le32(e, 8), le32(e, 12), e.starts_with(b"icon\0") || e.starts_with(b"banner\0")))
                .collect();
            files.sort();
            let end = exefs + exefs_len;
            let mut at = exefs;
            let mut span = |start: u64, end: u64, key: Key| {
                if start < end {
                    n.spans.push(Span { start, end, zone: exefs, key, iv });
                }
            };
            for (start, len, common) in files {
                let stop = (start + len.next_multiple_of(UNIT)).min(end);
                if start < at || stop <= start {
                    return Err("Les clés ne correspondent pas à ce jeu.".into());
                }
                span(at, start, first);
                span(start, stop, if common { first } else { second });
                at = stop;
            }
            span(at, end, first);
            n.checks.push((exefs, exefs + le32(head, 0x1A8) * UNIT, hash(0x1C0)));
        }
        let (romfs, romfs_len) = (le32(head, 0x1B0) * UNIT, le32(head, 0x1B4) * UNIT);
        if romfs_len > 0 {
            n.spans.push(Span { start: romfs, end: romfs + romfs_len, zone: romfs, key: second, iv: iv(3, romfs) });
            n.checks.push((romfs, romfs + le32(head, 0x1B8) * UNIT, hash(0x1E0)));
        }
        n.checks.retain(|c| c.1 > c.0 && c.1 - c.0 <= 64 << 20);
        head[0x18B] = 0;
        head[0x18F] = flags & !0x21 | 4;
        Ok(Some(n))
    }

    fn apply(&self, offset: u64, data: &mut [u8]) {
        let end = offset + data.len() as u64;
        for s in self.spans.iter().filter(|s| s.start < end && s.end > offset) {
            let (a, b) = (s.start.max(offset), s.end.min(end));
            let mut ctr = Ctr::new(&s.key.into(), &s.iv.into());
            ctr.seek(a - s.zone);
            ctr.apply_keystream(&mut data[(a - offset) as usize..(b - offset) as usize]);
        }
    }
}

/// Avancement d'une tâche, partagé avec l'interface.
#[derive(Default)]
pub struct Progress {
    pub done: AtomicU64,
    pub total: AtomicU64,
    pub cancel: AtomicBool,
    pub label: Mutex<String>,
}

impl Progress {
    pub fn fraction(&self) -> f32 {
        (self.done.load(Ordering::Relaxed) as f64 / self.total.load(Ordering::Relaxed).max(1) as f64).min(1.0) as f32
    }

    fn add(&self, n: u64) -> Result<(), String> {
        self.done.fetch_add(n, Ordering::Relaxed);
        if self.cancel.load(Ordering::Relaxed) {
            return Err(CANCELLED.into());
        }
        Ok(())
    }
}

pub const CANCELLED: &str = "Annulé.";

fn text(e: io::Error) -> String {
    match e.kind() {
        io::ErrorKind::UnexpectedEof => "Le fichier est incomplet.".into(),
        io::ErrorKind::StorageFull => "Il n'y a plus de place sur le disque.".into(),
        _ => format!("Lecture ou écriture impossible : {e}"),
    }
}

/// Première couche des paquets (clé du titre et vecteur) ; `None` pour une cartouche.
type Outer = Option<(Key, Key)>;

/// Lit `len` octets à partir de `start` et enlève la première couche.
fn read_at<R: Read + Seek>(src: &mut R, base: u64, start: u64, len: usize, outer: &Outer) -> Result<Vec<u8>, String> {
    let mut data = vec![0u8; len];
    let before = if outer.is_some() { start.min(16) } else { 0 };
    src.seek(SeekFrom::Start(base + start - before)).map_err(text)?;
    if let Some((key, mut iv)) = *outer {
        if before == 16 {
            src.read_exact(&mut iv).map_err(text)?;
        }
        src.read_exact(&mut data).map_err(text)?;
        cbc_decrypt(&mut Cbc::new(&key.into(), &iv.into()), &mut data);
    } else {
        src.read_exact(&mut data).map_err(text)?;
    }
    Ok(data)
}

/// Une partie de jeu dans le fichier lu.
struct Source {
    base: u64,
    size: u64,
    outer: Outer,
    /// Somme attendue une fois la première couche enlevée.
    sha: Option<[u8; 32]>,
}

/// Copie une partie vers `out`, entièrement déchiffrée.
fn copy_part<R: Read + Seek>(src: &mut R, part: &Source, keys: &Keys, out: &mut impl Write, p: &Progress) -> Result<(), String> {
    let Source { base, size, outer, sha } = part;
    let (base, size) = (*base, *size);
    let mut ncch = None;
    let mut head = Vec::new();
    if size >= 0x200 {
        head = read_at(src, base, 0, 0x200, outer)?;
        if &head[0x100..0x104] == b"NCCH" {
            let exefs = le32(&head, 0x1A0) * UNIT;
            let table = if exefs > 0 && exefs + 0x200 <= size { read_at(src, base, exefs, 0x200, outer)? } else { vec![0; 0x200] };
            ncch = Ncch::prepare(&mut head, &table, keys)?;
        }
    }
    if let Some(n) = &ncch {
        for (a, b, hash) in n.checks.iter().filter(|c| c.1 <= size) {
            let mut data = read_at(src, base, *a, (b - a) as usize, outer)?;
            n.apply(*a, &mut data);
            if Sha256::digest(&data)[..] != hash[..] {
                return Err("Les clés ne correspondent pas à ce jeu, ou le fichier est abîmé.".into());
            }
        }
    }
    src.seek(SeekFrom::Start(base)).map_err(text)?;
    let mut cbc = outer.map(|(key, iv)| Cbc::new(&key.into(), &iv.into()));
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; CHUNK];
    let mut at = 0u64;
    while at < size {
        let n = (size - at).min(CHUNK as u64) as usize;
        let data = &mut buf[..n];
        src.read_exact(data).map_err(text)?;
        if let Some(c) = &mut cbc {
            cbc_decrypt(c, data);
        }
        if sha.is_some() {
            hasher.update(&*data);
        }
        if let Some(nc) = &ncch {
            nc.apply(at, data);
            if at == 0 {
                data[..0x200].copy_from_slice(&head);
            }
        }
        out.write_all(data).map_err(text)?;
        at += n as u64;
        p.add(n as u64)?;
    }
    if sha.is_some_and(|s| hasher.finalize()[..] != s) {
        return Err("Le fichier est abîmé, ou les clés ne sont pas les bonnes.".into());
    }
    Ok(())
}

fn copy_raw(src: &mut File, start: u64, len: u64, out: &mut impl Write, p: &Progress) -> Result<(), String> {
    src.seek(SeekFrom::Start(start)).map_err(text)?;
    let mut buf = vec![0u8; CHUNK];
    let mut left = len;
    while left > 0 {
        let n = left.min(CHUNK as u64) as usize;
        src.read_exact(&mut buf[..n]).map_err(text)?;
        out.write_all(&buf[..n]).map_err(text)?;
        left -= n as u64;
        p.add(n as u64)?;
    }
    Ok(())
}

/// Écrit d'abord à côté : un arrêt en cours de route ne laisse jamais un jeu à moitié écrit.
fn write_file(dest: &Path, fill: impl FnOnce(&mut BufWriter<File>) -> Result<(), String>) -> Result<(), String> {
    if let Some(dir) = dest.parent() {
        fs::create_dir_all(dir).map_err(text)?;
    }
    let mut name = dest.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    let temp = dest.with_file_name(name);
    let written = File::create(&temp).map_err(text).and_then(|f| {
        let mut out = BufWriter::with_capacity(CHUNK, f);
        fill(&mut out)?;
        out.flush().map_err(text)
    });
    let res = written.and_then(|_| fs::rename(&temp, dest).map_err(text));
    if res.is_err() {
        let _ = fs::remove_file(&temp);
    }
    res
}

const DECRYPTED: &str = " (déchiffré)";

/// Nom du jeu sans ce qu'ajoutent les outils de déchiffrement : « Jeu Game-decrypted.cia » donne « Jeu ».
pub fn clean_name(path: &Path) -> String {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let mut name = stem.trim_end_matches(DECRYPTED).trim_end();
    let cut = |s: &str, end: &str| s.len().checked_sub(end.len()).filter(|&i| s.is_char_boundary(i) && s[i..].eq_ignore_ascii_case(end));
    let found = ["-decrypted", "_decrypted", " decrypted", " (decrypted)", " [decrypted]"].iter().find_map(|e| cut(name, e));
    if let Some(i) = found {
        name = name[..i].trim_end();
        if let Some(i) = [" Game", " Demo", " Patch", " DLC", " System"].iter().find_map(|e| cut(name, e)) {
            name = name[..i].trim_end();
        }
    }
    if name.is_empty() { stem.into_owned() } else { name.to_string() }
}

/// Nom libre dans la bibliothèque : le fichier d'origine n'est jamais remplacé.
fn free_name(games: &Path, src: &Path, ext: &str) -> PathBuf {
    let stem = clean_name(src);
    let plain = games.join(format!("{stem}.{ext}"));
    if plain.exists() {
        games.join(format!("{stem}{DECRYPTED}.{ext}"))
    } else {
        plain
    }
}

#[derive(Debug, PartialEq)]
pub enum Installed {
    Game(PathBuf),
    Update,
    Extra,
    System(u64),
}

fn decrypt_game(src: &Path, games: &Path, keys: &Keys, p: &Progress) -> Result<Installed, String> {
    let mut f = File::open(src).map_err(text)?;
    let size = f.metadata().map_err(text)?.len();
    let head = read_at(&mut f, 0, 0, 0x200, &None)?;
    p.total.store(size, Ordering::Relaxed);
    let cart = &head[0x100..0x104] == b"NCSD";
    let dest = free_name(games, src, if cart { "cci" } else { "cxi" });
    write_file(&dest, |out| {
        let part = |base, size| Source { base, size, outer: None, sha: None };
        if !cart {
            return copy_part(&mut f, &part(0, size), keys, out, p);
        }
        let mut at = 0;
        let mut parts = partitions(&head);
        parts.sort();
        for (start, len) in parts {
            if start < at || start > size {
                return Err("Le fichier est abîmé ou incomplet.".into());
            }
            copy_raw(&mut f, at, start - at, out, p)?;
            // Une copie allégée peut s'arrêter avant la fin de la dernière partie.
            let len = len.min(size - start);
            copy_part(&mut f, &part(start, len), keys, out, p)?;
            at = start + len;
        }
        copy_raw(&mut f, at, size - at, out, p)
    })?;
    Ok(Installed::Game(dest))
}

/// Position des données d'un bloc signé (ticket ou TMD).
fn signed_body(block: &[u8]) -> Result<usize, String> {
    match block.get(..4).map(|b| be::<4>(b, 0)) {
        Some(0x10000 | 0x10003) => Ok(0x240),
        Some(0x10001 | 0x10004) => Ok(0x140),
        Some(0x10002 | 0x10005) => Ok(0x80),
        _ => Err(BAD_CIA.into()),
    }
}

const BAD_CIA: &str = "Ce fichier .cia n'est pas valide.";

fn install_cia(src: &Path, games: &Path, titles: &Path, nand: &Path, keys: &Keys, p: &Progress) -> Result<Installed, String> {
    let mut f = File::open(src).map_err(text)?;
    let size = f.metadata().map_err(text)?.len();
    let head = read_at(&mut f, 0, 0, 0x2020, &None)?;
    let (certs, ticket_len, tmd_len) = (le32(&head, 8), le32(&head, 12), le32(&head, 16));
    if le32(&head, 0) != 0x2020 || certs + ticket_len + tmd_len > size.min(16 << 20) {
        return Err(BAD_CIA.into());
    }
    let ticket_at = 0x2040 + certs.next_multiple_of(64);
    let tmd_at = ticket_at + ticket_len.next_multiple_of(64);
    let mut content_at = tmd_at + tmd_len.next_multiple_of(64);
    let ticket = read_at(&mut f, 0, ticket_at, ticket_len as usize, &None)?;
    let mut tmd = read_at(&mut f, 0, tmd_at, tmd_len as usize, &None)?;
    let ticket = ticket.get(signed_body(&ticket)?..).filter(|t| t.len() > 0xB1).ok_or(BAD_CIA)?;
    let body = signed_body(&tmd)?;
    let records = body + 0x9C4;
    if tmd.len() < records {
        return Err(BAD_CIA.into());
    }
    let title = be::<8>(&tmd, body + 0x4C);
    let count = be::<2>(&tmd, body + 0x9E) as usize;
    if tmd.len() < records + count * 0x30 {
        return Err(BAD_CIA.into());
    }

    struct Part {
        id: u64,
        index: u16,
        record: usize,
        locked: bool,
        source: Source,
    }
    let mut parts = Vec::new();
    for record in (0..count).map(|i| records + i * 0x30) {
        let index = be::<2>(&tmd, record + 4) as u16;
        // Un paquet de contenus supplémentaires peut n'en contenir qu'une partie.
        if head[0x20 + index as usize / 8] & (0x80 >> (index % 8)) == 0 {
            continue;
        }
        let (base, len) = (content_at, be::<8>(&tmd, record + 8));
        let end = base.checked_add(len).filter(|&e| e <= size).ok_or("Le fichier est incomplet.")?;
        content_at = end.next_multiple_of(64);
        let sha = tmd[record + 0x10..record + 0x30].try_into().ok();
        let locked = tmd[record + 7] & 1 != 0;
        parts.push(Part { id: be::<4>(&tmd, record), index, record, locked, source: Source { base, size: len, outer: None, sha } });
    }
    if parts.iter().any(|x| x.locked) {
        let key = keys.title_key(ticket)?;
        for x in parts.iter_mut().filter(|x| x.locked) {
            let mut iv = [0u8; 16];
            iv[..2].copy_from_slice(&x.index.to_be_bytes());
            x.source.outer = Some((key, iv));
        }
    }

    let high = (title >> 32) as u32;
    if matches!(high, 0x0004_0000 | 0x0004_0002) {
        // Le jeu lui-même est la première partie ; les autres sont le manuel et le mode téléchargement.
        let game = parts.iter().find(|x| x.index == 0).ok_or(BAD_CIA)?;
        p.total.store(game.source.size, Ordering::Relaxed);
        let dest = free_name(games, src, "cxi");
        write_file(&dest, |out| copy_part(&mut f, &game.source, keys, out, p))?;
        return Ok(Installed::Game(dest));
    }
    let system_nand = matches!(high, 0x0004_0010 | 0x0004_001B | 0x0004_0030 | 0x0004_009B | 0x0004_00DB | 0x0004_0130 | 0x0004_0138);
    if !system_nand && !matches!(high, 0x0004_000E | 0x0004_008C) {
        return Err("Ce fichier .cia ne correspond ni à un jeu ni à un élément système 3DS connu.".into());
    }
    if parts.is_empty() {
        return Err(BAD_CIA.into());
    }
    p.total.store(parts.iter().map(|x| x.source.size).sum(), Ordering::Relaxed);
    let extra = high == 0x0004_008C;
    let base_titles = if system_nand { nand.to_path_buf() } else { titles.to_path_buf() };
    let content = base_titles.join(format!("{high:08x}")).join(format!("{:08x}", title as u32)).join("content");
    let apps = if extra { content.join("00000000") } else { content.clone() };
    for x in &parts {
        write_file(&apps.join(format!("{:08x}.app", x.id)), |out| copy_part(&mut f, &x.source, keys, out, p))?;
        tmd[x.record + 7] &= !1;
    }
    // Écrit en dernier : le moteur ne voit la mise à jour ou le menu qu'une fois tout le reste en place.
    write_file(&content.join("00000000.tmd"), |out| out.write_all(&tmd).map_err(text))?;
    Ok(if system_nand {
        Installed::System(title)
    } else if extra {
        Installed::Extra
    } else {
        Installed::Update
    })
}

fn install_with_nand(src: &Path, games: &Path, titles: &Path, nand: &Path, keys: &Keys, p: &Progress) -> Result<Installed, String> {
    match kind(src) {
        Kind::Package => install_cia(src, games, titles, nand, keys, p),
        Kind::Encrypted => decrypt_game(src, games, keys, p),
        Kind::Ready => {
            if src.parent() == Some(games) {
                return Ok(Installed::Game(src.to_path_buf()));
            }
            let ext = src.extension().unwrap_or_default().to_string_lossy();
            let dest = games.join(format!("{}.{ext}", clean_name(src)));
            if !dest.exists() {
                let mut f = File::open(src).map_err(text)?;
                let size = f.metadata().map_err(text)?.len();
                p.total.store(size, Ordering::Relaxed);
                write_file(&dest, |out| copy_raw(&mut f, 0, size, out, p))?;
            }
            Ok(Installed::Game(dest))
        }
    }
}

fn install(src: &Path, games: &Path, titles: &Path, keys: &Keys, p: &Progress) -> Result<Installed, String> {
    install_with_nand(src, games, titles, &nand_titles(), keys, p)
}

pub type Outcome = (PathBuf, Result<Installed, String>);

/// Installations en arrière-plan, l'une après l'autre.
pub struct Installer {
    pub progress: Arc<Progress>,
    results: std::sync::mpsc::Receiver<Outcome>,
}

impl Installer {
    pub fn start(files: Vec<PathBuf>) -> Self {
        let progress = Arc::new(Progress::default());
        let (tx, results) = std::sync::mpsc::channel();
        let p = progress.clone();
        std::thread::spawn(move || {
            let keys = Keys::load(&keys_dir());
            let count = files.len();
            for (i, file) in files.into_iter().enumerate() {
                if p.cancel.load(Ordering::Relaxed) {
                    break;
                }
                let name = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                let ps3 = file.extension().is_some_and(|e| e.eq_ignore_ascii_case("pkg"));
                let what = if !ps3 && kind(&file) == Kind::Encrypted { "Déchiffrement" } else { "Installation" };
                let rank = if count > 1 { format!(" ({}/{count})", i + 1) } else { String::new() };
                p.done.store(0, Ordering::Relaxed);
                p.total.store(0, Ordering::Relaxed);
                *p.label.lock().unwrap() = format!("{what}{rank} : {name}");
                let res = if ps3 {
                    crate::ps3::install(&file, &p)
                } else {
                    install(&file, &crate::config::console_roms_dir("3ds"), &sd_titles(), &keys, &p)
                };
                let _ = tx.send((file, res));
            }
        });
        Self { progress, results }
    }

    /// Résultats arrivés depuis le dernier appel, et vrai quand tout est terminé.
    pub fn poll(&self) -> (Vec<Outcome>, bool) {
        let mut out = Vec::new();
        loop {
            match self.results.try_recv() {
                Ok(r) => out.push(r),
                Err(e) => return (out, e == std::sync::mpsc::TryRecvError::Disconnected),
            }
        }
    }
}

/// Une copie chiffrée ou un paquet n'a plus à figurer dans la bibliothèque quand le jeu prêt à jouer y est.
pub fn has_ready_copy(path: &Path, all: &[(PathBuf, Kind)]) -> bool {
    let name = |p: &Path| clean_name(p).to_lowercase();
    let wanted = name(path);
    all.iter().any(|(p, k)| *k == Kind::Ready && name(p) == wanted)
}

const SYSDATA_FILES: &[&str] = &[
    "seeddb.bin",
    "otp.bin",
    "shared_font.bin",
    "ctr-common-1-cert.bin",
    "ctr-common-1-key.bin",
    "ctrcert.bin",
];

const NAND_REL_FILES: &[&str] = &[
    "nand/rw/sys/LocalFriendCodeSeed_B",
    "nand/rw/sys/SecureInfo_A",
    "nand/private/movable.sed",
    "nand/data/00000000000000000000000000000000/sysdata/00010032/00000000",
];

/// Associe un fichier 3DS (certificat, localseed, movable.sed, patch Luma...) à son chemin relatif dans `azahar/`.
pub fn classify_system_rel(file_name: &str) -> Option<String> {
    let low = file_name.trim().to_ascii_lowercase();
    match low.as_str() {
        "aes_keys.txt" => Some("sysdata/aes_keys.txt".into()),
        "keys.txt" => Some("sysdata/keys.txt".into()),
        "seeddb.bin" => Some("sysdata/seeddb.bin".into()),
        "otp.bin" => Some("sysdata/otp.bin".into()),
        "shared_font.bin" => Some("sysdata/shared_font.bin".into()),
        "ctr-common-1-cert.bin" => Some("sysdata/ctr-common-1-cert.bin".into()),
        "ctr-common-1-key.bin" => Some("sysdata/ctr-common-1-key.bin".into()),
        "ctrcert.bin" | "ctrcertif.bin" | "ctrcert" | "ctrcertif" => Some("sysdata/ctrcert.bin".into()),
        "localfriendcodeseed_b" | "localfriendcodeseed_a" | "localseed" | "localseed.bin" => {
            Some("nand/rw/sys/LocalFriendCodeSeed_B".into())
        }
        "secureinfo_a" | "secureinfo_b" => Some("nand/rw/sys/SecureInfo_A".into()),
        "movable.sed" => Some("nand/private/movable.sed".into()),
        "localfriends" | "localfriends.bin" | "localfriends.dat" | "friends" | "friends.bin" => {
            Some("nand/data/00000000000000000000000000000000/sysdata/00010032/00000000".into())
        }
        _ if low.starts_with("00040130") && (low.ends_with(".ips") || low.ends_with(".bps")) => {
            Some(format!("luma/sysmodules/{file_name}"))
        }
        _ if low.ends_with(".ips") || low.ends_with(".bps") => Some(format!("luma/{file_name}")),
        _ => None,
    }
}

fn copy_sync_pair(a: &Path, b: &Path) {
    let newer = |p: &Path| fs::metadata(p).ok().and_then(|m| m.modified().ok().map(|t| (m.len(), t)));
    match (newer(a), newer(b)) {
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
        (Some((la, ta)), Some((lb, tb))) if (la != lb || ta > tb) => {
            let _ = fs::copy(a, b);
        }
        _ => {}
    }
}

fn copy_dir_tree(src: &Path, dst: &Path) -> usize {
    let mut count = 0;
    let Ok(rd) = fs::read_dir(src) else { return 0 };
    for ent in rd.flatten() {
        let p = ent.path();
        let target = dst.join(ent.file_name());
        if p.is_dir() {
            count += copy_dir_tree(&p, &target);
        } else if p.is_file() {
            if let Some(parent) = target.parent() {
                let _ = fs::create_dir_all(parent);
            }
            if fs::copy(&p, &target).is_ok() {
                count += 1;
            }
        }
    }
    count
}

fn move_dir_files(src: &Path, dst: &Path) {
    let Ok(rd) = fs::read_dir(src) else { return };
    for ent in rd.flatten() {
        let p = ent.path();
        let target = dst.join(ent.file_name());
        if p.is_dir() {
            move_dir_files(&p, &target);
        } else if p.is_file() {
            if let Some(parent) = target.parent() {
                let _ = fs::create_dir_all(parent);
            }
            if fs::rename(&p, &target).is_err() && fs::copy(&p, &target).is_ok() {
                let _ = fs::remove_file(&p);
            }
        }
    }
}

/// Copie un fichier système/identité 3DS vers `Parametres/.../azahar/` et vers le dossier actif d'Azahar (`SAVES/.../Azahar/`).
pub fn import_system_file(src: &Path, rel: &str) -> Result<(), String> {
    let p_dir = params_azahar_dir();
    let u_dir = azahar_user_dir();
    let dst_param = p_dir.join(rel);
    if let Some(parent) = dst_param.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Création dossier impossible : {e}"))?;
    }
    fs::copy(src, &dst_param).map_err(|e| format!("Copie impossible : {e}"))?;
    let user_rel = if rel.starts_with("luma/") { format!("sdmc/{rel}") } else { rel.to_string() };
    let dst_user = u_dir.join(user_rel);
    if let Some(parent) = dst_user.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::copy(src, &dst_user);
    if rel == "sysdata/aes_keys.txt" || rel == "sysdata/keys.txt" {
        if let Ok(raw) = fs::read_to_string(&dst_param) {
            let norm = normalize_keys_for_azahar(&raw);
            let _ = fs::create_dir_all(u_dir.join("sysdata"));
            let _ = fs::write(u_dir.join("sysdata").join("keys.txt"), norm);
        }
    }
    Ok(())
}

/// Synchronise les clés, certificats, fichiers NAND (`LocalFriendCodeSeed_B`, `movable.sed`, `SecureInfo_A`)
/// et patchs Luma Pretendo entre `Parametres/.../azahar/` et `SAVES/.../Azahar/` (lu par `azahar_libretro.dll`).
pub fn sync_azahar_files(pretendo_enabled: Option<bool>) {
    let p_dir = params_azahar_dir();
    let u_dir = azahar_user_dir();
    let p_sys = p_dir.join("sysdata");
    let u_sys = u_dir.join("sysdata");
    let _ = fs::create_dir_all(&p_sys);
    let _ = fs::create_dir_all(&u_sys);

    // Clés : convertir `aes_keys.txt` (`generator=`) vers `Azahar/sysdata/keys.txt` (`generatorConstant=`).
    if let Ok(raw) = fs::read_to_string(p_sys.join("aes_keys.txt")).or_else(|_| fs::read_to_string(p_sys.join("keys.txt"))) {
        let norm = normalize_keys_for_azahar(&raw);
        let target = u_sys.join("keys.txt");
        if fs::read_to_string(&target).ok().as_deref() != Some(norm.as_str()) {
            let _ = fs::write(target, norm);
        }
    }
    for name in SYSDATA_FILES {
        copy_sync_pair(&p_sys.join(name), &u_sys.join(name));
    }
    for rel in NAND_REL_FILES {
        copy_sync_pair(&p_dir.join(rel), &u_dir.join(rel));
    }

    if let Some(enabled) = pretendo_enabled {
        let luma_param = p_dir.join("luma");
        let luma_disabled = p_dir.join("luma_disabled");
        let luma_user = u_dir.join("sdmc").join("luma");
        if enabled {
            if luma_disabled.is_dir() {
                move_dir_files(&luma_disabled, &luma_param);
            }
            if luma_param.is_dir() {
                copy_dir_tree(&luma_param, &luma_user);
            }
        } else {
            if luma_param.is_dir() {
                move_dir_files(&luma_param, &luma_disabled);
            }
            if luma_user.join("sysmodules").is_dir() {
                move_dir_files(&luma_user.join("sysmodules"), &luma_disabled.join("sysmodules"));
            }
        }
    }
}

/// Vérifie la présence d'un fichier relatif dans `Parametres/.../azahar/` ou `SAVES/.../Azahar/`.
pub fn system_file_installed(rel: &str) -> bool {
    let user_rel = if rel.starts_with("luma/") { format!("sdmc/{rel}") } else { rel.to_string() };
    params_azahar_dir().join(rel).is_file() || azahar_user_dir().join(user_rel).is_file()
}

/// Nombre de patchs Luma Pretendo (`.ips`/`.bps`) présents pour la 3DS.
pub fn pretendo_patch_count() -> usize {
    fn count_in(dir: &Path) -> usize {
        let Ok(rd) = fs::read_dir(dir) else { return 0 };
        rd.flatten()
            .map(|ent| ent.path())
            .map(|p| {
                if p.is_dir() {
                    count_in(&p)
                } else if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("ips") || e.eq_ignore_ascii_case("bps")) {
                    1
                } else {
                    0
                }
            })
            .sum()
    }
    let p_dir = params_azahar_dir();
    let active = count_in(&p_dir.join("luma"));
    if active > 0 {
        return active;
    }
    let disabled = count_in(&p_dir.join("luma_disabled"));
    if disabled > 0 {
        return disabled;
    }
    count_in(&azahar_user_dir().join("sdmc").join("luma"))
}

/// Extrait les patchs Luma Pretendo et éventuels `.cia` (Nimbus...) depuis une archive `.zip`.
pub fn import_pretendo_zip(archive: &Path) -> Result<(usize, usize), String> {
    let file = File::open(archive).map_err(|e| format!("Lecture archive impossible : {e}"))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|_| "Ce fichier .zip n'est pas une archive valide.".to_string())?;
    let p_dir = params_azahar_dir();
    let u_dir = azahar_user_dir();
    let keys = Keys::load(&keys_dir());
    let games = crate::config::console_roms_dir("3ds");
    let titles = sd_titles();
    let mut ips_count = 0usize;
    let mut cia_count = 0usize;

    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| format!("Archive abîmée : {e}"))?;
        if entry.is_dir() {
            continue;
        }
        let clean_name = entry.name().replace('\\', "/");
        if clean_name.split('/').any(|s| s == ".." || s.contains(':')) {
            continue;
        }
        let low = clean_name.to_ascii_lowercase();
        if let Some(pos) = low.find("luma/") {
            let rel = &clean_name[pos..];
            let mut buf = Vec::new();
            if entry.read_to_end(&mut buf).is_ok() {
                for base in [&p_dir, &u_dir.join("sdmc")] {
                    let out = base.join(rel);
                    if let Some(par) = out.parent() {
                        let _ = fs::create_dir_all(par);
                    }
                    let _ = fs::write(&out, &buf);
                }
                ips_count += 1;
            }
        } else if low.ends_with(".cia") {
            let fname = Path::new(&clean_name).file_name().unwrap_or_default().to_os_string();
            let tmp = std::env::temp_dir().join(format!("revo_zip_{}_{}", std::process::id(), fname.to_string_lossy()));
            let mut buf = Vec::new();
            if entry.read_to_end(&mut buf).is_ok() && fs::write(&tmp, &buf).is_ok() {
                let res = install(&tmp, &games, &titles, &keys, &Progress::default());
                let _ = fs::remove_file(&tmp);
                res?;
                cia_count += 1;
            }
        }
    }
    if ips_count == 0 && cia_count == 0 {
        return Err("Aucun patch Luma (.ips) ni fichier .cia trouvé dans cette archive.".into());
    }
    Ok((ips_count, cia_count))
}

/// Identifiants officiels 3DS d'*Animal Crossing: New Leaf* et *Welcome amiibo* (JPN / USA / EUR / KOR).
pub const ACNL_TITLE_IDS: &[u64] = &[
    0x0004_0000_0008_6200,
    0x0004_0000_0008_6300,
    0x0004_0000_0008_6400,
    0x0004_0000_0008_6500,
    0x0004_0000_0019_8D00,
    0x0004_0000_0019_8E00,
    0x0004_0000_0019_8F00,
    0x0004_0000_0019_9000,
];

pub fn is_acnl_title_id(id: u64) -> bool {
    ACNL_TITLE_IDS.contains(&id)
}

/// Extrait l'identifiant (Title ID / Program ID) d'un jeu 3DS (`.3ds`, `.cci`, `.cxi`, `.cia`, `.app`).
pub fn title_id(path: &Path) -> Option<u64> {
    let mut f = File::open(path).ok()?;
    let size = f.metadata().ok()?.len();
    if size >= 0x200 {
        let head = read_at(&mut f, 0, 0, 0x200, &None).ok()?;
        if &head[0x100..0x104] == b"NCCH" {
            return Some(u64::from_le_bytes(head[0x118..0x120].try_into().ok()?));
        }
        if &head[0x100..0x104] == b"NCSD" {
            if let Some((start, _)) = partitions(&head).into_iter().next() {
                if start + 0x200 <= size {
                    if let Ok(phead) = read_at(&mut f, 0, start, 0x200, &None) {
                        if &phead[0x100..0x104] == b"NCCH" {
                            return Some(u64::from_le_bytes(phead[0x118..0x120].try_into().ok()?));
                        }
                    }
                }
            }
            return Some(u64::from_le_bytes(head[0x108..0x110].try_into().ok()?));
        }
    }
    if size >= 0x2040 {
        let head = read_at(&mut f, 0, 0, 0x2020, &None).ok()?;
        let (certs, ticket_len, tmd_len) = (le32(&head, 8), le32(&head, 12), le32(&head, 16));
        if le32(&head, 0) == 0x2020 && certs + ticket_len + tmd_len <= size.min(16 << 20) {
            let tmd_at = 0x2040 + certs.next_multiple_of(64) + ticket_len.next_multiple_of(64);
            if tmd_at + tmd_len <= size {
                let tmd = read_at(&mut f, 0, tmd_at, tmd_len as usize, &None).ok()?;
                let body = signed_body(&tmd).ok()?;
                if tmd.len() >= body + 0x54 {
                    return Some(be::<8>(&tmd, body + 0x4C));
                }
            }
        }
    }
    None
}

#[cfg(test)]
#[path = "n3ds_tests.rs"]
mod tests;
