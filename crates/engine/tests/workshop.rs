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

fn aim(sim: &Simulation, p: xsource::Vec3) -> PlayerInput {
    let mut cam = sim.camera(63.);
    cam.look_at(xsource::sim::units::to_hammer(p));
    PlayerInput {
        yaw: cam.yaw,
        pitch: cam.pitch,
        ..Default::default()
    }
}

fn at_tank(sim: &Simulation, id: usize) -> PlayerInput {
    let tank = &lab(sim).tanks[id];
    let point = (tank.bottom.truncate() + xsource::Vec2::new(0.135, 0.)).extend(tank.level());
    aim(sim, point)
}

#[test]
fn transfer_from_tank_to_tank_then_cloth_preserves_each_component() {
    let mut scene = camp();
    let mut sim = Simulation::start(&scene);
    let mut input = at_tank(&sim, 0);
    for _ in 0..28 {
        sim.step(&mut scene, input, FIXED_STEP);
    }
    let oil = lab(&sim).tanks[0].mass_kg();
    input.coast.sample = true;
    sim.step(&mut scene, input, FIXED_STEP);
    let a = lab(&sim);
    println!(
        "oil yaw={:.2} pitch={:.2} focus={:?} load={:?}",
        input.yaw, input.pitch, a.focus, a.flask
    );
    assert!((a.flask.oil_kg - 1.32).abs() < 0.0001);
    assert!((a.tanks[0].mass_kg() + f64::from(a.flask.oil_kg) - oil).abs() < 1e-6);
    let mut target = at_tank(&sim, 1);
    println!("water yaw={:.2} pitch={:.2}", target.yaw, target.pitch);
    for t in 0..225 {
        target.coast.hose = t < 176;
        sim.step(&mut scene, target, FIXED_STEP);
    }
    let a = lab(&sim);
    println!(
        "received={:?} remaining={:?}, runoff={:?} err={:?}",
        a.tanks[1].amounts,
        a.flask,
        a.budget.runoff_kg,
        a.liquid_error_kg()
    );
    assert!(a.tanks[1].amounts[0] > 0.0008);
    assert!(a.liquid_error_kg().abs().max_element() < 2e-5);
    let mut brine = at_tank(&sim, 2);
    brine.coast.sample = true;
    sim.step(&mut scene, brine, FIXED_STEP);
    println!(
        "brine yaw={:.2} pitch={:.2} load={:?}",
        brine.yaw,
        brine.pitch,
        lab(&sim).flask
    );
    assert!(lab(&sim).flask.salt_kg > 0.44);
    let mut shoot = Take::Fire.input(35);
    for t in 0..121 {
        shoot.coast.hose = t < 94;
        sim.step(&mut scene, shoot, FIXED_STEP);
    }
    let a = lab(&sim);
    let salt: f32 = a
        .panels
        .iter()
        .flat_map(|p| &p.cloth.nodes)
        .map(|p| p.patch.salt_kg)
        .sum();
    println!(
        "bound salt={salt} runoff={:?} err={:?}",
        a.budget.runoff_kg,
        a.liquid_error_kg()
    );
    assert!(salt > 0.02);
    assert!(a.liquid_error_kg().abs().max_element() < 2e-5);
    let tank = &a.tanks[2];
    let remaining = a.flask.salt_kg;
    assert!(tank.amounts[2] > 0.);
    shoot.coast.hose = false;
    shoot.coast.refill = true;
    sim.step(&mut scene, shoot, FIXED_STEP);
    assert!(!lab(&sim).use_flask && lab(&sim).flask.salt_kg == remaining);
}

#[test]
fn surge_extinguishes_timber_and_returns_displaced_liquid_to_the_shore() {
    let mut scene = camp();
    let mut sim = Simulation::start(&scene);
    run(&mut scene, &mut sim, Take::Quench, 245, FIXED_STEP);
    let wood = |s: &Simulation| {
        lab(s)
            .logs
            .iter()
            .flat_map(|l| &l.skin)
            .map(|p| p.output.flame_w)
            .sum::<f32>()
    };
    assert!(wood(&sim) > 2000.);
    let before = lab(&sim).tanks.iter().map(|t| t.mass_kg()).sum::<f64>();
    run(&mut scene, &mut sim, Take::Quench, 225, FIXED_STEP);
    let c = lab(&sim);
    let pending = c
        .tanks
        .iter()
        .map(|t| f64::from(xsource::lab::Mixture::from_volumes(t.spill).mass_kg()))
        .sum::<f64>();
    let held = c.tanks.iter().map(|t| t.mass_kg()).sum::<f64>();
    let error = before + c.flood_kg - held - c.overflow_kg - pending;
    let residue_err = sim
        .coast
        .as_ref()
        .unwrap()
        .water
        .residue_error_kg()
        .abs()
        .max_element();
    println!(
        "wood={}W, in={}kg out={}kg waiting={pending}kg vessel_error={error}kg residue_error={residue_err}kg",
        wood(&sim),
        c.flood_kg,
        c.overflow_kg
    );
    assert!(wood(&sim) < 1.);
    assert!(c.logs.iter().map(|l| l.water_kg()).sum::<f64>() > 0.15);
    assert!(c.flood_kg > 12. && c.overflow_kg > 0.01 && pending < 1.);
    assert!(residue_err < 0.00005 && c.liquid_error_kg().abs().max_element() < 2e-5);
    assert!(error.abs() < 0.001);
}
