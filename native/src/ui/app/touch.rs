//! Manette tactile affichée par-dessus le jeu, champs de texte et entrées Android.

use super::*;

/// Commande tactile : action envoyée à la console, et sa zone à l'écran.
struct Control {
    action: &'static str,
    label: String,
    center: Pos2,
    size: Vec2,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum TextField {
    Search,
    RaUser,
    RaPassword,
    RaKey,
}

/// Boutons de chaque manette Wii, tels que Dolphin les répartit.
fn wii_labels(device: &str) -> &'static [(&'static str, &'static str)] {
    match device {
        "upright" | "motionplus" | "real" => {
            &[("a", "A"), ("b", "B"), ("x", "1"), ("y", "2"), ("select", "−"), ("start", "+"), ("r2", "Secouer")]
        }
        "sideways" => &[("a", "2"), ("b", "1"), ("x", "A"), ("y", "B"), ("select", "−"), ("start", "+"), ("r2", "Secouer")],
        "classic" | "classic_pro" => &[
            ("a", "A"), ("b", "B"), ("x", "X"), ("y", "Y"), ("select", "−"), ("start", "+"),
            ("l", "ZL"), ("r", "ZR"), ("l2", "L"), ("r2", "R"),
        ],
        "gamecube" => &[("a", "A"), ("b", "B"), ("x", "X"), ("y", "Y"), ("start", "Start"), ("r", "Z"), ("l2", "L"), ("r2", "R")],
        _ => &[
            ("a", "A"), ("b", "B"), ("x", "C"), ("y", "Z"), ("select", "2"), ("start", "1"),
            ("l", "−"), ("r", "+"), ("l2", "Nunchuk"), ("r2", "Secouer"),
        ],
    }
}

impl RevolationNativeApp {
    /// À appeler sur les événements bruts : suit chaque doigt posé sur l'écran.
    pub(super) fn track_touches(&mut self, raw: &egui::RawInput) {
        for ev in &raw.events {
            if let egui::Event::Touch { id, phase, pos, .. } = ev {
                match phase {
                    egui::TouchPhase::Start | egui::TouchPhase::Move => {
                        self.touch_ui = true;
                        self.touches.insert(id.0, *pos);
                    }
                    egui::TouchPhase::End | egui::TouchPhase::Cancel => {
                        self.touches.remove(&id.0);
                    }
                }
            }
        }
    }

