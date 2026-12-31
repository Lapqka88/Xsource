//! Forward HDR renderer with optional wgpu hardware ray tracing (RTX) and TAAU upscaling.
mod atlas;
pub mod beach_materials;
mod coast;
mod device;
mod dlss;
mod hd;
mod readback;
mod reconstruct;
pub use device::GraphicsDevice;
pub use readback::read_rgba8;
mod geometry;
pub mod grade;
pub use grade::{ColorGrade, Dial};
mod ordnance;
mod probes;
mod timing;
mod wild;
pub use dlss::{DlssStatus, Reconstructor, UpscaleMode, halton_jitter};
pub use geometry::Stats;

use anyhow::Result;
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};
use wgpu::{
    BindGroup, BindingResource as Res, Buffer, Device, Queue, RenderPipeline,
    TextureFormat as Format, TextureView,
};
use xsource::{Camera, Kind, Scene, sim::Simulation};

/// Read-only transforms shared by rasterization, culling, shadows and TLAS.
#[derive(Clone, Copy)]
struct RenderScene<'a> {
    scene: &'a Scene,
    eye: Vec3,
    simulation: Option<&'a Simulation>,
    coast: bool,
}

impl RenderScene<'_> {
    fn transform(self, id: usize) -> Mat4 {
        let entity = &self.scene.entities[id];
        self.simulation.map_or_else(
            || entity.transform(),
            |sim| sim.render_transform(id, entity),
        )
    }
}

const HDR: Format = Format::Rgba16Float;
const MOTION: Format = Format::Rg16Float;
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
    pub grade: ColorGrade,
    pub shadows: bool,
    pub ao: bool,
    pub aa: bool,
    pub flashlight: bool,
    pub normal_maps: bool,
    pub bloom: f32,
    pub grid: bool,
    pub selected: Option<usize>,
    pub held: Option<xsource::sim::HeldView>,
    pub secondary: Option<xsource::sim::SecondaryView>,
    pub time: f32,
    pub rtx_shadows: bool,
    pub rtx_reflections: bool,
    pub rtx_gi: bool,
    pub rtx_relight: bool,
    pub path_tracing: bool,
    pub upscale: UpscaleMode,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            view: View::Lit,
            exposure: 1.,
            grade: ColorGrade::default(),
            shadows: true,
            ao: true,
            aa: true,
            flashlight: false,
            normal_maps: true,
            bloom: 0.12,
            grid: false,
            selected: None,
            held: None,
            secondary: None,
            time: 0.,
            rtx_shadows: false,
            rtx_reflections: false,
            rtx_gi: false,
            rtx_relight: false,
            path_tracing: false,
            upscale: UpscaleMode::Off,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct HistorySettings {
    modes: [bool; 10],
    medium: [f32; 4],
    equipped: Option<usize>,
    weather: Option<xsource::sim::Weather>,
}
impl Options {
    fn history_settings(self, weather: Option<xsource::sim::Weather>) -> HistorySettings {
        HistorySettings {
            modes: [
                self.rtx_shadows,
                self.rtx_reflections,
                self.rtx_gi,
                self.rtx_relight,
                self.path_tracing,
                self.ao,
                self.normal_maps,
                self.shadows,
                self.flashlight,
                self.secondary.is_some(),
            ],
            medium: [
                self.dial(Dial::AirDensity),
                self.dial(Dial::ContactRadius),
                self.dial(Dial::Occlusion),
                self.dial(Dial::Refraction),
            ],
            equipped: self.held.map(|h| h.entity),
            weather,
        }
    }
    pub fn rtx_enabled(&self) -> bool {
        self.rtx_shadows
            || self.rtx_reflections
            || self.rtx_gi
            || self.rtx_relight
            || self.path_tracing
    }
}

#[derive(Clone, Debug)]
pub struct Capabilities {
    pub ray_tracing: bool,
    pub dlss: DlssStatus,
    pub gpu_name: String,
    pub backend: String,
}

/// Builds a wgpu DeviceDescriptor enabling hardware ray queries when the adapter supports them.
pub fn device_descriptor(adapter: &wgpu::Adapter) -> wgpu::DeviceDescriptor<'static> {
    let info = adapter.get_info();
    let adapter_limits = adapter.limits();
    let mut limits = if info.backend == wgpu::Backend::Gl {
        wgpu::Limits::downlevel_webgl2_defaults()
    } else {
        wgpu::Limits::default()
    };
    let rt = adapter
        .features()
        .contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY);
    let (required_features, experimental_features) = if rt {
        limits.max_blas_primitive_count = adapter_limits.max_blas_primitive_count;
        limits.max_blas_geometry_count = adapter_limits.max_blas_geometry_count;
        limits.max_tlas_instance_count = adapter_limits.max_tlas_instance_count;
        limits.max_acceleration_structures_per_shader_stage =
            adapter_limits.max_acceleration_structures_per_shader_stage;
        // SAFETY: EXPERIMENTAL_RAY_QUERY is checked on the adapter above and used only for
        // documented wgpu BLAS/TLAS and WGSL wgpu_ray_query APIs with runtime fallback.
        let exp = unsafe { wgpu::ExperimentalFeatures::enabled() };
        (wgpu::Features::EXPERIMENTAL_RAY_QUERY, exp)
    } else {
        (
            wgpu::Features::empty(),
            wgpu::ExperimentalFeatures::disabled(),
        )
    };
    let available = adapter.features();
    let fidelity = sp_fidelity_wgpu::features_for(available).unwrap_or_default();
    limits.max_storage_textures_per_shader_stage =
        adapter_limits.max_storage_textures_per_shader_stage.min(16);
    limits.max_sampled_textures_per_shader_stage =
        adapter_limits.max_sampled_textures_per_shader_stage.min(32);
    limits.max_storage_buffers_per_shader_stage =
        adapter_limits.max_storage_buffers_per_shader_stage.min(16);
    wgpu::DeviceDescriptor {
        label: Some("Xsource Device"),
        required_features: required_features
            | fidelity
            | (available & timing::CLOCK)
            | (available & wgpu::Features::TEXTURE_COMPRESSION_BC),
        required_limits: limits,
        experimental_features,
        ..Default::default()
    }
}

