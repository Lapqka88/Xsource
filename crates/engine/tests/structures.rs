use xsource::{
    Entity, Kind, Scene, Vec3,
    sim::{
        FIXED_STEP, PlayerInput, Simulation,
        ballistics::Payload,
        structures::place_barricade,
        units::{to_hammer, to_meters},
    },
    wild::{Config, Landmark},
};

fn step(sim: &mut Simulation, s: &mut Scene, n: usize) {
    for _ in 0..n {
        sim.step(
            s,
            PlayerInput {
                pitch: sim.pitch,
                yaw: sim.yaw,
                ..Default::default()
            },
            FIXED_STEP,
        );
    }
}

fn range(mark: Landmark, kind: Payload) -> (Scene, Simulation) {
    let mut scene = Config {
        span: 1024,
        ..Default::default()
    }
    .scene(mark)
    .unwrap();
    let aim = place_barricade(&mut scene).unwrap();
    let mut sim = Simulation::start(&scene);
    let mut cam = sim.camera(53.);
    let lift = match kind {
        Payload::Shell => 0.21,
        Payload::Flare => 0.47,
        Payload::Tracer => 0.,
    };
    cam.look_at(aim + Vec3::Z * to_hammer(lift));
    sim.pitch = cam.pitch;
    sim.yaw = cam.yaw;
    assert_eq!(sim.structures.total(), 58);
    assert!(
        sim.body_states()
            .filter(|b| sim.structures.is_member(b.entity))
            .all(|b| b.motion_disabled)
    );
    assert!(sim.launch(&mut scene, kind));
    (scene, sim)
}

#[test]
fn workshop_rebuild_preserves_motion_heat_and_attached_scorch() {
    let (mut s, mut old) = range(Landmark::Meadow, Payload::Shell);
    let mut base = s.clone();
    step(&mut old, &mut s, 20);
    let decal = old.ordnance.decals.first().unwrap();
    let part = decal.entity.unwrap();
    let at = decal.pose(&s, &old).unwrap().0;
    let body = old.body_state(part).unwrap();
    assert!(!body.motion_disabled);
    assert!((at - body.center_m).length() < 0.4);
    let count = old.structures.released;
    let hot = old.structures.burning().count();
    let mut next = Simulation::start(&base);
    next.inherit_bed(&mut old);
    assert_eq!(next.structures.released, count);
    assert_eq!(next.structures.burning().count(), hot);
    let restored = next.body_state(part).unwrap();
    assert!(restored.center_m.distance(body.center_m) < 0.001);
    assert_eq!(restored.velocity_mps, body.velocity_mps);
    assert_eq!(restored.angular_velocity_rad_s, body.angular_velocity_rad_s);
    step(&mut next, &mut base, 8);
    let new_mark = next
        .ordnance
        .decals
        .first()
        .unwrap()
        .pose(&base, &next)
        .unwrap()
        .0;
    assert!(new_mark.distance(at) > 0.12);
    assert!(new_mark.distance(next.body_state(part).unwrap().center_m) < 0.4);
}

#[test]
fn tracer_splinters_follow_the_surface_and_expire() {
    let (mut s, mut sim) = range(Landmark::Meadow, Payload::Tracer);
    step(&mut sim, &mut s, 10);
    assert_eq!(sim.ordnance.decals.len(), 1);
    let m = &sim.ordnance.decals[0];
    assert_eq!(m.kind, xsource::sim::ballistics::DecalKind::Splinter);
    let (p, n, t) = m.pose(&s, &sim).unwrap();
    assert!(n.dot(t).abs() < 0.0001);
    let e = &mut s.entities[m.entity.unwrap()];
    e.pos += to_hammer(Vec3::Y);
    assert!(
        sim.ordnance.decals[0]
            .pose(&s, &sim)
            .unwrap()
            .0
            .distance(p + Vec3::Y)
            < 0.001
    );
    sim.ordnance.decals[0].age = 89.995;
    step(&mut sim, &mut s, 2);
    assert!(sim.ordnance.decals.is_empty());
}

