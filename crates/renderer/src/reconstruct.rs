//! Feed FSR or DLSS ungraded HDR, device depth and unjittered UV velocities.
//! Selection edges, lens effects, tone mapping and UI are applied afterwards.
mod fidelity;
use super::*;
use wgpu::{CommandEncoder, TextureUsages as Usage};

#[cfg(feature = "dlss")]
use dlss_wgpu::{DlssFeatureFlags, DlssPerfQualityMode as Quality, DlssSdk, super_resolution::*};

pub(super) struct Inputs<'a> {
    pub device: &'a Device,
    #[cfg_attr(not(feature = "dlss"), allow(dead_code))]
    pub queue: &'a Queue,
    pub targets: &'a Targets,
    pub uniform: &'a Buffer,
    pub sky: &'a TextureView,
    pub lin: &'a wgpu::Sampler,
    pub view: &'a TextureView,
    pub jitter: [f32; 2],
    pub reset: bool,
    pub clip: [f32; 2],
    pub fov: f32,
    pub ms: f32,
}

struct Images {
    color: TextureView,
    depth: TextureView,
    velocity: TextureView,
    result: TextureView,
    input_group: BindGroup,
    output_group: BindGroup,
}

impl Images {
    fn new(frame: &Inputs<'_>, prepare: &RenderPipeline, finish: &RenderPipeline) -> Self {
        let d = frame.device;
        let t = frame.targets;
        let view = |format, size, extra| {
            target(d, format, size, extra | Usage::COPY_SRC | Usage::COPY_DST)
                .create_view(&Default::default())
        };
        let color = view(HDR, t.internal_size, Usage::empty());
        let depth = view(Format::R32Float, t.internal_size, Usage::empty());
        let velocity = view(MOTION, t.internal_size, Usage::empty());
        let result = view(HDR, t.output_size, Usage::STORAGE_BINDING);
        let input_group = make_group(
            d,
            prepare,
            &[
                frame.uniform.as_entire_binding(),
                Res::TextureView(&t.hdr),
                Res::TextureView(&t.depth),
                Res::TextureView(&t.motion),
                Res::TextureView(frame.sky),
                Res::Sampler(frame.lin),
                Res::TextureView(&t.equipment_depth),
            ],
        );
        let entries = [
            (0, frame.uniform.as_entire_binding()),
            (1, Res::TextureView(&t.hdr)),
            (5, Res::Sampler(frame.lin)),
            (7, Res::TextureView(&result)),
        ]
        .map(|(binding, resource)| wgpu::BindGroupEntry { binding, resource });
        let output_group = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Camera after reconstruction"),
            layout: &finish.get_bind_group_layout(0),
            entries: &entries,
        });
        Self {
            color,
            depth,
            velocity,
            result,
            input_group,
            output_group,
        }
    }
}
enum Context {
    Fsr(Box<fidelity::Fsr>),
    #[cfg(feature = "dlss")]
    Ngx(DlssSuperResolution),
}

#[derive(Default)]
pub(super) struct Scale {
    context: Option<Context>,
    data: Option<Images>,
    passes: Option<(RenderPipeline, RenderPipeline)>,
    pub mode: UpscaleMode,
    pub active: UpscaleMode,
    pub fault: Option<String>,
    #[cfg(feature = "dlss")]
    sdk: Option<std::sync::Arc<std::sync::Mutex<DlssSdk>>>,
    #[cfg(feature = "dlss")]
    pub adapter: Option<wgpu::Adapter>,
}
impl Scale {
    pub fn reset(&mut self, mode: UpscaleMode) {
        self.context = None;
        self.data = None;
        self.mode = mode;
        self.active = mode.fallback();
        self.fault = None;
    }

