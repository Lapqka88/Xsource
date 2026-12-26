//! Repeatable headless rigid-body workload. No GPU or external assets.
use xsource::{
    Entity, Scene, Vec3,
    sim::{
        FIXED_STEP, PlayerInput, Simulation,
        units::{to_hammer, to_meters},
    },
};

fn profile(layers: usize, count: usize, warmup: usize, samples: usize) {
    let mut scene = Scene::empty_level();
    scene.entities[0].scale = to_hammer(Vec3::new(32., 32., 0.4));
    scene.entities[0].pos.z = to_hammer(-0.2_f32);
    scene.entities[1].pos = Vec3::new(-480., -480., 1.);
    for i in 0..count {
        let center = Vec3::new(
            (i / layers % 10) as f32 * 0.9 - 4.5,
            (i / layers / 10) as f32 * 0.9,
            (i % layers) as f32 * 0.42 + 0.22,
        );
        let mut cube = Entity::block("Блок", to_hammer(center), to_hammer(Vec3::splat(0.4)), 0);
        cube.properties = vec![
            ("classname".into(), "prop_physics".into()),
            ("xsource_material".into(), "concrete".into()),
            ("massoverride".into(), "10".into()),
        ];
        scene.entities.push(cube);
    }
    let mut sim = Simulation::start(&scene);
    let mut physics = Vec::with_capacity(samples);
    let mut total = Vec::with_capacity(samples);
    for t in 0..warmup + samples {
        sim.step(&mut scene, PlayerInput::default(), FIXED_STEP);
        let stats = sim.frame_stats();
        assert_eq!(stats.ticks, 1);
        if t >= warmup {
            physics.push(stats.bodies_ms);
            total.push(stats.simulation_ms);
        }
    }
    let mut top = 0.0_f32;
    for body in sim.body_states() {
        let pos = scene.entities[body.entity].pos;
        assert!(pos.is_finite() && body.velocity_mps.is_finite());
        top = top.max(to_meters(pos.z));
    }
    println!(
        "Тел {count}, слоёв {layers}, прогрев {warmup}, шагов {samples}, спят {}, верхний центр {top:.4} м",
        sim.frame_stats().sleeping_bodies
    );
    for (name, mut times) in [("Тела", physics), ("Симуляция", total)] {
        times.sort_by(f64::total_cmp);
        let percentile = |p: usize| times[(samples * p).div_ceil(100) - 1];
        println!(
            "{name} · среднее {:.4} мс · P50 {:.4} · P95 {:.4} · P99 {:.4}",
            times.iter().sum::<f64>() / samples as f64,
            percentile(50),
            percentile(95),
            percentile(99)
        );
    }
}

fn main() {
    for layers in [1, 10] {
        profile(layers, 100, 60, 600);
    }
}
