//! Original procedural geometry. Fixed seeds make the scene reproducible.
use crate::{Mesh, Vec2, Vec3, Vertex, sim::units::to_hammer};

pub(super) struct Stream(pub u32);
impl Stream {
    pub fn unit(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
        (self.0 >> 8) as f32 * (1. / 16777216.)
    }
    pub fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.unit()
    }
}

fn value(p: Vec3) -> f32 {
    let v = p.floor();
    let f = p - v;
    let u = f * f * (Vec3::splat(3.) - 2. * f);
    let cell = v.as_ivec3().as_uvec3();
    let h = cell
        .x
        .wrapping_add(cell.y.wrapping_mul(757))
        .wrapping_add(cell.z.wrapping_mul(5257));
    let hash = |k: u32| {
        let n = h.wrapping_add(k).wrapping_mul(0x9e3779b9);
        let n = (n ^ (n >> 15)).wrapping_mul(0x85ebca6b);
        ((n ^ (n >> 13)) >> 8) as f32 * (2. / 16777216.) - 1.
    };
    let row = |s| hash(s) * (1. - u.x) + hash(s + 1) * u.x;
    let plane = |s| row(s) * (1. - u.y) + row(s + 757) * u.y;
    plane(0) * (1. - u.z) + plane(5257) * u.z
}

pub(super) fn grid(m: &mut Mesh, offset: usize, w: usize, h: usize) {
    for j in 0..h - 1 {
        for i in 0..w - 1 {
            let a = (offset + j * w + i) as u32;
            let b = a + w as u32;
            m.indices.extend([a, a + 1, b, b, a + 1, b + 1]);
        }
    }
}

fn rounded(p: Vec3, k: f32) -> Vec3 {
    let v = p.abs();
    p / (v.x.powf(k) + v.y.powf(k) + v.z.powf(k)).powf(k.recip())
}

/// Six tangent patches with a single position and derivative function across
/// seams. Fracture planes, weathering and exfoliation vary by outcrop.
fn bevel(a: f32, b: f32, r: f32) -> f32 {
    let t = (1. - (a - b).abs() / r).max(0.);
    a.min(b) - r * t * t * 0.25
}

