use xsource::{
    Bounds, Entity, Hull, Scene, Vec3, Volume,
    sim::{
        ColliderKind, FIXED_STEP, PlayerInput, Simulation,
        materials::{BodySettings, MATERIALS, MassSource, lookup},
        units::{to_hammer, to_meters},
    },
};

fn body(scene: &mut Scene, pos: Vec3, edge: f32, material: &str) -> usize {
    let id = scene.entities.len();
    let mut e = Entity::block("Test", pos, Vec3::splat(edge), 0);
    e.properties
        .push(("classname".into(), "prop_physics".into()));
    e.properties
        .push(("xsource_material".into(), material.into()));
    scene.entities.push(e);
    id
}

fn run(sim: &mut Simulation, scene: &mut Scene, ticks: usize) {
    for _ in 0..ticks {
        sim.step(scene, PlayerInput::default(), FIXED_STEP);
        assert!(
            sim.body_states()
                .all(|b| b.kinetic_energy_j().is_finite()
                    && scene.entities[b.entity].pos.is_finite())
        );
    }
}

#[test]
fn off_center_impulse_has_the_expected_angular_momentum_and_energy() {
    let mut scene = Scene::empty_level();
    let origin = Vec3::Z * 180.;
    let id = body(&mut scene, origin, to_hammer(0.4f32), "wood");
    scene.entities[id]
        .properties
        .push(("massoverride".into(), "2".into()));
    let mut sim = Simulation::start(&scene);
    let arm = Vec3::Y * to_hammer(0.1f32);
    assert!(sim.apply_impulse_at(id, Vec3::X, origin + arm));
    let state = sim.body_state(id).unwrap();
    let inertia = 2. * 0.4f32.powi(2) / 6.;
    assert!(state.velocity_mps.distance(Vec3::X * 0.5) < 1e-5);
    assert!((state.inertia_kg_m2.z_axis.z - inertia).abs() < 1e-6);
    assert!(state.angular_momentum().distance(Vec3::NEG_Z * 0.1) < 1e-5);
    assert!((state.kinetic_energy_j() - (0.25 + 0.005 / inertia)).abs() < 1e-5);
    let (mut copy, mut clone) = (scene.clone(), sim.clone());
    run(&mut sim, &mut scene, 10);
    run(&mut clone, &mut copy, 10);
    assert!(scene.entities[id].angles.y < -15.);
    assert!(scene.entities[id].angles.distance(copy.entities[id].angles) < 1e-4);
    assert!(scene.entities[id].pos.distance(copy.entities[id].pos) < 1e-4);
    assert!(sim.body_state(id).unwrap().angular_momentum().length() <= 0.10001);
}

#[test]
fn collider_drives_mass_and_asymmetric_center_of_mass() {
    let mut scene = Scene::empty_level();
    let origin = Vec3::Z * 40.;
    let edge = to_hammer(0.2f32);
    let id = body(&mut scene, origin, edge, "wood");
    scene.entities[id]
        .properties
        .push(("xsource_collider".into(), "sphere".into()));
    let sim = Simulation::start(&scene);
    let sphere = sim.body_state(id).unwrap();
    assert_eq!(sphere.collider, ColliderKind::Sphere);
    let mass = 600. * std::f32::consts::PI * 4. / 3. * 0.1f32.powi(3);
    assert!((sphere.mass_kg - mass).abs() < 1e-4);
    let e = &mut scene.entities[id];
    e.properties.last_mut().unwrap().1 = "compound".into();
    e.angles.y = 90.;
    for spec in ["0 0 0 4 4 4", "6 0 0 8 4 4"] {
        e.properties.push(("xsource_box".into(), spec.into()));
    }
    let sim = Simulation::start(&scene);
    let pair = sim.body_state(id).unwrap();
    assert_eq!(pair.collider, ColliderKind::Compound);
    assert!(pair.center_m.distance(to_meters(origin + Vec3::Y * 4.)) < 1e-5);
    assert!((pair.mass_kg - 600. * 192. * 0.0254f32.powi(3)).abs() < 1e-4);
    scene.entities[id]
        .properties
        .push(("xsource_box".into(), "NaN 0 0 2 2 2".into()));
    assert_eq!(
        Simulation::start(&scene).body_state(id).unwrap().collider,
        ColliderKind::Box
    );
}

