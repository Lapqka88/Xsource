use xsource::{
    Entity, Kind, Scene, Vec2, Vec3,
    coast::beach_height,
    sim::{
        FIXED_STEP, PlayerInput, Simulation,
        units::{to_hammer, to_meters},
    },
};

fn empty_beach() -> Scene {
    let mut scene = Scene::new("Берег");
    let mut e = Entity::new("Песок", Kind::World, Vec3::ZERO);
    e.solid = false;
    e.properties.push(("xsource_ground".into(), "sand".into()));
    scene.entities.push(e);
    let p = Vec2::new(-3., -4.);
    scene.entities.push(Entity::new(
        "Старт",
        Kind::Spawn,
        to_hammer(p.extend(beach_height(p))),
    ));
    scene
}

fn ball(scene: &mut Scene, p: Vec2, r: f32, z: f32) -> usize {
    let mut e = Entity::new("Шар", Kind::Prop, to_hammer(p.extend(z)));
    e.scale = Vec3::splat(to_hammer(2. * r));
    e.mesh = Some(0);
    for (key, value) in [
        ("classname", "prop_physics"),
        ("xsource_material", "concrete"),
        ("xsource_collider", "sphere"),
    ] {
        e.properties.push((key.into(), value.into()));
    }
    let id = scene.entities.len();
    scene.entities.push(e);
    id
}

#[test]
fn rigid_load_dents_sand_and_another_body_uses_the_new_support() {
    let mut scene = empty_beach();
    let p = Vec2::new(0.02, -2.61); // near four tiles
    let original = beach_height(p);
    let rock = ball(&mut scene, p, 0.51, original + 0.93);
    let mut sim = Simulation::start(&scene);
    let mut impulse = 0.;
    for _ in 0..180 {
        sim.step(&mut scene, PlayerInput::default(), FIXED_STEP);
        let contact: f32 = sim
            .contacts()
            .iter()
            .filter(|e| e.other == Some(0))
            .map(|e| e.impulse_ns.z)
            .sum();
        impulse += contact;
    }
    let coast = sim.coast.as_ref().unwrap();
    let b = sim.body_state(rock).unwrap();
    let center = b.center_m.truncate();
    let height = coast.ground.elevation(center);
    assert!(
        (0.7..1.3).contains(&(impulse / (3. * 9.81 * b.mass_kg))),
        "J={impulse} {b:?} {:?}",
        coast.immersion[rock]
    );
    assert!(height < beach_height(center) - 0.115);
    assert!((b.center_m.z - height - 0.51).abs() < 0.07);
    assert!(coast.ground.volume_error().abs() < 0.0001);
    let bed = coast.ground.clone();
    let mut scene = empty_beach();
    let id = ball(&mut scene, center, 0.038, original + 0.5);
    let mut second = Simulation::start(&scene);
    let dest = &mut second.coast.as_mut().unwrap().ground;
    // Transfer the same profile to isolate how support is reconstructed.
    dest.replace_with(bed);
    for _ in 0..100 {
        second.step(&mut scene, PlayerInput::default(), FIXED_STEP);
    }
    let ball = second.body_state(id).unwrap();
    assert!(ball.center_m.z < original - 0.065, "{ball:?}");
    assert!(
        (ball.center_m.z
            - second
                .coast
                .as_ref()
                .unwrap()
                .ground
                .elevation(ball.center_m.truncate())
            - 0.038)
            .abs()
            < 0.025
    );
}

#[test]
fn walking_leaves_physical_footprints() {
    let mut scene = empty_beach();
    let mut sim = Simulation::start(&scene);
    for _ in 0..90 {
        sim.step(
            &mut scene,
            PlayerInput {
                forward: 1.,
                ..Default::default()
            },
            FIXED_STEP,
        );
    }
    let ground = &sim.coast.as_ref().unwrap().ground;
    let feet = to_meters(sim.player_pos);
    assert!(feet.x > -0.6 && sim.grounded);
    assert!((feet.z - ground.elevation(feet.truncate())).abs() < 0.012);
    assert!(ground.version() > 1);
    assert!(ground.volume_error().abs() < 1e-6);
}

