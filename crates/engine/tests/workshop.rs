//! Exercise the real world, fixed clock and first-person controls together.
use xsource::{
    Scene,
    coast::{Take, camp},
    lab::Camp,
    sim::{FIXED_STEP, PlayerInput, Simulation},
};

fn lab(sim: &Simulation) -> &Camp {
    sim.coast.as_ref().unwrap().camp.as_ref().unwrap()
}

fn run(scene: &mut Scene, sim: &mut Simulation, take: Take, frames: usize, delta: f32) {
    sim.coast.as_mut().unwrap().take = Some(take);
    for _ in 0..frames {
        sim.step(scene, PlayerInput::default(), delta);
    }
}

fn cloth_watts(s: &Simulation) -> f32 {
    lab(s)
        .panels
        .iter()
        .flat_map(|p| &p.cloth.nodes)
        .map(|n| n.patch.output.flame_w)
        .sum()
}

fn triangles(s: &Simulation) -> usize {
    lab(s)
        .panels
        .iter()
        .map(|p| p.cloth.triangles().count())
        .sum()
}

#[test]
fn same_fire_can_spread_or_be_put_out_after_a_checkpoint() {
    let mut scene = camp();
    let mut sim = Simulation::start(&scene);
    let initial = triangles(&sim);
    assert!(initial > 1000 && lab(&sim).tanks.len() == 3);
    run(&mut scene, &mut sim, Take::Fire, 96, FIXED_STEP);
    assert!(cloth_watts(&sim) > 1000.);
    let (mut saved, mut wet) = (scene.clone(), sim.clone());
    run(&mut scene, &mut sim, Take::Fire, 116, FIXED_STEP);
    run(&mut saved, &mut wet, Take::Douse, 58, 2. * FIXED_STEP);
    assert_eq!(lab(&sim).tick, lab(&wet).tick);
    assert!(cloth_watts(&sim) > 1000. && cloth_watts(&wet) < 1.);
    assert!(triangles(&sim) < triangles(&wet));
    assert_eq!(triangles(&wet), initial);
    assert!(lab(&wet).panels.iter().any(|p| p.cloth.water_kg() > 0.045));
    assert!(lab(&wet).water_error_kg().abs() < 1e-5);
    assert_eq!(lab(&sim).stock_kg, 8.);
    assert!(lab(&wet).stock_kg < 7.5);
}

#[test]
fn controls_pick_the_sheet_release_a_pin_then_let_go() {
    let mut scene = camp();
    let mut sim = Simulation::start(&scene);
    let pin_count = |s: &Simulation| {
        lab(s)
            .panels
            .iter()
            .flat_map(|p| &p.cloth.nodes)
            .filter(|n| n.anchor.is_some())
            .count()
    };
    let before = pin_count(&sim);
    run(&mut scene, &mut sim, Take::Fire, 34, FIXED_STEP);
    sim.coast.as_mut().unwrap().take = None;
    let mut i = Take::Fire.input(34);
    i.interact = true;
    i.coast.unpin = true;
    sim.step(&mut scene, i, FIXED_STEP);
    assert_eq!(pin_count(&sim), before - 1);
    let (id, pick) = lab(&sim).pull.unwrap();
    let pos = |s: &Simulation| {
        lab(s)
            .panels
            .iter()
            .find(|p| p.entity == id)
            .unwrap()
            .cloth
            .nodes[pick.node]
            .pos
    };
    let start = pos(&sim);
    i.interact = false;
    i.coast.unpin = false;
    i.yaw += 3.;
    for _ in 0..12 {
        sim.step(&mut scene, i, FIXED_STEP);
    }
    assert!(pos(&sim).distance(start) > 0.02);
    i.interact = true;
    sim.step(&mut scene, i, FIXED_STEP);
    assert!(lab(&sim).pull.is_none());
}