#[test]
fn authored_shapes_and_decomposition_produce_finite_inertia() {
    for (name, kind) in [
        ("decompose", ColliderKind::Decomposition),
        ("cylinder", ColliderKind::Cylinder),
        ("capsule", ColliderKind::Capsule),
        ("convex", ColliderKind::Convex),
    ] {
        let mut scene = Scene::empty_level();
        let id = body(&mut scene, Vec3::Z * 40., 10., "steel");
        let e = &mut scene.entities[id];
        e.scale.z *= 2.;
        if name == "convex" {
            e.mesh = Some(1);
        }
        e.properties.push(("xsource_collider".into(), name.into()));
        let mut sim = Simulation::start(&scene);
        let state = sim.body_state(id).unwrap();
        assert_eq!(state.collider, kind);
        assert!(state.inertia_kg_m2.determinant() > 0.);
        run(&mut sim, &mut scene, 90);
        assert!(scene.entities[id].pos.z >= 4.);
    }
}

#[test]
fn only_solid_map_hulls_hold_up_props() {
    for kind in [Volume::Solid, Volume::PlayerClip, Volume::Water] {
        let mut scene = Scene::empty_level();
        std::sync::Arc::make_mut(&mut scene.space).hulls.push(Hull {
            bounds: Bounds {
                min: Vec3::new(-100., -100., 0.),
                max: Vec3::new(100., 100., 20.),
            },
            planes: vec![Vec3::new(1., 0., 1.).extend(60.)],
            kind,
        });
        let id = body(&mut scene, Vec3::Z * 40., 8., "wood");
        let mut sim = Simulation::start(&scene);
        run(&mut sim, &mut scene, 180);
        let expected = if kind == Volume::Solid { 24. } else { 4. };
        assert!((scene.entities[id].pos.z - expected).abs() < 0.2);
    }
}

#[test]
fn ten_high_stack_sleeps_with_less_than_a_centimeter_of_compression() {
    let mut scene = Scene::empty_level();
    for layer in 0..10 {
        let id = body(
            &mut scene,
            to_hammer(Vec3::Z * (0.22 + layer as f32 * 0.42)),
            to_hammer(0.4f32),
            "concrete",
        );
        scene.entities[id]
            .properties
            .push(("massoverride".into(), "10".into()));
    }
    let mut sim = Simulation::start(&scene);
    run(&mut sim, &mut scene, 660);
    assert_eq!(sim.frame_stats().sleeping_bodies, 10);
    for (layer, b) in sim.body_states().enumerate() {
        let height = 0.2 + layer as f32 * 0.4;
        assert!(
            b.center_m.distance(Vec3::Z * height) < 0.01,
            "layer {layer}: {:?}",
            b.center_m
        );
    }
}

#[test]
fn narrow_wall_stops_fast_body_and_rejects_bad_impulses() {
    let mut scene = Scene::empty_level();
    let id = body(&mut scene, Vec3::Z * 40., 4., "wood");
    scene.entities.push(Entity::block(
        "Foil",
        Vec3::new(8., 0., 40.),
        Vec3::new(0.25, 100., 80.),
        0,
    ));
    let mut sim = Simulation::start(&scene);
    let mass = sim.body_state(id).unwrap().mass_kg;
    for invalid in [f32::NAN, f32::INFINITY, 1000.] {
        assert!(!sim.apply_impulse(id, Vec3::X * invalid));
    }
    assert_eq!(sim.body_state(id).unwrap().velocity_mps, Vec3::ZERO);
    assert!(sim.apply_impulse(id, Vec3::X * (mass * 50.)));
    run(&mut sim, &mut scene, 1);
    assert!(scene.entities[id].pos.x < 6.1);
    run(&mut sim, &mut scene, 20);
    assert!(scene.entities[id].pos.x < 6.1);
}

#[test]
fn contact_transfers_momentum_once_without_adding_kinetic_energy() {
    let mut scene = Scene::empty_level();
    let left = body(&mut scene, Vec3::Z * 80., 8., "rubber");
    let right = body(&mut scene, Vec3::new(10., 0., 80.), 8., "wood");
    let mut sim = Simulation::start(&scene);
    let first = sim.body_state(left).unwrap();
    let initial_momentum = 4. * first.mass_kg;
    assert!(sim.apply_impulse(left, Vec3::X * initial_momentum));
    let energy_before = sim.body_state(left).unwrap().kinetic_energy_j();
    run(&mut sim, &mut scene, 5);
    let a = sim.body_state(left).unwrap();
    let b = sim.body_state(right).unwrap();
    assert!(b.velocity_mps.x > 0.1);
    let momentum = a.velocity_mps.x * a.mass_kg + b.velocity_mps.x * b.mass_kg;
    assert!((momentum - initial_momentum).abs() < 0.001 * initial_momentum);
    let horizontal =
        0.5 * (a.mass_kg * a.velocity_mps.x.powi(2) + b.mass_kg * b.velocity_mps.x.powi(2));
    assert!(horizontal <= energy_before * 1.001);
}

