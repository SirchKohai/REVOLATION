//! Commandes envoyées au moteur : boutons, sticks, gâchettes et écran tactile (DS, 3DS, PS Vita).

use super::*;

/// Position visée sur l'écran tactile de la console.
pub(super) struct TouchScreen {
    /// 0..1 dans l'écran tactile.
    pub at: [f32; 2],
    pub moved: Instant,
    pub down: bool,
    /// Zone de l'application où l'image du jeu est dessinée.
    pub image: Rect,
    last_pointer: Option<Pos2>,
}

impl Default for TouchScreen {
    fn default() -> Self {
        let long_ago = Instant::now().checked_sub(Duration::from_secs(60)).unwrap_or_else(Instant::now);
        Self { at: [0.5, 0.5], moved: long_ago, down: false, image: Rect::NOTHING, last_pointer: None }
    }
}

const BITS: [(&str, u32); 16] = [
    ("b", JOYPAD_B), ("y", JOYPAD_Y), ("select", JOYPAD_SELECT), ("start", JOYPAD_START), ("up", JOYPAD_UP), ("down", JOYPAD_DOWN),
    ("left", JOYPAD_LEFT), ("right", JOYPAD_RIGHT), ("a", JOYPAD_A), ("x", JOYPAD_X), ("l", JOYPAD_L), ("r", JOYPAD_R),
    ("l2", JOYPAD_L2), ("r2", JOYPAD_R2), ("l3", JOYPAD_L3), ("r3", JOYPAD_R3),
];
const ARROWS: [&str; 4] = ["left", "right", "up", "down"];

/// Consoles dont la manette a un stick : il ne doit pas aussi appuyer sur la croix.
pub(super) fn has_stick(console: &str) -> bool {
    matches!(
        console,
        "n64" | "gc" | "wii" | "dc" | "ps1" | "ps2" | "ps3" | "ps4" | "psp" | "psvita" | "3ds" | "switch" | "switch2" | "xbox" | "x360"
    )
}

/// Partie de l'image occupée par l'écran tactile, en fractions de l'image. `ratio` : taille du grand écran
/// par rapport au petit, dans les dispositions qui en ont un.
fn touch_zone(console: &str, layout: &str, ratio: f32) -> Option<Rect> {
    let r = |x0, y0, x1, y1| Some(Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1)));
    let small = 1.0 / ratio.max(1.0);
    match (console, layout) {
        ("psvita", _) => r(0.0, 0.0, 1.0, 1.0),
        // Les autres manettes n'ont pas de pointeur : le joystick droit garde son rôle.
        ("wii", "nunchuk" | "upright" | "motionplus_nunchuk" | "motionplus") => r(0.0, 0.0, 1.0, 1.0),
        ("nds", "top") | ("3ds", "single_screen") => None,
        ("nds", "bottom") | ("3ds", "single_screen/swap") => r(0.0, 0.0, 1.0, 1.0),
        ("nds", "left-right") => r(0.5, 0.0, 1.0, 1.0),
        ("nds", "right-left") => r(0.0, 0.0, 0.5, 1.0),
        ("nds", "bottom-top") => r(0.0, 0.0, 1.0, 0.5),
        // Le petit écran est au milieu du bord droit, ou en bas à droite quand les deux y sont.
        ("nds", "largescreen-top") => r(ratio / (ratio + 1.0), 0.5 - small / 2.0, 1.0, 0.5 + small / 2.0),
        ("nds", "hybrid-top") => r(ratio / (ratio + 1.0), 1.0 - small, 1.0, 1.0),
        ("nds", "largescreen-bottom" | "hybrid-bottom") => r(0.0, 0.0, ratio / (ratio + 1.0), 1.0),
        ("nds", _) => r(0.0, 0.5, 1.0, 1.0),
        // Écrans de 400 et 320 pixels de large.
        ("3ds", "side_by_side") => r(400.0 / 720.0, 0.0, 1.0, 1.0),
        ("3ds", "side_by_side/swap") => r(0.0, 0.0, 320.0 / 720.0, 1.0),
        ("3ds", "large_screen") => r(400.0 * ratio / (400.0 * ratio + 320.0), 1.0 - small, 1.0, 1.0),
        ("3ds", "large_screen/swap") => r(0.0, 0.0, 320.0 * ratio / (320.0 * ratio + 400.0), 1.0),
        ("3ds", "default/swap") => r(0.1, 0.0, 0.9, 0.5),
        ("3ds", _) => r(0.1, 0.5, 0.9, 1.0),
        ("switch" | "switch2", _) => r(0.0, 0.0, 1.0, 1.0),
        _ => None,
    }
}

impl RevolationNativeApp {
    fn game_touch_zone(&self) -> Option<Rect> {
        let cid = self.active_play_console.id();
        let (layout, ratio) = match cid {
            "nds" => ("melonds_screen_layout1", "melonds_hybrid_ratio"),
            "3ds" => (core_options::LAYOUT_3DS, "citra_large_screen_proportion"),
            "wii" => return touch_zone(cid, &self.settings.option_value(cid, "dolphin_wiimote_default_device"), 1.0),
            _ => return touch_zone(cid, "", 1.0),
        };
        touch_zone(cid, &self.settings.option_value(cid, layout), self.settings.option_value(cid, ratio).parse().unwrap_or(2.0))
    }