#[test]
fn thin_shells_remain_above_moving_berms_on_the_full_beach() {
    let mut scene = xsource::coast::beach();
    scene.validate().unwrap();
    let mut sim = Simulation::start(&scene);
    assert!(sim.body_states().count() >= 100);
    let input = PlayerInput {
        yaw: sim.yaw,
        pitch: sim.pitch,
        ..Default::default()
    };
    for tick in 0..150 {
        sim.step(&mut scene, input, FIXED_STEP);
        let bed = &sim.coast.as_ref().unwrap().ground;
        for b in sim.body_states() {
            let gap = b.center_m.z - bed.elevation(b.center_m.truncate());
            assert!(
                gap.is_finite() && gap > -0.035,
                "tick={tick} entity={} gap={gap}",
                b.entity
            );
            assert!(b.velocity_mps.is_finite() && b.angular_velocity_rad_s.is_finite());
        }
    }
    assert!(sim.coast.as_ref().unwrap().ground.volume_error().abs() < 0.00005);
}

#[test]
fn displacing_water_lifts_wood_but_stone_sinks() {
    let mut scene = empty_beach();
    let wood = ball(&mut scene, Vec2::new(-1., 5.6), 0.17, -0.46);
    let rock = ball(&mut scene, Vec2::new(1., 5.6), 0.17, -0.46);
    scene.entities[wood]
        .properties
        .iter_mut()
        .find(|p| p.0 == "xsource_material")
        .unwrap()
        .1 = "wood".to_string();
    let mut sim = Simulation::start(&scene);
    for i in 0..96 {
        sim.step(&mut scene, Default::default(), FIXED_STEP);
        if i == 4 {
            assert!(sim.body_state(wood).unwrap().velocity_mps.z > 0.1);
            assert!(sim.body_state(rock).unwrap().velocity_mps.z < -0.1);
        }
    }
    let a = sim.body_state(wood).unwrap();
    let b = sim.body_state(rock).unwrap();
    let coast = sim.coast.as_ref().unwrap();
    assert!(
        a.center_m.z > -0.32 && b.center_m.z < -0.74,
        "wood {a:?} stone {b:?}"
    );
    assert!(coast.immersion[wood].wet > 0.9 && coast.immersion[rock].wet > 0.9);
    assert!(coast.water.mass_error_m3().abs() < 0.0005);
}

#[test]
fn ordinary_grip_leaves_heavy_rock_supported_then_strong_grip_lifts_and_spins_it() {
    let mut scene = empty_beach();
    let p = Vec2::new(-1., -4.);
    let id = ball(&mut scene, p, 0.44, beach_height(p) + 0.448);
    let mut sim = Simulation::start(&scene);
    let mut camera = sim.camera(65.);
    camera.look_at(scene.entities[id].pos);
    let mut input = PlayerInput {
        interact: true,
        yaw: camera.yaw,
        pitch: camera.pitch,
        ..Default::default()
    };
    sim.step(&mut scene, input, FIXED_STEP * 0.25);
    input.interact = false;
    sim.step(&mut scene, input, FIXED_STEP * 0.75);
    assert_eq!(sim.coast.as_ref().unwrap().hand.grip, Some(id));
    assert_eq!(sim.held_prop, None);
    input.pitch = -6.;
    for _ in 0..55 {
        sim.step(&mut scene, input, FIXED_STEP);
    }
    let before = sim.body_state(id).unwrap();
    assert!(
        before.mass_kg > 100. && before.center_m.z < 1.,
        "{before:?}"
    );
    input.coast.strong = true;
    input.coast.spin = true;
    sim.step(&mut scene, input, FIXED_STEP * 4.);
    assert!(sim.coast.as_ref().unwrap().hand.strong);
    input.coast.strong = false;
    for _ in 0..46 {
        sim.step(&mut scene, input, FIXED_STEP);
    }
    let high = sim.body_state(id).unwrap();
    assert_eq!(sim.held_prop, Some(id));
    assert!(
        high.center_m.z > before.center_m.z + 0.93 && high.angular_velocity_rad_s.length() > 2.4,
        "{high:?}"
    );
    input.interact = true;
    sim.step(&mut scene, input, FIXED_STEP);
    assert_eq!(sim.held_prop, None);
    let free = sim.body_state(id).unwrap();
    assert!(free.velocity_mps.z < -0.08 && free.angular_velocity_rad_s.length() > 2.);
    assert!(sim.coast.as_ref().unwrap().ground.elevation(p) < beach_height(p) - 0.073);
}

