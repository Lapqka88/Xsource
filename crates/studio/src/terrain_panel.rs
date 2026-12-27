//! Survey the immutable world dataset, independently of camera and spawn.
use crate::{cartography, editor::StudioApp, theme};
use eframe::egui::{
    self, Color32, Pos2, Rect, RichText, Stroke, TextureHandle, TextureOptions, Ui, Vec2 as V,
    pos2, vec2,
};
use std::sync::Arc;
use xsource::{
    Camera, Vec2, Vec3,
    sim::units::{to_hammer, to_meters},
    wild::{Config, Landscape},
};

struct TerrainMap {
    world: Arc<Landscape>,
    image: TextureHandle,
    layer: usize,
}
#[derive(Default)]
pub struct Navigator {
    data: Option<TerrainMap>,
    layer: usize,
    zoom: u8,
}

fn uv(p: Vec2, span: f32) -> V {
    V::splat(0.5) + vec2(p.x, -p.y) / span
}
fn point(uv: V, span: f32) -> Vec2 {
    Vec2::new(uv.x - 0.5, 0.5 - uv.y) * span
}

fn jump(world: &Landscape, cam: &mut Camera, p: Vec2) {
    let h = world.extent() - 2.;
    let p = p.clamp(Vec2::splat(-h), Vec2::splat(h));
    let s = world.at(p);
    let z = s.h.max(s.water) + 7. + s.canopy * 24.;
    cam.pos = to_hammer(p.extend(z));
    cam.pitch = 24.;
}

