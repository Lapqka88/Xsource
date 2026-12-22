use std::path::Path;
use xsource::{Kind, Scene, Vec3, import};
fn chamber() -> Scene {
    import::load(
        Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../examples/test_chamber.vmf"
        )),
        &[],
    )
    .unwrap()
}
#[test]
fn vmf_brushes_and_entities() {
    let s = chamber();
    assert_eq!(s.triangles(), 240);
    assert_eq!(s.entities.len(), 23);
    assert_eq!(s.camera.pos, Vec3::new(-368., 0., 65.));
    assert_eq!(
        s.entities.iter().filter(|e| e.kind == Kind::Prop).count(),
        1
    );
    let e = s.entities.iter().find(|e| e.kind == Kind::Door).unwrap();
    assert_eq!(e.pos, Vec3::new(96., 0., 72.));
    assert!((e.travel.z - 142.).abs() < 0.01);
    assert!(
        s.entities
            .iter()
            .filter(|e| e.mesh.is_some())
            .all(|e| s.bounds(e).size().min_element() > 1.)
    );
}
#[test]
fn native_roundtrip() {
    let scene = chamber();
    let path = std::env::temp_dir().join(format!("xsource-test-{}.xscene", std::process::id()));
    scene.save(&path).unwrap();
    let loaded = Scene::load(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(scene.triangles(), loaded.triangles());
    assert_eq!(scene.camera.pos, loaded.camera.pos);
    assert_eq!(scene.entities.len(), loaded.entities.len());
}
#[test]
fn invalid_geometry_fails_validation() {
    let mut s = Scene::empty_level();
    s.entities[0].mesh = Some(999);
    assert!(s.validate().is_err());
    s.entities[0].mesh = Some(0);
    s.entities[0].scale.z = 0.;
    assert!(s.validate().is_err());
}
#[test]
fn picking_uses_triangles() {
    let s = chamber();
    let (id, t) = s.pick(s.camera.pos, s.camera.forward()).unwrap();
    assert_eq!(s.entities[id].kind, Kind::Door);
    assert!((t - 456.).abs() < 0.1);
}
#[test]
fn simulation_lands_and_blocks_on_wall() {
    let mut s = chamber();
    let mut sim = xsource::sim::Simulation::start(&s);
    let mut input = xsource::sim::PlayerInput {
        yaw: sim.yaw,
        pitch: sim.pitch,
        ..Default::default()
    };
    for _ in 0..60 {
        sim.step(&mut s, input, 1.0 / 60.0);
    }
    assert!(sim.grounded);
    assert!(
        sim.player_pos.z.abs() < 0.25,
        "unexpected z: {}",
        sim.player_pos.z
    );
    input.forward = 1.0;
    input.sprint = true;
    for _ in 0..180 {
        sim.step(&mut s, input, 1.0 / 60.0);
    }
    assert!(
        sim.player_pos.x < 88.0,
        "player passed through closed door: {}",
        sim.player_pos.x
    );
    assert!(
        sim.player_pos.x > 65.0,
        "player stopped too far from door: {}",
        sim.player_pos.x
    );
}
#[test]
fn simulation_opens_door_and_passes_through() {
    for mut s in [chamber(), xsource::demo()] {
        let door_idx = s
            .entities
            .iter()
            .position(|e| e.kind == Kind::Door)
            .unwrap();
        let door_x = s.entities[door_idx].pos.x;
        let mut sim = xsource::sim::Simulation::start(&s);
        let mut input = xsource::sim::PlayerInput {
            yaw: 0.0,
            pitch: 0.0,
            ..Default::default()
        };
        sim.player_pos = Vec3::new(door_x - 100.0, 0.0, 0.1);
        input.interact = true;
        sim.step(&mut s, input, 1.0 / 60.0);
        input.interact = false;
        for _ in 0..90 {
            sim.step(&mut s, input, 1.0 / 60.0);
        }
        assert!(
            sim.doors[0].progress > 0.9,
            "door did not open in {}: {}",
            s.name,
            sim.doors[0].progress
        );
        input.forward = 1.0;
        for _ in 0..90 {
            sim.step(&mut s, input, 1.0 / 60.0);
        }
        assert!(
            sim.player_pos.x > door_x + 20.0,
            "player could not pass through open door in {}: {} <= {}",
            s.name,
            sim.player_pos.x,
            door_x + 20.0
        );
    }
}
#[test]
fn simulation_climbs_stairs_in_demo() {
    let mut s = xsource::demo();
    s.validate().unwrap();
    let mut sim = xsource::sim::Simulation::start(&s);
    let input = xsource::sim::PlayerInput {
        yaw: sim.yaw,
        pitch: sim.pitch,
        ..Default::default()
    };
    for _ in 0..60 {
        sim.step(&mut s, input, 1.0 / 60.0);
    }
    assert!(sim.grounded);
    assert!(
        sim.player_pos.z.abs() < 0.25,
        "unexpected ground z: {}",
        sim.player_pos.z
    );
    // Climb demo stairs along +X at y=320 (clear of railing at y=270 and pipe at y=354).
    sim.player_pos = Vec3::new(-340.0, 320.0, 0.0);
    sim.player_vel = Vec3::ZERO;
    sim.grounded = true;
    let climb = xsource::sim::PlayerInput {
        forward: 1.0,
        yaw: 0.0,
        pitch: 0.0,
        ..Default::default()
    };
    for _ in 0..120 {
        sim.step(&mut s, climb, 1.0 / 60.0);
    }
    assert!(
        sim.player_pos.z > 80.0,
        "player did not climb stairs: {:?}",
        sim.player_pos
    );
}