    fn start(&mut self, frame: &Inputs<'_>) -> Result<()> {
        let d = frame.device;
        let t = frame.targets;
        anyhow::ensure!(
            t.internal_size.into_iter().min().unwrap_or_default() >= 64,
            "Слишком маленькое окно"
        );
        self.context = Some(match self.mode.backend() {
            Reconstructor::FidelityFx => {
                anyhow::ensure!(supports_fsr(d), "На этом адаптере недоступен FSR 3.1");
                Context::Fsr(Box::new(fidelity::Fsr::new(d, t)?))
            }
            #[cfg(feature = "dlss")]
            Reconstructor::Ngx => {
                anyhow::ensure!(self.adapter.is_some(), "Расширения NVIDIA NGX недоступны");
                if self.sdk.is_none() {
                    self.sdk = Some(DlssSdk::new(device::PROJECT, d.clone())?);
                }
                let quality = match self.mode {
                    UpscaleMode::Dlaa => Quality::Dlaa,
                    UpscaleMode::DlssPerformance => Quality::Performance,
                    UpscaleMode::DlssBalanced => Quality::Balanced,
                    UpscaleMode::DlssUltra => Quality::UltraPerformance,
                    _ => Quality::Quality,
                };
                let flags = DlssFeatureFlags::HighDynamicRange
                    | DlssFeatureFlags::LowResolutionMotionVectors
                    | DlssFeatureFlags::AutoExposure;
                let context = DlssSuperResolution::new(
                    t.output_size,
                    quality,
                    flags,
                    self.sdk.as_ref().unwrap().clone(),
                    d,
                    frame.queue,
                )?;
                let range = context.render_resolution_range();
                for i in 0..2 {
                    anyhow::ensure!(
                        (range.start()[i]..=range.end()[i]).contains(&t.internal_size[i]),
                        "Размер {:?} вне диапазона DLSS {:?}",
                        t.internal_size,
                        range
                    );
                }
                Context::Ngx(context)
            }
            _ => anyhow::bail!("Для этой сборки DLSS отключён"),
        });
        let (prepare, finish) = self.passes.get_or_insert_with(|| {
            let shader = d.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("Super resolution"),
                source: wgpu::ShaderSource::Wgsl(
                    concat!(
                        include_str!("common.wgsl"),
                        "\n",
                        include_str!("reconstruct.wgsl")
                    )
                    .into(),
                ),
            });
            (
                pipeline(
                    d,
                    &shader,
                    "quad",
                    Some("prepare"),
                    &[HDR, Format::R32Float, MOTION],
                    false,
                ),
                pipeline(d, &shader, "quad", Some("develop"), &[FINAL], false),
            )
        });
        self.data = Some(Images::new(frame, prepare, finish));
        Ok(())
    }

    fn encode(&mut self, encoder: &mut CommandEncoder, frame: &Inputs<'_>) -> Result<()> {
        if self.context.is_none() {
            self.start(frame)?;
        }
        let data = self.data.as_ref().unwrap();
        let (prepare, finish) = self.passes.as_ref().unwrap();
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Reconstruction inputs"),
                color_attachments: &[
                    color_clear(&data.color),
                    color_clear(&data.depth),
                    color_clear(&data.velocity),
                ],
                ..Default::default()
            });
            pass.set_pipeline(prepare);
            pass.set_bind_group(0, &data.input_group, &[]);
            pass.draw(0..3, 0..1);
        }
        match self.context.as_mut().unwrap() {
            Context::Fsr(fsr) => fsr.encode(encoder, frame, data)?,
            #[cfg(feature = "dlss")]
            Context::Ngx(dlss) => {
                let size = frame.targets.internal_size;
                let args = DlssSuperResolutionRenderParameters {
                    color: &data.color,
                    depth: &data.depth,
                    motion_vectors: &data.velocity,
                    exposure: DlssSuperResolutionExposure::Automatic,
                    bias: None,
                    dlss_output: &data.result,
                    reset: frame.reset,
                    jitter_offset: frame.jitter,
                    partial_texture_size: Some(size),
                    motion_vector_scale: Some(size.map(|x| x as f32)),
                };
                let commands = dlss.render(args, encoder, self.adapter.as_ref().unwrap())?;
                // NGX records outside wgpu. The encoder containing its
                // barriers and the native dispatch must be adjacent.
                let before = std::mem::replace(
                    encoder,
                    frame.device.create_command_encoder(&Default::default()),
                );
                frame.queue.submit([before.finish(), commands]);
            }
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Final grade"),
            color_attachments: &[color_clear(frame.view)],
            ..Default::default()
        });
        pass.set_pipeline(finish);
        pass.set_bind_group(0, &data.output_group, &[]);
        pass.draw(0..3, 0..1);
        Ok(())
    }

    pub fn resolve(&mut self, encoder: &mut CommandEncoder, frame: &Inputs<'_>) -> bool {
        if self.fault.is_some()
            || !matches!(
                self.mode.backend(),
                Reconstructor::Ngx | Reconstructor::FidelityFx
            )
        {
            return false;
        }
        if let Err(e) = self.encode(encoder, frame) {
            let reason = format!(
                "{} · {e}. Выбран {}",
                self.mode.title(),
                self.mode.fallback().title()
            );
            eprintln!("{reason}");
            // Drop the reconstruction targets on a permanent failure. The
            // encoder retains references to any passes already recorded.
            self.context = None;
            self.data = None;
            self.fault = Some(reason);
            self.active = self.mode.fallback();
            return false;
        }
        self.active = self.mode;
        true
    }
}

pub(super) fn supports_fsr(d: &Device) -> bool {
    d.features()
        .contains(sp_fidelity_wgpu::core_required_features())
        && d.limits().max_storage_textures_per_shader_stage >= 6
}
