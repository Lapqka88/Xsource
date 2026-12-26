use xsource::{
    Entity, Scene, Vec3,
    sim::{
        materials::{BodySettings, MATERIALS, MassSource, lookup},
        units::{to_hammer, to_meters},
    },
};

fn body(scene: &mut Scene, pos: Vec3, edge: f32, material: &str) -> usize {
    let id = scene.entities.len();
    let mut e = Entity::block("Test", pos, Vec3::splat(edge), 0);
    e.properties
        .push(("classname".into(), "prop_physics".into()));
    e.properties
        .push(("xsource_material".into(), material.into()));
    scene.entities.push(e);
    id
}

#[test]
fn material_library_and_hammer_conversion() {
    assert!((to_meters(100.0_f32) - 2.54).abs() < 1e-6);
    let point = Vec3::new(12., -1024., 5.);
    assert!(point.distance(to_hammer(to_meters(point))) < 0.0002);
    for m in MATERIALS {
        assert_eq!(lookup(m.key), Some(m));
        assert!(m.density_kg_m3.is_finite() && m.density_kg_m3 > 0.);
        assert!(m.static_friction >= m.dynamic_friction && m.dynamic_friction >= 0.);
        assert!((0.0..=1.0).contains(&m.restitution));
    }
}

#[test]
fn volume_mass_is_rotation_invariant_and_valid_phy_survives_bad_override() {
    let mut room = Scene::empty_level();
    let id = body(&mut room, Vec3::Z * 40., to_hammer(0.1_f32), "wood");
    room.entities[id].angles.y = 45.;
    let cfg = BodySettings::from_entity(&room, id).unwrap();
    assert_eq!(cfg.source, MassSource::Density);
    assert!((cfg.mass_kg - 0.6).abs() < 1e-5);
    let props = &mut room.entities[id].properties;
    props.retain(|(k, _)| k != "xsource_material");
    for (key, value) in [
        ("massoverride", "NaN"),
        ("xsource_phy_mass", "3"),
        ("massScale", "2"),
        ("xsource_surfaceprop", "MeTaL"),
    ] {
        props.push((key.into(), value.into()));
    }
    let cfg = BodySettings::from_entity(&room, id).unwrap();
    assert_eq!(cfg.source, MassSource::Phy);
    assert_eq!(cfg.mass_kg, 6.);
    assert_eq!(cfg.material.unwrap().key, "steel");
    room.entities[id].properties[1].1 = "2".into();
    let path = std::env::temp_dir().join(format!("xsource-physics-{}.xscene", std::process::id()));
    room.save(&path).unwrap();
    let loaded = Scene::load(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    let cfg = BodySettings::from_entity(&loaded, id).unwrap();
    assert_eq!(cfg.source, MassSource::Override);
    assert_eq!(cfg.mass_kg, 4.);
}
