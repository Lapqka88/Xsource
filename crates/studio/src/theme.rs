//! Studio shares window, panel and interaction colors with Player.
use crate::glass;
use eframe::egui::{self, Color32};
use xsource::Kind;

pub use glass::{
    ACCENT, BORDER, INK as BG_DARK, MUTED as TEXT_MUTED, ROW as BG_ELEVATED, TEXT as TEXT_PRIMARY,
};
pub const BG_INPUT: Color32 = Color32::from_rgba_unmultiplied_const(3, 13, 29, 125);
pub const ACCENT_BLUE: Color32 = Color32::from_rgb(74, 181, 235);
pub const SELECTED: Color32 = Color32::from_rgba_unmultiplied_const(37, 132, 192, 168);
pub const PLAY_GREEN: Color32 = Color32::from_rgba_unmultiplied_const(20, 131, 108, 210);
pub const STOP_RED: Color32 = Color32::from_rgba_unmultiplied_const(187, 54, 77, 216);
pub const IO_OUT: Color32 = Color32::from_rgb(0x4a, 0xc6, 0xe8);
pub const IO_IN: Color32 = Color32::from_rgb(0x62, 0xc9, 0x7b);
pub const IO_PATH: Color32 = Color32::from_rgb(0xf4, 0xb9, 0x42);
pub const IO_PARENT: Color32 = Color32::from_rgb(0xb8, 0x86, 0xf2);

pub fn apply(ctx: &egui::Context) {
    ctx.set_visuals(glass::visuals());
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = egui::vec2(6.0, 4.0);
        style.spacing.button_padding = egui::vec2(7.0, 3.5);
        style.spacing.window_margin = egui::Margin::same(8);
    });
}

pub fn dock_frame(style: &egui::Style) -> egui::Frame {
    egui::Frame::side_top_panel(style)
        .fill(BG_DARK)
        .inner_margin(egui::Margin::symmetric(10, 8))
}

pub fn dock(ui: &egui::Ui) {
    // Leave space for drag handles at the panel boundary.
    let rect = ui.max_rect().expand2(egui::vec2(6., 5.));
    glass::surface(
        ui.painter(),
        rect,
        14.,
        Color32::from_rgba_unmultiplied(30, 52, 77, 102),
        Color32::from_rgba_unmultiplied(186, 222, 255, 41),
    );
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
