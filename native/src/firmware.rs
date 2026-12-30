//! Systèmes de la PS Vita et de la PlayStation 3, téléchargés chez Sony à la demande du joueur. La somme MD5 fait partie de chaque adresse.

use crate::config::console_params_dir;
use md5::{Digest, Md5};
use std::fs;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct Item {
    /// Nom attendu par le moteur.
    name: &'static str,
    url: &'static str,
    md5: &'static str,
    size: u64,
}

macro_rules! item {
    ($name:literal, $before:literal, $md5:literal, $after:literal, $size:literal) => {
        Item { name: $name, url: concat!("http://", $before, $md5, $after), md5: $md5, size: $size }
    };
}

const VITA: &[Item] = &[
    item!("preinst.pup", "dus01.psp2.update.playstation.net/update/psp2/image/2019_0924/sd_", "8b5f60b56c3da8365b973dba570c53a5", "/PSP2UPDAT.PUP?dest=us", 56_768_512),
    item!("firmware.pup", "dus01.psp2.update.playstation.net/update/psp2/image/2022_0209/rel_", "f2c7b12fe85496ec88a0391b514d6e3b", "/PSP2UPDAT.PUP?dest=us", 133_834_240),
    item!("font.pup", "dus01.psp2.update.playstation.net/update/psp2/image/2022_0209/sd_", "59dcf059d3328fb67be7e51f8aa33418", "/PSP2UPDAT.PUP?dest=us", 56_778_752),
];
const PS3: &[Item] = &[item!("PS3UPDAT.PUP", "dus01.ps3.update.playstation.net/update/ps3/image/us/2026_0318_", "a2b60b6ac1d2e49e230144345616927c", "/PS3UPDAT.PUP", 206_197_916)];

#[derive(Clone, PartialEq)]
pub enum State {
    Running(f32),
    Done,
    Failed(String),
}

/// Télécharge le système d'une console (`psvita` ou `ps3`) en arrière-plan.
pub fn download(console: &'static str, repaint: impl Fn() + Send + 'static) -> Arc<Mutex<State>> {
    let state = Arc::new(Mutex::new(State::Running(0.0)));
    let shared = Arc::clone(&state);
    std::thread::spawn(move || {
        let r = fetch_all(console, &|p| {
            *shared.lock().unwrap() = State::Running(p);
            repaint();
        });
        *shared.lock().unwrap() = r.map_or_else(State::Failed, |_| State::Done);
        repaint();
    });
    state
}

fn fetch_all(console: &str, progress: &dyn Fn(f32)) -> Result<(), String> {
    let (dir, files) = match console {
        "ps3" => (console_params_dir("ps3"), PS3),
        _ => (console_params_dir("psvita").join("vita3k"), VITA),
    };
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let agent = crate::platform::https_agent(Duration::from_secs(12), Duration::from_secs(30))?;
    let total: u64 = files.iter().map(|f| f.size).sum();
    let mut done = 0u64;
    for &Item { name, url, md5, size } in files {
        let dest = dir.join(name);
        if fs::metadata(&dest).is_ok_and(|m| m.len() == size) {
            done += size;
            continue;
        }
        let mut body = agent.get(url).call().map_err(|_| "le serveur de Sony ne répond pas".to_string())?.into_reader().take(size + 1);
        let part = dir.join(format!("{name}.part"));
        let mut out = fs::File::create(&part).map_err(|e| e.to_string())?;
        let (mut hash, mut buf) = (Md5::new(), vec![0u8; 1 << 17]);
        loop {
            let n = body.read(&mut buf).map_err(|_| "la connexion a été coupée".to_string())?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
            out.write_all(&buf[..n]).map_err(|_| "espace disque insuffisant".to_string())?;
            done += n as u64;
            progress(done as f32 / total as f32);
        }
        drop(out);
        let got: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if got != md5 {
            let _ = fs::remove_file(&part);
            return Err(format!("{name} est incomplet, recommence"));
        }
        fs::rename(&part, &dest).map_err(|e| e.to_string())?;
    }
    Ok(())
}
