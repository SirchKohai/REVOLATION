//! Barre supérieure, tiroir « Menu », panneaux de paramètres et fenêtre de crédits.

use super::*;
use crate::core::libretro::set_core_option;
use crate::core_options;

/// Moteurs d'émulation embarqués et leur licence.
const CORE_CREDITS: &[(&str, &str)] = &[
    ("Gambatte", "GPL v2"),
    ("SameBoy", "MIT"),
    ("FCEUmm", "GPL v2"),
    ("Snes9x", "usage non commercial"),
    ("mGBA", "MPL 2.0"),
    ("Beetle VB", "GPL v2"),
    ("ParaLLEl N64", "GPL v2"),
    ("Dolphin", "GPL v2+"),
    ("Genesis Plus GX", "usage non commercial"),
    ("PicoDrive", "usage non commercial"),
    ("Yabause", "GPL v2"),
    ("Flycast", "GPL v2"),
    ("PCSX ReARMed", "GPL v2"),
    ("PCSX2", "GPL"),
    ("shadPS4", "GPL v2+"),
    ("Eden (Switch)", "GPL v3+"),
    ("Eglantine (Switch 2)", "GPL v3+"),
];

fn heading(ui: &mut egui::Ui, text: &str) {
    ui.add_space(14.0);
    ui.label(RichText::new(text).size(15.0).strong().color(accent2()));
    ui.add_space(6.0);
}

/// Assombrit l'écran derrière un panneau. `true` si l'on clique à côté.
fn backdrop(ctx: &egui::Context, id: &str, alpha: u8) -> bool {
    let screen = ctx.screen_rect();
    egui::Area::new(egui::Id::new(id))
        .order(egui::Order::Middle)
        .fixed_pos(screen.min)
        .constrain(false)
        .show(ctx, |ui| {
            let (_, resp) = ui.allocate_exact_size(screen.size(), egui::Sense::click());
            ui.painter()
                .rect_filled(screen, Rounding::ZERO, Color32::from_rgba_unmultiplied(6, 8, 14, alpha));
            resp.clicked()
        })
        .inner
}

impl RevolationNativeApp {
    pub(super) fn display_name(&self) -> String {
        if self.settings.ra_username.is_empty() {
            self.settings.player_name.clone()
        } else {
            self.settings.ra_username.clone()
        }
    }

    pub(super) fn toggle_drawer(&mut self) {
        self.bgm.play_press();
        self.pad_drawer_idx = 0;
        self.drawer_open = !self.drawer_open;
        self.settings_open = false;
    }

