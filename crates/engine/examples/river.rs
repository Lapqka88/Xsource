//! Headless river benchmark. Use the same map, seed and number of fixed
//! steps for both runs. Startup, streaming and printing are outside timings.
use std::time::Instant;
use xsource::{
    Vec2, Vec3,
    sim::{FIXED_STEP, PlayerInput, Simulation, units::to_hammer},
    wild::{Config, Landmark},
};

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let frames = args.next().map_or(Ok(240_u32), |s| s.parse())?;
    anyhow::ensure!((1..=36000).contains(&frames), "Нужно от 1 до 36000 шагов");
    let mode = args.next().unwrap_or_else(|| "far".into());
    let trace = args.next().as_deref() == Some("--trace");
    let config = Config {
        span: 2048,
        seed: 731,
        ..Default::default()
    };
    let mut scene = config.scene(Landmark::River).map_err(anyhow::Error::msg)?;
    let mut sim = Simulation::start(&scene);
    let volume = sim.build_weir()?;
    let p = Vec2::new(0., config.channel(0.).y);
    let bed = sim.wilderness.as_ref().unwrap().surface(p).h;
    match mode.as_str() {
        "far" => sim.player_pos = to_hammer(Vec3::new(1005., 0., 170.)),
        "near" => (),
        _ => anyhow::bail!("Режим far или near"),
    }
    let input = PlayerInput {
        pitch: sim.pitch,
        yaw: sim.yaw,
        ..Default::default()
    };
    const WARMUP: u32 = 60;
    let mut timings = Vec::with_capacity(frames as usize);
    for frame in 0..WARMUP + frames {
        let start = Instant::now();
        sim.step(&mut scene, input, FIXED_STEP);
        if frame >= WARMUP {
            timings.push(start.elapsed().as_secs_f64() * 1000.);
        }
        if trace && (frame + 1) % 60 == 0 {
            let s = sim.wilderness.as_ref().unwrap().reach_at(p).unwrap();
            let x = s.local(p);
            let a = s.water_at(p);
            let layer = s.ground.layers(x).pop().unwrap();
            let crest = (-20..=20)
                .map(|i| s.elevation(p + Vec2::X * i as f32 * 0.04))
                .fold(f32::NEG_INFINITY, f32::max);
            println!(
                "t={} kind={:?} dz={:.4} crest={:.4} wet={:.3} pore={:.3} depth={:.4} speed={:.3} conc={:.5} export={:.6}",
                (frame + 1) / 60,
                layer.kind,
                bed - s.elevation(p),
                crest - config.channel(0.).level,
                s.ground.wetness(x),
                layer.saturation,
                a.depth,
                a.velocity.length(),
                a.sediment,
                s.water.sediment_out_m3()
            );
        }
    }
    let w = sim.wilderness.as_ref().unwrap();
    let s = w.reach_at(p).unwrap();
    let up = s.water_at(p + Vec2::X * 1.35);
    let down = s.water_at(p - Vec2::X * 1.35);
    timings.sort_unstable_by(f64::total_cmp);
    let percentile = |n: u32| timings[((frames * n).div_ceil(100) - 1) as usize];
    println!(
        "mode={mode} seed=731 span=2048 warmup={WARMUP} frames={frames} mean_ms={:.3} p50_ms={:.3} p95_ms={:.3} p99_ms={:.3}",
        timings.iter().sum::<f64>() / f64::from(frames),
        percentile(50),
        percentile(95),
        percentile(99)
    );
    println!(
        "volume_m3={volume:.6} cores={} age={:.3} delta_h={:.6} crest_loss={:.6} depth={:.6} suspended={:.8} exported={:.8} water_error={:.9} soil_error={:.9}",
        s.ground.exposed().count(),
        s.water.age(),
        up.surface - down.surface,
        bed - s.elevation(p),
        s.water_at(p).depth,
        s.water.suspended_m3(),
        s.water.sediment_out_m3(),
        s.water.mass_error_m3(),
        s.ground.volume_error()
    );
    println!(
        "coupled_water_error={:.9} sediment_error={:.9}",
        s.water.coupled_error_m3(&s.ground, 0.),
        s.ground.net_transfer_m3() - s.water.suspended_m3() - s.water.sediment_out_m3()
    );
    Ok(())
}