    fn option_is(&self, key: &str, values: &[&str]) -> bool {
        values.contains(&self.settings.option_value(self.active_play_console.id(), key).as_str())
    }

    pub(super) fn build_pad(&mut self, ctx: &egui::Context) -> PadInput {
        let console = self.active_play_console;
        let cid = console.id();
        let mut bits = 0u16;
        for (action, _) in console.buttons() {
            if let Some((_, id)) = BITS.iter().find(|(a, _)| a == action) {
                if self.is_action_held(ctx, action) {
                    bits |= 1 << id;
                }
            }
        }
        let [lx, ly, rx, ry] = self.pad_sticks;
        let ([ax_l, ax_u], [ax_r, ay_r]) = (stick_value(lx, ly), stick_value(rx, ry));
        let analog_l = self.settings.pad_for(cid, "ls_left") == "LeftStickX-"
            && self.settings.pad_for(cid, "ls_right") == "LeftStickX+"
            && self.settings.pad_for(cid, "ls_up") == "LeftStickY+"
            && self.settings.pad_for(cid, "ls_down") == "LeftStickY-";
        let (mut x, mut y) = if analog_l { (ax_l, ax_u) } else { (0, 0) };
        let analog_r = self.settings.pad_for(cid, "rs_left") == "RightStickX-"
            && self.settings.pad_for(cid, "rs_right") == "RightStickX+"
            && self.settings.pad_for(cid, "rs_up") == "RightStickY+"
            && self.settings.pad_for(cid, "rs_down") == "RightStickY-";
        let (mut rx, mut ry) = if analog_r { (ax_r, ay_r) } else { (0, 0) };

        if x == 0 && y == 0 {
            let on = |a: &str| self.is_action_held(ctx, a) as i16;
            (x, y) = ((on("ls_right") - on("ls_left")) * 32767, (on("ls_down") - on("ls_up")) * 32767);
        }

        // Les flèches du clavier et la croix tactile remplacent un stick quand le joueur n'en a pas.
        if has_stick(cid) {
            let mode = self.settings.option_value(cid, "revo_arrows");
            let pad_too = mode == "both";
            let held = ARROWS.map(|a| if pad_too { self.is_action_held(ctx, a) } else { self.is_key_or_touch_held(ctx, a) });
            if matches!(mode.as_str(), "stick" | "both") {
                let axis = |neg: bool, pos: bool| (pos as i16 - neg as i16) * 32767;
                if x == 0 && y == 0 {
                    (x, y) = (axis(held[0], held[1]), axis(held[2], held[3]));
                }
            }
            if mode == "stick" {
                for (a, on) in ARROWS.iter().zip(held) {
                    let id = BITS.iter().find(|(b, _)| b == a).unwrap().1;
                    if on && !self.is_pad_held(cid, a) {
                        bits &= !(1 << id);
                    }
                }
            }
        }
        if rx == 0 && ry == 0 {
            let on = |a: &str| self.is_action_held(ctx, a) as i16;
            (rx, ry) = ((on("rs_right") - on("rs_left")) * 32767, (on("rs_down") - on("rs_up")) * 32767);
        }

        let mut triggers = [0i16; 2];
        for (i, (action, button, id)) in [("l2", "LeftTrigger2", JOYPAD_L2), ("r2", "RightTrigger2", JOYPAD_R2)].into_iter().enumerate() {
            let travel = self.pads.triggers[i];
            if self.settings.pad_for(cid, action) == button && travel > 0.02 {
                triggers[i] = (travel.min(1.0) * 32767.0) as i16;
                // Sur GameCube, le déclic au fond de la gâchette est une commande à part.
                if cid == "gc" && travel < 0.9 && !self.is_key_or_touch_held(ctx, action) {
                    bits &= !(1 << id);
                }
            }
        }

        let touch = self.update_touch_screen(ctx, &mut rx, &mut ry);
        // Cliquer ou toucher l'écran appuie sur le A de la Wiimote, là où elle pointe.
        if cid == "wii" && touch.is_some() && self.touch_screen.down {
            bits |= 1 << JOYPAD_A;
        }
        PadInput { bits, sticks: [x, y, rx, ry], triggers, touch }
    }

