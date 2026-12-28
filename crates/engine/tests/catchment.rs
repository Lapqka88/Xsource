use xsource::{
    Scene, Vec2, Vec3,
    sim::{
        FIXED_STEP, PlayerInput, Simulation,
        units::{to_hammer, to_meters},
    },
    wild::{Config, Landmark},
};
fn step(s: &mut Scene, m: &mut Simulation, n: usize) {
    for _ in 0..n {
        m.step(
            s,
            PlayerInput {
                pitch: m.pitch,
                yaw: m.yaw,
                ..Default::default()
            },
            FIXED_STEP,
        );
    }
}

#[test]
fn a_raised_river_bed_diverts_current_and_erodes_without_a_player() {
    let config = Config {
        span: 2048,
        ..Default::default()
    };
    let mut scene = config.scene(Landmark::River).unwrap();
    let mut sim = Simulation::start(&scene);
    let volume = sim.build_weir().unwrap();
    let p = Vec2::new(0., config.channel(0.).y);
    let w = sim.wilderness.as_ref().unwrap();
    let s = w.shore.as_ref().unwrap();
    let z = s.elevation(p);
    assert!((3.0..7.0).contains(&volume));
    assert!(s.ground.volume_error().abs() < 1e-5);
    sim.player_pos = to_hammer(Vec3::new(1005., 0., 170.));
    step(&mut scene, &mut sim, 240);
    // Changing the Workshop loadout rebuilds the scene and its colliders.
    let mut new_kit = Simulation::start(&scene);
    new_kit.player_pos = sim.player_pos;
    new_kit.noclip = true;
    new_kit.inherit_bed(&mut sim);
    let sim = new_kit;
    let w = sim.wilderness.as_ref().unwrap();
    let river = w.remote_reaches().next().unwrap();
    let a = river.water_at(p + Vec2::X * 1.35);
    let b = river.water_at(p - Vec2::X * 1.35);
    assert!(a.surface - b.surface > 0.2);
    assert!(z - river.elevation(p) > 0.02);
    assert!(river.water.suspended_m3() > 1e-3 && river.water.sediment_out_m3() > 1e-5);
    assert!(river.water.mass_error_m3().abs() < 1e-4);
    let total = river.water.coupled_error_m3(&river.ground, 0.);
    assert!(total.abs() < 5e-5, "free and bound water {total}");
    let displaced = river.water.suspended_m3() + river.water.sediment_out_m3();
    assert!((river.ground.net_transfer_m3() - displaced).abs() < 1e-5);
    assert!(river.ground.volume_error().abs() < 1e-5);
    let saved = sim.save_soil().unwrap();
    let mut restored = Simulation::start(&scene);
    restored.player_pos = sim.player_pos;
    restored.load_soil(&saved).unwrap();
    let same = restored.wilderness.as_ref().unwrap().reach_at(p).unwrap();
    assert!((same.elevation(p) - river.elevation(p)).abs() < 1e-5);
    assert_eq!(same.water_at(p).velocity, river.water_at(p).velocity);
}

#[test]
fn moving_the_window_preserves_sediment_and_excludes_preexisting_cuts() {
    let config = Config {
        seed: 731,
        span: 2048,
        ..Default::default()
    };
    let mut scene = config.scene(Landmark::River).unwrap();
    let mut sim = Simulation::start(&scene);
    sim.build_weir().unwrap();
    let middle = Vec2::new(0., config.channel(0.).y);
    let initial = sim
        .wilderness
        .as_ref()
        .unwrap()
        .reach_at(middle)
        .unwrap()
        .origin;
    step(&mut scene, &mut sim, 60);
    let s = sim.wilderness.as_ref().unwrap().reach_at(middle).unwrap();
    // The bank camera shifts the window, clipping part of the earthwork.
    assert_ne!(s.origin, initial);
    assert!(s.ground.net_transfer_m3().abs() > 0.05);
    assert!(s.water.suspended_m3() > 0.001);
    assert!(s.water.sediment_error_m3(&s.ground, 0.).abs() < 1e-5);
    let save = sim.save_soil().unwrap();
    let mut copy = Simulation::start(&scene);
    copy.player_pos = sim.player_pos;
    copy.noclip = true;
    copy.load_soil(&save).unwrap();
    let restored = copy.wilderness.as_ref().unwrap().reach_at(middle).unwrap();
    assert_eq!(restored.water.suspended_m3(), s.water.suspended_m3());
    step(&mut scene, &mut copy, 10);
    let next = copy.wilderness.as_mut().unwrap().shore.as_mut().unwrap();
    assert!(next.water.sediment_error_m3(&next.ground, 0.).abs() < 1e-5);
    let load = -next.ground.transfer(next.local(middle), 0.24, -0.003);
    assert!(load > 0.002);
    assert!(next.water.sediment_error_m3(&next.ground, 0.) > 0.002);
    assert!(
        next.water
            .sediment_error_m3(&next.ground, f64::from(load))
            .abs()
            < 1e-5
    );
}

