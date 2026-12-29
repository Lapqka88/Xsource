//! All LODs share vertex and index storage. Submit one indexed draw per
//! visible (shape, detail) combination, independent of the number of copies.
use super::{Arc, Buffer, Device, Pod, Queue, Usage, Vec3, Zeroable, buffer};
use glam::{Quat, Vec2};
use std::ops::Range;
use xsource::wild::{Collection, LEVELS, Model, boulder, growth};
const CAPACITY: usize = 165_000;
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct Vertex {
    pub(super) point: [f32; 4],
    pub(super) normal: [f32; 4],
}
impl Vertex {
    pub fn from_parts(point: Vec3, material: u32, uv: Vec2, normal: Vec3, radial: Vec3) -> Self {
        let pack = |v: Vec3| {
            let n = (v.clamp(Vec3::NEG_ONE, Vec3::ONE) * 127.)
                .round()
                .as_ivec3();
            f32::from_bits(((n.x & 255) | ((n.y & 255) << 8) | ((n.z & 255) << 16)) as u32)
        };
        Self {
            point: point.extend(material as f32).to_array(),
            normal: [uv.x, uv.y, pack(normal), pack(radial / 2.5)],
        }
    }
}
#[derive(Clone, Copy)]
pub(super) enum Shape {
    Timber(usize),
    Stone(usize),
    Coppice(usize),
    Mushroom,
    Scan(Model, f32),
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct Pose {
    pub origin: [f32; 4],
    pub rotation: [f32; 4],
    pub scale: [f32; 4],
    pub state: [f32; 4],
}
impl Pose {
    pub fn new(p: Vec3, q: Quat, scale: Vec3, kind: f32, seed: f32, state: [f32; 4]) -> Self {
        Self {
            origin: p.extend(kind).to_array(),
            rotation: q.to_array(),
            scale: scale.extend(seed).to_array(),
            state,
        }
    }
}
// Profile from the buried stem to the gills and crown. Duplicate the seam
// to keep the radial gill texture continuous across the last triangle.
fn mushroom(points: &mut Vec<Vertex>, indices: &mut Vec<u32>, sides: u32) {
    let profile = [
        (0.134, -0.09, 0.),
        (0.159, 0.17, 0.05),
        (0.094, 0.55, 0.12),
        (0.115, 0.64, -0.72),
        (0.344, 0.615, -1.52),
        (0.432, 0.624, -0.88),
        (0.444, 0.676, 0.16),
        (0.372, 0.842, 0.69),
        (0.218, 0.964, 1.17),
        (0., 1., 1.57),
    ];
    for (row, (r, z, slope)) in profile.into_iter().enumerate() {
        let start = points.len() as u32;
        for j in 0..=sides {
            let u = j as f32 / sides as f32;
            let d = Vec2::from_angle(std::f32::consts::TAU * u);
            let (s, c) = f32::sin_cos(slope);
            let p = (d * r * (1. + 0.045 * d.y * d.x) + Vec2::X * (0.082 * z * z)).extend(z);
            points.push(Vertex::from_parts(
                p,
                0,
                Vec2::new(u, row as f32),
                (d * c).extend(s),
                Vec3::ZERO,
            ));
            if row > 0 && j < sides {
                let b = start + j;
                let a = b - sides - 1;
                indices.extend([a, a + 1, b]);
                if r > 0. {
                    indices.extend([b, a + 1, b + 1]);
                }
            }
        }
    }
}
pub(super) struct Batch {
    pub indices: Range<u32>,
    pub instances: Range<u32>,
}
#[derive(Clone)]
pub(super) struct Shapes {
    catalog: Option<Arc<Collection>>,
    pub vertices: Buffer,
    pub indices: Buffer,
    pub instances: Buffer,
    packed: Vec<Pose>,
    slots: [Vec<Vec<Pose>>; 3],
    ranges: Vec<Range<u32>>,
}
impl Shapes {
    pub fn new(d: &Device) -> Option<Self> {
        let catalog = Collection::local();
        let mut v = vec![];
        let mut idx = vec![];
        let mut ranges = vec![];
        for plan in growth::stock() {
            for lod in 0..LEVELS {
                let first = idx.len() as u32;
                super::timber::grow(&mut v, &mut idx, plan, lod, true);
                ranges.push(first..idx.len() as u32);
            }
        }
        for n in 0..super::coppice::FORMS {
            for lod in 0..LEVELS {
                let first = idx.len() as u32;
                super::coppice::grow(&mut v, &mut idx, n, lod);
                ranges.push(first..idx.len() as u32);
            }
        }
        // Closed boulders are always available, including builds without
        // the scanned vegetation catalog. The last scan ID cannot alias one.
        for (i, prototype) in boulder::stock().iter().enumerate() {
            for shell in &prototype.surfaces {
                let base = v.len() as u32;
                v.extend(
                    shell.sites.iter().map(|s| {
                        Vertex::from_parts(s.p, 384 + i as u32, s.patina, s.n, Vec3::ZERO)
                    }),
                );
                let first = idx.len() as u32;
                idx.extend(shell.indices.iter().map(|&i| i + base));
                ranges.push(first..idx.len() as u32);
            }
        }
        for lod in 0..LEVELS {
            let first = idx.len() as u32;
            mushroom(&mut v, &mut idx, [14, 8, 5][lod]);
            ranges.push(first..idx.len() as u32);
        }
        let native = ranges.len();
        let start = idx.len();
        let detailed = v.len();
        for form in catalog.iter().flat_map(|lib| &lib.forms) {
            for m in &form.levels {
                let base = v.len() as u32;
                v.extend(
                    m.vertices
                        .iter()
                        .map(|p| Vertex::from_parts(p.pos, p.material, p.uv, p.normal, Vec3::ZERO)),
                );
                let first = idx.len() as u32;
                idx.extend(m.indices.iter().map(|&i| i + base));
                ranges.push(first..idx.len() as u32);
            }
        }
        let bytes = v.len() * size_of::<Vertex>();
        let catalog = if bytes as u64 > d.limits().max_storage_buffer_binding_size {
            eprintln!("Геометрия превышает размер буфера, остаются деревья");
            v.truncate(detailed);
            idx.truncate(start);
            ranges.truncate(native);
            if (v.len() * size_of::<Vertex>()) as u64 > d.limits().max_storage_buffer_binding_size {
                return None;
            }
            None
        } else {
            catalog
        };
        eprintln!(
            "Геометрия биомов · {} форм деревьев · {} форм кустов · {} форм камней · {} моделей · {} треугольников во всех LOD · {} МиБ вершин",
            growth::stock().len(),
            super::coppice::FORMS,
            boulder::FORMS,
            catalog.as_ref().map_or(0, |c| c.forms.len()),
            idx.len() / 3,
            (v.len() * size_of::<Vertex>()) >> 20
        );
        Some(Self {
            catalog,
            vertices: buffer(d, "Vegetation vertices", Usage::STORAGE, &v),
            indices: buffer(d, "Vegetation indices", Usage::INDEX, &idx),
            instances: d.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Vegetation transforms"),
                size: (CAPACITY * size_of::<Pose>()) as u64,
                usage: Usage::STORAGE | Usage::COPY_DST,
                mapped_at_creation: false,
            }),
            packed: Vec::new(),
            slots: std::array::from_fn(|_| vec![Vec::new(); ranges.len()]),
            ranges,
        })
    }
    pub fn queue(&mut self, model: Shape, lod: usize, pose: Pose, pass: usize) {
        let index = match model {
            Shape::Timber(i) => i,
            Shape::Coppice(i) => growth::stock().len() + i,
            Shape::Stone(i) => growth::stock().len() + super::coppice::FORMS + i,
            Shape::Mushroom => growth::stock().len() + super::coppice::FORMS + boulder::FORMS,
            Shape::Scan(model, random) => {
                let Some(lib) = self.catalog.as_ref() else {
                    return;
                };
                growth::stock().len()
                    + super::coppice::FORMS
                    + boulder::FORMS
                    + 1
                    + lib.variant(model, random)
            }
        };
        self.slots[pass][LEVELS * index + lod].push(pose);
    }
    pub fn has_scans(&self) -> bool {
        self.catalog.is_some()
    }
    pub fn upload(&mut self, q: &Queue) -> [Vec<Batch>; 3] {
        let packed = &mut self.packed;
        packed.clear();
        let mut result: [Vec<Batch>; 3] = Default::default();
        for (set, batches) in self.slots.iter_mut().zip(result.iter_mut()) {
            for (i, s) in set.iter_mut().enumerate() {
                if !s.is_empty() {
                    let first = packed.len() as u32;
                    s.truncate(CAPACITY - packed.len());
                    packed.extend_from_slice(s);
                    s.clear();
                    let end = packed.len() as u32;
                    if first < end {
                        batches.push(Batch {
                            indices: self.ranges[i].clone(),
                            instances: first..end,
                        });
                    }
                }
            }
        }
        if !packed.is_empty() {
            q.write_buffer(&self.instances, 0, bytemuck::cast_slice(packed));
        }
        result
    }
}
