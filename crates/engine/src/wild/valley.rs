//! A temperate valley with broad watershed shoulders, wood margins, grazed
//! meadows and a winding footpath ending at a ford. All distances in metres.
use super::{Channel, Config, Landmark, Sample, hash, relief::noise, smooth, unit};
use crate::{Vec2, Vec3};

fn rotate(v: Vec2) -> Vec2 {
    Vec2::new(0.876 * v.x + 0.482 * v.y, -0.482 * v.x + 0.876 * v.y)
}

impl Config {
    pub(super) fn reach(self, x: f32) -> Channel {
        let seed = self.seed ^ 0x7f329c;
        let size = self.span as f32;
        let s = (size / 4096.).sqrt();
        let p = Vec2::new(x / s, 63.4);
        // Long bends and side channels have different wavelengths. Their
        // amplitudes are bounded so the thalweg is sampled on every grid.
        let y = s
            * (noise(seed ^ 2, p * 0.0026) * 148.
                + noise(seed ^ 34, p * 0.0058) * 48.
                + noise(seed ^ 11, p * 0.0168) * 11.
                + noise(seed ^ 15, p * 0.043) * 2.86
                + noise(seed ^ 78, p * 0.103) * 0.63);
        let upstream = x + size * 0.354;
        let t = upstream.max(0.);
        let phase = unit(hash(seed, 12, 3)) * std::f32::consts::TAU;
        let level = (0.012 * t
            + t * t * (0.0125 / size)
            + 0.155 * ((0.048 * t + phase).sin() - phase.sin()))
            * self.relief;
        let width = (3.72
            + noise(seed ^ 83, p * 0.011) * 1.48
            + noise(seed ^ 51, p * 0.042) * 0.61
            + smooth(116., 0., upstream) * 5.35)
            .max(2.6);
        Channel {
            y,
            half_width: width,
            level,
        }
    }
    fn ford(self) -> Vec2 {
        let x = (0.021 + 0.108 * unit(hash(self.seed, 132, 847))) * self.span as f32;
        Vec2::new(x, self.channel(x).y)
    }
    /// Signed offset allows interpolation through zero on a two-metre grid.
    /// Positive/negative is east/west, independent of the viewing direction.
    pub fn path_crossing(self, y: f32) -> Vec2 {
        let ford = self.ford();
        let d = ford.y - y;
        let s = (self.span as f32 / 4096.).sqrt();
        let bend = (d * 0.055).sin() * 3.9
            + (d * 0.157).sin() * 1.08
            + 0.097 * d
            + 14. * (d * 0.018 / s).sin()
            + 0.58 * (d * 0.38).sin();

        let end = (-d).max(d - 338. * s).max(0.);
        Vec2::new(ford.x + bend, end)
    }
    pub fn path_offset(self, p: Vec2) -> f32 {
        if self.legacy() {
            return 30.;
        }
        let cross = self.path_crossing(p.y);
        Vec2::new(p.x - cross.x, cross.y).length()
    }
    pub(super) fn lowlands(self, p: Vec2, r: Channel) -> Sample {
        let s = self.seed;
        let size = self.span as f32;
        let stretch = (size / 4096.).sqrt();
        let away = (p.y - r.y).abs();
        let bank = away - r.half_width;
        let shore = p.x + size * 0.354;
        let q = p / stretch;
        let warp = Vec2::new(
            noise(s ^ 71, q * 0.00271),
            noise(s ^ 53, rotate(q) * 0.00293),
        );
        let m = q + warp * 82.;
        let section = (p.y - r.y) / stretch;
        let floodplain = section.abs();
        // Blend away from the actual bank towards the broad catchment
        // rather than copying all the small meanders into the hill contours.
        let macro_y = (q.y - noise(s ^ 0x7f329c ^ 2, Vec2::new(q.x, 63.4) * 0.0026) * 148.).abs();
        let outer = floodplain + (macro_y - floodplain) * smooth(40., 348., floodplain);
        let ford_x = (0.021 + 0.108 * unit(hash(s, 132, 847))) * size;
        // Don't carry the bends of the rivulet up every face. The valley
        // floor picks up the foothills over three successively broader bands.
        let reach = Vec2::new(q.x, 63.4);
        let secondary = noise(s ^ 0x7f329c ^ 2, reach * 0.0026) * 148.
            + noise(s ^ 0x7f329c ^ 34, reach * 0.0058) * 48.;
        let terrace_d = (q.y - secondary).abs();
        let lower = floodplain + (terrace_d - floodplain) * smooth(11., 95., floodplain);
        let divide = lower + (macro_y - lower) * smooth(86., 307., lower);
        let shape = super::highlands::Hillside {
            seed: s,
            q,
            warped: m,
            along: (p.x - ford_x) / stretch,
            ford_to_pass: 0.155 * size / stretch,
            section,
            outer: divide,
        };
        let basement =
            0.46 * noise(s ^ 4, rotate(m) * 0.00121) + 0.54 * noise(s ^ 229, m * 0.00183);
        let spurs = 1. - noise(s ^ 169, rotate(m) * 0.00268).abs();
        let hilltop = smooth(77., 602., outer + 61. * noise(s ^ 120, m * 0.003));
        let spine = smooth(126., 1710., outer + q.x.max(0.) * 0.17);
        let massif = (63. + 50. * basement + 37. * spurs.powi(2)) * hilltop
            + (113. + 87. * basement + 69. * spurs.powi(2)) * spine;
        let roll = noise(s ^ 39, m * 0.00454) * 16.4 + noise(s ^ 27, rotate(m) * 0.0105) * 4.3;
        let ledge = noise(s ^ 123, m * 0.00549)
            + 0.36 * noise(s ^ 158, rotate(m) * 0.0167)
            + 0.139 * noise(s ^ 12, p * 0.091);
        let outcrop = smooth(0.73, 1.08, ledge + 0.16 * spine);
        let near = bank.max(0.) / stretch;
        let bank_grit = noise(s ^ 75, rotate(p) * 0.073) * 0.364 + noise(s ^ 73, p * 0.19) * 0.116;
        let toe = smooth(3.5, 91., near);
        let rise =
            (12. + roll * 0.53 + 0.068 * outer.min(363.) + massif + outcrop * (5. + 11. * spine))
                * toe;
        let detail = noise(s ^ 101, rotate(m) * 0.0247) * 1.71 + noise(s ^ 94, p * 0.0531) * 0.35;
        let flank = if !self.highlands() {
            (rise + toe * (detail + roll * 0.47 * hilltop)).max(0.11)
        } else {
            shape.height(near, outcrop, roll, detail)
        };
        let bank_h = 0.086 * bank + 0.053 + bank_grit * 0.33;
        let plain = r.level
            + bank_h
            + (0.76 + flank * self.relief * stretch - bank_h) * smooth(1., 13., bank)
            + bank_grit * smooth(0.5, 12., bank);
        let waves =
            warp.x * 61. + noise(s ^ 105, p * 0.011) * 14. + noise(s ^ 111, p * 0.033) * 2.7;
        let coast = shore + waves * smooth(6., 90., away);
        let apron = (coast * 0.054 + bank_grit * 0.31 + 0.225 * noise(s ^ 9, p * 0.04)).max(-23.);
        let base = apron + (plain - apron) * smooth(25., 139., coast);
        let cut = 0.449 + 0.197 * noise(s ^ 13, p * 0.047) + 0.28 * smooth(75., 0., shore);
        let floor = r.level - (cut - bank_grit * 0.22).max(0.33);
        let h = base.min(floor + (base - floor) * smooth(-r.half_width * 0.59, 1.97, bank));
        let water = r.level * (1. - smooth(10., 70., bank) * smooth(122., 50., shore));
        let elevation = h / (self.relief * stretch);
        let wet = (smooth(2.7, -0.13, h - water) * 0.72
            + 0.248
            + 0.205 * noise(s ^ 77, p * 0.014)
            + 0.111 * noise(s ^ 99, m * 0.004))
        .clamp(0., 1.);

        // A stand has a continuous interior, a short uneven transition,
        // and open gaps on the sunnier valley shoulder. Soil wetness also
        // favours little runs of willows and birches beside the channel.
        let drift = rotate(m + Vec2::splat(18. * noise(s ^ 29, q * 0.013)));
        let edge = 0.052 * noise(s ^ 177, p * 0.075) + 0.088 * noise(s ^ 89, drift * 0.025);
        let pasture = noise(s ^ 1013, drift * Vec2::new(0.00271, 0.00418)) * 0.72
            + noise(s ^ 2944, m * 0.0061) * 0.246
            + edge;
        let side = if section < 0. { 1. } else { 0. };
        let bankline =
            (0.08 + 0.37 * noise(s ^ 828, m * 0.012)) * (1. - smooth(12., 61., floodplain));
        let strip = smooth(8., 45., floodplain) * (1. - smooth(124., 332., floodplain));
        let farmland = (0.2 + 0.27 * side) * strip;
        let clearing = (1. - smooth(41., 226., (p.x - ford_x).abs() / stretch))
            * side
            * (1. - smooth(105., 268., floodplain));
        let approach = 1. - smooth(81., 221., (p.x - ford_x).abs() / stretch);
        // The coppice follows the opposite scarp but leaves a grassy bench
        // above the water. Give the boundary a different scale from the channel.
        let terrace = section + 5.3 * noise(s ^ 7, q * 0.022) + 2.2 * noise(s ^ 140, q * 0.076);
        let scarp = approach * smooth(14., 26., terrace) * (1. - smooth(79., 181., section));
        let growth = 0.116 + pasture + bankline - farmland + 0.154 * hilltop + 0.15 * spine
            - 1.22 * clearing
            + 0.859 * scarp
            - 0.85 * smooth(19., 9., terrace.abs()) * approach;
        let (growth, tree_limit, snow) = if !self.highlands() {
            (
                growth,
                smooth(284., 358., elevation),
                smooth(323., 388., elevation + 14. * ledge),
            )
        } else {
            (
                shape.cover(pasture, growth, terrace),
                smooth(369., 439., elevation),
                smooth(404., 467., elevation + 14. * ledge),
            )
        };
        let canopy = smooth(-0.15, 0.124, growth)
            * smooth(0.83, 6.1, bank)
            * smooth(2.1, 6.1, h)
            * (1. - tree_limit)
            * (1. - 0.87 * outcrop);
        let rock = outcrop * smooth(6., 29., bank) * smooth(1.7, 6., h);
        Sample {
            h,
            water,
            canopy,
            wet,
            snow,
            rock,
        }
    }
}

