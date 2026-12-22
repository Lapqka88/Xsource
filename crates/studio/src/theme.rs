//! Dark graphite editor theme inspired by Unreal/Godot with amber Dock 07 accents.
use eframe::egui::{self, Color32, CornerRadius, Stroke, Visuals};
use xsource::Kind;

pub const BG_DARK: Color32 = Color32::from_rgb(0x1b, 0x1f, 0x24);
pub const BG_PANEL: Color32 = Color32::from_rgb(0x1e, 0x23, 0x29);
pub const BG_ELEVATED: Color32 = Color32::from_rgb(0x23, 0x28, 0x30);
pub const BG_INPUT: Color32 = Color32::from_rgb(0x14, 0x18, 0x1c);
pub const BORDER: Color32 = Color32::from_rgb(0x32, 0x39, 0x44);
pub const ACCENT: Color32 = Color32::from_rgb(0xe4, 0x7a, 0x2e);
pub const ACCENT_BLUE: Color32 = Color32::from_rgb(0x3d, 0x7c, 0xc9);
pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(0xe6, 0xeb, 0xf0);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(0x8e, 0x99, 0xa6);
pub const PLAY_GREEN: Color32 = Color32::from_rgb(0x39, 0x9e, 0x5a);
pub const STOP_RED: Color32 = Color32::from_rgb(0xc9, 0x4b, 0x45);
pub const IO_OUT: Color32 = Color32::from_rgb(0x4a, 0xc6, 0xe8);
pub const IO_IN: Color32 = Color32::from_rgb(0x62, 0xc9, 0x7b);
pub const IO_PATH: Color32 = Color32::from_rgb(0xf4, 0xb9, 0x42);
pub const IO_PARENT: Color32 = Color32::from_rgb(0xb8, 0x86, 0xf2);

pub fn apply(ctx: &egui::Context) {
    let mut visuals = Visuals::dark();
    visuals.panel_fill = BG_PANEL;
    visuals.window_fill = BG_ELEVATED;
    visuals.extreme_bg_color = BG_INPUT;
    visuals.faint_bg_color = Color32::from_rgb(0x26, 0x2c, 0x35);
    visuals.override_text_color = Some(TEXT_PRIMARY);
    visuals.window_stroke = Stroke::new(1.0, BORDER);
    visuals.window_corner_radius = CornerRadius::same(5);
    visuals.menu_corner_radius = CornerRadius::same(4);
    visuals.selection.bg_fill = ACCENT_BLUE.linear_multiply(0.6);
    visuals.selection.stroke = Stroke::new(1.0, Color32::from_rgb(0x84, 0xb8, 0xf5));

    visuals.widgets.noninteractive.bg_fill = BG_PANEL;
    visuals.widgets.noninteractive.weak_bg_fill = BG_PANEL;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(3);

    visuals.widgets.inactive.bg_fill = BG_ELEVATED;
    visuals.widgets.inactive.weak_bg_fill = BG_ELEVATED;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(3);

    visuals.widgets.hovered.bg_fill = Color32::from_rgb(0x31, 0x38, 0x43);
    visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x31, 0x38, 0x43);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, ACCENT);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(3);

    visuals.widgets.active.bg_fill = ACCENT;
    visuals.widgets.active.weak_bg_fill = ACCENT;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    visuals.widgets.active.corner_radius = CornerRadius::same(3);

    visuals.widgets.open.bg_fill = Color32::from_rgb(0x2d, 0x34, 0x3e);
    visuals.widgets.open.weak_bg_fill = Color32::from_rgb(0x2d, 0x34, 0x3e);
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, ACCENT_BLUE);
    visuals.widgets.open.corner_radius = CornerRadius::same(3);

    ctx.set_visuals(visuals);
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = egui::vec2(6.0, 4.0);
        style.spacing.button_padding = egui::vec2(7.0, 3.5);
        style.spacing.window_margin = egui::Margin::same(8);
    });
}

pub fn kind_color(kind: Kind) -> Color32 {
    match kind {
        Kind::World => Color32::from_rgb(0x78, 0x90, 0xa8),
        Kind::Brush => Color32::from_rgb(0x5b, 0x9b, 0xd5),
        Kind::Prop => Color32::from_rgb(0x5e, 0xc2, 0xb7),
        Kind::Door => Color32::from_rgb(0xe4, 0x7a, 0x2e),
        Kind::Light => Color32::from_rgb(0xf6, 0xc6, 0x45),
        Kind::Spawn => Color32::from_rgb(0x5c, 0xc9, 0x6b),
        Kind::Trigger => Color32::from_rgb(0xd9, 0x82, 0x2b),
        Kind::Point => Color32::from_rgb(0xa4, 0x8a, 0xe0),
    }
}

pub fn kind_tag(kind: Kind) -> &'static str {
    match kind {
        Kind::World => "W",
        Kind::Brush => "B",
        Kind::Prop => "M",
        Kind::Door => "D",
        Kind::Light => "L",
        Kind::Spawn => "S",
        Kind::Trigger => "T",
        Kind::Point => "P",
    }
}
