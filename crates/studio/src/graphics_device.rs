//! eframe must draw the HUD on the same adapter as the scene.
use anyhow::Result;
use eframe::egui_wgpu::{WgpuConfiguration, WgpuSetup, WgpuSetupExisting};
use xsource_renderer::GraphicsDevice;

pub(crate) fn configuration() -> Result<(WgpuConfiguration, bool)> {
    let GraphicsDevice {
        instance,
        adapter,
        device,
        queue,
        ngx,
    } = pollster::block_on(GraphicsDevice::create())?;
    let setup = WgpuSetup::Existing(WgpuSetupExisting {
        instance,
        adapter,
        device,
        queue,
    });
    Ok((
        WgpuConfiguration {
            wgpu_setup: setup,
            ..Default::default()
        },
        ngx,
    ))
}
