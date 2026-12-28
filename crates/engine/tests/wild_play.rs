use xsource::{
    Scene, Vec2, Vec3,
    sim::{
        CoastInput, FIXED_STEP, PlayerInput, Simulation,
        units::{to_hammer, to_meters},
    },
    wild::{Config, Landmark, Layout, VISITS},
};
fn start(mark: Landmark) -> (Scene, Simulation) {
    let scene = Config {
        span: 1024,
        ..Default::default()
    }
    .scene(mark)
    .unwrap();
    let sim = Simulation::start(&scene);
    (scene, sim)
}
fn tick(s: &mut Scene, m: &mut Simulation, i: PlayerInput, n: usize) {
    for _ in 0..n {
        m.step(s, i, FIXED_STEP);
    }
}
#[test]
fn walked_spawns_share_the_surface_and_load_matching_shapes() {
    let (mut s, mut m) = start(Landmark::Vista);
    assert!(m.noclip);
    let world = m.wilderness.as_ref().unwrap().world.clone();
    for (i, &mark) in VISITS.iter().enumerate() {
        let (p, yaw, pitch) = world.config.view(mark);
        tick(
            &mut s,
            &mut m,
            PlayerInput {
                slot: (i + 1) as u8,
                ..Default::default()
            },
            1,
        );
        assert!(
            to_meters(m.render_camera(62.).pos).distance(p + Vec3::Z * to_meters(m.eye_height))
                < 0.015
        );
        assert_eq!(m.noclip, mark == Landmark::Vista);
        let input = PlayerInput {
            yaw,
            pitch,
            ..Default::default()
        };
        tick(&mut s, &mut m, input, 40);
        let w = m.wilderness.as_ref().unwrap();
        assert!((4..=9).contains(&w.resident_tiles()));
        let mut count = 0;
        for i in world.tile_ids(p.truncate(), 20.) {
            for o in world.trees_in(i) {
                assert!(w.has_collider(o.id));
                count += 1;
            }
            world.scatter(i, |o| {
                assert!(w.has_collider(o.id));
                count += 1;
            });
        }
        assert!(w.resident_objects() >= count);
        let feet = to_meters(m.player_pos);
        if !m.noclip {
            assert!(m.grounded);
            assert!((feet.z - world.at(feet.truncate()).h).abs() < 0.001);
            tick(
                &mut s,
                &mut m,
                PlayerInput {
                    jump: true,
                    ..input
                },
                1,
            );
            assert!(to_meters(m.player_vel.z) > 3.);
        }
    }
}
#[test]
fn trunk_blocks_the_player_falls_by_gravity_and_persists_across_streaming() {
    // The original map and a low-density temperate stand both have a
    // clear fall sector. A full stand can catch a released crown on its way.
    for (layout, density) in [
        (Layout::Original, 1.),
        (Layout::Lowlands, 0.12),
        (Layout::Highlands, 0.12),
    ] {
        fell_at_spawn(
            Config {
                span: 1024,
                layout,
                density,
                ..Config::default()
            },
            true,
        );
    }
}
#[test]
fn full_stand_transfers_the_released_tree_to_physics_even_if_caught() {
    fell_at_spawn(
        Config {
            span: 1024,
            ..Config::default()
        },
        false,
    );
}
fn fell_at_spawn(c: Config, clear: bool) {
    let mut s = c.scene(Landmark::Forest).unwrap();
    let mut m = Simulation::start(&s);
    let world = m.wilderness.as_ref().unwrap().world.clone();
    let place = to_meters(m.player_pos);
    let oak = world
        .trees
        .iter()
        .filter(|o| o.pos.distance(place) < 20. && o.radius > 0.082)
        .min_by(|a, b| {
            a.pos
                .distance_squared(place)
                .total_cmp(&b.pos.distance_squared(place))
        })
        .copied()
        .unwrap();
    let approach = (oak.pos - place).truncate().normalize();
    let xy = oak.pos.truncate() - approach * 1.35;
    m.player_pos = to_hammer(xy.extend(world.at(xy).h));
    // Continue aiming at the bole: on sloping terrain the capsule slides
    // tangentially and walking at a fixed heading can take us past a tree.
    let mut input = PlayerInput::default();
    for _ in 0..90 {
        let aim = oak.pos.truncate() - to_meters(m.player_pos).truncate();
        input.yaw = aim.to_angle().to_degrees();
        tick(
            &mut s,
            &mut m,
            PlayerInput {
                forward: 1.,
                ..input
            },
            1,
        );
    }
    // A leaning leader can touch a shoulder before the foot reaches the
    // stump. Require real contact within millimetres on its collision shape.
    use rapier3d::{
        parry::{query::contact, shape::Capsule},
        prelude::Pose,
    };
    let radius = xsource::sim::Wilderness::WALK_RADIUS;
    let half = to_meters(m.height()) * 0.5;
    let player = Capsule::new_z(half - radius, radius);
    let at = Pose::from_translation(to_meters(m.player_pos) + Vec3::Z * half);
    let (base, rotation) = oak.rest_pose(&world);
    let trunk = Pose::from_parts(base, rotation);
    let gap = oak
        .timber_beams(false)
        .into_iter()
        .filter_map(|(a, b, r)| {
            contact(&at, &player, &trunk, &Capsule::new(a, b, r), 0.007)
                .unwrap()
                .map(|hit| hit.dist)
        })
        .min_by(f32::total_cmp)
        .expect("player missed the tree");
    assert!((-0.003..=0.007).contains(&gap), "tree contact gap {gap} m");
    assert_eq!(m.wilderness.as_ref().unwrap().focus.unwrap().id, oak.id);
    for _ in 0..1500 {
        tick(
            &mut s,
            &mut m,
            PlayerInput {
                coast: CoastInput {
                    press: true,
                    ..Default::default()
                },
                ..input
            },
            1,
        );
        if m.wilderness.as_ref().unwrap().moved.contains_key(&oak.id) {
            break;
        }
    }
    let body = &m.wilderness.as_ref().unwrap().moved[&oak.id];
    assert!(body.angvel.length() > 0.01);
    let mut pause = m.clone();
    let mut s2 = s.clone();
    tick(&mut s, &mut m, input, 160);
    tick(&mut s2, &mut pause, input, 160);
    let body = &m.wilderness.as_ref().unwrap().moved[&oak.id];
    assert!(
        body.pos
            .distance(pause.wilderness.as_ref().unwrap().moved[&oak.id].pos)
            < 0.001
    );
    let tilt = (body.rotation * Vec3::Z).z;
    println!(
        "{} {:.0} kg, {:.1} m tall, up.z = {tilt}, speed = {:.3} m/s",
        oak.kind.name(),
        oak.mass_kg(),
        oak.height,
        body.linvel.length()
    );
    if clear {
        assert!(tilt < 0.96);
    } else {
        assert!(body.pos.is_finite() && tilt.is_finite() && tilt < 1.);
    }
    tick(&mut s, &mut m, PlayerInput { slot: 6, ..input }, 1);
    tick(&mut s, &mut m, PlayerInput { slot: 1, ..input }, 1);
    let w = m.wilderness.as_ref().unwrap();
    // Visiting a shore also gives the stones a persistent pose.
    assert_eq!(
        w.moved
            .values()
            .filter(|b| b.source.stone_id().is_none())
            .count(),
        1
    );
    assert!(w.moved.contains_key(&oak.id));
    assert!(w.has_collider(oak.id) && w.cuts[&oak.id] >= 1.);
}
#[test]
fn river_current_and_deep_water_support_the_player() {
    let (mut s, mut m) = start(Landmark::River);
    let world = m.wilderness.as_ref().unwrap().world.clone();
    let p = (-128..128)
        .map(|x| Vec2::new(x as f32, world.config.channel(x as f32).y))
        .max_by(|a, b| world.at(*a).depth().total_cmp(&world.at(*b).depth()))
        .unwrap();
    let a = world.at(p);
    println!("depth {} m, velocity {:?}", a.depth(), world.current(p));
    assert!(world.current(p).x < 0.);
    m.player_pos = to_hammer(p.extend(a.h));
    tick(&mut s, &mut m, PlayerInput::default(), 36);
    assert!(!m.wilderness.as_ref().unwrap().swimming);
    println!("river drift {:?}", to_meters(m.player_pos) - p.extend(a.h));
    assert!(to_meters(m.player_pos).x < p.x - 0.09);
    let sea = Vec2::new(-world.extent() + 5., 0.);
    let water = world.at(sea);
    assert!(water.depth() > 2.);
    m.player_pos = to_hammer(sea.extend(water.water - 1.6));
    m.player_vel = Vec3::ZERO;
    tick(&mut s, &mut m, PlayerInput::default(), 36);
    assert!(m.wilderness.as_ref().unwrap().swimming);
    assert!(to_meters(m.player_pos).z > water.water - 1.43);
}

