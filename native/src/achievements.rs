use crate::racheevos::{self, Achievement as RaRuleAch, Memory as RaMemory, Set as RaSet};
use md5::{Digest, Md5};
use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Instant;

#[derive(Clone, Debug)]
pub struct AchievementPopup {
    pub title: String,
    /// Nom de l'image du succès sur RetroAchievements (vide : étoile).
    pub badge: String,
    pub description: String,
    pub points: u32,
    pub is_banner: bool,
    pub created_at: Instant,
    pub duration_secs: f32,
}

#[derive(Clone, Debug, Default)]
pub struct RaAchievementEntry {
    pub id: u32,
    pub title: String,
    pub description: String,
    pub points: u32,
    pub mem_addr: String,
    pub badge: String,
    pub earned: bool,
    pub earned_this_session: bool,
}

#[derive(Clone, Debug)]
pub struct RaCloudState {
    pub status: String,
    pub game_id: u64,
    pub game_title: String,
    pub active_rules_count: usize,
    pub entries: Vec<RaAchievementEntry>,
}

impl Default for RaCloudState {
    fn default() -> Self {
        Self {
            status: "Connecte ton compte RetroAchievements.org (Pseudo + Mot de passe) puis lance un jeu.".into(),
            game_id: 0,
            game_title: String::new(),
            active_rules_count: 0,
            entries: Vec::new(),
        }
    }
}

fn badge_name(item: &serde_json::Value) -> String {
    let name = item.get("BadgeName").and_then(|s| s.as_str()).unwrap_or("");
    if name.chars().all(|c| c.is_ascii_alphanumeric()) { name.to_string() } else { String::new() }
}

/// Vue memoire multi-consoles pour le moteur racheevos.
struct ConsoleRaMemory<'a> {
    console_id: &'a str,
    wram: &'a [u8],
    sram: &'a [u8],
}

impl<'a> RaMemory for ConsoleRaMemory<'a> {
    fn read(&self, addr: u32) -> u8 {
        let a = addr as usize;
        match self.console_id {
            "gb" | "gbc" => {
                if (0xA000..0xC000).contains(&a) {
                    self.sram.get(a - 0xA000).copied().unwrap_or(0)
                } else if (0xC000..0xE000).contains(&a) {
                    self.wram.get(a - 0xC000).copied().unwrap_or(0)
                } else if (0xE000..0xFE00).contains(&a) {
                    self.wram.get(a - 0xE000).copied().unwrap_or(0)
                } else if (0x10000..0x18000).contains(&a) {
                    // Banques WRAM etendues GBC (offset 0x2000..)
                    self.wram.get(0x2000 + (a - 0x10000)).copied().unwrap_or(0)
                } else if a < self.wram.len() {
                    self.wram[a]
                } else {
                    0
                }
            }
            "nes" => {
                if a < 0x2000 && !self.wram.is_empty() {
                    self.wram[a & 0x07FF.min(self.wram.len().saturating_sub(1))]
                } else if (0x6000..0x8000).contains(&a) {
                    self.sram.get(a - 0x6000).copied().unwrap_or(0)
                } else {
                    self.wram.get(a).copied().unwrap_or(0)
                }
            }
            _ => {
                if a < self.wram.len() {
                    self.wram[a]
                } else {
                    let off = a.saturating_sub(self.wram.len());
                    self.sram.get(off).copied().unwrap_or(0)
                }
            }
        }
    }
}

/// Calcule le MD5 compatible RetroAchievements.org (retire les headers iNES 16o NES et copier 512o SNES).
pub fn compute_rom_md5_for_console(path: &Path, console_id: &str) -> String {
    let Ok(meta) = fs::metadata(path) else {
        return String::new();
    };
    if meta.len() == 0 || meta.len() > 64 * 1024 * 1024 {
        return String::new();
    }
    let Ok(bytes) = fs::read(path) else {
        return String::new();
    };
    let slice: &[u8] = if console_id == "nes" && bytes.len() > 16 && &bytes[..4] == b"NES\x1a" {
        &bytes[16..]
    } else if console_id == "snes" && bytes.len() > 512 && bytes.len() % 1024 == 512 {
        &bytes[512..]
    } else {
        &bytes
    };
    let mut hasher = Md5::new();
    hasher.update(slice);
    let digest = hasher.finalize();
    digest.iter().map(|b| format!("{:02x}", b)).collect()
}

