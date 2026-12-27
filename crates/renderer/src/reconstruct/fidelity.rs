//! AMD FSR 3.1.4 via the Rust/WGSL FidelityFX port. Each view retains its
//! context and shared textures, only re-registering the external handles.
use super::*;
use sp_fidelity::{fsr3upscaler::*, types::*};
use sp_fidelity_wgpu::FfxWgpuBackend;
use std::{cell::RefCell, rc::Rc};

pub(super) fn dim([width, height]: [u32; 2]) -> FfxDimensions2D {
    FfxDimensions2D { width, height }
}
pub(super) fn coords([x, y]: [f32; 2]) -> FfxFloatCoords2D {
    FfxFloatCoords2D { x, y }
}
fn failure(code: i32) -> anyhow::Error {
    anyhow::anyhow!("FSR 3.1 · {code:#x}")
}

struct Shared {
    texture: wgpu::Texture,
    description: FfxResourceDescription,
}

impl Shared {
    fn new(backend: &FfxWgpuBackend, desc: &FfxCreateResourceDescription<'_>) -> Result<Self> {
        let texture = backend
            .ffx_create_texture_wgpu(FfxEffect::Fsr3Upscaler, desc)
            .map_err(failure)?;
        Ok(Self {
            texture,
            description: desc.resource_description,
        })
    }
    fn register(&self, backend: &mut FfxWgpuBackend, label: &str) -> FfxResource {
        backend.ffx_get_described_resource_wgpu(
            &self.texture,
            self.description,
            label,
            FFX_RESOURCE_STATE_UNORDERED_ACCESS,
        )
    }
}
pub(super) struct Fsr {
    ctx: FfxFsr3UpscalerContext,
    backend: Rc<RefCell<FfxWgpuBackend>>,
    depth: Shared,
    velocity: Shared,
    previous: Shared,
}

impl Fsr {
    pub fn new(device: &Device, t: &Targets) -> Result<Self> {
        let (backend, backend_interface) = sp_fidelity_wgpu::ffx_get_interface_wgpu(device);
        let mut ctx = FfxFsr3UpscalerContext::default();
        let desc = FfxFsr3UpscalerContextDescription {
            flags: FFX_FSR3UPSCALER_ENABLE_HIGH_DYNAMIC_RANGE
                | FFX_FSR3UPSCALER_ENABLE_AUTO_EXPOSURE,
            max_render_size: dim(t.internal_size),
            max_upscale_size: dim(t.output_size),
            fp_message: None,
            backend_interface,
        };
        ffx_fsr3_upscaler_context_create(&mut ctx, &desc).map_err(failure)?;
        let shared = ffx_fsr3_upscaler_get_shared_resource_descriptions(&ctx).map_err(failure)?;
        let depth = Shared::new(&backend.borrow(), &shared.dilated_depth)?;
        let velocity = Shared::new(&backend.borrow(), &shared.dilated_motion_vectors)?;
        let previous = Shared::new(&backend.borrow(), &shared.reconstructed_prev_nearest_depth)?;
        Ok(Self {
            ctx,
            backend,
            depth,
            velocity,
            previous,
        })
    }
    pub fn encode(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        frame: &Inputs<'_>,
        data: &Images,
    ) -> Result<()> {
        let mut b = self.backend.borrow_mut();
        let read = FFX_RESOURCE_STATE_COMPUTE_READ;
        let t = frame.targets;
        let commands = std::mem::replace(
            encoder,
            frame.device.create_command_encoder(&Default::default()),
        );
        let list = b.ffx_get_command_list_wgpu(commands);
        let desc = FfxFsr3UpscalerDispatchDescription {
            command_list: list,
            color: b.ffx_get_resource_wgpu(data.color.texture(), "HDR", read),
            depth: b.ffx_get_resource_wgpu(data.depth.texture(), "depth", read),
            motion_vectors: b.ffx_get_resource_wgpu(data.velocity.texture(), "motion", read),
            output: b.ffx_get_resource_wgpu(
                data.result.texture(),
                "output",
                FFX_RESOURCE_STATE_UNORDERED_ACCESS,
            ),
            dilated_depth: self.depth.register(&mut b, "dilated depth"),
            dilated_motion_vectors: self.velocity.register(&mut b, "dilated motion"),
            reconstructed_prev_nearest_depth: self.previous.register(&mut b, "previous depth"),
            jitter_offset: coords(frame.jitter),
            motion_vector_scale: coords(t.internal_size.map(|n| n as f32)),
            render_size: dim(t.internal_size),
            upscale_size: dim(t.output_size),
            pre_exposure: 1.,
            frame_time_delta: frame.ms,
            reset: frame.reset,
            camera_near: frame.clip[0],
            camera_far: frame.clip[1],
            camera_fov_angle_vertical: frame.fov,
            view_space_to_meters_factor: 0.0254,
            ..Default::default()
        };
        drop(b);
        let status = ffx_fsr3_upscaler_context_dispatch(&mut self.ctx, &desc);
        let mut b = self.backend.borrow_mut();
        *encoder = b
            .ffx_take_command_list_wgpu(list)
            .expect("retained FSR command list");
        if let Some(err) = b.take_job_error() {
            anyhow::bail!("FSR 3.1 · {err:?}");
        }
        status.map_err(failure)
    }
}
impl Drop for Fsr {
    fn drop(&mut self) {
        let _ = ffx_fsr3_upscaler_context_destroy(&mut self.ctx);
    }
}
