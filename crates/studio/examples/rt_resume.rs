//! Regression check for switching back to ray queries after raster-only animation.
use anyhow::{Context, Result, ensure};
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
    let pt = Options {
        path_tracing: true,
        ..rt
    };
    r.draw(&scene, &camera, pt);
    let path = read_rgba8(&gpu.device, &gpu.queue, r.output())?;
    println!("Три отскока • изменённых пикселей {}", diff(&path));
    ensure!(diff(&path) > 100, "Трассировка путей не изменила кадр");

    // Put a protruding box near the camera. Its depth crosses the rifle
    // silhouette. Exclude FXAA, sharpening and shadows from this comparison.
    let mut simple = Options {
        aa: false,
        shadows: false,
        bloom: 0.,
        ..Default::default()
    };
    simple.adjust(xsource_renderer::Dial::Sharpness, 0.);
    simple.adjust(xsource_renderer::Dial::Grain, 0.);
    let held = sim.held_view(&camera).context("Не выдан карабин")?;
    let forward =
        xsource::rotation(xsource::Vec3::new(camera.pitch, camera.yaw, 0.)) * xsource::Vec3::X;
    let side = forward.cross(xsource::Vec3::Z);
    let box_id = scene.entities.len();
    let mut block = xsource::Entity::block(
        "Тумба",
        camera.pos + forward * 61. + side * 18. - xsource::Vec3::Z * 23.,
        xsource::Vec3::new(26., 33., 36.),
        0,
    );
    block.angles.y = camera.yaw;
    scene.entities.push(block);
    r.upload(&scene)?;
    let mut capture = |prop: bool, gun: bool, ao: bool| -> Result<_> {
        scene.entities[box_id].hidden = !prop;
        r.draw(
            &scene,
            &camera,
            Options {
                held: gun.then_some(held),
                ao,
                ..simple
            },
        );
        read_rgba8(&gpu.device, &gpu.queue, r.output())
    };
    let world = capture(false, false, true)?;
    let prop = capture(true, false, true)?;
    let rifle = capture(false, true, true)?;
    let both = capture(true, true, true)?;
    let plain = capture(true, true, false)?;
    let mut overlap = 0;
    let mut bleed = 0;
    let mut ao_count = 0;
    for i in (0..world.len()).step_by(4) {
        let q = i..i + 3;
        if world[q.clone()] != prop[q.clone()] && world[q.clone()] != rifle[q.clone()] {
            overlap += 1;
            bleed += usize::from(both[q.clone()] != rifle[q.clone()]);
            ao_count += usize::from(both[q.clone()] != plain[q]);
        }
    }
    println!(
        "Оружие перед пропом • перекрытие {overlap} • влияние SSAO оружия {ao_count} • влияние фона {bleed}"
    );
    ensure!(
        overlap > 100 && ao_count > 0 && bleed == 0,
        "Проверьте разделение глубины оружия и мира"
    );
    Ok(())
}
