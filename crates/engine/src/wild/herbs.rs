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
            if shore < -0.08 || a.snow > 0.63 || a.rock > 0.84 {
                continue;
            }
            let water = smooth(2.4, 0.12, shore);
            if !self.config.legacy && self.config.path_offset(p) < 0.526 + f(9) * 0.46 {
                continue;
            }
            let tree_cover = smooth(0.31, 0.8, a.canopy);
            let variation = 0.5
                + 0.27 * (p.x * 1.52 + (p.y * 0.83).cos() * 3.04).sin()
                + 0.23 * (p.y * 1.19 - p.x * 0.28).cos();
            let dense = (1. - tree_cover * 0.78 + water * 0.46)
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
            } else if a.h < 5.4 && shore > 0.84 && r < 0.24 {
                (
                    choose(&[FlowerUrsinia, FlowerGazania, DryQuiverLeaf, DideltaSpinosa]),
                    0.15 + 0.21 * size,
                    0.6,
                )
            } else if tree_cover > 0.45 && water < 0.64 && r < 0.19 {
                if variation < 0.39 {
                    (
                        choose(&[ShrubSorrel01, Moss01, Celandine01]),
                        0.065 + 0.135 * size,
                        0.28,
                    )
                } else {
                    (
                        choose(&[Fern02, Fern02, NettlePlant, WeedPlant02, Shrub04, Shrub01]),
                        0.21 + 0.36 * size,
                        0.57,
                    )
                }
            } else if water > 0.56 && r < 0.082 {
                (
                    choose(&[Fern02, PeriwinklePlant, Shrub02, Shrub03, WeedPlant02]),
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
                        FlowerEmpodium,
                        Dandelion01,
                        FlowerGazania,
                        FlowerHeliophila,
                        FlowerStinkkruid,
                        Celandine01,
                        FlowerUrsinia,
                    ]),
                    0.18 + 0.21 * size,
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
