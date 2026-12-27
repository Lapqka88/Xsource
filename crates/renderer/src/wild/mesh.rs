//! All LODs share vertex and index storage. Submit one indexed draw per
//! visible (shape, detail) combination, independent of the number of copies.
use super::{Arc, Buffer, Device, Pod, Queue, Usage, Vec3, Zeroable, buffer};
use glam::Quat;
use std::ops::Range;
use xsource::wild::{Collection, LEVELS, Model};
const CAPACITY: usize = 165_000;
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct Vertex {
    point: [f32; 4],
    normal: [f32; 4],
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
pub(super) struct Batch {
    pub indices: Range<u32>,
    pub instances: Range<u32>,
}
#[derive(Clone)]
pub(super) struct Shapes {
    pub catalog: Arc<Collection>,
    pub vertices: Buffer,
    pub indices: Buffer,
    pub instances: Buffer,
    slots: [Vec<Vec<Pose>>; 3],
    ranges: Vec<Range<u32>>,
}
impl Shapes {
    pub fn new(d: &Device) -> Option<Self> {
        let catalog = Collection::local()?;
        let mut v = vec![];
        let mut idx = vec![];
        let mut ranges = vec![];
        for form in &catalog.forms {
            for m in &form.levels {
                let base = v.len() as u32;
                v.extend(m.vertices.iter().map(|p| {
                    let xy = p.uv.to_array();
                    let n = (p.normal * 127.).round().as_ivec3();
                    let bits = ((n.x & 255) | ((n.y & 255) << 8) | ((n.z & 255) << 16)) as u32;
                    Vertex {
                        point: p.pos.extend(p.material as f32).to_array(),
                        normal: [xy[0], xy[1], f32::from_bits(bits), 0.],
                    }
                }));
                let first = idx.len() as u32;
                idx.extend(m.indices.iter().map(|&i| i + base));
                ranges.push(first..idx.len() as u32);
            }
        }
        let bytes = v.len() * size_of::<Vertex>();
        if bytes as u64 > d.limits().max_storage_buffer_binding_size {
            return None;
        }
        eprintln!(
            "Геометрия биомов · {} наборов · {} вариантов · {} треугольников во всех LOD",
            catalog.variants.len(),
            catalog.forms.len(),
            idx.len() / 3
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
            slots: std::array::from_fn(|_| vec![Vec::new(); ranges.len()]),
            ranges,
        })
    }
    pub fn add(&mut self, model: Model, random: f32, lod: usize, pose: Pose) {
        let index = self.catalog.variant(model, random);
        self.slots[0][LEVELS * index + lod].push(pose);
    }
    pub fn cast(&mut self, model: Model, random: f32, lod: usize, pose: Pose, cascade: usize) {
        let index = self.catalog.variant(model, random);
        self.slots[cascade + 1][LEVELS * index + lod].push(pose);
    }
    pub fn upload(&mut self, q: &Queue) -> [Vec<Batch>; 3] {
        let mut packed = Vec::new();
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
            q.write_buffer(&self.instances, 0, bytemuck::cast_slice(&packed));
        }
        result
    }
}
