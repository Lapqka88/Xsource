use xsource::{
    Entity, Kind, Scene, Vec3,
    io::PendingEvent,
    sim::{PlayerInput, Simulation},
};
const FRAME: f32 = 1. / 60.;

fn entity(name: &str, class: &str) -> Entity {
    let mut e = Entity::new(name, Kind::Point, Vec3::new(-200., 0., 10.));
    e.properties = vec![
        ("classname".into(), class.into()),
        ("targetname".into(), name.into()),
    ];
    e
}

fn event(target: &str, command: &str) -> PendingEvent {
    PendingEvent {
        target: target.into(),
        input: command.into(),
        param: String::new(),
        activator: None,
        caller: None,
        seq: 0,
        fire_at: 0.,
    }
}
#[test]
fn equipment_and_unspent_ammunition_travel_between_levels() {
    let mut map = Scene::empty_level();
    for name in [
        "item_suit",
        "item_battery",
        "item_healthkit",
        "weapon_practice",
    ] {
        map.entities.push(entity(name, name));
    }
    let mut sim = Simulation::start(&map);
    sim.health = 40.;
    sim.step(&mut map, PlayerInput::default(), FRAME);
    assert!(sim.inventory.suit);
    assert_eq!(sim.health, 65.);
    assert_eq!(sim.inventory.armor, 15.);
    assert!(map.entities[2..].iter().all(|e| e.hidden && !e.solid));
    sim.step(
        &mut map,
        PlayerInput {
            primary_action: true,
            ..Default::default()
        },
        FRAME,
    );
    assert_eq!(sim.inventory.active().unwrap().clip, 11);
    sim.next_level = Some("second".into());
    let state = sim.take_transition(&map).unwrap();
    let mut second = Scene::empty_level();
    let mut next = Simulation::start(&second);
    next.arrive(&second, &state);
    assert_eq!(next.inventory.active().unwrap().clip, 11);
    assert_eq!(next.inventory.reserve(), 12);
    assert_eq!(next.inventory.armor, 15.);
    next.step(
        &mut second,
        PlayerInput {
            reload: true,
            ..Default::default()
        },
        FRAME,
    );
    assert!(next.inventory.reloading());
    for _ in 0..75 {
        next.step(&mut second, PlayerInput::default(), FRAME);
    }
    assert_eq!(next.inventory.active().unwrap().clip, 12);
    assert_eq!(next.inventory.reserve(), 11);
}

#[test]
fn template_spawns_only_when_requested_and_preserves_pickup_io() {
    let mut map = Scene::empty_level();
    let mut temp = entity("factory", "point_template");
    temp.properties.push(("Template01".into(), "tool".into()));
    map.entities.push(temp);
    let mut tool = entity("tool", "weapon_practice");
    tool.properties.extend([
        ("OnPlayerPickup".into(), "!player,SetHealth,80,0,1".into()),
        ("xsource_clip_size".into(), "7".into()),
    ]);
    map.entities.push(tool);
    let mut sim = Simulation::start(&map);
    sim.step(&mut map, PlayerInput::default(), FRAME);
    assert!(sim.inventory.weapons.is_empty());
    sim.io.schedule(event("factory", "ForceSpawn"));
    sim.step(&mut map, PlayerInput::default(), FRAME);
    assert_eq!(sim.inventory.active().unwrap().capacity, 7);
    assert_eq!(sim.health, 80.);
    sim.io.schedule(event("factory", "ForceSpawn"));
    sim.step(&mut map, PlayerInput::default(), FRAME);
    assert_eq!(sim.inventory.reserve(), 14);
    assert_eq!(sim.io.outputs.len(), map.entities.len());
}

#[test]
fn walls_block_pickups_and_rays_until_broken() {
    let mut map = Scene::empty_level();
    map.entities.push(entity("test", "weapon_practice"));
    let mut glass = Entity::block(
        "glass",
        Vec3::new(-182., 0., 36.),
        Vec3::new(2., 80., 72.),
        0,
    );
    glass.properties = vec![
        ("classname".into(), "func_breakable".into()),
        ("health".into(), "10".into()),
    ];
    map.entities.push(glass);
    let mut other = entity("other", "weapon_spare");
    other.pos.x += 29.;
    map.entities.push(other);
    let mut sim = Simulation::start(&map);
    sim.step(&mut map, PlayerInput::default(), FRAME);
    assert_eq!(sim.inventory.weapons.len(), 1);
    let hit = map
        .trace(Vec3::new(-200., 0., 50.), Vec3::X, 60., |_, e| e.solid)
        .unwrap();
    assert_eq!(hit.entity, 3);
    assert!(hit.normal.dot(Vec3::X) < -0.99);
    sim.step(
        &mut map,
        PlayerInput {
            primary_action: true,
            ..Default::default()
        },
        FRAME,
    );
    assert!(map.entities[3].hidden);
    assert_eq!(sim.inventory.weapons.len(), 2);
}

#[test]
fn damage_consumes_armor_before_death_and_dead_players_cannot_move() {
    let mut map = Scene::empty_level();
    map.entities.push(entity("armor", "item_battery"));
    let mut hazard = Entity::block("pit", Vec3::new(-200., 0., 40.), Vec3::splat(100.), 0);
    hazard.kind = Kind::Trigger;
    hazard.solid = false;
    hazard.hidden = true;
    hazard.properties = vec![
        ("classname".into(), "trigger_hurt".into()),
        ("damage".into(), "40".into()),
    ];
    map.entities.push(hazard);
    let mut sim = Simulation::start(&map);
    sim.step(&mut map, PlayerInput::default(), FRAME);
    assert_eq!(sim.inventory.armor, 2.);
    assert_eq!(sim.health, 93.);
    for _ in 0..240 {
        sim.step(&mut map, PlayerInput::default(), FRAME);
    }
    assert_eq!(sim.health, 0.);
    let p = sim.player_pos;
    sim.step(
        &mut map,
        PlayerInput {
            forward: 1.,
            ..Default::default()
        },
        FRAME,
    );
    assert_eq!(p, sim.player_pos);
}
