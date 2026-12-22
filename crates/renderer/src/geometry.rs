use anyhow::{Result, ensure};
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3, Vec4};
use std::ops::Range;
use wgpu::{
    Buffer, BufferUsages as Usage, Device, Queue, RenderPass, VertexBufferLayout, util::DeviceExt,
};
use xsource::{Camera, Kind, Scene};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Vertex {
    pos: [f32; 3],
    normal: [f32; 3],
    uv: [f32; 2],
    lm: [f32; 2],
    material: u32,
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Instance {
    model: [[f32; 4]; 4],
    tint: [f32; 4],
    meta: [u32; 2],
}
pub const LAYOUTS: [Option<VertexBufferLayout<'static>>; 2] = [
    Some(VertexBufferLayout {
        array_stride: size_of::<Vertex>() as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &wgpu::vertex_attr_array![0=>Float32x3,1=>Float32x3,2=>Float32x2,3=>Float32x2,4=>Uint32],
    }),
    Some(VertexBufferLayout {
        array_stride: size_of::<Instance>() as u64,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &wgpu::vertex_attr_array![5=>Float32x4,6=>Float32x4,7=>Float32x4,8=>Float32x4,9=>Float32x4,10=>Uint32x2],
    }),
];

pub fn buffer<T: Pod>(d: &Device, label: &str, usage: Usage, data: &[T]) -> Buffer {
    d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(label),
        contents: bytemuck::cast_slice(data),
        usage,
    })
}
#[derive(Default, Debug, Clone, Copy)]
pub struct Stats {
    pub draws: usize,
    pub triangles: usize,
    pub visible: usize,
    pub total: usize,
}
struct Span {
    first: i32,
    indices: Range<u32>,
    instances: Range<u32>,
    shadow: Range<u32>,
}
pub struct Geometry {
    vertices: Buffer,
    indices: Buffer,
    instances: Buffer,
    spans: Vec<Span>,
    batches: Vec<Vec<(Instance, bool, bool)>>,
    upload: Vec<Instance>,
}
fn planes(m: Mat4) -> [Vec4; 6] {
    let [x, y, z, w] = m.transpose().to_cols_array_2d().map(Vec4::from_array);
    [w + x, w - x, w + y, w - y, z, w - z]
}
fn visible(p: &[Vec4; 6], c: Vec3, extent: Vec3) -> bool {
    p.iter()
        .all(|a| a.dot(c.extend(1.)) + a.truncate().abs().dot(extent) >= 0.)
}
impl Geometry {
    pub fn new(d: &Device, s: &Scene) -> Result<Self> {
        let mut v = Vec::new();
        let mut idx = Vec::new();
        let mut spans = Vec::new();
        for m in &s.meshes {
            let first = v.len() as i32;
            let start = idx.len() as u32;
            v.extend(m.vertices.iter().map(|a| Vertex {
                pos: a.pos.to_array(),
                normal: a.normal.to_array(),
                uv: a.uv.to_array(),
                lm: a.lm.to_array(),
                material: a.material,
            }));
            idx.extend_from_slice(&m.indices);
            spans.push(Span {
                first,
                indices: start..idx.len() as u32,
                instances: 0..0,
                shadow: 0..0,
            });
        }
        let limit = d.limits().max_buffer_size as usize;
        ensure!(
            size_of_val(v.as_slice()) <= limit && size_of_val(idx.as_slice()) <= limit,
            "Mesh data exceeds GPU buffer limit"
        );
        let batches = vec![vec![]; s.meshes.len()];
        let instances = instance_buffer(d, s.entities.len());
        Ok(Self {
            vertices: buffer(d, "Geometry", Usage::VERTEX, &v),
            indices: buffer(d, "Indices", Usage::INDEX, &idx),
            instances,
            spans,
            batches,
            upload: vec![],
        })
    }
    pub fn update(
        &mut self,
        d: &Device,
        q: &Queue,
        s: &Scene,
        camera: Mat4,
        sun: Mat4,
        o: crate::Options,
    ) -> Stats {
        let view = planes(camera);
        let shadow = planes(sun);
        for batch in &mut self.batches {
            batch.clear();
        }
        let mut stats = Stats::default();
        for (id, e) in s.entities.iter().enumerate() {
            let Some(i) = e.mesh else { continue };
            if e.hidden || e.kind == Kind::Trigger {
                continue;
            }
            stats.total += 1;
            let world = e.transform();
            let b = s.meshes[i].bounds.transformed(world);
            let c = b.center();
            let half = b.size() * 0.5;
            let in_view = visible(&view, c, half);
            let in_sun = o.shadows && visible(&shadow, c, half);
            if !in_view && !in_sun {
                continue;
            }
            let instance = Instance {
                model: world.to_cols_array_2d(),
                tint: e
                    .tint
                    .extend(if Some(id) == o.selected { 1. } else { 0. })
                    .to_array(),
                meta: [e.material.unwrap_or(u32::MAX), i as u32],
            };
            self.batches[i].push((instance, in_view, in_sun));
        }
        self.upload.clear();
        for (span, batch) in self.spans.iter_mut().zip(&self.batches) {
            let start = self.upload.len() as u32;
            self.upload
                .extend(batch.iter().filter(|b| b.1).map(|b| b.0));
            let end = self.upload.len() as u32;
            span.instances = start..end;
            if end != start {
                stats.draws += 1;
                stats.visible += span.instances.len();
                stats.triangles += span.indices.len() / 3 * span.instances.len();
            }
            self.upload
                .extend(batch.iter().filter(|b| b.2).map(|b| b.0));
            span.shadow = end..self.upload.len() as u32;
        }
        let data = bytemuck::cast_slice(&self.upload);
        if data.len() as u64 > self.instances.size() {
            self.instances = instance_buffer(d, s.entities.len());
        }
        if !data.is_empty() {
            q.write_buffer(&self.instances, 0, data);
        }
        stats
    }
    pub fn draw(&self, pass: &mut RenderPass<'_>, shadow: bool) {
        pass.set_vertex_buffer(0, self.vertices.slice(..));
        pass.set_vertex_buffer(1, self.instances.slice(..));
        pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
        for span in &self.spans {
            let r = if shadow {
                &span.shadow
            } else {
                &span.instances
            };
            if !r.is_empty() {
                pass.draw_indexed(span.indices.clone(), span.first, r.clone());
            }
        }
    }
}
fn instance_buffer(d: &Device, count: usize) -> Buffer {
    d.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Instances"),
        size: (count.max(128).next_power_of_two() * 2 * size_of::<Instance>()) as u64,
        usage: Usage::VERTEX | Usage::COPY_DST,
        mapped_at_creation: false,
    })
}

pub fn light_matrix(camera: &Camera, sun: Vec3) -> Mat4 {
    use glam::camera::rh::{proj::directx, view};
    let center = camera.pos + camera.forward() * 640.;
    let up = if sun.z.abs() > 0.98 { Vec3::Y } else { Vec3::Z };
    let v = view::look_to_mat4(Vec3::ZERO, -sun, up);
    let c = v.transform_point3(center);
    let texel = 2816. / 2048.;
    let aligned = (c / texel).round() * texel;
    directx::orthographic(-1408., 1408., -1408., 1408., 1., 7200.)
        * Mat4::from_translation(-aligned - Vec3::Z * 3600.)
        * v
}
