//! Regression check for switching back to ray queries after raster-only animation.
use anyhow::{Result, ensure};
use xsource::sim::{FIXED_STEP, PlayerInput, Simulation, motion};
use xsource_renderer::{GraphicsDevice, Options, Renderer, read_rgba8};

fn main() -> Result<()> {
    let gpu = pollster::block_on(GraphicsDevice::create())?;
    let mut r = Renderer::with_adapter(&gpu.device, &gpu.queue, &gpu.adapter, gpu.ngx);
    ensure!(
        r.capabilities().ray_tracing,
        "Адаптер не поддерживает Ray Query"
    );
    let mut scene = motion::duel_scene();
    let mut sim = Simulation::start(&scene);
    let rt = Options {
        rtx_shadows: true,
        rtx_reflections: true,
        rtx_gi: true,
        ..Default::default()
    };
    let camera = sim.camera(49.);
    let cmd = PlayerInput {
        pitch: sim.pitch,
        yaw: sim.yaw,
        ..Default::default()
    };
    r.resize([960, 540]);
    r.upload(&scene)?;
    r.draw(&scene, &camera, rt);
    for _ in 0..32 {
        sim.step(&mut scene, cmd, FIXED_STEP);
    }
    r.draw(&scene, &camera, Options::default());
    let raster = read_rgba8(&gpu.device, &gpu.queue, r.output())?;
    r.draw(&scene, &camera, rt);
    let resumed = read_rgba8(&gpu.device, &gpu.queue, r.output())?;
    r.upload(&scene)?;
    r.draw(&scene, &camera, rt);
    let fresh = read_rgba8(&gpu.device, &gpu.queue, r.output())?;
    let diff = |a: &[u8]| {
        fresh
            .as_chunks::<4>()
            .0
            .iter()
            .zip(a.as_chunks::<4>().0)
            .filter(|(p, q)| p != q)
            .count()
    };
    println!(
        "{} • 960×540 • после переключения отличаются {} пикселей • без RT отличаются {}",
        gpu.adapter.get_info().name,
        diff(&resumed),
        diff(&raster)
    );
    ensure!(
        diff(&raster) > 100 && diff(&resumed) <= 8,
        "Проверьте соответствие позы, теней и отражений после переключения"
    );
    Ok(())
}
