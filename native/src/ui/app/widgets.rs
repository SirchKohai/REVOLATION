//! Petits composants partagés par les différents écrans.

use super::*;
use std::sync::atomic::AtomicU32;

const CLASSIC_ACCENT: [u8; 3] = [91, 130, 255];
const CLASSIC_ACCENT2: [u8; 3] = [157, 184, 255];

// Couleurs du thème actif (0xRRGGBB).
static ACCENT_RGB: AtomicU32 = AtomicU32::new(0x5b82ff);
static ACCENT2_RGB: AtomicU32 = AtomicU32::new(0x9db8ff);

fn unpack(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

pub(super) fn accent() -> Color32 {
    unpack(ACCENT_RGB.load(Ordering::Relaxed))
}

pub(super) fn accent2() -> Color32 {
    unpack(ACCENT2_RGB.load(Ordering::Relaxed))
}

pub(super) fn set_accents(ctx: &egui::Context, a: Option<[u8; 3]>, b: Option<[u8; 3]>) {
    let pack = |c: [u8; 3]| (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32;
    ACCENT_RGB.store(pack(a.unwrap_or(CLASSIC_ACCENT)), Ordering::Relaxed);
    ACCENT2_RGB.store(pack(b.unwrap_or(CLASSIC_ACCENT2)), Ordering::Relaxed);
    ctx.style_mut(|s| s.visuals.selection.bg_fill = accent());
}

/// Bouton de fermeture. La croix est tracée : la police n'a pas ce symbole.
pub(super) fn close_button(ui: &mut egui::Ui) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(34.0), egui::Sense::click());
    let hot = resp.hovered() || resp.has_focus();
    let p = ui.painter();
    p.circle_filled(rect.center(), 17.0, if hot { ACCENT_RED } else { BG_CARD2 });
    let (c, r) = (rect.center(), 5.5);
    let pen = Stroke::new(2.2_f32, Color32::WHITE);
    p.line_segment([c + Vec2::new(-r, -r), c + Vec2::new(r, r)], pen);
    p.line_segment([c + Vec2::new(-r, r), c + Vec2::new(r, -r)], pen);
    resp
}

/// Choix sous forme de pastille.
pub(super) fn chip(ui: &mut egui::Ui, label: &str, on: bool, color: Color32) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label).size(12.5).strong().color(if on { ON_ACCENT } else { TEXT_MAIN }))
            .fill(if on { color } else { BG_CARD2 })
            .stroke(Stroke::new(1.0_f32, if on { color } else { LINE_SUBTLE }))
            .rounding(Rounding::same(10.0))
            .min_size(Vec2::new(44.0, 30.0)),
    )
}

/// Ligne « réglage : valeur » du menu rapide.
pub(super) fn menu_row(ui: &mut egui::Ui, label: &str, value: &str, focused: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), egui::Sense::click());
    let hot = focused || resp.hovered();
    let p = ui.painter();
    p.rect(
        rect,
        Rounding::same(10.0),
        if hot { Color32::from_rgb(34, 42, 68) } else { BG_CARD },
        Stroke::new(if focused { 2.0_f32 } else { 1.0_f32 }, if focused { accent2() } else { LINE_SUBTLE }),
    );
    let y = rect.center().y;
    p.text(Pos2::new(rect.left() + 14.0, y), egui::Align2::LEFT_CENTER, label, FontId::proportional(13.0), TEXT_MAIN);
    let value = if value.is_empty() { "›" } else { value };
    p.text(Pos2::new(rect.right() - 14.0, y), egui::Align2::RIGHT_CENTER, value, FontId::proportional(13.0), accent2());
    resp
}

/// Image d'un succès ; étoile tant qu'elle n'est pas téléchargée.
pub(super) fn paint_badge(p: &egui::Painter, rect: Rect, tex: Option<egui::TextureId>, color: Color32) {
    if let Some(tex) = tex {
        p.image(tex, rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        p.rect_stroke(rect, Rounding::same(4.0), Stroke::new(1.0_f32, Color32::from_white_alpha(40)));
    } else {
        p.circle(
            rect.center(),
            rect.width() * 0.46,
            Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 32),
            Stroke::new(1.5_f32, color),
        );
        paint_star(p, rect.center(), rect.width() * 0.26, color);
    }
}

fn paint_star(p: &egui::Painter, c: Pos2, r: f32, color: Color32) {
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(c, color);
    for i in 0..10 {
        let a = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
        let k = if i % 2 == 0 { 1.0 } else { 0.42 };
        mesh.colored_vertex(c + Vec2::angled(a) * r * k, color);
    }
    for i in 0..10u32 {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % 10);
    }
    p.add(egui::Shape::mesh(mesh));
}

/// Halo circulaire qui s'éteint en douceur vers les bords.
pub(super) fn paint_glow(p: &egui::Painter, center: Pos2, radius: f32, color: Color32) {
    const SEG: u32 = 56;
    const RINGS: u32 = 10;
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(center, color);
    for ring in 1..=RINGS {
        let f = ring as f32 / RINGS as f32;
        let c = color.linear_multiply((1.0 - f * f).powi(2));
        for s in 0..SEG {
            let a = s as f32 / SEG as f32 * std::f32::consts::TAU;
            mesh.colored_vertex(center + Vec2::angled(a) * radius * f, c);
            let (at, next) = (1 + (ring - 1) * SEG + s, 1 + (ring - 1) * SEG + (s + 1) % SEG);
            if ring == 1 {
                mesh.add_triangle(0, at, next);
            } else {
                mesh.add_triangle(at - SEG, at, next);
                mesh.add_triangle(at - SEG, next, next - SEG);
            }
        }
    }
    p.add(egui::Shape::mesh(mesh));
}
