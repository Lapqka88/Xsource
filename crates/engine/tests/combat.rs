use xsource::{
    Entity, Kind, Scene, Vec3,
    npc::Disposition,
    sim::{PlayerInput, Simulation},
};

fn room() -> Scene {
    let mut s = Scene::empty_level();
    let mut actor = Entity::block("guard", Vec3::new(40., 0., 1.), Vec3::new(22., 22., 65.), 0);
    actor.kind = Kind::Prop;
    actor.solid = false;
    actor.angles.y = 180.;
    actor.properties = vec![
        ("classname".into(), "generic_actor".into()),
        ("xsource_disposition".into(), "D_HT".into()),
        ("xsource_attack_range".into(), "500".into()),
        ("xsource_attack_damage".into(), "11".into()),
        ("OnFoundEnemy".into(), "!player,SetHealth,90,0,1".into()),
    ];
    s.entities.push(actor);
    s
}

fn advance(sim: &mut Simulation, scene: &mut Scene, frames: usize) {
    for _ in 0..frames {
        sim.step(scene, PlayerInput::default(), 1. / 60.);
    }
}
#[test]
fn visible_threat_signals_then_damages_with_cooldown() {
    let mut s = room();
    let mut sim = Simulation::start(&s);
    advance(&mut sim, &mut s, 14);
    assert_eq!(sim.health, 90.);
    advance(&mut sim, &mut s, 50);
    assert_eq!(sim.health, 79.);
    assert!(sim.inventory.attacker.is_some());
    sim.npcs.agents[0].player_disposition = Disposition::Like;
    advance(&mut sim, &mut s, 120);
    assert_eq!(sim.health, 79.);
}

#[test]
fn moving_cover_blocks_sight_during_aim_and_after_acquisition() {
    let mut s = room();
    let door = s.entities.len();
    s.entities.push(Entity::block(
        "shield",
        Vec3::new(-100., 0., 48.),
        Vec3::new(6., 360., 96.),
        0,
    ));
    let mut sim = Simulation::start(&s);
    advance(&mut sim, &mut s, 105);
    assert_eq!(sim.health, 100.);
    s.entities[door].pos.y = 500.;
    advance(&mut sim, &mut s, 21);
    assert_eq!(sim.health, 90.);
    s.entities[door].pos.y = 0.;
    advance(&mut sim, &mut s, 140);
    assert_eq!(sim.health, 90.);
    s.entities[door].pos.y = 500.;
    advance(&mut sim, &mut s, 64);
    assert_eq!(sim.health, 79.);
}

#[test]
fn hidden_missing_or_scripted_actors_cannot_attack() {
    for case in 0..3 {
        let mut s = room();
        let id = s.entities.len() - 1;
        let mut sim = Simulation::start(&s);
        sim.step(&mut s, PlayerInput::default(), 0.);
        match case {
            0 => s.entities[id].hidden = true,
            1 => s.entities[id].mesh = None,
            _ => sim.npcs.set_scripted(id, true),
        }
        advance(&mut sim, &mut s, 95);
        assert_eq!(sim.health, 100., "case {case}");
    }
}
