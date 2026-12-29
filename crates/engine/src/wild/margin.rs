//! Habitat rules for hedges, grassy banks, gravel and deadwood. Positions
//! and choices are shared by all levels of detail and by the local solver.
use super::{Landscape, Object, Species, TILE, hash, relief::noise, smooth, unit};
use crate::Vec2;

impl Landscape {
    fn blocks_start(&self, p: Vec2, width: f32, kind: Species, legacy_gap: f32) -> bool {
        let gap = if self.config.glades() && kind == Species::Shrub {
            3.65
        } else {
            legacy_gap
        };
        self.clearings
            .iter()
            .any(|q| q.distance_squared(p) < (width + gap).powi(2))
    }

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
            let bank = smooth(1.42, 0.361, dh) * smooth(0.096, 0.35, dh);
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
            let rocks = 0.005 + 0.138 * a.rock.powi(2) + 0.076 * gravel + 0.026 * coast;
            let pebbles =
                rocks + 0.028 + gravel * 0.21 + 0.11 * coast + 0.125 * smooth(1.32, 0., path);
            let woody = pebbles + 0.101 * wood + 0.012 * coast + 0.011 * gravel;
            let stump = woody + wood * 0.014;
            let bushes = (0.023 * gap + 0.772 * edge + 0.857 * bank + 0.213 * wood + 0.261 * verge)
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
                && (!self.config.thickets() || f(19) < self.config.coastal_cover(p, a.h))
                && self.config.density > 0.
                && a.snow < 0.44
            {
                let v = f(3);
                let h = 0.38
                    + v * v * (0.731 + 1.12 * hedge + 1.166 * edge + 1.541 * bank + 1.13 * verge);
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
                || self.blocks_start(p, clearance, kind, 0.91)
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
        self.trail_margin(tile, corner, emit);
        if self.config.thickets() && self.config.density > 0. {
            self.windfall(tile, corner, emit);
        }
        if self.config.woodland() {
            self.understory(corner, emit);
        }
    }

    // Test the full length of the fallen stem against standing trunks and
    // the support plane. All bodies use the normal rest_pose and mass_kg.
    fn windfall(&self, tile: usize, corner: Vec2, emit: &mut impl FnMut(Object)) {
        let c = self.config;
        for j in 0..64 {
            let id = 0xa000_0000 | (tile * 64 + j) as u32;
            let f = |i| unit(hash(c.seed ^ 0xc0a81, id as i32, i));
            let p =
                corner + (Vec2::new((j % 8) as f32, (j / 8) as f32) + Vec2::new(f(0), f(1))) * 4.;
            let a = self.at(p);
            if a.h < 4.4
                || a.h < a.water + 0.26
                || a.snow > 0.38
                || f(2) > a.canopy * (1. - a.rock) * c.density * (0.34 + 0.23 * c.opening(p))
            {
                continue;
            }
            let n = self.normal(p);
            if n.z < 0.76 {
                continue;
            }
            let (kind, height, radius) = if f(3) < 0.095 {
                (Species::Stump, 0.29 + 0.57 * f(4), 0.14 + 0.23 * f(5))
            } else if f(3) < 0.21 {
                (Species::Driftwood, 2.8 + 4.7 * f(4), 0.095 + 0.16 * f(5))
            } else {
                (Species::Driftwood, 0.42 + 1.64 * f(4), 0.014 + 0.029 * f(5))
            };
            let half = if kind == Species::Stump {
                0.
            } else {
                height * 0.5
            };
            if c.path_offset(p) < 1. + half + radius
                || self.blocks_start(p, half + radius, kind, 1.55)
            {
                continue;
            }
            let yaw = f(7) * std::f32::consts::TAU;
            let axis = crate::Quat::from_rotation_arc(crate::Vec3::Z, n)
                * Vec2::from_angle(yaw).extend(0.);
            let dir = axis.truncate();
            if self.tile_ids(p, half + radius + 1.).any(|i| {
                self.trees_in(i).iter().any(|t| {
                    let d = t.pos.truncate() - p;
                    let u = (d.dot(dir) / dir.length_squared()).clamp(-half, half);
                    (d - dir * u).length_squared() < (radius + t.radius + 0.12).powi(2)
                })
            }) {
                continue;
            }
            if half > 0.
                && [-1., -0.5, 0.5, 1.].into_iter().any(|u| {
                    let q = p.extend(a.h) + axis * (u * half);
                    let soil = self.at(q.truncate());
                    (soil.h - q.z).abs() > radius * 0.58 + 0.024 || soil.h <= soil.water
                })
            {
                continue;
            }
            emit(Object {
                id,
                kind,
                pos: p.extend(a.h),
                height,
                radius,
                width: radius,
                yaw,
            });
        }
    }

