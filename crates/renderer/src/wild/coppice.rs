//! Compound temperate shrubs, each grown from an uneven stool of woody
//! shoots. Geometry is shared by all copies of a form. All LODs preserve
//! the main stems' azimuth, height, species and proportions.
use super::mesh::Vertex;
use glam::{Vec2, Vec3};
use std::f32::consts::TAU;
use xsource::wild::{hash, unit};

pub(super) const FORMS: usize = 16;
struct Shrub<'a> {
    points: &'a mut Vec<Vertex>,
    indices: &'a mut Vec<u32>,
    lod: usize,
    species: usize,
    bark: u32,
}

impl Shrub<'_> {
    fn connect(&mut self, a: u32, b: u32, c: u32, d: u32) {
        self.indices.extend([a, c, b, b, c, d]);
    }
    fn stem(&mut self, axis: [Vec3; 4], girth: f32) {
        if self.lod >= 2 {
            return;
        }
        let sides = if self.lod == 0 { 5u32 } else { 3 };
        let mut branch = (axis[3] - axis[0])
            .normalize_or_zero()
            .any_orthonormal_vector();
        let mut v = 0.;
        for (i, p) in axis.iter().enumerate() {
            let prev = axis[i.saturating_sub(1)];
            let next = axis[(i + 1).min(3)];
            v += p.distance(prev);
            let dir = (next - prev).normalize_or_zero();
            branch = (branch - dir * dir.dot(branch)).normalize_or_zero();
            let tangent = dir.cross(branch);
            let first = self.points.len() as u32;
            for k in 0..=sides {
                let u = k as f32 / sides as f32;
                let n = branch * (TAU * u).cos() + tangent * (TAU * u).sin();
                let x = *p + n * girth * [1., 0.774, 0.432, 0.127][i];
                self.points.push(Vertex::from_parts(
                    x,
                    self.bark,
                    Vec2::new(u * 0.146, 1. - v * 1.72),
                    n,
                    Vec3::ZERO,
                ));
                if i > 0 && k < sides {
                    let a = first + k;
                    self.connect(a - sides - 1, a - sides, a, a + 1);
                }
            }
        }
    }

    // The outer buds carry individual blades, folded about the midrib.
    // Leaves start on the same segment as the woody tip at the next LOD.
    fn blade(&mut self, at: Vec3, offset: Vec3, roll: f32, layer: u32) {
        let axis = offset.normalize_or_zero();
        let lateral = axis.cross(Vec3::Z).normalize_or_zero();
        let side = lateral * roll.cos() + axis.cross(lateral) * roll.sin();
        let up = side.cross(axis);
        let width = offset.length() * [0.27, 0.19, 0.39, 0.32][self.species];
        let first = self.points.len() as u32;
        for row in 0..=2 {
            let t = row as f32 * 0.5;
            let spine = at + offset * t + up * (width * t * (1. - t) * 0.84);
            for column in 0..=2 {
                let x = column as f32 - 1.;
                let fold = x.abs() * 0.295 + x * 0.27 * (t - 0.5);
                let p = spine + (side * x + up * fold) * width;
                let n = (up - side * (0.53 * x) + axis * (t - 0.5) * 0.61).normalize_or_zero();
                self.points.push(Vertex::from_parts(
                    p,
                    4096 | (3072 + layer),
                    Vec2::new(0.5 + x * 0.5, 1. - t),
                    n,
                    Vec3::ZERO,
                ));
            }
        }
        for r in [first, first + 3] {
            self.connect(r, r + 1, r + 3, r + 4);
            self.connect(r + 1, r + 2, r + 4, r + 5);
        }
    }

    fn fan(&mut self, a: Vec3, b: Vec3, turn: f32, leaf: usize) {
        let dir = b - a;
        let width = dir.length() * if self.species == 0 { 0.408 } else { 0.547 };
        let tip = dir.normalize_or_zero();
        let normal = tip.any_orthonormal_vector();
        let across = normal * turn.cos() + tip.cross(normal) * turn.sin();
        let mid = across.cross(tip);
        let id = (2048 + 16 + 4 * self.species + leaf) as u32 | 4096;
        let folds = if self.lod == 0 { 2 } else { 1 };
        let first = self.points.len() as u32;
        for i in 0..=folds {
            let u = i as f32 / folds as f32;
            let v = 2. * u - 1.;
            for k in 0..=1 {
                let t = k as f32;
                let fold = if folds == 1 {
                    0.
                } else {
                    mid.dot(Vec3::Z).signum() * 0.227
                };
                let p = a.lerp(b, t) + (across * v + mid * fold * v.abs()) * width;
                let n = (b - Vec3::Z * 0.36 + tip * 0.27 + across * v * 0.22 + mid * 0.27)
                    .normalize_or_zero();
                let s = if turn > TAU * 0.5 { u } else { 1. - u };
                self.points.push(Vertex::from_parts(
                    p,
                    id,
                    Vec2::new(s, 1. - t),
                    n,
                    Vec3::ZERO,
                ));
            }
        }
        for i in 0..folds {
            let f = first + i * 2;
            self.connect(f, f + 1, f + 2, f + 3);
        }
    }
}

