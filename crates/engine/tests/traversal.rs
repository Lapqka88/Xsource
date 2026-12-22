use std::sync::Arc;
use xsource::{
    Bounds, Entity, Hull, Kind, Scene, Vec3, Vec4, Volume,
    sim::{PlayerInput, Simulation},
};

fn hull(kind: Volume, min: [f32; 3], max: [f32; 3]) -> Hull {
    Hull {
        bounds: Bounds {
            min: min.into(),
            max: max.into(),
        },
        planes: vec![],
        kind,
    }
}
fn advance(scene: &mut Scene, sim: &mut Simulation, input: PlayerInput, n: usize) {
    for _ in 0..n {
        sim.step(scene, input, 1. / 60.);
    }
}

#[test]
fn interaction_rays_respect_convex_solids_but_not_invisible_player_clips() {
    for (kind, should_collect) in [
        (Volume::Solid, false),
        (Volume::PlayerClip, true),
        (Volume::Water, true),
    ] {
        let mut scene = Scene::empty_level();
        let mut wall = hull(kind, [-188., -5., 0.], [-187., 5., 80.]);
        wall.planes.push(Vec4::new(0., 0., 1., 66.));
        Arc::make_mut(&mut scene.space).hulls.push(wall);
        let mut item = Entity::new("pickup", Kind::Point, Vec3::new(-172., 0., 34.));
        item.properties = vec![("classname".into(), "weapon_sample".into())];
        scene.entities.push(item);
        let mut sim = Simulation::start(&scene);
        sim.step(&mut scene, PlayerInput::default(), 0.);
        assert_eq!(sim.inventory.active().is_some(), should_collect, "{kind:?}");
    }
}

#[test]
fn xsc4_convex_brush_and_clip_still_collide_after_reopening() {
    let mut s = Scene::empty_level();
    s.entities[0].solid = false;
    let space = Arc::make_mut(&mut s.space);
    space
        .hulls
        .push(hull(Volume::Solid, [-340., -90., -16.], [90., 90., 0.]));
    space.hulls.push(hull(
        Volume::PlayerClip,
        [-90., -90., 0.],
        [-88., 90., 120.],
    ));
    let path = std::env::temp_dir().join(format!("xsource-hull-{}.xscene", std::process::id()));
    s.save(&path).unwrap();
    assert_eq!(&std::fs::read(&path).unwrap()[..4], b"XSC4");
    let mut s = Scene::load(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    let mut sim = Simulation::start(&s);
    advance(
        &mut s,
        &mut sim,
        PlayerInput {
            forward: 1.,
            ..Default::default()
        },
        80,
    );
    assert!(sim.grounded);
    assert!(
        (-107. ..-105.9).contains(&sim.player_pos.x),
        "{:?}",
        sim.player_pos
    );
}

#[test]
fn bevel_clips_only_the_interior_side_of_a_convex_brush() {
    let mut h = hull(Volume::Solid, [0.; 3], [10.; 3]);
    h.planes.push(Vec4::new(
        std::f32::consts::FRAC_1_SQRT_2,
        std::f32::consts::FRAC_1_SQRT_2,
        0.,
        7.,
    ));
    assert!(h.overlaps(Bounds {
        min: Vec3::splat(1.),
        max: Vec3::splat(3.)
    }));
    assert!(!h.overlaps(Bounds {
        min: Vec3::splat(7.),
        max: Vec3::splat(9.)
    }));
}

#[test]
fn ladder_accepts_points_in_both_orders_and_jump_detaches() {
    let mut s = Scene::empty_level();
    let mut e = Entity::new("ladder", Kind::Point, Vec3::ZERO);
    e.properties = vec![
        ("classname".into(), "func_useableladder".into()),
        ("point0".into(), "-194 0 150".into()),
        ("point1".into(), "-194 0 0".into()),
    ];
    s.entities.push(e);
    let mut sim = Simulation::start(&s);
    advance(
        &mut s,
        &mut sim,
        PlayerInput {
            forward: 1.,
            ..Default::default()
        },
        35,
    );
    assert!(sim.on_ladder() && sim.player_pos.z > 70.);
    advance(
        &mut s,
        &mut sim,
        PlayerInput {
            jump: true,
            ..Default::default()
        },
        1,
    );
    assert!(!sim.on_ladder());
    assert!(sim.player_vel.z > 0.);
}

#[test]
fn swimming_uses_buoyancy_and_replenishes_air_at_surface() {
    let mut s = Scene::empty_level();
    Arc::make_mut(&mut s.space).hulls.push(hull(
        Volume::Water,
        [-512., -512., -5.],
        [512., 512., 128.],
    ));
    let mut sim = Simulation::start(&s);
    advance(&mut s, &mut sim, PlayerInput::default(), 100);
    assert!(sim.underwater() && sim.air_seconds() < 11.);
    advance(
        &mut s,
        &mut sim,
        PlayerInput {
            jump: true,
            ..Default::default()
        },
        56,
    );
    assert!(!sim.underwater());
    assert!(sim.player_pos.z > 65.);
    assert_eq!(sim.air_seconds(), 12.);
}

#[test]
fn use_selects_only_reachable_objects_in_front() {
    let mut s = Scene::empty_level();
    let mut e = Entity::block(
        "handle",
        Vec3::new(-250., 0., 55.),
        Vec3::new(16., 40., 74.),
        0,
    );
    e.kind = Kind::Door;
    s.entities.push(e);
    let mut sim = Simulation::start(&s);
    assert!(sim.prompt.is_none());
    advance(
        &mut s,
        &mut sim,
        PlayerInput {
            yaw: 180.,
            ..Default::default()
        },
        1,
    );
    assert!(sim.prompt.is_some());
    s.entities.push(Entity::block(
        "wall",
        Vec3::new(-225., 0., 45.),
        Vec3::new(5., 80., 90.),
        0,
    ));
    advance(
        &mut s,
        &mut sim,
        PlayerInput {
            interact: true,
            yaw: 180.,
            ..Default::default()
        },
        2,
    );
    assert!(sim.prompt.is_none());
    assert_eq!(sim.doors[0].target, 0.);
}
