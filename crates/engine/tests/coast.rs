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