    /// Souris, doigt sur l'écran, pavé tactile PS4 / PS5 ou joystick droit : tous déplacent le même curseur.
    fn update_touch_screen(&mut self, ctx: &egui::Context, rx: &mut i16, ry: &mut i16) -> Option<(i16, i16)> {
        let zone = self.game_touch_zone()?;
        let wii = self.active_play_console == ConsoleCategory::Wii; // un pointeur, visible même sans appui
        let image = self.touch_screen.image;
        let mut down = false;
        let mut target = None;

        // Souris ou doigt posé sur l'image.
        let finger = self.free_finger;
        let (hover, pressed) = ctx.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down()));
        let pointer = finger.or(if self.touch_ui { None } else { hover });
        if image.is_positive() {
            if let Some(p) = pointer {
                let pressed = finger.is_some() || pressed;
                let moved = self.touch_screen.last_pointer != Some(p);
                let screen = Rect::from_min_max(image.lerp_inside(zone.min.to_vec2()), image.lerp_inside(zone.max.to_vec2()));
                if (moved || pressed) && (screen.contains(p) || (pressed && self.touch_screen.down)) {
                    let d = (p - screen.min) / screen.size();
                    target = Some([d.x, d.y]);
                    down |= pressed;
                }
            }
            self.touch_screen.last_pointer = pointer;
        }

        // Sur Switch, tactile uniquement par clic/toucher écran sans immobiliser le stick droit.
        if matches!(self.active_play_console, ConsoleCategory::Switch | ConsoleCategory::Switch2) {
            self.touch_screen.down = down;
            if let Some(t) = target {
                self.touch_screen.at = t.map(|v| v.clamp(0.0, 1.0));
                self.touch_screen.moved = Instant::now();
            }
            let [x, y] = self.touch_screen.at;
            let p = zone.lerp_inside(Vec2::new(x, y));
            let to = |v: f32| ((v * 2.0 - 1.0) * 32700.0) as i16;
            return down.then(|| (to(p.x), to(p.y)));
        }

        // Pavé tactile : le doigt est à la même place sur le pavé et sur l'écran de la console.
        if !self.option_is("revo_touch", &["stick"]) {
            if let Some(f) = self.pads.finger {
                target = Some(f);
                down |= self.option_is("revo_touch_press", &["contact"]) || self.pad_pressed.contains("Pavé tactile");
            }
        }
        // Joystick droit. Celui de la 3DS reste son C-stick.
        if self.option_is("revo_touch", &["stick", "both"]) {
            let (dx, dy) = (*rx as f32 / 32767.0, *ry as f32 / 32767.0);
            if dx != 0.0 || dy != 0.0 {
                let speed = 0.022 * dx.hypot(dy).max(0.25);
                let ratio = zone.width() * image.width() / (zone.height() * image.height()).max(1.0);
                let [x, y] = self.touch_screen.at;
                target = Some([x + dx * speed, y + dy * speed * ratio.clamp(0.5, 2.5)]);
            }
            down |= !wii && (self.pad_pressed.contains("RightThumb") || self.pad_pressed.contains("RightTrigger2"));
            (*rx, *ry) = (0, 0);
        }

        if let Some(t) = target {
            self.touch_screen.at = t.map(|v| v.clamp(0.0, 1.0));
        }
        if target.is_some() || down {
            self.touch_screen.moved = Instant::now();
        }
        self.touch_screen.down = down;
        let [x, y] = self.touch_screen.at;
        let p = zone.lerp_inside(Vec2::new(x, y));
        let to = |v: f32| ((v * 2.0 - 1.0) * 32700.0) as i16;
        (down || wii).then(|| (to(p.x), to(p.y)))
    }

    pub(super) fn paint_touch_cursor(&self, p: &egui::Painter) {
        if self.active_play_console == ConsoleCategory::Wii {
            return; // les jeux dessinent leur propre main
        }
        let age = self.touch_screen.moved.elapsed().as_secs_f32();
        let Some(zone) = self.game_touch_zone().filter(|_| age < 3.0 && self.free_finger.is_none()) else { return };
        let [x, y] = self.touch_screen.at;
        let at = self.touch_screen.image.lerp_inside(zone.lerp_inside(Vec2::new(x, y)).to_vec2());
        let a = ((3.0 - age).min(1.0) * 255.0) as u8;
        let r = if self.touch_screen.down { 6.0 } else { 9.0 };
        p.circle_stroke(at, r, Stroke::new(4.0_f32, Color32::from_black_alpha(a / 2)));
        p.circle_stroke(at, r, Stroke::new(2.0_f32, Color32::from_white_alpha(a)));
        if self.touch_screen.down {
            p.circle_filled(at, 3.0, accent());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn touch_zones_match_layouts() {
        let z = touch_zone("3ds", "default", 1.0).unwrap();
        assert!(z.contains(Pos2::new(0.5, 0.75)) && !z.contains(Pos2::new(0.05, 0.75)) && !z.contains(Pos2::new(0.5, 0.25)));
        assert_eq!(touch_zone("nds", "left-right", 2.0).unwrap().center(), Pos2::new(0.75, 0.5));
        // Valeurs relevées sur des captures des moteurs.
        assert_eq!(touch_zone("nds", "largescreen-top", 2.0).unwrap(), Rect::from_min_max(Pos2::new(2.0 / 3.0, 0.25), Pos2::new(1.0, 0.75)));
        assert_eq!(touch_zone("3ds", "large_screen", 4.0).unwrap().min, Pos2::new(1600.0 / 1920.0, 0.75));
        assert_eq!(touch_zone("3ds", "large_screen/swap", 4.0).unwrap().max, Pos2::new(1280.0 / 1680.0, 1.0));
        assert!(touch_zone("nds", "top", 2.0).is_none());
        assert!(touch_zone("ps2", "", 1.0).is_none());
    }
}
