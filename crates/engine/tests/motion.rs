use xsource::{
    Entity, Kind, Scene, Vec3,
    sim::{
        FIXED_STEP, PlayerInput, Simulation,
        motion::{self, CHEST, FEET, HEAD, MotionState, PELVIS, Phase},
        units::to_hammer,
    },
};

fn state(sim: &Simulation) -> MotionState {
    sim.motion_states().next().unwrap()
}

fn tick(sim: &mut Simulation, scene: &mut Scene, shove: Option<bool>) {
    let input = PlayerInput {
        yaw: sim.yaw,
        pitch: sim.pitch,
        interact: shove.is_some(),
        sprint: shove.unwrap_or(false),
        ..Default::default()
    };
    sim.step(scene, input, FIXED_STEP);
}

fn settle(scene: &mut Scene, ticks: usize) -> Simulation {
    let mut sim = Simulation::start(scene);
    for _ in 0..ticks {
        tick(&mut sim, scene, None)
    }
    sim
}

#[test]
fn at_rest_then_mild_push_moves_support_one_foot_at_a_time() {
    let mut scene = motion::test_scene();
    let mut sim = settle(&mut scene, 180);
    let at_rest = state(&sim);
    let ids = at_rest.entities;
    assert_eq!(at_rest.phase, Phase::Balancing);
    assert_eq!(at_rest.supported_feet, [true, true]);
    assert!(at_rest.velocity_mps.length() < 0.08 && at_rest.center_m.truncate().length() < 0.05);
    let mass: f32 = ids
        .iter()
        .map(|&id| sim.body_state(id).unwrap().mass_kg)
        .sum();
    assert!((mass - 74.54).abs() < 0.01, "{mass}");
    tick(&mut sim, &mut scene, Some(false));
    assert_eq!(state(&sim).phase, Phase::Staggering);
    let mut lifted = [false; 2];
    for _ in 0..100 {
        tick(&mut sim, &mut scene, None);
        let sample = state(&sim);
        assert!(sample.center_m.z > 0.80);
        for (i, foot) in FEET.into_iter().enumerate() {
            lifted[i] |= sim.body_state(ids[foot]).unwrap().center_m.z > 0.082
                && sample.supported_feet[1 - i];
        }
    }
    let final_pose = state(&sim);
    assert_eq!(lifted, [true, true]);
    assert_eq!(final_pose.phase, Phase::Balancing);
    assert_eq!(final_pose.supported_feet, [true, true]);
    assert!(final_pose.center_m.x < at_rest.center_m.x - 0.06);
}

#[test]
fn strong_impacts_brace_fall_and_recover_at_the_landing_site() {
    for d in [
        Vec3::new(-1., 0.18, 0.),
        Vec3::Y,
        Vec3::X,
        Vec3::new(-3.3, -1.9, -0.23),
    ] {
        let mut scene = motion::test_scene();
        let mut sim = settle(&mut scene, 24);
        let ids = state(&sim).entities;
        if d.z == 0. {
            assert!(sim.apply_impulse(ids[CHEST], d.normalize() * 185.));
            tick(&mut sim, &mut scene, None);
        } else {
            tick(&mut sim, &mut scene, Some(true));
        }
        assert_eq!(state(&sim).phase, Phase::Bracing);
        let mut phases = vec![Phase::Bracing];
        let mut head_min = f32::MAX;
        let mut max_spread = 0f32;
        let mut hands = None;
        let mut head = None;
        let mut last = state(&sim);
        for _ in 0..360 {
            tick(&mut sim, &mut scene, None);
            let current = state(&sim);
            let p = |i: usize| sim.body_state(ids[i]).unwrap().center_m;
            if last.phase != current.phase {
                phases.push(current.phase);
            }
            assert!(
                current.center_m.distance(last.center_m) < 0.15,
                "discontinuous motion {d:?}"
            );
            assert!(p(HEAD).distance(p(CHEST)) < 0.44 && p(PELVIS).distance(p(CHEST)) < 0.39);
            head_min = head_min.min(p(HEAD).z);
            if current.phase == Phase::Bracing {
                max_spread = max_spread.max(p(5).distance(p(11)));
            }
            for e in sim.contacts() {
                if e.normal.z < 0.6 || e.impulse_ns.z < 0.1 {
                    continue;
                }
                if [ids[5], ids[11]].contains(&e.entity) {
                    hands.get_or_insert(sim.tick_count());
                }
                if ids[HEAD] == e.entity {
                    head.get_or_insert(sim.tick_count());
                }
            }
            last = current;
        }
        eprintln!(
            "{d:?} {phases:?} head_min={head_min} hand_spread={max_spread} hands={hands:?} head={head:?}"
        );
        assert!(
            head_min < 0.4
                && phases.contains(&Phase::Fallen)
                && phases.contains(&Phase::Recovering)
        );
        let touch = hands.expect("palm did not bear any load");
        assert!(
            head.is_none_or(|t| touch < t),
            "head reached floor before palm for {d:?}"
        );
        assert_eq!(last.phase, Phase::Balancing);
        assert!(last.center_m.z > 0.9 && last.center_m.dot(d.normalize()) > 0.4);
        assert!(last.supported_feet.contains(&true));
    }
}

