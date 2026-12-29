//! Capture only the engine colour target. No desktop, overlays or screen grabs.
//! The live benchmark intentionally excludes readback and video encoding.
use super::{Args, Renderer, Scene, pixels};
use anyhow::{Context, Result, ensure};
use std::{
    io::Write,
    path::Path,
    process::{Child, Command, Stdio},
    time::Instant,
};
use xsource::sim::{Simulation, TICK_HZ};

fn encoder(path: &Path, size: [u32; 2]) -> Result<Child> {
    ensure!(
        path.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("mp4"))
            && !path.try_exists()?,
        "Укажите новое имя файла с расширением .mp4"
    );
    let [w, h] = size;
    ensure!(
        w % 2 == 0 && h % 2 == 0,
        "Ширина и высота видео должны быть чётными"
    );
    let output = std::path::absolute(path)?;
    let executable = std::env::var_os("XSOURCE_FFMPEG").unwrap_or_else(|| "ffmpeg".into());
    let mut ffmpeg = Command::new(executable);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        ffmpeg.creation_flags(0x0800_0000);
    }
    ffmpeg
        .args([
            "-nostdin",
            "-loglevel",
            "error",
            "-n",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-s:v",
            &format!("{w}x{h}"),
            "-framerate",
            &TICK_HZ.to_string(),
            "-i",
            "pipe:0",
            "-an",
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-crf",
            "16",
            "-pix_fmt",
            "yuv420p",
            "-movflags",
            "+faststart",
        ])
        .arg(output)
        .stdin(Stdio::piped())
        .spawn()
        .context("Для записи установите FFmpeg или задайте путь к нему через XSOURCE_FFMPEG")
}

pub(super) fn run(
    args: &Args,
    scene: &mut Scene,
    mut sim: Simulation,
    mut renderer: Renderer,
    d: &wgpu::Device,
    q: &wgpu::Queue,
) -> Result<()> {
    let frames = if args.record.is_none() {
        args.live_frames
    } else if let Some(dt) = args.duration {
        (dt * TICK_HZ as f32).round() as u32
    } else {
        args.take.map_or(6 * TICK_HZ, |take| {
            take.ticks().saturating_sub(sim.tick_count()).max(1) as u32
        })
    };
    let mut movie = args
        .record
        .as_deref()
        .map(|path| encoder(path, renderer.output_size()))
        .transpose()?;
    let draw = |renderer: &mut Renderer, s: &Scene, sim: &Simulation, tick: u32| {
        let mut cam = if args.camera.is_some() || args.take.is_none() {
            s.camera
        } else {
            sim.render_camera(s.camera.fov)
        };
        if args.sweep {
            // The same path for movie and benchmark, independent of wall time.
            let phase = tick as f32 * std::f32::consts::TAU / (6 * TICK_HZ) as f32;
            cam.yaw += 42. * phase.sin();
            cam.pitch = (cam.pitch + 6. * (1. - phase.cos())).clamp(-88., 88.);
        }
        renderer.draw_interpolated(
            s,
            &cam,
            args.options,
            args.motion.lab.is_none().then_some(sim),
        )
    };
    for _ in 0..30 {
        if movie.is_none() {
            args.motion.advance(scene, &mut sim)?;
        }
        draw(&mut renderer, scene, &sim, 0);
    }
    d.poll(wgpu::PollType::wait_indefinitely())?;
    if movie.is_none() {
        renderer.start_gpu_profile(frames);
    }
    let start = Instant::now();
    let mut simulation_ms = 0.;
    let mut timings = Vec::with_capacity(frames as usize);
    let status = (|| -> Result<()> {
        for index in 0..frames {
            let frame = Instant::now();
            // A motion clip starts at the same completed tick as --render --at.
            // Live benchmarks always measure a full simulation step per frame.
            if args.motion.lab.is_none() || movie.is_none() || index > 0 {
                args.motion.advance(scene, &mut sim)?;
                simulation_ms += sim.frame_stats().simulation_ms;
            }
            draw(&mut renderer, scene, &sim, index);
            if let Some(encoder) = movie.as_mut() {
                let rgba = pixels(d, q, renderer.output())?;
                encoder
                    .stdin
                    .as_mut()
                    .context("Нет входа FFmpeg")?
                    .write_all(&rgba)?;
            }
            timings.push(frame.elapsed().as_secs_f64() * 1000.);
        }
        d.poll(wgpu::PollType::wait_indefinitely())?;
        Ok(())
    })();
    let elapsed = start.elapsed().as_secs_f64();
    if let Some(mut encoder) = movie {
        drop(encoder.stdin.take());
        let code = encoder.wait()?;
        status?;
        ensure!(code.success(), "Ошибка кодировщика FFmpeg ({code})");
        println!(
            "Записано {frames} кадров, {} Гц, {:.3} с",
            TICK_HZ,
            frames as f64 / f64::from(TICK_HZ)
        );
    } else {
        status?;
        let samples = renderer.finish_gpu_profile()?;
        if !samples.is_empty() {
            let n = samples.len() as f64;
            let avg = |k: usize| samples.iter().map(|s| s[k]).sum::<f64>() / n;
            let mut total: Vec<_> = samples.iter().map(|s| s[0] + s[1]).collect();
            total.sort_by(f64::total_cmp);
            println!(
                "GPU {} • мир {:.3} мс • реконструкция и вывод {:.3} мс • всего {:.3} мс • P95 {:.3} мс",
                samples.len(),
                avg(0),
                avg(1),
                avg(0) + avg(1),
                total[(total.len() * 95).div_ceil(100) - 1]
            );
        }
        timings.sort_by(f64::total_cmp);
        let n = f64::from(frames);
        let [w, h] = renderer.internal_size();
        println!(
            "Рендер {w}×{h} · {} · NGX {}",
            renderer.active_upscale().title(),
            if renderer.capabilities().dlss.active {
                "включён"
            } else {
                "выключен"
            }
        );
        if let Some(issue) = renderer.upscale_problem() {
            eprintln!("Реконструкция • {issue}");
        }
        let percentile = |p: usize| timings[(timings.len() * p).div_ceil(100) - 1];
        println!(
            "Live offscreen: {frames} frames in {elapsed:.3} s | {:.2} FPS | mean={:.3} ms | CPU simulation={:.3} ms | submit p95={:.3} ms | submit p99={:.3} ms | warmup=30",
            n / elapsed,
            elapsed * 1000. / n,
            simulation_ms / n,
            percentile(95),
            percentile(99)
        );
    }
    Ok(())
}