    pub(super) fn render_pc_topbar(&mut self, ui: &mut egui::Ui) {
        let pill = Color32::from_rgba_unmultiplied(24, 30, 50, 220);
        let pill_hot = Color32::from_rgba_unmultiplied(32, 40, 66, 236);
        let line = Color32::from_rgba_unmultiplied(255, 255, 255, 36);
        ui.horizontal(|ui| {
            // Logo : ouvre la fenêtre de version et de crédits.
            let title = ui.painter().layout_no_wrap("REVOLATION".into(), FontId::proportional(17.0), Color32::WHITE);
            let (rect, logo) = ui.allocate_exact_size(Vec2::new(title.size().x + 68.0, 44.0), egui::Sense::click());
            let p = ui.painter();
            p.rect(
                rect,
                Rounding::same(22.0),
                if logo.hovered() { pill_hot } else { pill },
                Stroke::new(1.0_f32, if logo.hovered() { accent() } else { line }),
            );
            let mark = Rect::from_center_size(Pos2::new(rect.left() + 28.0, rect.center().y), Vec2::splat(30.0));
            match self.tex_logo.as_ref() {
                Some(tex) => draw_texture_fit(p, tex, mark, Color32::WHITE),
                None => draw_brand_mark(p, mark),
            }
            p.galley(Pos2::new(rect.left() + 50.0, rect.center().y - title.size().y * 0.5), title, Color32::WHITE);
            if logo.hovered() {
                self.frame_hover_id = Some(logo.id);
            }
            if logo.on_hover_text("Version et crédits").clicked() {
                self.bgm.play_press();
                self.about_open = true;
            }

            if self.view != ScreenView::Home {
                ui.add_space(8.0);
                let home = ui.add(
                    egui::Button::new(RichText::new("‹ Accueil").size(13.5).strong().color(TEXT_MAIN))
                        .fill(pill)
                        .stroke(Stroke::new(1.0_f32, line))
                        .rounding(Rounding::same(22.0))
                        .min_size(Vec2::new(104.0, 44.0)),
                );
                if home.hovered() {
                    self.frame_hover_id = Some(home.id);
                }
                if home.clicked() {
                    self.go_to(ScreenView::Home);
                }
            }

            if let crate::updater::AppUpdateState::Available(info) = self.app_update_snapshot() {
                if self.settings.ignored_update_tag != info.tag {
                    ui.add_space(8.0);
                    let upd = ui.add(
                        egui::Button::new(RichText::new(format!("⬇ MàJ {}", info.tag)).size(13.0).strong().color(ACCENT_OK))
                            .fill(pill)
                            .stroke(Stroke::new(1.2_f32, ACCENT_OK))
                            .rounding(Rounding::same(22.0))
                            .min_size(Vec2::new(116.0, 44.0)),
                    );
                    if upd.hovered() {
                        self.frame_hover_id = Some(upd.id);
                    }
                    if upd.on_hover_text("Nouvelle version disponible sur GitHub").clicked() {
                        self.bgm.play_press();
                        self.update_modal_open = true;
                    }
                }
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let initial = self.display_name().chars().next().unwrap_or('R').to_uppercase().to_string();
                let (rect, menu) = ui.allocate_exact_size(Vec2::new(118.0, 44.0), egui::Sense::click());
                let hot = menu.hovered();
                let p = ui.painter();
                p.rect(
                    rect,
                    Rounding::same(22.0),
                    if hot { pill_hot } else { pill },
                    Stroke::new(1.1_f32, if self.drawer_open || hot { accent() } else { line }),
                );
                let avatar = Pos2::new(rect.left() + 23.0, rect.center().y);
                p.circle_filled(avatar, 16.0, accent());
                p.text(avatar, egui::Align2::CENTER_CENTER, initial, FontId::proportional(14.5), ON_ACCENT);
                p.text(
                    Pos2::new((rect.left() + 42.0 + rect.right() - 12.0) * 0.5, rect.center().y),
                    egui::Align2::CENTER_CENTER,
                    "Menu",
                    FontId::proportional(14.0),
                    Color32::WHITE,
                );
                if hot {
                    self.frame_hover_id = Some(menu.id);
                }
                if menu.clicked() {
                    self.toggle_drawer();
                }
            });
        });
    }

    pub(super) fn run_drawer_item(&mut self, idx: usize) {
        self.bgm.play_press();
        match idx {
            0 => self.open_settings(None, SettingsSection::Audio),
            1 => self.go_to(ScreenView::Themes),
            _ => self.begin_closing(),
        }
    }

    pub(super) fn render_right_drawer(&mut self, ctx: &egui::Context) {
        let target = if self.drawer_open { 1.0_f32 } else { 0.0 };
        let dt = ctx.input(|i| i.unstable_dt).min(0.05);
        self.drawer_anim += (target - self.drawer_anim) * (dt * 14.0).min(1.0);
        if (self.drawer_anim - target).abs() < 0.005 {
            self.drawer_anim = target;
        }
        if self.drawer_anim <= 0.005 {
            return;
        }
        ctx.request_repaint();
        if !self.settings_open && backdrop(ctx, "pc_drawer_backdrop", (self.drawer_anim * 160.0) as u8) {
            self.drawer_open = false;
        }
        let screen = ctx.screen_rect();
        let w = 356.0_f32.min(screen.width() * 0.9);
        let rect = Rect::from_min_size(
            Pos2::new(screen.right() - w * self.drawer_anim, screen.top()),
            Vec2::new(w, screen.height()),
        );
        egui::Area::new(egui::Id::new("pc_drawer_panel"))
            .order(egui::Order::Foreground)
            .fixed_pos(rect.min)
            .constrain(false)
            .show(ctx, |ui| {
                ui.set_clip_rect(rect);
                paint_panel(ui.painter(), rect);
                let inner = rect.shrink(22.0);
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(inner), |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Menu").size(22.0).strong().color(Color32::WHITE));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if close_button(ui).clicked() {
                                self.bgm.play_press();
                                self.drawer_open = false;
                            }
                        });
                    });
                    ui.add_space(16.0);
                    ui.horizontal(|ui| {
                        let name = self.display_name();
                        let initial = name.chars().next().unwrap_or('R').to_uppercase().to_string();
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(56.0), egui::Sense::hover());
                        ui.painter().circle_filled(r.center(), 28.0, accent());
                        ui.painter()
                            .text(r.center(), egui::Align2::CENTER_CENTER, initial, FontId::proportional(24.0), ON_ACCENT);
                        ui.add_space(8.0);
                        ui.vertical(|ui| {
                            ui.add_space(8.0);
                            ui.label(RichText::new(name).size(18.0).strong().color(Color32::WHITE));
                            let ra = !self.settings.ra_username.is_empty() && !self.settings.ra_token.is_empty();
                            ui.label(
                                RichText::new(if ra { "RetroAchievements connecté" } else { "Profil local" })
                                    .size(12.0)
                                    .color(if ra { ACCENT_OK } else { TEXT_MUTED }),
                            );
                        });
                    });
                    ui.add_space(18.0);
                    for (idx, label, col) in
                        [(0, "Paramètres", Color32::WHITE), (1, "Thèmes", Color32::WHITE), (2, "Quitter", ACCENT_RED)]
                    {
                        let focused = self.gamepad_connected && self.pad_drawer_idx == idx;
                        let resp = ui.add(
                            egui::Button::new(RichText::new(label).size(15.0).strong().color(col))
                                .fill(if focused { Color32::from_rgb(34, 44, 74) } else { BG_CARD2 })
                                .stroke(Stroke::new(
                                    if focused { 2.2_f32 } else { 1.0_f32 },
                                    if focused { accent2() } else { LINE_SUBTLE },
                                ))
                                .rounding(Rounding::same(16.0))
                                .min_size(Vec2::new(inner.width(), 50.0)),
                        );
                        if resp.hovered() {
                            self.frame_hover_id = Some(resp.id);
                        }
                        if resp.clicked() {
                            self.run_drawer_item(idx);
                        }
                        ui.add_space(8.0);
                    }
                    ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                        ui.label(RichText::new(format!("REVOLATION v{}", APP_VERSION)).size(11.5).color(TEXT_MUTED));
                        if self.gamepad_connected {
                            ui.label(RichText::new("A : valider · B : fermer").size(11.0).color(accent2()));
                        }
                    });
                });
            });
    }

    // ----------------------------------------------------------------- Paramètres

    /// Langues du BIOS installé, relues à l'ouverture des paramètres seulement (plusieurs Mo à parcourir).
    fn settings_languages(&mut self, id: &'static str) -> Vec<&'static crate::region::Language> {
        if self.language_cache.0 != id {
            let langs = crate::region::languages_for(id);
            self.language_cache = (id, langs, crate::region::installed_regions(id));
        }
        self.language_cache.1.clone()
    }

    pub(super) fn open_settings(&mut self, console: Option<ConsoleCategory>, section: SettingsSection) {
        if let Some(cat) = console {
            self.sync_bios_folder_for(cat);
        }
        if section == SettingsSection::Audio {
            self.audio_devices = crate::audio::NativeAudioEngine::list_output_devices();
        }
        self.settings_console = console;
        self.language_cache.0 = "";
        self.settings_section = section;
        self.remapping = None;
        self.drawer_open = false;
        self.drawer_anim = 0.0;
        self.settings_open = true;
    }

    pub(super) fn close_settings(&mut self) {
        self.settings_open = false;
        self.remapping = None;
        self.settings.save();
    }

    /// Paramètres généraux, ou uniquement ceux de la console ouverte.
    pub(super) fn settings_sections(&self) -> Vec<(SettingsSection, &'static str)> {
        match self.settings_console {
            None => vec![
                (SettingsSection::Audio, "Son"),
                (SettingsSection::RetroAchievements, "RetroAchievements"),
                #[cfg(not(target_os = "android"))] // toujours en plein écran
                (SettingsSection::Display, "Affichage"),
            ],
            Some(cat) => {
                let mut v = vec![
                    (SettingsSection::Engine, "Image et moteur"),
                    (SettingsSection::Controls, "Touches"),
                ];
                if !cat.bios_specs().is_empty() || matches!(cat, ConsoleCategory::Switch | ConsoleCategory::Switch2) {
                    v.push((SettingsSection::Bios, "BIOS"));
                }
                v.push((SettingsSection::Folders, "Dossiers de jeux"));
                v
            }
        }
    }

    pub(super) fn render_settings_drawer(&mut self, ctx: &egui::Context) {
        let target = if self.settings_open { 1.0_f32 } else { 0.0 };
        let dt = ctx.input(|i| i.unstable_dt).min(0.05);
        self.settings_anim += (target - self.settings_anim) * (dt * 14.0).min(1.0);
        if (self.settings_anim - target).abs() < 0.005 {
            self.settings_anim = target;
        }
        if self.settings_anim <= 0.005 {
            return;
        }
        ctx.request_repaint();
        if backdrop(ctx, "settings_drawer_bg", (self.settings_anim * 165.0) as u8) && self.settings_open {
            self.close_settings();
        }

        let screen = ctx.screen_rect();
        let w = 800.0_f32.min((screen.width() - 24.0).max(460.0));
        let rect = Rect::from_min_size(
            Pos2::new(screen.right() - w * self.settings_anim, screen.top()),
            Vec2::new(w, screen.height()),
        );
        egui::Area::new(egui::Id::new("settings_drawer_panel"))
            .order(egui::Order::Foreground)
            .fixed_pos(rect.min)
            .constrain(false)
            .show(ctx, |ui| {
                ui.set_clip_rect(rect);
                paint_panel(ui.painter(), rect);
                let inner = rect.shrink(22.0);
                let title = match self.settings_console {
                    Some(c) => format!("Paramètres · {}", c.name()),
                    None => "Paramètres".to_string(),
                };
                let header = Rect::from_min_size(inner.min, Vec2::new(inner.width(), 40.0));
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(header), |ui| {
                    ui.horizontal_centered(|ui| {
                        ui.label(RichText::new(title).size(22.0).strong().color(Color32::WHITE));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if close_button(ui).clicked() {
                                self.bgm.play_press();
                                self.close_settings();
                            }
                        });
                    });
                });
                let top = header.bottom() + 10.0;
                ui.painter().hline(inner.x_range(), top, Stroke::new(1.0_f32, LINE_SUBTLE));

                let nav_w = 186.0_f32;
                let nav = Rect::from_min_max(Pos2::new(inner.left(), top + 14.0), Pos2::new(inner.left() + nav_w, inner.bottom()));
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(nav), |ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    for (sec, lbl) in self.settings_sections() {
                        let on = self.settings_section == sec;
                        let resp = ui.add(
                            egui::Button::new(RichText::new(lbl).size(13.5).strong().color(if on { ON_ACCENT } else { TEXT_MAIN }))
                                .fill(if on { accent() } else { BG_CARD })
                                .stroke(Stroke::new(1.0_f32, if on { accent() } else { LINE_SUBTLE }))
                                .rounding(Rounding::same(12.0))
                                .min_size(Vec2::new(nav_w, 40.0)),
                        );
                        if resp.hovered() {
                            self.frame_hover_id = Some(resp.id);
                        }
                        if resp.clicked() {
                            self.bgm.play_press();
                            if sec == SettingsSection::Bios {
                                if let Some(cat) = self.settings_console {
                                    self.sync_bios_folder_for(cat);
                                }
                            }
                            self.settings_section = sec;
                            self.remapping = None;
                        }
                    }
                });

                let content = Rect::from_min_max(Pos2::new(nav.right() + 20.0, nav.top()), inner.max);
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(content), |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt(("settings_scroll", self.settings_section as u8))
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.set_width(content.width() - 14.0);
                            let cat = self.settings_console.unwrap_or(self.selected_console);
                            match self.settings_section {
                                SettingsSection::Audio => self.render_settings_audio(ui),
                                SettingsSection::RetroAchievements => {
                                    self.render_settings_ra_inline(ui);
                                    if self.view != ScreenView::Play {
                                        ui.add_space(12.0);
                                        if chip(ui, "Voir mes succès", false, ACCENT_GOLD).clicked() {
                                            self.go_to(ScreenView::Achievements);
                                        }
                                    }
                                }
                                SettingsSection::Display => self.render_settings_display(ui),
                                SettingsSection::Engine => self.render_settings_engine(ui, cat),
                                SettingsSection::Controls => self.render_settings_controls(ui, ctx, cat),
                                SettingsSection::Bios => self.render_settings_bios(ui, cat),
                                SettingsSection::Folders => self.render_settings_folders(ui, cat),
                            }
                            ui.add_space(16.0);
                            self.pad_scroll(ui);
                        });
                });
            });
    }

    pub(super) fn set_screen(&mut self, ctx: &egui::Context, mode: ScreenMode) {
        self.settings.screen = mode;
        self.settings.save();
        #[cfg(windows)]
        {
            crate::platform::apply_window_mode(mode);
            let _ = ctx;
        }
        #[cfg(not(windows))]
        {
            let windowed = mode == ScreenMode::Window;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(mode == ScreenMode::Full));
            ctx.send_viewport_cmd(egui::ViewportCommand::Decorations(windowed));
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(mode == ScreenMode::Wide));
            if windowed {
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::new(1280.0, 720.0)));
            }
        }
    }

    fn render_settings_display(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new("Affichage").size(16.0).strong().color(accent2()));
        ui.add_space(8.0);
        let hz = crate::platform::current_monitor_hz();
        if let Some((w, h)) = crate::platform::primary_monitor_size() {
            let ratio = w as f32 / h.max(1) as f32;
            let label = if (ratio - 16.0 / 9.0).abs() < 0.08 {
                "16:9"
            } else if (ratio - 16.0 / 10.0).abs() < 0.08 {
                "16:10"
            } else if (ratio - 4.0 / 3.0).abs() < 0.08 {
                "4:3"
            } else if ratio > 2.1 {
                "Ultra-large"
            } else {
                "Standard"
            };
            ui.label(
                RichText::new(format!("Écran détecté : {} × {} ({}) · {} Hz", w, h, label, hz))
                    .size(12.5)
                    .strong()
                    .color(ACCENT_OK),
            );
            ui.add_space(6.0);
        }
        ui.spacing_mut().item_spacing = Vec2::splat(7.0);
        ui.horizontal_wrapped(|ui| {
            for (mode, label) in [
                (ScreenMode::Wide, "Widescreen (recommandé)"),
                (ScreenMode::Window, "Fenêtre"),
                (ScreenMode::Full, "Plein écran (déconseillé)"),
            ] {
                if chip(ui, label, self.settings.screen == mode, accent2()).clicked() {
                    self.bgm.play_press();
                    self.set_screen(&ui.ctx().clone(), mode);
                }
            }
        });
        let help = match self.settings.screen {
            ScreenMode::Wide => "L'application remplit l'écran et les fenêtres de choix de jeux ou de dossiers s'ouvrent par-dessus.",
            ScreenMode::Window => "Fenêtre de 1280 × 720, que l'on peut déplacer et agrandir.",
            ScreenMode::Full => "L'écran est réservé à l'application. Elle le libère le temps de choisir un jeu ou un dossier.",
        };
        ui.label(RichText::new(help).size(12.0).color(TEXT_MUTED));
        ui.label(RichText::new("F11 passe de Widescreen à Fenêtre à tout moment.").size(12.0).color(TEXT_MUTED));

        heading(ui, "Images par seconde en accélération rapide (Turbo)");
        ui.horizontal_wrapped(|ui| {
            for limit in crate::config::TurboFps::ALL {
                if chip(ui, &limit.label(hz), self.settings.turbo_fps == limit, accent2()).clicked() {
                    self.bgm.play_press();
                    self.settings.turbo_fps = limit;
                    self.settings.save();
                }
            }
        });
        ui.label(
            RichText::new(
                "Débride les images au-delà de 60 FPS pendant le mode Turbo pour s'adapter à ton écran ou au réglage choisi (selon la vitesse Turbo x2/x4/x8 de la console ; Infini lève toute limite).",
            )
            .size(12.0)
            .color(TEXT_MUTED),
        );

        #[cfg(not(target_os = "android"))]
        {
            heading(ui, "Lossless Scaling (Frame Generation x2 / x3)");
            match &self.lossless_install {
                Some(inst) => {
                    ui.label(
                        RichText::new(format!("Détecté : {}", inst.exe_path.display()))
                            .size(12.0)
                            .color(ACCENT_OK),
                    );
                }
                None => {
                    ui.label(
                        RichText::new("Non détecté sur ce PC (Steam, registre Windows, disques et dossier cores/lossless/).")
                            .size(12.0)
                            .color(ACCENT_RED),
                    );
                }
            }
            ui.horizontal_wrapped(|ui| {
                if chip(ui, "Rechercher sur le PC", false, accent2()).clicked() {
                    self.bgm.play_press();
                    self.rescan_lossless(true);
                }
                if chip(ui, "Choisir LosslessScaling.exe", false, accent()).clicked() {
                    self.bgm.play_press();
                    self.pick(
                        "REVOLATION - Choisir LosslessScaling.exe",
                        &["exe"],
                        false,
                        PickFor::LosslessExe,
                    );
                }
                if !self.settings.lossless_path.is_empty()
                    && chip(ui, "Réinitialiser (Auto)", false, ACCENT_GOLD).clicked()
                {
                    self.bgm.play_press();
                    self.settings.lossless_path.clear();
                    self.settings.save();
                    self.rescan_lossless(true);
                }
            });
            ui.label(
                RichText::new(
                    "Active et règle la génération d'images (Désactivé / x2 / x3) par console dans les Paramètres rapides en jeu (Échap ou bouton Guide). Nécessite le mode Widescreen ou Fenêtre.",
                )
                .size(12.0)
                .color(TEXT_MUTED),
            );
        }

        heading(ui, "Mises à jour (GitHub)");
        let mut auto_upd = self.settings.check_updates_on_startup;
        if ui.checkbox(&mut auto_upd, "Vérifier les mises à jour sur GitHub au démarrage").changed() {
            self.bgm.play_press();
            self.settings.check_updates_on_startup = auto_upd;
            self.settings.save();
        }
        ui.add_space(4.0);
        let upd_state = self.app_update_snapshot();
        let busy = matches!(
            upd_state,
            crate::updater::AppUpdateState::Checking | crate::updater::AppUpdateState::Downloading(..)
        );
        ui.horizontal_wrapped(|ui| {
            let c = ui.ctx().clone();
            if ui
                .add_enabled(
                    !busy,
                    egui::Button::new(RichText::new("Vérifier maintenant").size(12.5).strong().color(ON_ACCENT))
                        .fill(accent())
                        .rounding(Rounding::same(10.0))
                        .min_size(Vec2::new(150.0, 32.0)),
                )
                .clicked()
            {
                self.bgm.play_press();
                self.start_app_update_check(&c, true);
            }
            match &upd_state {
                crate::updater::AppUpdateState::Checking => {
                    ui.label(RichText::new("Recherche sur GitHub…").size(12.0).color(TEXT_MUTED));
                }
                crate::updater::AppUpdateState::UpToDate(v) => {
                    ui.label(RichText::new(format!("À jour (Ver {v}).")).size(12.0).color(ACCENT_OK));
                }
                crate::updater::AppUpdateState::Available(info) => {
                    if chip(ui, &format!("Voir {}", info.title), true, ACCENT_OK).clicked() {
                        self.bgm.play_press();
                        self.update_modal_open = true;
                    }
                }
                _ => {
                    ui.label(RichText::new(format!("Version actuelle : Ver {}", APP_VERSION)).size(12.0).color(TEXT_MUTED));
                }
            }
        });
    }

    fn render_settings_engine(&mut self, ui: &mut egui::Ui, cat: ConsoleCategory) {
        ui.spacing_mut().item_spacing = Vec2::splat(7.0);
        let id = cat.id();
        let (col, _) = cat.glow_colors();
        let playing = self.core.is_some() && self.active_play_console == cat;
        let ready = self.resolve_core_dll_for(cat).is_some();
        ui.label(
            RichText::new(if ready {
                format!("Moteur : {}", self.engine_badge(cat))
            } else {
                "Moteur introuvable dans le dossier cores".to_string()
            })
            .size(12.5)
            .color(if ready { TEXT_MUTED } else { ACCENT_RED }),
        );

        let engines = core_options::engines(id);
        if engines.len() > 1 {
            heading(ui, "Moteur (au prochain lancement)");
            let cur = self.settings.engine_for(id);
            ui.horizontal_wrapped(|ui| {
                for e in engines.iter().filter(|e| crate::platform::core_file(e.file).exists()) {
                    if chip(ui, e.label, cur == e.file, col).clicked() {
                        self.bgm.play_press();
                        self.settings.engines.insert(id.into(), e.file.into());
                        self.settings.save();
                    }
                }
            });
        }

        let v = self.settings.video(id);
        heading(ui, "Format de l'image");
        ui.horizontal_wrapped(|ui| {
            for (k, lbl) in ASPECT_RATIOS {
                if chip(ui, lbl, v.aspect_ratio == *k, col).clicked() {
                    self.bgm.play_press();
                    self.settings.edit_video(id, |v| v.aspect_ratio = k.to_string());
                }
            }
        });
        heading(ui, "Filtre");
        ui.horizontal_wrapped(|ui| {
            for (k, lbl) in VIDEO_FILTERS {
                if chip(ui, lbl, v.video_filter == *k, col).clicked() {
                    self.bgm.play_press();
                    self.settings.edit_video(id, |v| v.video_filter = k.to_string());
                    self.frame_dirty = true;
                }
            }
        });
        if cat == ConsoleCategory::GameBoy {
            heading(ui, "Palette");
            ui.horizontal_wrapped(|ui| {
                for pal in DMG_PALETTES {
                    if chip(ui, pal.name, v.palette == pal.id, col).clicked() {
                        self.bgm.play_press();
                        self.settings.edit_video(id, |v| v.palette = pal.id.to_string());
                        self.frame_dirty = true;
                    }
                }
            });
        }
        heading(ui, "Vitesse du mode turbo");
        ui.horizontal_wrapped(|ui| {
            for m in [2u32, 4, 8] {
                if chip(ui, &format!("x{}", m), v.turbo_multiplier == m, col).clicked() {
                    self.bgm.play_press();
                    self.settings.edit_video(id, |v| v.turbo_multiplier = m);
                }
            }
        });
        if LibretroCore::supports_rewind(id) {
            heading(ui, "Retour en arrière");
            ui.horizontal_wrapped(|ui| {
                for (on, lbl) in [(true, "Activé"), (false, "Désactivé")] {
                    if chip(ui, lbl, v.rewind_enabled == on, col).clicked() {
                        self.bgm.play_press();
                        self.settings.edit_video(id, |v| v.rewind_enabled = on);
                    }
                }
            });
        }

        let languages = &self.settings_languages(id);
        if !languages.is_empty() {
            heading(ui, "Langue de la console (au prochain lancement)");
            let cur = self.settings.language_for(id);
            ui.horizontal_wrapped(|ui| {
                for l in languages {
                    if chip(ui, l.label, cur == l.id, col).clicked() {
                        self.bgm.play_press();
                        self.settings.set_language_for(id, l.id);
                    }
                }
            });
            let regions: Vec<&str> = self.language_cache.2.iter().map(|r| r.label()).collect();
            if !regions.is_empty() {
                ui.label(RichText::new(format!("D'après la région du BIOS installé : {}", regions.join(", "))).size(11.5).color(TEXT_MUTED));
            }
        }

        for o in self.settings.options_of(id) {
            let label = if o.restart { format!("{} (au prochain lancement)", o.label) } else { o.label.to_string() };
            heading(ui, &label);
            let cur = self.settings.core_option(id, o);
            ui.horizontal_wrapped(|ui| {
                for (value, lbl) in o.choices {
                    if chip(ui, lbl, cur == *value, col).clicked() {
                        self.bgm.play_press();
                        self.settings.set_core_option(id, o.key, value);
                        if playing && !o.restart {
                            for (k, v) in core_options::engine_options(o.key, value) {
                                set_core_option(k, &v);
                            }
                        }
                        if o.key == core_options::NETWORK_3DS {
                            crate::n3ds::sync_azahar_files(Some(*value == "pretendo"));
                        }
                    }
                }
            });
        }

        ui.add_space(18.0);
        if chip(ui, "Rétablir les valeurs d'origine", false, ACCENT_GOLD).clicked() {
            self.bgm.play_press();
            self.settings.console_video.remove(id);
            self.settings.core_options.remove(id);
            self.settings.console_language.remove(id);
            self.settings.engines.remove(id);
            self.settings.save();
            self.frame_dirty = true;
            if id == "3ds" {
                crate::n3ds::sync_azahar_files(Some(self.is_pretendo_enabled()));
            }
            if playing {
                for (k, v) in self.settings.core_vars(id) {
                    set_core_option(k, &v);
                }
            }
            self.toast(format!("{} : valeurs d'origine rétablies.", cat.name()), accent2());
        }
    }

    fn render_settings_folders(&mut self, ui: &mut egui::Ui, cat: ConsoleCategory) {
        let id = cat.id();
        ui.label(
            RichText::new(format!(
                "{} : {} jeu(x). Les dossiers ajoutés sont lus sur place, rien n'est copié.",
                cat.name(),
                self.roms_for_console(cat).len()
            ))
            .size(12.5)
            .color(TEXT_MUTED),
        );
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if chip(ui, "Ajouter un dossier", true, cat.glow_colors().0).clicked() {
                self.bgm.play_press();
                self.pick_rom_folder_dialog(Some(cat));
            }
            if chip(ui, "Actualiser", false, accent()).clicked() {
                self.bgm.play_press();
                self.refresh_roms();
                self.queue_covers(cat);
            }
        });
        heading(ui, "Dossier de base");
        ui.label(RichText::new(console_roms_dir(id).to_string_lossy()).size(11.5).color(TEXT_MAIN));

        let mut removed = false;
        let list = self.settings.console_folders.get(id).cloned().unwrap_or_default();
        if !list.is_empty() {
            heading(ui, "Dossiers ajoutés");
            for path in list {
                if folder_row(ui, &path) {
                    if let Some(l) = self.settings.console_folders.get_mut(id) {
                        l.retain(|p| *p != path);
                    }
                    removed = true;
                }
            }
        }
        if !self.settings.rom_folders.is_empty() {
            heading(ui, "Dossiers communs à toutes les consoles");
            for path in self.settings.rom_folders.clone() {
                if folder_row(ui, &path) {
                    self.settings.rom_folders.retain(|p| *p != path);
                    removed = true;
                }
            }
        }
        if removed {
            self.bgm.play_press();
            self.settings.save();
            self.refresh_roms();
        }
    }

    // ------------------------------------------------------------------- Crédits

    pub(super) fn render_about(&mut self, ctx: &egui::Context) {
        if !self.about_open {
            return;
        }
        if backdrop(ctx, "about_bg", 170) {
            self.about_open = false;
        }
        egui::Area::new(egui::Id::new("about_panel"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                egui::Frame::none()
                    .fill(Color32::from_rgb(15, 19, 32))
                    .stroke(Stroke::new(1.0_f32, LINE_SUBTLE))
                    .rounding(Rounding::same(22.0))
                    .inner_margin(24.0)
                    .show(ui, |ui| self.about_content(ui));
            });
    }

    fn about_content(&mut self, ui: &mut egui::Ui) {
        ui.set_width(520.0);
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(54.0), egui::Sense::hover());
            if let Some(logo) = self.tex_logo.as_ref() {
                draw_texture_fit(ui.painter(), logo, r, Color32::WHITE);
            }
            ui.add_space(6.0);
            ui.vertical(|ui| {
                ui.add_space(4.0);
                ui.label(RichText::new(format!("REVOLATION — VER {}", APP_VERSION)).size(20.0).strong().color(Color32::WHITE));
                ui.label(RichText::new(format!("Développé par {}", APP_AUTHOR)).size(13.0).strong().color(accent2()));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                if close_button(ui).clicked() {
                    self.bgm.play_press();
                    self.about_open = false;
                }
            });
        });
        ui.add_space(10.0);
        let max_h = (ui.ctx().screen_rect().height() * 0.72).max(260.0);
        egui::ScrollArea::vertical().max_height(max_h).show(ui, |ui| {
            ui.label(
                RichText::new(format!(
                    "REVOLATION est dirigé et développé par notre équipe {}.",
                    APP_AUTHOR
                ))
                .size(12.5)
                .color(TEXT_MAIN),
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new("Sans l'investissement, la créativité et le travail de notre équipe, ce logiciel n'aurait jamais vu le jour.")
                    .size(12.0)
                    .color(TEXT_MUTED),
            );

            ui.add_space(12.0);
            ui.label(RichText::new("Équipe de développement").size(14.5).strong().color(accent2()));
            ui.add_space(6.0);
            let team = [
                ("Sirch", "Directeur, développement et design"),
                ("Tanox", "Développeur"),
                ("Xenon", "Conception du trailer"),
                ("Corbehm", "Design graphique"),
            ];
            egui::Grid::new("about_team_grid").num_columns(2).spacing([10.0, 8.0]).show(ui, |ui| {
                for (i, (member, role)) in team.iter().enumerate() {
                    egui::Frame::none()
                        .fill(BG_CARD)
                        .stroke(Stroke::new(1.0_f32, LINE_SUBTLE))
                        .rounding(Rounding::same(10.0))
                        .inner_margin(Vec2::new(12.0, 8.0))
                        .show(ui, |ui| {
                            ui.set_min_width(236.0);
                            ui.label(RichText::new(*member).size(13.0).strong().color(Color32::WHITE));
                            ui.label(RichText::new(*role).size(11.5).color(TEXT_MUTED));
                        });
                    if i % 2 == 1 {
                        ui.end_row();
                    }
                }
            });

            ui.add_space(12.0);
            ui.separator();
            ui.add_space(8.0);
            ui.label(RichText::new("Remerciements").size(14.5).strong().color(accent2()));
            ui.add_space(4.0);
            ui.label(
                RichText::new("Merci à toutes les personnes ayant contribué, de près ou de loin, à la réalisation de REVOLATION.")
                    .size(12.0)
                    .color(TEXT_MAIN),
            );
            ui.add_space(10.0);
            ui.label(
                RichText::new(format!("© 2026 {} — Tous droits réservés.", APP_AUTHOR))
                    .size(12.0)
                    .strong()
                    .color(Color32::WHITE),
            );

            ui.add_space(12.0);
            ui.label(RichText::new("Moteurs & licences").size(12.5).strong().color(TEXT_MUTED));
            ui.add_space(4.0);
            let list = CORE_CREDITS.iter().map(|(n, l)| format!("{} ({})", n, l)).collect::<Vec<_>>().join(" · ");
            ui.label(RichText::new(list).size(10.5).color(TEXT_MUTED));
            ui.add_space(6.0);
            ui.label(
                RichText::new("REVOLATION n'est affilié ni à Nintendo, ni à SEGA, ni à Sony, ni à Microsoft. Aucun jeu ni BIOS n'est fourni.")
                    .size(10.5)
                    .color(TEXT_MUTED),
            );
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                let c = ui.ctx().clone();
                let st = self.app_update_snapshot();
                let checking = matches!(st, crate::updater::AppUpdateState::Checking);
                if ui
                    .add_enabled(
                        !checking,
                        egui::Button::new(RichText::new("Vérifier les mises à jour").size(12.0).strong().color(ON_ACCENT))
                            .fill(accent())
                            .rounding(Rounding::same(10.0))
                            .min_size(Vec2::new(165.0, 30.0)),
                    )
                    .clicked()
                {
                    self.bgm.play_press();
                    self.start_app_update_check(&c, true);
                }
                if chip(ui, "GitHub", false, accent2()).clicked() {
                    self.bgm.play_press();
                    crate::platform::open_url("https://github.com/SirchKohai/REVOLATION");
                }
                match &st {
                    crate::updater::AppUpdateState::Available(info) => {
                        if chip(ui, &format!("⬇ {}", info.title), true, ACCENT_OK).clicked() {
                            self.bgm.play_press();
                            self.about_open = false;
                            self.update_modal_open = true;
                        }
                    }
                    crate::updater::AppUpdateState::UpToDate(v) => {
                        ui.label(RichText::new(format!("À jour (Ver {v})")).size(11.5).color(ACCENT_OK));
                    }
                    crate::updater::AppUpdateState::Checking => {
                        ui.label(RichText::new("Vérification…").size(11.5).color(TEXT_MUTED));
                    }
                    _ => {}
                }
            });
        });
    }

    pub(super) fn render_update_modal(&mut self, ctx: &egui::Context) {
        if !self.update_modal_open {
            return;
        }
        let st = self.app_update_snapshot();
        if !matches!(
            st,
            crate::updater::AppUpdateState::Available(..) | crate::updater::AppUpdateState::Downloading(..)
        ) {
            self.update_modal_open = false;
            return;
        }
        if backdrop(ctx, "update_modal_bg", 170) && !matches!(st, crate::updater::AppUpdateState::Downloading(..)) {
            self.update_modal_open = false;
        }
        egui::Area::new(egui::Id::new("update_modal_panel"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                egui::Frame::none()
                    .fill(Color32::from_rgb(15, 19, 32))
                    .stroke(Stroke::new(1.2_f32, ACCENT_OK))
                    .rounding(Rounding::same(22.0))
                    .inner_margin(24.0)
                    .show(ui, |ui| {
                        ui.set_width(500.0);
                        match &st {
                            crate::updater::AppUpdateState::Available(info) => {
                                ui.horizontal(|ui| {
                                    ui.vertical(|ui| {
                                        ui.label(RichText::new("Mise à jour disponible").size(19.0).strong().color(Color32::WHITE));
                                        let kind = if info.prerelease { "Bêta" } else { "Officielle" };
                                        ui.label(
                                            RichText::new(format!("Ver {}  →  {} ({kind})", APP_VERSION, info.title))
                                                .size(13.0)
                                                .strong()
                                                .color(ACCENT_OK),
                                        );
                                    });
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                                        if close_button(ui).clicked() {
                                            self.bgm.play_press();
                                            self.update_modal_open = false;
                                        }
                                    });
                                });
                                ui.add_space(10.0);
                                if !info.body.trim().is_empty() {
                                    egui::Frame::none()
                                        .fill(BG_CARD)
                                        .stroke(Stroke::new(1.0_f32, LINE_SUBTLE))
                                        .rounding(Rounding::same(12.0))
                                        .inner_margin(12.0)
                                        .show(ui, |ui| {
                                            egui::ScrollArea::vertical().max_height(210.0).show(ui, |ui| {
                                                ui.label(RichText::new(info.body.trim()).size(12.0).color(TEXT_MAIN));
                                            });
                                        });
                                    ui.add_space(12.0);
                                }
                                ui.horizontal_wrapped(|ui| {
                                    if info.can_auto_install() {
                                        let c = ui.ctx().clone();
                                        let sz_txt = if info.asset_size > 0 {
                                            format!("Télécharger et installer ({} Mo)", (info.asset_size >> 20).max(1))
                                        } else {
                                            "Télécharger et installer".into()
                                        };
                                        if ui
                                            .add(
                                                egui::Button::new(RichText::new(sz_txt).size(13.0).strong().color(ON_ACCENT))
                                                    .fill(ACCENT_OK)
                                                    .rounding(Rounding::same(10.0))
                                                    .min_size(Vec2::new(220.0, 34.0)),
                                            )
                                            .clicked()
                                        {
                                            self.bgm.play_press();
                                            self.app_update = Some(crate::updater::install_update(
                                                info.clone(),
                                                move || c.request_repaint(),
                                            ));
                                        }
                                    } else if ui
                                        .add(
                                            egui::Button::new(RichText::new("Télécharger la mise à jour").size(13.0).strong().color(ON_ACCENT))
                                                .fill(ACCENT_OK)
                                                .rounding(Rounding::same(10.0))
                                                .min_size(Vec2::new(205.0, 34.0)),
                                        )
                                        .clicked()
                                    {
                                        self.bgm.play_press();
                                        crate::platform::open_url(&info.download_url);
                                    }
                                    if chip(ui, "Voir sur GitHub", false, accent2()).clicked() {
                                        self.bgm.play_press();
                                        crate::platform::open_url(&info.html_url);
                                    }
                                    if chip(ui, "Plus tard", false, TEXT_MUTED).clicked() {
                                        self.bgm.play_press();
                                        self.update_modal_open = false;
                                    }
                                    if chip(ui, "Ignorer cette version", false, ACCENT_GOLD).clicked() {
                                        self.bgm.play_press();
                                        self.settings.ignored_update_tag = info.tag.clone();
                                        self.settings.save();
                                        self.update_modal_open = false;
                                    }
                                });
                            }
                            crate::updater::AppUpdateState::Downloading(frac, msg) => {
                                ui.label(RichText::new("Installation de la mise à jour…").size(18.0).strong().color(Color32::WHITE));
                                ui.add_space(10.0);
                                ui.add(egui::ProgressBar::new(*frac).desired_width(450.0).fill(ACCENT_OK).text(msg));
                                ui.add_space(6.0);
                                ui.label(RichText::new("Tes jeux, sauvegardes, BIOS et réglages seront conservés.").size(11.5).color(TEXT_MUTED));
                            }
                            _ => {}
                        }
                    });
            });
    }
}

fn folder_row(ui: &mut egui::Ui, path: &str) -> bool {
    ui.horizontal(|ui| {
        let gone = chip(ui, "Retirer", false, ACCENT_RED).clicked();
        ui.add(egui::Label::new(RichText::new(path).size(11.5).color(TEXT_MAIN)).truncate());
        gone
    })
    .inner
}

fn paint_panel(p: &egui::Painter, rect: Rect) {
    p.rect(
        rect,
        Rounding { nw: 24.0, ne: 0.0, sw: 24.0, se: 0.0 },
        Color32::from_rgba_unmultiplied(15, 19, 32, 253),
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 26)),
    );
}
