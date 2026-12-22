//! Shared, resolution-independent Liquid Glass treatment for Studio and Player.
//! One low-poly highlight per panel, all drawn in the existing egui pass.
use eframe::egui::{
    self, Color32, CornerRadius, FontId, Painter, Pos2, Rect, Stroke, Visuals, vec2,
};

pub const INK: Color32 = Color32::from_rgb(8, 18, 32);
pub const TEXT: Color32 = Color32::from_rgb(244, 249, 255);
pub const MUTED: Color32 = Color32::from_rgb(185, 202, 221);
pub const ACCENT: Color32 = Color32::from_rgb(128, 228, 255);
pub const BORDER: Color32 = Color32::from_rgba_unmultiplied_const(198, 228, 255, 61);
pub const ROW: Color32 = Color32::from_rgba_unmultiplied_const(150, 191, 230, 24);
pub const HOVER: Color32 = Color32::from_rgba_unmultiplied_const(109, 207, 255, 53);

pub fn visuals() -> Visuals {
    let mut v = Visuals::dark();
    v.panel_fill = INK;
    v.window_fill = Color32::from_rgba_unmultiplied(16, 30, 48, 237);
    v.extreme_bg_color = Color32::from_rgba_unmultiplied(4, 14, 28, 146);
    v.faint_bg_color = Color32::from_white_alpha(10);
    v.override_text_color = Some(TEXT);
    v.window_stroke = Stroke::new(1., BORDER);
    v.window_corner_radius = CornerRadius::same(16);
    v.menu_corner_radius = CornerRadius::same(12);
    v.selection.bg_fill = Color32::from_rgba_unmultiplied(38, 153, 211, 110);
    v.selection.stroke = Stroke::new(1., ACCENT);
    v.hyperlink_color = ACCENT;
    let w = &mut v.widgets;
    for (widget, fill, edge) in [
        (&mut w.noninteractive, Color32::TRANSPARENT, BORDER),
        (&mut w.inactive, ROW, BORDER),
        (&mut w.hovered, HOVER, ACCENT.gamma_multiply(0.65)),
        (&mut w.active, Color32::from_rgb(24, 102, 145), ACCENT),
        (&mut w.open, HOVER, ACCENT.gamma_multiply(0.5)),
    ] {
        widget.corner_radius = CornerRadius::same(10);
        widget.weak_bg_fill = fill;
        widget.bg_fill = fill;
        widget.bg_stroke = Stroke::new(1., edge);
        widget.fg_stroke = Stroke::new(1.2, TEXT);
    }
    v
}

/// A rounded pane with a directional highlight that falls off towards the
/// center. Keeping the highlight inside the rim avoids bright square corners.
pub fn surface(p: &Painter, rect: Rect, radius: f32, tint: Color32, edge: Color32) {
    if !rect.is_positive() || !p.is_visible() || !p.clip_rect().intersects(rect) {
        return;
    }
    let r = radius.min(rect.width().min(rect.height()) * 0.5);
    p.rect_filled(rect, r, tint);
    let inset = rect.shrink(r);
    let corners = [
        (inset.left_top(), Color32::from_white_alpha(35)),
        (
            inset.right_top(),
            Color32::from_rgba_unmultiplied(188, 229, 255, 11),
        ),
        (
            inset.right_bottom(),
            Color32::from_rgba_unmultiplied(99, 195, 255, 23),
        ),
        (inset.left_bottom(), Color32::from_white_alpha(3)),
    ];
    let mut sheen = egui::Mesh::default();
    sheen.colored_vertex(rect.center(), Color32::TRANSPARENT);
    for (side, (corner, light)) in corners.into_iter().enumerate() {
        for i in 0..=5 {
            let phase = (side as f32 + i as f32 * 0.2) * std::f32::consts::FRAC_PI_2;
            sheen.colored_vertex(corner - egui::Vec2::angled(phase) * r, light);
            let n = (side * 6 + i) as u32 + 1;
            sheen.add_triangle(0, n, n % 24 + 1);
        }
    }
    p.add(egui::Shape::mesh(sheen));
    p.rect_stroke(rect, r, Stroke::new(1., edge), egui::StrokeKind::Inside);
    if rect.width() > r * 2. + 4. {
        p.hline(
            rect.left() + r..=rect.right() - r,
            rect.top() + 0.6,
            Stroke::new(0.8, Color32::from_white_alpha(49)),
        );
    }
}

pub fn badge(p: &Painter, rect: Rect, edge: Color32) {
    surface(
        p,
        rect,
        14.,
        Color32::from_rgba_unmultiplied(5, 15, 28, 203),
        edge,
    );
}

pub fn telemetry(p: &Painter, pos: Pos2, text: &str) {
    let max_width = (p.clip_rect().right() - pos.x - 32.).max(120.);
    let galley = p.layout(text.into(), FontId::proportional(11.5), TEXT, max_width);
    let bg = Rect::from_min_size(pos, galley.size() + vec2(20., 10.));
    badge(p, bg, BORDER);
    p.galley(pos + vec2(10., 5.), galley, TEXT);
}
