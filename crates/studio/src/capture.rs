mod sequence;
use super::Args;
use anyhow::Result;
use std::{path::Path, time::Instant};
use xsource::Scene;
use xsource_renderer::Renderer;

pub(super) fn run(args: &Args, scene: &mut Scene) -> Result<()> {
    let simulation =
        if xsource::coast::is_beach(scene) || xsource::wild::Config::from_scene(scene).is_some() {
            use xsource::sim::{FIXED_STEP, PlayerInput, Simulation};
            let mut sim = Simulation::start(scene);
            if let Some(c) = sim.coast.as_mut() {
                c.take = args.take;
            }
            let mut input = PlayerInput {
                yaw: sim.yaw,
                pitch: sim.pitch,
                ..Default::default()
            };
            if args.surge {
                if let Some(c) = &mut sim.coast {
                    c.water.trigger_surge();
                }
                if let Some(w) = &mut sim.wilderness {
                    anyhow::ensure!(
                        w.surge(),
                        "Выберите --start surf или --start river для волны"
                    );
                }
            }
            for _ in 0..(args.at / FIXED_STEP).round() as u32 {
                sim.step(scene, input, FIXED_STEP);
                input.yaw = sim.yaw;
                input.pitch = sim.pitch;
            }
            if args.take.is_some() && args.camera.is_none() {
                scene.camera = sim.camera(scene.camera.fov);
            }
            Some(sim)
        } else {
            None
        };
    let xsource_renderer::GraphicsDevice {
        adapter,
        device: d,
        queue: q,
        ngx,
        instance: _instance,
    } = pollster::block_on(xsource_renderer::GraphicsDevice::create())?;
    let info = adapter.get_info();
    println!(
        "GPU {} {:?} {}x{}",
        info.name, info.backend, args.size[0], args.size[1]
    );
    let mut renderer = Renderer::with_adapter(&d, &q, &adapter, ngx);
    println!(
        "RTX Ray Query: {} | Upscale: {} | {}",
        if simulation.is_none() && renderer.capabilities().ray_tracing && args.options.rtx_enabled()
        {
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
    if args.record.is_some() || args.live_frames > 0 {
        return sequence::run(
            args,
            scene,
            simulation.expect("validated outdoor scene"),
            renderer,
            &d,
            &q,
        );
    }
    let draw = |renderer: &mut Renderer| {
        renderer.draw_interpolated(scene, &scene.camera, args.options, simulation.as_ref())
    };
    let mut stats = draw(&mut renderer);
    println!(
        "Реконструкция {} · {}",
        renderer.active_upscale().title(),
        if renderer.capabilities().dlss.active {
            "NGX выполнен"
        } else {
            "wgpu"
        }
    );
    if let Some(e) = renderer.upscale_problem() {
        eprintln!("{e}");
    }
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
            draw(&mut renderer);
        }
        d.poll(wgpu::PollType::wait_indefinitely())?;
        let t = Instant::now();
        for _ in 0..args.frames {
            stats = draw(&mut renderer);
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
            stats = draw(&mut renderer);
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
    let pixels = pixels(d, q, tex)?;
    image::save_buffer(
        path,
        &pixels,
        tex.width(),
        tex.height(),
        image::ColorType::Rgba8,
    )?;
    Ok(())
}

fn pixels(d: &wgpu::Device, q: &wgpu::Queue, tex: &wgpu::Texture) -> Result<Vec<u8>> {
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
    Ok(pixels)
}
