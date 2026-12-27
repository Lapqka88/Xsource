use xsource::{
    Scene, Vec2, Vec3,
    sim::{
        CoastInput, FIXED_STEP, PlayerInput, Simulation,
        units::{to_hammer, to_meters},
    },
    wild::{Config, Landmark, VISITS},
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
    let (mut s, mut m) = start(Landmark::Forest);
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
    let input = PlayerInput {
        yaw: approach.to_angle().to_degrees(),
        ..Default::default()
    };
    tick(
        &mut s,
        &mut m,
        PlayerInput {
            forward: 1.,
            ..input
        },
        90,
    );
    let p = to_meters(m.player_pos).truncate();
    assert!(p.distance(oak.pos.truncate()) >= oak.radius + 0.22);
    assert!(p.distance(oak.pos.truncate()) < oak.radius + 0.29);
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
    assert!(tilt < 0.96);
    tick(&mut s, &mut m, PlayerInput { slot: 6, ..input }, 1);
    tick(&mut s, &mut m, PlayerInput { slot: 1, ..input }, 1);
    let w = m.wilderness.as_ref().unwrap();
    assert_eq!(w.moved.len(), 1);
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
