use xsource::{
    Entity, Scene, Vec3,
    sim::{
        FIXED_STEP, PlayerInput, Simulation,
        motion::{self, MotionState, Phase},
        units::{to_hammer, to_meters},
    },
};

fn tick(sim: &mut Simulation, scene: &mut Scene) -> MotionState {
    sim.step(
        scene,
        PlayerInput {
            yaw: sim.yaw,
            pitch: sim.pitch,
            ..Default::default()
        },
        FIXED_STEP,
    );
    state(sim)
}

fn state(sim: &Simulation) -> MotionState {
    sim.motion_states().next().unwrap()
}

fn lab() -> (Scene, Simulation, usize) {
    let scene = motion::walk_scene();
    let sim = Simulation::start(&scene);
    let id = state(&sim).npc.unwrap();
    (scene, sim, id)
}

#[test]
fn single_mesh_walks_without_a_locomotion_clip_and_changes_support() {
    let (mut scene, mut sim, id) = lab();
    let mesh = scene.entities[id].mesh.unwrap();
    let rest = scene.meshes[mesh].clone();
    let skeleton = rest.skeleton.as_ref().unwrap();
    assert_eq!(skeleton.clips.len(), 1);
    let idle = &skeleton.clips[0];
    assert_eq!(idle.name, "idle");
    assert!(idle.tracks.iter().all(|t| t.bone == 0
        && t.positions.windows(2).all(|p| p[0] == p[1])
        && t.rotations.windows(2).all(|q| q[0] == q[1])));
    let mut lifted = [0; 2];
    let mut deformed = 0;
    for _ in 0..156 {
        let s = tick(&mut sim, &mut scene);
        for (i, count) in lifted.iter_mut().enumerate() {
            if !s.supported_feet[i] && s.supported_feet[1 - i] && s.feet_m[i].z > 0.095 {
                *count += 1;
            }
        }
        let current = &scene.meshes[mesh];
        let count = current
            .vertices
            .iter()
            .zip(&rest.vertices)
            .filter(|(a, b)| a.pos.distance(b.pos) > to_hammer(0.13))
            .count();
        deformed = deformed.max(count);
        assert!(
            to_meters(scene.entities[id].pos)
                .truncate()
                .distance(s.center_m.truncate())
                < 0.18
        );
    }
    assert!(lifted.into_iter().all(|n| n > 12), "{lifted:?}");
    assert!(deformed > rest.vertices.len() / 8);
    // At walking pace the 2.6 s window includes the initial acceleration.
    assert!(
        state(&sim).center_m.x > 0.8 && (4..=6).contains(&state(&sim).steps),
        "{:?}",
        state(&sim)
    );
}

#[test]
fn both_speeds_round_corners_and_stop_without_stepping_forever() {
    for fast in [false, true] {
        let (mut scene, mut sim, _) = lab();
        if fast {
            sim.toggle_run();
        }
        let mut last = state(&sim);
        let mut crossed = false;
        for i in 1..=1440 {
            let s = tick(&mut sim, &mut scene);
            assert!(
                matches!(s.phase, Phase::Walking | Phase::Balancing),
                "tick={i} {s:?}"
            );
            crossed |= s.center_m.y > 1. && s.center_m.x < -1.;
            if i % 120 == 0 {
                assert!(s.steps > last.steps + 1, "stalled at {i} {s:?}");
                last = s;
            }
        }
        let cadence = last.steps as f32 * 60. / 24.;
        let expected = if fast { 135.0..=185.0 } else { 105.0..=140.0 };
        assert!(
            crossed && expected.contains(&cadence),
            "fast={fast}, steps per min={cadence}"
        );
        sim.toggle_walk();
        for _ in 0..150 {
            tick(&mut sim, &mut scene);
        }
        let stopped = state(&sim);
        assert!(
            stopped.paused && stopped.phase == Phase::Balancing,
            "{stopped:?}"
        );
        assert_eq!(stopped.supported_feet, [true, true]);
        for _ in 0..60 {
            tick(&mut sim, &mut scene);
        }
        assert!(state(&sim).center_m.distance(stopped.center_m) < 0.04);
        assert_eq!(state(&sim).steps, stopped.steps);
        sim.toggle_walk();
        for _ in 0..90 {
            tick(&mut sim, &mut scene);
        }
        assert!(state(&sim).steps > stopped.steps);
    }
}

#[test]
fn impact_interrupts_the_current_stride_then_navigation_resumes() {
    let (mut scene, mut sim, id) = lab();
    for _ in 0..90 {
        tick(&mut sim, &mut scene);
    }
    let before = state(&sim);
    assert!(sim.apply_impulse(id, Vec3::Y * 185.));
    let mut phases = Vec::new();
    let mut prev = before;
    for _ in 0..420 {
        let s = tick(&mut sim, &mut scene);
        if phases.last() != Some(&s.phase) {
            phases.push(s.phase);
        }
        assert!(s.center_m.distance(prev.center_m) < 0.13);
        if matches!(s.phase, Phase::Bracing | Phase::Fallen | Phase::Recovering) {
            assert_eq!(s.steps, before.steps);
        }
        prev = s;
    }
    assert!(
        phases.starts_with(&[Phase::Bracing, Phase::Fallen, Phase::Recovering]),
        "{phases:?}"
    );
    assert!(
        prev.phase == Phase::Walking && prev.steps >= before.steps + 3,
        "{prev:?}"
    );
    assert!(prev.center_m.x > 1.4);
}