#[test]
fn low_ceiling_blocks_recovery_until_it_moves() {
    let mut scene = motion::test_scene();
    // Start prone under a shelf. All joint anchors must survive the rigid rotation.
    for e in &mut scene.entities {
        if e.property("xsource_motion").is_some() {
            e.pos = xsource::Quat::from_rotation_y(std::f32::consts::FRAC_PI_2) * e.pos
                + Vec3::Z * to_hammer(0.18);
            e.angles.x = 90.;
        }
    }
    let top = scene.entities.len();
    scene.entities.push(Entity::block(
        "Полка",
        to_hammer(Vec3::new(0.9, 0., 0.7)),
        to_hammer(Vec3::new(3., 3., 0.1)),
        0,
    ));
    let mut sim = settle(&mut scene, 30);
    for _ in 0..150 {
        tick(&mut sim, &mut scene, None);
        assert_ne!(state(&sim).phase, Phase::Recovering);
    }
    assert_eq!(state(&sim).phase, Phase::Fallen);
    scene.entities[top].pos.z += to_hammer(2.);
    for _ in 0..300 {
        tick(&mut sim, &mut scene, None);
    }
    assert_eq!(state(&sim).phase, Phase::Balancing);
    assert!(state(&sim).center_m.z > 0.88);
}

#[test]
fn suspended_rig_cannot_stand_or_cancel_momentum() {
    let mut scene = Scene::new("Свободное падение");
    let ids = motion::add_humanoid(&mut scene, Vec3::Z * 5., 90.).unwrap();
    let mut sim = Simulation::start(&scene);
    let start = state(&sim);
    assert!(sim.apply_impulse(ids[CHEST], Vec3::Y * 42.));
    for _ in 0..20 {
        tick(&mut sim, &mut scene, None);
    }
    let s = state(&sim);
    assert_eq!(s.supported_feet, [false, false]);
    assert_eq!(s.phase, Phase::Bracing);
    assert!(s.center_m.z < start.center_m.z - 0.9);
    assert!((s.velocity_mps.y - 42. / 74.54).abs() < 0.015);
}

#[test]
fn contacts_from_an_ordinary_prop_trigger_a_reaction() {
    let mut scene = motion::test_scene();
    let mut block = Entity::block(
        "Груз",
        to_hammer(Vec3::new(1.05, 0., 1.38)),
        to_hammer(Vec3::splat(0.28)),
        0,
    );
    block.kind = Kind::Prop;
    block.properties = vec![
        ("classname".into(), "prop_physics".into()),
        ("massoverride".into(), "18".into()),
    ];
    let id = scene.entities.len();
    scene.entities.push(block);
    let mut sim = Simulation::start(&scene);
    assert!(sim.apply_impulse(id, Vec3::NEG_X * 145.));
    let mut contact = false;
    for _ in 0..20 {
        tick(&mut sim, &mut scene, None);
        contact |= sim
            .contacts()
            .iter()
            .any(|e| e.entity == id || e.other == Some(id));
        if state(&sim).phase != Phase::Balancing {
            assert!(contact);
            return;
        }
    }
    panic!("no collision response, contact={contact}");
}

#[test]
fn wall_blocks_interaction_and_invalid_groups_remain_independent() {
    let mut scene = motion::test_scene();
    scene.entities.push(Entity::block(
        "Стена",
        to_hammer(Vec3::new(1.6, 0.9, 1.)),
        to_hammer(Vec3::new(0.25, 1.7, 2.)),
        0,
    ));
    let mut sim = settle(&mut scene, 2);
    tick(&mut sim, &mut scene, Some(true));
    assert_eq!(state(&sim).phase, Phase::Balancing);
    let head = state(&sim).entities[HEAD];
    let mut duplicate = scene.clone();
    duplicate.entities.push(duplicate.entities[head].clone());
    assert_eq!(Simulation::start(&duplicate).motion_states().count(), 0);
    scene.entities[head].pos.x += to_hammer(2.);
    assert_eq!(Simulation::start(&scene).motion_states().count(), 0);
    scene.entities.remove(head);
    assert_eq!(Simulation::start(&scene).motion_states().count(), 0);
}

#[test]
fn xscene_and_simulation_clone_preserve_multiple_independent_rigs() {
    let mut scene = motion::test_scene();
    let second = motion::add_humanoid(&mut scene, Vec3::new(0., 2.8, 0.), -90.).unwrap();
    let tmp = std::env::temp_dir().join(format!("xsource-motion-{}.xscene", std::process::id()));
    scene.save(&tmp).unwrap();
    let mut scene = Scene::load(&tmp).unwrap();
    std::fs::remove_file(tmp).unwrap();
    let mut sim = settle(&mut scene, 20);
    assert_eq!(sim.motion_states().count(), 2);
    assert!(sim.apply_impulse(second[CHEST], Vec3::X * 55.));
    tick(&mut sim, &mut scene, None);
    let mut copied = sim.clone();
    let mut copied_scene = scene.clone();
    for _ in 0..15 {
        tick(&mut sim, &mut scene, None);
        tick(&mut copied, &mut copied_scene, None);
    }
    assert_eq!(state(&sim).phase, Phase::Balancing);
    let a = sim.motion_states().nth(1).unwrap();
    let b = copied.motion_states().nth(1).unwrap();
    assert_eq!(a.phase, Phase::Staggering);
    assert_eq!(a.phase, b.phase);
    assert!(a.center_m.distance(b.center_m) < 0.005);
}
