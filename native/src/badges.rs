//! Images des succès RetroAchievements, gardées sur le disque après le premier téléchargement.

use crate::config::achievements_dir;
use eframe::egui::{ColorImage, Context, TextureHandle, TextureId, TextureOptions};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

pub struct BadgeStore {
    want: Sender<String>,
    ready: Receiver<(String, ColorImage)>,
    asked: HashSet<String>,
    textures: HashMap<String, TextureHandle>,
}

impl BadgeStore {
    pub fn new() -> Self {
        let (want, jobs) = mpsc::channel::<String>();
        let (done, ready) = mpsc::channel();
        std::thread::spawn(move || {
            let mut agent = None;
            while let Ok(name) = jobs.recv() {
                if let Some(img) = fetch(&name, &mut agent) {
                    if done.send((name, img)).is_err() {
                        break;
                    }
                }
            }
        });
        Self { want, ready, asked: HashSet::new(), textures: HashMap::new() }
    }

    /// Texture d'un succès (version grisée s'il reste à débloquer), dès qu'elle est disponible.
    pub fn get(&mut self, ctx: &Context, badge: &str, earned: bool) -> Option<TextureId> {
        while let Ok((name, img)) = self.ready.try_recv() {
            let tex = ctx.load_texture(format!("badge_{name}"), img, TextureOptions::LINEAR);
            self.textures.insert(name, tex);
        }
        if badge.is_empty() || !badge.chars().all(|c| c.is_ascii_alphanumeric()) {
            return None;
        }
        let name = if earned { badge.to_string() } else { format!("{badge}_lock") };
        if let Some(t) = self.textures.get(&name) {
            return Some(t.id());
        }
        if self.asked.insert(name.clone()) {
            let _ = self.want.send(name);
        }
        None
    }
}

fn fetch(name: &str, agent: &mut Option<ureq::Agent>) -> Option<ColorImage> {
    let dir = achievements_dir().join("badges");
    let path = dir.join(format!("{name}.png"));
    let decode = |bytes: &[u8]| {
        let img = image::load_from_memory(bytes).ok()?.to_rgba8();
        Some(ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw()))
    };
    if let Some(img) = fs::read(&path).ok().and_then(|b| decode(&b)) {
        return Some(img);
    }
    if agent.is_none() {
        *agent = crate::platform::https_agent(Duration::from_secs(8), Duration::from_secs(12)).ok();
    }
    let resp = agent.as_ref()?.get(&format!("https://media.retroachievements.org/Badge/{name}.png")).call().ok()?;
    let mut bytes = Vec::new();
    resp.into_reader().take(1 << 20).read_to_end(&mut bytes).ok()?;
    let img = decode(&bytes)?;
    let _ = fs::create_dir_all(&dir);
    let _ = fs::write(&path, &bytes);
    Some(img)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore] // réseau
    fn downloads_badge() {
        let mut agent = None;
        for n in ["00133", "00133_lock"] {
            let img = fetch(n, &mut agent).expect(n);
            println!("{n} {:?}", img.size);
            assert!(img.size[0] >= 32);
        }
    }
}
