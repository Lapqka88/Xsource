use anyhow::{Result, ensure};
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3, Vec4};
use std::{
    collections::{HashMap, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    ops::Range,
};
use wgpu::{
    AccelerationStructureFlags, AccelerationStructureGeometryFlags,
    AccelerationStructureUpdateMode, Blas, BlasBuildEntry, BlasGeometries,
    BlasGeometrySizeDescriptors, BlasTriangleGeometry, BlasTriangleGeometrySizeDescriptor, Buffer,
    BufferUsages as Usage, CommandEncoder, CreateBlasDescriptor, CreateTlasDescriptor, Device,
    Queue, RenderPass, Tlas, TlasInstance, VertexAttribute, VertexBufferLayout, VertexFormat,
    util::DeviceExt,
};
use xsource::{Camera, Kind, Scene};

/// 48-byte aligned vertex shared by rasterization and ray-tracing storage reads.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Vertex {
    pos: [f32; 3],    // offset 0
    material: u32,    // offset 12
    normal: [f32; 3], // offset 16
    _pad: u32,        // offset 28
    uv: [f32; 2],     // offset 32
    lm: [f32; 2],     // offset 40
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Instance {
    model: [[f32; 4]; 4],      // offset 0
    prev_model: [[f32; 4]; 4], // offset 64
    tint: [f32; 4],            // offset 128
    meta: [u32; 2],            // offset 144
    probe: [u32; 4],           // offset 152
}

/// 96-byte aligned metadata per TLAS instance for ray-hit shading.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct RtInstanceMeta {
    pub model: [[f32; 4]; 4], // offset 0
    pub tint: [f32; 4],       // offset 64
    pub meta: [u32; 4],       // offset 80: [first_vertex, first_index, material_override, mesh_id]
}

const VERTEX_ATTRS: [VertexAttribute; 5] = [
    VertexAttribute {
        format: VertexFormat::Float32x3,
        offset: 0,
        shader_location: 0,
    },
    VertexAttribute {
        format: VertexFormat::Uint32,
        offset: 12,
        shader_location: 4,
    },
    VertexAttribute {
        format: VertexFormat::Float32x3,
        offset: 16,
        shader_location: 1,
    },
    VertexAttribute {
        format: VertexFormat::Float32x2,
        offset: 32,
        shader_location: 2,
    },
    VertexAttribute {
        format: VertexFormat::Float32x2,
        offset: 40,
        shader_location: 3,
    },
];

const INSTANCE_ATTRS: [VertexAttribute; 11] = [
    VertexAttribute {
        format: VertexFormat::Float32x4,
        offset: 0,
        shader_location: 5,
    },
    VertexAttribute {
        format: VertexFormat::Float32x4,
        offset: 16,
        shader_location: 6,
    },
    VertexAttribute {
        format: VertexFormat::Float32x4,
        offset: 32,
        shader_location: 7,
    },
    VertexAttribute {
        format: VertexFormat::Float32x4,
        offset: 48,
        shader_location: 8,
    },
    VertexAttribute {
        format: VertexFormat::Float32x4,
        offset: 64,
        shader_location: 11,
    },
    VertexAttribute {
        format: VertexFormat::Float32x4,
        offset: 80,
        shader_location: 12,
    },
    VertexAttribute {
        format: VertexFormat::Float32x4,
        offset: 96,
        shader_location: 13,
    },
    VertexAttribute {
        format: VertexFormat::Float32x4,
        offset: 112,
        shader_location: 14,
    },
    VertexAttribute {
        format: VertexFormat::Float32x4,
        offset: 128,
        shader_location: 9,
    },
    VertexAttribute {
        format: VertexFormat::Uint32x2,
        offset: 144,
        shader_location: 10,
    },
    VertexAttribute {
        format: VertexFormat::Uint32x4,
        offset: 152,
        shader_location: 15,
    },
];

