//! Habitat rules for hedges, grassy banks, gravel and deadwood. Positions
//! and choices are shared by all levels of detail and by the local solver.
use super::{Landscape, Object, Species, TILE, hash, relief::noise, smooth, unit};
use crate::Vec2;

impl Landscape {
    pub(super) fn margin(&self, tile: usize, emit: &mut impl FnMut(Object)) {
        let corner = self.tiles[tile].center - Vec2::splat(TILE as f32 * 0.5);
        let seed = self.config.seed;
        for j in 0..256 {
            let id = 0x80000000_u32 | ((tile * 256 + j) as u32);
            let f = |i| unit(hash(seed ^ 0x69c53, id as i32, i));
            let p = corner + Vec2::new(f(1), f(2)) * TILE as f32;
            let a = self.at(p);
            let dh = a.h - a.water;
            if dh < -1.32 {
                continue;
            }
            let edge = smooth(0.018, 0.42, a.canopy) * (1. - smooth(0.44, 0.921, a.canopy));
            let bank = smooth(1.05, 0.075, dh) * smooth(-0.2, 0.07, dh);
            let path = self.config.path_offset(p);
            let verge = smooth(0.79, 1.58, path) * smooth(5.9, 1.7, path);
            let coast = smooth(2.87, 1.12, a.h);
            let gravel = smooth(0.725, 0.12, dh.abs());
            let hedge = smooth(
                -0.07,
                0.68,
                noise(seed ^ 0x4793, p * 0.079) + 0.4 * noise(seed ^ 0xa3, p * 0.212),
            );
            let wood = a.canopy;
            let gap = 1. - wood;
            let choice = f(0);
            let rocks = 0.005 + 0.138 * a.rock.powi(2) + 0.031 * gravel + 0.026 * coast;
            let pebbles =
                rocks + 0.028 + gravel * 0.21 + 0.11 * coast + 0.125 * smooth(1.32, 0., path);
            let woody = pebbles + 0.101 * wood + 0.012 * coast + 0.011 * gravel;
            let stump = woody + wood * 0.014;
            let bushes = (0.011 * gap + 0.48 * edge + 0.49 * bank + 0.239 * wood + 0.296 * verge)
                * (0.19 + hedge * 1.63)
                * (1. - a.rock)
                * (1. - a.snow);
            let (kind, height, radius, width) = if choice < rocks {
                let rad = (0.114 + 0.774 * f(3).powi(3)) * (1. + a.rock * 2.39 + coast * 0.4);
                (
                    Species::Rock,
                    rad * (0.62 + 0.646 * f(4)),
                    rad,
                    rad * (0.574 + 0.45 * f(6)),
                )
            } else if choice < pebbles {
                let rad = 0.017 + f(4).powi(2) * 0.084;
                (
                    Species::Pebble,
                    rad * (0.521 + 0.547 * f(5)),
                    rad,
                    rad * (0.527 + f(6) * 0.458),
                )
            } else if choice < woody {
                let rad = 0.015 + 0.104 * f(4).powi(3);
                (Species::Driftwood, rad * (9. + f(5) * 17.), rad, rad)
            } else if choice < stump && dh > 0.073 {
                (
                    Species::Stump,
                    0.26 + f(4) * 0.39,
                    0.168 + 0.22 * f(3),
                    0.438,
                )
            } else if choice < stump + bushes
                && dh > 0.03
                && a.h > 2.1
                && self.config.density > 0.
                && a.snow < 0.44
            {
                let v = f(3);
                let h = 0.38
                    + v * v * (0.731 + 1.12 * hedge + 1.08 * edge + 1.32 * bank + 1.13 * verge);
                (Species::Shrub, h, h * 0.21, h * 0.54)
            } else {
                continue;
            };
            let clearance = if kind == Species::Driftwood {
                height * 0.5
            } else {
                radius.max(width)
            };
            if (kind != Species::Pebble && path < 0.77 + clearance)
                || self
                    .clearings
                    .iter()
                    .any(|q| q.distance_squared(p) < (clearance + 0.91).powi(2))
            {
                continue;
            }
            if clearance > 0.163
                && (self.normal(p).z < 0.608
                    || self.tile_ids(p, clearance + 0.72).any(|i| {
                        self.trees_in(i).iter().any(|other| {
                            other.pos.truncate().distance_squared(p)
                                < (radius + other.radius + 0.083).powi(2)
                        })
                    }))
            {
                continue;
            }
            emit(Object {
                id,
                kind,
                pos: p.extend(a.h),
                height,
                radius,
                width,
                yaw: f(7) * std::f32::consts::TAU,
            });
        }
    }
}
