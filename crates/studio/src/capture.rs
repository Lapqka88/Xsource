use super::Args;
use anyhow::Result;
use std::{path::Path, time::Instant};
use xsource::Scene;
use xsource_renderer::Renderer;

pub(super) fn run(args: &Args, scene: &Scene) -> Result<()> {
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle().with_env());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))?;
    let info = adapter.get_info();
    println!(
        "GPU {} {:?} {}x{}",
        info.name, info.backend, args.size[0], args.size[1]
    );
    let (d, q) =
        pollster::block_on(adapter.request_device(&xsource_renderer::device_descriptor(&adapter)))?;
    let mut renderer = Renderer::new(&d, &q, &info);
    println!(
        "RTX Ray Query: {} | Upscale: {} | {}",
        if renderer.capabilities().ray_tracing && args.options.rtx_enabled() {
            "ON"
        } else {
            "OFF"
        },
        args.options.upscale.short_label(),
        renderer.capabilities().dlss.summary
    );
    renderer.resize_scaled(args.size, args.options.upscale);
    let time = Instant::now();
    renderer.upload(scene)?;
    if let Some([width, height, layers]) = renderer.atlas_size() {
        println!("Атлас материалов: {width}x{height} × {layers}");
    }
    let mut stats = renderer.draw(scene, &scene.camera, args.options);
    d.poll(wgpu::PollType::wait_indefinitely())?;
    println!(
        "Upload and first frame: {:.1} ms (internal {}x{} -> output {}x{})",
        time.elapsed().as_secs_f64() * 1000.,
        renderer.internal_size()[0],
        renderer.internal_size()[1],
        renderer.output_size()[0],
        renderer.output_size()[1]
    );
    if args.frames > 0 {
        for _ in 0..30 {
            renderer.draw(scene, &scene.camera, args.options);
        }
        d.poll(wgpu::PollType::wait_indefinitely())?;
        let t = Instant::now();
        for _ in 0..args.frames {
            stats = renderer.draw(scene, &scene.camera, args.options);
        }
        d.poll(wgpu::PollType::wait_indefinitely())?;
        let seconds = t.elapsed().as_secs_f64();
        println!(
            "{} frames in {:.3} s | {:.2} ms/frame | {:.1} FPS offscreen",
            args.frames,
            seconds,
            seconds * 1000. / args.frames as f64,
            args.frames as f64 / seconds
        );
    } else if args.render.is_some()
        && (args.options.upscale.is_temporal() || args.options.rtx_enabled())
    {
        for _ in 0..16 {
            stats = renderer.draw(scene, &scene.camera, args.options);
        }
        d.poll(wgpu::PollType::wait_indefinitely())?;
    }
    println!(
        "Visible {} / {} | {} triangles | {} main draws",
        stats.visible, stats.total, stats.triangles, stats.draws
    );
    if let Some(file) = &args.render {
        save(&d, &q, renderer.output(), file)?;
    }
    Ok(())
}

pub fn save(d: &wgpu::Device, q: &wgpu::Queue, tex: &wgpu::Texture, path: &Path) -> Result<()> {
    let extent = tex.size();
    let stride = (extent.width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = d.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Capture"),
        size: stride as u64 * extent.height as u64,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = d.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        tex.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(stride),
                rows_per_image: None,
            },
        },
        extent,
    );
    q.submit([encoder.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    buffer.map_async(wgpu::MapMode::Read, .., move |result| {
        let _ = tx.send(result);
    });
    d.poll(wgpu::PollType::wait_indefinitely())?;
    rx.recv()??;
    let data = buffer.slice(..).get_mapped_range()?;
    let pixels = data
        .chunks_exact(stride as usize)
        .flat_map(|row| row[..extent.width as usize * 4].iter().copied())
        .collect::<Vec<_>>();
    image::save_buffer(
        path,
        &pixels,
        extent.width,
        extent.height,
        image::ColorType::Rgba8,
    )?;
    Ok(())
}
