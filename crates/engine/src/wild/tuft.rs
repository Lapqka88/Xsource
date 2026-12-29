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
    /// Loose leaves collect in sheltered drifts. One root describes a
    /// small litter fan with an occasional fallen twig, in world metres.
    pub fn litter(&self, x: i32, y: i32, mut emit: impl FnMut(Tuft)) {
        let c = self.config;
        let corner = Vec2::new(x as f32, y as f32) * 4.;
        let base = hash(c.seed ^ 0x561ba, x, y);
        for k in 0..if c.thickets() { 172 } else { 118 } {
            let f = |j| unit(hash(base, k, j));
            let p = corner + Vec2::new(f(1), f(2)) * 4.;
            if p.abs().max_element() >= self.extent() {
                continue;
            }
            let a = self.at(p);
            if (c.thickets() && f(18) >= c.coastal_cover(p, a.h))
                || a.canopy < 0.11
                || a.h < a.water + 0.072
                || a.snow > 0.25
                || a.rock > 0.67
                || (!c.legacy() && c.path_offset(p) < 0.47)
            {
                continue;
            }
            let drift = noise(c.seed ^ 0x3e2f, p * 0.46) + noise(c.seed ^ 0x3a77, p * 1.24) * 0.32;
            let density = smooth(0.11, 0.7, a.canopy) * (0.13 + 0.837 * smooth(-0.49, 0.58, drift));
            if f(3) < density {
                emit(Tuft {
                    root: p.extend(a.h),
                    height: 0.073 + f(4) * 0.111,
                    shade: a.wet,
                    seed: f(5),
                    color: f(6),
                    kind: 4,
                });
            }
        }
    }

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
            if (self.config.thickets() && f(18) >= self.config.coastal_cover(p, a.h))
                || a.h < 1.46
                || dh < -0.085
                || a.snow > 0.63
                || a.rock > 0.86
            {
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
                (0.77 + 0.48 * density) * open + (0.081 + 0.72 * density * density) * forest;
            let cover = (sparse + bank * 0.42)
                * (1. - a.rock)
                * (1. - a.snow)
                * smooth(1.46, 2.4, a.h)
                * moisture;
            if f(0) > cover
                || (!self.config.legacy()
                    && self.config.path_offset(p) < 0.424 + f(14) * 0.462 + patch * 0.184)
            {
                continue;
            }
            let height = 0.213 + 0.152 * density + 0.224 * f(4) + 0.061 * large;
            let broad = forest * (1. - 0.74 * bank);
            let blossoming =
                smooth(-0.02, 0.64, noise(id ^ 29, p * 0.226) + 0.194 * fine) * open * moisture;
            let wood_sorrel = f(13) < 0.87 * broad * smooth(-0.43, 0.24, patch + 0.23 * fine);
            let (kind, h) = if wood_sorrel {
                (5, 0.093 + 0.136 * f(15))
            } else if f(5) < 0.121 * blossoming {
                (3, height * 1.083 + 0.072)
            } else if bank > 0.6 && f(5) < 0.63 * bank {
                (2, height * (0.879 + 0.72 * density))
            } else if f(6) < 0.76 * broad + 0.081 * bank + 0.084 * open * density {
                (1, 0.063 + 0.135 * density + 0.149 * f(7))
            } else {
                (0, height * (0.363 + 0.637 * open + bank * 0.123))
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

/// Coarser 8 × 8 m layer of interlocking grass, seed heads, flowers and
/// rosettes. Distinct from the individual blades in the foreground. All
/// distances choose subsets of this same world-space population.
impl Landscape {
    pub fn swaths(&self, x: i32, y: i32, mut emit: impl FnMut(Tuft)) {
        let start = Vec2::new(x as f32, y as f32) * 8.;
        let id = self.config.seed ^ 0xb2fe0d;
        let s = hash(id ^ 0xb7d3, x, y);
        for i in 0..18 * 18 {
            let seed = hash(s, i, 15);
            let f = |k| unit(hash(seed, k, -19));
            let jitter = Vec2::new(f(1), f(2));
            let p = start + (Vec2::new((i % 18) as f32, (i / 18) as f32) + jitter) * (8. / 18.);
            if p.abs().max_element() >= self.extent() {
                continue;
            }
            let a = self.at(p);
            let dh = a.h - a.water;
            if (self.config.thickets() && f(18) >= self.config.coastal_cover(p, a.h))
                || a.h < 1.53
                || dh < 0.042
                || a.rock > 0.74
                || a.snow > 0.43
            {
                continue;
            }
            let large = noise(id, p * 0.085);
            let patch = noise(id ^ 13, p * 0.379 + Vec2::new(large, large * 0.51));
            let fine = noise(id ^ 91, p * 1.263);
            let density = smooth(-0.41, 0.32, patch * 0.69 + fine * 0.44 + large * 0.24);
            let forest = smooth(0.29, 0.82, a.canopy);
            let bank = smooth(1.37, 0.156, dh);
            let pool = smooth(0.036, 0.417, dh + patch * 0.217);
            let grass = (1. - 0.87 * forest) * (0.881 + 0.281 * density) + 0.23 * bank;
            let density_mask =
                (grass + forest * density.powi(3) * 0.63) * pool * (1. - a.rock) * (1. - a.snow);
            if f(0) > density_mask
                || (!self.config.legacy()
                    && self.config.path_offset(p) < 0.56 + f(12) * 0.37 + 0.15 * patch)
            {
                continue;
            }
            let bloom = smooth(-0.026, 0.716, noise(id ^ 29, p * 0.226) + 0.194 * fine)
                * (1. - forest)
                * (1. - bank * 0.84);
            let size = 0.367 + 0.216 * density + 0.196 * f(4) + 0.074 * large;
            let group = noise(id ^ 671, p * 0.317);
            let (kind, height) = if forest > 0.46 && f(9) < 0.913 * forest {
                let ivy = if group > 0.03 { 48 } else { 60 };
                (ivy, 0.129 + 0.16 * f(6) + 0.137 * density)
            } else if f(7) < 0.154 * bloom {
                (44, size * 0.939)
            } else if f(8) < (0.23 + 0.22 * group) * (1. - bank) {
                (if f(10) < 0.52 { 52 } else { 56 }, size * 0.643)
            } else if f(9) < 0.296 + group * 0.242 + 0.197 * bank {
                (40, size * 0.91)
            } else if f(5) < 0.131 + bank * 0.37 {
                (36, size * 1.08 + bank * 0.126)
            } else {
                (32, size * 0.901)
            };
            // Broad blades crossing the water looked like a detached rotor.
            // Wet margins favour narrow rooted sedges instead.
            let reed = self.config.thickets() && kind >= 48 && (dh < 0.43 || a.h < 4.8);
            let (kind, height) = if reed {
                (36, size * 0.81)
            } else {
                (kind, height)
            };
            emit(Tuft {
                root: p.extend(a.h - 0.037),
                height,
                kind: kind + (f(15) * 4.) as u8 % 4,
                seed: f(11),
                color: 0.471 + large * 0.283 + patch * 0.191 + fine * 0.137 + f(3) * 0.158,
                shade: forest,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wild::{Config, Landmark};

    #[test]
    fn swaths_repeat_on_land_and_leave_the_tread_open() {
        let c = Config {
            span: 1024,
            ..Config::default()
        };
        let w = Landscape::generate(c).unwrap();
        let tile = (c.view(Landmark::Trail).0.truncate() / 8.)
            .floor()
            .as_ivec2();
        let mut seen = std::collections::BTreeSet::new();
        let mut count = 0;
        for y in tile.y - 4..=tile.y + 4 {
            for x in tile.x - 4..=tile.x + 4 {
                let plant = |t: Tuft| {
                    (
                        t.root.to_array().map(f32::to_bits),
                        t.height.to_bits(),
                        t.kind,
                    )
                };
                let mut first = Vec::new();
                w.swaths(x, y, |t| {
                    let p = t.root.truncate();
                    let a = w.at(p);
                    assert!(a.h > a.water && (a.h - t.root.z - 0.037).abs() < 0.0001);
                    assert!((32..64).contains(&t.kind) && t.height > 0.);
                    assert!(c.path_offset(p) > 0.395);
                    seen.insert(t.kind / 4);
                    count += 1;
                    first.push(plant(t))
                });
                let mut second = Vec::new();
                w.swaths(x, y, |t| second.push(plant(t)));
                assert_eq!(first, second);
            }
        }
        assert!(count > 500);
        for family in [8, 9, 10, 11, 13, 14] {
            assert!(seen.contains(&family));
        }
    }
}