#[test]
fn coast_ray_stops_at_sand_and_release_preserves_throw_momentum() {
    let mut scene = empty_beach();
    let p = Vec2::new(-1.65, -4.);
    let id = ball(&mut scene, p, 0.069, beach_height(p) + 0.07);
    let mut sim = Simulation::start(&scene);
    let mut camera = sim.camera(65.);
    camera.look_at(scene.entities[id].pos);
    let view = to_meters(camera.pos);
    let first = sim.touch_coast(view, camera.forward(), 3., None).unwrap();
    assert_eq!(first.entity, id);
    let second = sim
        .touch_coast(view, camera.forward(), 3., Some(id))
        .unwrap();
    assert_eq!(second.entity, 0);
    assert!(second.distance > first.distance);
    let mut input = PlayerInput {
        yaw: camera.yaw,
        pitch: camera.pitch,
        primary_action: true,
        ..Default::default()
    };
    input.coast.grab = true;
    sim.step(&mut scene, input, FIXED_STEP);
    input.coast.grab = false;
    input.pitch = 0.;
    for _ in 0..32 {
        sim.step(&mut scene, input, FIXED_STEP);
    }
    assert_eq!(sim.held_prop, Some(id));
    input.coast.throw = true;
    sim.step(&mut scene, input, FIXED_STEP);
    assert_eq!(sim.held_prop, None);
    assert!(sim.body_state(id).unwrap().velocity_mps.x > 7.);
}

#[test]
fn lift_uses_the_same_commands_with_multiple_ticks_per_frame() {
    let mut scene = xsource::coast::beach();
    let mut sim = Simulation::start(&scene);
    let at = Vec2::new(-0.74, -3.22);
    let id = scene
        .entities
        .iter()
        .position(|e| e.name == "Валун 01")
        .unwrap();
    let z = sim.body_state(id).unwrap().center_m.z;
    sim.coast.as_mut().unwrap().take = Some(xsource::coast::Take::Lift);
    let mut observed = Vec::new();
    for frame in 0..110 {
        sim.step_with_observer(&mut scene, PlayerInput::default(), 3. * FIXED_STEP, |p| {
            observed.push(p)
        });
        if frame == 36 {
            assert_eq!(sim.held_prop, Some(id));
            assert!(sim.body_state(id).unwrap().center_m.z > z + 1.);
        }
    }
    assert_eq!(observed.len(), 330);
    assert_eq!(observed.iter().filter(|p| p.coast.strong).count(), 1);
    assert_eq!(observed.iter().filter(|p| p.interact).count(), 2);
    assert_eq!(sim.held_prop, None);
    assert!(sim.body_state(id).unwrap().center_m.truncate().distance(at) > 2.);
    let c = sim.coast.as_ref().unwrap();
    assert!(c.ground.elevation(at) < beach_height(at) - 0.25);
    // The displaced sand used to pile into a 42 cm ring after lifting the
    // first large boulder. Measure positive relief above the original bed.
    let mut rim = 0_f32;
    let mut raised = 0;
    for (i, &height) in c.ground.heights().iter().enumerate() {
        let rise = height - beach_height(xsource::coast::Ground::point(i));
        rim = rim.max(rise);
        if rise > 0.15 {
            raised += 1;
        }
    }
    assert!(
        rim < 0.24 && raised < 460,
        "rim={rim:.3} m, cells>15cm={raised}"
    );
    assert!(c.water.sample(at).depth < 0.0001);
    assert!(c.ground.volume_error().abs() < 0.0001);
    assert!(to_meters(sim.player_pos.x) > -3.4);
}

#[test]
fn camera_can_cross_the_free_surface_in_both_directions() {
    let mut scene = empty_beach();
    scene.entities[1].pos = to_hammer(Vec3::new(0., 7.5, -1.27));
    let mut sim = Simulation::start(&scene);
    let mut eye = Vec3::ZERO;
    for tick in 0..170 {
        sim.step(
            &mut scene,
            PlayerInput {
                crouch: tick < 76,
                jump: tick >= 76,
                ..Default::default()
            },
            FIXED_STEP,
        );
        let camera = to_meters(sim.camera(65.).pos);
        eye = camera;
        if tick == 70 {
            assert!(
                eye.z
                    < sim
                        .coast
                        .as_ref()
                        .unwrap()
                        .water
                        .sample(eye.truncate())
                        .surface
                        - 0.24
            );
        }
    }
    assert!(
        eye.z
            > sim
                .coast
                .as_ref()
                .unwrap()
                .water
                .sample(eye.truncate())
                .surface
    );
}