pub(super) fn grow(points: &mut Vec<Vertex>, indices: &mut Vec<u32>, form: usize, lod: usize) {
    let species = form / 4;
    let seed = hash(3077, form as i32, 414);
    let mut m = Shrub {
        points,
        indices,
        lod,
        species,
        bark: 512 + [29, 30, 31, 28][species],
    };
    let tall = species == 0;
    let count = if tall { 14 } else { 11 };
    let axis = Vec2::from_angle(TAU * unit(seed)) * 0.112;
    for i in 0..count {
        if lod == 2 && i % 3 == 2 {
            continue;
        }
        let f = |k| unit(hash(seed, i, k));
        let turn = i as f32 * 2.399963 + f(1) * 0.851;
        let dir = Vec2::from_angle(turn);
        let side = dir.perp();
        let outer = (i as f32 / count as f32).sqrt();
        let extent = (0.131 + outer * if tall { 0.233 } else { 0.327 }) * (0.66 + 0.69 * f(13));
        let azimuth = (f(3) - 0.5) * 0.46;
        let base = (dir * 0.026).extend(-0.027);
        let top = (dir * extent + axis).extend((0.93 - 0.296 * outer) * (0.79 + 0.217 * f(5)));
        let elbow = base.lerp(top, 0.47) + (side * azimuth * 0.43).extend(0.028 - 0.196 * outer);
        let joint = base.lerp(top, 0.763) + (side * azimuth * 0.37).extend(-0.056 * outer);
        m.stem([base, elbow, joint, top], 0.009 + 0.012 * f(6));
        let spread = if tall { 0.727 } else { 1. };
        if lod == 2 {
            for j in 0..2 {
                let a = base.lerp(elbow, 0.21 + 0.432 * j as f32);
                let b = top + (side * (f(91 + j) - 0.5) * 0.23).extend(f(71 + j) * 0.143);
                m.fan(a, b, turn + 1.79 * j as f32, form % 4);
            }
            continue;
        }
        let n = if lod == 0 { 8 } else { 4 };
        for j in 0..n {
            let r = |index| unit(hash(seed ^ (i * 839) as u32, j, index));
            let t = (j as f32 + 0.21 + 0.69 * r(1)) / n as f32;
            let a = if t < 0.44 {
                base.lerp(elbow, 0.39 + t * 1.36)
            } else if t < 0.78 {
                elbow.lerp(joint, (t - 0.44) / 0.34)
            } else {
                joint.lerp(top, (t - 0.78) / 0.22)
            };
            let rot = (j % 2) as f32 * 2. - 1.;
            let tip = Vec2::from_angle(turn + rot * (0.36 + 1.04 * r(2)));
            let height = 0.11 + 0.177 * r(4);
            let b = a
                + (tip * (0.207 + 0.124 * r(3)) * spread * (1.15 - t * 0.6))
                    .extend(height * (1. - t * 0.54));
            if lod == 0 && j % 2 == 0 {
                let mid = a.lerp(b, 0.641);
                m.stem([a, a.lerp(b, 0.286) - Vec3::Z * 0.019, mid, b], 0.005);
                for k in 0..7 {
                    let s = |n| unit(hash(seed ^ (i * 839) as u32, j * 7 + k, n));
                    let at = mid.lerp(b, (k as f32 + 0.46) / 6.46);
                    let angle = if k == 6 {
                        0.
                    } else {
                        (0.81 + 0.65 * s(28)) * if k % 2 == 0 { 1. } else { -1. }
                    };
                    let dir = Vec2::from_angle(angle)
                        .rotate(tip)
                        .extend(s(27) * 0.84 - 0.27);
                    let layer = (species * 8 + (s(44) * 7.999) as usize) as u32;
                    m.blade(
                        at,
                        dir * (0.046 + s(26) * 0.057),
                        (s(25) - 0.5) * 1.68,
                        layer,
                    );
                }
            }
            let mut rise = Vec3::Z * (0.041 + 0.113 * r(14));
            if lod == 1 {
                rise += Vec3::Z * 0.071;
            }
            let end = if lod == 0 && j % 2 == 0 {
                a.lerp(b, 0.69)
            } else {
                b + rise
            };
            m.fan(a, end, TAU * r(5), (r(7) * 3.999) as usize);
            if j % 2 == 1 {
                m.fan(
                    a,
                    b + rise * 0.732,
                    TAU * r(5) + 1.548,
                    (r(8) * 3.999) as usize,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn each_bush_keeps_its_identity_and_stays_rooted_at_every_lod() {
        for n in 0..FORMS {
            let mut previous = usize::MAX;
            for lod in 0..3 {
                let mut v = vec![];
                let mut idx = vec![];
                grow(&mut v, &mut idx, n, lod);
                assert!(idx.len() < previous && idx.len() >= 24);
                previous = idx.len();
                assert!(idx.iter().all(|i| (*i as usize) < v.len()));
                assert!(v.iter().all(|p| p.point.iter().all(|n| n.is_finite())));
                assert!(v.iter().any(|p| p.point[2] < 0.16));
                assert!(v.iter().any(|p| p.point[2] > 0.48));
                let mut blades = 0;
                for p in v {
                    let id = p.point[3] as usize;
                    if (3072..3104).contains(&(id & 4095)) {
                        assert_ne!(id & 4096, 0);
                        assert_eq!(((id & 4095) - 3072) / 8, n / 4);
                        blades += 1;
                    } else if id & 4096 != 0 {
                        assert_eq!(((id & 4095) - 2064) / 4, n / 4);
                    }
                }
                assert_eq!(blades > 0, lod == 0);
            }
        }
    }
}