    fn touch_controls(&self, area: Rect) -> (Pos2, f32, Vec<Control>) {
        let u = (area.height() * 0.105).min(area.width() * 0.062); // rayon d'un bouton
        let pad_r = u * 1.95;
        let pad = Pos2::new(area.left() + pad_r + u * 0.7, area.bottom() - pad_r - u * 0.9);
        let buttons = self.active_play_console.buttons();
        // Wii : les boutons dépendent de la manette choisie dans les paramètres.
        let wii = (self.active_play_console == ConsoleCategory::Wii)
            .then(|| wii_labels(&self.settings.option_value("wii", "dolphin_wiimote_default_device")));
        let wii_label = |a: &str| wii.and_then(|l| l.iter().find(|(id, _)| *id == a)).map(|(_, l)| *l);
        let has = |a: &str| if wii.is_some() { wii_label(a).is_some() } else { buttons.iter().any(|(id, _)| *id == a) };
        // « Bouton C » -> « C », « Croix (×) » -> « × »
        let label = |a: &str| {
            if let Some(l) = wii_label(a) {
                return l.to_string();
            }
            let full = buttons.iter().find(|(id, _)| *id == a).map_or(a, |(_, l)| *l);
            match full.split_once('(') {
                Some((_, r)) => r.trim_end_matches(')').to_string(),
                None => full.rsplit(' ').next().unwrap_or(full).to_string(),
            }
        };
        let mut out = Vec::new();
        let mut add = |action: &'static str, center: Pos2, size: Vec2| {
            if has(action) {
                out.push(Control { action, label: label(action), center, size });
            }
        };
        // Losange à droite ; avec deux boutons seulement, la diagonale habituelle B - A.
        let c = Pos2::new(area.right() - u * 3.1, area.bottom() - u * 3.1);
        let round = Vec2::splat(u * 2.0);
        if has("x") || has("y") {
            let d = u * 1.45;
            add("b", c + Vec2::new(0.0, d), round);
            add("a", c + Vec2::new(d, 0.0), round);
            add("x", c + Vec2::new(0.0, -d), round);
            add("y", c + Vec2::new(-d, 0.0), round);
        } else {
            add("b", c + Vec2::new(-u * 1.1, u * 0.7), round * 1.1);
            add("a", c + Vec2::new(u * 1.3, -u * 0.7), round * 1.1);
        }
        let wide = Vec2::new(u * 2.4, u * 1.05);
        let top = area.top() + u * 2.4;
        add("l", Pos2::new(area.left() + u * 2.0, top), wide);
        add("r", Pos2::new(area.right() - u * 2.0, top), wide);
        add("l2", Pos2::new(area.left() + u * 4.7, top), wide);
        add("r2", Pos2::new(area.right() - u * 4.7, top), wide);
        let low = area.bottom() - u * 0.75;
        let small = Vec2::new(u * 2.0, u * 0.8);
        add("select", Pos2::new(area.center().x - u * 1.3, low), small);
        add("start", Pos2::new(area.center().x + u * 1.3, low), small);
        out.push(Control {
            action: "menu",
            label: "Menu".into(),
            center: Pos2::new(area.center().x, area.top() + u * 0.6),
            size: small,
        });
        (pad, pad_r, out)
    }

    fn touch_pad_visible(&self) -> bool {
        self.touch_ui && !self.gamepad_connected && self.view == ScreenView::Play && !self.paused && !self.settings_open
    }

    /// Traduit les doigts posés en boutons enfoncés. À appeler avant l'émulation.
    pub(super) fn update_touch_pad(&mut self, ctx: &egui::Context) {
        let menu_was_down = self.touch_held.contains("menu");
        self.touch_held.clear();
        self.free_finger = None;
        if !self.touch_pad_visible() || self.game_launch_intro.is_some() {
            return;
        }
        let (pad, pad_r, controls) = self.touch_controls(ctx.screen_rect());
        for p in self.touches.values() {
            let d = *p - pad;
            if d.length() < pad_r * 1.45 {
                if d.length() > pad_r * 0.2 {
                    // Huit directions : une diagonale enfonce deux flèches.
                    let n = d.normalized();
                    let t = 0.38;
                    for (on, a) in [(n.x < -t, "left"), (n.x > t, "right"), (n.y < -t, "up"), (n.y > t, "down")] {
                        if on {
                            self.touch_held.insert(a);
                        }
                    }
                }
                continue;
            }
            let near = controls
                .iter()
                .map(|c| (Rect::from_center_size(c.center, c.size).distance_to_pos(*p), c))
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((dist, c)) = near {
                if dist < c.size.y * 0.35 {
                    self.touch_held.insert(c.action);
                    continue;
                }
            }
            self.free_finger = Some(*p);
        }
        if self.touch_held.contains("menu") && !menu_was_down {
            self.synthetic_keys.push(Key::Escape);
        }
    }

    pub(super) fn paint_touch_pad(&self, p: &egui::Painter, area: Rect) {
        if !self.touch_pad_visible() {
            return;
        }
        let (pad, r, controls) = self.touch_controls(area);
        let edge = Stroke::new(1.5_f32, Color32::from_white_alpha(120));
        let ink = Color32::from_white_alpha(215);
        p.circle(pad, r, Color32::from_black_alpha(70), edge);
        for (a, v) in [("left", Vec2::LEFT), ("right", Vec2::RIGHT), ("up", Vec2::UP), ("down", Vec2::DOWN)] {
            let c = pad + v * r * 0.62;
            let side = v.rot90() * r * 0.2;
            let tri = vec![c + v * r * 0.24, c + side - v * r * 0.08, c - side - v * r * 0.08];
            let col = if self.touch_held.contains(a) { accent() } else { ink };
            p.add(egui::Shape::convex_polygon(tri, col, Stroke::NONE));
        }
        for c in &controls {
            let on = self.touch_held.contains(c.action);
            let fill = if on { accent().gamma_multiply(0.75) } else { Color32::from_black_alpha(80) };
            p.rect(Rect::from_center_size(c.center, c.size), Rounding::same(c.size.y * 0.5), fill, edge);
            p.text(
                c.center,
                egui::Align2::CENTER_CENTER,
                &c.label,
                FontId::proportional((c.size.y * 0.42).min(24.0)),
                ink,
            );
        }
    }

    /// Champ de texte. Sur Android, un appui ouvre la boîte de saisie du téléphone.
    pub(super) fn text_field(&mut self, ui: &mut egui::Ui, field: TextField, title: &str, width: f32) {
        let secret = matches!(field, TextField::RaPassword | TextField::RaKey);
        let slot = self.text_slot(field);
        let edit = egui::TextEdit::singleline(slot).password(secret).desired_width(width).hint_text(title);
        let resp = ui.add(edit);
        #[cfg(target_os = "android")]
        if resp.gained_focus() || resp.clicked() {
            resp.surrender_focus();
            let current = if secret { String::new() } else { self.text_slot(field).clone() };
            self.text_target = Some(field);
            crate::platform::ask_text(title, &current, secret);
        }
        let _ = resp;
    }

    pub(super) fn text_slot(&mut self, field: TextField) -> &mut String {
        match field {
            TextField::Search => &mut self.search_query,
            TextField::RaUser => &mut self.settings.ra_username,
            TextField::RaPassword => &mut self.ra_password_input,
            TextField::RaKey => &mut self.settings.ra_api_key,
        }
    }

    /// Entrées fournies par l'activité Android (une par ligne).
    #[cfg(target_os = "android")]
    pub(super) fn android_input(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        let modifiers = egui::Modifiers::NONE;
        let ppp = ctx.pixels_per_point();
        raw.focused = true;
        for line in crate::platform::poll_events().lines() {
            let f: Vec<&str> = line.split(' ').collect();
            match f[..] {
                ["T", phase, id, x, y] => {
                    let (Ok(id), Ok(x), Ok(y)) = (id.parse::<u64>(), x.parse::<f32>(), y.parse::<f32>()) else { continue };
                    let pos = Pos2::new(x / ppp, y / ppp);
                    let (phase, pressed) = match phase {
                        "d" => (egui::TouchPhase::Start, Some(true)),
                        "m" => (egui::TouchPhase::Move, None),
                        _ => (egui::TouchPhase::End, Some(false)),
                    };
                    raw.events.push(egui::Event::Touch {
                        device_id: egui::TouchDeviceId(1),
                        id: egui::TouchId(id),
                        phase,
                        pos,
                        force: None,
                    });
                    // Le premier doigt sert de souris pour les menus.
                    if pressed == Some(true) && self.touch_mouse.is_none() {
                        self.touch_mouse = Some(id);
                    }
                    if self.touch_mouse != Some(id) {
                        continue;
                    }
                    raw.events.push(egui::Event::PointerMoved(pos));
                    if let Some(pressed) = pressed {
                        let button = egui::PointerButton::Primary;
                        raw.events.push(egui::Event::PointerButton { pos, button, pressed, modifiers });
                        if !pressed {
                            raw.events.push(egui::Event::PointerGone);
                            self.touch_mouse = None;
                        }
                    }
                }
                ["K", name, down] => {
                    if let Some(key) = Key::from_name(name) {
                        let pressed = down == "1";
                        raw.events.push(egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers });
                    }
                }
                ["P", name, down] => self.android_pad.push((name.to_string(), down == "1")),
                ["S", lx, ly, rx, ry] => {
                    self.pad_sticks = [lx, ly, rx, ry].map(|v| v.parse().unwrap_or(0.0));
                }
                ["C", n] => {
                    self.gamepad_connected = n == "1";
                    self.pad_sticks = [0.0; 4];
                }
                _ => {}
            }
        }
    }
}