#[test]
fn unmarked_npc_uses_real_navigation_shared_mesh_and_script_handoff() {
    let (mut scene, _, id) = lab();
    for e in &mut scene.entities {
        e.properties.retain(|(k, _)| !k.starts_with("xsource_"));
    }
    let mut copy = scene.entities[id].clone();
    copy.pos.y += to_hammer(2.5);
    scene.entities.push(copy);
    let second = scene.entities.len() - 1;
    let tmp = std::env::temp_dir().join(format!("xsource-walk-{}.xscene", std::process::id()));
    scene.save(&tmp).unwrap();
    let mut scene = Scene::load(&tmp).unwrap();
    std::fs::remove_file(tmp).unwrap();
    let mut sim = Simulation::start(&scene);
    assert_eq!(sim.motion_states().count(), 2);
    tick(&mut sim, &mut scene);
    assert_ne!(scene.entities[id].mesh, scene.entities[second].mesh);
    let goal = scene.entities[id].pos + Vec3::X * to_hammer(3.);
    sim.npcs.command_move_to(&scene, id, goal, false);
    for _ in 0..120 {
        tick(&mut sim, &mut scene);
    }
    assert!(
        state(&sim).steps >= 3 && state(&sim).center_m.x > -0.5,
        "{:?}",
        state(&sim)
    );
    sim.npcs.set_scripted(id, true);
    tick(&mut sim, &mut scene);
    assert_eq!(sim.motion_states().next().unwrap().npc, Some(second));
    assert!(!sim.apply_impulse(id, Vec3::X * 30.));
    scene.entities[id].pos = goal;
    sim.npcs.set_scripted(id, false);
    tick(&mut sim, &mut scene);
    assert!(to_meters(scene.entities[id].pos - goal).length() < 0.1);
    assert_eq!(sim.motion_states().count(), 2);
}

#[test]
fn explicit_opt_out_and_incomplete_skeleton_keep_the_ordinary_npc() {
    let (mut scene, _, id) = lab();
    let e = &mut scene.entities[id];
    let mesh = e.mesh.unwrap();
    e.properties
        .iter_mut()
        .find(|(k, _)| k == "xsource_active_ragdoll")
        .unwrap()
        .1 = "0".into();
    assert_eq!(Simulation::start(&scene).motion_states().count(), 0);
    scene.entities[id]
        .properties
        .retain(|(k, _)| k != "xsource_active_ragdoll");
    let model = std::sync::Arc::make_mut(&mut scene.meshes[mesh]);
    std::sync::Arc::make_mut(model.skeleton.as_mut().unwrap()).bones[5].name = "Other".into();
    let sim = Simulation::start(&scene);
    assert!(sim.npcs.agent(id).is_some());
    assert_eq!(sim.motion_states().count(), 0);
}

#[test]
fn contacts_follow_a_raised_surface_and_return_to_the_floor() {
    let (mut scene, _, _) = lab();
    scene.entities.push(Entity::block(
        "Порог",
        to_hammer(Vec3::new(0., -0.5, 0.035)),
        to_hammer(Vec3::new(1.7, 1.3, 0.07)),
        0,
    ));
    let mut sim = Simulation::start(&scene);
    let mut on_top = [false; 2];
    for _ in 0..205 {
        let s = tick(&mut sim, &mut scene);
        for (i, touch) in on_top.iter_mut().enumerate() {
            *touch |= s.supported_feet[i] && s.feet_m[i].z > 0.115 && s.feet_m[i].x.abs() < 0.65;
        }
    }
    assert_eq!(on_top, [true, true]);
    let end = state(&sim);
    assert!(
        end.center_m.x > 1.3 && end.feet_m.iter().any(|p| p.z < 0.08),
        "{end:?}"
    );
}

#[test]
fn the_lab_crosshair_selects_a_live_limb_and_shoves_it() {
    let (mut scene, mut sim, _) = lab();
    for _ in 0..90 {
        tick(&mut sim, &mut scene);
    }
    assert!(
        sim.prompt.as_deref().is_some_and(|s| s.contains("толчок")),
        "{:?}",
        sim.prompt
    );
    sim.step(
        &mut scene,
        PlayerInput {
            interact: true,
            sprint: true,
            yaw: sim.yaw,
            pitch: sim.pitch,
            ..Default::default()
        },
        FIXED_STEP,
    );
    assert_eq!(state(&sim).phase, Phase::Bracing);
}

#[test]
fn gallery_keeps_the_skin_and_remaps_materials_but_ignores_map_entities() {
    let (mut source, _, id) = lab();
    source.entities.swap(0, id);
    let mesh = source.entities[0].mesh.unwrap();
    let first = source.meshes[mesh].vertices[0];
    let material = &source.materials[first.material as usize].name;
    source.entities[0]
        .properties
        .push(("OnPlayerUse".into(), "ignored".into()));
    let mut room = motion::model_room(source.clone(), false).unwrap();
    let mut sim = Simulation::start(&room);
    let actor = state(&sim).npc.unwrap();
    let m = &room.meshes[room.entities[actor].mesh.unwrap()];
    assert_eq!(
        &room.materials[m.vertices[0].material as usize].name,
        material
    );
    assert!(room.entities[actor].property("OnPlayerUse").is_none());
    for _ in 0..90 {
        tick(&mut sim, &mut room);
    }
    assert!(state(&sim).steps >= 3);

    let view = motion::model_room(source.clone(), true).unwrap();
    assert_eq!(Simulation::start(&view).motion_states().count(), 0);
    let bounds = view.bounds(view.entities.last().unwrap());
    assert!(bounds.min.z.abs() < 0.01 && bounds.center().truncate().length() < 0.01);
    source.entities[0].mesh = Some(usize::MAX);
    assert!(motion::model_room(source, false).is_err());
}
