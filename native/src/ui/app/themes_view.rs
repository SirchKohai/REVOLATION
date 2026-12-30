//! Thèmes : application, import, personnalisation, et accueil « chaînes ».

use super::*;
use crate::themes::{self, Theme, AUDIO_EXT, IMAGE_EXT, VIDEO_EXT};

const CLASSIC_PREVIEW: &[u8] = include_bytes!("../../../assets/theme_classic.jpg");
const COLS: usize = 4;
const PER_PAGE: usize = COLS * 3;

const INK: Color32 = Color32::from_rgb(72, 82, 100);
const TILE_EDGE: Color32 = Color32::from_rgb(196, 204, 214);

fn file_label(path: &str, default: &str) -> String {
    Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| default.to_string())
}

impl RevolationNativeApp {
    fn active_theme(&self) -> Option<Theme> {
        self.themes.iter().find(|t| t.id == self.settings.theme).cloned()
    }

    /// Met en place couleurs, fond, musique et sons du thème choisi.
    pub(super) fn apply_theme(&mut self, ctx: &egui::Context) {
        self.themes = themes::installed();
        let theme = self.active_theme();
        let custom = self.settings.theme == "custom";
        if theme.is_none() && !custom {
            self.settings.theme = "classic".into();
        }
        let opt = |s: &str| (custom && !s.is_empty()).then(|| PathBuf::from(s)).filter(|p| p.is_file());
        let (background, music, hover, press) = match &theme {
            Some(t) => (
                t.file(&t.manifest.background),
                t.music(),
                t.file(&t.manifest.sfx_hover),
                t.file(&t.manifest.sfx_press),
            ),
            None => (
                opt(&self.settings.wallpaper_path),
                opt(&self.settings.custom_music).into_iter().collect(),
                opt(&self.settings.custom_sfx_hover),
                opt(&self.settings.custom_sfx_press),
            ),
        };
        let color = |f: fn(&themes::Manifest) -> &str| theme.as_ref().and_then(|t| themes::parse_color(f(&t.manifest)));
        set_accents(ctx, color(|m| &m.accent), color(|m| &m.accent2));
        self.layout_channels = theme.as_ref().is_some_and(|t| t.manifest.layout == "channels");
        if self.layout_channels {
            self.brand_filter = BrandFilter::All;
        }
        self.background = background.map(|p| Background::open(&p));
        self.bgm.set_source(music);
        self.bgm.set_sfx_files(hover, press);
    }

    pub(super) fn use_theme(&mut self, ctx: &egui::Context, id: &str) {
        self.settings.theme = id.to_string();
        self.settings.save();
        self.apply_theme(ctx);
    }

    fn pick_theme_dialog(&mut self) {
        self.pick("Importer un thème", &["revotheme", "zip"], false, PickFor::Theme);
    }

    pub(super) fn import_theme(&mut self, ctx: &egui::Context, path: &Path) {
        self.background = None; // une vidéo en lecture bloquerait le remplacement du thème
        match themes::import(path) {
            Ok(id) => {
                self.theme_previews.remove(&id);
                self.use_theme(ctx, &id);
                let name = self.active_theme().map(|t| t.manifest.name).unwrap_or(id);
                self.toast(format!("Thème « {} » installé.", name), ACCENT_OK);
            }
            Err(e) => {
                self.apply_theme(ctx);
                self.toast(e, ACCENT_RED);
            }
        }
    }

    fn theme_preview(&mut self, ctx: &egui::Context, theme: Option<&Theme>) -> Option<TextureHandle> {
        let id = theme.map_or("classic", |t| t.id.as_str()).to_string();
        self.theme_previews
            .entry(id.clone())
            .or_insert_with(|| {
                let bytes = match theme {
                    Some(t) => fs::read(t.file(&t.manifest.preview)?).ok()?,
                    None => CLASSIC_PREVIEW.to_vec(),
                };
                let img = image::load_from_memory(&bytes).ok()?.thumbnail(720, 720).to_rgba8();
                let size = [img.width() as usize, img.height() as usize];
                let img = ColorImage::from_rgba_unmultiplied(size, img.as_raw());
                Some(ctx.load_texture(format!("theme_{id}"), img, smooth_texture_options()))
            })
            .clone()
    }

