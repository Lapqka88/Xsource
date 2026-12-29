//! Synthetic Workshop trials, no installation required.
use xsource::{
    Entity, Kind, Vec3,
    sim::{FIXED_STEP, PlayerInput, Simulation, motion, units::to_hammer},
    wild::{Config, Landmark},
};

fn fire_test(s: &mut xsource::Scene) {
    let marker = s
        .entities
        .iter_mut()
        .find(|e| e.kind == Kind::Spawn)
        .unwrap();
    marker.properties.extend([
        ("xsource_motion_lab".into(), "1".into()),
        ("xsource_trial".into(), "gun".into()),
    ]);
    let mut gun = Entity::new("Тест", Kind::Point, Vec3::ZERO);
    gun.hidden = true;
    gun.properties = vec![
        ("classname".into(), "weapon_test".into()),
        ("xsource_equipped".into(), "1".into()),
        ("xsource_clip_size".into(), "4".into()),
        ("xsource_fire_rate".into(), "0.1".into()),
    ];
    s.entities.push(gun);
}
#[test]
fn kick_recovers_and_scope_uses_angular_magnification() {
    let mut scene = motion::walk_scene();
    fire_test(&mut scene);
    let mut sim = Simulation::start(&scene);
    let mut input = PlayerInput::default();
    sim.step(&mut scene, input, FIXED_STEP);
    let pitch = sim.camera(52.).pitch;
    input.primary_action = true;
    sim.step(&mut scene, input, FIXED_STEP);
    assert!(sim.camera(52.).pitch < pitch - 0.1);
    assert_eq!(sim.pitch, pitch);
    input.primary_action = false;
    input.aim = true;
    sim.cycle_optic();
    sim.cycle_optic();
    for _ in 0..90 {
        sim.step(&mut scene, input, FIXED_STEP);
    }
    assert!(sim.scope_active());
    let cam = sim.camera(52.);
    assert!((cam.pitch - pitch).abs() < 0.001);
    assert!((26f32.to_radians().tan() / (cam.fov * 0.5).to_radians().tan() - 4.).abs() < 0.001);
    sim.cycle_optic();
    assert!(!sim.scope_active());
}

#[test]
fn semi_auto_requires_release_and_reloads() {
    let mut scene = motion::walk_scene();
    fire_test(&mut scene);
    let mut sim = Simulation::start(&scene);
    let mut input = PlayerInput {
        primary_action: true,
        ..Default::default()
    };
    for _ in 0..35 {
        sim.step(&mut scene, input, FIXED_STEP);
    }
    assert_eq!(sim.inventory.active().unwrap().clip, 3);
    input.primary_action = false;
    input.reload = true;
    sim.step(&mut scene, input, FIXED_STEP);
    assert!(sim.inventory.reloading());
    for _ in 0..70 {
        sim.step(&mut scene, PlayerInput::default(), FIXED_STEP);
    }
    assert_eq!(sim.inventory.active().unwrap().clip, 4);
}

#[test]
fn player_suit_uses_the_rendered_skinned_mesh_without_creating_a_second_agent() {
    let mut scene = motion::walk_scene();
    let mut suit = scene
        .entities
        .iter()
        .find(|e| e.property("xsource_walk_route").is_some())
        .unwrap()
        .clone();
    suit.properties = vec![("xsource_avatar".into(), "1".into())];
    suit.hidden = true;
    let id = scene.entities.len();
    scene.entities.push(suit);
    let mut sim = Simulation::start(&scene);
    sim.step(&mut scene, PlayerInput::default(), 0.);
    assert_eq!(sim.motion_states().count(), 1);
    sim.set_third_person(&mut scene, true);
    assert!(sim.third_person && !scene.entities[id].hidden);
    for _ in 0..24 {
        sim.step(
            &mut scene,
            PlayerInput {
                forward: 1.,
                ..Default::default()
            },
            FIXED_STEP,
        );
    }
    assert!(scene.entities[id].pos.distance(sim.player_pos) < 0.001);
    sim.set_third_person(&mut scene, false);
    assert!(scene.entities[id].hidden);
    scene.validate().unwrap();
}

#[test]
fn forest_shot_hits_ground_without_dynamic_bodies() {
    let mut scene = Config {
        span: 1024,
        ..Default::default()
    }
    .scene(Landmark::Field)
    .unwrap();
    fire_test(&mut scene);
    let mut flash = Entity::block("След", Vec3::ZERO, Vec3::ONE, 0);
    flash.kind = Kind::Prop;
    flash.hidden = true;
    flash.solid = false;
    flash.properties.push(("xsource_impact".into(), "1".into()));
    let id = scene.entities.len();
    scene.entities.push(flash);
    let mut sim = Simulation::start(&scene);
    let eye = sim.camera(53.).pos;
    sim.step(
        &mut scene,
        PlayerInput {
            pitch: 89.,
            primary_action: true,
            ..Default::default()
        },
        FIXED_STEP,
    );
    let e = &scene.entities[id];
    assert!(!e.hidden);
    assert!(e.pos.z < eye.z && e.pos.distance(eye) < to_hammer(4.));
}