#[repr(C)]
#[derive(Pod, Zeroable, Clone, Copy)]
struct Uniform {
    vp: [[f32; 4]; 4],
    vp_unjittered: [[f32; 4]; 4],
    prev_vp: [[f32; 4]; 4],
    sun_vp: [[f32; 4]; 4],
    inv_vp: [[f32; 4]; 4],
    eye: [f32; 4],
    sun: [f32; 4],
    screen: [f32; 4],
    output_jitter: [f32; 4],
    misc: [f32; 4],
    flags: [u32; 4],
    rt_flags: [u32; 4],
    sky_rects: [[f32; 4]; 6],
    fog_color: [f32; 4],
    fog_range: [f32; 4],
    lamp: [f32; 4],
    shading: [u32; 4],
    lights: [[[f32; 4]; 2]; LIGHTS],
    grade: [[f32; 4]; 3],
    effects: [f32; 4],
}
const _: () = assert!(size_of::<Uniform>() == 1168);
const _: () = assert!(size_of::<atlas::Surface>() == 96);

#[cfg(test)]
mod shader_validation;

struct Targets {
    output_size: [u32; 2],
    internal_size: [u32; 2],
    hdr: TextureView,
    heat_source: std::sync::OnceLock<TextureView>,
    depth: TextureView,
    equipment_depth: TextureView,
    motion: TextureView,
    history: [TextureView; 2],
    history_idx: usize,
    view: TextureView,
    output: wgpu::Texture,
    post_group: BindGroup,
    taau_groups: [BindGroup; 2],
    composite: Option<Composite>,
}

// Created only for maps that request a second view. The GPU reuses the
// world, atlas, depth, motion buffer and acceleration structures.
struct Composite {
    main: TextureView,
    backdrop: TextureView,
    group: BindGroup,
}

struct World {
    geometry: geometry::Geometry,
    coast: Option<coast::Shore>,
    valley: Option<wild::Valley>,
    group: BindGroup,
    shadow_group: BindGroup,
    visibility_group: BindGroup,
    blend_group: BindGroup,
    rt_group: Option<BindGroup>,
    atlas: TextureView,
    normals: TextureView,
    lightmap: TextureView,
    materials: Buffer,
    ambient_cubes: Buffer,
    records: Vec<atlas::Surface>,
}

pub struct Renderer {
    timing: Option<timing::Timing>,
    in_flight: std::collections::VecDeque<wgpu::SubmissionIndex>,
    scale: reconstruct::Scale,
    last_draw: std::time::Instant,
    last_view: Option<(Vec3, Vec3, f32, View)>,
    device: Device,
    queue: Queue,
    uniform: Buffer,
    effects: ordnance::Effects,
    capabilities: Capabilities,
    shadow: RenderPipeline,
    visibility: RenderPipeline,
    blend: RenderPipeline,
    shadow_depth: TextureView,
    world: RenderPipeline,
    world_rt: Option<RenderPipeline>,
    post: RenderPipeline,
    compose: RenderPipeline,
    taau: RenderPipeline,
    linear: wgpu::Sampler,
    compare: wgpu::Sampler,
    sky: wgpu::Texture,
    sky_view: TextureView,
    sky_rects: [[f32; 4]; 6],
    targets: Targets,
    scene: Option<World>,
    prev_vp: Mat4,
    history_valid: bool,
    last_settings: Option<HistorySettings>,
    last_sun: Vec3,
    frame_index: u32,
}