#[test]
fn map_click_roundtrips_as_a_flight_camera_and_rejects_bad_coordinates() {
    let c = Config {
        span: 1024,
        ..Default::default()
    };
    assert!(c.survey(Vec2::splat(f32::NAN)).is_err());
    assert!(c.survey(Vec2::new(-512.1, 100.)).is_err());
    let p = Vec2::new(156.42, -27.5);
    let s = c.survey(p).unwrap();
    let m = Simulation::start(&s);
    assert!(m.noclip);
    let pos = to_meters(m.player_pos);
    assert!(pos.truncate().distance(p) < 0.0001);
    let a = m.wilderness.as_ref().unwrap().world.at(p);
    assert!((pos.z - a.h.max(a.water) - 3.6).abs() < 0.001);
    assert!(to_meters(s.camera.pos - m.camera(66.).pos).length() < 0.001);
}

#[test]
fn scoop_a_real_hole_carry_the_load_and_revisit_the_same_shore() {
    let (mut scene, mut sim) = start(Landmark::Beach);
    let look = PlayerInput {
        pitch: 66.,
        yaw: 135.,
        ..Default::default()
    };
    tick(&mut scene, &mut sim, look, 21);
    let w = sim.wilderness.as_ref().unwrap();
    let p = w.sand_focus.expect("dry sand under the aim").truncate();
    let original = w.surface(p).h;
    let dig = PlayerInput {
        coast: CoastInput {
            scoop: true,
            ..Default::default()
        },
        ..look
    };
    tick(&mut scene, &mut sim, dig, 20);
    let w = sim.wilderness.as_ref().unwrap();
    let dug = w.surface(p).h;
    let volume = w.grains.hand_m3;
    assert!((0.00365..0.00371).contains(&volume), "{volume} m3");
    assert!(dug < original - 0.032, "{} m", original - dug);
    let pour = PlayerInput {
        yaw: -45.,
        coast: CoastInput {
            throw: true,
            ..Default::default()
        },
        ..look
    };
    tick(&mut scene, &mut sim, pour, 1);
    let pour = PlayerInput {
        coast: CoastInput::default(),
        ..pour
    };
    tick(&mut scene, &mut sim, pour, 8);
    let w = sim.wilderness.as_ref().unwrap();
    assert!(w.grains.falling.len() > 4);
    let q = w.sand_focus.unwrap().truncate();
    let old = w.world.at(q).h;
    tick(&mut scene, &mut sim, pour, 97);
    let w = sim.wilderness.as_ref().unwrap();
    let mound = w.surface(q).h;
    println!(
        "hole {:.3} m, pile {:.3} m, transferred {:.4} L, carried {:.6} L, residual {:.8} L",
        original - dug,
        mound - old,
        volume * 1000.,
        w.grains.inventory_m3() * 1000.,
        w.grains.residual_m3() * 1000.
    );
    assert!(mound > old + 0.022);
    assert!(w.grains.inventory_m3() < 0.000002);
    assert!(w.grains.residual_m3().abs() < 0.000001);
    let before = w.surface(p);
    let region = w.shore.as_ref().unwrap();
    assert!(region.ground.volume_error().abs() < 0.00001);
    let mut copy = sim.clone();
    tick(&mut scene, &mut sim, PlayerInput { slot: 6, ..look }, 2);
    assert!(sim.wilderness.as_ref().unwrap().soil_pages() > 1);
    tick(&mut scene, &mut sim, PlayerInput { slot: 4, ..look }, 1);
    tick(&mut scene, &mut copy, look, 1);
    let w = sim.wilderness.as_ref().unwrap();
    let after = w.surface(p);
    println!(
        "height after travel {:.5} m, original edit {:.5} m",
        after.h, before.h
    );
    assert!((after.h - before.h).abs() < 0.0005);
    assert!((after.h - copy.wilderness.as_ref().unwrap().surface(p).h).abs() < 0.0005);
    assert!((w.surface(q).h - mound).abs() < 0.0005);
}