#[test]
fn forest_impact_marker_waits_for_contact_and_then_expires() {
    let mut scene = Config {
        span: 1024,
        ..Default::default()
    }
    .scene(Landmark::Field)
    .unwrap();
    fire_test(&mut scene);
    let eye = Simulation::start(&scene).camera(53.).pos;
    let mut mark = Entity::new("След", Kind::Point, Vec3::ZERO);
    mark.hidden = true;
    mark.properties.push(("xsource_impact".into(), "1".into()));
    let id = scene.entities.len();
    scene.entities.push(mark);
    scene.entities.push(Entity::block(
        "Щит",
        eye + Vec3::X * to_hammer(8.),
        to_hammer(Vec3::new(0.1, 3., 8.)),
        0,
    ));
    let mut sim = Simulation::start(&scene);
    sim.step(
        &mut scene,
        PlayerInput {
            primary_action: true,
            pitch: -9.,
            ..Default::default()
        },
        FIXED_STEP,
    );
    assert!(scene.entities[id].hidden);
    assert_eq!(sim.ordnance.rounds.len(), 1);
    for _ in 0..2 {
        sim.step(&mut scene, PlayerInput::default(), FIXED_STEP);
    }
    assert!(!scene.entities[id].hidden);
    assert!((scene.entities[id].pos.x - eye.x - to_hammer(7.95)).abs() < 1.);
    for _ in 0..6 {
        sim.step(&mut scene, PlayerInput::default(), FIXED_STEP);
    }
    assert!(scene.entities[id].hidden);
}

fn armed_room(blocked: bool) -> (xsource::Scene, usize) {
    let mut scene = motion::walk_scene();
    fire_test(&mut scene);
    let id = scene
        .entities
        .iter()
        .position(|e| e.property("xsource_walk_route").is_some())
        .unwrap();
    let target = scene.spawn().unwrap().pos;
    let e = &mut scene.entities[id];
    e.properties.push(("xsource_raider".into(), "1".into()));
    e.angles.y = (target - e.pos).truncate().to_angle().to_degrees();
    if blocked {
        let wall = Entity::block(
            "Укрытие",
            (target + e.pos) * 0.5 + Vec3::Z * 56.,
            Vec3::new(500., 16., 160.),
            0,
        );
        scene.entities.push(wall);
    }
    (scene, id)
}
#[test]
fn sentry_aims_checks_cover_and_stops_firing_while_down() {
    for blocked in [true, false] {
        let (mut scene, id) = armed_room(blocked);
        let mut sim = Simulation::start(&scene);
        for tick in 0..154 {
            sim.step(&mut scene, PlayerInput::default(), FIXED_STEP);
            if tick < 28 {
                assert_eq!(sim.combat.guards[&id].shots, 0);
            }
        }
        let guard = &sim.combat.guards[&id];
        if blocked {
            assert_eq!(guard.shots, 0);
            assert_eq!(sim.health, 100.);
            continue;
        }
        assert!(
            guard.shots >= 3 && sim.health < 100.,
            "{guard:?}, hp {}",
            sim.health
        );
        let shots = guard.shots;
        let pos = scene.entities[id].pos + Vec3::Z * 50.;
        assert!(sim.apply_impulse_at(id, Vec3::X * 230., pos));
        for _ in 0..40 {
            sim.step(&mut scene, PlayerInput::default(), FIXED_STEP);
        }
        assert_ne!(
            sim.motion_states().next().unwrap().phase,
            motion::Phase::Walking
        );
        assert!(sim.combat.guards[&id].shots <= shots + 1);
    }
}

#[test]
fn duel_bursts_can_bring_down_a_shooter_without_removing_the_rig() {
    let mut scene = motion::duel_scene();
    let mut sim = Simulation::start(&scene);
    let id = sim.motion_states().next().unwrap().npc.unwrap();
    for _ in 0..400 {
        let target = sim.motion_states().next().unwrap().center_m;
        let mut cam = sim.camera(49.);
        cam.look_at(to_hammer(target));
        sim.step(
            &mut scene,
            PlayerInput {
                yaw: cam.yaw,
                pitch: cam.pitch,
                primary_action: true,
                ..Default::default()
            },
            FIXED_STEP,
        );
    }
    let g = &sim.combat.guards[&id];
    assert_eq!(g.hp, 0., "{g:?}");
    assert_eq!(
        sim.motion_states().next().unwrap().phase,
        motion::Phase::Fallen
    );
    assert!(!scene.entities[id].hidden);
    scene.validate().unwrap();
}