#[test]
fn overflow_opens_a_continuous_channel_through_saturated_fill() {
    let config = Config {
        seed: 731,
        span: 2048,
        ..Default::default()
    };
    let mut scene = config.scene(Landmark::River).unwrap();
    let mut sim = Simulation::start(&scene);
    sim.build_weir().unwrap();
    let channel = config.channel(0.);
    let center = Vec2::new(0., channel.y);
    // Sample a complete 1.6 m transect at the bed spacing. A low point
    // in the middle alone is not a path through the ridge.
    let crest = |sim: &Simulation| {
        let s = sim.wilderness.as_ref().unwrap().reach_at(center).unwrap();
        (-20..=20)
            .map(|x| s.elevation(center + Vec2::X * (0.04 * x as f32)))
            .fold(f32::NEG_INFINITY, f32::max)
            - channel.level
    };
    assert!(crest(&sim) > 0.10);
    sim.player_pos = to_hammer(Vec3::new(1005., 0., 170.));
    step(&mut scene, &mut sim, 240);
    assert!(crest(&sim) > 0.04);
    step(&mut scene, &mut sim, 1560);
    let high = crest(&sim);
    let w = sim.wilderness.as_ref().unwrap();
    let river = w.remote_reaches().find(|r| r.contains(center)).unwrap();
    let water = &river.water;
    let total = water.coupled_error_m3(&river.ground, 0.);
    let solids = river.ground.net_transfer_m3() - water.suspended_m3() - water.sediment_out_m3();
    eprintln!("crest={high:.4} water={total:.8} sediment={solids:.8}");
    assert!(high < -0.07);
    for i in -10..=10 {
        let wet = river.water_at(center + Vec2::X * (0.08 * i as f32));
        assert!(wet.depth > 0.01 && wet.velocity.x < -0.1, "{i} {wet:?}");
    }
    assert!(total.abs() < 5e-5 && solids.abs() < 1e-5);
    assert!(river.ground.volume_error().abs() < 1e-5);
    assert!(water.sediment_out_m3() > 0.001);
    let save = sim.save_soil().unwrap();
    let mut restored = Simulation::start(&scene);
    restored.player_pos = sim.player_pos;
    restored.noclip = true;
    restored.load_soil(&save).unwrap();
    assert!((crest(&restored) - high).abs() < 1e-5);
    restored.river_bank().unwrap();
    step(&mut scene, &mut restored, 1);
    assert!(crest(&restored) < -0.07);
}

#[test]
fn river_keeps_running_one_kilometre_away_and_after_reload() {
    let config = Config {
        span: 2048,
        ..Default::default()
    };
    let mut scene = config.scene(Landmark::River).unwrap();
    let mut sim = Simulation::start(&scene);
    let start = sim.player_pos;
    let w = sim.wilderness.as_ref().unwrap();
    let center = w.shore.as_ref().unwrap().origin.truncate();
    let p = Vec2::new(center.x, config.channel(center.x).y);
    let sample = w.surface(p);
    assert!(sample.depth() > 0.05);
    sim.detonate(&mut scene, p.extend(sample.h + 0.01), 120.);
    let hole = sim.wilderness.as_ref().unwrap().surface(p).h;
    assert!(sample.h - hole > 0.1);
    let remote = Vec3::new(if p.x > 0. { -1005. } else { 1005. }, 0., 170.);
    sim.noclip = true;
    sim.player_pos = to_hammer(remote);
    step(&mut scene, &mut sim, 64);
    let w = sim.wilderness.as_ref().unwrap();
    let far = w.remote_reaches().next().unwrap();
    let water = far.water_at(p);
    assert!(to_meters(sim.player_pos).truncate().distance(p) > 1000.);
    assert!(far.water.age() > 1.);
    assert!(water.velocity.length() > 0.05);
    assert!(far.water.mass_error_m3().abs() < 0.0003);
    let bytes = sim.save_soil().unwrap();
    let mut copy = Simulation::start(&scene);
    copy.player_pos = sim.player_pos;
    copy.noclip = true;
    copy.load_soil(&bytes).unwrap();
    let saved = copy
        .wilderness
        .as_ref()
        .unwrap()
        .remote_reaches()
        .next()
        .unwrap();
    assert_eq!(saved.water.age(), far.water.age());
    assert_eq!(saved.water_at(p).depth, water.depth);
    assert_eq!(saved.water_at(p).velocity, water.velocity);
    assert_eq!(saved.water.suspended_m3(), far.water.suspended_m3());
    let mut bad = bytes.clone();
    *bad.last_mut().unwrap() ^= 1;
    assert!(copy.load_soil(&bad).is_err());
    assert!(copy.load_soil(&bytes[..40]).is_err());
    copy.player_pos = start;
    step(&mut scene, &mut copy, 1);
    let near = copy.wilderness.as_ref().unwrap().shore.as_ref().unwrap();
    assert!(near.water.age() > far.water.age());
    assert!((near.water_at(p).depth - water.depth).abs() < 0.08);
}
