//! Pilotage scénarisé (feature `uitest`) : clics, clavier, manette simulée et captures d'écran.
//! `REVO_SCRIPT` désigne un fichier texte, une action par ligne ; voir `tools/ui_test.py`.

use super::*;
use std::collections::VecDeque;
use std::time::Duration;

pub(super) struct UiTest {
    steps: VecDeque<String>,
    resume_at: Instant,
    pending_shot: Option<PathBuf>,
    pub pad_events: Vec<(String, bool)>,
    release: Option<String>,
}

impl UiTest {
    pub(super) fn from_env() -> Option<Self> {
        let script = fs::read_to_string(std::env::var_os("REVO_SCRIPT")?).ok()?;
        Some(Self {
            steps: script.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect(),
            resume_at: Instant::now(),
            pending_shot: None,
            pad_events: Vec::new(),
            release: None,
        })
    }
}

impl RevolationNativeApp {
    pub(super) fn uitest_input(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        let Some(t) = self.uitest.as_mut() else { return };
        // Le scénario est seul aux commandes ; on garde les captures demandées.
        for ev in raw.events.drain(..) {
            if let egui::Event::Screenshot { image, .. } = ev {
                if let Some(path) = t.pending_shot.take() {
                    let [w, h] = image.size;
                    let rgba: Vec<u8> = image.pixels.iter().flat_map(|c| [c.r(), c.g(), c.b(), 255]).collect();
                    image::save_buffer(&path, &rgba, w as u32, h as u32, image::ColorType::Rgba8).expect("capture");
                }
            }
        }
        raw.focused = true;
        ctx.request_repaint();
        if let Some(b) = t.release.take() {
            t.pad_events.push((b, false));
            return;
        }
        if t.pending_shot.is_some() || Instant::now() < t.resume_at {
            return;
        }
        let Some(step) = t.steps.pop_front() else {
            { crate::platform::quit_now(); std::process::exit(0) }
        };
        let (cmd, arg) = step.split_once(' ').unwrap_or((&step, ""));
        let modifiers = egui::Modifiers::NONE;
        // Positions données pour un écran de 1280x720, quelle que soit la taille réelle de la fenêtre.
        let k = ctx.screen_rect().size() / egui::vec2(1280.0, 720.0);
        match cmd {
            "wait" => t.resume_at = Instant::now() + Duration::from_secs_f32(arg.parse().unwrap()),
            "click" | "move" => {
                let v: Vec<f32> = arg.split(' ').map(|x| x.parse().unwrap()).collect();
                let pos = Pos2::new(v[0] * k.x, v[1] * k.y);
                raw.events.push(egui::Event::PointerMoved(pos));
                if cmd == "click" {
                    t.steps.push_front(format!("up {arg}"));
                    t.steps.push_front(format!("down {arg}"));
                }
            }
            "down" | "up" => {
                let v: Vec<f32> = arg.split(' ').map(|x| x.parse().unwrap()).collect();
                raw.events.push(egui::Event::PointerButton {
                    pos: Pos2::new(v[0] * k.x, v[1] * k.y),
                    button: egui::PointerButton::Primary,
                    pressed: cmd == "down",
                    modifiers,
                });
            }
            "key" => {
                let key = Key::from_name(arg).expect("touche");
                for pressed in [true, false] {
                    raw.events.push(egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers });
                }
            }
            // Touche maintenue : « hold K » puis « unhold K »
            "hold" | "unhold" => {
                let key = Key::from_name(arg).expect("touche");
                raw.events.push(egui::Event::Key { key, physical_key: None, pressed: cmd == "hold", repeat: false, modifiers });
            }
            // Doigt : « touch id x y » puis « untouch id x y »
            "touch" | "untouch" => {
                let v: Vec<f32> = arg.split(' ').map(|x| x.parse().unwrap()).collect();
                raw.events.push(egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(v[0] as u64),
                    phase: if cmd == "touch" { egui::TouchPhase::Start } else { egui::TouchPhase::End },
                    pos: Pos2::new(v[1], v[2]),
                    force: None,
                });
            }
            "text" => raw.events.push(egui::Event::Text(arg.into())),
            "pad" => {
                t.pad_events.push((arg.into(), true));
                t.release = Some(arg.into());
            }
            // Manette fictive de SDL (`REVO_VPAD`) : masque de boutons puis stick gauche x y.
            #[cfg(not(target_os = "android"))]
            "vpad" => {
                let v: Vec<i32> = arg.split(' ').map(|x| x.parse().unwrap()).collect();
                let axis = |i: usize| v.get(i).map_or(0, |x| *x as i16);
                *crate::gamepad::virtual_pad::STATE.lock().unwrap() = (v[0] as u32, [axis(1), axis(2), axis(3), axis(4), -32768, -32768]);
            }
            // Doigt sur le pavé tactile de la manette fictive ; sans position, le doigt se lève.
            #[cfg(not(target_os = "android"))]
            "vfinger" => {
                let v: Vec<f32> = arg.split(' ').filter_map(|x| x.parse().ok()).collect();
                *crate::gamepad::virtual_pad::FINGER.lock().unwrap() = (v.len() == 2).then(|| [v[0], v[1]]);
            }
            "drop" => raw.dropped_files.push(egui::DroppedFile { path: Some(arg.into()), ..Default::default() }),
            "launch" => self.launch_rom(Path::new(arg)),
            // Page d'une console : « console ps3 » (accueil), « jeux ps3 » (bibliothèque), « bios ps3 »
            "console" | "jeux" | "bios" => {
                let cat = ALL_CONSOLES.iter().copied().find(|c| c.id() == arg).expect("console");
                self.select_console(cat);
                self.view = if cmd == "console" { ScreenView::Home } else { ScreenView::Library };
                if cmd == "bios" {
                    self.open_settings(Some(cat), SettingsSection::Bios);
                }
            }
            // Liste factice : les vrais succès demandent un compte.
            "succes" => {
                let entry = |id, title: &str, earned| crate::achievements::RaAchievementEntry {
                    id,
                    title: title.into(),
                    description: "Description du succès".into(),
                    points: 5,
                    badge: arg.into(),
                    earned,
                    ..Default::default()
                };
                let mut g = self.achievements.ra_cloud.lock().unwrap();
                g.entries = vec![entry(1, "Premier badge", true), entry(2, "Deuxième badge", false), entry(3, "Troisième badge", false)];
                g.game_title = "Jeu de test".into();
                drop(g);
                self.achievements.popups.push(crate::achievements::AchievementPopup {
                    title: "Premier badge".into(),
                    badge: arg.into(),
                    description: "Description du succès".into(),
                    points: 5,
                    is_banner: false,
                    created_at: Instant::now(),
                    duration_secs: 6.0,
                });
            }
            "shot" => {
                t.pending_shot = Some(arg.into());
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot);
            }
            "state" => {
                let line = format!(
                    "{arg}: vue={} pause={} menu={} param={} section={} remap={:?} plein={} link={:?} fps={:.0} images={} moteur={:?} audio={:?} manette={:?}",
                    self.view as u8,
                    self.paused,
                    self.drawer_open,
                    self.settings_open,
                    self.settings_section as u8,
                    self.remapping,
                    ctx.input(|i| i.viewport().fullscreen.unwrap_or(false)),
                    self.link_mgr.snapshot(),
                    self.measured_fps,
                    self.core.as_ref().map_or(0, |c| c.frames_executed),
                    self.core.as_ref().map(|c| (c.fps, c.sample_rate, c.run_ms, c.last_frame_ms, c.gpu_frame.is_some(), self.dt_avg * 1000.0)),
                    self.audio.diag_summary(),
                    (self.gamepad_connected, &self.pad_pressed, self.pad_sticks, ctx.input(|i| i.viewport().focused), ctx.screen_rect().size(), ctx.pixels_per_point()),
                );
                use std::io::Write;
                let mut f = fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(crate::config::project_root().join("etat.txt"))
                    .unwrap();
                writeln!(f, "{line}").unwrap();
            }
            _ => panic!("action inconnue : {step}"),
        }
    }
}
