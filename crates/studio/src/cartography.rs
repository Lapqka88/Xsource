//! Shared map projection and surface colours for Studio and the world generator.
use eframe::egui::{self, Color32 as C};
use xsource::{Vec2, Vec3, wild::Landscape};

fn color(c: Vec3) -> C {
    let [r, g, b] = c.to_array().map(|x| x as u8);
    C::from_rgb(r, g, b)
}

pub fn atlas(w: &Landscape, layer: usize, n: usize) -> egui::ColorImage {
    let dx = w.config.span as f32 / n as f32;
    let mut px = vec![C::BLACK; n * n];
    let h = w.extent();
    let sun = Vec3::new(-0.49, 0.64, 0.59).normalize();
    let ground = |p| w.at(p).h;
    for (y, row) in px.chunks_mut(n).enumerate() {
        for (x, c) in row.iter_mut().enumerate() {
            let p = Vec2::new(-h + (x as f32 + 0.5) * dx, h - (y as f32 + 0.5) * dx);
            let a = w.at(p);
            let m = w.step.max(dx);
            let grad = Vec3::new(
                ground(p - Vec2::X * m) - ground(p + Vec2::X * m),
                ground(p - Vec2::Y * m) - ground(p + Vec2::Y * m),
                2. * m,
            )
            .normalize();
            let shade = (0.56 + 0.77 * grad.dot(sun)).max(0.34);
            let mut land =
                Vec3::new(156., 163., 92.).lerp(Vec3::new(54., 92., 62.), a.canopy * 0.96);
            land = land.lerp(
                Vec3::new(142., 133., 115.),
                (a.rock + (1. - grad.z) * 1.8).min(1.),
            );
            if a.h < 2.1 {
                land = Vec3::new(228., 206., 158.)
            }
            land = land.lerp(Vec3::new(218., 232., 238.), a.snow);
            if layer == 1 {
                land = Vec3::new(67., 110., 96.)
                    .lerp(Vec3::new(203., 169., 113.), (a.h / 168.).clamp(0., 1.))
                    .lerp(
                        Vec3::new(244., 239., 225.),
                        ((a.h - 158.) / 150.).clamp(0., 1.),
                    );
            }
            if layer == 2 {
                land = Vec3::new(200., 178., 127.).lerp(Vec3::new(40., 130., 149.), a.wet);
            }
            if layer == 3 {
                land = Vec3::new(200., 184., 134.).lerp(Vec3::new(22., 79., 45.), a.canopy);
            }
            if layer == 1 && (a.h % 20.).abs() < ((1. - grad.z) * 6. * m).clamp(0.35, 1.9) {
                land *= 0.69
            }
            let water = Vec3::new(70., 184., 186.)
                .lerp(Vec3::new(9., 49., 75.), 1. - (-a.depth() * 0.16).exp());
            *c = if a.depth() > 0. {
                color(water)
            } else {
                color(land * shade)
            };
        }
    }
    if layer == 0 || layer == 3 {
        for t in &w.trees {
            let col = ((h + t.pos.x) / dx) as i32;
            let row = ((h - t.pos.y) / dx) as i32;
            let r = (t.width * 0.79 / dx).clamp(0.5, 9.);
            let mut tint = match t.kind {
                xsource::wild::Species::Oak => Vec3::new(56., 95., 45.),
                xsource::wild::Species::Birch => Vec3::new(94., 133., 65.),
                _ => Vec3::new(32., 72., 56.),
            } * (0.78 + t.random(12) * 0.45);
            if layer == 3 {
                tint *= 0.62;
            }
            let radius = r as i32;
            for dy in -radius..=radius {
                for d in -radius..=radius {
                    let x = col + d;
                    let y = row + dy;
                    if x < 0
                        || y < 0
                        || x >= n as i32
                        || y >= n as i32
                        || (d * d + dy * dy) as f32 > r * r
                    {
                        continue;
                    }
                    let at = y as usize * n + x as usize;
                    let [r0, g, b, _] = px[at].to_array();
                    px[at] = color(
                        Vec3::new(r0 as f32, g as f32, b as f32) * 0.29
                            + tint * (0.76 - 0.18 * (d + dy) as f32 / r),
                    );
                }
            }
        }
    }
    egui::ColorImage::new([n, n], px)
}
