use crate::{Settings, input::*, session::Session};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::fs;

fn session() -> Session {
    Session::new(Settings {
        root: std::env::temp_dir().canonicalize().unwrap(),
        local: None,
    })
}

fn args<T: DeserializeOwned>(data: Value) -> T {
    serde_json::from_value(data).unwrap()
}

#[test]
fn rejects_unregistered_paths_and_unknown_arguments() {
    assert!(serde_json::from_value::<Open>(json!({"source":"local","path":"scene.vmf"})).is_err());
    assert!(serde_json::from_value::<Empty>(json!({"path":"../other.xscene"})).is_err());
    assert!(serde_json::from_value::<Transform>(json!({"id":0,"position_m":[1,2]})).is_err());
    let mut s = session();
    let original = s.info();
    for invalid in [
        json!({"source":"local"}),
        json!({"source":"copy","copy_id":0}),
        json!({"source":"forest","span_m":4000}),
        json!({"source":"forest","density":2.}),
        json!({"source":"demo","landmark":"forest"}),
        json!({"source":"beach","copy_id":1}),
    ] {
        assert!(s.open(args(invalid)).is_err());
        assert_eq!(s.info(), original);
    }
    assert!(s.render(args(json!({"width":12}))).is_err());
    assert!(s.render(args(json!({"upscale":"missing"}))).is_err());
    assert!(s.sample(Sample::default()).is_err());
}

#[test]
fn edit_validation_and_undo_are_atomic() {
    let mut s = session();
    let original = s
        .objects(args(json!({"id":0})))
        .unwrap()
        .structured_content
        .unwrap();
    let original_view = s.info();
    let f = |v: Value| args::<Transform>(v);
    assert!(
        s.transform(f(json!({"id":0,"position_m":[1,2,3],"scale":[0,1,1]})))
            .is_err()
    );
    assert!(s.transform(f(json!({"id":102400,"hidden":true}))).is_err());
    assert!(
        s.view(args(json!({"sun_deg":60,"weather":"rain"})))
            .is_err()
    );
    assert_eq!(s.info(), original_view);
    let change = s
        .transform(f(json!({"id":0,"position_m":[1,2,3],"hidden":true})))
        .unwrap()
        .structured_content
        .unwrap();
    assert!((change["position_m"][0].as_f64().unwrap() - 1.).abs() < 1e-5);
    assert_eq!(change["visible"], false);
    s.view(args(json!({"fov_deg":40,"target_m":[0,1,0],"sun_deg":29})))
        .unwrap();
    assert_eq!(s.info()["undo_depth"], 2);
    s.undo().unwrap();
    assert_eq!(s.info()["camera"], original_view["camera"]);
    s.undo().unwrap();
    assert_eq!(s.info(), original_view);
    assert_eq!(
        s.objects(args(json!({"id":0})))
            .unwrap()
            .structured_content
            .unwrap(),
        original
    );
    assert!(s.undo().is_err());
}