fn check_loose_volume(sim: &Simulation, tick: usize) {
    let c = sim.coast.as_ref().unwrap();
    let g = &c.grains;
    let earth = c.ground.net_transfer_m3();
    let carried = g.inventory_m3() + c.water.suspended_m3() + c.water.sediment_out_m3();
    assert!(
        g.residual_m3().abs() < 2e-7,
        "tick {tick}, grain residual {}",
        g.residual_m3()
    );
    assert!(
        (earth - carried).abs() < 2e-6,
        "tick {tick}, ground {earth}, carried {carried}"
    );
}

#[test]
fn pour_moves_a_finite_load_from_a_hole_to_a_mound() {
    let mut scene = xsource::coast::beach();
    let mut sim = Simulation::start(&scene);
    sim.coast.as_mut().unwrap().take = Some(xsource::coast::Take::Pour);
    let mut pit = Vec2::ZERO;
    let mut pile = Vec2::ZERO;
    for tick in 0..310 {
        sim.step(&mut scene, PlayerInput::default(), FIXED_STEP);
        let c = sim.coast.as_ref().unwrap();
        if tick == 30 {
            pit = c.hand.focus.unwrap().point.truncate();
        }
        if tick == 72 {
            assert!((c.grains.hand_m3 - 0.0037).abs() < 1e-6);
        }
        if tick == 143 {
            pile = c.hand.focus.unwrap().point.truncate();
            assert!(c.grains.hand_m3 > 0. && !c.grains.falling.is_empty());
        }
        if tick % 20 == 0 {
            check_loose_volume(&sim, tick);
        }
    }
    let c = sim.coast.as_ref().unwrap();
    assert!(pit.distance(pile) > 0.52);
    assert!(c.ground.elevation(pit) < beach_height(pit) - 0.036);
    assert!(
        c.ground.elevation(pile) > beach_height(pile) + 0.041,
        "pile={pile:?} gain={}",
        c.ground.elevation(pile) - beach_height(pile)
    );
    assert!(c.grains.falling.is_empty() && c.grains.hand_m3 == 0.);
    assert!(c.grains.returned_m3 > 0.0034);
    check_loose_volume(&sim, 310);
}

#[test]
fn grains_settle_on_the_moving_stone_then_the_incoming_surge_carries_them() {
    let mut scene = xsource::coast::beach();
    let mut sim = Simulation::start(&scene);
    let coast = sim.coast.as_mut().unwrap();
    coast.take = Some(xsource::coast::Take::Coat);
    assert!(coast.water.trigger_surge());
    let mut caught = 0.;
    let mut target = 0;
    for tick in 0..440 {
        sim.step(&mut scene, PlayerInput::default(), FIXED_STEP);
        let coast = sim.coast.as_ref().unwrap();
        let g = &coast.grains;
        if tick == 128 {
            target = coast.hand.focus.unwrap().entity;
            assert_ne!(target, coast.ground_id);
        }
        if tick == 263 {
            caught = g
                .coats
                .iter()
                .filter(|s| s.entity == target)
                .map(|s| f64::from(s.volume_m3))
                .sum::<f64>();
            assert!(caught > 0.00055 && caught < g.dug_m3, "caught {caught}");
            assert!(g.washed_m3 < 0.00004);
        }
        if tick % 20 == 0 {
            check_loose_volume(&sim, tick);
        }
    }
    let c = sim.coast.as_ref().unwrap();
    assert!(c.grains.washed_m3 > caught * 0.9);
    assert!(c.grains.suspended_m3 > caught * 0.8);
    assert!(c.grains.inventory_m3() < 0.00005);
    assert!(c.water.mass_error_m3().abs() < 0.001);
    check_loose_volume(&sim, 440);
}

