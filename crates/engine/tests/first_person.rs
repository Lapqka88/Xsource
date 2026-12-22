use xsource::{
    Entity, Kind, Scene, Vec3,
    sim::{PlayerInput, Simulation},
};
#[test]
fn equipment_is_not_a_world_prop_and_is_hidden_in_free_flight() {
    let mut scene = Scene::empty_level();
    scene.meshes.push(scene.meshes[0].clone());
    let mut view = Entity::new("local rig", Kind::Point, Vec3::ZERO);
    view.hidden = true;
    view.mesh = Some(2);
    view.properties = vec![("xsource_first_person".into(), "weapon_test".into())];
    let id = scene.entities.len();
    scene.entities.push(view);
    let mut pickup = Entity::new("pickup", Kind::Point, scene.spawn().unwrap().pos);
    pickup.properties = vec![("classname".into(), "weapon_test".into())];
    scene.entities.push(pickup);
    let mut sim = Simulation::start(&scene);
    sim.step(&mut scene, PlayerInput::default(), 0.);
    let camera = sim.camera(65.);
    let held = sim.held_view(&camera).unwrap();
    assert_eq!(held.entity, id);
    assert!(scene.entities[id].hidden && !scene.entities[id].solid);
    assert_eq!(held.transform.transform_point3(Vec3::ZERO), camera.pos);
    sim.step(
        &mut scene,
        PlayerInput {
            primary_action: true,
            ..Default::default()
        },
        1. / 60.,
    );
    assert_ne!(sim.held_view(&camera).unwrap().transform, held.transform);
    sim.noclip = true;
    assert!(sim.held_view(&camera).is_none());
    sim.noclip = false;
    sim.health = 0.;
    assert!(sim.held_view(&camera).is_none());
}