#[test]
fn copies_are_unique_verified_and_reopened_by_session_id() {
    let mut s = session();
    let root = s
        .settings
        .root
        .join(format!("xsource-mcp-copies-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    s.settings.root = root.canonicalize().unwrap();
    s.open(args(
        json!({"source":"forest","span_m":1024,"landmark":"river"}),
    ))
    .unwrap();
    let info = s.info();
    s.save().unwrap();
    let first = fs::read(&s.copies[0]).unwrap();
    s.view(args(
        json!({"landmark":"trail","weather":"rain","sun_deg":27}),
    ))
    .unwrap();
    s.save().unwrap();
    assert_ne!(s.copies[0], s.copies[1]);
    assert_eq!(first, fs::read(&s.copies[0]).unwrap());
    assert!(s.load_copy(3).is_err());
    s.open(args(json!({"source":"copy","copy_id":1}))).unwrap();
    assert_eq!(s.info()["camera"], info["camera"]);
    assert_eq!(s.info()["world"]["weather"], "clear");
    s.open(args(json!({"source":"copy","copy_id":2}))).unwrap();
    assert_eq!(s.info()["world"]["weather"], "rain");
    assert_ne!(s.info()["camera"], info["camera"]);
    for file in &s.copies {
        assert!(file.starts_with(s.settings.root.join(".local/mcp")));
        fs::remove_file(file).unwrap();
        fs::remove_dir(file.parent().unwrap()).unwrap();
    }
    fs::remove_dir(root.join(".local/mcp")).unwrap();
    fs::remove_dir(root.join(".local")).unwrap();
    fs::remove_dir(root).unwrap();
}

#[test]
fn only_the_game_copy_advances_and_active_trees_have_colliders() {
    let mut s = session();
    s.open(args(json!({"source":"forest","span_m":1024})))
        .unwrap();
    let original = s.info();
    let sample = |s: &mut Session| {
        s.sample(args(json!({"trees_only":true,"radius_m":16})))
            .unwrap()
            .structured_content
            .unwrap()
    };
    let first = sample(&mut s);
    assert!(first["objects"]["matched"].as_u64().unwrap() > 0);
    for ticks in [0, 301] {
        assert!(s.step(args(json!({"ticks":ticks}))).is_err());
    }
    assert!(s.step(args(json!({"ticks":2,"action":"surge"}))).is_err());
    assert_eq!(s.info(), original);
    s.step(args(json!({"ticks":3}))).unwrap();
    assert!(s.view(args(json!({"fov_deg":38}))).is_err());
    assert!(s.open(args(json!({"source":"demo"}))).is_err());
    assert!(s.undo().is_err() && s.save().is_err());
    s.step(args(json!({"ticks":9}))).unwrap();
    assert_eq!(s.info()["simulation"]["ticks"], 12);
    let live = sample(&mut s);
    let tree = &live["objects"]["nearest"][0];
    assert_eq!(tree["active_collider"], true);
    assert_eq!(tree["id"], first["objects"]["nearest"][0]["id"]);
    assert!(s.sample(args(json!({"xy_m":[0.,516.]}))).is_err());
    s.stop().unwrap();
    assert_eq!(s.info(), original);
    assert_eq!(sample(&mut s), first);
}

#[test]
fn motion_lab_reports_the_aimed_shove_and_keeps_the_editor_pose() {
    let mut s = session();
    let shove = || args::<Step>(json!({"action":"strong_shove","ticks":1}));
    assert!(s.step(shove()).is_err());
    assert!(s.play.is_none());
    s.open(args(json!({"source":"motion"}))).unwrap();
    let initial = s.info();
    assert_eq!(initial["motion_lab"], true);
    for (action, phase) in [("interact", "staggering"), ("strong_shove", "bracing")] {
        s.step(args(json!({"ticks":24}))).unwrap();
        let before = s.info();
        let actor = &before["simulation"]["motion"][0];
        assert_eq!(actor["phase"], "balancing");
        assert_eq!(
            actor["entities"].as_array().unwrap().len(),
            xsource::sim::motion::SEGMENTS
        );
        s.step(args(json!({"action":action,"ticks":1}))).unwrap();
        let after = s.info();
        assert_eq!(after["simulation"]["motion"][0]["phase"], phase);
        s.stop().unwrap();
        assert_eq!(s.info(), initial);
    }
    s.open(args(json!({"source":"demo"}))).unwrap();
    assert!(s.step(shove()).is_err());
}

#[test]
fn shore_probe_distinguishes_local_solver_and_far_field() {
    let mut s = session();
    s.open(args(
        json!({"source":"forest","span_m":1024,"landmark":"surf"}),
    ))
    .unwrap();
    s.step(args(json!({"action":"surge","ticks":3}))).unwrap();
    let shore = s
        .sample(Sample::default())
        .unwrap()
        .structured_content
        .unwrap();
    assert_eq!(shore["local_solver"], true);
    assert!(shore["water"]["foam"].is_number());
    let far = s
        .sample(args(json!({"xy_m":[0,0],"limit":0})))
        .unwrap()
        .structured_content
        .unwrap();
    assert_eq!(far["local_solver"], false);
    assert!(far["water"].get("foam").is_none());
    assert!(s.step(args(json!({"action":"surge","ticks":1}))).is_err());
    assert_eq!(s.info()["simulation"]["ticks"], 3);
}

#[test]
fn walk_lab_reports_steps_and_only_toggles_the_lab_route() {
    let mut s = session();
    let pause = || args::<Step>(json!({"action":"toggle_walk","ticks":1}));
    assert!(s.step(pause()).is_err());
    s.open(args(json!({"source":"walk"}))).unwrap();
    s.step(args(json!({"ticks":90}))).unwrap();
    let info = s.info();
    let m = &info["simulation"]["motion"][0];
    assert!(m["npc"].is_number() && m["steps"].as_u64().unwrap() >= 2);
    assert_eq!(m["phase"], "walking");
    assert_eq!(m["feet_m"].as_array().unwrap().len(), 2);
    s.step(pause()).unwrap();
    assert_eq!(s.info()["simulation"]["motion"][0]["paused"], true);
    s.step(args(json!({"action":"toggle_run","ticks":1})))
        .unwrap();
    assert_eq!(s.info()["simulation"]["motion"][0]["running"], true);
    s.stop().unwrap();
    s.open(args(json!({"source":"motion"}))).unwrap();
    assert!(s.step(pause()).is_err());
}
