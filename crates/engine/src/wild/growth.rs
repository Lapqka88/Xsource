//! Shared branching skeleton. Horizontal coordinates are in crown radii,
//! height in tree heights, wood radius in units of stem radius at chest height.
//! The low branches that collide and the ones drawn in the forest use the
//! same scaffold even when the optional collection of scanned props is absent.
use super::{Object, Species, hash, unit};
use crate::{Vec2, Vec3};
use std::sync::LazyLock;

pub const VARIETIES: usize = 8;
const TYPES: [Species; 4] = [Species::Oak, Species::Birch, Species::Fir, Species::Pine];

#[derive(Clone, Copy, Debug)]
pub struct Joint {
    pub at: Vec3,
    pub radius: f32,
}
impl Joint {
    fn new(at: Vec3, radius: f32) -> Self {
        Self { at, radius }
    }
}

#[derive(Debug)]
pub struct Architecture {
    pub species: Species,
    pub seed: u32,
    pub leader: Vec<Joint>,
    pub limbs: Vec<[Joint; 5]>,
    /// Points on the leader where a dead, broken branch emerges.
    pub snags: Vec<[Joint; 3]>,
}

pub fn stock() -> &'static [Architecture] {
    static TREES: LazyLock<Vec<Architecture>> = LazyLock::new(|| {
        TYPES
            .into_iter()
            .flat_map(|species| (0..VARIETIES).map(move |i| Architecture::grow(species, i)))
            .chain(
                [Species::Alder, Species::Aspen]
                    .into_iter()
                    .flat_map(|species| [0, 4].map(|i| Architecture::grow(species, i))),
            )
            .collect()
    });
    &TREES
}

impl Object {
    pub fn architecture(self) -> Option<usize> {
        if !self.kind.tree() {
            return None;
        }
        let hash = hash(self.id, 337, 49) as usize;
        // A broad unshaded specimen retains low live limbs. Under competition
        // the lower shoots die back while the crown reaches above neighbours.
        let variant = match self.kind {
            Species::Alder => {
                return Some(4 * VARIETIES + usize::from(self.width < self.height * 0.28));
            }
            Species::Aspen => {
                return Some(4 * VARIETIES + 2 + usize::from(self.width < self.height * 0.19));
            }
            Species::Oak | Species::Birch => {
                let broad = if self.kind == Species::Oak {
                    0.377
                } else {
                    0.263
                };
                if self.width >= self.height * broad {
                    hash % 4
                } else if self.height < 9. {
                    2 + hash % 4
                } else {
                    4 + hash % 4
                }
            }
            _ => hash % VARIETIES,
        };
        Some(self.kind as usize * VARIETIES + variant)
    }
}

fn along(trunk: &[Joint], height: f32) -> Joint {
    let n = trunk
        .partition_point(|j| j.at.z < height)
        .clamp(1, trunk.len() - 1);
    let (a, b) = (trunk[n - 1], trunk[n]);
    let u = ((height - a.at.z) / (b.at.z - a.at.z)).clamp(0., 1.);
    Joint::new(a.at.lerp(b.at, u), a.radius + (b.radius - a.radius) * u)
}

