use std::path::Path;
use xsource::{Kind, Scene, Vec3, import};
fn chamber() -> Scene {
    import::load(
        Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../examples/test_chamber.vmf"
        )),
        &[],
    )
    .unwrap()
}
#[test]
fn vmf_brushes_and_entities() {
    let s = chamber();
    assert_eq!(s.triangles(), 240);
    assert_eq!(s.entities.len(), 23);
    assert_eq!(s.camera.pos, Vec3::new(-368., 0., 65.));
    assert_eq!(
        s.entities.iter().filter(|e| e.kind == Kind::Prop).count(),
        1
    );
    let e = s.entities.iter().find(|e| e.kind == Kind::Door).unwrap();
    assert_eq!(e.pos, Vec3::new(96., 0., 72.));
    assert!((e.travel.z - 142.).abs() < 0.01);
    assert!(
        s.entities
            .iter()
            .filter(|e| e.mesh.is_some())
            .all(|e| s.bounds(e).size().min_element() > 1.)
    );
}
#[test]
fn native_roundtrip() {
    let scene = chamber();
    let path = std::env::temp_dir().join(format!("xsource-test-{}.xscene", std::process::id()));
    scene.save(&path).unwrap();
    let loaded = Scene::load(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(scene.triangles(), loaded.triangles());
    assert_eq!(scene.camera.pos, loaded.camera.pos);
    assert_eq!(scene.entities.len(), loaded.entities.len());
}
#[test]
fn invalid_geometry_fails_validation() {
    let mut s = Scene::empty_level();
    s.entities[0].mesh = Some(999);
    assert!(s.validate().is_err());
    s.entities[0].mesh = Some(0);
    s.entities[0].scale.z = 0.;
    assert!(s.validate().is_err());
}
#[test]
fn picking_uses_triangles() {
    let s = chamber();
    let (id, t) = s.pick(s.camera.pos, s.camera.forward()).unwrap();
    assert_eq!(s.entities[id].kind, Kind::Door);
    assert!((t - 456.).abs() < 0.1);
}
