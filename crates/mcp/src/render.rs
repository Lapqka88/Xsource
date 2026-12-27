//! A connection that only inspects or simulates maps does not need a GPU.
//! Release the render target, material packs and device after each capture.
use crate::{
    input::Render,
    session::{Session, camera_info},
};
use anyhow::{Context, Result, ensure};
use base64::prelude::*;
use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};
use rmcp::model::{CallToolResult, ContentBlock};
use serde_json::json;
use xsource::{coast, sim::Simulation, wild::Config};
use xsource_renderer::{GraphicsDevice, Options, Renderer, UpscaleMode, read_rgba8};

impl Session {
    pub fn render(&mut self, r: Render) -> Result<CallToolResult> {
        let (width, height) = (r.width.unwrap_or(960), r.height.unwrap_or(540));
        ensure!(
            (320..=1440).contains(&width) && (180..=900).contains(&height),
            "Размер кадра должен быть от 320×180 до 1440×900"
        );
        let upscale = UpscaleMode::from_cli(r.upscale.as_deref().unwrap_or("native"))
            .context("Неизвестный режим реконструкции")?;
        let (scene, game) = self.active();
        let camera = match game {
            Some(sim) if !r.editor_camera => sim.camera(scene.camera.fov),
            _ => scene.camera,
        };
        // Same initial wet ground, waves and vegetation as Studio --render.
        // An editor capture must never implicitly switch the session to play.
        let initial =
            if game.is_none() && (coast::is_beach(scene) || Config::from_scene(scene).is_some()) {
                Some(Simulation::start(scene))
            } else {
                None
            };
        let simulation = game.or(initial.as_ref());
        let opts = Options {
            upscale,
            time: game.map_or(0., |s| s.time),
            ..Default::default()
        };
        let gpu = pollster::block_on(GraphicsDevice::create())?;
        let mut renderer = Renderer::with_adapter(&gpu.device, &gpu.queue, &gpu.adapter, gpu.ngx);
        renderer.resize_scaled([width, height], upscale);
        renderer.upload(scene)?;
        let draw =
            |renderer: &mut Renderer| renderer.draw_interpolated(scene, &camera, opts, simulation);
        let mut stats = draw(&mut renderer);
        let frames = if upscale.is_temporal() { 17 } else { 1 };
        for _ in 1..frames {
            stats = draw(&mut renderer);
        }
        let rgba = read_rgba8(&gpu.device, &gpu.queue, renderer.output())?;
        let mut png = Vec::new();
        PngEncoder::new(&mut png).write_image(&rgba, width, height, ExtendedColorType::Rgba8)?;
        let caps = renderer.capabilities();
        let mut result = CallToolResult::structured(json!({
            "gpu":caps.gpu_name, "backend":caps.backend, "output":renderer.output_size(),
            "internal":renderer.internal_size(),"frames":frames,"camera":camera_info(camera),
            "triangles":stats.triangles,"draws":stats.draws,"visible":stats.visible,
            "upscale":renderer.active_upscale().title(), "dlss_active":caps.dlss.active,
            "upscale_problem":renderer.upscale_problem(),
        }));
        result.content.push(ContentBlock::image(
            BASE64_STANDARD.encode(png),
            "image/png",
        ));
        Ok(result)
    }
}