#[test]
fn wet_scoop_moves_pore_water_to_dry_sand_without_an_external_source() {
    let mut scene = empty_beach();
    let stand = Vec2::new(0.1, -2.62);
    scene.entities[1].pos = to_hammer(stand.extend(beach_height(stand)));
    let mut sim = Simulation::start(&scene);
    let at = Vec2::new(0.1, -1.23);
    let mut eye = sim.camera(63.);
    eye.look_at(to_hammer(at.extend(beach_height(at))));
    let mut cmd = PlayerInput {
        yaw: eye.yaw,
        pitch: eye.pitch,
        interact: true,
        ..Default::default()
    };
    sim.step(&mut scene, cmd, FIXED_STEP);
    let c = sim.coast.as_ref().unwrap();
    let held = c.grains.pore_water_m3();
    assert!(held > 0.00005 && held < 0.00082, "water in scoop {held}");
    cmd.interact = false;
    cmd.yaw = -90.;
    cmd.pitch = 49.;
    for _ in 0..15 {
        sim.step(&mut scene, cmd, FIXED_STEP);
    }
    let c = sim.coast.as_ref().unwrap();
    let landing = c.hand.focus.unwrap().point.truncate();
    assert!(c.ground.wetness(landing) < 0.001);
    for t in 0..130 {
        cmd.coast.throw = t == 0;
        sim.step(&mut scene, cmd, FIXED_STEP);
        let c = sim.coast.as_ref().unwrap();
        if t % 10 == 0 {
            let error = c
                .water
                .coupled_error_m3(&c.ground, c.grains.pore_water_m3());
            assert!(error.abs() < 0.000055, "t={t} water={error:.9}");
        }
    }
    let c = sim.coast.as_ref().unwrap();
    assert!(
        c.ground.wetness(landing) > 0.21,
        "landing={landing:?} moisture={}",
        c.ground.wetness(landing)
    );
    assert!(c.grains.inventory_m3() < 1e-8);
    assert!(c.ground.elevation(landing) > beach_height(landing) + 0.029);
    check_loose_volume(&sim, 146);
}

#[test]
fn beach_trials_use_a_real_first_hit_and_switch_once_on_a_multi_tick_frame() {
    use xsource::sim::BeachGame;
    let mut scene = empty_beach();
    let target_at = Vec2::new(0.7, -4.);
    let target = ball(&mut scene, target_at, 0.61, beach_height(target_at) + 0.61);
    let at = Vec2::new(-1.6, -4.);
    let stone = ball(&mut scene, at, 0.056, beach_height(at) + 0.057);
    let mut sim = Simulation::start(&scene);
    let mut camera = sim.camera(63.);
    camera.look_at(scene.entities[target].pos);
    let mut cmd = PlayerInput {
        yaw: camera.yaw,
        pitch: camera.pitch,
        ..Default::default()
    };
    cmd.coast.game = true;
    sim.step(&mut scene, cmd, FIXED_STEP * 3.);
    let t = &sim.coast.as_ref().unwrap().trials;
    assert_eq!(t.mode, BeachGame::Aim);
    assert_eq!(t.target, Some(target));
    cmd.coast.game = false;
    camera.look_at(scene.entities[stone].pos);
    cmd.pitch = camera.pitch;
    cmd.yaw = camera.yaw;
    cmd.interact = true;
    sim.step(&mut scene, cmd, FIXED_STEP);
    cmd.interact = false;
    assert_eq!(sim.held_prop, Some(stone));
    camera.look_at(scene.entities[target].pos);
    cmd.yaw = camera.yaw;
    cmd.pitch = camera.pitch - 9.;
    for _ in 0..45 {
        sim.step(&mut scene, cmd, FIXED_STEP);
    }
    let mut snapshot = sim.clone();
    let mut alternate = scene.clone();
    cmd.coast.throw = true;
    sim.step(&mut scene, cmd, FIXED_STEP);
    assert!(sim.coast.as_ref().unwrap().trials.in_flight());
    cmd.coast.throw = false;
    for _ in 0..52 {
        sim.step(&mut scene, cmd, FIXED_STEP);
    }
    let t = &sim.coast.as_ref().unwrap().trials;
    assert_eq!((t.hits, t.attempts, t.streak), (1, 1, 1), "{t:?}");
    snapshot.beach_game(&alternate, BeachGame::Distance, false);
    for tick in 0..60 {
        cmd.coast.throw = tick == 0;
        snapshot.step(&mut alternate, cmd, FIXED_STEP);
    }
    let distance = &snapshot.coast.as_ref().unwrap().trials;
    assert!(distance.best_m > 1.3 && (distance.best_m - t.metres).abs() < 0.03);
    assert_eq!(distance.hits, 0);
    snapshot.beach_game(&alternate, BeachGame::Mound, false);
    let trial = &snapshot.coast.as_ref().unwrap().trials;
    let goal = trial.mark_m.unwrap().truncate();
    assert_eq!(trial.height_m, 0.);
    snapshot
        .coast
        .as_mut()
        .unwrap()
        .ground
        .transfer(goal, 0.16, 0.003);
    snapshot.step(&mut alternate, cmd, FIXED_STEP);
    assert!(snapshot.coast.as_ref().unwrap().trials.height_m > 0.025);
    snapshot.beach_game(&alternate, BeachGame::Free, false);
    assert!(snapshot.coast.as_ref().unwrap().trials.mark_m.is_none());
}