impl Architecture {
    fn grow(species: Species, variety: usize) -> Self {
        let seed = hash(0x82ab8492, species as i32, variety as i32);
        let r = |index| unit(hash(seed, index, 139));
        let oak = matches!(species, Species::Oak | Species::Alder);
        let birch = matches!(species, Species::Birch | Species::Aspen);
        let fir = species == Species::Fir;
        let needle = !oak && !birch;
        let open = variety < 4;
        let fork = if species == Species::Alder {
            0.09 + 0.16 * r(1)
        } else if species == Species::Aspen {
            0.32 + 0.24 * r(1)
        } else if oak {
            if open {
                0.102 + 0.128 * r(1)
            } else {
                0.262 + 0.183 * r(1)
            }
        } else if birch {
            if open {
                0.118 + 0.161 * r(1)
            } else {
                0.29 + 0.172 * r(1)
            }
        } else if fir {
            0.047 + 0.132 * r(1)
        } else {
            0.325 + 0.225 * r(1)
        };
        let lean = Vec2::from_angle(std::f32::consts::TAU * r(5))
            * (0.051 + r(7) * if needle { 0.073 } else { 0.177 });
        let skew = Vec2::new(-lean.y, lean.x) * (r(8) * 1.71 - 0.8);
        let mut leader = Vec::new();
        for (i, (z, radius)) in [
            (-0.027, 1.51),
            (0., 1.43),
            (0.012, 1.23),
            (0.028, 1.12),
            (0.056, 1.043),
            (0.09, 1.),
            (0.152, 0.973),
            (0.213, 0.935),
            (0.29, 0.89),
            (0.37, 0.846),
            (0.45, 0.792),
            (0.52, 0.695),
            (0.61, 0.592),
            (0.68, 0.501),
            (0.751, 0.405),
            (0.81, 0.32),
            (0.872, 0.192),
            (0.939, 0.083),
            (0.983, 0.018),
        ]
        .into_iter()
        .enumerate()
        {
            let f = f32::max((z - 0.071) / 0.929, 0.);
            let jitter = Vec2::from_angle(r(100 + i as i32) * std::f32::consts::TAU)
                * f
                * (if needle { 0.013 } else { 0.051 });
            // A slight sweep starts at the collar. The low part is shared by
            // the collision capsules and the full LOD.
            let sway = (z.max(0.) * 4.6).min(1.);
            // Bend the upper leader towards light. Keep the low joints on
            // the original axis, even on a head-high young tree.
            let sweep = if needle {
                Vec2::ZERO
            } else {
                let arc = (z.max(0.) * (2.9 + r(571) * 2.2)).sin();
                Vec2::from_angle(r(579) * std::f32::consts::TAU)
                    * (0.036 + 0.159 * r(592))
                    * arc
                    * super::smooth(0.31, 0.61, z)
            };
            let heel = (lean * 0.29 + skew * 0.16) * sway * (1. - f).powi(2);
            let p = lean * (f * f * 0.79 + 0.21 * f)
                + skew * (f * 6.4).sin() * f
                + jitter
                + heel
                + sweep;
            let scale = if z > fork && oak {
                1. - 0.3 * ((z - fork) * 5.).min(1.)
            } else {
                1.
            };
            leader.push(Joint::new(p.extend(z), radius * scale));
        }
        let mut limbs = Vec::new();
        // Preserve coherent gaps between neighbouring branch groups. Each
        // leader has a sunny side, a windward side and an uneven top.
        let sun = Vec2::from_angle(r(670) * std::f32::consts::TAU);
        let sector = r(682) * std::f32::consts::TAU;
        let split = 2. + (r(693) * 3.).floor();
        let count = if needle {
            if fir { 69 } else { 49 }
        } else if oak {
            if open { 30 } else { 26 }
        } else if open {
            22
        } else {
            19
        };
        // Alternate the lengths of whorls. Broadleaf scaffolds break upward
        // close to the trunk and spread into staggered, off-centre lobes.
        for i in 0..count {
            let f = (i as f32 + 0.53 * r(i + 140)) / count as f32;
            let u = |j| unit(hash(seed, i, j));
            let h = fork + (0.914 - fork) * f;
            let joint = along(&leader, h);
            let theta = i as f32 * 2.3999631 + (u(1) - 0.5) * 0.921;
            let dir = Vec2::from_angle(theta);
            let side = Vec2::new(-dir.y, dir.x);
            // Larger broadleaves often split into two or three leaders.
            // These are load-bearing limbs, not a second unrelated sapling.
            let strong = !needle
                && i < if oak {
                    1 + (variety as i32 % 3)
                } else {
                    i32::from(!variety.is_multiple_of(3))
                };
            let (mut dz, mut spread) = if strong {
                ((0.496 + u(14) * 0.314) * (1. - h), 0.378 + 0.312 * u(15))
            } else if needle {
                let profile = if fir {
                    (1. - f).powf(0.81)
                } else {
                    (1. - 0.85 * f).sqrt()
                };
                (
                    (0.073 * u(2) - 0.023 + 0.034 * f) * (1. - f * 0.46),
                    profile * (0.52 + 0.41 * u(3)),
                )
            } else {
                // The end knots occupy a rounded shell, with a handful
                // of early, low, spreading limbs. Upper limbs compete for light.
                let first = super::smooth(0., 0.326, f);
                let d = if oak {
                    (0.059 + 0.192 * u(2)) * (0.62 + 0.46 * first)
                } else {
                    0.058 + 0.142 * u(2)
                };
                let z = (h + d * (1. - 0.36 * f)).min(0.908 + 0.047 * u(3));
                let low = fork + if oak { 0.019 } else { 0.002 };
                let crown = ((z - low) / (0.984 - low)).clamp(0., 1.);
                let profile = (4. * crown * (1. - crown)).sqrt();
                let broad = if oak {
                    0.684 + u(4) * 0.211
                } else {
                    0.526 + u(4) * 0.321
                };
                (z - h, (0.24 + 0.76 * profile) * broad)
            };
            if !needle {
                let hollow = (theta * split + sector + f * 2.1).cos();
                let vigour = dir.dot(sun) * 0.116 + hollow * 0.126;
                let top = 0.905 + 0.063 * u(31) + 0.022 * hollow;
                let fall = if birch {
                    0.105
                } else if open {
                    0.116
                } else {
                    0.081
                };
                let droop = fall * (1. - f).powi(2) * u(32);
                dz = (dz + 0.048 * hollow - if strong { 0. } else { droop })
                    .clamp(-0.54 * h, (top - h).max(0.));
                let dent = if hollow < -0.61 {
                    0.73 + 0.22 * u(36)
                } else {
                    1.
                };
                spread =
                    (spread * (1. + vigour) * dent * (1. - 0.38 * super::smooth(0.744, 1., f)))
                        .min(0.915);
            }
            let start = joint.at;
            let end = start + (dir * spread).extend(dz);
            let crook = (u(5) - 0.5) * spread * 0.64;
            let tilt = if fir {
                -0.024
            } else if oak {
                0.024
            } else {
                -0.006
            };
            let bend = |t: f32, s: f32, z: f32| start.lerp(end, t) + (side * (crook * s)).extend(z);
            let radius = joint.radius
                * (if strong {
                    0.64 + u(6) * 0.157
                } else if needle {
                    0.098 + u(6) * 0.101
                } else if oak {
                    0.246 + u(6) * 0.224
                } else {
                    0.231 + u(6) * 0.186
                });
            let a = if needle {
                0.25
            } else if strong {
                0.133
            } else {
                0.173
            };
            let b = bend(a, 0.49, tilt * 0.86);
            let c = bend(0.424, 0.73, tilt + 0.026 * (u(7) - 0.59));
            let d = bend(0.746, 0.42, tilt * 0.5 + 0.047 * (u(8) - 0.5));
            limbs.push([
                Joint::new(start, radius),
                Joint::new(b, radius * 0.859),
                Joint::new(c, radius * 0.666),
                Joint::new(d, radius * 0.348),
                Joint::new(end, radius * 0.071),
            ]);
        }
        let mut snags = Vec::new();
        let n = if needle { 21 } else { 2 + variety as i32 % 5 };
        for i in 0..n {
            let t = 0.092 + ((fork + 0.085 - 0.092).max(0.012)) * r(519 + i);
            let p = along(&leader, t);
            let d = Vec2::from_angle(2.3999631 * i as f32 + r(546 + i));
            let g = (0.051 + 0.13 * r(591 + i)) * p.radius;
            let end = p.at + (d * (0.062 + 0.087 * r(i + 631))).extend(0.062 * (r(671 + i) - 0.32));
            let middle = p.at.lerp(end, 0.66) + Vec3::Z * (0.019 * (r(697 + i) - 0.35));
            snags.push([
                Joint::new(p.at, g),
                Joint::new(middle, g * 0.69),
                Joint::new(end, g * 0.26),
            ]);
        }
        Self {
            species,
            seed,
            leader,
            limbs,
            snags,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn limbs_belong_to_the_leader_and_taper_from_it() {
        assert_eq!(stock().len(), 4 * VARIETIES + 4);
        let mut keys = std::collections::BTreeSet::new();
        for tree in stock() {
            assert!(keys.insert(tree.seed));
            for limb in &tree.limbs {
                assert!(limb[0].at.distance(along(&tree.leader, limb[0].at.z).at) < 1e-5);
                assert!(
                    limb.windows(2)
                        .all(|p| p[0].radius > p[1].radius && p[1].radius > 0.)
                );
                assert!(
                    limb.iter()
                        .all(|j| j.at.is_finite() && j.at.z < 1.04 && j.at.z > 0.)
                );
            }
        }
    }
}