fn target(
    d: &Device,
    format: Format,
    [width, height]: [u32; 2],
    extra_usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    let mut usage =
        wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT | extra_usage;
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
        post: &RenderPipeline,
        taau: &RenderPipeline,
        u: &Buffer,
        sampler: &wgpu::Sampler,
        sky: &TextureView,
        [output_size, internal_size]: [[u32; 2]; 2],
    ) -> Self {
        let hdr = target(d, HDR, internal_size, wgpu::TextureUsages::COPY_SRC)
            .create_view(&Default::default());
        let depth = target(d, DEPTH, internal_size, wgpu::TextureUsages::empty())
            .create_view(&Default::default());
        let equipment_depth = target(d, DEPTH, internal_size, wgpu::TextureUsages::empty())
            .create_view(&Default::default());
        let motion = target(d, MOTION, internal_size, wgpu::TextureUsages::empty())
            .create_view(&Default::default());
        let hist0 = target(d, HDR, output_size, wgpu::TextureUsages::empty())
            .create_view(&Default::default());
        let hist1 = target(d, HDR, output_size, wgpu::TextureUsages::empty())
            .create_view(&Default::default());
        let output = target(d, FINAL, output_size, wgpu::TextureUsages::empty());
        let view = output.create_view(&Default::default());
        let post_group = make_group(
            d,
            post,
            &[
                u.as_entire_binding(),
                Res::TextureView(&hdr),
                Res::TextureView(&depth),
                Res::Sampler(sampler),
                Res::TextureView(sky),
                Res::TextureView(&equipment_depth),
            ],
        );
        let taau_groups = [
            make_group(
                d,
                taau,
                &[
                    u.as_entire_binding(),
                    Res::TextureView(&hdr),
                    Res::TextureView(&depth),
                    Res::TextureView(&motion),
                    Res::TextureView(&hist1),
                    Res::Sampler(sampler),
                    Res::TextureView(sky),
                    Res::TextureView(&equipment_depth),
                ],
            ),
            make_group(
                d,
                taau,
                &[
                    u.as_entire_binding(),
                    Res::TextureView(&hdr),
                    Res::TextureView(&depth),
                    Res::TextureView(&motion),
                    Res::TextureView(&hist0),
                    Res::Sampler(sampler),
                    Res::TextureView(sky),
                    Res::TextureView(&equipment_depth),
                ],
            ),
        ];
        Self {
            output_size,
            internal_size,
            hdr,
            heat_source: Default::default(),
            depth,
            equipment_depth,
            motion,
            history: [hist0, hist1],
            history_idx: 0,
            view,
            output,
            post_group,
            taau_groups,
            composite: None,
        }
    }

    fn prepare_composite(
        &mut self,
        d: &Device,
        pipeline: &RenderPipeline,
        u: &Buffer,
        lin: &wgpu::Sampler,
    ) {
        self.composite.get_or_insert_with(|| {
            let layer = |size| {
                target(d, FINAL, size, wgpu::TextureUsages::empty())
                    .create_view(&Default::default())
            };
            let main = layer(self.output_size);
            let backdrop = layer(self.internal_size);
            let group = make_group(
                d,
                pipeline,
                &[
                    u.as_entire_binding(),
                    Res::TextureView(&main),
                    Res::TextureView(&backdrop),
                    Res::TextureView(&self.hdr),
                    Res::Sampler(lin),
                ],
            );
            Composite {
                main,
                backdrop,
                group,
            }
        });
    }
}