    // Each 8 m cell can host a clump of elders or hazel, with smaller
    // satellite shoots. The grid extends across tile boundaries. Evaluate
    // the neighbour strip too, but only emit roots owned by this tile.
    fn understory(&self, corner: Vec2, emit: &mut impl FnMut(Object)) {
        let c = self.config;
        if c.density <= 0. {
            return;
        }
        let first = (corner / 8.).round().as_ivec2();
        let size = TILE as f32;
        for y in first.y - 1..=first.y + 4 {
            for x in first.x - 1..=first.x + 4 {
                let key = hash(c.seed ^ 0xf2789, x, y);
                let r = |k| unit(hash(key, 29, k));
                let center = (Vec2::new(x as f32, y as f32) + Vec2::new(r(1), r(2))) * 8.;
                let stand = self.at(center);
                let edge =
                    smooth(0.019, 0.32, stand.canopy) * (1. - smooth(0.61, 0.997, stand.canopy));
                let stream = smooth(2.4, 0.21, stand.h - stand.water)
                    * smooth(0.005, 0.21, stand.h - stand.water);
                let gap = smooth(-0.15, 0.63, noise(c.seed ^ 0x4912, center * 0.072));
                let chance = 0.075 * stand.canopy
                    + 0.723 * edge
                    + 0.594 * stream
                    + 0.31 * stand.canopy * gap;
                let chance = if c.thickets() {
                    let light = 1. - stand.canopy * (1. - gap) * 0.73;
                    chance + stand.canopy * (0.36 + 0.46 * stand.wet) * light
                } else {
                    chance
                };
                if r(3) >= chance * c.density || stand.h < 3.6 {
                    continue;
                }
                let axis = Vec2::from_angle(std::f32::consts::TAU * r(4));
                let mut mature = 1.17 + 1.93 * r(5) + 0.87 * edge;
                if c.glades() {
                    // Open-grown shrubs fan out along the hedgerow. Inside
                    // the wood most remain beneath the lower canopy.
                    mature *= 0.92 - 0.33 * smooth(0.42, 0.92, stand.canopy);
                }
                let count = 3 + (r(6) * 4.) as i32;
                for k in 0..count {
                    let f = |i| unit(hash(key, k + 64, i));
                    let dist = (k as f32 / count as f32).sqrt();
                    let dir = Vec2::from_angle(2.39996 * k as f32 + f(0) * 0.43);
                    let p = center
                        + axis.rotate(dir * Vec2::new(4.2, 2.1)) * (dist * (0.6 + f(1) * 0.74));
                    if (p - corner).min_element() < 0. || (p - corner).max_element() >= size {
                        continue;
                    }
                    let a = self.at(p);
                    let height = mature * (1. - 0.638 * dist) * (0.778 + 0.38 * f(2));
                    let width = height * 0.54;
                    let radius = height * 0.21;
                    if a.h < 4.2
                        || a.h - a.water < 0.116
                        || a.rock > 0.38
                        || a.snow > 0.119
                        || c.path_offset(p) < width + 0.89
                        || self.normal(p).z < 0.664
                        || self.blocks_start(p, width, Species::Shrub, 1.58)
                        || self.tile_ids(p, 1.8).any(|i| {
                            self.trees_in(i).iter().any(|t| {
                                t.pos.truncate().distance_squared(p)
                                    < (radius + t.radius + 0.245).powi(2)
                            })
                        })
                    {
                        continue;
                    }
                    // 11 bits per signed cell coordinate cover all supported
                    // spans plus the guard strip. Leave the low bits for shoots.
                    let id = 0x9000_0000
                        | (((y + 1024) as u32) << 14)
                        | (((x + 1024) as u32) << 3)
                        | k as u32;
                    emit(Object {
                        id,
                        kind: Species::Shrub,
                        pos: p.extend(a.h),
                        height,
                        width,
                        radius,
                        yaw: f(7) * std::f32::consts::TAU,
                    });
                }
            }
        }
    }

