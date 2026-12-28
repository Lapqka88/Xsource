//! Cross sections of the headwater hills. Distances here are in metres
//! on a 4 km catchment. Width and altitude scale together on other maps.
//! River level, bed, tidal apron and wetness still come from valley.rs.
use super::{Config, Landmark, relief::noise, smooth};
use crate::{Vec2, Vec3};

pub(super) struct Hillside {
    pub seed: u32,
    pub q: Vec2,
    pub warped: Vec2,
    /// Eastward from the ford. Positive values are upstream.
    pub along: f32,
    pub ford_to_pass: f32,
    /// Positive on the north bank, negative on the south bank.
    pub section: f32,
    /// Distance from a progressively smoothed stretch of the channel.
    pub outer: f32,
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn ridge(x: f32) -> f32 {
    (1. - (x * x + 0.0081).sqrt()).max(0.)
}

impl Hillside {
    /// Attenuate the spurs before the valley opens out at the ford.
    fn spur(&self) -> f32 {
        let x = self.along + self.ford_to_pass;
        let width = self.ford_to_pass.min(576.);
        let bend = noise(self.seed ^ 4231, self.warped * 0.0031);
        let shoulder = 0.96 + 0.23 * bend;
        smooth(-0.74, -0.19, x / width) * smooth(0.94, 0.22, x / width) * shoulder
    }

    fn plain(&self) -> f32 {
        let edge = 146. + 55. * noise(self.seed ^ 830, self.warped * 0.0024);
        smooth(39., 232., self.along)
            * smooth(732., 448., self.along)
            * smooth(edge + 123., edge - 24., self.outer)
    }

    pub fn height(&self, bank: f32, ledge: f32, roll: f32, detail: f32) -> f32 {
        let s = self.seed;
        let q = self.q;
        let m = self.warped;
        let fold = noise(
            s ^ 0x116c,
            Vec2::new(0.92 * m.x + 0.39 * m.y, -0.39 * m.x + 0.92 * m.y) * 0.00219,
        );
        let broad = noise(s ^ 0x8a32, m * 0.00171);
        let headwater = smooth(279., 1240., self.along);
        let radius = self.outer * (1. + 0.136 * headwater);
        let shoulder = smooth(107., 594., radius + 74. * broad + 32. * fold);
        let range = smooth(301., 1832., radius + 196. * broad + 0.14 * q.x.max(0.));
        let corrie = noise(s ^ 405, m * 0.0037);
        let fluting = ridge(noise(s ^ 0x66c, m * 0.00638));
        let high = (94. + 78. * ridge(fold) + 52. * broad + 30. * corrie) * shoulder
            + (131. + 63. * broad + 77. * ridge(corrie * 0.52 + fold * 0.48)) * range;
        // A rounded V cuts through the front range. The transverse limit
        // keeps the saddle between these spurs and the next ridge visible.
        let toe = (self.outer - 4.5).max(0.);
        let toe = toe * toe / (toe + 13.);
        let radius = 218. + 29. * broad;
        let profile = toe / (1. + (toe / radius).powi(2)).sqrt();
        let buttress = (0.672 + 0.071 * fold + 0.09 * corrie)
            * self.spur()
            * profile
            * smooth(519., 169., self.outer);
        let lower = (0.124 + 0.045 * fold) * profile + 5.2 * smooth(3., 59., bank);
        let bench = smooth(219., 66., self.along.abs()) * smooth(285., 96., self.outer);
        let climb = smooth(4., 81., bank) * if self.section > 0. { 11. } else { 14.3 };
        // Keep the low rolling ranges visible behind the wooded foothills.
        // Only a corner of the watershed reaches the alpine belt.
        let alpine = smooth(
            0.61,
            1.16,
            (q.y * 0.72 + q.x * 0.53) / 1740. + broad * 0.138,
        );
        let rise = mix(
            0.57 - 0.21 * smooth(-246., 615., self.along + 146. * broad),
            1.02,
            alpine,
        );
        let face = lower + bench * climb + buttress + high * rise;
        let pasture = 0.027 * profile + 1.83 * smooth(2., 71., bank);
        let base = mix(face, pasture, self.plain());
        let weathering = (0.15 + 0.53 * shoulder + 0.36 * range) * roll
            + ledge * (6. + 8.7 * range)
            + 13.4 * (fluting - 0.51) * shoulder
            + detail;
        // Preserve the shallow hydraulic bed along the whole channel.
        let more = smooth(1.7, 27., bank);
        (base * smooth(0.6, 9.5, bank) + weathering * more).max(0.11)
    }