pub fn compute_rom_md5(path: &Path) -> String {
    let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
    let cid = match ext.as_str() {
        "nes" | "fds" => "nes",
        "sfc" | "smc" => "snes",
        _ => "gb",
    };
    compute_rom_md5_for_console(path, cid)
}

fn build_ra_agent() -> Result<ureq::Agent, String> {
    let limit = std::time::Duration::from_secs(12);
    crate::platform::https_agent(limit, limit)
}

fn url_enc(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for b in s.as_bytes() {
        let c = *b as char;
        if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '~') {
            out.push(c);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

pub struct RetroAchievementsManager {
    pub current_rom_name: String,
    pub current_rom_md5: String,
    pub current_console_id: String,
    pub popups: Vec<AchievementPopup>,
    pub pending_async_popups: Arc<Mutex<Vec<AchievementPopup>>>,
    pub pending_login_token: Arc<Mutex<Option<(String, String)>>>,
    pub ra_cloud: Arc<Mutex<RaCloudState>>,
    runtime_set: Arc<Mutex<Option<RaSet>>>,
    active_auth: Arc<Mutex<(String, String)>>, // (username, connect_token)
}

impl RetroAchievementsManager {
    pub fn new() -> Self {
        Self {
            current_rom_name: String::new(),
            current_rom_md5: String::new(),
            current_console_id: "gb".into(),
            popups: Vec::new(),
            pending_async_popups: Arc::new(Mutex::new(Vec::new())),
            pending_login_token: Arc::new(Mutex::new(None)),
            ra_cloud: Arc::new(Mutex::new(RaCloudState::default())),
            runtime_set: Arc::new(Mutex::new(None)),
            active_auth: Arc::new(Mutex::new((String::new(), String::new()))),
        }
    }

    pub fn cloud_snapshot(&self) -> RaCloudState {
        self.ra_cloud.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn earned_count(&self) -> usize {
        self.cloud_snapshot().entries.iter().filter(|e| e.earned).count()
    }

    pub fn total_count(&self) -> usize {
        self.cloud_snapshot().entries.len()
    }

    pub fn has_active_rules(&self) -> bool {
        self.runtime_set.lock().map(|g| g.is_some()).unwrap_or(false)
    }

    pub fn take_pending_login_token(&self) -> Option<(String, String)> {
        self.pending_login_token.lock().ok()?.take()
    }

    /// Connexion officielle emulateur RetroAchievements (`dorequest.php?r=login2`).
    /// Le mot de passe n'est JAMAIS enregistre : seul le Connect Token officiel est conserve.
    pub fn login_ra_async(&self, username: String, password: String) {
        let state = Arc::clone(&self.ra_cloud);
        let pending_tok = Arc::clone(&self.pending_login_token);
        let pending_pop = Arc::clone(&self.pending_async_popups);

        if let Ok(mut g) = state.lock() {
            g.status = "Connexion au compte RetroAchievements.org...".into();
        }

        thread::spawn(move || {
            let agent = match build_ra_agent() {
                Ok(a) => a,
                Err(e) => {
                    if let Ok(mut g) = state.lock() {
                        g.status = e;
                    }
                    return;
                }
            };
            let resp = agent
                .post("https://retroachievements.org/dorequest.php")
                .send_form(&[("r", "login2"), ("u", username.as_str()), ("p", password.as_str())]);

            match resp {
                Ok(r) => {
                    let Ok(val) = r.into_json::<serde_json::Value>() else {
                        if let Ok(mut g) = state.lock() {
                            g.status = "Réponse de RetroAchievements invalide.".into();
                        }
                        return;
                    };
                    let ok = val.get("Success").and_then(|b| b.as_bool()).unwrap_or(false);
                    let token = val.get("Token").and_then(|s| s.as_str()).unwrap_or("").to_string();
                    let canonical_user = val.get("User").and_then(|s| s.as_str()).unwrap_or(&username).to_string();
                    if ok && !token.is_empty() {
                        let pts = val.get("Score").and_then(|n| n.as_u64()).unwrap_or(0) as u32;
                        if let Ok(mut pt) = pending_tok.lock() {
                            *pt = Some((canonical_user.clone(), token));
                        }
                        if let Ok(mut g) = state.lock() {
                            g.status = format!("Connecté en tant que {} ({} pts). Lance un jeu pour débloquer des succès.", canonical_user, pts);
                        }
                        if let Ok(mut p) = pending_pop.lock() {
                            p.push(AchievementPopup {
                                title: format!("Bienvenue, {} !", canonical_user),
                                badge: String::new(),
                                description: "Tes succès se débloquent maintenant en jeu.".into(),
                                points: pts,
                                is_banner: true,
                                created_at: Instant::now(),
                                duration_secs: 4.5,
                            });
                        }
                    } else {
                        let err_msg = val.get("Error").and_then(|s| s.as_str()).unwrap_or("Identifiants incorrects");
                        if let Ok(mut g) = state.lock() {
                            g.status = format!("Connexion refusée : {}", err_msg);
                        }
                    }
                }
                Err(e) => {
                    if let Ok(mut g) = state.lock() {
                        g.status = format!("Erreur de connexion : {}", e);
                    }
                }
            }
        });
    }

    pub fn on_game_loaded(&mut self, rom_path: &Path, console_id: &str, ra_user: &str, ra_token: &str, ra_api_key: &str) {
        self.current_rom_name = rom_path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        self.current_console_id = console_id.to_string();
        self.current_rom_md5 = compute_rom_md5_for_console(rom_path, console_id);

        if let Ok(mut rt) = self.runtime_set.lock() {
            *rt = None;
        }
        if let Ok(mut g) = self.ra_cloud.lock() {
            g.entries.clear();
            g.game_title.clear();
            g.game_id = 0;
            g.active_rules_count = 0;
        }

        let user = ra_user.trim();
        let tok = ra_token.trim();
        let key = ra_api_key.trim();

        if !user.is_empty() && (!tok.is_empty() || !key.is_empty()) && !self.current_rom_md5.is_empty() {
            self.sync_ra_cloud_async(
                user.to_string(),
                tok.to_string(),
                key.to_string(),
                self.current_rom_md5.clone(),
            );
        } else if let Ok(mut g) = self.ra_cloud.lock() {
            g.status = "Connecte-toi à RetroAchievements.org dans Paramètres pour débloquer les succès.".into();
        }
    }

    pub fn on_game_closed(&mut self) {
        if let Ok(mut rt) = self.runtime_set.lock() {
            *rt = None;
        }
    }

    /// Evalue les vraies conditions MemAddr RetroAchievements.org sur la RAM du jeu a chaque frame
    /// ET envoie automatiquement le deblocage sur RetroAchievements.org (`r=awardachievement`) !
    pub fn eval_game_memory(&mut self, wram: &[u8], sram: &[u8]) -> bool {
        if wram.is_empty() {
            return false;
        }
        let newly_unlocked_ids: Vec<u32> = {
            let Ok(mut rt_guard) = self.runtime_set.lock() else {
                return false;
            };
            let Some(set) = rt_guard.as_mut() else {
                return false;
            };
            let mem = ConsoleRaMemory {
                console_id: &self.current_console_id,
                wram,
                sram,
            };
            set.eval_frame(&mem)
        };

        if newly_unlocked_ids.is_empty() {
            return false;
        }

        let (auth_user, auth_tok) = self
            .active_auth
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        let md5_copy = self.current_rom_md5.clone();

        let mut triggered = false;
        if let Ok(mut cloud) = self.ra_cloud.lock() {
            for uid in newly_unlocked_ids {
                if let Some(ent) = cloud.entries.iter_mut().find(|e| e.id == uid && !e.earned) {
                    ent.earned = true;
                    ent.earned_this_session = true;
                    self.popups.push(AchievementPopup {
                        title: ent.title.clone(),
                        badge: ent.badge.clone(),
                        description: ent.description.clone(),
                        points: ent.points,
                        is_banner: false,
                        created_at: Instant::now(),
                        duration_secs: 5.5,
                    });
                    triggered = true;

                    // Envoi officiel du succes sur le serveur RetroAchievements.org !
                    if !auth_user.is_empty() && !auth_tok.is_empty() {
                        let u = auth_user.clone();
                        let t = auth_tok.clone();
                        let m = md5_copy.clone();
                        thread::spawn(move || {
                            if let Ok(agent) = build_ra_agent() {
                                let url = format!(
                                    "https://retroachievements.org/dorequest.php?r=awardachievement&u={}&t={}&a={}&h=0&m={}",
                                    url_enc(&u),
                                    url_enc(&t),
                                    uid,
                                    url_enc(&m)
                                );
                                let _ = agent.get(&url).call();
                            }
                        });
                    }
                }
            }
            if triggered {
                let done = cloud.entries.iter().filter(|e| e.earned).count();
                let total = cloud.entries.len();
                cloud.status = format!(
                    "RA.org actif : {} ({}/{} succès)",
                    cloud.game_title, done, total
                );
            }
        }
        triggered
    }

    pub fn drain_async_popups(&mut self) -> bool {
        let mut added = false;
        if let Ok(mut pending) = self.pending_async_popups.lock() {
            if !pending.is_empty() {
                added = true;
                self.popups.extend(pending.drain(..));
            }
        }
        added
    }

    pub fn prune_popups(&mut self) {
        self.popups
            .retain(|p| p.created_at.elapsed().as_secs_f32() < p.duration_secs);
    }

    pub fn sync_ra_cloud_async(&self, username: String, ra_token: String, api_key: String, md5: String) {
        let state = Arc::clone(&self.ra_cloud);
        let pending = Arc::clone(&self.pending_async_popups);
        let runtime_set = Arc::clone(&self.runtime_set);
        let active_auth = Arc::clone(&self.active_auth);
        if let Ok(mut g) = state.lock() {
            g.status = "Connexion à RetroAchievements.org...".into();
        }

        thread::spawn(move || {
            let agent = match build_ra_agent() {
                Ok(a) => a,
                Err(e) => {
                    if let Ok(mut g) = state.lock() {
                        g.status = e;
                    }
                    return;
                }
            };

            // 1. Identifier le GameID a partir du hash MD5 de la ROM
            let url_id = format!("https://retroachievements.org/dorequest.php?r=gameid&m={}", url_enc(&md5));
            let game_id = match agent.get(&url_id).call() {
                Ok(resp) => resp
                    .into_json::<serde_json::Value>()
                    .ok()
                    .and_then(|v| v.get("GameID").and_then(|x| x.as_u64()))
                    .unwrap_or(0),
                Err(e) => {
                    if let Ok(mut g) = state.lock() {
                        g.status = format!("Erreur RA.org : {}", e);
                    }
                    return;
                }
            };

            if game_id == 0 {
                if let Ok(mut g) = state.lock() {
                    g.status = format!("Ce jeu n'a pas de succès sur RetroAchievements.org (MD5 {}).", &md5[..md5.len().min(12)]);
                    g.game_id = 0;
                    g.game_title.clear();
                    g.active_rules_count = 0;
                    g.entries.clear();
                }
                return;
            }

            // 2. Utiliser l'endpoint officiel EMULATEUR `dorequest.php?r=patch` (renvoie les VRAIES regles MemAddr!)
            let token_to_try = if !ra_token.is_empty() { ra_token.as_str() } else { api_key.as_str() };
            let patch_url = format!(
                "https://retroachievements.org/dorequest.php?r=patch&u={}&t={}&g={}",
                url_enc(&username),
                url_enc(token_to_try),
                game_id
            );

            if let Ok(resp) = agent.get(&patch_url).call() {
                if let Ok(val) = resp.into_json::<serde_json::Value>() {
                    if val.get("Success").and_then(|b| b.as_bool()).unwrap_or(false) {
                        if let Some(patch_data) = val.get("PatchData") {
                            // Memoriser l'auth valide pour awardachievement !
                            if let Ok(mut auth) = active_auth.lock() {
                                *auth = (username.clone(), token_to_try.to_string());
                            }

                            // Recuperer les IDs deja debloques (`r=unlocks`) + demarrer la session (`r=startsession`)
                            let mut earned_ids: HashSet<u32> = HashSet::new();
                            let unlocks_url = format!(
                                "https://retroachievements.org/dorequest.php?r=unlocks&u={}&t={}&g={}&h=0",
                                url_enc(&username),
                                url_enc(token_to_try),
                                game_id
                            );
                            if let Ok(uresp) = agent.get(&unlocks_url).call() {
                                if let Ok(uval) = uresp.into_json::<serde_json::Value>() {
                                    if let Some(arr) = uval.get("UserUnlocks").and_then(|a| a.as_array()) {
                                        for item in arr {
                                            if let Some(id) = item.as_u64() {
                                                earned_ids.insert(id as u32);
                                            }
                                        }
                                    }
                                }
                            }
                            let sess_url = format!(
                                "https://retroachievements.org/dorequest.php?r=startsession&u={}&t={}&g={}",
                                url_enc(&username),
                                url_enc(token_to_try),
                                game_id
                            );
                            let _ = agent.get(&sess_url).call();

                            let title = patch_data
                                .get("Title")
                                .and_then(|s| s.as_str())
                                .unwrap_or("Jeu RetroAchievements")
                                .to_string();

                            let mut entries = Vec::new();
                            let mut rules_to_watch = Vec::new();

                            if let Some(arr) = patch_data.get("Achievements").and_then(|a| a.as_array()) {
                                for item in arr {
                                    // Flags == 3 : succes officiels (Core). Ignorer non-officiels (Flags == 5)
                                    let flags = item.get("Flags").and_then(|n| n.as_u64()).unwrap_or(3);
                                    if flags != 3 {
                                        continue;
                                    }
                                    let id = item.get("ID").and_then(|n| n.as_u64()).unwrap_or(0) as u32;
                                    let ach_title = item.get("Title").and_then(|s| s.as_str()).unwrap_or("Succes").to_string();
                                    let desc = item.get("Description").and_then(|s| s.as_str()).unwrap_or("").to_string();
                                    let points = item.get("Points").and_then(|n| n.as_u64()).unwrap_or(0) as u32;
                                    let mem_addr = item.get("MemAddr").and_then(|s| s.as_str()).unwrap_or("").to_string();
                                    let earned = earned_ids.contains(&id);
                                    let badge = badge_name(item);

                                    if !earned && !mem_addr.is_empty() && id > 0 {
                                        rules_to_watch.push(RaRuleAch {
                                            id,
                                            title: ach_title.clone(),
                                            points,
                                            mem: mem_addr.clone(),
                                        });
                                    }

                                    entries.push(RaAchievementEntry {
                                        id,
                                        title: ach_title,
                                        description: desc,
                                        points,
                                        mem_addr,
                                        badge,
                                        earned,
                                        earned_this_session: false,
                                    });
                                }
                            }

                            let rules_cnt = rules_to_watch.len();
                            let compiled_set = if !rules_to_watch.is_empty() {
                                Some(racheevos::Set::parse(rules_to_watch))
                            } else {
                                None
                            };
                            if let Ok(mut rt) = runtime_set.lock() {
                                *rt = compiled_set;
                            }

                            entries.sort_by(|a, b| (!a.earned, a.title.as_str()).cmp(&(!b.earned, b.title.as_str())));
                            let earned_cnt = entries.iter().filter(|e| e.earned).count();
                            let total_cnt = entries.len();
                            let earned_pts: u32 = entries.iter().filter(|e| e.earned).map(|e| e.points).sum();

                            if let Ok(mut g) = state.lock() {
                                g.status = format!(
                                    "RA.org actif : {} ({}/{} succès)",
                                    title, earned_cnt, total_cnt
                                );
                                g.game_id = game_id;
                                g.game_title = title.clone();
                                g.active_rules_count = rules_cnt;
                                g.entries = entries;
                            }
                            if let Ok(mut p) = pending.lock() {
                                p.push(AchievementPopup {
                                    title,
                                    badge: String::new(),
                                    description: format!("{}/{} succès débloqués", earned_cnt, total_cnt),
                                    points: earned_pts,
                                    is_banner: true,
                                    created_at: Instant::now(),
                                    duration_secs: 4.8,
                                });
                            }
                            return;
                        }
                    }
                }
            }

            // 3. Fallback lecture seule via Web API Key si l'utilisateur n'a pas encore connecte son mot de passe (r=login2)
            if !api_key.is_empty() {
                let url_prog = format!(
                    "https://retroachievements.org/API/API_GetGameInfoAndUserProgress.php?u={}&y={}&g={}",
                    url_enc(&username),
                    url_enc(&api_key),
                    game_id
                );
                if let Ok(resp) = agent.get(&url_prog).call() {
                    if let Ok(val) = resp.into_json::<serde_json::Value>() {
                        let title = val.get("Title").and_then(|s| s.as_str()).unwrap_or("Jeu RetroAchievements").to_string();
                        let mut entries = Vec::new();
                        if let Some(obj) = val.get("Achievements").and_then(|a| a.as_object()) {
                            for (key_id, item) in obj {
                                let id = item.get("ID").and_then(|n| n.as_u64()).or_else(|| key_id.parse::<u64>().ok()).unwrap_or(0) as u32;
                                let ach_title = item.get("Title").and_then(|s| s.as_str()).unwrap_or("Succes").to_string();
                                let desc = item.get("Description").and_then(|s| s.as_str()).unwrap_or("").to_string();
                                let points = item.get("Points").and_then(|n| n.as_u64()).unwrap_or(0) as u32;
                                let earned = item.get("DateEarned").and_then(|s| s.as_str()).is_some()
                                    || item.get("DateEarnedHardcore").and_then(|s| s.as_str()).is_some();
                                entries.push(RaAchievementEntry {
                                    id,
                                    title: ach_title,
                                    description: desc,
                                    points,
                                    mem_addr: String::new(),
                                    badge: badge_name(item),
                                    earned,
                                    earned_this_session: false,
                                });
                            }
                        }
                        entries.sort_by(|a, b| (!a.earned, a.title.as_str()).cmp(&(!b.earned, b.title.as_str())));
                        let earned_cnt = entries.iter().filter(|e| e.earned).count();
                        let total_cnt = entries.len();
                        if let Ok(mut g) = state.lock() {
                            g.status = format!(
                                "Lecture seule ({}/{} succès) : connecte-toi dans Paramètres pour les débloquer en jeu.",
                                earned_cnt, total_cnt
                            );
                            g.game_id = game_id;
                            g.game_title = title;
                            g.active_rules_count = 0;
                            g.entries = entries;
                        }
                        return;
                    }
                }
            }

            if let Ok(mut g) = state.lock() {
                g.status = "Connecte-toi dans Paramètres > RetroAchievements.".into();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ra_https() {
        let agent = build_ra_agent().expect("Agent HTTPS KO");
        let resp = agent
            .get("https://retroachievements.org/dorequest.php?r=gameid&m=3d45c1ee9abd5738df46d2bdda8b57dc")
            .call()
            .expect("Appel HTTPS RA.org echoue");
        let val: serde_json::Value = resp.into_json().expect("JSON RA.org invalide");
        assert!(val.get("Success").and_then(|b| b.as_bool()).unwrap_or(false));
    }
}