#[test]
fn pulse_detaches_existing_prisms_without_cloning_mass() {
    let (mut s, mut sim) = range(Landmark::Meadow, Payload::Shell);
    let mass = |sim: &Simulation| {
        sim.body_states()
            .filter(|b| sim.structures.is_member(b.entity))
            .map(|b| b.mass_kg)
            .sum::<f32>()
    };
    let original = mass(&sim);
    step(&mut sim, &mut s, 6);
    assert_eq!(sim.structures.released, 0);
    step(&mut sim, &mut s, 32);
    let dynamic = sim
        .body_states()
        .filter(|b| sim.structures.is_member(b.entity) && !b.motion_disabled)
        .collect::<Vec<_>>();
    eprintln!(
        "released={} distance={} mass={original}",
        dynamic.len(),
        sim.ordnance.last_distance
    );
    assert_eq!(sim.ordnance.detonations, 1);
    assert_eq!(dynamic.len(), sim.structures.released);
    assert!((2..57).contains(&dynamic.len()));
    assert!(
        dynamic
            .iter()
            .any(|b| b.angular_velocity_rad_s.length() > 0.5)
    );
    assert_eq!(mass(&sim), original);
    step(&mut sim, &mut s, 125);
    assert!(
        sim.body_states()
            .all(|b| b.center_m.is_finite() && b.velocity_mps.is_finite())
    );
}

#[test]
fn flare_ignites_wood_before_support_fails() {
    let (mut s, mut sim) = range(Landmark::Meadow, Payload::Flare);
    step(&mut sim, &mut s, 55);
    eprintln!(
        "ignited={} distance={}",
        sim.structures.burning().count(),
        sim.ordnance.last_distance
    );
    assert_eq!(sim.structures.burning().count(), 1);
    assert_eq!(sim.structures.released, 0);
    let at = sim.structures.burning().next().unwrap().0;
    let (flow, heat) = sim.ordnance.air_at(at + Vec3::Z * 0.25);
    assert!(heat > 0. && flow.z > 0.);
    let radius = sim.ordnance.decals[0].radius;
    step(&mut sim, &mut s, 160);
    assert!(sim.ordnance.decals[0].radius > radius);
    assert!(sim.structures.burning().count() > 1);
    step(&mut sim, &mut s, 350);
    eprintln!(
        "burning={} failed={}",
        sim.structures.burning().count(),
        sim.structures.released
    );
    assert!(sim.structures.released > 0);
}

#[test]
fn surf_records_actual_entries_not_every_immersed_tick() {
    let (mut s, mut sim) = range(Landmark::Surf, Payload::Shell);
    step(&mut sim, &mut s, 123);
    for b in sim
        .body_states()
        .filter(|b| sim.structures.is_member(b.entity) && !b.motion_disabled)
    {
        let a = sim
            .wilderness
            .as_ref()
            .unwrap()
            .surface(b.center_m.truncate());
        assert!((a.water - b.center_m.z).abs() < 0.38);
        assert!(b.center_m.z > a.h);
    }
    assert_eq!(sim.structures.burning().count(), 0);
    eprintln!(
        "surf: released={} entries={}",
        sim.structures.released, sim.structures.water_entries
    );
    assert!(sim.structures.water_entries > 0);
    assert!(sim.structures.water_entries < 3 * sim.structures.released);
}

fn member(s: &mut Scene, group: &str, name: &str, links: &str, x: f32, anchor: bool) -> usize {
    let id = s.entities.len();
    let mut e = Entity::block(name, to_hammer(Vec3::new(x, 0., 1.)), Vec3::splat(7.), 0);
    e.kind = Kind::Prop;
    e.properties = vec![
        ("classname".into(), "prop_physics".into()),
        ("spawnflags".into(), "8".into()),
        ("xsource_structure".into(), group.into()),
        ("xsource_member".into(), name.into()),
        ("xsource_links".into(), links.into()),
        ("xsource_anchor".into(), u8::from(anchor).to_string()),
        ("xsource_strength".into(), "35".into()),
    ];
    s.entities.push(e);
    id
}

#[test]
fn loss_of_last_support_releases_remote_member_but_not_neighbouring_group() {
    let mut s = Scene::empty_level();
    let a = member(&mut s, "one", "a", "b", 0., true);
    let b = member(&mut s, "one", "b", "c", 8., false);
    let c = member(&mut s, "one", "c", "", 16., true);
    let d = member(&mut s, "two", "a", "b", 20., true);
    let e = member(&mut s, "two", "b", "", 24., false);
    let f = member(&mut s, "invalid", "a", "unknown", 25., false);
    let mut sim = Simulation::start(&s);
    assert_eq!(sim.structures.total(), 5);
    for id in [a, c] {
        let at = to_meters(s.entities[id].pos);
        sim.detonate(&mut s, at, 100.);
        step(&mut sim, &mut s, 7);
        assert!(!sim.body_state(id).unwrap().motion_disabled);
        assert_eq!(sim.body_state(b).unwrap().motion_disabled, id == a);
    }
    for id in [d, e, f] {
        assert!(sim.body_state(id).unwrap().motion_disabled);
    }
    assert_eq!(sim.structures.released, 3);
}