    pub(super) fn render_themes(&mut self, ui: &mut egui::Ui) {
        self.render_pc_topbar(ui);
        ui.add_space(14.0);
        let ctx = ui.ctx().clone();
        let area = ui.available_rect_before_wrap();
        ui.painter().rect(
            area,
            Rounding::same(24.0),
            Color32::from_rgba_unmultiplied(15, 19, 32, 236),
            Stroke::new(1.0_f32, LINE_SUBTLE),
        );
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(area.shrink(24.0)), |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Thèmes").size(24.0).strong().color(Color32::WHITE));
                ui.add_space(18.0);
                for (custom, lbl) in [(false, "Importer un thème"), (true, "Personnalisé")] {
                    if chip(ui, lbl, self.themes_custom_tab == custom, accent()).clicked() {
                        self.bgm.play_press();
                        self.themes_custom_tab = custom;
                    }
                }
            });
            ui.add_space(16.0);
            if self.themes_custom_tab {
                self.render_theme_custom(ui, &ctx);
            } else {
                self.render_theme_list(ui, &ctx);
            }
        });
    }

    fn render_theme_list(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.vertical_centered(|ui| {
            let btn = egui::Button::new(RichText::new("Importer").size(17.0).strong().color(ON_ACCENT))
                .fill(accent())
                .rounding(Rounding::same(16.0))
                .min_size(Vec2::new(260.0, 52.0));
            if ui.add(btn).clicked() {
                self.bgm.play_press();
                self.pick_theme_dialog();
            }
        });
        ui.add_space(18.0);

        let list: Vec<Option<Theme>> = std::iter::once(None).chain(self.themes.iter().cloned().map(Some)).collect();
        egui::ScrollArea::vertical().id_salt("themes_scroll").auto_shrink([false, false]).show(ui, |ui| {
            let gap = 18.0;
            let cols = 3usize;
            let w = ((ui.available_width() - 14.0 - gap * (cols as f32 - 1.0)) / cols as f32).max(200.0);
            ui.spacing_mut().item_spacing = Vec2::splat(gap);
            for row in list.chunks(cols) {
                ui.horizontal(|ui| {
                    for theme in row {
                        self.theme_card(ui, ctx, theme.as_ref(), w);
                    }
                });
            }
            self.pad_scroll(ui);
        });
    }

    fn theme_card(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, theme: Option<&Theme>, w: f32) {
        let id = theme.map_or("classic".to_string(), |t| t.id.clone());
        let active = self.settings.theme == id;
        let tex = self.theme_preview(ctx, theme);
        egui::Frame::none()
            .fill(BG_CARD)
            .stroke(Stroke::new(if active { 2.0_f32 } else { 1.0_f32 }, if active { accent() } else { LINE_SUBTLE }))
            .rounding(Rounding::same(18.0))
            .inner_margin(12.0)
            .show(ui, |ui| {
                ui.set_width(w - 24.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 5.0);
                    let (r, _) = ui.allocate_exact_size(Vec2::new(w - 24.0, (w - 24.0) * 0.5625), egui::Sense::hover());
                    ui.painter().rect_filled(r, Rounding::same(10.0), BG_DEEP);
                    if let Some(tex) = tex {
                        draw_texture_fit(ui.painter(), &tex, r, Color32::WHITE);
                    }
                    let (name, by, about) = match theme {
                        Some(t) => (t.manifest.name.as_str(), t.manifest.author.as_str(), t.manifest.description.as_str()),
                        None => ("Classique", "REVOLATION", "Le carrousel de consoles d'origine."),
                    };
                    ui.label(RichText::new(name).size(16.0).strong().color(Color32::WHITE));
                    ui.add(egui::Label::new(RichText::new(about).size(11.5).color(TEXT_MUTED)).truncate());
                    ui.horizontal(|ui| {
                        let lbl = if active { "Actif" } else { "Utiliser" };
                        if chip(ui, lbl, active, accent()).clicked() && !active {
                            self.bgm.play_press();
                            self.use_theme(ctx, &id);
                        }
                        if let Some(t) = theme {
                            let armed = self.theme_delete.as_deref() == Some(id.as_str());
                            if chip(ui, if armed { "Confirmer" } else { "Supprimer" }, armed, ACCENT_RED).clicked() {
                                self.bgm.play_press();
                                if armed {
                                    self.theme_delete = None;
                                    self.background = None; // libère le fichier avant de l'effacer
                                    if !themes::remove(t) {
                                        self.toast("Ce thème n'a pas pu être supprimé.", ACCENT_RED);
                                    }
                                    self.apply_theme(ctx);
                                    self.settings.save();
                                } else {
                                    self.theme_delete = Some(id.clone());
                                }
                            }
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.add(egui::Label::new(RichText::new(by).size(11.0).color(TEXT_MUTED)).truncate());
                        });
                    });
                });
            });
    }

    fn render_theme_custom(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.label(
            RichText::new("L'accueil classique, avec ton fond d'écran, ta musique et tes sons.")
                .size(13.0)
                .color(TEXT_MUTED),
        );
        ui.add_space(12.0);
        let mut changed = false;
        let media: Vec<&str> = IMAGE_EXT.iter().chain(VIDEO_EXT).copied().collect();
        let s = &self.settings;
        let rows = [
            (0, "Fond d'écran", file_label(&s.wallpaper_path, "Fond animé d'origine"), "Image, GIF ou vidéo (MP4, MKV, AVI)", &media[..]),
            (1, "Musique de fond", file_label(&s.custom_music, "Dossier Musique"), "MP3, OGG, WAV ou FLAC", AUDIO_EXT),
            (2, "Son de déplacement", file_label(&s.custom_sfx_hover, "Son d'origine"), "MP3, OGG, WAV ou FLAC, 5 s maximum", AUDIO_EXT),
            (3, "Son de validation", file_label(&s.custom_sfx_press, "Son d'origine"), "MP3, OGG, WAV ou FLAC, 5 s maximum", AUDIO_EXT),
        ];
        for (idx, title, value, hint, ext) in rows {
            egui::Frame::none()
                .fill(BG_CARD)
                .stroke(Stroke::new(1.0_f32, LINE_SUBTLE))
                .rounding(Rounding::same(16.0))
                .inner_margin(14.0)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.set_width((ui.available_width() - 230.0).max(200.0));
                            ui.label(RichText::new(title).size(15.0).strong().color(Color32::WHITE));
                            ui.add(egui::Label::new(RichText::new(value).size(12.5).color(accent2())).truncate());
                            ui.label(RichText::new(hint).size(11.0).color(TEXT_MUTED));
                        });
                        let mut pick = None;
                        if chip(ui, "Choisir", true, accent()).clicked() {
                            self.bgm.play_press();
                            self.pick(title, ext, false, PickFor::Custom(idx));
                        }
                        if chip(ui, "Par défaut", false, accent()).clicked() {
                            self.bgm.play_press();
                            pick = Some(String::new());
                        }
                        if let Some(path) = pick {
                            *self.custom_slot(idx) = path;
                            changed = true;
                        }
                    });
                });
            ui.add_space(10.0);
        }
        if changed {
            self.use_theme(ctx, "custom");
        } else if self.settings.theme != "custom" {
            ui.add_space(4.0);
            if chip(ui, "Utiliser mon thème personnalisé", true, ACCENT_OK).clicked() {
                self.bgm.play_press();
                self.use_theme(ctx, "custom");
            }
        }
    }

    // --------------------------------------------------------- Accueil « chaînes »

    pub(super) fn channel_step(&mut self, dx: isize, dy: isize) {
        let n = ALL_CONSOLES.len() as isize;
        let cur = ALL_CONSOLES.iter().position(|&c| c == self.selected_console).unwrap_or(0) as isize;
        let (page, slot) = (cur / PER_PAGE as isize, cur % PER_PAGE as isize);
        let (col, row) = (slot % COLS as isize, slot / COLS as isize);
        let next = if dy != 0 {
            let r = row + dy;
            if !(0..(PER_PAGE / COLS) as isize).contains(&r) {
                return;
            }
            cur + dy * COLS as isize
        } else if (0..COLS as isize).contains(&(col + dx)) {
            cur + dx
        } else {
            // Bord de l'écran : page voisine, même ligne.
            let p = page + dx;
            if p < 0 || p * PER_PAGE as isize >= n {
                return;
            }
            let c = if dx > 0 { 0 } else { COLS as isize - 1 };
            p * PER_PAGE as isize + row * COLS as isize + c
        };
        let last_on_other_page = next / PER_PAGE as isize != page;
        let next = if last_on_other_page { next.min(n - 1) } else { next };
        if (0..n).contains(&next) {
            self.select_console(ALL_CONSOLES[next as usize]);
        }
    }

    pub(super) fn render_channels_home(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let screen = ctx.screen_rect();
        let dt = ctx.input(|i| i.unstable_dt).clamp(0.001, 0.05);
        let free = !self.drawer_open && !self.settings_open && !self.about_open && self.console_open_anim.is_none();

        if free {
            let (dx, dy, enter, wheel) = ctx.input(|i| {
                let k = |a, b| i.key_pressed(b) as isize - i.key_pressed(a) as isize;
                (
                    k(Key::ArrowLeft, Key::ArrowRight),
                    k(Key::ArrowUp, Key::ArrowDown),
                    i.key_pressed(Key::Enter),
                    i.raw_scroll_delta.y,
                )
            });
            if dx != 0 {
                self.channel_step(dx, 0);
            } else if dy != 0 {
                self.channel_step(0, dy);
            } else if enter {
                self.trigger_open_console(self.selected_console);
            } else if wheel != 0.0 {
                self.channel_turn(if wheel < 0.0 { 1 } else { -1 });
            }
        }

        let sel = ALL_CONSOLES.iter().position(|&c| c == self.selected_console).unwrap_or(0);
        let page = sel / PER_PAGE;
        let pages = ALL_CONSOLES.len().div_ceil(PER_PAGE);
        self.channel_anim += (page as f32 - self.channel_anim) * (dt * 11.0).min(1.0);
        if (page as f32 - self.channel_anim).abs() < 0.001 {
            self.channel_anim = page as f32;
        }

        let bar_h = (screen.height() * 0.2).clamp(120.0, 210.0);
        let grid = Rect::from_min_max(
            Pos2::new(screen.left() + screen.width() * 0.07, screen.top() + screen.height() * 0.05),
            Pos2::new(screen.right() - screen.width() * 0.07, screen.bottom() - bar_h - screen.height() * 0.03),
        );
        let gap = (grid.width() * 0.016).clamp(12.0, 26.0);
        let cell = Vec2::new(
            (grid.width() - gap * (COLS as f32 - 1.0)) / COLS as f32,
            (grid.height() - gap * 2.0) / 3.0,
        );

        let mut clicked = None;
        let mut open_rect = None;
        for p in 0..pages {
            let shift = (p as f32 - self.channel_anim) * screen.width();
            if shift.abs() >= screen.width() {
                continue;
            }
            for slot in 0..PER_PAGE {
                let pos = Vec2::new((slot % COLS) as f32 * (cell.x + gap), (slot / COLS) as f32 * (cell.y + gap));
                let rect = Rect::from_min_size(grid.min + pos + Vec2::new(shift, 0.0), cell);
                let Some(&cat) = ALL_CONSOLES.get(p * PER_PAGE + slot) else {
                    paint_channel(ui.painter(), rect, 0.0);
                    continue;
                };
                let id = ui.make_persistent_id(("channel", cat.id()));
                let resp = ui.interact(rect, id, egui::Sense::click());
                if resp.hovered() && free {
                    self.frame_hover_id = Some(id);
                }
                let hot = (resp.hovered() || (self.gamepad_connected && cat == self.selected_console)) && free;
                let a = ctx.animate_bool_with_time(id, hot, 0.14);
                let r = rect.expand2(rect.size() * 0.018 * a);
                paint_channel(ui.painter(), r, a);
                self.paint_channel_art(ui.painter(), r, cat);
                if resp.clicked() && free {
                    clicked = Some(cat);
                }
                if self.console_open_anim.is_some_and(|(c, _)| c == cat) {
                    open_rect = Some(r);
                }
            }
        }

        for (dir, show, x) in [
            (-1isize, page > 0, screen.left() + screen.width() * 0.035),
            (1, page + 1 < pages, screen.right() - screen.width() * 0.035),
        ] {
            if !show {
                continue;
            }
            let c = Pos2::new(x, grid.center().y);
            let resp = ui.interact(Rect::from_center_size(c, Vec2::new(46.0, 90.0)), ui.id().with(("page", dir)), egui::Sense::click());
            if resp.hovered() {
                self.frame_hover_id = Some(resp.id);
            }
            let d = dir as f32 * (12.0 + if resp.hovered() { 3.0 } else { 0.0 });
            ui.painter().add(egui::Shape::convex_polygon(
                vec![c + Vec2::new(d, 0.0), c + Vec2::new(-d * 0.6, -18.0), c + Vec2::new(-d * 0.6, 18.0)],
                accent(),
                Stroke::NONE,
            ));
            if resp.clicked() && free {
                self.channel_turn(dir);
            }
        }

        self.render_channel_bar(ui, Rect::from_min_max(Pos2::new(screen.left(), screen.bottom() - bar_h), screen.max));

        if let Some(cat) = clicked {
            self.selected_console = cat;
            self.trigger_open_console(cat);
        }
        // Ouverture : la chaîne grandit jusqu'à remplir l'écran.
        if let Some((cat, p)) = self.console_open_anim {
            let p = p + dt * 2.6;
            self.console_open_anim = Some((cat, p));
            let e = 1.0 - (1.0 - p.min(1.0)).powi(3);
            if let Some(from) = open_rect {
                let r = Rect::from_min_max(from.min.lerp(screen.min, e), from.max.lerp(screen.max, e));
                let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Middle, ui.id().with("open")));
                paint_channel(&painter, r, 1.0);
                self.paint_channel_art(&painter, r, cat);
                painter.rect_filled(screen, Rounding::ZERO, BG_DEEP.gamma_multiply(e * e * e));
            }
            if p >= 1.0 {
                self.go_to(ScreenView::Library);
            }
        }
    }

    pub(super) fn channel_turn(&mut self, dir: isize) {
        let sel = ALL_CONSOLES.iter().position(|&c| c == self.selected_console).unwrap_or(0);
        let next = (sel / PER_PAGE) as isize + dir;
        if next >= 0 && (next as usize) * PER_PAGE < ALL_CONSOLES.len() {
            self.select_console(ALL_CONSOLES[next as usize * PER_PAGE]);
        }
    }

    fn paint_channel_art(&self, p: &egui::Painter, rect: Rect, cat: ConsoleCategory) {
        let (c1, c2) = cat.glow_colors();
        let name_h = (rect.height() * 0.2).clamp(20.0, 54.0);
        let art = Rect::from_min_max(
            rect.min + rect.size() * 0.1,
            Pos2::new(rect.right() - rect.width() * 0.1, rect.bottom() - name_h - rect.height() * 0.05),
        );
        match self.console_texture(cat) {
            Some(tex) => draw_texture_fit(p, tex, art, Color32::WHITE),
            None => {
                let side = art.height().min(art.width());
                draw_console_vector(p, Rect::from_center_size(art.center(), Vec2::splat(side)), cat.id(), c1, c2, true);
            }
        }
        p.text(
            Pos2::new(rect.center().x, rect.bottom() - name_h * 0.62),
            egui::Align2::CENTER_CENTER,
            cat.name(),
            FontId::proportional((name_h * 0.46).clamp(11.0, 24.0)),
            INK,
        );
    }

    fn render_channel_bar(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let p = ui.painter().clone();
        // Vague : la barre remonte sur les côtés, autour des deux boutons ronds.
        let n = 72;
        let top = |t: f32| {
            let edge = (2.0 * t - 1.0).abs();
            let s = ((edge - 0.5) / 0.28).clamp(0.0, 1.0);
            rect.top() + rect.height() * (0.34 * (1.0 - s * s * (3.0 - 2.0 * s)))
        };
        let mut mesh = egui::Mesh::default();
        let mut crest = Vec::with_capacity(n + 1);
        for i in 0..=n {
            let t = i as f32 / n as f32;
            let at = Pos2::new(rect.left() + rect.width() * t, top(t));
            crest.push(at);
            mesh.colored_vertex(at, Color32::from_rgb(232, 237, 243));
            mesh.colored_vertex(Pos2::new(at.x, rect.bottom()), Color32::from_rgb(203, 211, 221));
            if i > 0 {
                let v = 2 * i as u32;
                mesh.add_triangle(v - 2, v - 1, v);
                mesh.add_triangle(v - 1, v, v + 1);
            }
        }
        p.add(egui::Shape::mesh(mesh));
        p.add(egui::Shape::line(crest, Stroke::new(3.0_f32, accent())));

        let (h, m, date) = local_clock();
        let c = Pos2::new(rect.center().x, rect.top() + rect.height() * 0.58);
        p.text(c, egui::Align2::CENTER_CENTER, format!("{:02}:{:02}", h, m), FontId::proportional(rect.height() * 0.24), INK);
        p.text(
            Pos2::new(c.x, rect.top() + rect.height() * 0.82),
            egui::Align2::CENTER_CENTER,
            date,
            FontId::proportional(rect.height() * 0.1),
            INK,
        );

        let r = rect.height() * 0.3;
        for (left, label) in [(true, "Menu"), (false, "Crédits")] {
            let x = if left { rect.left() + rect.width() * 0.11 } else { rect.right() - rect.width() * 0.11 };
            let c = Pos2::new(x, rect.center().y);
            let resp = ui.interact(Rect::from_center_size(c, Vec2::splat(r * 2.0)), ui.id().with(label), egui::Sense::click());
            if resp.hovered() {
                self.frame_hover_id = Some(resp.id);
            }
            let hot = resp.hovered();
            p.circle(
                c,
                r * if hot { 1.05 } else { 1.0 },
                Color32::from_rgb(247, 249, 252),
                Stroke::new(if hot { 4.0_f32 } else { 2.5_f32 }, if hot { accent() } else { accent2() }),
            );
            if left {
                p.text(c, egui::Align2::CENTER_CENTER, label, FontId::proportional(r * 0.38), INK);
            } else if let Some(logo) = self.tex_logo.as_ref() {
                draw_texture_fit(&p, logo, Rect::from_center_size(c, Vec2::splat(r * 1.15)), Color32::WHITE);
            }
            if resp.clicked() {
                if left {
                    self.toggle_drawer();
                } else {
                    self.bgm.play_press();
                    self.about_open = true;
                }
            }
        }
    }
}

fn paint_channel(p: &egui::Painter, rect: Rect, hot: f32) {
    let round = Rounding::same(rect.height() * 0.13);
    p.rect_filled(rect.translate(Vec2::new(0.0, 3.0)), round, Color32::from_black_alpha(22));
    if hot > 0.0 {
        for i in 1..=4 {
            p.rect_filled(rect.expand(i as f32 * 2.5 * hot), round, accent().gamma_multiply(0.14 * hot));
        }
    }
    p.rect(
        rect,
        round,
        Color32::from_rgb(249, 251, 253),
        Stroke::new(2.0 + 2.0 * hot, lerp_color(TILE_EDGE, accent(), hot)),
    );
}

/// Heure et date locales, en toutes lettres.
fn local_clock() -> (u16, u16, String) {
    const DAYS: [&str; 7] = ["dim.", "lun.", "mar.", "mer.", "jeu.", "ven.", "sam."];
    let (weekday, day, month, hour, minute) = crate::platform::local_time();
    (hour, minute, format!("{} {:02}/{:02}", DAYS[weekday as usize % 7], day, month))
}