#[test]
fn inland_shovel_keeps_payload_and_relief_across_workshop_and_new_player() {
    let (mut scene, mut sim) = start(Landmark::Meadow);
    let look = PlayerInput {
        pitch: 54.,
        yaw: 135.,
        ..Default::default()
    };
    tick(&mut scene, &mut sim, look, 6);
    let dig = PlayerInput {
        coast: CoastInput {
            dig: true,
            ..Default::default()
        },
        ..look
    };
    tick(&mut scene, &mut sim, dig, 26);
    let w = sim.wilderness.as_ref().unwrap();
    let xy = w.sand_focus.unwrap().truncate();
    let original = w.world.at(xy).h;
    let hole = w.surface(xy).h;
    let kg = w.earth.mass_kg();
    assert!(
        kg > 1. && original - hole > 0.045,
        "removed {kg} kg, hole {}",
        original - hole
    );
    assert!(w.shore.as_ref().unwrap().ground.volume_error().abs() < 1e-5);
    let bytes = sim.save_soil().unwrap();
    let (_, mut copy) = start(Landmark::Meadow);
    copy.inherit_bed(&mut sim);
    assert_eq!(copy.wilderness.as_ref().unwrap().surface(xy).h, hole);
    assert_eq!(copy.wilderness.as_ref().unwrap().earth.mass_kg(), kg);
    let (mut scene, mut sim) = start(Landmark::Meadow);
    sim.load_soil(&bytes).unwrap();
    let w = sim.wilderness.as_ref().unwrap();
    assert_eq!(w.earth.mass_kg(), kg);
    assert!((w.surface(xy).h - hole).abs() < 0.00005);
    assert!(sim.load_soil(&bytes[..32]).is_err());
    assert_eq!(sim.wilderness.as_ref().unwrap().earth.mass_kg(), kg);
    let pour = PlayerInput {
        yaw: -45.,
        coast: CoastInput {
            dump: true,
            ..Default::default()
        },
        ..look
    };
    tick(&mut scene, &mut sim, pour, 84);
    let w = sim.wilderness.as_ref().unwrap();
    assert!(w.earth.volume_m3() < 0.000001);
    let q = w.sand_focus.unwrap().truncate();
    assert!(w.surface(q).h > w.world.at(q).h + 0.02);
    assert!(w.shore.as_ref().unwrap().ground.volume_error().abs() < 0.00001);
    let new_bytes = sim.save_soil().unwrap();
    copy.load_soil(&new_bytes).unwrap();
    eprintln!(
        "inland dig {} cm • payload {kg} kg • dump {} cm • snapshot {} bytes",
        (original - hole) * 100.,
        (w.surface(q).h - w.world.at(q).h) * 100.,
        new_bytes.len()
    );
}

