use xsource::{
    Entity, Scene, Vec2, Vec3,
    sim::{
        FIXED_STEP, PlayerInput, Simulation,
        ballistics::{Effect, Payload},
        units::to_meters,
    },
    wild::{Config, Landmark},
};

#[test]
fn cover_reduces_the_impulse_and_an_off_center_hit_rotates_a_prop() {
    fn trial(wall: bool) -> (f32, f32) {
        let mut scene = Scene::empty_level();
        let id = scene.entities.len();
        let mut e = Entity::block("Ящик", Vec3::new(0., 0., 32.), Vec3::splat(18.), 0);
        e.properties = vec![
            ("classname".into(), "prop_physics".into()),
            ("xsource_material".into(), "wood".into()),
        ];
        scene.entities.push(e);
        if wall {
            scene.entities.push(Entity::block(
                "Экран",
                Vec3::new(-48., 0., 48.),
                Vec3::new(6., 120., 96.),
                0,
            ));
        }
        let mut m = Simulation::start(&scene);
        m.detonate(&mut scene, to_meters(Vec3::new(-96., 0., 32.)), 110.);
        tick(&mut scene, &mut m, 1);
        assert!(m.body_state(id).unwrap().velocity_mps.x.abs() < 0.01);
        tick(&mut scene, &mut m, 2);
        let b = m.body_state(id).unwrap();
        (b.velocity_mps.x, b.angular_velocity_rad_s.length())
    }
    let open = trial(false);
    let covered = trial(true);
    eprintln!("open vs wall (m/s, rad/s): {open:?} {covered:?}");
    assert!(open.0 > 0.1 && open.1 > 0.1 && covered.0 < open.0 * 0.25 && covered.0 > 0.);
}

#[test]
fn wet_vegetation_resists_ignition_and_storm_puts_out_a_live_fire() {
    use xsource::sim::{Atmosphere, Weather};
    let (mut scene, mut sim) = start(Landmark::Meadow);
    sim.pitch = 20.;
    sim.launch(&mut scene, Payload::Flare);
    tick(&mut scene, &mut sim, 40);
    assert_eq!(sim.ordnance.fires.len(), 1);
    let w = sim.wilderness.as_mut().unwrap();
    w.weather = Weather::Thunder;
    w.air = Atmosphere::new(Weather::Thunder, 731);
    tick(&mut scene, &mut sim, 110);
    assert!(sim.ordnance.fires.is_empty());
    assert!(!sim.wilderness.as_ref().unwrap().burns.is_empty());
    sim.yaw += 45.;
    sim.launch(&mut scene, Payload::Flare);
    tick(&mut scene, &mut sim, 52);
    assert_eq!(sim.ordnance.impacts, 2);
    assert!(sim.ordnance.fires.is_empty());
}

fn start(mark: Landmark) -> (Scene, Simulation) {
    let scene = Config {
        span: 1024,
        ..Default::default()
    }
    .scene(mark)
    .unwrap();
    let sim = Simulation::start(&scene);
    (scene, sim)
}
fn tick(s: &mut Scene, m: &mut Simulation, n: usize) {
    for _ in 0..n {
        m.step(
            s,
            PlayerInput {
                yaw: m.yaw,
                pitch: m.pitch,
                ..Default::default()
            },
            FIXED_STEP,
        );
    }
}
#[test]
fn flight_has_time_of_travel_and_detonates_once() {
    let (mut scene, mut m) = start(Landmark::Meadow);
    m.pitch = 12.;
    assert!(m.launch(&mut scene, Payload::Shell));
    assert!(!m.launch(&mut scene, Payload::Shell));
    let before = m.ordnance.rounds[0].velocity;
    tick(&mut scene, &mut m, 3);
    assert_eq!(m.ordnance.detonations, 0);
    let r = &m.ordnance.rounds[0];
    assert!(r.velocity.z < before.z && r.travel > 1.);
    tick(&mut scene, &mut m, 80);
    eprintln!(
        "flight {:.2}m excavated {:.5}m3 residue {:.9}m3 fires {}",
        m.ordnance.last_distance,
        m.ordnance.excavated_m3,
        m.ordnance.escaped_m3,
        m.ordnance.fires.len()
    );
    assert_eq!(m.ordnance.detonations, 1);
    assert!(m.ordnance.rounds.is_empty());
    assert!(m.ordnance.particles.iter().any(|m| m.kind == Effect::Smoke));
    assert!(m.ordnance.excavated_m3 > 0.02);
    assert!(m.ordnance.escaped_m3 < 1e-5);
}