pub(super) fn stone(size: Vec3, seed: u32, steps: usize, material: u32) -> Mesh {
    let mut random = Stream(seed);
    let origin = Vec3::new(random.unit(), random.unit(), random.unit()) * 39.;
    let family = Vec3::new(random.range(-0.4, 0.3), random.range(-0.34, 0.53), 1.).normalize();
    let cross = Vec3::new(1., random.range(-1., 1.), random.range(-0.5, 0.5)).normalize();
    let skew = random.range(-0.26, 0.16);
    let exponent = random.range(2.01, 4.3);
    let fractured = match (seed ^ (seed >> 8)) % 8 {
        0 | 1 | 3 => 0,
        2 | 4 | 7 => 1,
        5 => 2,
        _ => 3,
    };
    let flake = random.range(0.33, 0.77);
    let crack_depth = random.range(0.023, 0.079);
    let erosion = random.range(0.32, 1.08);
    let dip = random.range(-0.15, 0.14);
    let planes: [(Vec3, f32); 9] = std::array::from_fn(|_| {
        let d = Vec3::new(
            random.range(-1., 1.),
            random.range(-1., 1.),
            random.range(-1., 1.),
        )
        .normalize_or_zero();
        (d, random.range(0.81, 1.14))
    });
    let color = random.unit();
    let dimensions = to_hammer(size * 0.5);
    let sample = |q: Vec3| {
        let mut p = rounded(q, exponent);
        // Intersect a rounded core with a different set of bevels on each side.
        let mut radius = 1.;
        for &(normal, offset) in &planes {
            radius = bevel(radius, offset / p.dot(normal).max(0.01), 0.096);
        }
        p *= radius;
        let a = origin + Vec3::new(p.x, p.y, p.z * 1.35);
        let n0 = value(a * 1.21);
        let n1 = value(a * 2.83);
        let n2 = value(a * 6.37);
        let n3 = value(a * 13.4);
        let n4 = value(a * 29.57);
        let wrinkle = n1 * 0.052 + n2 * 0.026 + n3 * 0.013 + n4 * 0.006;
        let h = p.dot(family) + skew + wrinkle + 0.052 * n0;
        let primary = if seed.is_multiple_of(3) {
            h.abs()
        } else {
            (p.dot(cross) + color * 0.87 - 0.21 + wrinkle * 0.82 + n0 * 0.06).abs()
        };
        let mut d = if fractured == 0 { 1. } else { primary };
        if fractured >= 2 {
            d = d.min((h - flake + 0.07 * n1).abs() * 1.34);
        }
        if fractured >= 3 {
            d = d.min((p.dot(cross) - 0.25 + wrinkle).abs());
        }
        let trench = (1. - d * 32.).max(0.);
        let weather = (1. - d * 6.3).max(0.);
        let strike = n0 * 0.092 + n1 * 0.039 + erosion * (n2 * 0.023 + n3 * 0.011 + n4 * 0.005);
        let chip = (n0 * 0.54 + n1 * 0.43 + n2 * 0.33 + n3 * 0.19 + n4 * 0.13 - 0.42).max(0.);
        let r =
            1. + strike - trench * trench * crack_depth - weather * weather * 0.026 - 0.089 * chip;
        let mut v = p * r;
        v.x += p.z * skew * 0.58 + p.y * p.y * dip;
        v.z += p.y * skew * 0.39 + dip * p.x;
        (
            v * dimensions,
            Vec2::new(
                (trench * 1.28 + weather * 0.31 + chip * 0.79).min(1.),
                color,
            ),
        )
    };
    let mut m = Mesh::default();
    for axis in [
        Vec3::X,
        Vec3::NEG_X,
        Vec3::Y,
        Vec3::NEG_Y,
        Vec3::Z,
        Vec3::NEG_Z,
    ] {
        let u = if axis.z.abs() > 0.5 { Vec3::Y } else { Vec3::Z };
        let v = axis.cross(u);
        let offset = m.vertices.len();
        for j in 0..=steps {
            for i in 0..=steps {
                let ndc = Vec2::new(i as f32, j as f32) * (2. / steps as f32) - Vec2::ONE;
                let q = axis + u * ndc.x + v * ndc.y;
                let (p, uv) = sample(q);
                let tangent = q.normalize().any_orthonormal_vector();
                let bitangent = q.normalize().cross(tangent);
                let delta = |d: Vec3| sample(q + d).0 - sample(q - d).0;
                let eps = 0.77 / steps as f32;
                let n = delta(tangent * eps)
                    .cross(delta(bitangent * eps))
                    .normalize_or_zero();
                m.vertex(Vertex::new(p, n, uv, material));
            }
        }
        grid(&mut m, offset, steps + 1, steps + 1);
    }
    m.recenter();
    m
}

/// Fluted bivalves with a hinge, curved lips and ribbed convex surfaces.
pub(super) fn shell(width: f32, seed: u32, material: u32) -> Mesh {
    let mut m = Mesh::default();
    let ribs = 13. + (seed % 6) as f32;
    let sample = |t: f32, v: f32| {
        let a = t * 1.19;
        let lip = (1. - (ribs * a * 2.7).cos()) * 0.5;
        let u = (0.5 + 0.5 * v.cos()).clamp(0., 1.);
        let r = (0.11 + 0.93 * u) * (1. + lip * 0.028) * (1. - 0.12 * t * t);
        let z = -(0.12 + 0.037 * lip) * (1. - t * t).max(0.) * v.sin() + 0.065 * u * u;
        to_hammer(width * 0.57) * Vec3::new(a.sin() * r, a.cos() * r - 0.55, z)
    };
    let n = 64;
    let k = 20;
    for j in 0..=k {
        let v = j as f32 * std::f32::consts::TAU / k as f32;
        for i in 0..=n {
            let t = 2. * i as f32 / n as f32 - 1.;
            let p = sample(t, v);
            let d = sample(t + 0.01, v) - sample(t - 0.01, v);
            let e = sample(t, v + 0.04) - sample(t, v - 0.04);
            let norm = d.cross(e).normalize_or_zero();
            m.vertex(Vertex::new(
                p,
                norm,
                Vec2::new(t * ribs, 0.5 + 0.5 * v.cos()),
                material,
            ));
        }
    }
    grid(&mut m, 0, n + 1, k + 1);
    m.recenter();
    m
}
