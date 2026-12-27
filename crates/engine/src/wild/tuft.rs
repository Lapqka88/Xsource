//! Low vegetation at ground scale. Species and patch boundaries live in
//! world space so that moving or rotating the camera never reseeds a bank.
use super::{Landscape, hash, relief::noise, smooth, unit};
use crate::{Vec2, Vec3};

#[derive(Debug, Clone, Copy)]
pub struct Tuft {
    pub root: Vec3,
    pub height: f32,
    pub shade: f32,
    pub color: f32,
    pub seed: f32,
    pub kind: u8,
}
impl Landscape {
    /// 4 × 4 m patch. The same candidate grid covers rushes on the wet bank,
    /// meadow grasses, flowering herbs and broad rosettes under a canopy.
    pub fn tufts(&self, x: i32, y: i32, mut emit: impl FnMut(Tuft)) {
        let corner = Vec2::new(x as f32, y as f32) * 4.;
        let id = self.config.seed ^ 0xb2fe0d;
        let s = hash(id, x, y);
        for i in 0..24 * 24 {
            let seed = hash(s, i, 71);
            let f = |k| unit(hash(seed, k, -9));
            let jitter = Vec2::new(f(1), f(2));
            let p = corner + (Vec2::new((i % 24) as f32, (i / 24) as f32) + jitter) * (1. / 6.);
            if p.abs().max_element() >= self.extent() {
                continue;
            }
            let a = self.at(p);
            let dh = a.h - a.water;
            if a.h < 1.46 || dh < -0.085 || a.snow > 0.63 || a.rock > 0.86 {
                continue;
            }
            let forest = smooth(0.33, 0.82, a.canopy);
            let bank = smooth(2.6, 0.18, dh);
            let large = noise(id, p * 0.085);
            let patch = noise(id ^ 13, p * 0.379 + Vec2::new(large, large * 0.51));
            let fine = noise(id ^ 91, p * 1.263);
            let color = 0.49 + large * 0.193 + patch * 0.187 + fine * 0.127 + f(3) * 0.154;
            let density = smooth(-0.41, 0.32, patch * 0.69 + fine * 0.44 + large * 0.24);
            let open = 1. - forest;
            let moisture = smooth(-0.08, 0.14, dh);
            let sparse =
                (0.54 + 0.58 * density) * open + (0.045 + 0.39 * density * density) * forest;
            let cover = (sparse + bank * 0.42)
                * (1. - a.rock)
                * (1. - a.snow)
                * smooth(1.46, 2.4, a.h)
                * moisture;
            if f(0) > cover
                || (!self.config.legacy && self.config.path_offset(p) < 0.63 + f(14) * 0.33)
            {
                continue;
            }
            let height = 0.104 + 0.145 * density + 0.142 * f(4) + 0.039 * large;
            let broad = forest * (1. - 0.74 * bank);
            let blossoming =
                smooth(0.16, 0.74, noise(id ^ 29, p * 0.29) + 0.14 * fine) * open * moisture;
            let (kind, h) = if f(5) < 0.044 * blossoming {
                (3, height * 1.29 + 0.087)
            } else if bank > 0.6 && f(5) < 0.63 * bank {
                (2, height * (1.15 + 1.16 * density))
            } else if f(6) < 0.74 * broad + 0.07 * bank {
                (1, 0.064 + 0.153 * density + 0.113 * f(7))
            } else {
                (0, height * (0.62 + 0.38 * open + bank * 0.26))
            };
            emit(Tuft {
                root: p.extend(a.h - 0.017),
                height: h,
                kind,
                shade: forest,
                seed: f(11),
                color,
            });
        }
    }
}