#[test]
fn moving_river_window_preserves_a_wake_and_exchanges_mass_at_open_edges() {
    let (mut scene, mut sim) = start(Landmark::River);
    let w = sim.wilderness.as_mut().unwrap();
    let s = w.shore.as_mut().unwrap();
    let x = s.origin.x;
    let p = Vec2::new(x, w.world.config.channel(x).y);
    let xy = s.local(p);
    let h = s.water_at(p).surface;
    assert!(s.contains(p));
    assert!(s.water_at(p).depth > 0.19);
    s.water.disturb(xy, 0.84, Vec2::new(54., 27.), 3.8);
    let first = s.water_at(p).velocity;
    assert!(s.water_at(p).foam > 0.001);
    let old = s.origin;
    let to = old.truncate() + Vec2::new(4.05, 0.);
    sim.player_pos = to_hammer(to.extend(w.world.at(to).h));
    tick(&mut scene, &mut sim, PlayerInput::default(), 1);
    let s = sim.wilderness.as_ref().unwrap().shore.as_ref().unwrap();
    assert_ne!(s.origin, old);
    let wake = s.water_at(p);
    println!("old u={first:?}, shifted wake {wake:?}");
    assert!(wake.foam > 0.001);
    let mut range = (h.min(wake.surface), h.max(wake.surface));
    for _ in 0..55 {
        tick(&mut scene, &mut sim, PlayerInput::default(), 1);
        let s = sim.wilderness.as_ref().unwrap().shore.as_ref().unwrap();
        let level = s.water_at(p).surface;
        range = (range.0.min(level), range.1.max(level));
    }
    let s = sim.wilderness.as_ref().unwrap().shore.as_ref().unwrap();
    println!(
        "surface range {:.3} m, flow {:?}, boundary {:.5} m³, residual {:.7} m³",
        range.1 - range.0,
        s.water_at(p).velocity,
        s.water.ocean_exchange_m3(),
        s.water.mass_error_m3()
    );
    assert!(range.1 - range.0 > 0.012);
    assert!(s.water_at(p).velocity.x < -0.05);
    assert!(s.water.mass_error_m3().abs() < 0.00008);
    assert!(s.water.ocean_exchange_m3().abs() > 0.0001);
}