pub const LAYOUTS: [Option<VertexBufferLayout<'static>>; 2] = [
    Some(VertexBufferLayout {
        array_stride: size_of::<Vertex>() as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &VERTEX_ATTRS,
    }),
    Some(VertexBufferLayout {
        array_stride: size_of::<Instance>() as u64,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &INSTANCE_ATTRS,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Layer {
    World,
    Sky,
    Equipment,
    Shadow,
}

#[derive(Clone, Copy)]
struct BatchItem {
    data: Instance,
    layer: Option<Layer>,
    shadow: bool,
}

struct Span {
    first: i32,
    vertex_count: u32,
    indices: Range<u32>,
    ranges: [Range<u32>; 4],
    version: u64,
    blas_version: u64,
    dynamic: bool,
    has_blend: bool,
    only_blend: bool,
    size_desc: Option<BlasTriangleGeometrySizeDescriptor>,
    blas: Option<Blas>,
}

pub struct RtResources {
    pub tlas: Tlas,
    pub instances: Buffer,
    max_instances: u32,
    signature: u64,
    built_once: bool,
    meta_scratch: Vec<RtInstanceMeta>,
}

pub struct Geometry {
    pub vertices: Buffer,
    pub indices: Buffer,
    instances: Buffer,
    spans: Vec<Span>,
    batches: Vec<Vec<BatchItem>>,
    upload: Vec<Instance>,
    prev_models: HashMap<usize, Mat4>,
    light_grid: crate::probes::Grid,
    transparent: [Vec<(f32, usize, u32)>; 3],
    pub has_sky: bool,
    pub rt: Option<RtResources>,
}

pub(super) fn planes(m: Mat4) -> [Vec4; 6] {
    let [x, y, z, w] = m.transpose().to_cols_array_2d().map(Vec4::from_array);
    [w + x, w - x, w + y, w - y, z, w - z]
}

pub(super) fn visible(p: &[Vec4; 6], c: Vec3, extent: Vec3) -> bool {
    p.iter()
        .all(|a| a.dot(c.extend(1.)) + a.truncate().abs().dot(extent) >= 0.)
}

// A dash explicitly drops a non-solid decoration. A bad or missing
// index must never hide an actual surface or address a different rig.
fn detail_mesh(
    lods: &str,
    metres: f32,
    id: usize,
    base: usize,
    solid: bool,
    valid: impl Fn(usize) -> bool,
) -> Option<usize> {
    let stagger = 0.92 + 0.013 * (id % 13) as f32;
    let tier = usize::from(metres > 23. * stagger) + usize::from(metres > 78. * stagger);
    match lods.split_ascii_whitespace().nth(tier) {
        Some("-") if !solid => None,
        Some(value) => Some(value.parse().ok().filter(|&j| valid(j)).unwrap_or(base)),
        None => Some(base),
    }
}

#[test]
fn detail_levels_preserve_fallback_and_solid_geometry() {
    let select = |s: &str, d, solid| detail_mesh(s, d, 6, 3, solid, |j| j < 8);
    assert_eq!(select("4 5 6", 2., true), Some(4));
    assert_eq!(select("4 5 6", 48., true), Some(5));
    assert_eq!(select("4 5 6", 94., true), Some(6));
    assert_eq!(select("4 5 -", 94., false), None);
    for bad in ["4 5 -", "4 5 8", "4 5", "", "4 5 x"] {
        assert_eq!(select(bad, 98., true), Some(3));
    }
}

impl Geometry {
    pub fn new(d: &Device, q: &Queue, s: &Scene, rt_enabled: bool) -> Result<Self> {
        const _: () = assert!(size_of::<Vertex>() == 48);
        const _: () = assert!(size_of::<Instance>() == 168);
        const _: () = assert!(size_of::<RtInstanceMeta>() == 96);

        let mut v = Vec::new();
        let mut idx = Vec::new();
        let mut spans = Vec::new();
        for m in &s.meshes {
            let first = v.len() as i32;
            let start = idx.len() as u32;
            v.extend(m.vertices.iter().map(|a| Vertex {
                pos: a.pos.to_array(),
                material: a.material,
                normal: a.normal.to_array(),
                _pad: 0,
                uv: a.uv.to_array(),
                lm: a.lm.to_array(),
            }));
            idx.extend_from_slice(&m.indices);
            spans.push(Span {
                first,
                vertex_count: m.vertices.len() as u32,
                indices: start..idx.len() as u32,
                ranges: Default::default(),
                version: m.version,
                blas_version: m.version,
                dynamic: m.skeleton.is_some(),
                has_blend: m
                    .vertices
                    .iter()
                    .any(|v| s.materials[v.material as usize].detail.translucent),
                only_blend: m
                    .vertices
                    .iter()
                    .all(|v| s.materials[v.material as usize].detail.translucent),
                size_desc: None,
                blas: None,
            });
        }
        let limit = d.limits().max_buffer_size as usize;
        ensure!(
            size_of_val(v.as_slice()) <= limit && size_of_val(idx.as_slice()) <= limit,
            "Mesh data exceeds GPU buffer limit"
        );

        let mut v_usage = Usage::VERTEX | Usage::COPY_DST;
        let mut i_usage = Usage::INDEX;
        if rt_enabled {
            v_usage |= Usage::STORAGE | Usage::BLAS_INPUT;
            i_usage |= Usage::STORAGE | Usage::BLAS_INPUT;
        }
        let vertices = buffer(d, "Geometry", v_usage, &v);
        let indices = buffer(d, "Indices", i_usage, &idx);

        let rt = if rt_enabled {
            let mut descs = Vec::with_capacity(spans.len());
            let mut first_person_only = vec![false; spans.len()];
            for e in &s.entities {
                if e.property("xsource_first_person").is_some()
                    && let Some(slot) = e.mesh.and_then(|m| first_person_only.get_mut(m))
                {
                    *slot = true;
                }
            }
            for e in &s.entities {
                if e.property("xsource_first_person").is_none()
                    && let Some(slot) = e.mesh.and_then(|m| first_person_only.get_mut(m))
                {
                    *slot = false;
                }
            }
            for (index, span) in spans.iter_mut().enumerate() {
                if first_person_only[index] || span.indices.is_empty() || span.vertex_count == 0 {
                    descs.push(None);
                    continue;
                }
                let size_desc = BlasTriangleGeometrySizeDescriptor {
                    vertex_format: VertexFormat::Float32x3,
                    vertex_count: span.vertex_count,
                    index_format: Some(wgpu::IndexFormat::Uint32),
                    index_count: Some(span.indices.len() as u32),
                    flags: if s.surface_bank.is_some()
                        && s.meshes[index]
                            .vertices
                            .iter()
                            .any(|v| s.materials[v.material as usize].alpha_test)
                    {
                        AccelerationStructureGeometryFlags::empty()
                    } else {
                        AccelerationStructureGeometryFlags::OPAQUE
                    },
                };
                let (flags, update_mode) = if span.dynamic {
                    (
                        AccelerationStructureFlags::PREFER_FAST_BUILD
                            | AccelerationStructureFlags::ALLOW_UPDATE,
                        AccelerationStructureUpdateMode::PreferUpdate,
                    )
                } else {
                    (
                        AccelerationStructureFlags::PREFER_FAST_TRACE,
                        AccelerationStructureUpdateMode::Build,
                    )
                };
                let blas = d.create_blas(
                    &CreateBlasDescriptor {
                        label: Some("Mesh BLAS"),
                        flags,
                        update_mode,
                    },
                    BlasGeometrySizeDescriptors::Triangles {
                        descriptors: vec![size_desc.clone()],
                    },
                );
                span.size_desc = Some(size_desc.clone());
                span.blas = Some(blas);
                descs.push(Some(size_desc));
            }
            let mut entries = Vec::new();
            let mut geom_lists = Vec::with_capacity(spans.len());
            for (span, size_opt) in spans.iter().zip(descs.iter()) {
                if let (Some(_), Some(size_desc)) = (&span.blas, size_opt) {
                    geom_lists.push(Some(vec![BlasTriangleGeometry {
                        size: size_desc,
                        vertex_buffer: &vertices,
                        first_vertex: span.first as u32,
                        vertex_stride: size_of::<Vertex>() as u64,
                        index_buffer: Some(&indices),
                        first_index: Some(span.indices.start),
                        transform_buffer: None,
                        transform_buffer_offset: None,
                    }]));
                } else {
                    geom_lists.push(None);
                }
            }
            for (span, gl) in spans.iter().zip(geom_lists.iter()) {
                if let (Some(blas), Some(g)) = (&span.blas, gl) {
                    entries.push(BlasBuildEntry {
                        blas,
                        geometry: BlasGeometries::TriangleGeometries(
                            g.iter()
                                .map(|b| BlasTriangleGeometry {
                                    size: b.size,
                                    vertex_buffer: b.vertex_buffer,
                                    first_vertex: b.first_vertex,
                                    vertex_stride: b.vertex_stride,
                                    index_buffer: b.index_buffer,
                                    first_index: b.first_index,
                                    transform_buffer: None,
                                    transform_buffer_offset: None,
                                })
                                .collect(),
                        ),
                    });
                }
            }
            if !entries.is_empty() {
                let mut encoder = d.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("Build BLAS"),
                });
                encoder.build_acceleration_structures(entries.iter(), std::iter::empty());
                q.submit([encoder.finish()]);
            }

            let max_limit = d.limits().max_tlas_instance_count.max(1);
            let max_instances =
                (s.entities.len().max(64).next_power_of_two() as u32).min(max_limit);
            let tlas = d.create_tlas(&CreateTlasDescriptor {
                label: Some("Scene TLAS"),
                max_instances,
                flags: AccelerationStructureFlags::PREFER_FAST_TRACE,
                update_mode: AccelerationStructureUpdateMode::Build,
            });
            let inst_buf = rt_instance_buffer(d, max_instances as usize);
            Some(RtResources {
                tlas,
                instances: inst_buf,
                max_instances,
                signature: 0,
                built_once: false,
                meta_scratch: Vec::new(),
            })
        } else {
            None
        };

        let batches = vec![vec![]; s.meshes.len()];
        let instances = instance_buffer(d, s.entities.len());
        Ok(Self {
            vertices,
            indices,
            instances,
            spans,
            batches,
            transparent: Default::default(),
            has_sky: false,
            upload: vec![],
            prev_models: HashMap::new(),
            light_grid: crate::probes::Grid::new(s),
            rt,
        })
    }

    pub fn mesh_count(&self) -> usize {
        self.spans.len()
    }

    pub fn sync_meshes(
        &mut self,
        q: &Queue,
        encoder: Option<&mut CommandEncoder>,
        s: &Scene,
    ) -> bool {
        let mut dirty_blas = Vec::new();
        for (idx, (span, mesh)) in self.spans.iter_mut().zip(s.meshes.iter()).enumerate() {
            if span.vertex_count as usize != mesh.vertices.len() {
                continue;
            }
            // Raster updates can occur for many frames while RT is off. A
            // different revision tracks which pose the GPU actually built.
            if encoder.is_some()
                && span.blas_version != mesh.version
                && span.blas.is_some()
                && span.size_desc.is_some()
            {
                dirty_blas.push(idx);
                span.blas_version = mesh.version;
            }
            if span.version == mesh.version {
                continue;
            }
            let verts: Vec<Vertex> = mesh
                .vertices
                .iter()
                .map(|a| Vertex {
                    pos: a.pos.to_array(),
                    material: a.material,
                    normal: a.normal.to_array(),
                    _pad: 0,
                    uv: a.uv.to_array(),
                    lm: a.lm.to_array(),
                })
                .collect();
            let byte_offset = (span.first as u64) * (size_of::<Vertex>() as u64);
            q.write_buffer(&self.vertices, byte_offset, bytemuck::cast_slice(&verts));
            span.version = mesh.version;
        }
        if dirty_blas.is_empty() {
            return false;
        }
        if let Some(enc) = encoder {
            let entries: Vec<BlasBuildEntry<'_>> = dirty_blas
                .iter()
                .filter_map(|&idx| {
                    let span = &self.spans[idx];
                    let blas = span.blas.as_ref()?;
                    let size = span.size_desc.as_ref()?;
                    Some(BlasBuildEntry {
                        blas,
                        geometry: BlasGeometries::TriangleGeometries(vec![BlasTriangleGeometry {
                            size,
                            vertex_buffer: &self.vertices,
                            first_vertex: span.first as u32,
                            vertex_stride: size_of::<Vertex>() as u64,
                            index_buffer: Some(&self.indices),
                            first_index: Some(span.indices.start),
                            transform_buffer: None,
                            transform_buffer_offset: None,
                        }]),
                    })
                })
                .collect();
            if !entries.is_empty() {
                enc.build_acceleration_structures(entries.iter(), std::iter::empty());
                return true;
            }
        }
        false
    }

    pub fn update_rt(
        &mut self,
        d: &Device,
        q: &Queue,
        encoder: &mut CommandEncoder,
        frame: crate::RenderScene<'_>,
        force_rebuild: bool,
    ) -> bool {
        let s = frame.scene;
        let Some(rt) = self.rt.as_mut() else {
            return false;
        };
        let mut hasher = DefaultHasher::new();
        let mut count = 0usize;
        for (id, e) in s.entities.iter().enumerate() {
            let Some(i) = e.mesh else { continue };
            if e.hidden || e.kind == Kind::Trigger || e.is_background() {
                continue;
            }
            if self.spans.get(i).and_then(|sp| sp.blas.as_ref()).is_none()
                || e.material.map_or(self.spans[i].only_blend, |id| {
                    s.materials[id as usize].detail.translucent
                })
            {
                continue;
            }
            id.hash(&mut hasher);
            i.hash(&mut hasher);
            let world = frame.transform(id);
            for f in world.to_cols_array() {
                f.to_bits().hash(&mut hasher);
            }
            for f in e.tint.to_array() {
                f.to_bits().hash(&mut hasher);
            }
            e.material.unwrap_or(u32::MAX).hash(&mut hasher);
            count += 1;
        }
        count.hash(&mut hasher);
        let sig = hasher.finish();
        if rt.built_once && !force_rebuild && sig == rt.signature {
            return false;
        }

        let mut recreated = false;
        let max_limit = d.limits().max_tlas_instance_count.max(1);
        let needed = (count.max(64).next_power_of_two() as u32).min(max_limit);
        if needed > rt.max_instances {
            rt.max_instances = needed;
            rt.tlas = d.create_tlas(&CreateTlasDescriptor {
                label: Some("Scene TLAS"),
                max_instances: needed,
                flags: AccelerationStructureFlags::PREFER_FAST_TRACE,
                update_mode: AccelerationStructureUpdateMode::Build,
            });
            rt.instances = rt_instance_buffer(d, needed as usize);
            recreated = true;
        }

        rt.meta_scratch.clear();
        let mut slot = 0usize;
        for (id, e) in s.entities.iter().enumerate() {
            if slot >= rt.max_instances as usize {
                break;
            }
            let Some(i) = e.mesh else { continue };
            if e.hidden || e.kind == Kind::Trigger || e.is_background() {
                continue;
            }
            let Some(span) = self.spans.get(i) else {
                continue;
            };
            let Some(blas) = &span.blas else {
                continue;
            };
            if e.material.map_or(span.only_blend, |id| {
                s.materials[id as usize].detail.translucent
            }) {
                continue;
            }
            let world = frame.transform(id);
            let row_major = world.transpose().to_cols_array();
            let mut transform = [0.0_f32; 12];
            transform.copy_from_slice(&row_major[0..12]);
            // Thin leaves are covered by the alpha-tested sun map. Keep
            // cutouts available for sharp reflections, not every diffuse bounce.
            let mask = if span
                .size_desc
                .as_ref()
                .is_some_and(|desc| desc.flags.is_empty())
            {
                2
            } else {
                1
            };
            rt.tlas[slot] = Some(TlasInstance::new(blas, transform, slot as u32, mask));
            rt.meta_scratch.push(RtInstanceMeta {
                model: world.to_cols_array_2d(),
                tint: e.tint.extend(1.0).to_array(),
                meta: [
                    span.first as u32,
                    span.indices.start,
                    e.material.unwrap_or(u32::MAX),
                    i as u32,
                ],
            });
            slot += 1;
        }
        for i in slot..rt.max_instances as usize {
            rt.tlas[i] = None;
        }
        if !rt.meta_scratch.is_empty() {
            q.write_buffer(&rt.instances, 0, bytemuck::cast_slice(&rt.meta_scratch));
        }
        encoder.build_acceleration_structures(std::iter::empty(), std::iter::once(&rt.tlas));
        rt.signature = sig;
        rt.built_once = true;
        recreated
    }

    pub fn update(
        &mut self,
        d: &Device,
        q: &Queue,
        frame: crate::RenderScene<'_>,
        [camera, sun]: [Mat4; 2],
        o: crate::Options,
        backdrop: bool,
    ) -> Stats {
        let s = frame.scene;
        let view = planes(camera);
        let shadow = planes(sun);
        for batch in &mut self.batches {
            batch.clear();
        }
        let mut stats = Stats::default();
        for (id, e) in s.entities.iter().enumerate() {
            let Some(i) = e.mesh else { continue };
            let held = o.held.filter(|h| {
                h.entity == id && e.hidden && e.property("xsource_first_person").is_some()
            });
            if (e.hidden && held.is_none()) || e.kind == Kind::Trigger {
                continue;
            }
            stats.total += 1;
            let world = held.map_or_else(|| frame.transform(id), |h| h.transform);
            let prev = if backdrop {
                world
            } else {
                self.prev_models.insert(id, world).unwrap_or(world)
            };
            // The collision and ray structures retain the authored mesh.
            let i = if s.surface_bank.is_some()
                && let Some(lods) = e.property("xsource_lod")
                && s.meshes[i].skeleton.is_none()
            {
                let metres = frame.eye.distance(world.w_axis.truncate()) * 0.0254;
                let Some(level) = detail_mesh(lods, metres, id, i, e.solid, |j| {
                    s.meshes.get(j).is_some_and(|m| m.skeleton.is_none())
                }) else {
                    continue;
                };
                level
            } else {
                i
            };
            let b = s.meshes[i].bounds.transformed(world);
            let c = b.center();
            let half = b.size() * 0.5;
            let in_view = held.is_some() || visible(&view, c, half);
            let is_sky = e.is_background();
            let in_sun = held.is_none() && !is_sky && o.shadows && visible(&shadow, c, half);
            if !in_view && !in_sun {
                continue;
            }
            let instance = Instance {
                model: world.to_cols_array_2d(),
                prev_model: prev.to_cols_array_2d(),
                tint: e
                    .tint
                    .extend(if held.is_some() {
                        0.4375
                    } else if Some(id) == o.selected {
                        1.
                    } else if o.secondary.is_some() && !backdrop && s.meshes[i].skeleton.is_some() {
                        0.25
                    } else {
                        0.
                    })
                    .to_array(),
                meta: [
                    e.material.unwrap_or(u32::MAX),
                    if frame.coast { id as u32 } else { i as u32 },
                ],
                probe: if !is_sky && (held.is_some() || matches!(e.kind, Kind::Prop | Kind::Door)) {
                    self.light_grid.nearest(s, id, c)
                } else {
                    [0; 4]
                },
            };
            self.batches[i].push(BatchItem {
                data: instance,
                layer: in_view.then_some(if held.is_some() {
                    Layer::Equipment
                } else if is_sky {
                    Layer::Sky
                } else {
                    Layer::World
                }),
                shadow: in_sun,
            });
        }
        self.upload.clear();
        self.has_sky = false;
        for list in &mut self.transparent {
            list.clear();
        }
        for (i, (span, batch)) in self.spans.iter_mut().zip(&self.batches).enumerate() {
            for layer in [Layer::World, Layer::Sky, Layer::Equipment, Layer::Shadow] {
                let idx = layer as usize;
                let start = self.upload.len() as u32;
                self.upload.extend(
                    batch
                        .iter()
                        .filter(|b| {
                            if layer == Layer::Shadow {
                                b.shadow
                            } else {
                                b.layer == Some(layer)
                            }
                        })
                        .map(|b| b.data),
                );
                let end = self.upload.len() as u32;
                span.ranges[idx] = start..end;
                if start == end || layer == Layer::Shadow {
                    continue;
                }
                self.has_sky |= layer == Layer::Sky;
                stats.draws += 1;
                stats.visible += span.ranges[idx].len();
                stats.triangles += span.indices.len() / 3 * span.ranges[idx].len();
                for instance_id in start..end {
                    let inst = &self.upload[instance_id as usize];
                    if s.materials
                        .get(inst.meta[0] as usize)
                        .map_or(span.has_blend, |m| m.detail.translucent)
                    {
                        let world = Mat4::from_cols_array_2d(&inst.model);
                        let center = world.transform_point3(s.meshes[i].bounds.center());
                        self.transparent[idx].push((
                            (camera * center.extend(1.)).w,
                            i,
                            instance_id,
                        ));
                    }
                }
            }
        }
        for list in &mut self.transparent {
            list.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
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

    pub fn draw_transparent(&self, pass: &mut RenderPass<'_>, layer: Layer) {
        let Some(list) = self.transparent.get(layer as usize) else {
            return;
        };
        for &(_, mesh, instance) in list {
            let span = &self.spans[mesh];
            pass.draw_indexed(span.indices.clone(), span.first, instance..instance + 1);
        }
    }

    pub fn draw(&self, pass: &mut RenderPass<'_>, layer: Layer) {
        pass.set_vertex_buffer(0, self.vertices.slice(..));
        pass.set_vertex_buffer(1, self.instances.slice(..));
        pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
        for span in &self.spans {
            let r = &span.ranges[layer as usize];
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

fn rt_instance_buffer(d: &Device, count: usize) -> Buffer {
    d.create_buffer(&wgpu::BufferDescriptor {
        label: Some("RT Instances"),
        size: (count.max(64) * size_of::<RtInstanceMeta>()) as u64,
        usage: Usage::STORAGE | Usage::COPY_DST,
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