    pub fn cover(&self, pasture: f32, base: f32, terrace: f32) -> f32 {
        let s = self.seed;
        let m = self.warped;
        let d = self.outer;
        let weave = noise(s ^ 0x58ab, m * 0.0071);
        let border = noise(s ^ 0x3817, self.q * 0.0311);
        let higher = smooth(136., 330., d);
        let timber = 0.204 + 0.824 * pasture + 0.219 * weave + 0.067 * border;
        let mut growth = mix(base, timber, higher);
        let pass = smooth(0.126, 0.71, self.spur());
        let valley_side = if self.section > 0. {
            let contour = d + 43. * weave + 22. * pasture + 7.3 * border;
            let crest = 185. + 83. * noise(s ^ 0x4711, m * 0.0034);
            let open = smooth(1.5, 24., d + 8. * weave) * smooth(crest + 19., crest - 17., contour);
            timber - open * 1.13
        } else {
            timber + 0.257 + 0.17 * weave
        };
        growth = mix(growth, valley_side, pass);
        // Keep an irregular ribbon of open turf along the brook. On the
        // far bank young trees take over higher up the scarp.
        let landing = smooth(186., 71., self.along.abs());
        if self.section >= 0. {
            let lip = smooth(19., 32., terrace + 4. * weave);
            let scarp = mix(-0.51, 0.53, lip) + 0.231 * pasture;
            growth = mix(growth, scarp, landing * smooth(173., 86., d));
        } else {
            growth = mix(
                growth,
                -0.448 + 0.279 * pasture,
                landing * smooth(257., 133., d),
            );
        }
        // A broken fringe between two pastures. Give it a different aspect
        // from the channel instead of growing trees parallel to the river.
        let copse = self.section + 0.14 * self.along + 27. * weave + 21. * pasture;
        let edge = smooth(12., 46., copse)
            * smooth(136., 87., copse)
            * smooth(92., 227., self.along)
            * smooth(550., 318., self.along);
        let grazed = -0.517 + pasture * 0.64 + 0.16 * weave + 1.214 * edge;
        mix(growth, grazed, self.plain())
    }
}

impl Config {
    pub(super) fn highland_view(self, mark: Landmark, ford: Vec2) -> Option<(Vec3, f32, f32)> {
        let span = self.span as f32;
        let s = (span / 4096.).sqrt();
        let divide = ford.x - span * 0.155;
        let along = |x: f32, offset: f32| Vec2::new(x, self.channel(x).y + offset * s);
        let (anchor, reach, dir, pitch) = match mark {
            Landmark::Forest => (along(ford.x - 71. * s, 51.), 149., 32., 7.),
            Landmark::Meadow => (along(ford.x + 286. * s, -131.), 128., 72., -4.),
            Landmark::Ridge => (along(divide + 82. * s, 169.), 94., -15., 4.),
            Landmark::Vista => {
                // Choose a safe landing site below the aerial bookmark. Sample
                // the interpolated terrain, including the normal that the
                // controller will encounter on returning from flight.
                let origin = divide - 126. * s;
                let d = if self.span <= 2048 { 0.45 } else { 0.9 };
                let mut landing = None;
                for i in 0..96 {
                    let x = origin + (i as f32 * 2.4).sin() * (i as f32 * 0.49) * s;
                    let here = self.channel(x);
                    let offset = 27. * s + (i as f32 * 1.857).sin() * i as f32 * 0.354 * s;
                    let q = Vec2::new(x, here.y + offset.max(here.half_width + 3.1));
                    let (a, t) = self.on_grid(q);
                    if t > 0.929 || a.h - a.water < 0.18 {
                        continue;
                    }
                    let dh = |v: Vec2| self.on_grid(q + v * d).0.h - self.on_grid(q - v * d).0.h;
                    if Vec2::new(dh(Vec2::X), dh(Vec2::Y)).length() < 1.98 * d {
                        landing = Some((q, here));
                        break;
                    }
                }
                let (p, here) = landing?;
                let x = p.x;
                let ahead = self.channel(x + 254. * s);
                let dir = (ahead.y - p.y).atan2(254. * s).to_degrees() * 0.82;
                let h = (here.level + 165. * s * self.relief).max(self.at(p).h + 64. * s);
                return Some((p.extend(h), dir, 14.5));
            }
            Landmark::Trail => (ford - Vec2::Y * 58. * s, 17., 90., 24.),
            Landmark::Field => (along(ford.x + 279. * s, -81.), 95., -7., -11.),
            _ => return None,
        };
        let (dir, pitch) = if self.glades() {
            match mark {
                Landmark::Meadow => (-38., -5.),
                Landmark::Forest => (-7., 10.),
                _ => (dir, pitch),
            }
        } else {
            (dir, pitch)
        };
        let mut best = (f32::NEG_INFINITY, Vec3::ZERO, dir);
        let count = if mark == Landmark::Trail { 38 } else { 162 };
        for i in 0..count {
            let u = i as f32 / count as f32;
            let turn = i as f32 * 2.399963;
            let mut p = anchor + Vec2::from_angle(turn) * (u.sqrt() * reach * s);
            let mut yaw = dir
                + if i == 0 {
                    0.
                } else {
                    24. * (turn * 0.71).sin()
                };
            if mark == Landmark::Trail {
                p.x = self.path_crossing(p.y).x;
                let to = self.path_crossing(p.y + 16. * s);
                yaw = 90. - 0.71 * (to.x - p.x).atan2(16. * s).to_degrees();
            }
            if p.abs().max_element() > span * 0.5 - 8. {
                continue;
            }
            let (a, slope) = self.on_grid(p);
            if a.h - a.water < 0.41 || slope > 0.62 {
                continue;
            }
            let heading = Vec2::from_angle(yaw.to_radians());
            let left = Vec2::new(-heading.y, heading.x);
            let eye = |d: f32, offset: f32| self.at(p + heading * d + left * offset);
            let fore = eye(12., 0.);
            let dh = (a.h - fore.h) / 12.;
            let mut score = match mark {
                Landmark::Forest => {
                    let far = eye(35., 0.);
                    let surround = eye(8., 14.).canopy + eye(8., -14.).canopy;
                    let level =
                        (slope * 1.65 + 2.5 * dh.abs() + 0.071 * (a.h - far.h - 1.).abs()).min(4.);
                    let window = 1. - (far.canopy - 0.5).abs();
                    2.7 * a.canopy + 1.16 * surround + 0.85 * fore.canopy + window
                        - level
                        - 2.86 * smooth(7., 1., a.h - a.water)
                }
                Landmark::Trail => {
                    let dist = (ford.y - p.y) / s;
                    let angle = ((a.h + 1.6 - self.channel(ford.x).level) / (ford - p).length())
                        .atan()
                        .to_degrees();
                    -0.035 * (dist - 58.).abs()
                        - 1.42 * (dh - 0.39).abs()
                        - 0.089 * (angle - 21.).abs()
                        - 2.35 * a.canopy
                }
                Landmark::Ridge | Landmark::Meadow | Landmark::Field => {
                    let middle = eye(39. * s, 0.);
                    let line = eye(100. * s, 0.);
                    let beyond = eye(208. * s, 0.);
                    let deep = eye(411. * s, 0.);
                    let broad = eye(57. * s, 33. * s).canopy + eye(57. * s, -33. * s).canopy;
                    let open =
                        4. * a.canopy + 2.2 * fore.canopy + 1.8 * middle.canopy + 0.68 * broad;
                    let grade = (a.h - middle.h) / (39. * s);
                    let edge = (a.h - line.h) / (100. * s);
                    let distant = (deep.h - a.h) / (411. * s);
                    let target = match mark {
                        Landmark::Ridge => {
                            let height = (a.h - a.water) / s;
                            let descent = (a.h - beyond.h) / (208. * s);
                            let fringe = eye(26. * s, -24. * s).canopy;
                            0.81 * fringe + 0.831 * smooth(56., 134., height)
                                - 3.2 * (grade - 0.268).abs()
                                - 1.6 * (dh - 0.19).abs()
                                - 2.3 * (descent - 0.464).abs()
                                - 3.6 * (distant + 0.07).abs()
                        }
                        Landmark::Field => {
                            let valley = (a.h - a.water) / s;
                            -1.48 * line.canopy
                                - 0.56 * beyond.canopy
                                - 4.3 * (grade + 0.011).abs()
                                - 4.8 * edge.abs()
                                - 2.8 * (distant - 0.095).abs()
                                - 0.064 * (valley - 3.1).abs()
                        }
                        _ => {
                            let fringe = 0.64 * line.canopy + 0.88 * beyond.canopy;
                            fringe
                                - 5.3 * (edge - 0.102).abs()
                                - 3.7 * (grade - 0.097).abs()
                                - 1.74 * (dh - 0.052).abs()
                                - 3.1 * (distant - 0.057).abs()
                        }
                    };
                    target - open - 0.44 * slope
                }
                _ => unreachable!(),
            };
            if self.glades() && mark == Landmark::Forest {
                // Prefer a walkable forest interior with a gap in the
                // direction of incoming light, including part of its rim.
                let sun = Vec2::from_angle(-68_f32.to_radians());
                let gap = |d: f32, o: f32| self.opening(p + heading * d + left * o + sun * 12.7);
                let shade = self.opening(p);
                score += 1.38 * gap(3., -1.) + 0.835 * gap(8., 2.)
                    - 0.76 * gap(12., -2.)
                    - 0.94 * shade
                    - 0.43 * self.opening(p + heading * 13.);
            }
            if self.glades() && mark == Landmark::Meadow {
                // A meadow reads as open when light can reach the ground
                // and the line of sight crosses more than one wooded ridge.
                let skyline = |off: f32| {
                    let mut high: f32 = -1.;
                    for d in [124., 240., 420., 710., 950., 1370.] {
                        let q = eye(d * s, off * d * s);
                        high = high.max((q.h + q.canopy * 13. - a.h) / (d * s));
                    }
                    high
                };
                let middle = skyline(0.);
                let sides = skyline(-0.57).max(skyline(0.57));
                score -= 4.1 * (middle - 0.069).abs() + 2.87 * (sides - 0.155).abs();
                score +=
                    0.83 * eye(136. * s, -54. * s).canopy + 0.68 * eye(126. * s, 67. * s).canopy;
            }
            score -= 2.54 * a.rock + a.snow * 4. + u * 0.38;
            if score > best.0 {
                best = (score, p.extend(a.h + 0.07), yaw);
            }
        }
        best.0.is_finite().then_some((best.1, best.2, pitch))
    }
}

/// Terrain seen beyond the playable square. Continue the same ridges and
/// estuary into a belt of higher, more distant mountains. It has no bodies.
impl Config {
    pub fn horizon(self, p: Vec2, gap: f32) -> (f32, f32) {
        let a = self.at(p);
        let t = smooth(172., 2318., gap);
        let q = p / (self.span as f32 / 4096.).sqrt();
        let delta = noise(self.seed ^ 0x226, q * 0.00118);
        let ridge = ridge(noise(
            self.seed ^ 0x71e,
            q * 0.00181 + Vec2::new(0.52, 0.334) * delta,
        ));
        let rock = noise(self.seed ^ 0x19a, q * 0.00419);
        let altitude = 227. + 167. * delta + ridge * 157. + rock * 45.;
        let coast = smooth(-120., 334., p.x + self.span as f32 * 0.354);
        let rise = coast * t * altitude * self.relief;
        let cover = mix(a.canopy, (0.813 + rock * 0.4).clamp(0., 1.), t);
        (a.h.max(a.water) + rise, cover)
    }
}