#[test]
#[ignore = "two coupled 60 Hz runs across a 112 m shelf"]
fn a_distant_swell_enters_the_shore_solver_and_survives_reload() {
    let (mut scene, mut sim) = start(Landmark::Surf);
    let at = to_meters(sim.player_pos).truncate();
    let w = sim.wilderness.as_ref().unwrap();
    let origin = w.shore.as_ref().unwrap().origin.truncate();
    let receiver = origin - Vec2::X * 7.;
    let outside = origin - Vec2::X * 15.;
    let mut reference = sim.clone();
    let mut control = scene.clone();
    let mut near = 0f32;
    let mut far = 0f32;
    let mut arrival = 0.;
    let mut arrival_outside = 0.;
    for k in 0..=1620 {
        tick(
            &mut scene,
            &mut sim,
            PlayerInput {
                sprint: k == 0,
                coast: CoastInput {
                    unpin: k == 0,
                    ..Default::default()
                },
                ..Default::default()
            },
            1,
        );
        tick(&mut control, &mut reference, PlayerInput::default(), 1);
        let a = sim.wilderness.as_ref().unwrap();
        let b = reference.wilderness.as_ref().unwrap();
        assert_eq!(
            a.shore.as_ref().unwrap().origin,
            b.shore.as_ref().unwrap().origin
        );
        assert!(a.shore.as_ref().unwrap().contains(receiver));
        assert!(!a.shore.as_ref().unwrap().contains(outside));
        let local = (a.surface(receiver).water - b.surface(receiver).water).abs();
        let regional = (a.surface(outside).water - b.surface(outside).water).abs();
        if arrival == 0. && local > 0.001 {
            arrival = k as f32 * FIXED_STEP;
        }
        if arrival_outside == 0. && regional > 0.001 {
            arrival_outside = k as f32 * FIXED_STEP;
        }
        if k < 6 * 60 {
            assert_eq!(local, 0.);
            assert_eq!(regional, 0.);
        }
        near = near.max(local);
        far = far.max(regional);
        if k == 720 {
            let frame = a.waves.sample(at - Vec2::X * 67.);
            assert_ne!(frame, [0.; 4]);
            let mut other = Simulation::start(&scene);
            other.inherit_bed(&mut sim);
            assert_eq!(
                frame,
                other
                    .wilderness
                    .as_ref()
                    .unwrap()
                    .waves
                    .sample(at - Vec2::X * 67.)
            );
            sim = other;
            let mut second = Simulation::start(&control);
            second.inherit_bed(&mut reference);
            reference = second;
        }
    }
    let a = sim.wilderness.as_ref().unwrap();
    println!(
        "112m gust, player {at:?} outside {outside:?} near {receiver:?} arrivals {arrival_outside:.3}s / {arrival:.3}s peaks {far:.4}m / {near:.4}m net={:.7}m3",
        a.waves.balance_m3()
    );
    assert!(arrival_outside > 6. && arrival > arrival_outside);
    assert!(far > 0.012 && near > 0.005);
    assert!(a.waves.balance_m3().abs() < 0.01);
}

#[test]
fn surge_on_the_generated_coast_crosses_the_swash_line_and_soaks_the_beach() {
    let (mut scene, mut sim) = start(Landmark::Surf);
    let point = to_meters(sim.player_pos).truncate() - Vec2::X * 0.52;
    let w = sim.wilderness.as_mut().unwrap();
    let start = w.surface(point);
    let s = w.shore.as_ref().unwrap();
    let origin = s.origin;
    let soil = s.ground.wetness(s.local(point));
    println!("surf {point:?} initial {start:?} wet={soil}");
    assert!(start.depth() < 0.00001);
    let mut peak = 0f32;
    let mut foam = 0f32;
    let mut wet = soil;
    let mut last = 0.;
    let mut arrival = None;
    let mut spray = 0.;
    let mut droplets = 0;
    for k in 0..680 {
        let coast = CoastInput {
            unpin: k == 1,
            ..Default::default()
        };
        tick(
            &mut scene,
            &mut sim,
            PlayerInput {
                coast,
                ..Default::default()
            },
            1,
        );
        let s = sim.wilderness.as_ref().unwrap().shore.as_ref().unwrap();
        assert_eq!(s.origin, origin);
        spray = f64::max(spray, s.water.airborne_m3());
        droplets = usize::max(droplets, s.water.droplets().len());
        let water = s.water_at(point);
        if water.depth > 0.015 {
            arrival.get_or_insert(k);
        }
        last = water.depth;
        peak = peak.max(last);
        foam = foam.max(water.foam);
        wet = wet.max(s.ground.wetness(s.local(point)));
    }
    let s = sim.wilderness.as_ref().unwrap().shore.as_ref().unwrap();
    let balance = s.water.coupled_error_m3(&s.ground, 0.);
    println!(
        "arrival {arrival:?} peak {peak:.4} m -> {last:.4} m, foam={foam:.3}, wet={wet:.4}, residual {balance:.7} m3"
    );
    println!("spray peak {spray:.8} m³, at most {droplets} drops");
    assert!(spray > 0.00001 && droplets > 35);
    assert!(arrival.is_some_and(|i| i > 80));
    assert!(peak > 0.09 && last < peak * 0.6 && foam > 0.012);
    assert!(wet > soil + 0.02);
    assert!(balance.abs() < 0.00045);
}