#[test]
fn sleep_ends_when_support_is_removed() {
    let mut scene = Scene::empty_level();
    let id = body(&mut scene, Vec3::new(0., 0., 36.), 8., "wood");
    let pedestal = scene.entities.len();
    scene.entities.push(Entity::block(
        "Platform",
        Vec3::Z * 12.,
        Vec3::splat(24.),
        0,
    ));
    let mut sim = Simulation::start(&scene);
    run(&mut sim, &mut scene, 240);
    assert!(sim.body_state(id).unwrap().asleep);
    assert!((scene.entities[id].pos.z - 28.).abs() < 0.2);
    scene.entities[pedestal].solid = false;
    run(&mut sim, &mut scene, 60);
    assert!((scene.entities[id].pos.z - 4.).abs() < 0.2);
}

#[test]
fn contact_surface_affects_braking_distance() {
    let distance = |ground: &str| {
        let mut scene = Scene::empty_level();
        scene.entities[0]
            .properties
            .push(("xsource_material".into(), ground.into()));
        let id = body(&mut scene, Vec3::new(0., 0., 8.), 16., "wood");
        let mut sim = Simulation::start(&scene);
        let mass = sim.body_state(id).unwrap().mass_kg;
        assert!(sim.apply_impulse(id, Vec3::X * (mass * 2.)));
        run(&mut sim, &mut scene, 180);
        scene.entities[id].pos.x
    };
    assert!(distance("ice") > distance("concrete") * 2.);
}

#[test]
fn grip_cannot_teleport_or_lift_more_than_its_force_limit() {
    let mut scene = Scene::empty_level();
    let start = Vec3::new(-104., 0., 65.);
    let id = body(&mut scene, start, 8., "wood");
    scene.entities[id]
        .properties
        .push(("xsource_grab_n".into(), "1".into()));
    let mut sim = Simulation::start(&scene);
    sim.step(
        &mut scene,
        PlayerInput {
            interact: true,
            ..Default::default()
        },
        FIXED_STEP,
    );
    assert!(sim.held_prop.is_none());
    assert!(scene.entities[id].pos.distance(start) < 1.);
}

#[test]
fn material_library_and_hammer_conversion() {
    assert!((to_meters(100.0_f32) - 2.54).abs() < 1e-6);
    let point = Vec3::new(12., -1024., 5.);
    assert!(point.distance(to_hammer(to_meters(point))) < 0.0002);
    for m in MATERIALS {
        assert_eq!(lookup(m.key), Some(m));
        assert!(m.density_kg_m3.is_finite() && m.density_kg_m3 > 0.);
        assert!(m.static_friction >= m.dynamic_friction && m.dynamic_friction >= 0.);
        assert!((0.0..=1.0).contains(&m.restitution));
    }
}

#[test]
fn volume_mass_is_rotation_invariant_and_valid_phy_survives_bad_override() {
    let mut room = Scene::empty_level();
    let id = body(&mut room, Vec3::Z * 40., to_hammer(0.1_f32), "wood");
    room.entities[id].angles.y = 45.;
    let cfg = BodySettings::from_entity(&room, id).unwrap();
    assert_eq!(cfg.source, MassSource::Density);
    assert!((cfg.mass_kg - 0.6).abs() < 1e-5);
    let props = &mut room.entities[id].properties;
    props.retain(|(k, _)| k != "xsource_material");
    for (key, value) in [
        ("massoverride", "NaN"),
        ("xsource_phy_mass", "3"),
        ("massScale", "2"),
        ("xsource_surfaceprop", "MeTaL"),
    ] {
        props.push((key.into(), value.into()));
    }
    let cfg = BodySettings::from_entity(&room, id).unwrap();
    assert_eq!(cfg.source, MassSource::Phy);
    assert_eq!(cfg.mass_kg, 6.);
    assert_eq!(cfg.material.unwrap().key, "steel");
    room.entities[id].properties[1].1 = "2".into();
    let path = std::env::temp_dir().join(format!("xsource-physics-{}.xscene", std::process::id()));
    room.save(&path).unwrap();
    let loaded = Scene::load(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    let cfg = BodySettings::from_entity(&loaded, id).unwrap();
    assert_eq!(cfg.source, MassSource::Override);
    assert_eq!(cfg.mass_kg, 4.);
}
