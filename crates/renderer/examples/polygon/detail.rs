//! Close-range geometry for the generated level. Distances are in metres.
use super::*;

impl Model {
    // Surface of revolution. Repeated axial coordinates form a flat
    // shoulder. Normals follow the slope of each ring, preserving creases.
    pub fn turned(&mut self, p: Vec3, axis: Vec3, profile: &[(f32, f32)], sides: usize, mat: u32) {
        let axis = axis.normalize();
        let (u, v) = axis.any_orthonormal_pair();
        for pair in profile.windows(2) {
            let [(a, r), (b, q)] = [pair[0], pair[1]];
            let offset = self.0.vertices.len() as u32;
            for k in 0..=sides {
                let t = k as f32 / sides as f32;
                let (s, c) = (t * TAU).sin_cos();
                let d = u * c + v * s;
                let normal = (d * (b - a) + axis * (r - q)).normalize();
                for (h, w) in [(a, r), (b, q)] {
                    self.vert(
                        p + axis * h + d * w,
                        normal,
                        vec2(t * TAU * r.max(q), -h) + p.truncate(),
                        mat,
                    );
                }
                if k < sides {
                    let i = offset + k as u32 * 2;
                    if r > 0. {
                        self.0.indices.extend([i, i + 2, i + 3]);
                    }
                    if q > 0. {
                        self.0.indices.extend([i, i + 3, i + 1]);
                    }
                }
            }
        }
    }

    pub fn bolt(&mut self, p: Vec3, n: Vec3, r: f32) {
        let n = n.normalize();
        self.turned(
            p,
            n,
            &[
                (0., 1.4 * r),
                (0.21 * r, 1.4 * r),
                (0.29 * r, 1.29 * r),
                (0.29 * r, 0.),
            ],
            14,
            WIRE,
        );
        self.turned(
            p,
            n,
            &[
                (0.27 * r, r),
                (0.86 * r, r),
                (0.98 * r, 0.82 * r),
                (0.98 * r, 0.),
            ],
            6,
            STEEL,
        );
    }

    // Re-centre a cluster so that LOD depends on its position, even after
    // the editor moves it. The collision mesh remains a separate object.
    pub fn close_detail(mut self, s: &mut Scene, name: &str) {
        if self.0.indices.is_empty() {
            return;
        }
        let pivot = self.0.bounds.center();
        for v in &mut self.0.vertices {
            v.pos -= pivot;
        }
        self.0.bounds.min -= pivot;
        self.0.bounds.max -= pivot;
        let id = self.register(s);
        let mut entity = Entity::new(name, Kind::World, pivot);
        entity.mesh = Some(id);
        entity.solid = false;
        entity
            .properties
            .push(("xsource_lod".into(), format!("{id} {id} -")));
        s.entities.push(entity);
    }

    // Irregular angular gravel with a separately chipped upper lip.
    pub fn chip(&mut self, p: Vec3, size: Vec3, mat: u32, r: &mut Rand) {
        let count = 5 + r.pick(4);
        let start = r.unit() * TAU;
        let offset = Vec2::from_angle(start) * 0.16;
        let mut ring = [Vec3::ZERO; 8];
        for (i, d) in ring[..count].iter_mut().enumerate() {
            let angle = start + TAU * (i as f32 + r.between(-0.15, 0.15)) / count as f32;
            *d = (Vec2::from_angle(angle) * r.between(0.69, 1.1)).extend(r.between(0.15, 0.74));
        }
        let edge = |v: Vec3| p + size * (v * 0.68 + offset.extend(0.42));
        let base = |v: Vec3| p + size * v.with_z(-0.52);
        let uv = [Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y].map(|v| v * size.x + p.truncate());
        for i in 0..count {
            let a = ring[i];
            let b = ring[(i + 1) % count];
            self.face([base(a), base(b), p + size * b, p + size * a], uv, mat);
            self.face([p + size * a, p + size * b, edge(b), edge(a)], uv, mat);
            let peak = p + size * offset.extend(1.);
            let n = (edge(b) - edge(a))
                .cross(peak - edge(a))
                .normalize_or_zero();
            let index = self.0.vertices.len() as u32;
            for v in [edge(a), edge(b), peak] {
                self.vert(v, n, v.truncate(), mat);
            }
            self.0.indices.extend([index, index + 1, index + 2]);
        }
    }
}

pub fn hinges(m: &mut Model, at: Vec3, dir: f32) {
    for h in [0.26, 1.52] {
        let p = at + vec3(-0.062, -dir * 0.065, h);
        let profile = [
            (-0.045, 0.),
            (-0.045, 0.021),
            (-0.04, 0.026),
            (-0.018, 0.026),
            (-0.018, 0.033),
            (0.016, 0.033),
            (0.016, 0.028),
            (0.102, 0.028),
            (0.102, 0.034),
            (0.127, 0.034),
            (0.127, 0.018),
            (0.145, 0.018),
            (0.145, 0.),
        ];
        m.turned(p, Vec3::Z, &profile, 20, STEEL);
        for d in [0.052, 0.18, 0.275] {
            m.bolt(p + vec3(-0.011, dir * d, 0.033), -Vec3::X, 0.013);
        }
    }
    for i in 0..9 {
        let p = at + vec3(-0.05, dir * 0.037, 0.34 + 0.168 * i as f32);
        let wire = |t: f32| {
            p + vec3(
                0.045 * (t * TAU).sin(),
                dir * 0.054 * (t * TAU).cos(),
                0.016 * t,
            )
        };
        for k in 0..24 {
            let u = k as f32 / 16.;
            m.pole(wire(u), wire(u + 1. / 16.), 0.0025, 0.0025, WIRE, 5);
        }
    }
    let base = at - Vec3::Z * at.z + Vec3::Z * landscape::elevation(at.x, at.y);
    m.block(base, vec3(0.29, 0.3, 0.17), WALL);
    m.block(base + Vec3::Z * 0.094, vec3(0.202, 0.21, 0.018), STEEL);
    for a in [-0.078, 0.078] {
        for b in [-0.078, 0.078] {
            m.bolt(base + vec3(a, b, 0.103), Vec3::Z, 0.016);
        }
    }
}

// Barbed wire is wound around the carrier in the two nearest bays.
pub fn barb(m: &mut Model, p: Vec3, dir: f32) {
    let point = |u: f32| {
        p + vec3(
            (u * TAU).sin() * 0.0044,
            dir * (u - 1.5) * 0.0043,
            (u * TAU).cos() * 0.0044,
        )
    };
    for j in 0..30 {
        let u = j as f32 / 10.;
        m.pole(point(u), point(u + 0.1), 0.0016, 0.0016, WIRE, 4);
    }
    for (u, s) in [(0., 1.), (3., -1.)] {
        let root = point(u);
        let elbow = root + vec3(0.004, 0.003 * s, 0.009 * s);
        m.pole(root, elbow, 0.0018, 0.0018, STEEL, 6);
        m.pole(
            elbow,
            elbow + vec3(-0.018, 0.008 * s, 0.018 * s),
            0.0018,
            0.00015,
            STEEL,
            6,
        );
    }
}
