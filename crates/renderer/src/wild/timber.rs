//! Shared, full-height mature tree meshes. The packed radial offset lets
//! every instance keep its own trunk girth separately from its crown span.
//! Build in reference metres so a shoot stays small on the tall forms.
use super::{mesh::Vertex, sprigs::LEAF};
use glam::{Vec2, Vec3};
use std::f32::consts::TAU;
use xsource::wild::{
    Species,
    growth::{Architecture, Joint},
    hash, unit,
};

struct Grow<'a> {
    points: &'a mut Vec<Vertex>,
    indices: &'a mut Vec<u32>,
    lod: usize,
    span: Vec3,
    girth: f32,
    bark: u32,
    shoot: u32,
    family: u32,
    phase: f32,
}
impl Grow<'_> {
    fn connect(&mut self, a: u32, b: u32, c: u32, d: u32) {
        self.indices.extend_from_slice(&[a, c, b, b, c, d])
    }
    fn wood(&mut self, line: &[Joint], sides: usize, trunk: bool) {
        let ring = sides as u32 + 1;
        let mut v = self.phase;
        let mut tangent = Vec3::ZERO;
        let mut axis = Vec3::ZERO;
        for (k, joint) in line.iter().enumerate() {
            let prev = line[k.saturating_sub(1)];
            let next = line[(k + 1).min(line.len() - 1)];
            let center = joint.at * self.span;
            let unit = ((next.at - prev.at) * self.span).normalize_or_zero();
            if k == 0 {
                tangent = if unit.z.abs() > 0.86 {
                    Vec3::Y.cross(unit)
                } else {
                    Vec3::Z.cross(unit)
                }
                .normalize();
            } else {
                tangent = (tangent - unit * tangent.dot(unit)).normalize_or_zero();
            }
            if tangent.length_squared() < 0.5 {
                tangent = unit.any_orthonormal_vector();
            }
            let second = unit.cross(tangent);
            let slope = (prev.radius - next.radius) * self.girth
                / ((next.at - prev.at) * self.span).length().max(0.01);
            if k > 0 {
                v -= center.distance(prev.at * self.span) * 0.607;
            }
            let start = self.points.len() as u32;
            let flare = (1. - joint.at.z * 19.).clamp(0., 1.);
            for i in 0..=sides {
                let t = i as f32 / sides as f32;
                let angle = TAU * t;
                let radial = tangent * angle.cos() + second * angle.sin();
                let mut n = radial + unit * slope;
                let mut amount = joint.radius;
                if trunk {
                    let a = angle * 5. + self.phase * 7. + joint.at.z * 5.;
                    let b = angle * 3. - joint.at.z * 7.;
                    let c = angle * 11. + self.phase * 22. + joint.at.z * 23.;
                    let x = 0.034 + 0.138 * flare;
                    amount *= 1. + x * a.cos() + 0.048 * b.sin() + 0.017 * c.sin();
                    n += unit.cross(radial)
                        * (x * 3.1 * a.sin() - 0.093 * b.cos() - 0.128 * c.cos());
                }
                let radius = radial * amount;
                let p = joint.at + radius * self.girth / self.span;
                let u = if trunk {
                    t
                } else {
                    t * line[0].radius.max(0.07)
                };
                self.points.push(Vertex::from_parts(
                    p,
                    self.bark,
                    Vec2::new(u + self.phase * 0.17, v),
                    (n * self.span).normalize(),
                    radius,
                ));
                if k > 0 && i < sides {
                    let a = start + i as u32;
                    self.connect(a - ring, a - ring + 1, a, a + 1);
                }
            }
            axis = unit;
        }
        // Close exposed branch tips, including broken stubs below the crown.
        if self.lod == 0
            && let Some(last) = line.last()
        {
            let end = self.points.len() as u32;
            self.points.push(Vertex::from_parts(
                last.at,
                self.bark,
                Vec2::splat(0.31),
                (axis * self.span).normalize(),
                Vec3::ZERO,
            ));
            for i in 0..sides as u32 {
                self.indices
                    .extend_from_slice(&[end, end - ring + i, end - ring + i + 1]);
            }
        }
    }
    fn spray(&mut self, base: Vec3, tip: Vec3, turn: f32, layer: u32) {
        let ray = tip - base;
        let len = ray.length();
        let outward = ray.normalize_or_zero();
        if len < 0.03 {
            return;
        }
        let side = outward.any_orthonormal_vector();
        let lateral = (side * turn.cos() + outward.cross(side) * turn.sin()).normalize();
        let up = lateral.cross(outward);
        let width = if self.family == 2 {
            0.411
        } else {
            0.52 + 0.12 * (turn * 2.7).sin()
        };
        let weight = if self.lod == 0 { 0.162 } else { 0. };
        let half = lateral * len * width;
        let mid = self.lod == 0;
        let folds = if mid { 2 } else { 1 };
        let first = self.points.len() as u32;
        // A non-planar fold and outward normals let neighbouring shoots read
        // as part of one crown. The leaf texture supplies the finer normals.
        let dome = (tip - Vec3::Z * self.span.z * 0.656).normalize_or_zero();
        for row in 0..=folds {
            let u = row as f32 / folds as f32;
            let skew = (u - 0.5) * 2.;
            for k in 0..2 {
                let along = k as f32;
                let p = base.lerp(tip, along)
                    + half * skew
                    + up * (skew.abs() * len * weight * (0.78 + 0.22 * along));
                let normal = (dome * 0.558
                    + outward * 0.604
                    + lateral * skew * 0.66
                    + Vec3::Z * 0.176
                    + up * 0.21)
                    .normalize_or_zero();
                let uv = Vec2::new(if turn > TAU * 0.5 { 1. - u } else { u }, 1. - along);
                self.points.push(Vertex::from_parts(
                    p / self.span,
                    LEAF + layer,
                    uv,
                    (normal * self.span).normalize_or_zero(),
                    Vec3::ZERO,
                ));
            }
        }
        for f in 0..folds {
            let a = first + 2 * f;
            self.connect(a, a + 1, a + 2, a + 3);
        }
    }
    fn lobe(&mut self, arm: &[Joint], seed: u32) {
        let r = |index| unit(hash(seed, 121, index));
        let needle = self.family == 2;
        let birch = self.family == 1;
        let n = if needle {
            [6, 3, 1][self.lod]
        } else {
            [10, 7, 5][self.lod]
        };
        let direction = (arm[4].at - arm[0].at).truncate().normalize_or_zero();
        let scale = self.span.x;
        for i in 0..n {
            let f = (i as f32 + 0.64 * r(31 + i)) / n as f32;
            let first = if needle {
                0.1
            } else if arm[0].radius > 0.63 {
                0.453
            } else {
                0.377
            };
            let source = first + (0.981 - first) * f;
            let j = (source * 4.) as usize;
            let a = arm[j];
            let b = arm[j + 1];
            let u = source * 4. - j as f32;
            let start = a.at.lerp(b.at, u) * self.span;
            let side = if i % 2 == 0 { 1. } else { -1. };
            let splay = side * (0.49 + 1.261 * r(i + 80)) * (1. - 0.49 * f);
            let dir = Vec2::from_angle(splay).rotate(direction);
            let branch_span = if needle {
                0.137 + 0.146 * r(i + 91)
            } else if self.lod == 2 {
                0.218 + 0.154 * r(i + 91)
            } else {
                0.152 + 0.181 * r(i + 91)
            };
            let offset = if needle {
                -0.024 + 0.042 * r(i + 108)
            } else {
                // Alternate pendulous shoots and strong ascending forks through the
                // crown. Restrict leaders near the top to avoid clipping.
                let tilt = if birch { -0.098 } else { -0.059 };
                (0.202 * r(i + 108) + tilt).clamp(
                    -start.z / self.span.z * 0.47,
                    (0.952 - start.z / self.span.z).max(0.) * 0.68,
                )
            };
            let mid = start + (dir * branch_span * scale).extend(offset * self.span.z);
            let end = start.lerp(mid, 1.24) + Vec3::Z * (0.27 * r(i + 140));
            if self.lod == 0 && !needle {
                let rad = a.radius * 0.428;
                let knots = [
                    Joint {
                        at: start / self.span,
                        radius: rad,
                    },
                    Joint {
                        at: (start.lerp(mid, 0.54) + Vec3::Z * (0.21 * r(i + 163))) / self.span,
                        radius: rad * 0.587,
                    },
                    Joint {
                        at: end / self.span,
                        radius: 0.014,
                    },
                ];
                self.wood(&knots, 4, false);
            }
            let sprays = if needle {
                [5, 3, 3][self.lod]
            } else {
                [12, 6, 3][self.lod]
            };
            for k in 0..sprays {
                let f2 = 0.047
                    + 0.953 * ((k as f32 + 0.73 * r(211 + i * 40 + k)) / sprays as f32).sqrt();
                let g = |index| unit(hash(seed ^ (i as u32 * 719), k, index));
                let fan = (if k % 2 == 0 { 1. } else { -1. }) * (0.26 + 1.74 * g(11));
                let angle = Vec2::from_angle(fan).rotate(dir);
                let mut pitch = if needle {
                    g(13) * 0.92 - 0.45
                } else if birch {
                    g(13) * 1.54 - 1.045
                } else {
                    g(13) * 1.95 - 0.76
                };
                if arm[4].at.z > 0.83 {
                    pitch = pitch.min(0.426);
                }
                let aim = (angle * pitch.cos()).extend(pitch.sin());
                let length = if needle {
                    [0.655, 1.04, 1.8][self.lod]
                } else if birch {
                    [0.693, 0.94, 1.44][self.lod]
                } else {
                    [0.952, 1.256, 1.835][self.lod]
                };
                let reach = length
                    * (0.743 + 0.37 * g(15))
                    * if needle {
                        (1. - 0.53 * arm[4].at.z).max(0.46)
                    } else {
                        1.
                    };
                let pos = start.lerp(end, f2);
                let layer = self.family * 4
                    + if needle {
                        (g(17) * 4.) as u32
                    } else {
                        self.shoot
                    }
                    + if self.lod > 0 { 12 } else { 0 };
                let bend = if self.lod == 2 { 0.218 } else { 0.086 };
                self.spray(
                    pos - aim * reach * bend,
                    pos + aim * reach * (1. - bend),
                    TAU * g(19),
                    layer,
                );
            }
        }
    }
}
pub(super) fn grow(
    points: &mut Vec<Vertex>,
    indices: &mut Vec<u32>,
    plan: &Architecture,
    lod: usize,
) {
    let (width, height, girth, family) = match plan.species {
        Species::Oak => (4.75, 15., 0.249, 0),
        Species::Birch => (2.86, 14., 0.162, 1),
        Species::Fir => (3.11, 18., 0.211, 2),
        _ => (3.42, 20., 0.237, 2),
    };
    let r = |i| unit(hash(plan.seed, 71, i));
    let mut mesh = Grow {
        points,
        indices,
        lod,
        span: Vec3::new(width, width, height),
        girth,
        // Every shoot on one tree comes from the same species.
        shoot: (plan.seed >> 7) % 4,
        bark: match family {
            0 => [6, 512 + 30, 512 + 31, 512 + 28][(plan.seed as usize >> 7) % 4],
            1 => [512 + 29, 512 + 29, 512 + 31, 512 + 29][(plan.seed as usize >> 7) % 4],
            _ => 18,
        },
        family,
        phase: r(3) * TAU,
    };
    let leader = |keys: &[usize]| keys.iter().map(|&i| plan.leader[i]).collect::<Vec<_>>();
    match lod {
        0 => mesh.wood(&plan.leader, 23, true),
        1 => mesh.wood(&leader(&[0, 2, 4, 6, 8, 10, 12, 14, 16, 18]), 11, true),
        _ => mesh.wood(&leader(&[0, 4, 9, 13, 16, 18]), 6, true),
    }
    if lod < 2 {
        // Buttresses taper into the soil instead of a visible cone.
        let fingers = if family == 1 { 4 } else { 6 };
        for i in 0..fingers {
            let dir = Vec2::from_angle((TAU / fingers as f32) * i as f32 + 0.81 * r(i + 36));
            let growth = (0.53 + 0.47 * r(i + 125)) * if family == 1 { 0.65 } else { 1. };
            let length = 0.157 + 0.161 * r(88 + i);
            let mid = Vec2::from_angle(0.45 * (r(112 + i) - 0.5)).rotate(dir);
            let start = girth / width;
            let root = [
                Joint {
                    at: (dir * start * 0.51).extend(0.013 + 0.021 * growth),
                    radius: 0.68 * growth,
                },
                Joint {
                    at: (dir * start * 1.29).extend(0.004 * growth),
                    radius: 0.55 * growth,
                },
                Joint {
                    at: (mid * length * 0.52).extend(-0.0007),
                    radius: 0.303 * growth,
                },
                Joint {
                    at: (mid * length * 0.88).extend(-0.0014),
                    radius: 0.158 * growth,
                },
                Joint {
                    at: (dir * length * 1.159).extend(-0.023),
                    radius: 0.043,
                },
            ];
            mesh.wood(&root, [7, 4][lod], false);
        }
        for j in &plan.snags {
            mesh.wood(j, [7, 4][lod], false);
        }
    }
    for (i, arm) in plan.limbs.iter().enumerate() {
        if lod == 0 {
            mesh.wood(arm, if family == 2 { 5 } else { 8 }, false);
        } else if lod == 1 {
            mesh.wood(&[arm[0], arm[2], arm[4]], 4, false);
        } else if family != 2 {
            mesh.wood(&[arm[0], arm[3]], 3, false);
        }
        mesh.lobe(arm, hash(plan.seed, i as i32, 881));
    }
}
