//! Rasterise the actual branching meshes from three elevations at import.
//! Each texel stores a direction and skylight visibility, not a pre-lit
//! colour. Rotation of the sun therefore also relights distant stands.
use super::{
    canopy::{self, N},
    mesh::Vertex,
    sprigs::{LAYERS, LEAF, Twig},
    timber,
};
use glam::{Vec2, Vec3};
use wgpu::{Device, Queue, TextureView};
use xsource::wild::{
    Species,
    growth::{self, Architecture},
    hash, unit,
};

type Pixel = [u8; 4];

/// Two texture layers per elevation. The alpha-weighted mip builder
/// preserves small foreground twigs without leaking the depth of empty sky.
#[derive(Clone)]
struct Crown {
    light: Vec<Pixel>,
    relief: Vec<Pixel>,
}
#[derive(Clone, Copy)]
struct Sample {
    depth: f32,
    value: f32,
    normal: Vec3,
}
struct View {
    depth: Vec<Sample>,
    right: Vec3,
    up: Vec3,
    face: Vec3,
    size: Vec3,
    domain: Vec2,
}
impl View {
    fn new(plan: &Architecture, elevation: usize) -> Self {
        let r = match plan.species {
            Species::Oak | Species::Alder => 0.326,
            Species::Birch | Species::Aspen => 0.219,
            Species::Fir => 0.19,
            _ => 0.164,
        };
        let (sin, cos) = [0.06f32, 0.598, 1.204][elevation].sin_cos();
        let rot = Vec2::from_angle(std::f32::consts::TAU * unit(hash(plan.seed, 41, 9)));
        let forward = rot.extend(0.);
        let face = Vec3::Z * sin - forward * cos;
        let right = forward.cross(Vec3::Z);
        let up = face.cross(right);
        let size = Vec3::new(r, r, 1.);
        let domain = Vec2::new(2.94 * r, (1.13 * cos + 1.4 * r * sin).max(2.87 * r * sin));
        Self {
            depth: vec![
                Sample {
                    depth: -10.,
                    value: 0.,
                    normal: Vec3::ZERO
                };
                N * N
            ],
            size,
            right,
            up,
            face,
            domain,
        }
    }
    fn project(&self, point: Vec3) -> Vec3 {
        let p = (point - Vec3::Z * 0.52) * self.size;
        let uv = Vec2::new(p.dot(self.right), -p.dot(self.up)) / self.domain + Vec2::splat(0.5);
        (uv * N as f32).extend(p.dot(self.face))
    }
    fn raster(&mut self, points: &[Vertex], indices: &[u32], masks: &[Vec<Pixel>]) {
        let projected: Vec<_> = points
            .iter()
            .map(|v| {
                let p = Vec3::from_array([v.point[0], v.point[1], v.point[2]]);
                let bytes = v.normal[2].to_bits().to_le_bytes();
                let normal = Vec3::new(
                    bytes[0] as i8 as f32,
                    bytes[1] as i8 as f32,
                    bytes[2] as i8 as f32,
                ) / self.size;
                (
                    self.project(p),
                    Vec2::new(v.normal[0], v.normal[1]),
                    normal.normalize_or_zero(),
                )
            })
            .collect();
        for tri in indices.as_chunks::<3>().0 {
            let index = tri[0] as usize;
            let (a, ua, na) = projected[index];
            let (b, ub, nb) = projected[tri[1] as usize];
            let (c, uc, nc) = projected[tri[2] as usize];
            let l = points[index].point[3] as u32;
            let cover = l.checked_sub(LEAF).map(|id| &masks[id as usize]);
            let ab = (b - a).truncate();
            let ac = (c - a).truncate();
            let det = ab.perp_dot(ac);
            if det.abs() < 0.0001 {
                continue;
            }
            let min = a
                .min(b)
                .min(c)
                .truncate()
                .floor()
                .max(Vec2::ZERO)
                .as_ivec2();
            let max = a
                .max(b)
                .max(c)
                .truncate()
                .ceil()
                .min(Vec2::splat(N as f32))
                .as_ivec2();
            for y in min.y..max.y {
                for x in min.x..max.x {
                    let v = Vec2::new(x as f32 + 0.5, y as f32 + 0.5) - a.truncate();
                    let t = ab.perp_dot(v) / det;
                    let s = v.perp_dot(ac) / det;
                    let h = 1. - s - t;
                    if t.min(h).min(s) < 0. {
                        continue;
                    }
                    let z = h * a.z + s * b.z + t * c.z;
                    let output = &mut self.depth[y as usize * N + x as usize];
                    if z < output.depth {
                        continue;
                    }
                    let value = if let Some(texture) = cover {
                        let uv = ((h * ua + s * ub + t * uc) * N as f32)
                            .clamp(Vec2::ZERO, Vec2::splat((N - 1) as f32))
                            .as_uvec2();
                        let pix = texture[uv.y as usize * N + uv.x as usize];
                        if pix[3] == 0 {
                            continue;
                        }
                        (pix[0] as f32 / 255.).max(0.065)
                    } else {
                        0.044
                    };
                    *output = Sample {
                        depth: z,
                        value,
                        normal: h * na + s * nb + t * nc,
                    };
                }
            }
        }
    }
    fn bake(&self, seed: u32) -> Crown {
        let mut out = vec![[0; 4]; N * N];
        let mut relief = vec![[0; 4]; N * N];
        for (i, p) in self.depth.iter().enumerate() {
            if p.value == 0. {
                continue;
            }
            let x = (i % N) as i32;
            let y = (i / N) as i32;
            let r = unit(hash(seed, x, y));
            let w = unit(hash(seed ^ 47, x, y));
            let mut ao = 1.;
            let mut slope = Vec2::ZERO;
            let dz = |dx: i32, dy: i32| {
                let j = (y + dy).clamp(0, N as i32 - 1) as usize * N
                    + (x + dx).clamp(0, N as i32 - 1) as usize;
                (self.depth[j].depth - p.depth).clamp(-0.044, 0.044)
            };
            for step in [2, 6, 13] {
                let [a, b, c, d] = [dz(step, 0), dz(-step, 0), dz(0, step), dz(0, -step)];
                let k = if step == 13 { 0.71 } else { 1. };
                slope += Vec2::new(b - a, c - d) * k;
                ao -= k * (a.max(0.) + b.max(0.) + c.max(0.) + d.max(0.)) * 1.18;
            }
            let n = p.normal;
            let base = Vec2::new(n.dot(self.right), n.dot(self.up));
            let dir = (0.72 * base + 2.42 * slope + Vec2::new(r - 0.5, w - 0.5) * 0.68)
                .clamp_length_max(0.998);
            let light = if p.value < 0.08 {
                0.043
            } else {
                let height = 1. - y as f32 / N as f32;
                (ao * (p.value * 0.78 + 0.34) * (0.59 + height * 0.37) * (0.64 + 0.58 * r))
                    .clamp(0.11, 1.)
            };
            // Signed distance to the middle of the crown in tree heights,
            // leaf shelter, and a material mask. Empty pixels have zero weight.
            let z = ((p.depth * 0.625 + 0.5).clamp(0., 1.) * 255.).round() as u8;
            relief[i] = [
                z,
                (ao.clamp(0., 1.) * 255.).round() as u8,
                if p.value < 0.08 { 0 } else { 255 },
                255,
            ];
            out[i] = [
                (127.5 + dir.x * 127.) as u8,
                (127.5 + dir.y * 127.) as u8,
                (light * 255.) as u8,
                255,
            ];
        }
        Crown { light: out, relief }
    }
}
fn views(plan: &Architecture, masks: &[Vec<Pixel>]) -> [Crown; 3] {
    let (mut points, mut indices) = (Vec::new(), Vec::new());
    timber::grow(&mut points, &mut indices, plan, 0, false);
    std::array::from_fn(|e| {
        let mut v = View::new(plan, e);
        v.raster(&points, &indices, masks);
        v.bake(plan.seed)
    })
}
pub(super) fn texture(d: &Device, q: &Queue) -> TextureView {
    let masks: Vec<_> = (0..LAYERS).map(Twig::draw).collect();
    let trees = growth::stock();
    let mut result = vec![None; trees.len()];
    let chunk = trees.len().div_ceil(
        std::thread::available_parallelism()
            .map_or(1, |v| v.get())
            .min(8),
    );
    std::thread::scope(|s| {
        for (out, forms) in result.chunks_mut(chunk).zip(trees.chunks(chunk)) {
            let masks = &masks;
            s.spawn(move || {
                for (slot, plan) in out.iter_mut().zip(forms) {
                    *slot = Some(views(plan, masks));
                }
            });
        }
    });
    canopy::atlas(
        d,
        q,
        "Canopy normals, skylight, signed depth and shelter",
        trees.len() as u32 * 6,
        |id| {
            let count = trees.len() * 3;
            let index = id as usize % count;
            let pair = &result[index / 3].as_ref().unwrap()[index % 3];
            if (id as usize) < count {
                pair.light.clone()
            } else {
                pair.relief.clone()
            }
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_elevations_have_a_connected_crown_and_a_clear_margin() {
        let masks: Vec<_> = (0..LAYERS).map(Twig::draw).collect();
        for tree in growth::stock().iter().step_by(growth::VARIETIES) {
            for pair in views(tree, &masks) {
                let image = pair.light;
                let mut min = u8::MAX;
                let mut max = 0;
                for (a, b) in image.iter().zip(pair.relief) {
                    assert_eq!(a[3], b[3]);
                    if a[3] != 0 {
                        assert!((1..255).contains(&b[0]));
                        min = min.min(b[0]);
                        max = max.max(b[0]);
                    }
                }
                assert!(max - min > 18, "flat impostor");
                let filled = image.iter().filter(|v| v[3] != 0).count();
                assert!(
                    (N * N / 21..N * N * 4 / 5).contains(&filled),
                    "{:?} {filled}",
                    tree.species
                );
                let top = image.iter().take(N).filter(|v| v[3] > 0).count();
                assert!(top < N / 12, "{:?} clipped {top}", tree.species);
            }
        }
    }
}
