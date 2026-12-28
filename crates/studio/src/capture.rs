mod sequence;
use super::Args;
use anyhow::{Context, Result};
use std::{path::Path, time::Instant};
use xsource::{Scene, sim::Simulation};
use xsource_renderer::{Renderer, read_rgba8 as pixels};

pub(super) fn run(args: &Args, scene: &mut Scene) -> Result<()> {
    let outdoor =
        xsource::coast::is_beach(scene) || xsource::wild::Config::from_scene(scene).is_some();
    let simulation = if args.motion.lab.is_some() || outdoor {
        let mut sim = Simulation::start(scene);
        if args.weir {
            let volume = sim.build_weir()?;
            println!("Насыпь • перенесено {volume:.3} м³ грунта");
        }
        if let Some(c) = sim.coast.as_mut() {
            c.take = args.take;
        }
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
        args.motion.seek(scene, &mut sim, args.at)?;
        if (args.take.is_some() || args.weir) && args.camera.is_none() {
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
        if !outdoor && renderer.capabilities().ray_tracing && args.options.rtx_enabled() {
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
            simulation.context("Для записи или замера нужна симуляция сцены")?,
            renderer,
            &d,
            &q,
        );
    }
    // The test rig is already at the requested tick in the scene. The
    // procedural terrain, on the other hand, needs its live simulation.
    let simulation = simulation.filter(|_| outdoor);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::motion_lab::{Lab, MotionArgs};
    use xsource::sim::motion::{Phase, test_scene};

    #[test]
    fn shove_uses_the_absolute_tick_even_after_seeking() -> Result<()> {
        let args = MotionArgs {
            lab: Some(Lab::Mannequin),
            shove: Some(185.),
        };
        let mut scene = test_scene();
        let mut sim = Simulation::start(&scene);
        for _ in 0..24 {
            args.advance(&mut scene, &mut sim)?;
        }
        assert_eq!(sim.motion_states().next().unwrap().phase, Phase::Balancing);
        args.advance(&mut scene, &mut sim)?;
        assert_eq!(sim.motion_states().next().unwrap().phase, Phase::Bracing);
        // After the seek even an impulse that the solver would reject
        // must be ignored, including 24 ticks into the recording.
        let after_seek = MotionArgs {
            shove: Some(f32::MAX),
            ..args
        };
        for _ in 0..26 {
            after_seek.advance(&mut scene, &mut sim)?;
        }
        assert_eq!(sim.tick_count(), 51);
        Ok(())
    }

    #[test]
    fn walk_clip_waits_ninety_ticks_before_side_impact() -> Result<()> {
        let args = MotionArgs {
            lab: Some(Lab::Walk),
            shove: Some(185.),
        };
        let mut scene = Lab::Walk.scene();
        let mut sim = Simulation::start(&scene);
        args.seek(&mut scene, &mut sim, 1.5)?;
        assert_eq!(sim.tick_count(), 90);
        let before = sim.motion_states().next().unwrap();
        assert!(before.npc.is_some());
        args.advance(&mut scene, &mut sim)?;
        let after = sim.motion_states().next().unwrap();
        assert!(after.velocity_mps.y > before.velocity_mps.y + 0.5);
        assert_eq!(after.phase, Phase::Bracing);
        Ok(())
    }
}
