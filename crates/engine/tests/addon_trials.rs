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