impl Config {
    pub(super) fn crossing_view(self, mark: Landmark) -> Option<(Vec3, f32, f32)> {
        let ford = self.ford();
        if self.highlands() {
            return self.highland_view(mark, ford);
        }
        let size = self.span as f32;
        let s = (size / 4096.).sqrt();
        let (anchor, reach, dir, pitch) = match mark {
            Landmark::Forest => (
                Vec2::new(-0.027 * size, self.channel(-0.027 * size).y + 148. * s),
                248. * s,
                26.,
                8.,
            ),
            Landmark::Meadow => (ford + Vec2::new(-53., -137.) * s, 82. * s, 124., 0.),
            Landmark::Ridge => (ford + Vec2::new(-68., 448.) * s, 237. * s, -67., 9.),
            Landmark::Vista => {
                let x = ford.x - 0.155 * size;
                let p = Vec2::new(x, self.channel(x).y - 134. * s);
                let h = self.at(p).h.max(self.channel(x).level + 22. * s) + 69. * s;
                return Some((p.extend(h), 12., 14.));
            }
            Landmark::Trail => (ford - Vec2::Y * 67. * s, 27. * s, 96., 19.),
            Landmark::Field => (ford + Vec2::new(47., -38.) * s, 63. * s, 7., -4.),
            _ => return None,
        };
        let mut best = (f32::NEG_INFINITY, Vec3::ZERO, dir);
        for i in 0..192 {
            let u = i as f32 / 192.;
            let mut p = anchor + Vec2::from_angle(i as f32 * 2.399963) * (u.sqrt() * reach);
            let mut yaw = dir;
            if mark == Landmark::Trail {
                p.x = self.path_crossing(p.y).x;
                let ahead = self.path_crossing(p.y + 11.);
                yaw = (ahead.x - p.x).atan2(11.).to_degrees();
                yaw = 90. - yaw * 0.68;
            }
            if p.abs().max_element() > size * 0.5 - 6. {
                continue;
            }
            let (a, slope) = self.on_grid(p);
            if a.h - a.water < 0.31 || slope > 0.507 {
                continue;
            }
            let heading = Vec2::from_angle(yaw.to_radians());
            let mut score = match mark {
                Landmark::Forest => {
                    4.25 * a.canopy
                        - 2.5 * smooth(8., 1., a.h - a.water)
                        - ((a.h - a.water) - 19. * s).abs() * 0.039
                        - 3. * slope
                        + 0.9 * self.at(p + heading * 16.).canopy
                }
                Landmark::Meadow | Landmark::Field | Landmark::Ridge => {
                    let (descent, length) = match mark {
                        Landmark::Field => (-0.021, 42.),
                        Landmark::Ridge => (0.291, 127.),
                        _ => (0.147, 65.),
                    };
                    let at = |d| self.at(p + heading * d);
                    let vision = at(length * s);
                    let air = (a.h - vision.h) / (length * s);
                    let d = at(11.);
                    let b = at(27.);
                    let openness = 3. * a.canopy + 2. * d.canopy + b.canopy;
                    let corridor = if mark == Landmark::Field {
                        (a.h - a.water - 1.6).abs() * 0.25
                    } else {
                        0.
                    };
                    -openness
                        - (air - descent).abs() * 5.6
                        - corridor
                        - 0.6 * slope
                        - ((a.h - d.h) / 11. - descent).abs() * 1.34
                }
                _ => -slope * 0.93 - 0.9 * a.canopy,
            };
            score -= 2.34 * a.rock + a.snow * 3. + u * 0.51;
            if score > best.0 {
                best = (score, p.extend(a.h + 0.07), yaw);
            }
        }
        best.0.is_finite().then_some((best.1, best.2, pitch))
    }
}
