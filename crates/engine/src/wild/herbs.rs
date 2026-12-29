//! Plant groups are attached to a world-space grid. Patch size, species, size,
//! orientation and the positions of individual clumps are independent of LOD.
use super::{Landscape, Model, hash, smooth, unit};
use crate::{Vec2, Vec3};
#[derive(Clone, Copy, Debug)]
pub struct Herb {
    pub pos: Vec3,
    pub model: Model,
    pub seed: u32,
    pub height: f32,
    pub stiffness: f32,
}
impl Herb {
    pub fn random(self, index: i32) -> f32 {
        unit(hash(self.seed, index, 67))
    }
}
impl Landscape {
    /// Groups grow around a shared moist site, with crowns of different ages.
    pub fn fungi(&self, x: i32, y: i32, mut emit: impl FnMut(Vec3, f32, f32)) {
        let c = self.config;
        if !c.thickets() || c.density <= 0. {
            return;
        }
        let seed = hash(c.seed ^ 0xac1d, x, y);
        for i in 0..5 {
            let r = |k| unit(hash(seed, i, k));
            let centre = (Vec2::new(x as f32, y as f32) + Vec2::new(r(0), r(1))) * 8.;
            let a = self.at(centre);
            if r(2) >= a.canopy * (0.26 + 0.62 * a.wet) * (1. - a.rock) || a.h < 4.4 {
                continue;
            }
            let scale = 0.094 + 0.121 * r(4);
            for j in 0..2 + (r(3) * 6.) as i32 {
                let f = |k| unit(hash(seed ^ 0x291, 8 * i + j, k));
                let p = centre
                    + Vec2::from_angle(j as f32 * 2.39996 + f(0) * 0.51)
                        * ((j as f32).sqrt() * 0.17);
                if p.abs().max_element() >= self.extent() {
                    continue;
                }
                let a = self.at(p);
                if a.h - a.water < 0.16
                    || a.snow > 0.08
                    || c.path_offset(p) < 1.06
                    || self.normal(p).z < 0.76
                {
                    continue;
                }
                emit(
                    p.extend(a.h - 0.006),
                    scale * (0.57 + 0.51 * f(1)),
                    r(5) * 0.87 + 0.13 * f(2),
                );
            }
        }
    }
    /// Visits visible ground cover in one 8×8 metre patch. Large objects,
    /// including shrubs, are generated separately by Landscape::scatter.
    pub fn herbs(&self, x: i32, y: i32, mut emit: impl FnMut(Herb)) {
        use Model::*;
        let start = Vec2::new(x as f32, y as f32) * 8.;
        let seed = hash(self.config.seed ^ 0xb174e5, x, y);
        let sunpatch = unit(hash(seed, 0, 45));
        for n in 0..400 {
            let s = hash(seed, n, 11);
            let f = |i| unit(hash(s, i, 19));
            let jitter = Vec2::new(f(1), f(2));
            let p = start + (Vec2::new((n % 20) as f32, (n / 20) as f32) + jitter) * 0.4;
            if p.abs().max_element() >= self.extent() {
                continue;
            }
            let a = self.at(p);
            let shore = a.h - a.water;
            if (self.config.thickets() && f(18) >= self.config.coastal_cover(p, a.h))
                || shore < if self.config.thickets() { 0.024 } else { -0.08 }
                || a.snow > 0.63
                || a.rock > 0.84
            {
                continue;
            }
            let water = smooth(2.4, 0.12, shore);
            if !self.config.legacy() && self.config.path_offset(p) < 0.526 + f(9) * 0.46 {
                continue;
            }
            let tree_cover = smooth(0.25, 0.79, a.canopy);
            let variation = 0.5
                + 0.27 * (p.x * 1.52 + (p.y * 0.83).cos() * 3.04).sin()
                + 0.23 * (p.y * 1.19 - p.x * 0.28).cos();
            let shade_loss = if self.config.thickets() {
                0.66 - 0.23 * a.wet - 0.11 * variation
            } else {
                0.78
            };
            let dense = (1. - tree_cover * shade_loss + water * 0.46)
                * (0.64 + 0.56 * variation)
                * (1. - a.rock)
                * (1. - a.snow);
            let choose =
                |list: &[Model]| list[((f(3) * list.len() as f32) as usize).min(list.len() - 1)];
            let r = f(4);
            let size = f(5);
            let (model, h, k) = if a.h < 1.6 {
                if f(0) > 0.061 * smooth(0.51, 1.63, a.h) {
                    continue;
                }
                (
                    choose(&[
                        CrystallineIceplant,
                        CheiridopsisSucculent,
                        LeipoldtiaSchultzei,
                        GrassBermuda01,
                    ]),
                    0.066 + size * 0.21,
                    0.54,
                )
            } else if f(0) > dense {
                continue;
            } else if self.config.thickets() && tree_cover > 0.58 && r < 0.18 && shore > 0.35 {
                let near_trunk = r < 0.074
                    && self.tile_ids(p, 1.4).any(|i| {
                        self.trees_in(i).iter().any(|t| {
                            t.pos.truncate().distance_squared(p) < (t.radius + 0.89).powi(2)
                        })
                    });
                if near_trunk {
                    (
                        choose(&[RootCluster01, RootCluster02, PineRoots]),
                        0.116 + size * 0.149,
                        1.,
                    )
                } else {
                    (Moss01, 0.045 + size * 0.063, 1.)
                }
            } else if a.h < 5.4 && shore > 0.84 && r < 0.24 {
                (
                    if self.config.thickets() {
                        choose(&[FlowerUrsinia, FlowerGazania, GrassBermuda01])
                    } else {
                        choose(&[FlowerUrsinia, FlowerGazania, DryQuiverLeaf, DideltaSpinosa])
                    },
                    0.15 + 0.21 * size,
                    0.6,
                )
            } else if tree_cover > 0.37 && water < 0.64 && r < 0.68 {
                if variation < 0.39 {
                    (
                        choose(&[ShrubSorrel01, Moss01, Celandine01]),
                        0.065 + 0.135 * size,
                        0.28,
                    )
                } else {
                    (
                        choose(&[Fern02, Fern02, NettlePlant, WeedPlant02, PeriwinklePlant]),
                        0.21 + 0.36 * size,
                        0.57,
                    )
                }
            } else if water > 0.56 && r < 0.082 {
                (
                    choose(&[Fern02, PeriwinklePlant, NettlePlant, WeedPlant02]),
                    0.23 + 0.39 * size,
                    0.61,
                )
            } else if tree_cover < 0.46
                && variation > 0.4
                && water < 0.56
                && r < 0.066 + 0.14 * sunpatch
            {
                (
                    choose(&[
                        Dandelion01,
                        Celandine01,
                        NettlePlant,
                        Celandine01,
                        WeedPlant02,
                    ]),
                    0.143 + 0.189 * size,
                    0.32,
                )
            } else {
                let tall = water * 0.25
                    + (0.067 + 0.19 * size + 0.136 * variation) * (1. - 0.37 * tree_cover);
                (
                    choose(&[GrassMedium01, GrassMedium02, GrassMedium01, GrassBermuda01]),
                    tall,
                    0.14,
                )
            };
            emit(Herb {
                pos: p.extend(a.h - 0.012),
                model,
                seed: s,
                height: h,
                stiffness: k,
            });
        }
    }
}
