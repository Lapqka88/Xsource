//! Fit an oriented patch in local UV space for each detached leaf, retaining
//! the original atlas window, world-space direction and shading normal.
//! Near and distant clusters choose the same leaves in a nested order.
use xsource::{
    Mesh, Vec2, Vec3,
    wild::{Detail, Point, hash},
};

struct Fit {
    n: f32,
    p: Vec3,
    uv: Vec2,
    lo: Vec2,
    hi: Vec2,
    pu: Vec3,
    pv: Vec3,
    u2: f32,
    v2: f32,
    cross: f32,
    normal: Vec3,
    min: Vec3,
    max: Vec3,
}
impl Default for Fit {
    fn default() -> Self {
        Self {
            n: 0.,
            p: Vec3::ZERO,
            uv: Vec2::ZERO,
            lo: Vec2::splat(1e6),
            hi: Vec2::splat(-1e6),
            pu: Vec3::ZERO,
            pv: Vec3::ZERO,
            u2: 0.,
            v2: 0.,
            cross: 0.,
            normal: Vec3::ZERO,
            min: Vec3::splat(1e6),
            max: Vec3::splat(-1e6),
        }
    }
}
#[derive(Clone, Copy)]
struct Patch {
    center: Vec3,
    u: Vec3,
    v: Vec3,
    lo: Vec2,
    hi: Vec2,
    n: Vec3,
    rank: u32,
}
pub(super) struct Crown {
    parts: Vec<Patch>,
    material: u32,
}
fn find(nodes: &mut [usize], mut i: usize) -> usize {
    while i != nodes[i] {
        nodes[i] = nodes[nodes[i]];
        i = nodes[i];
    }
    i
}
impl Crown {
    pub fn from_mesh(mesh: &Mesh) -> Option<Self> {
        let mut nodes: Vec<_> = (0..mesh.vertices.len()).collect();
        for tri in mesh.indices.as_chunks::<3>().0 {
            let a = find(&mut nodes, tri[0] as usize);
            for &i in &tri[1..] {
                let b = find(&mut nodes, i as usize);
                nodes[b] = a;
            }
        }
        let mut sizes = vec![0usize; nodes.len()];
        for i in 0..nodes.len() {
            let root = find(&mut nodes, i);
            sizes[root] += 1;
        }
        let mut fits = Vec::new();
        let mut remap = vec![usize::MAX; nodes.len()];
        for (root, v) in nodes.into_iter().zip(&mesh.vertices) {
            if sizes[root] < 3 || sizes[root] > 320 {
                continue;
            }
            if remap[root] == usize::MAX {
                remap[root] = fits.len();
                fits.push(Fit::default());
            }
            let f = &mut fits[remap[root]];
            f.n += 1.;
            f.normal += v.normal;
            f.lo = f.lo.min(v.uv);
            f.hi = f.hi.max(v.uv);
            f.min = f.min.min(v.pos);
            f.max = f.max.max(v.pos);
            // Online centred products avoid cancellation in very small atlas cells.
            let uv = v.uv - f.uv;
            f.uv += uv / f.n;
            f.p += (v.pos - f.p) / f.n;
            f.pu += (v.pos - f.p) * uv.x;
            f.pv += (v.pos - f.p) * uv.y;
            f.u2 += uv.x * (v.uv.x - f.uv.x);
            f.v2 += uv.y * (v.uv.y - f.uv.y);
            f.cross += uv.x * (v.uv.y - f.uv.y);
        }
        let mut parts = Vec::new();
        for (i, f) in fits.into_iter().enumerate() {
            let det = f.u2 * f.v2 - f.cross * f.cross;
            if det < 1e-14 {
                continue;
            }
            let dx = (f.pu * f.v2 - f.pv * f.cross) / det;
            let dy = (f.pv * f.u2 - f.pu * f.cross) / det;
            let size = f.hi - f.lo;
            let offset = (f.lo + f.hi) * 0.5 - f.uv;
            let span = f.min.distance(f.max);
            if span < 0.00006 || size.min_element() < 1e-6 || !span.is_finite() {
                continue;
            }
            let center = f.p + (offset.x * dx + offset.y * dy).clamp_length_max(span * 0.42);
            let u = (0.5 * size.x * dx).clamp_length_max(span * 0.62);
            let v = (0.5 * size.y * dy).clamp_length_max(span * 0.62);
            if u.cross(v).length() < 1e-10 {
                continue;
            }
            let n = f
                .normal
                .try_normalize()
                .unwrap_or_else(|| v.cross(u).normalize_or_zero());
            let rank = hash(491173, i as i32, 0);
            parts.push(Patch {
                center,
                u,
                v,
                lo: f.lo,
                hi: f.hi,
                n,
                rank,
            });
        }
        if parts.len() < 60 {
            return None;
        }
        parts.sort_unstable_by_key(|p| p.rank);
        Some(Self {
            parts,
            material: mesh.vertices[0].material,
        })
    }
    pub fn emit(&self, out: &mut Detail, count: usize) {
        let size = self.parts.len().min(count);
        let ratio = self.parts.len() as f32 / size as f32;
        // Projected area is proportional to the square of linear extent.
        let stretch = ratio.powf(0.422).min(9.5);
        for p in &self.parts[..size] {
            let first = out.vertices.len() as u32;
            for (s, t) in [(-1., -1.), (-1., 1.), (1., 1.), (1., -1.)] {
                let pos = p.center
                    + (p.u * s + p.v * t).clamp_length_max(0.141)
                        * stretch.min(1. + 0.19 / (p.u.length() + p.v.length()).max(0.002));
                let uv = Vec2::new(
                    if s < 0. { p.lo.x } else { p.hi.x },
                    if t < 0. { p.lo.y } else { p.hi.y },
                );
                out.vertices.push(Point {
                    pos,
                    normal: p.n,
                    uv,
                    material: self.material,
                });
            }
            out.indices
                .extend([first, first + 1, first + 2, first, first + 2, first + 3]);
        }
    }
}
