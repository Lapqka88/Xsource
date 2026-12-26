use xsource::{
    Entity, Scene, Vec3,
    sim::{FIXED_STEP, MAX_CATCH_UP, PlayerInput, Simulation},
};

fn room() -> (Scene, Simulation) {
    let mut scene = Scene::empty_level();
    let mut body = Entity::block("Box", Vec3::Z * 180., Vec3::splat(8.), 0);
    body.properties
        .push(("classname".into(), "prop_physics".into()));
    scene.entities.push(body);
    let sim = Simulation::start(&scene);
    (scene, sim)
}

#[test]
fn same_motion_and_tick_input_replay_at_different_display_rates() {
    let mut results = Vec::new();
    for fps in [30, 60, 100, 144, 240] {
        let (mut scene, mut sim) = room();
        let (mut copy, mut replay) = (scene.clone(), sim.clone());
        let mut tape = Vec::new();
        for _ in 0..2 * fps {
            sim.step_with_observer(
                &mut scene,
                PlayerInput {
                    forward: 1.,
                    ..Default::default()
                },
                1. / fps as f32,
                |tick| tape.push(tick),
            );
        }
        assert_eq!(sim.tick_count(), 120, "{fps} FPS");
        assert_eq!(tape.len(), 120);
        for tick in tape {
            replay.step(&mut copy, tick, FIXED_STEP);
        }
        assert_eq!(replay.player_pos, sim.player_pos);
        assert_eq!(copy.entities[2].pos, scene.entities[2].pos);
        results.push((sim.player_pos, scene.entities[2].pos));
    }
    assert!(results.iter().all(|v| v == &results[0]));
}

#[test]
fn no_subtick_action_loss_or_catchup_duplicates() {
    let (mut scene, mut sim) = room();
    let pressed = PlayerInput {
        toggle_noclip: true,
        interact: true,
        primary_action: true,
        reload: true,
        jump: true,
        cycle: -1,
        slot: 2,
        ..Default::default()
    };
    sim.step(&mut scene, pressed, FIXED_STEP * 0.25);
    assert!(!sim.noclip);
    let mut tape = Vec::new();
    sim.step_with_observer(&mut scene, PlayerInput::default(), 0.05, |tick| {
        tape.push(tick)
    });
    assert_eq!(tape.len(), 3);
    assert!(sim.noclip);
    assert!(tape[0].interact && tape[0].primary_action && tape[0].jump && tape[0].reload);
    assert_eq!((tape[0].slot, tape[0].cycle), (2, -1));
    assert!(tape[1..].iter().all(|t| !t.interact
        && !t.toggle_noclip
        && !t.primary_action
        && !t.jump
        && !t.reload
        && t.slot == 0
        && t.cycle == 0));
}

#[test]
fn corrupt_dt_catchup_and_interpolation_preserve_authoritative_state() {
    let (mut scene, mut sim) = room();
    let z = scene.entities[2].pos.z;
    for dt in [f32::NAN, f32::INFINITY, -1., 0.] {
        sim.step(&mut scene, PlayerInput::default(), dt);
    }
    assert_eq!(sim.tick_count(), 0);
    sim.step(&mut scene, PlayerInput::default(), FIXED_STEP * 1.5);
    let current = scene.entities[2].pos;
    let shown = sim.render_position(2, current);
    assert!(current.z < shown.z && shown.z < z);
    assert!((shown.z - (current.z + z) / 2.).abs() < 0.0001);
    assert_eq!(scene.entities[2].pos, current);
    sim.step(&mut scene, PlayerInput::default(), 2.);
    assert_eq!(sim.frame_stats().ticks, MAX_CATCH_UP);
    assert!((sim.frame_stats().dropped_seconds - 1.9).abs() < 1e-6);
    assert!((sim.interpolation_alpha() - 0.5).abs() < 1e-6);
    sim.step(&mut scene, PlayerInput::default(), FIXED_STEP * 0.5);
    assert_eq!(sim.frame_stats().ticks, 1);
}