fn map_panel(app: &mut StudioApp, ui: &mut Ui, config: Config) {
    let camera = app.active_camera();
    let eye = to_meters(camera.pos);
    let nav = &mut app.navigator;
    let labels = ["Ландшафт", "Рельеф", "Влажность", "Кроны"];
    ui.horizontal_wrapped(|ui| {
        egui::ComboBox::from_id_salt("land_layer")
            .selected_text(labels[nav.layer])
            .width(108.)
            .show_ui(ui, |ui| {
                for (i, s) in labels.into_iter().enumerate() {
                    ui.selectable_value(&mut nav.layer, i, s);
                }
            });
        for (i, z) in ["1×", "2×", "4×"].into_iter().enumerate() {
            ui.selectable_value(&mut nav.zoom, i as u8, z);
        }
    });
    let span = config.span as f32;
    if nav.data.as_ref().is_none_or(|d| d.world.config != config) {
        let Ok(world) = Landscape::shared(config) else {
            return;
        };
        let image = ui.ctx().load_texture(
            "Рельеф",
            cartography::atlas(&world, nav.layer, 768),
            TextureOptions::LINEAR,
        );
        nav.data = Some(TerrainMap {
            world,
            image,
            layer: nav.layer,
        });
    }
    let Some(map) = &mut nav.data else {
        return;
    };
    if nav.layer != map.layer {
        map.image.set(
            cartography::atlas(&map.world, nav.layer, 768),
            TextureOptions::LINEAR,
        );
        map.layer = nav.layer;
    }
    let w = &map.world;
    let side = ui.available_width().clamp(110., 540.);
    let (r, response) = ui.allocate_exact_size(V::splat(side), egui::Sense::click());
    let p = ui.painter_at(r);
    let zoom = (1u32 << nav.zoom) as f32;
    let eye_uv = uv(eye.truncate(), span);
    let half = V::splat(0.5 / zoom);
    let center = eye_uv.clamp(half, V::splat(1.) - half);
    let uv_rect = Rect::from_center_size(Pos2::ZERO + center, half * 2.);
    let from_screen = |pos: Pos2| point(center + (pos - r.center()) / (side * zoom), span);
    p.image(map.image.id(), r, uv_rect, Color32::WHITE);
    let m = r.center() + (eye_uv - center) * (side * zoom);
    let dir = V::angled(-camera.yaw.to_radians());
    let right = dir.rot90();
    let alpha = (0.5 * camera.fov.to_radians()).tan().clamp(0.15, 1.4);
    let white = Color32::WHITE;
    p.add(egui::Shape::convex_polygon(
        vec![
            m,
            m + (dir + right * alpha) * 28.,
            m + (dir - right * alpha) * 28.,
        ],
        Color32::from_white_alpha(43),
        Stroke::new(1., Color32::from_white_alpha(161)),
    ));
    p.circle_filled(m, 5., theme::BG_DARK);
    p.circle_filled(m, 3.8, theme::ACCENT);
    p.circle_stroke(m, 6., Stroke::new(1.3, white));
    let bar = r.left_bottom() + vec2(8., -9.);
    let len = span / zoom / 8.;
    let plate = Rect::from_min_size(bar - vec2(5., 16.), vec2(side / 8. + 57., 21.));
    p.rect_filled(plate, 3., Color32::from_black_alpha(180));
    p.line_segment([bar, bar + vec2(side / 8., 0.)], Stroke::new(1.8, white));
    p.text(
        bar + vec2(side / 8. + 5., -3.),
        egui::Align2::LEFT_CENTER,
        format!("{len:.0} м"),
        egui::FontId::proportional(11.),
        white,
    );
    let hover = response.hover_pos().map(from_screen);
    let info = hover.unwrap_or(eye.truncate());
    let sample = w.at(info);
    if let Some(pos) = response
        .interact_pointer_pos()
        .filter(|_| response.clicked() && !app.playing)
    {
        jump(w, &mut app.scene.camera, from_screen(pos));
    }
    ui.add_space(3.);
    ui.horizontal(|ui| {
        ui.strong(sample.biome());
        ui.label(RichText::new(format!("{:.0} м", sample.h)).color(theme::ACCENT));
    });
    ui.small(format!(
        "X  {:.0}    Y  {:.0}    Z  {:.0} м",
        info.x,
        info.y,
        if hover.is_some() { sample.h } else { eye.z }
    ));
    ui.add_space(3.);
    for (label, v, col) in [
        ("Кроны", sample.canopy, theme::ACCENT),
        ("Влажность", sample.wet, theme::ACCENT_BLUE),
        ("Порода", sample.rock, Color32::from_rgb(212, 174, 113)),
    ] {
        ui.horizontal(|ui| {
            let (r, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 18.), egui::Sense::hover());
            let p = ui.painter();
            let font = egui::FontId::proportional(12.);
            let v = v.clamp(0., 1.);
            p.text(
                r.left_center(),
                egui::Align2::LEFT_CENTER,
                label,
                font.clone(),
                theme::TEXT_PRIMARY,
            );
            p.text(
                r.right_center(),
                egui::Align2::RIGHT_CENTER,
                format!("{:.0}%", 100. * v),
                font,
                theme::TEXT_MUTED,
            );
            let mut line = Rect::from_min_max(
                pos2(r.left() + 78., r.center().y - 2.),
                pos2(r.right() - 45., r.center().y + 2.),
            );
            if line.width() > 8. {
                p.rect_filled(line, 2., theme::BG_ELEVATED);
                line.max.x = line.min.x + v * line.width();
                p.rect_filled(line, 2., col);
            }
        });
    }
    ui.separator();
    ui.horizontal_wrapped(|ui| {
        ui.small(format!("{} деревьев", w.trees.len()));
        ui.small(format!("·   {:.2} км²", span * span / 1e6));
    });
    if !app.playing {
        ui.small("Щелчок по карте перемещает камеру. Точка старта остаётся на месте.");
        if ui.button("К точке старта").clicked() {
            if let Some(e) = app
                .scene
                .entities
                .iter()
                .find(|e| e.kind == xsource::Kind::Spawn)
            {
                app.scene.camera.pos = e.pos + Vec3::Z * xsource::sim::STAND_EYE;
                app.scene.camera.pitch = e.angles.x;
                app.scene.camera.yaw = e.angles.y;
            } else {
                app.log("На карте нет точки старта");
            }
        }
    }
}

pub fn show(app: &mut StudioApp, ui: &mut Ui, config: Config) {
    egui::ScrollArea::vertical()
        .id_salt("terrain_nav")
        .auto_shrink([false, false])
        .show(ui, |ui| map_panel(app, ui, config));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn projection_keeps_y_north_and_roundtrips_all_world_sizes() {
        for span in [1024., 2048., 4096., 8192.] {
            for p in [
                Vec2::ZERO,
                Vec2::new(142., -101.),
                Vec2::new(-0.49 * span, 0.45 * span),
            ] {
                let u = uv(p, span);
                assert!(point(u, span).distance(p) < 0.001);
                assert_eq!(u.y < 0.5, p.y > 0.);
            }
        }
    }
}