    /// Reserve separate ids for verge recruits and gravel clusters. Each
    /// eight-metre bend can have one side grazed and the other overgrown.
    /// The candidate depends only on the global strip and the world seed.
    fn trail_margin(&self, tile: usize, corner: Vec2, emit: &mut impl FnMut(Object)) {
        let size = TILE as f32;
        let s = self.config;
        let centre = s.path_crossing(corner.y + size * 0.5);
        if centre.y > size || (corner.x + 0.5 * size - centre.x).abs() > size + 8. {
            return;
        }
        let y0 = corner.y as i32;
        for i in 0..TILE as i32 {
            let row = y0 + i;
            let block = hash(s.seed ^ 993, row.div_euclid(7), 451);
            let bias = if block & 1 == 0 { 1. } else { -1. };
            let flowers = unit(hash(block, 940, 93));
            for j in 0..6 {
                let key = hash(s.seed ^ 4431, row, j);
                let f = |k| unit(hash(key, k, 17));
                let shrub = j < 2;
                let chance = if j == 0 { 0.26 + flowers * 0.38 } else { 0.21 };
                if (shrub && (s.density <= 0. || f(0) > chance * s.density))
                    || (!shrub && f(0) > 0.26 + 0.41 * flowers)
                {
                    continue;
                }
                let y = row as f32 + f(1);
                let v = s.path_crossing(y);
                if v.y > 0.1 {
                    continue;
                }
                let tall = f(2);
                let h = 0.459 + 0.596 * flowers + tall * tall * 1.286;
                let side = if j == 0 { bias } else { -bias };
                let offset = if shrub {
                    side * (0.78 + h * 0.54 + f(3).powi(2) * 1.12)
                } else {
                    (f(2) * 2. - 1.) * (0.762 + 0.212 * flowers)
                };
                let p = Vec2::new(v.x + offset, y);
                if !(corner.x..corner.x + size).contains(&p.x) {
                    continue;
                }
                let a = self.at(p);
                if a.h < 1.38 || a.snow > 0.48 || a.rock > 0.72 {
                    continue;
                }
                let (kind, height, radius, width) = if shrub {
                    if (s.thickets() && f(18) >= s.coastal_cover(p, a.h))
                        || a.h - a.water < 0.24
                        || a.canopy > 0.75
                        || self.normal(p).z < 0.73
                        || self.blocks_start(p, h * 0.54, Species::Shrub, 0.91)
                        || self.tile_ids(p, 1.52).any(|k| {
                            self.trees_in(k).iter().any(|t| {
                                t.pos.truncate().distance_squared(p)
                                    < (h * 0.34 + t.radius + 0.13).powi(2)
                            })
                        })
                    {
                        continue;
                    }
                    (Species::Shrub, h, h * 0.21, h * 0.54)
                } else {
                    if a.h - a.water < -0.162
                        || self.clearings.iter().any(|q| q.distance_squared(p) < 1.17)
                    {
                        continue;
                    }
                    let r = 0.021 + f(3).powi(2) * (0.041 + 0.079 * offset.abs());
                    (
                        Species::Pebble,
                        r * (0.369 + 0.361 * f(4)),
                        r,
                        r * (0.628 + 0.3189 * f(5)),
                    )
                };
                let index = (tile * 256 + i as usize * 6 + j as usize) as u32;
                emit(Object {
                    id: 0x8800_0000 | index,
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
}

impl Object {
    /// Stable and patch-coherent species selector. The side of a trail
    /// can flower, wet channels recruit willows, shade favours hazel.
    pub fn coppice(self, w: &Landscape) -> Option<usize> {
        if self.kind != Species::Shrub || w.config.legacy() || self.height < 0.43 {
            return None;
        }
        let p = self.pos.truncate();
        let a = w.at(p);
        if a.h < 4.2 || a.snow > 0.15 {
            return None;
        }
        let f = self.random(276);
        let patch = noise(w.config.seed ^ 94, p * 0.119) * 0.43 + 0.41 * f;
        let trail = w.config.path_offset(p) < 4.8;
        let family = if trail && patch > 0.126 || a.canopy < 0.28 && patch > 0.517 {
            0
        } else if a.h - a.water < 1.44 {
            1
        } else if patch < 0.23 {
            2
        } else {
            3
        };
        Some(family * 4 + (hash(self.id, 53, 7) as usize % 4))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wild::Config;
    use std::collections::BTreeSet;

    #[test]
    fn trail_recruits_are_stable_across_tiles_and_leave_space_to_walk() {
        let w = Landscape::generate(Config {
            span: 1024,
            ..Config::default()
        })
        .unwrap();
        let mut ids = BTreeSet::new();
        let mut sides = [0; 2];
        let mut variants = BTreeSet::new();
        let mut stones = 0;
        for tile in 0..w.tiles.len() {
            let mut first = Vec::new();
            w.margin(tile, &mut |o| {
                assert!(ids.insert(o.id), "duplicate object at {:?}", o.pos);
                if o.id & 0xff00_0000 != 0x8800_0000 {
                    return;
                }
                let p = o.pos.truncate();
                let offset = p.x - w.config.path_crossing(p.y).x;
                assert!((p - w.tiles[tile].center).abs().max_element() <= TILE as f32 * 0.5);
                let a = w.at(p);
                assert!((a.h - o.pos.z).abs() < 0.001);
                if o.kind == Species::Shrub {
                    assert!(offset.abs() >= 0.77 + o.width);
                    assert!(a.h - a.water >= 0.24);
                    sides[usize::from(offset > 0.)] += 1;
                    if let Some(variant) = o.coppice(&w) {
                        assert!(variant < 16);
                        variants.insert(variant);
                    }
                } else {
                    assert_eq!(o.kind, Species::Pebble);
                    assert!(offset.abs() < 0.98);
                    stones += 1;
                }
                first.push((o.id, o.pos, o.coppice(&w)));
            });
            if !first.is_empty() {
                let mut second = Vec::new();
                w.margin(tile, &mut |o| {
                    if o.id & 0xff00_0000 == 0x8800_0000 {
                        second.push((o.id, o.pos, o.coppice(&w)));
                    }
                });
                assert_eq!(first, second);
            }
        }
        assert!(stones > 20 && sides.iter().all(|count| *count > 5));
        assert!(variants.len() >= 4);
    }
}
