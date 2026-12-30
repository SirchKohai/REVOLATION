//! Partie en cours : image du jeu, compteur d'images et menu rapide (Échap / bouton Guide).

use super::*;
use crate::achievements::RaAchievementEntry;

pub(super) const SLOTS: u8 = 3;

#[derive(PartialEq, Eq, Clone, Copy)]
pub(super) enum Quick {
    Resume,
    Save,
    Load,
    Speed,
    Aspect,
    Screens,
    Resolution,
    Filter,
    Lossless,
    Palette,
    Sound,
    Settings,
    Quit,
}

fn next_of<'a>(list: &'a [(&'a str, &'a str)], cur: &str) -> &'a str {
    let idx = list.iter().position(|(id, _)| *id == cur).unwrap_or(0);
    list[(idx + 1) % list.len()].0
}

fn label_of<'a>(list: &'a [(&'a str, &'a str)], cur: &str) -> &'a str {
    list.iter().find(|(id, _)| *id == cur).unwrap_or(&list[0]).1
}

impl RevolationNativeApp {
    pub(super) fn is_gb_game(&self) -> bool {
        matches!(self.active_play_console, ConsoleCategory::GameBoy | ConsoleCategory::GameBoyColor)
    }

    fn is_linked(&self) -> bool {
        self.core.as_ref().is_some_and(|c| c.is_linked())
    }

    pub(super) fn pause_tabs(&self) -> Vec<PauseTab> {
        let mut tabs = vec![PauseTab::Game, PauseTab::Achievements];
        if self.is_gb_game() {
            tabs.push(PauseTab::Link);
        }
        tabs
    }

    pub(super) fn quick_items(&self) -> Vec<Quick> {
        #[cfg(not(target_os = "android"))]
        let hosted = self.eglantine_session.is_some();
        #[cfg(target_os = "android")]
        let hosted = false;
        let linked = self.is_linked();
        let mut v = vec![Quick::Resume];
        if !hosted {
            v.push(Quick::Save);
            if !linked {
                v.extend([Quick::Load, Quick::Speed]);
            }
        }
        v.push(Quick::Aspect);
        if self.screens_option().is_some() {
            v.push(Quick::Screens);
        }
        if self.resolution_option().is_some() {
            v.push(Quick::Resolution);
        }
        v.push(Quick::Filter);
        if self.active_play_console == ConsoleCategory::GameBoy {
            v.push(Quick::Palette);
        }
        #[cfg(not(target_os = "android"))]
        v.push(Quick::Lossless);
        v.extend([Quick::Sound, Quick::Settings, Quick::Quit]);
        v
    }

