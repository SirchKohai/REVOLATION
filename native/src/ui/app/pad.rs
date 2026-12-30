//! Navigation à la manette dans les écrans à boutons libres (paramètres, thèmes, câble link).

use super::*;

impl RevolationNativeApp {
    /// Couche parcourue par la croix directionnelle dans l'écran actuel.
    fn pad_layer(&self) -> egui::LayerId {
        if self.settings_open {
            egui::LayerId::new(egui::Order::Foreground, egui::Id::new("settings_drawer_panel"))
        } else if self.view == ScreenView::Play {
            egui::LayerId::new(egui::Order::Middle, egui::Id::new("quick_menu"))
        } else {
            egui::LayerId::background()
        }
    }

    /// Déplace la sélection et valide. Le clic lui-même passe par la touche Entrée d'egui.
    pub(super) fn pad_focus_nav(&mut self, ctx: &egui::Context, dir: Option<&'static str>, confirm: bool) {
        let layer = self.pad_layer();
        // Les panneaux captent aussi les clics : trop grands pour être des boutons.
        let max = ctx.screen_rect().size() * Vec2::new(0.9, 0.6);
        let focused = ctx.memory(|m| m.focused());
        let items: Vec<(egui::Id, Rect, bool)> = ctx.viewport(|v| {
            v.prev_pass
                .widgets
                .get_layer(layer)
                .filter(|w| w.enabled && w.sense.focusable)
                .filter(|w| w.sense.click || w.rect.height() < 40.0)
                .filter(|w| w.rect.width() < max.x && w.rect.height() < max.y && w.rect.is_positive())
                .map(|w| (w.id, w.rect, w.sense.click))
                .collect()
        });
        let current = items.iter().find(|(id, ..)| Some(*id) == focused).copied();
        if confirm && current.is_some() {
            self.synthetic_keys.push(Key::Enter);
            return;
        }
        let Some(dir) = dir else { return };
        let Some((cur_id, cur, clickable)) = current else {
            if let Some((id, rect, _)) = items.first() {
                self.pad_focus(ctx, *id, *rect);
            }
            return;
        };
        // Curseur de volume : gauche/droite règlent la valeur.
        if !clickable && (dir == "left" || dir == "right") {
            self.synthetic_keys.push(if dir == "left" { Key::ArrowLeft } else { Key::ArrowRight });
            return;
        }
        let axis = match dir {
            "left" => Vec2::new(-1.0, 0.0),
            "right" => Vec2::new(1.0, 0.0),
            "up" => Vec2::new(0.0, -1.0),
            _ => Vec2::new(0.0, 1.0),
        };
        let gap = |a: egui::Rangef, b: egui::Rangef| (b.min - a.max).max(a.min - b.max).max(0.0);
        let score = |r: &Rect| {
            let d = r.center() - cur.center();
            let along = d.dot(axis);
            let side = if axis.x != 0.0 { gap(cur.y_range(), r.y_range()) } else { gap(cur.x_range(), r.x_range()) };
            along + side * 4.0 + (d - axis * along).length() * 0.15
        };
        let best = items
            .iter()
            .filter(|(id, r, _)| *id != cur_id && (r.center() - cur.center()).dot(axis) > 4.0)
            .min_by(|a, b| score(&a.1).total_cmp(&score(&b.1)));
        if let Some((id, rect, _)) = best {
            self.pad_focus(ctx, *id, *rect);
        }
    }

    fn pad_focus(&mut self, ctx: &egui::Context, id: egui::Id, rect: Rect) {
        ctx.memory_mut(|m| m.request_focus(id));
        self.pad_scroll_to = Some(rect);
        self.pad_ring = Some(id);
        self.bgm.play_hover();
    }

    /// À appeler dans une zone défilante : garde l'élément choisi visible.
    pub(super) fn pad_scroll(&mut self, ui: &mut egui::Ui) {
        if let Some(rect) = self.pad_scroll_to {
            if ui.min_rect().contains(rect.center()) {
                ui.scroll_to_rect(rect.expand(24.0), None);
                self.pad_scroll_to = None;
            }
        }
    }

    /// Contour de l'élément choisi à la manette ; disparaît dès que la souris reprend la main.
    pub(super) fn paint_pad_ring(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.pointer.delta() != Vec2::ZERO || i.pointer.any_down()) {
            self.pad_ring = None;
        }
        let Some(id) = self.pad_ring else { return };
        if ctx.memory(|m| m.focused()) != Some(id) {
            return;
        }
        if let Some(rect) = ctx.viewport(|v| v.this_pass.widgets.get(id).map(|w| w.interact_rect)) {
            ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("pad_ring")))
                .rect_stroke(rect.expand(2.5), Rounding::same(12.0), Stroke::new(2.4_f32, Color32::WHITE));
        }
    }
}
