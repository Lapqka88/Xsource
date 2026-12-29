//! Selection in world space with a shared guard strip at each tile edge.
//! Lower rank wins. Decisions depend on the sampled stand, not tile order.
use super::{Config, Landscape, Object, Species, TILE, hash, relief::noise, smooth, unit};
use crate::Vec2;
const ATTEMPTS: usize = 80;
#[derive(Clone, Copy)]
struct Site {
    at: Vec2,
    rank: u32,
    radius: f32,
}
impl Config {
    pub(super) fn opening(self, p: Vec2) -> f32 {
        let s = self.seed;
        let gaps = noise(s ^ 0x7d45, p * 0.033) + noise(s ^ 0xd8ae, p * 0.092) * 0.269;
        if self.glades() {
            // Light wells in stands follow small discontinuities in the soil.
            // Preserve a fringe of stems while leaving irregular skylights.
            let seam = noise(s ^ 0x899f, p * 0.078);
            smooth(0.184, 0.571, gaps + 0.21 * seam)
        } else {
            smooth(0.273, 0.711, gaps)
        }
    }
}

impl Landscape {
    pub(super) fn grove(&self, id: usize, corner: Vec2, trees: &mut Vec<Object>) {
        let s = self.config.seed;
        let n = self.tile_count();
        let random = |i: u32, j: i32| unit(hash(s ^ 0x78721, i as i32, j));
        let site = |i: u32, origin: Vec2| Site {
            at: origin + Vec2::new(random(i, 1), random(i, 2)) * TILE as f32,
            rank: hash(s ^ 0x44821, i as i32, 3),
            radius: 1.04 + random(i, 4) * 2.27,
        };
        let mut nearby = Vec::with_capacity(160);
        for y in -1..=1 {
            for x in -1..=1 {
                let Some(col) = (id % n).checked_add_signed(x).filter(|a| *a < n) else {
                    continue;
                };
                let Some(row) = (id / n).checked_add_signed(y).filter(|a| *a < n) else {
                    continue;
                };
                let origin = corner + Vec2::new(x as f32, y as f32) * TILE as f32;
                for i in 0..ATTEMPTS {
                    let a = site(((row * n + col) * ATTEMPTS + i) as u32, origin);
                    if (a.at - corner - Vec2::splat(16.)).abs().max_element() < 19.5 {
                        nearby.push(a)
                    }
                }
            }
        }
        let altitude = self.config.relief * (self.config.span as f32 / 4096.).sqrt();
        for j in 0..ATTEMPTS {
            let uid = (id * ATTEMPTS + j) as u32;
            let u = |i| random(uid, i);
            let candidate = site(uid, corner);
            let p = candidate.at;
            let a = self.at(p);
            if a.h < 1.88 || a.h < a.water + 0.12 || a.snow > 0.54 || a.rock > 0.751 {
                continue;
            }
            let edge = smooth(0.026, 0.65, a.canopy);
            let bank = smooth(1.05, 0.24, a.h - a.water);
            let young = smooth(
                -0.2,
                0.64,
                noise(s ^ 37, p * 0.042) + noise(s ^ 198, p * 0.11) * 0.27,
            );
            let knot = smooth(
                0.368,
                0.85,
                noise(s ^ 521, p * 0.037) + noise(s ^ 522, p * 0.097) * 0.27,
            );
            let across = self.config.path_crossing(p.y);
            let path = Vec2::new(across.x - p.x, across.y).length();
            let verge = smooth(2.4, 5.7, path) * smooth(13.4, 7.3, path);
            let thicket = smooth(-0.15, 0.48, noise(s ^ 127, p * 0.071));
            let margin = smooth(0.015, 0.31, a.canopy) * (1. - smooth(0.44, 0.93, a.canopy));
            let pioneer = 0.00107
                + 0.081 * knot
                + bank * (0.068 + 0.143 * thicket)
                + verge * (0.062 + 0.27 * thicket)
                + margin * 0.33;
            let mut allow = pioneer + edge * (0.337 + 0.27 * young);
            let mut min_normal = 0.7;
            let mut saplings = 0.;
            if self.config.highlands() {
                // In a pasture most seedlings are grazed, including on the
                // sunny bench at the ford. Outside it clumps take hold on
                // rocky margins, in ravines and beside existing stands.
                let pasture = (1. - edge) * (1. - bank) * (1. - margin);
                allow *= 1. - (0.805 - 0.296 * verge) * pasture;
                let openings = smooth(
                    0.22,
                    0.759,
                    noise(s ^ 0x9a71, p * 0.058) + noise(s ^ 0x27f, p * 0.097) * 0.3,
                );
                allow *= 1. - 0.891 * openings * edge;
                if self.config.woodland() {
                    // Older stands have patches of windthrow, generally
                    // larger than a mature crown. A fringe of survivors lets
                    // sunlight reach the forest floor on either side.
                    let gap = self.config.opening(p);
                    allow *= 1. - 0.989 * gap * edge;
                    if self.config.glades() {
                        // Sun reaches young trees along the edge of a gap.
                        // Leave its core open and keep the same spacing rule.
                        let fringe = 4. * gap * (1. - gap);
                        saplings =
                            edge * (0.32 * fringe + 0.13 * openings) * (0.28 + 0.72 * thicket);
                    }
                }
                min_normal = 0.578;
            }
            // Recruit young trees in the irregular strip bordering a stand.
            // Keep the exact same competition test and ids as mature trees.
            let clumps = if self.config.glades() {
                let drainage = noise(s ^ 2517, p * 0.018 + Vec2::splat(0.41 * knot));
                let cluster = smooth(0.32, 0.65, drainage) * smooth(0.12, 0.64, thicket);
                cluster * (1. - edge) * (1. - bank) * 0.179
            } else {
                0.
            };
            if self.config.thickets() {
                let cover = self.config.coastal_cover(p, a.h);
                if cover < 1. && u(25) >= cover {
                    continue;
                }
                let light = 1. - 0.68 * edge;
                saplings += edge * light * (0.16 + 0.27 * a.wet) * (0.4 + 0.6 * young);
            }
            let recruit = self.config.woodland()
                && u(6) >= allow * self.config.density
                && u(6)
                    < (allow
                        + clumps
                        + saplings
                        + if self.config.glades() { 0.82 } else { 0.57 } * margin * thicket
                        + if self.config.glades() { 0.375 } else { 0.194 } * bank * young
                        + 0.14 * verge * thicket)
                        * self.config.density;
            if (!recruit && u(6) >= allow * self.config.density)
                || self.normal(p).z < min_normal
                || self.clearings.iter().any(|q| q.distance_squared(p) < 5.4)
                || path < 2.13
            {
                continue;
            }
            if nearby.iter().any(|b| {
                b.rank < candidate.rank
                    && b.at.distance_squared(p) < ((b.radius + candidate.radius) * 0.5).powi(2)
            }) {
                continue;
            }
            // Tree families mix along ecological boundaries, rather than
            // picking a different species independently for every trunk.
            let cool = noise(s ^ 121, p * 0.0058) * 0.53 + noise(s ^ 53, p * 0.021) * 0.219;
            let h_belt = if self.config.highlands() { 73. } else { 0. };
            let fir = smooth(
                207.,
                325.,
                a.h / altitude + cool * 79. + a.rock * 9. - h_belt,
            );
            let light = noise(s ^ 43, p * 0.011) + noise(s ^ 21, p * 0.036) * 0.35;
            let birch = 0.036 + (0.21 + 0.43 * edge) * smooth(0.15, 0.8, light) + 0.16 * bank;
            let kind = if u(7) < fir {
                if u(9) < 0.42 + cool * 0.38 {
                    Species::Fir
                } else {
                    Species::Pine
                }
            } else if self.config.thickets()
                && u(18) < (0.43 * smooth(0.21, 0.69, a.wet) + 0.33 * bank) * (1. - a.rock)
            {
                Species::Alder
            } else if self.config.thickets()
                && u(19) < (0.07 + 0.37 * margin + 0.21 * young) * (1. - a.wet)
            {
                Species::Aspen
            } else if u(8) < birch {
                Species::Birch
            } else {
                Species::Oak
            };
            // Low pioneers tend to clump in the transition band. Sparse older
            // trees out on the grass retain deep, spreading, sunlit crowns.
            let pioneer = (1. - edge).max(margin).max(bank);
            let juvenile = u(12) < 0.098 + 0.43 * pioneer + 0.131 * young;
            let juvenile = juvenile || recruit;
            let age = if recruit {
                0.227 + 0.27 * u(13)
            } else if juvenile {
                0.152 + u(13).powi(2) * 0.384
            } else {
                0.658 + u(13) * 0.457
            };
            let (h, w, r) = match kind {
                Species::Alder => (15.1, 0.268, 0.0142),
                Species::Aspen => (20.8, 0.179, 0.0109),
                Species::Oak => (18.6, 0.326, 0.0168),
                Species::Birch => (17.4, 0.219, 0.0105),
                Species::Fir => (20., 0.19, 0.012),
                _ => (21.7, 0.164, 0.0123),
            };
            // Use candidates on both sides of tile seams. Juvenile growth
            // under the canopy favours a high narrow crown. Freestanding
            // trees occupy lateral space left by weaker neighbours.
            let competition = if self.config.glades() {
                let pressure = nearby
                    .iter()
                    .filter(|n| n.rank < candidate.rank)
                    .map(|n| (1. - n.at.distance_squared(p) / 11.56).max(0.) * n.radius)
                    .sum::<f32>();
                (pressure * 0.34 + 0.37 * edge).min(1.)
            } else {
                0.5
            };
            let height = age
                * h
                * (0.86 + 0.128 * edge + 0.15 * u(14))
                * (1. - 0.45 * a.snow)
                * (1. + 0.188 * (competition - 0.5));
            let width = height
                * w
                * (1. - 0.314 * (competition - 0.5))
                * (0.811 + 0.284 * u(15) + 0.465 * pioneer + if juvenile { 0.146 } else { 0. });
            let radius = height * r * (0.693 + u(16) * 0.628) * (if juvenile { 0.85 } else { 1. });
            trees.push(Object {
                id: uid,
                kind,
                pos: p.extend(a.h),
                height,
                radius,
                width,
                yaw: std::f32::consts::TAU * u(17),
            });
        }
    }
}