    /// Disposition des deux écrans (DS et 3DS).
    fn screens_option(&self) -> Option<&'static core_options::CoreOption> {
        let key = match self.active_play_console.id() {
            "nds" => "melonds_screen_layout1",
            "3ds" => core_options::LAYOUT_3DS,
            _ => return None,
        };
        self.settings.options_of(self.active_play_console.id()).iter().find(|o| o.key == key)
    }

    fn resolution_option(&self) -> Option<&'static core_options::CoreOption> {
        const KEYS: &[&str] = &[
            "dolphin_efb_scale",
            "pcsx2_upscale_multiplier",
            "beetle_psx_internal_resolution",
            "citra_resolution_factor",
            "melonds_opengl_resolution",
            "ppsspp_internal_resolution",
            "vita3k_resolution_multiplier",
            "reicast_internal_resolution",
            "mupen64plus-43screensize",
            "xemu_surface_scale",
            "rpcs3_resolution_scale",
            "shadps4_game_resolution",
            "xenia_draw_resolution_scale",
            "revo_switch_res",
        ];
        self.settings
            .options_of(self.active_play_console.id())
            .iter()
            .find(|o| KEYS.contains(&o.key))
    }

    pub(super) fn run_quick(&mut self, q: Quick) {
        let cid = self.active_play_console.id();
        let slot = self.active_slot;
        match q {
            Quick::Resume => self.paused = false,
            Quick::Save => self.save_state(slot),
            Quick::Load => {
                if self.core.as_ref().is_some_and(|c| c.slot_exists(slot)) {
                    self.paused = false;
                }
                self.load_state(slot);
            }
            Quick::Speed => self.speed_idx = (self.speed_idx + 1) % SPEED_MODES.len(),
            Quick::Aspect => self
                .settings
                .edit_video(cid, |v| v.aspect_ratio = next_of(ASPECT_RATIOS, &v.aspect_ratio).into()),
            Quick::Screens => {
                if let Some(o) = self.screens_option() {
                    let value = next_of(o.choices, &self.settings.core_option(cid, o));
                    self.settings.set_core_option(cid, o.key, value);
                    for (k, v) in core_options::engine_options(o.key, value) {
                        crate::core::libretro::set_core_option(k, &v);
                    }
                }
            }
            Quick::Resolution => {
                if let Some(o) = self.resolution_option() {
                    let value = next_of(o.choices, &self.settings.core_option(cid, o));
                    self.settings.set_core_option(cid, o.key, value);
                    let lbl = label_of(o.choices, value);
                    if o.restart {
                        self.toast(format!("Résolution interne : {lbl} (au prochain lancement)"), accent2());
                    } else {
                        for (k, v) in core_options::engine_options(o.key, value) {
                            crate::core::libretro::set_core_option(k, &v);
                        }
                    }
                }
            }
            Quick::Filter => {
                self.settings
                    .edit_video(cid, |v| v.video_filter = next_of(VIDEO_FILTERS, &v.video_filter).into());
                self.frame_dirty = true;
            }
            Quick::Palette => {
                self.settings.edit_video(cid, |v| {
                    let i = DMG_PALETTES.iter().position(|p| p.id == v.palette).unwrap_or(0);
                    v.palette = DMG_PALETTES[(i + 1) % DMG_PALETTES.len()].id.into();
                });
                self.frame_dirty = true;
            }
            Quick::Lossless => {
                if self.lossless_install.is_none() {
                    self.rescan_lossless(false);
                }
                if self.lossless_install.is_none() {
                    self.toast("Lossless Scaling non détecté sur ce PC (Paramètres > Affichage).", ACCENT_RED);
                } else {
                    let mut next_mode = crate::config::LosslessMode::Off;
                    self.settings.edit_video(cid, |v| {
                        v.lossless_scaling = v.lossless_scaling.next();
                        next_mode = v.lossless_scaling;
                    });
                    if next_mode != crate::config::LosslessMode::Off && self.settings.screen == ScreenMode::Full {
                        let ctx = self.egui_ctx.clone();
                        self.set_screen(&ctx, ScreenMode::Wide);
                        self.toast("Lossless Scaling : passage en Widescreen (sans bordure).", ACCENT_GOLD);
                    }
                }
            }
            Quick::Sound => self.set_muted(!self.settings.muted),
            Quick::Settings => self.open_settings(Some(self.active_play_console), SettingsSection::Engine),
            Quick::Quit => self.return_from_play(),
        }
    }

    pub(super) fn set_muted(&mut self, muted: bool) {
        self.settings.muted = muted;
        self.audio.set_muted(muted);
        self.bgm.set_enabled(self.settings.bgm_enabled && !muted);
        self.bgm.set_sfx_enabled(self.settings.ui_sfx_enabled && !muted);
        self.settings.save();
    }

    pub(super) fn render_play_view(&mut self, ctx: &egui::Context) {
        let video = self.settings.video(self.active_play_console.id());
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(Color32::BLACK))
            .show(ctx, |ui| {
                let area = ui.max_rect();
                self.touch_screen.image = Rect::NOTHING;
                if let Some((tex, tsz)) = self.game_image() {
                    let (fw, fh) = (tsz.x.max(1.0), tsz.y.max(1.0));
                    let size = if video.aspect_ratio == "fill" {
                        area.size()
                    } else {
                        let aspect = match video.aspect_ratio.as_str() {
                            "4:3" => 4.0 / 3.0,
                            "16:9" => 16.0 / 9.0,
                            _ => crate::core::libretro::display_aspect().unwrap_or(fw / fh),
                        };
                        if area.width() / area.height() > aspect {
                            Vec2::new(area.height() * aspect, area.height())
                        } else {
                            Vec2::new(area.width(), area.width() / aspect)
                        }
                    };
                    let rect = Rect::from_center_size(area.center(), size);
                    self.touch_screen.image = rect;
                    let s = size.x / fw;
                    let painter = ui.painter();
                    painter.image(tex, rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                    if video.video_filter == "lcd_matrix" && s >= 3.0 && fw <= 256.0 {
                        let line = Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(0, 0, 0, 52));
                        for x in 1..fw as usize {
                            painter.vline(rect.left() + x as f32 * s, rect.y_range(), line);
                        }
                        let sy = size.y / fh;
                        for y in 1..fh as usize {
                            painter.hline(rect.x_range(), rect.top() + y as f32 * sy, line);
                        }
                    } else if video.video_filter == "crt_scanlines" {
                        let line = Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(0, 0, 0, 82));
                        let mut y = rect.top();
                        while y < rect.bottom() {
                            painter.hline(rect.x_range(), y, line);
                            y += 3.0;
                        }
                    }
                }
                // Seule information affichée pendant la partie : le nombre d'images par seconde.
                let ls_mode = self.lossless_last_target;
                let (fps, align, at) = if let Some(mult) = ls_mode.multiplier() {
                    let text = if self.lossless.is_overlay_active() {
                        format!("{:.0} FPS · LS x{}", self.measured_fps, mult)
                    } else {
                        format!("{:.0} FPS · LS (attente…)", self.measured_fps)
                    };
                    // Laisse le coin haut-gauche libre pour le compteur FPS natif de Lossless Scaling (`DrawFps`).
                    (text, egui::Align2::RIGHT_TOP, area.right_top() + Vec2::new(-10.0, 8.0))
                } else {
                    (format!("{:.0} FPS", self.measured_fps), egui::Align2::LEFT_TOP, area.left_top() + Vec2::new(10.0, 8.0))
                };
                let font = FontId::proportional(11.0);
                let shade = Color32::from_black_alpha(190);
                ui.painter().text(at + Vec2::splat(1.0), align, &fps, font.clone(), shade);
                ui.painter().text(at, align, &fps, font, Color32::from_white_alpha(190));
                self.paint_touch_cursor(ui.painter());
                self.paint_touch_pad(ui.painter(), area);
            });

        if self.paused {
            self.render_quick_menu(ctx);
        } else if !self.settings_open {
            ctx.set_cursor_icon(egui::CursorIcon::None);
        }
    }

    fn render_quick_menu(&mut self, ctx: &egui::Context) {
        let screen = ctx.screen_rect();
        egui::Area::new(egui::Id::new("quick_menu_bg"))
            .order(egui::Order::Background)
            .fixed_pos(screen.min)
            .constrain(false)
            .interactable(false)
            .show(ctx, |ui| {
                ui.painter().rect_filled(screen, Rounding::ZERO, Color32::from_black_alpha(130));
            });

        egui::Window::new("quick_menu")
            .title_bar(false)
            .resizable(false)
            .frame(
                egui::Frame::none()
                    .fill(Color32::from_rgb(15, 19, 32))
                    .stroke(Stroke::new(1.0_f32, LINE_SUBTLE))
                    .rounding(Rounding::same(20.0))
                    .inner_margin(20.0),
            )
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.set_width(540.0);
                ui.set_min_height(524.0); // même taille pour tous les onglets
                ui.horizontal(|ui| {
                    let title = self
                        .core
                        .as_ref()
                        .map(|c| c.rom_title.clone())
                        .unwrap_or_else(|| self.eglantine_title.clone());
                    ui.add(
                        egui::Label::new(RichText::new(title).size(18.0).strong().color(Color32::WHITE))
                            .truncate()
                            .selectable(false),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if close_button(ui).clicked() {
                            self.bgm.play_press();
                            self.paused = false;
                        }
                    });
                });
                ui.add_space(12.0);

                let tabs = self.pause_tabs();
                if !tabs.contains(&self.pause_tab) {
                    self.pause_tab = PauseTab::Game;
                }
                let tab_w = (540.0 - 8.0 * (tabs.len() as f32 - 1.0)) / tabs.len() as f32;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    for tab in tabs {
                        let (lbl, col) = match tab {
                            PauseTab::Game => ("Partie", accent()),
                            PauseTab::Achievements => ("Succès", ACCENT_GOLD),
                            PauseTab::Link => ("Câble Link", ACCENT_OK),
                        };
                        let on = self.pause_tab == tab;
                        let btn = egui::Button::new(RichText::new(lbl).strong().color(if on { ON_ACCENT } else { TEXT_MAIN }))
                            .fill(if on { col } else { BG_CARD2 })
                            .rounding(Rounding::same(12.0))
                            .min_size(Vec2::new(tab_w, 36.0));
                        if ui.add(btn).clicked() {
                            self.bgm.play_press();
                            self.pause_tab = tab;
                        }
                    }
                });
                ui.add_space(14.0);
                match self.pause_tab {
                    PauseTab::Game => self.render_pause_game(ui),
                    PauseTab::Achievements => self.render_pause_achievements(ui),
                    PauseTab::Link => self.render_pause_link(ui, ctx),
                }
                if self.gamepad_connected {
                    ui.add_space(10.0);
                    let hint = if self.pause_tab == PauseTab::Game {
                        "Haut / Bas : choisir · Gauche / Droite : emplacement · A : valider · B : reprendre · L1 / R1 : onglets"
                    } else {
                        "Croix : choisir · A : valider · B : reprendre · L1 / R1 : onglets"
                    };
                    ui.label(RichText::new(hint).size(10.5).color(TEXT_MUTED));
                }
            });
    }

    fn render_pause_game(&mut self, ui: &mut egui::Ui) {
        let items = self.quick_items();
        let focus = (self.gamepad_connected && !self.settings_open)
            .then(|| items.get(self.pad_pause_idx).copied())
            .flatten();
        let linked = self.is_linked();

        // Trois sauvegardes instantanées (cores Libretro).
        #[cfg(not(target_os = "android"))]
        let hosted = self.eglantine_session.is_some();
        #[cfg(target_os = "android")]
        let hosted = false;
        if !hosted {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                let w = (540.0 - 10.0 * (SLOTS as f32 - 1.0)) / SLOTS as f32;
                for slot in 1..=SLOTS {
                    let exists = self.core.as_ref().is_some_and(|c| c.slot_exists(slot));
                    let on = self.active_slot == slot;
                    egui::Frame::none()
                        .fill(BG_CARD)
                        .stroke(Stroke::new(if on { 1.8_f32 } else { 1.0_f32 }, if on { accent2() } else { LINE_SUBTLE }))
                        .rounding(Rounding::same(14.0))
                        .inner_margin(10.0)
                        .show(ui, |ui| {
                            ui.set_width(w - 20.0);
                            ui.vertical(|ui| {
                                ui.label(RichText::new(format!("Sauvegarde {}", slot)).strong().color(TEXT_MAIN));
                                ui.label(
                                    RichText::new(if exists { "Enregistrée" } else { "Vide" })
                                        .size(11.0)
                                        .color(if exists { ACCENT_OK } else { TEXT_MUTED }),
                                );
                                ui.add_space(6.0);
                                for (q, lbl, enabled) in
                                    [(Quick::Save, "Sauver", true), (Quick::Load, "Charger", exists && !linked)]
                                {
                                    let hot = on && focus == Some(q);
                                    let btn = egui::Button::new(RichText::new(lbl).size(12.5))
                                        .fill(BG_CARD2)
                                        .stroke(Stroke::new(if hot { 2.0_f32 } else { 0.0_f32 }, Color32::WHITE))
                                        .rounding(Rounding::same(9.0))
                                        .min_size(Vec2::new(w - 20.0, 28.0));
                                    if ui.add_enabled(enabled, btn).clicked() {
                                        self.bgm.play_press();
                                        self.active_slot = slot;
                                        self.run_quick(q);
                                    }
                                }
                            });
                        });
                }
            });
            ui.add_space(12.0);
        }

        let v = self.settings.video(self.active_play_console.id());
        let screens = self.screens_option().map_or("", |o| label_of(o.choices, &self.settings.core_option(self.active_play_console.id(), o)));
        let res_opt = self.resolution_option();
        let res_lbl = res_opt.map_or("", |o| label_of(o.choices, &self.settings.core_option(self.active_play_console.id(), o)));
        let palette = DMG_PALETTES.iter().find(|p| p.id == v.palette).unwrap_or(&DMG_PALETTES[0]).name;
        ui.spacing_mut().item_spacing.y = 6.0;
        for q in items {
            let (lbl, value) = match q {
                Quick::Speed => ("Vitesse", format!("x{}", SPEED_MODES[self.speed_idx])),
                Quick::Aspect => ("Format de l'image", label_of(ASPECT_RATIOS, &v.aspect_ratio).to_string()),
                Quick::Screens => ("Disposition des écrans", screens.to_string()),
                Quick::Resolution => (
                    if res_opt.is_some_and(|o| o.restart) { "Résolution interne (relancer)" } else { "Résolution interne" },
                    res_lbl.to_string(),
                ),
                Quick::Filter => ("Filtre", label_of(VIDEO_FILTERS, &v.video_filter).to_string()),
                Quick::Lossless => (
                    "Lossless Scaling",
                    if self.lossless_install.is_some() {
                        v.lossless_scaling.label().to_string()
                    } else {
                        "Non installé".to_string()
                    },
                ),
                Quick::Palette => ("Palette", palette.to_string()),
                Quick::Sound => ("Son", if self.settings.muted { "Coupé" } else { "Activé" }.to_string()),
                Quick::Settings => ("Paramètres de la console", String::new()),
                _ => continue,
            };
            if menu_row(ui, lbl, &value, focus == Some(q)).clicked() {
                self.bgm.play_press();
                self.run_quick(q);
            }
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            for (q, lbl, fill, fg) in [
                (Quick::Resume, "Reprendre", accent(), ON_ACCENT),
                (Quick::Quit, "Quitter le jeu", BG_CARD2, ACCENT_RED),
            ] {
                let hot = focus == Some(q);
                let btn = egui::Button::new(RichText::new(lbl).strong().color(fg))
                    .fill(fill)
                    .stroke(Stroke::new(if hot { 2.2_f32 } else { 0.0_f32 }, Color32::WHITE))
                    .rounding(Rounding::same(12.0))
                    .min_size(Vec2::new(265.0, 40.0));
                if ui.add(btn).clicked() {
                    self.bgm.play_press();
                    self.run_quick(q);
                }
            }
        });
    }

    /// Ligne d'un succès, avec son image officielle.
    pub(super) fn achievement_row(&mut self, ui: &mut egui::Ui, ent: &RaAchievementEntry) {
        let tex = self.badges.get(ui.ctx(), &ent.badge, ent.earned);
        egui::Frame::none()
            .fill(if ent.earned { Color32::from_rgb(28, 30, 44) } else { BG_CARD })
            .stroke(Stroke::new(1.0_f32, if ent.earned { ACCENT_GOLD } else { LINE_SUBTLE }))
            .rounding(Rounding::same(12.0))
            .inner_margin(8.0)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(48.0), egui::Sense::hover());
                    paint_badge(ui.painter(), rect, tex, if ent.earned { ACCENT_GOLD } else { TEXT_MUTED });
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new(format!("{}  (+{} pts)", ent.title, ent.points))
                                .size(13.0)
                                .strong()
                                .color(if ent.earned { TEXT_MAIN } else { TEXT_MUTED }),
                        );
                        if !ent.description.is_empty() {
                            ui.label(RichText::new(&ent.description).size(11.5).color(TEXT_MUTED));
                        }
                    });
                });
            });
        ui.add_space(5.0);
    }

    pub(super) fn achievement_filter(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            for (val, lbl) in [(0u8, "Tous"), (1u8, "Débloqués"), (2u8, "Restants")] {
                if chip(ui, lbl, self.ra_filter == val, ACCENT_GOLD).clicked() {
                    self.ra_filter = val;
                }
            }
        });
    }

    pub(super) fn filtered_achievements(&self, all: &[RaAchievementEntry]) -> Vec<RaAchievementEntry> {
        all.iter()
            .filter(|e| match self.ra_filter {
                1 => e.earned,
                2 => !e.earned,
                _ => true,
            })
            .cloned()
            .collect()
    }

    fn render_pause_achievements(&mut self, ui: &mut egui::Ui) {
        let cloud = self.achievements.cloud_snapshot();
        let total = cloud.entries.len();
        if total == 0 {
            ui.label(RichText::new(&cloud.status).size(12.5).color(TEXT_MUTED));
            return;
        }
        let done = cloud.entries.iter().filter(|e| e.earned).count();
        let pts: u32 = cloud.entries.iter().filter(|e| e.earned).map(|e| e.points).sum();
        ui.label(
            RichText::new(format!("{} · {} / {} succès · {} pts", cloud.game_title, done, total, pts))
                .size(13.0)
                .strong()
                .color(ACCENT_GOLD),
        );
        ui.add_space(4.0);
        ui.add(egui::ProgressBar::new(done as f32 / total as f32).fill(ACCENT_GOLD));
        ui.add_space(6.0);
        self.achievement_filter(ui);
        ui.add_space(6.0);
        egui::ScrollArea::vertical().max_height(320.0).auto_shrink([false, true]).show(ui, |ui| {
            for ent in self.filtered_achievements(&cloud.entries) {
                self.achievement_row(ui, &ent);
            }
            self.pad_scroll(ui);
        });
    }

    fn render_pause_link(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let big = |label: &str, fill: Color32, fg: Color32, w: f32| {
            egui::Button::new(RichText::new(label).size(14.0).strong().color(fg))
                .fill(fill)
                .rounding(Rounding::same(12.0))
                .min_size(Vec2::new(w, 42.0))
        };
        let on_gambatte = self
            .core
            .as_ref()
            .is_some_and(|c| c.core_name.to_ascii_lowercase().contains("gambatte"));
        if !on_gambatte {
            ui.label(
                RichText::new("Le câble link fonctionne avec le moteur Gambatte. Sauvegarde ta partie dans le jeu avant de relancer.")
                    .color(TEXT_MUTED),
            );
            ui.add_space(8.0);
            if ui.add(big("Relancer avec Gambatte", ACCENT_OK, ON_ACCENT, 540.0)).clicked() {
                self.bgm.play_press();
                self.settings.engines.insert(self.active_play_console.id().into(), "gambatte".into());
                if let Some(rom) = self.core.as_ref().map(|c| c.rom_path.clone()) {
                    self.launch_rom(&rom);
                    self.paused = true;
                    self.pause_tab = PauseTab::Link;
                }
            }
            return;
        }

        let st = self.link_mgr.snapshot();
        match st.state {
            LinkState::Idle => {
                ui.label(
                    RichText::new("Joue avec un ami, sur le même réseau ou par Internet : l'un crée le lobby, l'autre entre le code.")
                        .color(TEXT_MUTED),
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    if ui.add(big("Créer un lobby", accent(), ON_ACCENT, 265.0)).clicked() {
                        self.bgm.play_press();
                        self.link_joining = false;
                        self.link_mgr.create_link();
                    }
                    if ui.add(big("Rejoindre un ami", BG_CARD2, TEXT_MAIN, 265.0)).clicked() {
                        self.bgm.play_press();
                        self.link_joining = !self.link_joining;
                        self.link_code_input.clear();
                    }
                });
                if self.link_joining {
                    ui.add_space(12.0);
                    self.render_code_pad(ui);
                }
                if !st.message.is_empty() {
                    ui.add_space(8.0);
                    ui.label(RichText::new(&st.message).strong().color(ACCENT_GOLD));
                }
            }
            LinkState::Hosting => {
                ui.label(RichText::new("Donne ce code à ton ami :").strong());
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    for ch in st.code.chars() {
                        digit_box(ui, Some(ch), accent());
                    }
                    ui.add_space(10.0);
                    if ui.add(big("Copier", accent(), ON_ACCENT, 90.0)).clicked() {
                        ctx.copy_text(st.code.clone());
                        self.toast(format!("Code {} copié.", st.code), ACCENT_OK);
                    }
                    if ui.add(big("Annuler", BG_CARD2, ACCENT_RED, 90.0)).clicked() {
                        self.link_mgr.disconnect();
                    }
                });
                ui.add_space(8.0);
                ui.label(RichText::new(&st.message).color(ACCENT_GOLD));
            }
            LinkState::Joining => {
                ui.label(RichText::new(format!("Code {} · {}", st.code, st.message)).strong().color(ACCENT_GOLD));
                ui.add_space(8.0);
                if ui.add(big("Annuler", BG_CARD2, ACCENT_RED, 120.0)).clicked() {
                    self.link_mgr.disconnect();
                }
            }
            LinkState::Connected => {
                ui.label(RichText::new(format!("Câble branché · code {}", st.code)).size(16.0).strong().color(ACCENT_OK));
                ui.label(
                    RichText::new(format!("{} · {:.0} ms · {} octets échangés", st.route, st.rtt_ms, st.bytes_exchanged))
                        .size(12.0)
                        .color(TEXT_MUTED),
                );
                if !st.message.is_empty() {
                    ui.label(RichText::new(&st.message).size(12.0).color(ACCENT_GOLD));
                }
                ui.add_space(6.0);
                ui.label(
                    RichText::new("Reprends la partie et va au point d'échange du jeu, comme avec deux vraies consoles.")
                        .size(12.5)
                        .color(TEXT_MAIN),
                );
                ui.add_space(8.0);
                if ui.add(big("Débrancher le câble", BG_CARD2, ACCENT_RED, 180.0)).clicked() {
                    self.bgm.play_press();
                    self.link_mgr.disconnect();
                }
            }
        }
    }

    /// Saisie du code : clavier du PC, souris ou manette.
    fn render_code_pad(&mut self, ui: &mut egui::Ui) {
        ui.input(|i| {
            for ev in &i.events {
                match ev {
                    egui::Event::Text(t) | egui::Event::Paste(t) => self.link_code_input.push_str(t),
                    egui::Event::Key { key: Key::Backspace, pressed: true, .. } => {
                        self.link_code_input.pop();
                    }
                    _ => {}
                }
            }
        });
        let mut hit: Option<char> = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(8.0);
            ui.vertical(|ui| {
                ui.label(RichText::new("Code à 4 chiffres").size(12.0).color(TEXT_MUTED));
                ui.horizontal(|ui| {
                    let code: Vec<char> = self.link_code_input.chars().collect();
                    for i in 0..4 {
                        digit_box(ui, code.get(i).copied(), ACCENT_OK);
                    }
                });
            });
            ui.add_space(16.0);
            egui::Grid::new("link_keypad").spacing([6.0, 6.0]).show(ui, |ui| {
                for (i, c) in "12345678900<".chars().enumerate() {
                    // Dernière rangée : 0 puis effacer.
                    if i == 9 {
                        ui.label("");
                        continue;
                    }
                    let label = if c == '<' { "Eff.".to_string() } else { c.to_string() };
                    let btn = egui::Button::new(RichText::new(label).size(14.0).strong())
                        .fill(BG_CARD2)
                        .rounding(Rounding::same(9.0))
                        .min_size(Vec2::new(54.0, 32.0));
                    if ui.add(btn).clicked() {
                        hit = Some(c);
                    }
                    if i % 3 == 2 {
                        ui.end_row();
                    }
                }
            });
        });
        match hit {
            Some('<') => {
                self.link_code_input.pop();
            }
            Some(c) => self.link_code_input.push(c),
            None => {}
        }
        self.link_code_input.retain(|c| c.is_ascii_digit());
        self.link_code_input.truncate(4);
        if self.link_code_input.len() == 4 {
            self.link_mgr.join_link(&self.link_code_input);
            self.link_joining = false;
        }
    }
}

fn digit_box(ui: &mut egui::Ui, digit: Option<char>, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(50.0, 58.0), egui::Sense::hover());
    ui.painter().rect(rect, Rounding::same(12.0), BG_DEEP, Stroke::new(2.0_f32, color));
    if let Some(d) = digit {
        ui.painter()
            .text(rect.center(), egui::Align2::CENTER_CENTER, d, FontId::proportional(30.0), Color32::WHITE);
    }
}
