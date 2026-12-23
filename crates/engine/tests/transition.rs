use xsource::{
    Entity, Kind, Scene, Vec3,
    sim::{PlayerInput, Simulation},
};

fn paired_map(name: &str, offset: f32, next: &str) -> Scene {
    let mut s = Scene::empty_level();
    s.name = name.into();
    let mut e = Entity::new("pair", Kind::Point, Vec3::X * offset);
    e.properties = vec![
        ("classname".into(), "info_landmark".into()),
        ("targetname".into(), "link".into()),
    ];
    s.entities.push(e);
    let mut trig = Entity::block(
        "exit",
        Vec3::new(offset, 0., 40.),
        Vec3::new(64., 80., 80.),
        0,
    );
    trig.kind = Kind::Trigger;
    trig.hidden = true;
    trig.solid = false;
    trig.properties = vec![
        ("classname".into(), "trigger_changelevel".into()),
        ("landmark".into(), "Link".into()),
        ("map".into(), next.into()),
    ];
    s.entities.push(trig);
    let mut logic = Entity::new("auto", Kind::Point, Vec3::ZERO);
    logic.properties = vec![
        ("classname".into(), "logic_auto".into()),
        ("OnNewGame".into(), "!player,SetHealth,90,0,1".into()),
        ("OnMapTransition".into(), "!player,SetHealth,68,0,1".into()),
    ];
    s.entities.push(logic);
    s
}

#[test]
fn starting_beside_an_exit_requires_leaving_and_reentering_its_edge() {
    let mut scene = paired_map("a", -160., "b");
    let mut sim = Simulation::start(&scene);
    let input = PlayerInput::default();
    // The start is at -200. The outside face of the exit is at -192.
    for _ in 0..120 {
        sim.step(&mut scene, input, 1. / 60.);
    }
    assert_eq!(sim.health, 90.);
    assert!(sim.next_level.is_none());
    sim.player_pos.x = -230.;
    sim.step(&mut scene, input, 1. / 60.);
    sim.player_pos.x = -200.;
    sim.step(&mut scene, input, 1. / 60.);
    assert_eq!(sim.next_level.as_deref(), Some("b"));
}

#[test]
fn landmark_arrival_preserves_relative_pose_and_blocks_bounce() {
    let mut a = paired_map("a", -188., "b");
    let mut sim = Simulation::start(&a);
    let inp = PlayerInput {
        yaw: 50.,
        pitch: 10.,
        ..Default::default()
    };
    sim.step(&mut a, inp, 1. / 60.);
    let state = sim.take_transition(&a).unwrap();
    assert_eq!(state.destination, "b");
    assert_eq!(sim.health, 90.);
    let mut b = paired_map("b", 212., "a");
    let mut dest = Simulation::start(&b);
    assert!(dest.arrive(&b, &state));
    assert_eq!(dest.health, 90.);
    assert_eq!(dest.yaw, 50.);
    assert_eq!(dest.pitch, 10.);
    assert!((dest.player_pos.x - 200.).abs() < 0.01);
    for _ in 0..15 {
        dest.step(&mut b, inp, 1. / 60.);
    }
    assert!(dest.next_level.is_none());
    assert_eq!(dest.health, 68.);
    dest.player_pos.x = 24.;
    dest.step(&mut b, inp, 1. / 60.);
    dest.player_pos.x = 201.;
    dest.step(&mut b, inp, 1. / 60.);
    assert_eq!(dest.next_level.as_deref(), Some("a"));
}

#[test]
fn missing_or_obstructed_landmark_uses_spawn() {
    let mut a = paired_map("a", -188., "b");
    let mut sim = Simulation::start(&a);
    sim.step(&mut a, PlayerInput::default(), 1. / 60.);
    let state = sim.take_transition(&a).unwrap();
    let mut b = paired_map("b", 212., "a");
    b.entities.push(Entity::block(
        "Obstruction",
        Vec3::new(200., 0., 48.),
        Vec3::splat(96.),
        0,
    ));
    for scene in [&b, &Scene::empty_level()] {
        let mut dest = Simulation::start(scene);
        assert!(!dest.arrive(scene, &state));
        assert_eq!(dest.player_pos, scene.spawn().unwrap().pos);
    }
}