#[test]
fn local_crater_moves_soil_and_survives_reload_pressure_arrives_later() {
    let (mut scene, mut m) = start(Landmark::Meadow);
    let p = to_meters(m.player_pos).truncate() + Vec2::X * 4.;
    let surface = |m: &Simulation| m.wilderness.as_ref().unwrap().surface(p).h;
    let z = surface(&m);
    let hp = m.health;
    m.detonate(&mut scene, p.extend(z + 0.02), 135.);
    let height = surface(&m);
    let s = m.wilderness.as_ref().unwrap().shore.as_ref().unwrap();
    eprintln!(
        "depth {:.4}m excavated {:.6}m3 error {:.9}m3",
        z - height,
        m.ordnance.excavated_m3,
        s.ground.volume_error()
    );
    assert!(z - height > 0.16 && s.ground.volume_error().abs() < 1e-4);
    assert!(m.ordnance.escaped_m3 < 1e-5);
    let data = m.save_soil().unwrap();
    m.load_soil(&data).unwrap();
    assert!((height - surface(&m)).abs() < 0.0001);
    tick(&mut scene, &mut m, 2);
    assert_eq!(m.health, hp);
    tick(&mut scene, &mut m, 2);
    let after = m.health;
    assert!(after < hp);
    tick(&mut scene, &mut m, 5);
    assert_eq!(after, m.health);
    assert_eq!(m.ordnance.active_fronts(), 0);
}

#[test]
fn submerged_detonation_energizes_real_water_without_igniting_it() {
    let (mut scene, mut sim) = start(Landmark::Surf);
    let q = to_meters(sim.player_pos).truncate() - Vec2::X * 48.;
    let sea = sim.wilderness.as_ref().unwrap().surface(q);
    assert!(sea.depth() > 0.45);
    sim.detonate(&mut scene, q.extend(sea.water - 0.18), 130.);
    assert!(sim.ordnance.fires.is_empty());
    assert!(
        sim.ordnance
            .particles
            .iter()
            .all(|p| matches!(p.kind, Effect::Drop | Effect::Steam))
    );
    tick(&mut scene, &mut sim, 18);
    let w = &sim.wilderness.as_ref().unwrap().waves;
    eprintln!(
        "water change {:?} net {}",
        w.sample(q + Vec2::X * 2.),
        w.balance_m3()
    );
    assert!(w.sample(q + Vec2::X * 2.)[0].abs() > 1e-4);
    assert!(w.balance_m3().abs() < 0.001);
    assert_eq!(w.sample(q + Vec2::X * 25.), [0.; 4]);
}

#[test]
fn tracer_does_not_explode_and_flare_ignites_dry_vegetation() {
    let (mut scene, mut sim) = start(Landmark::Meadow);
    sim.pitch = 20.;
    assert!(sim.launch(&mut scene, Payload::Tracer));
    tick(&mut scene, &mut sim, 20);
    assert_eq!(sim.ordnance.impacts, 1);
    assert_eq!(sim.ordnance.detonations, 0);
    assert!(sim.ordnance.fires.is_empty());
    assert!(sim.launch(&mut scene, Payload::Flare));
    tick(&mut scene, &mut sim, 34);
    assert_eq!(sim.ordnance.impacts, 2);
    assert_eq!(sim.ordnance.detonations, 0);
    assert!(!sim.ordnance.fires.is_empty());
    let f = &sim.ordnance.fires[0];
    let load = f.fuel;
    let p = f.pos;
    tick(&mut scene, &mut sim, 120);
    assert!(sim.ordnance.fires[0].fuel < load);
    assert!(sim.ordnance.fires.len() >= 2);
    assert!(
        sim.ordnance
            .particles
            .iter()
            .any(|m| m.kind == Effect::Flame && m.pos.distance(p) < 3.)
    );
    assert!(
        sim.ordnance
            .particles
            .iter()
            .all(|m| m.pos.is_finite() && m.velocity.is_finite())
    );
}
