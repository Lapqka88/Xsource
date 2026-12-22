//! Forward renderer for the editor, play mode and offscreen captures.
mod atlas;
mod geometry;
pub use geometry::Stats;

use anyhow::Result;
use bytemuck::{Pod, Zeroable};
use glam::Vec3;
use wgpu::{
    BindGroup, BindingResource as Res, Buffer, Device, Queue, RenderPipeline,
    TextureFormat as Format, TextureView,
};
use xsource::{Camera, Kind, Scene};

const HDR: Format = Format::Rgba16Float;
const DEPTH: Format = Format::Depth32Float;
const FINAL: Format = Format::Rgba8Unorm;
const LIGHTS: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum View {
    #[default]
    Lit,
    Albedo,
    Normal,
    Lighting,
}
#[derive(Clone, Copy)]
pub struct Options {
    pub view: View,
    pub exposure: f32,
    pub shadows: bool,
    pub ao: bool,
    pub aa: bool,
    pub grid: bool,
    pub selected: Option<usize>,
    pub time: f32,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            view: View::Lit,
            exposure: 1.,
            shadows: true,
            ao: true,
            aa: true,
            grid: false,
            selected: None,
            time: 0.,
        }
    }
}
#[repr(C)]
#[derive(Pod, Zeroable, Clone, Copy)]
struct Uniform {
    vp: [[f32; 4]; 4],
    sun_vp: [[f32; 4]; 4],
    inv_vp: [[f32; 4]; 4],
    eye: [f32; 4],
    sun: [f32; 4],
    screen: [f32; 4],
    misc: [f32; 4],
    flags: [u32; 4],
    lights: [[[f32; 4]; 2]; LIGHTS],
}
struct Targets {
    size: [u32; 2],
    hdr: TextureView,
    depth: TextureView,
    view: TextureView,
    output: wgpu::Texture,
    group: BindGroup,
}
pub struct Renderer {
    device: Device,
    queue: Queue,
    uniform: Buffer,
    shadow: RenderPipeline,
    shadow_group: BindGroup,
    shadow_depth: TextureView,
    world: RenderPipeline,
    post: RenderPipeline,
    linear: wgpu::Sampler,
    compare: wgpu::Sampler,
    targets: Targets,
    scene: Option<World>,
}
struct World {
    geometry: geometry::Geometry,
    group: BindGroup,
    materials: Buffer,
    records: Vec<atlas::Surface>,
}
fn target(d: &Device, format: Format, [width, height]: [u32; 2]) -> wgpu::Texture {
    let mut usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT;
    if format == FINAL {
        usage |= wgpu::TextureUsages::COPY_SRC;
    }
    d.create_texture(&wgpu::TextureDescriptor {
        label: Some("Viewport"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}
fn make_group(d: &Device, p: &RenderPipeline, resources: &[Res<'_>]) -> BindGroup {
    let entries = resources
        .iter()
        .enumerate()
        .map(|(i, r)| wgpu::BindGroupEntry {
            binding: i as u32,
            resource: r.clone(),
        })
        .collect::<Vec<_>>();
    d.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Xsource pass"),
        layout: &p.get_bind_group_layout(0),
        entries: &entries,
    })
}
impl Targets {
    fn new(
        d: &Device,
        p: &RenderPipeline,
        u: &Buffer,
        sampler: &wgpu::Sampler,
        size: [u32; 2],
    ) -> Self {
        let hdr = target(d, HDR, size).create_view(&Default::default());
        let depth = target(d, DEPTH, size).create_view(&Default::default());
        let output = target(d, FINAL, size);
        let view = output.create_view(&Default::default());
        let group = make_group(
            d,
            p,
            &[
                u.as_entire_binding(),
                Res::TextureView(&hdr),
                Res::TextureView(&depth),
                Res::Sampler(sampler),
            ],
        );
        Self {
            size,
            hdr,
            depth,
            output,
            view,
            group,
        }
    }
}
fn pipeline(
    d: &Device,
    shader: &wgpu::ShaderModule,
    vs: &str,
    fs: Option<&str>,
    format: Format,
) -> RenderPipeline {
    let depth = format != FINAL;
    let bias = if fs.is_none() {
        wgpu::DepthBiasState {
            constant: 2,
            slope_scale: 2.,
            clamp: 0.,
        }
    } else {
        Default::default()
    };
    let targets = [Some(wgpu::ColorTargetState {
        format,
        blend: None,
        write_mask: wgpu::ColorWrites::ALL,
    })];
    d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(vs),
        layout: None,
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some(vs),
            compilation_options: Default::default(),
            buffers: if depth { &geometry::LAYOUTS } else { &[] },
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: depth.then_some(wgpu::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: Default::default(),
            bias,
        }),
        multisample: Default::default(),
        fragment: fs.map(|entry| wgpu::FragmentState {
            module: shader,
            entry_point: Some(entry),
            compilation_options: Default::default(),
            targets: &targets,
        }),
        multiview_mask: None,
        cache: None,
    })
}
fn colors(v: &TextureView) -> [Option<wgpu::RenderPassColorAttachment<'_>>; 1] {
    [Some(wgpu::RenderPassColorAttachment {
        view: v,
        depth_slice: None,
        resolve_target: None,
        ops: wgpu::Operations {
            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
            store: wgpu::StoreOp::Store,
        },
    })]
}
fn depth(v: &TextureView) -> Option<wgpu::RenderPassDepthStencilAttachment<'_>> {
    Some(wgpu::RenderPassDepthStencilAttachment {
        view: v,
        depth_ops: Some(wgpu::Operations {
            load: wgpu::LoadOp::Clear(1.),
            store: wgpu::StoreOp::Store,
        }),
        stencil_ops: None,
    })
}
impl Renderer {
    pub fn new(d: &Device, q: &Queue) -> Self {
        let shader = |label: &'static str, src: &str| {
            let s = format!("{}\n{}", include_str!("common.wgsl"), src);
            d.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(s.into()),
            })
        };
        let geometry = shader("Scene", include_str!("world.wgsl"));
        let post = shader("Post", include_str!("post.wgsl"));
        let world = pipeline(d, &geometry, "vs", Some("fs"), HDR);
        let shadow = pipeline(d, &geometry, "vs_shadow", None, HDR);
        let post = pipeline(d, &post, "quad", Some("resolve"), FINAL);
        let uniform = geometry::buffer(
            d,
            "Camera",
            wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            &[Uniform::zeroed()],
        );
        let linear = d.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let compare = d.create_sampler(&wgpu::SamplerDescriptor {
            compare: Some(wgpu::CompareFunction::LessEqual),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let shadow_group = make_group(d, &shadow, &[uniform.as_entire_binding()]);
        let shadow_depth = target(d, DEPTH, [2048; 2]).create_view(&Default::default());
        let targets = Targets::new(d, &post, &uniform, &linear, [8; 2]);
        Self {
            device: d.clone(),
            queue: q.clone(),
            world,
            shadow,
            shadow_group,
            shadow_depth,
            post,
            uniform,
            linear,
            compare,
            targets,
            scene: None,
        }
    }
    pub fn upload(&mut self, s: &Scene) -> Result<()> {
        s.validate()?;
        let d = &self.device;
        let q = &self.queue;
        let geometry = geometry::Geometry::new(d, s)?;
        let (atlas, records) = atlas::pack(d, q, &s.materials)?;
        let materials = geometry::buffer(
            d,
            "Materials",
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            &records,
        );
        let lm = atlas::lightmap(d, q, s.lightmap.as_deref());
        let group = make_group(
            d,
            &self.world,
            &[
                self.uniform.as_entire_binding(),
                materials.as_entire_binding(),
                Res::TextureView(&atlas),
                Res::TextureView(&lm),
                Res::Sampler(&self.linear),
                Res::TextureView(&self.shadow_depth),
                Res::Sampler(&self.compare),
            ],
        );
        self.scene = Some(World {
            geometry,
            group,
            materials,
            records,
        });
        Ok(())
    }
    pub fn resize(&mut self, size: [u32; 2]) -> bool {
        let size = size.map(|x| x.clamp(1, self.device.limits().max_texture_dimension_2d));
        if self.targets.size == size {
            return false;
        }
        self.targets = Targets::new(&self.device, &self.post, &self.uniform, &self.linear, size);
        true
    }
    pub fn view(&self) -> &TextureView {
        &self.targets.view
    }
    pub fn output(&self) -> &wgpu::Texture {
        &self.targets.output
    }
    pub fn draw(&mut self, s: &Scene, camera: &Camera, o: Options) -> Stats {
        let Some(world) = self.scene.as_mut() else {
            return Stats::default();
        };
        let [width, height] = self.targets.size.map(|i| i as f32);
        let vp = camera.matrix(width / height);
        let sun = s.sun.try_normalize().unwrap_or(Vec3::Z);
        let sun_vp = geometry::light_matrix(camera, sun);
        let mut lights = s
            .entities
            .iter()
            .filter(|e| e.kind == Kind::Light && !e.hidden)
            .map(|e| (e.pos.distance_squared(camera.pos) / e.power.max(1.), e))
            .collect::<Vec<_>>();
        lights.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut u = Uniform {
            vp: vp.to_cols_array_2d(),
            inv_vp: vp.inverse().to_cols_array_2d(),
            sun_vp: sun_vp.to_cols_array_2d(),
            eye: camera.pos.extend(o.time).to_array(),
            sun: sun.extend(s.sunlight).to_array(),
            screen: [width, height, s.haze, o.exposure],
            misc: [
                if s.lightmap.is_some() { 1. } else { 0. },
                o.grid as u32 as f32,
                0.,
                0.,
            ],
            flags: [o.view as u32, o.shadows as u32, o.ao as u32, o.aa as u32],
            lights: [[[0.; 4]; 2]; LIGHTS],
        };
        for (dst, (_, light)) in u.lights.iter_mut().zip(&lights) {
            *dst = [
                light.pos.extend(light.power).to_array(),
                light.tint.extend(1.).to_array(),
            ];
        }
        let q = &self.queue;
        let d = &self.device;
        q.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&u));
        for (r, m) in world.records.iter_mut().zip(&s.materials) {
            r.update(m);
        }
        q.write_buffer(&world.materials, 0, bytemuck::cast_slice(&world.records));
        let stats = world.geometry.update(d, q, s, vp, sun_vp, o);
        let mut encoder = d.create_command_encoder(&Default::default());
        if o.shadows {
            let mut p = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Sun shadow map"),
                color_attachments: &[],
                depth_stencil_attachment: depth(&self.shadow_depth),
                ..Default::default()
            });
            p.set_pipeline(&self.shadow);
            p.set_bind_group(0, &self.shadow_group, &[]);
            world.geometry.draw(&mut p, true);
        }
        {
            let mut p = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Forward HDR"),
                color_attachments: &colors(&self.targets.hdr),
                depth_stencil_attachment: depth(&self.targets.depth),
                ..Default::default()
            });
            p.set_pipeline(&self.world);
            p.set_bind_group(0, &world.group, &[]);
            world.geometry.draw(&mut p, false);
        }
        {
            let mut p = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Resolve"),
                color_attachments: &colors(&self.targets.view),
                ..Default::default()
            });
            p.set_pipeline(&self.post);
            p.set_bind_group(0, &self.targets.group, &[]);
            p.draw(0..3, 0..1);
        }
        q.submit([encoder.finish()]);
        stats
    }
}