#[test]
fn alternate_shots_consume_the_right_ammo_and_obey_edges() {
    for tool in ["smg1", "ar2", "shotgun", "crossbow"] {
        let mut s = motion::walk_scene();
        fire_test(&mut s);
        s.entities
            .iter_mut()
            .find(|e| e.kind == Kind::Spawn)
            .unwrap()
            .properties
            .push(("xsource_tool".into(), tool.into()));
        let mut sim = Simulation::start(&s);
        let before = sim.camera(60.).fov;
        for _ in 0..12 {
            sim.step(
                &mut s,
                PlayerInput {
                    secondary_action: true,
                    ..Default::default()
                },
                FIXED_STEP,
            );
        }
        let active = sim.inventory.active().unwrap();
        assert_eq!(active.clip, if tool == "shotgun" { 2 } else { 4 });
        assert_eq!(
            sim.trial.as_ref().unwrap().alternate_ammo,
            if matches!(tool, "smg1" | "ar2") { 2 } else { 3 }
        );
        assert_eq!(sim.camera(60.).fov < before, tool == "crossbow");
    }
}

#[test]
fn held_aim_is_continuous_across_fixed_ticks_and_releases() {
    let mut scene = motion::duel_scene();
    let mut sim = Simulation::start(&scene);
    let initial = sim.camera(55.).fov;
    for _ in 0..36 {
        sim.step(
            &mut scene,
            PlayerInput {
                aim: true,
                ..Default::default()
            },
            FIXED_STEP / 2.,
        );
    }
    assert!(sim.aim_fraction > 0.99 && sim.camera(55.).fov < initial * 0.8);
    assert!(
        sim.held_view(&sim.camera(55.))
            .unwrap()
            .transform
            .is_finite()
    );
    for _ in 0..15 {
        sim.step(&mut scene, PlayerInput::default(), FIXED_STEP);
    }
    assert_eq!(sim.aim_fraction, 0.);
}

#[test]
fn imported_reload_tracks_authored_time_at_different_display_rates() {
    use std::sync::Arc;
    use xsource::anim::{AnimationClip, SequenceInfo, SkeletonData};
    for hz in [30, 60, 144] {
        let mut scene = motion::walk_scene();
        fire_test(&mut scene);
        let mut sk = SkeletonData {
            bones: vec![],
            face: None,
            attachments: vec![],
            layers: Default::default(),
            clips: vec![],
            sequences: vec![],
            vertices: vec![],
        };
        for (i, name) in ["idle", "reload"].iter().enumerate() {
            sk.clips.push(AnimationClip {
                name: name.to_string(),
                fps: 25.,
                frame_count: 51,
                looping: i == 0,
                tracks: vec![],
            });
            sk.sequences.push(SequenceInfo {
                name: name.to_string(),
                activity: String::new(),
                clip_index: i as u32,
                looping: i == 0,
                pose_param_x: None,
                pose_range_x: [0., 1.],
                blend_clips: vec![],
            });
        }
        let mut model = Entity::new("Test", Kind::Prop, Vec3::ZERO);
        model.mesh = Some(scene.meshes.len());
        model.hidden = true;
        model.solid = false;
        model
            .properties
            .push(("xsource_first_person".into(), "weapon_test".into()));
        scene.meshes.push(Arc::new(xsource::Mesh {
            skeleton: Some(Arc::new(sk)),
            ..Default::default()
        }));
        scene.entities.push(model);
        let mut sim = Simulation::start(&scene);
        sim.step(
            &mut scene,
            PlayerInput {
                primary_action: true,
                ..Default::default()
            },
            FIXED_STEP,
        );
        sim.step(
            &mut scene,
            PlayerInput {
                reload: true,
                ..Default::default()
            },
            FIXED_STEP,
        );
        let start = sim.tick_count();
        for _ in 0..hz * 3 {
            sim.step(&mut scene, PlayerInput::default(), 1. / hz as f32);
            if !sim.inventory.reloading() {
                break;
            }
            assert_eq!(sim.inventory.active().unwrap().clip, 3);
        }
        assert_eq!(sim.inventory.active().unwrap().clip, 4);
        assert!(
            (120..=122).contains(&(sim.tick_count() - start)),
            "{hz} Hz, tick {}",
            sim.tick_count() - start
        );
    }
}