fn pipeline(
    d: &Device,
    shader: &wgpu::ShaderModule,
    vs: &str,
    fs: Option<&str>,
    formats: &[Format],
    use_depth: bool,
) -> RenderPipeline {
    let is_blend = matches!(fs, Some("fs_blend" | "plume_fragment" | "burst_fragment"));
    let bias = if vs.starts_with("wild_shadow")
        || matches!(vs, "vs_shadow" | "grain_shadow" | "fabric_shadow")
    {
        wgpu::DepthBiasState {
            constant: 2,
            slope_scale: 2.,
            clamp: 0.,
        }
    } else {
        Default::default()
    };
    let targets: Vec<Option<wgpu::ColorTargetState>> = formats
        .iter()
        .map(|&format| {
            Some(wgpu::ColorTargetState {
                format,
                blend: (is_blend && format == HDR)
                    .then_some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: if is_blend && format == MOTION {
                    wgpu::ColorWrites::empty()
                } else {
                    wgpu::ColorWrites::ALL
                },
            })
        })
        .collect();
    d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(vs),
        layout: None,
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some(vs),
            compilation_options: Default::default(),
            buffers: if use_depth
                && !vs.starts_with("wild_")
                && !matches!(
                    vs,
                    "wave_vertex"
                        | "sea_quad"
                        | "spray_vertex"
                        | "grain_vertex"
                        | "grain_shadow"
                        | "fabric_vertex"
                        | "fabric_shadow"
                        | "tank_vertex"
                        | "plume_vertex"
                ) {
                &geometry::LAYOUTS
            } else {
                &[]
            },
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: use_depth.then_some(wgpu::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: Some(!is_blend),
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

fn color_clear(v: &TextureView) -> Option<wgpu::RenderPassColorAttachment<'_>> {
    Some(wgpu::RenderPassColorAttachment {
        view: v,
        depth_slice: None,
        resolve_target: None,
        ops: wgpu::Operations {
            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
            store: wgpu::StoreOp::Store,
        },
    })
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
    pub fn new(d: &Device, q: &Queue, adapter_info: &wgpu::AdapterInfo) -> Self {
        let rt_supported = d
            .features()
            .contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY);
        let capabilities = Capabilities {
            ray_tracing: rt_supported,
            dlss: dlss::detect_dlss(adapter_info),
            gpu_name: adapter_info.name.clone(),
            backend: format!("{:?}", adapter_info.backend),
        };
        let shader = |label: &'static str, prefix: &str, src: &str| {
            let s = format!("{prefix}{}\n{}", include_str!("common.wgsl"), src);
            d.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(s.into()),
            })
        };
        let world_mod = shader(
            "Scene",
            "",
            concat!(
                include_str!("world.wgsl"),
                "\n",
                include_str!("raster.wgsl")
            ),
        );
        let effects = ordnance::Effects::new(
            d,
            q,
            &shader("Pressure and smoke", "", include_str!("ordnance.wgsl")),
        );
        let post_mod = shader("Post", "", include_str!("post.wgsl"));
        let compose_mod = shader("Camera composite", "", include_str!("compose.wgsl"));
        let taau_mod = shader("TAAU", "", include_str!("taau.wgsl"));
        let world = pipeline(d, &world_mod, "vs", Some("fs"), &[HDR, MOTION], true);
        let shadow = pipeline(d, &world_mod, "vs_shadow", Some("fs_shadow"), &[], true);
        let visibility = pipeline(d, &world_mod, "vs", Some("fs_depth"), &[], true);
        let blend = pipeline(d, &world_mod, "vs", Some("fs_blend"), &[HDR, MOTION], true);
        let world_rt = rt_supported.then(|| {
            let rt_mod = shader(
                "Scene RT",
                "enable wgpu_ray_query;\n",
                concat!(
                    include_str!("world.wgsl"),
                    "\n",
                    include_str!("world_rt.wgsl")
                ),
            );
            pipeline(d, &rt_mod, "vs", Some("fs"), &[HDR, MOTION], true)
        });
        let post = pipeline(d, &post_mod, "quad", Some("resolve"), &[FINAL], false);
        let compose = pipeline(d, &compose_mod, "quad", Some("compose"), &[FINAL], false);
        let taau = pipeline(d, &taau_mod, "quad", Some("resolve"), &[HDR, FINAL], false);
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
        let shadow_depth = target(d, DEPTH, [2048; 2], wgpu::TextureUsages::empty())
            .create_view(&Default::default());
        let sky = atlas::sky_array(d);
        let sky_view = sky.create_view(&Default::default());
        let targets = Targets::new(d, &post, &taau, &uniform, &linear, &sky_view, [[8; 2]; 2]);
        let _ = q;
        Self {
            device: d.clone(),
            queue: q.clone(),
            scale: Default::default(),
            timing: None,
            in_flight: Default::default(),
            last_draw: std::time::Instant::now(),
            last_view: None,
            uniform,
            effects,
            capabilities,
            shadow,
            visibility,
            blend,
            shadow_depth,
            world,
            world_rt,
            post,
            compose,
            taau,
            linear,
            compare,
            sky,
            sky_view,
            sky_rects: [[0.; 4]; 6],
            targets,
            scene: None,
            prev_vp: Mat4::IDENTITY,
            history_valid: false,
            last_settings: None,
            last_sun: Vec3::Z,
            frame_index: 0,
        }
    }

    pub fn with_adapter(d: &Device, q: &Queue, adapter: &wgpu::Adapter, ngx: bool) -> Self {
        let mut renderer = Self::new(d, q, &adapter.get_info());
        if cfg!(feature = "dlss")
            && ngx
            && renderer.capabilities.dlss.nvidia_gpu
            && adapter.get_info().backend == wgpu::Backend::Vulkan
        {
            #[cfg(feature = "dlss")]
            {
                renderer.scale.adapter = Some(adapter.clone());
            }
            renderer.capabilities.dlss.supported = true;
            renderer.capabilities.dlss.summary = "Расширения NVIDIA NGX доступны".into();
        }
        renderer
    }

    pub fn active_upscale(&self) -> UpscaleMode {
        self.scale.active
    }

    pub fn upscale_problem(&self) -> Option<&str> {
        self.scale.fault.as_deref()
    }

    pub fn supports_upscale(&self, mode: UpscaleMode) -> bool {
        match mode.backend() {
            Reconstructor::Ngx => self.capabilities.dlss.supported,
            Reconstructor::FidelityFx => reconstruct::supports_fsr(&self.device),
            _ => true,
        }
    }

    pub fn capabilities(&self) -> &Capabilities {
        &self.capabilities
    }

    pub fn internal_size(&self) -> [u32; 2] {
        self.targets.internal_size
    }

    pub fn output_size(&self) -> [u32; 2] {
        self.targets.output_size
    }

    /// Width, height and layer count of the shared color and normal atlas.
    pub fn atlas_size(&self) -> Option<[u32; 3]> {
        let size = self.scene.as_ref()?.atlas.texture().size();
        Some([size.width, size.height, size.depth_or_array_layers])
    }

    pub fn upload(&mut self, s: &Scene) -> Result<()> {
        s.validate()?;
        let d = &self.device;
        let q = &self.queue;
        let beach = xsource::coast::is_beach(s);
        let landscape = xsource::wild::Config::from_scene(s)
            .map(xsource::wild::Landscape::shared)
            .transpose()
            .map_err(anyhow::Error::msg)?;
        let geometry = geometry::Geometry::new(
            d,
            q,
            s,
            self.capabilities.ray_tracing
                && !beach
                && (landscape.is_none()
                    || s.entities
                        .iter()
                        .any(|e| e.mesh.is_some() && e.property("xsource_first_person").is_none())),
        )?;
        let (atlas, normals, records) = if let Some(bank) = &s.surface_bank {
            hd::pack(d, q, &s.materials, bank)?
        } else {
            atlas::pack(d, q, &s.materials)?
        };
        let ambient_cubes = probes::storage(d, s);
        let materials = geometry::buffer(
            d,
            "Materials",
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            &records,
        );
        let lm = atlas::lightmap(d, q, s.lightmap.as_deref());
        let shadow_group = make_group(
            d,
            &self.shadow,
            &[
                self.uniform.as_entire_binding(),
                materials.as_entire_binding(),
                Res::TextureView(&atlas),
            ],
        );
        let visibility_group = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("XHD coverage"),
            layout: &self.visibility.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: materials.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: Res::TextureView(&atlas),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: Res::Sampler(&self.linear),
                },
            ],
        });
        let blend_group = make_group(
            d,
            &self.blend,
            &[
                self.uniform.as_entire_binding(),
                materials.as_entire_binding(),
                Res::TextureView(&atlas),
                Res::TextureView(&lm),
                Res::Sampler(&self.linear),
                Res::TextureView(&normals),
            ],
        );
        // A failed import must leave the previous scene playable. Finish all
        // fallible preparation before retiring its large terrain texture banks.
        let crossing = self.scene.as_ref().is_some_and(|old| {
            (old.coast.is_some() && !beach) || (old.valley.is_some() && landscape.is_none())
        });
        if crossing {
            d.poll(wgpu::PollType::Wait {
                submission_index: Some(q.submit([])),
                timeout: None,
            })?;
            self.in_flight.clear();
        }
        self.sky_rects = atlas::upload_sky(q, &self.sky, s)?;
        if crossing {
            self.scene = None;
        }
        let coast = beach.then(|| {
            coast::Shore::new(
                d,
                q,
                s,
                self.scene.as_ref().and_then(|scene| scene.coast.as_ref()),
            )
        });
        let valley = landscape.map(|world| {
            wild::Valley::new(
                d,
                q,
                world,
                self.scene.as_ref().and_then(|s| s.valley.as_ref()),
            )
        });
        let group = make_group(
            d,
            &self.world,
            &[
                self.uniform.as_entire_binding(),
                materials.as_entire_binding(),
                Res::TextureView(&atlas),
                Res::TextureView(&lm),
                Res::Sampler(&self.linear),
                Res::TextureView(&normals),
                Res::TextureView(&self.shadow_depth),
                Res::Sampler(&self.compare),
                Res::TextureView(&self.sky_view),
                ambient_cubes.as_entire_binding(),
            ],
        );
        let rt_group = if let (Some(rt_pipe), Some(rt)) = (&self.world_rt, &geometry.rt) {
            Some(make_group(
                d,
                rt_pipe,
                &[
                    self.uniform.as_entire_binding(),
                    materials.as_entire_binding(),
                    Res::TextureView(&atlas),
                    Res::TextureView(&lm),
                    Res::Sampler(&self.linear),
                    Res::TextureView(&normals),
                    Res::TextureView(&self.shadow_depth),
                    Res::Sampler(&self.compare),
                    Res::TextureView(&self.sky_view),
                    ambient_cubes.as_entire_binding(),
                    rt.tlas.as_binding(),
                    geometry.vertices.as_entire_binding(),
                    geometry.indices.as_entire_binding(),
                    rt.instances.as_entire_binding(),
                ],
            ))
        } else {
            None
        };
        self.scene = Some(World {
            geometry,
            coast,
            valley,
            group,
            shadow_group,
            visibility_group,
            blend_group,
            rt_group,
            atlas,
            normals,
            lightmap: lm,
            materials,
            ambient_cubes,
            records,
        });
        self.history_valid = false;
        self.frame_index = 0;
        Ok(())
    }

    pub fn resize(&mut self, output_size: [u32; 2]) -> bool {
        self.resize_scaled(output_size, UpscaleMode::Off)
    }

    pub fn resize_scaled(&mut self, output_size: [u32; 2], upscale: UpscaleMode) -> bool {
        let max_dim = self.device.limits().max_texture_dimension_2d;
        let out = output_size.map(|x| x.clamp(1, max_dim));
        let internal = upscale.internal_size(out).map(|x| x.clamp(1, max_dim));
        let resize = self.targets.output_size != out || self.targets.internal_size != internal;
        if resize || upscale != self.scale.mode {
            self.scale.reset(upscale);
            self.history_valid = false;
        }
        if !resize {
            return false;
        }
        self.targets = Targets::new(
            &self.device,
            &self.post,
            &self.taau,
            &self.uniform,
            &self.linear,
            &self.sky_view,
            [out, internal],
        );
        self.history_valid = false;
        true
    }

    pub fn view(&self) -> &TextureView {
        &self.targets.view
    }

    pub fn output(&self) -> &wgpu::Texture {
        &self.targets.output
    }

    pub fn draw(&mut self, s: &Scene, camera: &Camera, o: Options) -> Stats {
        self.draw_interpolated(s, camera, o, None)
    }

    pub fn draw_interpolated(
        &mut self,
        s: &Scene,
        camera: &Camera,
        o: Options,
        simulation: Option<&Simulation>,
    ) -> Stats {
        // Offscreen rendering has no swap chain to limit outstanding uploads.
        // A completed main view also retires the secondary view before it.
        if self.in_flight.len() >= 3
            && let Some(index) = self.in_flight.pop_front()
            && let Err(error) = self.device.poll(wgpu::PollType::Wait {
                submission_index: Some(index),
                timeout: None,
            })
        {
            eprintln!("Ошибка ожидания GPU: {error}");
            self.history_valid = false;
            return Stats::default();
        }
        let frame = RenderScene {
            scene: s,
            eye: camera.pos,
            simulation,
            coast: self.scene.as_ref().is_some_and(|s| s.coast.is_some()),
        };
        let _ = self.resize_scaled(self.targets.output_size, o.upscale);
        if let Some(world) = self.scene.as_ref()
            && world.geometry.mesh_count() != s.meshes.len()
        {
            let _ = self.upload(s);
        }
        let mut extra = Stats::default();
        if let Some(view) = o.secondary {
            self.targets.prepare_composite(
                &self.device,
                &self.compose,
                &self.uniform,
                &self.linear,
            );
            // Separate submissions order all queue writes to the shared
            // uniform and instance buffers before the corresponding draw.
            extra = self.draw_view(
                frame,
                &view.camera,
                Options {
                    held: None,
                    flashlight: false,
                    selected: None,
                    grid: false,
                    ..o
                },
                true,
            );
        }
        let mut stats = self.draw_view(frame, camera, o, false);
        stats.draws += extra.draws;
        stats.triangles += extra.triangles;
        stats
    }

    fn draw_view(
        &mut self,
        frame: RenderScene<'_>,
        camera: &Camera,
        o: Options,
        backdrop: bool,
    ) -> Stats {
        let s = frame.scene;
        let Some(world) = self.scene.as_mut() else {
            return Stats::default();
        };
        let [out_w, out_h] = self.targets.output_size.map(|i| i as f32);
        let [in_w, in_h] = self.targets.internal_size.map(|i| i as f32);
        let vp_unjittered = if world.valley.is_some() {
            glam::camera::rh::proj::directx::perspective(
                camera.fov.to_radians(),
                out_w / out_h,
                3.,
                324000.,
            ) * glam::camera::rh::view::look_to_mat4(camera.pos, camera.forward(), Vec3::Z)
        } else {
            camera.matrix(out_w / out_h)
        };
        let now = std::time::Instant::now();
        let ms = (now - self.last_draw).as_secs_f32() * 1000.;
        let sun = s.sun.try_normalize().unwrap_or(Vec3::Z);
        if !backdrop {
            self.last_draw = now;
            let settings = o.history_settings(
                frame
                    .simulation
                    .and_then(|v| v.wilderness.as_ref())
                    .map(|w| w.weather),
            );
            // Cut history before publishing the uniform, so built-in and
            // external temporal passes observe the same discontinuities.
            if self.last_settings != Some(settings) || ms > 480. || self.last_sun.dot(sun) < 0.985 {
                self.history_valid = false;
                self.frame_index = 0;
            }
            self.last_sun = sun;
            self.last_settings = Some(settings);
            if let Some((pos, dir, fov, view)) = self.last_view
                && (camera.pos.distance_squared(pos) > 250_f32.powi(2)
                    || camera.forward().dot(dir) < 0.87
                    || (camera.fov - fov).abs() > 3.
                    || o.view != view)
            {
                self.history_valid = false;
            }
            self.last_view = Some((camera.pos, camera.forward(), camera.fov, o.view));
        }
        let use_temporal = !backdrop && o.upscale.is_temporal();
        let (vp, jitter) = if use_temporal {
            let j = halton_jitter(self.frame_index);
            let jm = Mat4::from_translation(Vec3::new(j[0] * 2.0 / in_w, -j[1] * 2.0 / in_h, 0.0));
            (jm * vp_unjittered, j)
        } else {
            (vp_unjittered, [0.0, 0.0])
        };
        let prev_vp = if self.history_valid {
            self.prev_vp
        } else {
            vp_unjittered
        };

        let use_rt = self.world_rt.is_some() && world.rt_group.is_some() && o.rtx_enabled();
        let sun_vp = if frame.coast {
            coast::light_matrix(camera, sun)
        } else {
            geometry::light_matrix(camera, sun)
        };
        let mut lights = s
            .entities
            .iter()
            .filter(|e| e.kind == Kind::Light && !e.hidden)
            .map(|e| (e.pos.distance_squared(camera.pos) / e.power.max(1.), e))
            .collect::<Vec<_>>();
        lights.sort_by(|a, b| a.0.total_cmp(&b.0));

        let mut u = Uniform {
            vp: vp.to_cols_array_2d(),
            vp_unjittered: vp_unjittered.to_cols_array_2d(),
            prev_vp: prev_vp.to_cols_array_2d(),
            inv_vp: vp_unjittered.inverse().to_cols_array_2d(),
            sun_vp: sun_vp.to_cols_array_2d(),
            eye: camera
                .pos
                .extend(
                    frame
                        .simulation
                        .and_then(|s| s.coast.as_ref())
                        .map_or(o.time, |c| c.water.age()),
                )
                .to_array(),
            sun: sun.extend(s.sunlight).to_array(),
            screen: [in_w, in_h, s.haze, o.dial(Dial::Exposure)],
            output_jitter: if backdrop {
                [in_w, in_h, 0., 0.]
            } else {
                [out_w, out_h, jitter[0], jitter[1]]
            },
            misc: [
                if s.lightmap.is_some() { 1. } else { 0. },
                o.grid as u32 as f32,
                self.frame_index as f32,
                // An external reconstructor does not write the TAAU targets.
                // On the first failed dispatch they contain unrelated data.
                if self.history_valid && self.scale.active.backend() == Reconstructor::Taau {
                    1.
                } else {
                    0.
                },
            ],
            flags: [o.view as u32, o.shadows as u32, o.ao as u32, o.aa as u32],
            shading: o.secondary.map_or([o.normal_maps as u32, 0, 0, 0], |v| {
                [
                    o.normal_maps as u32,
                    u32::from(v.from),
                    u32::from(v.to),
                    v.blend.clamp(0., 1.).to_bits(),
                ]
            }),
            rt_flags: if use_rt {
                [
                    o.rtx_shadows as u32,
                    o.rtx_reflections as u32,
                    if o.path_tracing { 2 } else { o.rtx_gi as u32 },
                    o.rtx_relight as u32,
                ]
            } else {
                [0; 4]
            },
            sky_rects: self.sky_rects,
            fog_color: s
                .environment
                .fog
                .map(|fog| fog.color.powf(2.2).extend(fog.density).to_array())
                .unwrap_or([0.69, 0.82, 0.94, 1.]),
            fog_range: s
                .environment
                .fog
                .map(|f| [f.start, f.end, 1., o.dial(Dial::Bloom)])
                .unwrap_or([0., 0., 0., o.dial(Dial::Bloom)]),
            lamp: camera
                .forward()
                .extend(if o.flashlight { 1. } else { 0. })
                .to_array(),
            lights: [[[0.; 4]; 2]; LIGHTS],
            grade: o.grading(),
            effects: [
                o.dial(Dial::VolumeSteps).round(),
                o.dial(Dial::Refraction),
                o.dial(Dial::ContactRadius),
                o.dial(Dial::AirDensity),
            ],
        };
        // The sky rect uses xy for dimensions. z opts a standalone
        // woodland level into low cloud motion and atmospheric scattering.
        if s.surface_bank.is_some() {
            u.sky_rects[0][2] = 1.;
            u.sky_rects[0][3] = s
                .materials
                .iter()
                .position(|m| m.style == 47 && m.surface_id().is_some())
                .map_or(0., |i| (i + 1) as f32);
        }
        let mut slots = u.lights.iter_mut();
        if let Some(sim) = frame.simulation {
            for (p, r, tint) in ordnance::lights(sim) {
                if let Some(dst) = slots.next() {
                    *dst = [p.extend(r).to_array(), tint.extend(1.).to_array()];
                }
            }
            for flash in sim
                .combat
                .flashes
                .iter()
                .rev()
                .filter(|f| f.age < 0.064)
                .take(4)
            {
                let pos = if flash.source.is_none() {
                    sim.muzzle(camera).unwrap_or(flash.origin)
                } else {
                    flash.origin
                };
                let intensity = (1. - flash.age / 0.064).powi(2);
                if let Some(dst) = slots.next() {
                    *dst = [
                        pos.extend(124.).to_array(),
                        (Vec3::new(3.2, 1.48, 0.43) * intensity)
                            .extend(1.)
                            .to_array(),
                    ];
                }
            }
        }
        for (dst, (_, light)) in slots.zip(&lights) {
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
        let mut stats = world
            .geometry
            .update(d, q, frame, [vp_unjittered, sun_vp], o, backdrop);

        let mut encoder = d.create_command_encoder(&Default::default());
        if let Some(t) = &mut self.timing {
            t.stamp(&mut encoder, !backdrop);
        }
        if use_rt {
            let blas_dirty = world.geometry.sync_meshes(q, Some(&mut encoder), s);
            let recreated = world
                .geometry
                .update_rt(d, q, &mut encoder, frame, blas_dirty);
            if recreated && let (Some(rt_pipe), Some(rt)) = (&self.world_rt, &world.geometry.rt) {
                world.rt_group = Some(make_group(
                    d,
                    rt_pipe,
                    &[
                        self.uniform.as_entire_binding(),
                        world.materials.as_entire_binding(),
                        Res::TextureView(&world.atlas),
                        Res::TextureView(&world.lightmap),
                        Res::Sampler(&self.linear),
                        Res::TextureView(&world.normals),
                        Res::TextureView(&self.shadow_depth),
                        Res::Sampler(&self.compare),
                        Res::TextureView(&self.sky_view),
                        world.ambient_cubes.as_entire_binding(),
                        rt.tlas.as_binding(),
                        world.geometry.vertices.as_entire_binding(),
                        world.geometry.indices.as_entire_binding(),
                        rt.instances.as_entire_binding(),
                    ],
                ));
            }
        } else {
            world.geometry.sync_meshes(q, None, s);
        }
        if let Some(valley) = &mut world.valley {
            valley.draw(
                camera,
                coast::Frame {
                    d,
                    q,
                    encoder: &mut encoder,
                    geometry: &world.geometry,
                    uniform: &self.uniform,
                    shadow: &self.shadow_depth,
                    compare: &self.compare,
                    linear: &self.linear,
                    targets: &self.targets,
                    frame,
                    o,
                    stats: &mut stats,
                },
            );
        } else if let Some(shore) = &mut world.coast {
            shore.draw(coast::Frame {
                d,
                q,
                encoder: &mut encoder,
                geometry: &world.geometry,
                uniform: &self.uniform,
                shadow: &self.shadow_depth,
                compare: &self.compare,
                linear: &self.linear,
                targets: &self.targets,
                frame,
                o,
                stats: &mut stats,
            });
        }
        // Valley writes HDR, motion and scene depth, including water. Keep all
        // three for ordinary actors/props and the private view-model pass.
        let outdoor = world.valley.is_some();
        let mut fx = |encoder: &mut wgpu::CommandEncoder| {
            if let Some(sim) = frame.simulation
                && (!sim.ordnance.particles.is_empty() || !sim.ordnance.decals.is_empty())
            {
                self.effects
                    .draw(d, q, encoder, &self.targets, &self.uniform, sim, s, &u);
            }
        };
        if world.coast.is_none() && (!outdoor || s.entities.iter().any(|e| e.mesh.is_some())) {
            if o.shadows && (!(use_rt && o.rtx_shadows) || s.surface_bank.is_some()) {
                let mut p = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("Sun shadow map"),
                    color_attachments: &[],
                    depth_stencil_attachment: depth(&self.shadow_depth),
                    ..Default::default()
                });
                p.set_pipeline(&self.shadow);
                p.set_bind_group(0, &world.shadow_group, &[]);
                world.geometry.draw(&mut p, geometry::Layer::Shadow);
            }
            // Draw the scaled 3D sky before the world. Preserve color and motion
            // while clearing depth, so even overlapping mountains stay behind
            // doors and windows. Sky geometry does not cast shadows into the map.
            for layer in [
                geometry::Layer::Sky,
                geometry::Layer::World,
                geometry::Layer::Equipment,
            ] {
                let sky = layer == geometry::Layer::Sky;
                let held = layer == geometry::Layer::Equipment;
                if held {
                    fx(&mut encoder);
                }
                if sky && (outdoor || !world.geometry.has_sky) || held && o.held.is_none() {
                    continue;
                }
                // Keep true scene depth for SSAO and motion reprojection. The
                // view model's private depth prevents clipping through scenery.
                let z = if held {
                    &self.targets.equipment_depth
                } else {
                    &self.targets.depth
                };
                let prepass = !sky && !held && !outdoor && s.surface_bank.is_some();
                if prepass {
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("XHD depth and foliage coverage"),
                        color_attachments: &[],
                        depth_stencil_attachment: depth(z),
                        ..Default::default()
                    });
                    pass.set_pipeline(&self.visibility);
                    pass.set_bind_group(0, &world.visibility_group, &[]);
                    world.geometry.draw(&mut pass, geometry::Layer::World);
                }
                let attachment = |v| {
                    color_clear(v).map(|mut a| {
                        if outdoor || held || (!sky && world.geometry.has_sky) {
                            a.ops.load = wgpu::LoadOp::Load;
                        }
                        a
                    })
                };
                let mut p = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some(if held {
                        "First person"
                    } else if sky {
                        "3D sky"
                    } else if use_rt {
                        "Forward HDR RT"
                    } else {
                        "Forward HDR"
                    }),
                    color_attachments: &[
                        attachment(&self.targets.hdr),
                        attachment(&self.targets.motion),
                    ],
                    depth_stencil_attachment: depth(z).map(|mut a| {
                        if (outdoor || prepass)
                            && !held
                            && let Some(ops) = &mut a.depth_ops
                        {
                            ops.load = wgpu::LoadOp::Load;
                        }
                        a
                    }),
                    ..Default::default()
                });
                // The weapon receives illumination from the scene. Its private
                // camera model is deliberately absent from the TLAS.
                if !sky
                    && use_rt
                    && let (Some(rt_pipe), Some(rt_group)) = (&self.world_rt, &world.rt_group)
                {
                    p.set_pipeline(rt_pipe);
                    p.set_bind_group(0, rt_group, &[]);
                } else {
                    p.set_pipeline(&self.world);
                    p.set_bind_group(0, &world.group, &[]);
                }
                world.geometry.draw(&mut p, layer);
                p.set_pipeline(&self.blend);
                p.set_bind_group(0, &world.blend_group, &[]);
                world.geometry.draw_transparent(&mut p, layer);
            }
        } else {
            fx(&mut encoder);
        }
        let pair = self
            .targets
            .composite
            .as_ref()
            .filter(|_| o.secondary.is_some());
        let resolved = match pair {
            Some(pair) if backdrop => &pair.backdrop,
            Some(pair) => &pair.main,
            None => &self.targets.view,
        };
        if let Some(t) = &mut self.timing {
            t.stamp(&mut encoder, !backdrop);
        }
        let mut reconstructed = false;
        if !backdrop {
            let input = reconstruct::Inputs {
                device: d,
                queue: q,
                targets: &self.targets,
                uniform: &self.uniform,
                sky: &self.sky_view,
                lin: &self.linear,
                view: resolved,
                jitter,
                reset: !self.history_valid,
                clip: if world.valley.is_some() {
                    [3., 324000.]
                } else {
                    [0.8, 65000.]
                },
                fov: camera.fov.to_radians(),
                ms: ms.clamp(1., 140.),
            };
            reconstructed = self.scale.resolve(&mut encoder, &input);
            self.capabilities.dlss.active =
                reconstructed && self.scale.active.backend() == Reconstructor::Ngx;
        }
        if reconstructed {
            self.history_valid = true;
        } else if use_temporal {
            let idx = self.targets.history_idx;
            let mut p = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("TAAU Resolve"),
                color_attachments: &[
                    color_clear(&self.targets.history[idx]),
                    color_clear(resolved),
                ],
                ..Default::default()
            });
            p.set_pipeline(&self.taau);
            p.set_bind_group(0, &self.targets.taau_groups[idx], &[]);
            p.draw(0..3, 0..1);
            self.targets.history_idx = 1 - idx;
            self.history_valid = true;
        } else {
            let mut p = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Resolve"),
                color_attachments: &[color_clear(resolved)],
                ..Default::default()
            });
            p.set_pipeline(&self.post);
            p.set_bind_group(0, &self.targets.post_group, &[]);
            p.draw(0..3, 0..1);
            if !backdrop {
                self.history_valid = false;
            }
        }
        if let Some(pair) = pair
            && !backdrop
        {
            let mut p = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Camera composite"),
                color_attachments: &[color_clear(&self.targets.view)],
                ..Default::default()
            });
            p.set_pipeline(&self.compose);
            p.set_bind_group(0, &pair.group, &[]);
            p.draw(0..3, 0..1);
        }
        if let Some(t) = &mut self.timing {
            t.stamp(&mut encoder, !backdrop);
        }
        let submitted = q.submit([encoder.finish()]);
        if !backdrop {
            self.in_flight.push_back(submitted);
            self.prev_vp = vp_unjittered;
            self.frame_index = self.frame_index.wrapping_add(1);
        }
        stats
    }
}