#[test]
fn rain_from_map_drives_the_current_and_follows_the_runtime_switch() {
    use xsource::sim::Weather;
    let (mut scene, _) = start(Landmark::River);
    for mode in Weather::ALL {
        mode.apply(&mut scene);
        assert_eq!(mode.key().parse::<Weather>(), Ok(mode));
        assert_eq!(Weather::from_scene(&scene), mode);
    }
    assert!("rainy".parse::<Weather>().is_err());
    let mut m = Simulation::start(&scene);
    let initial = m.wilderness.as_ref().unwrap().wet;
    tick(&mut scene, &mut m, PlayerInput::default(), 22);
    let w = m.wilderness.as_ref().unwrap();
    assert_eq!(w.air.rainfall_m_per_s(), 0.000024);
    assert!(w.wet > initial);
    let water = &w.shore.as_ref().unwrap().water;
    assert!(water.mass_error_m3().abs() < 0.0002);
    let before = w.air.clone();
    let mut input = PlayerInput::default();
    input.coast.surge = true;
    tick(&mut scene, &mut m, input, 1);
    let w = m.wilderness.as_ref().unwrap();
    assert_eq!(w.weather, Weather::Clear);
    assert!(w.air.rain() > 0.99 && w.air.rain() < before.rain());
    assert!(w.air.drift().distance(before.drift()) < 0.24);
    let saved = m.clone();
    tick(&mut scene, &mut m, PlayerInput::default(), 22);
    assert_ne!(
        saved.wilderness.as_ref().unwrap().air,
        m.wilderness.as_ref().unwrap().air
    );
}

#[test]
fn beach_stones_support_their_weight_and_resume_after_a_teleport() {
    let (mut scene, mut sim) = start(Landmark::Beach);
    let initial = to_meters(sim.player_pos);
    tick(&mut scene, &mut sim, PlayerInput::default(), 36);
    let w = sim.wilderness.as_ref().unwrap();
    let (&id, body) = w
        .moved
        .iter()
        .filter(|(_, body)| body.source.stone_id().is_some())
        .max_by(|a, b| a.1.source.radius.total_cmp(&b.1.source.radius))
        .expect("generated stones should have a dynamic support");
    let g = w.shore.as_ref().unwrap();
    let xy = g.local(body.pos.truncate());
    let mut compaction = 0_f32;
    for y in -6..=6 {
        for x in -6..=6 {
            let d = Vec2::new(x as f32, y as f32) * body.source.radius * 0.16;
            compaction = compaction.max(g.ground.compaction(xy + d));
        }
    }
    let p = body.pos;
    let v = body.linvel;
    let rot = body.rotation;
    println!(
        "rock {id} mass {:.2}kg, peak compaction {compaction:.5} m, velocity {v:?}",
        body.source.mass_kg()
    );
    assert!(compaction > 0.00001);
    assert!(body.pos.distance(initial) < 10.);
    assert!(v.length() < 1.25);
    tick(
        &mut scene,
        &mut sim,
        PlayerInput {
            slot: 7,
            ..Default::default()
        },
        4,
    );
    let w = sim.wilderness.as_ref().unwrap();
    assert!(!w.has_collider(id));
    let body = &w.moved[&id];
    assert_eq!(body.pos, p);
    assert_eq!(body.linvel, v);
    assert_eq!(body.rotation, rot);
    tick(
        &mut scene,
        &mut sim,
        PlayerInput {
            slot: 4,
            ..Default::default()
        },
        1,
    );
    let w = sim.wilderness.as_ref().unwrap();
    assert!(w.has_collider(id));
    let body = &w.moved[&id];
    assert!(body.pos.distance(p) < 0.04);
    assert!(body.rotation.dot(rot).abs() > 0.97);
}
