use xsource::{
    Entity, Kind, Scene, Vec3,
    io::PendingEvent,
    npc::NavGraph,
    sim::{PlayerInput, Simulation},
};

fn point(class: &str, name: &str, pos: Vec3, values: &[(&str, &str)]) -> Entity {
    let mut e = Entity::new(name, Kind::Point, pos);
    e.properties = vec![
        ("classname".into(), class.into()),
        ("targetname".into(), name.into()),
    ];
    e.properties
        .extend(values.iter().map(|(k, v)| (k.to_string(), v.to_string())));
    e
}
fn input(sim: &mut Simulation, target: &str, cmd: &str) {
    sim.io.schedule(PendingEvent {
        target: target.into(),
        input: cmd.into(),
        param: String::new(),
        activator: None,
        caller: None,
        seq: 0,
        fire_at: sim.time,
    });
}
#[test]
fn path_obeys_dynamic_links() {
    let mut s = Scene::new("Test");
    s.entities
        .push(point("info_node", "a", Vec3::ZERO, &[("nodeid", "12")]));
    s.entities
        .push(point("info_node", "b", Vec3::X * 290., &[("nodeid", "13")]));
    s.entities
        .push(point("info_node", "c", Vec3::X * 580., &[("nodeid", "14")]));
    s.entities.push(point(
        "info_node_link",
        "link",
        Vec3::ZERO,
        &[
            ("startnode", "13"),
            ("endnode", "14"),
            ("initialstate", "0"),
        ],
    ));
    let mut nav = NavGraph::from_scene(&s);
    assert!(nav.find_path_nodes(0, 2).is_none());
    nav.set_link_enabled(3, true);
    assert_eq!(nav.find_path_nodes(0, 2), Some(vec![0, 1, 2]));
    nav.set_hint_disabled(1, true);
    assert!(nav.find_path_nodes(0, 2).is_none());
    assert!(nav.find_path_nodes(0, 50).is_none());
}
#[test]
fn simulation_drives_agents_and_activation() {
    let mut s = Scene::empty_level();
    s.entities.push(point(
        "generic_actor",
        "guide",
        Vec3::X * -120.,
        &[
            ("OnPlayerUse", "!player,SetHealth,72,0,1"),
            ("use_message", "Go"),
        ],
    ));
    let mut sim = Simulation::start(&s);
    sim.step(
        &mut s,
        PlayerInput {
            interact: true,
            ..Default::default()
        },
        1. / 60.,
    );
    assert_eq!(sim.health, 72.);
    assert_eq!(sim.subtitles[0].text, "Go");
    let actor = sim.npcs.agents[0].entity;
    sim.npcs.command_move_to(&s, actor, Vec3::X * 110., true);
    for _ in 0..110 {
        sim.step(&mut s, PlayerInput::default(), 1. / 60.);
    }
    assert!(s.entities[actor].pos.x > 95.);
}
#[test]
fn actor_only_trigger_rejects_the_player() {
    let mut s = Scene::empty_level();
    s.entities.push(point(
        "filter_activator_class",
        "only_actor",
        Vec3::ZERO,
        &[("filterclass", "generic_actor")],
    ));
    let mut zone = point(
        "trigger_once",
        "touch",
        Vec3::new(-200., 0., 32.),
        &[
            ("spawnflags", "3"),
            ("filtername", "only_actor"),
            ("OnTrigger", "!player,SetHealth,85,0,1"),
        ],
    );
    zone.kind = Kind::Trigger;
    zone.mesh = Some(0);
    zone.scale = Vec3::splat(88.);
    zone.hidden = true;
    s.entities.push(zone);
    let actor = s.entities.len();
    s.entities
        .push(point("generic_actor", "walker", Vec3::ZERO, &[]));
    let mut sim = Simulation::start(&s);
    sim.step(&mut s, PlayerInput::default(), 1. / 60.);
    assert_eq!(sim.health, 100.);
    s.entities[actor].pos.x = -190.;
    sim.step(&mut s, PlayerInput::default(), 1. / 60.);
    assert_eq!(sim.health, 85.);
}
#[test]
fn timed_fov_and_fade_skip_preserves_deferred_map_events() {
    let mut s = Scene::empty_level();
    s.vcd_scenes
        .insert("scenes/test.vcd".into(), "actor \"performer\" {}".into());
    s.entities.extend([
        point("script_intro", "intro", Vec3::ZERO, &[]),
        point(
            "point_viewcontrol",
            "shot",
            Vec3::Z * 88.,
            &[("spawnflags", "12")],
        ),
        point(
            "env_zoom",
            "zoom",
            Vec3::ZERO,
            &[("Rate", "1"), ("FOV", "60")],
        ),
        point("point_camera", "alt", Vec3::new(300., 40., 150.), &[]),
        point(
            "point_teleport",
            "exit",
            Vec3::X * 100.,
            &[("target", "!player")],
        ),
        point(
            "logic_auto",
            "start",
            Vec3::ZERO,
            &[
                ("OnMapSpawn", "shot,Enable,,0,1"),
                ("OnMapSpawn", "intro,Activate,,0,1"),
                ("OnMapSpawn", "zoom,Zoom,,0,1"),
                ("OnMapSpawn", "intro,SetCameraViewEntity,alt,0,1"),
                ("OnMapSpawn", "intro,SetBlendMode,3,0,1"),
                ("OnMapSpawn", "intro,SetNextBlendMode,6,0,1"),
                ("OnMapSpawn", "intro,SetNextBlendTime,1,0,1"),
                ("OnMapSpawn", "intro,SetFadeColor,255 128 0,0,1"),
                ("OnMapSpawn", "intro,FadeTo,255 1,0,1"),
                ("OnMapSpawn", "shot,Disable,,0.7,1"),
                ("OnMapSpawn", "intro,SetBlendMode,6,0.72,1"),
                ("OnMapSpawn", "exit,Teleport,,0.8,1"),
                ("OnMapSpawn", "intro,Deactivate,,1,1"),
            ],
        ),
    ]);
    let mut sim = Simulation::start(&s);
    sim.seek_preview(&mut s, 0.5);
    assert!(sim.in_cutscene_camera());
    assert_eq!(sim.camera(70.).pos.z, 88.);
    assert!((sim.camera(70.).fov - 58.4).abs() < 0.1);
    assert!((sim.screen_fade[3] - 0.5).abs() < 0.01);
    assert_eq!(sim.screen_fade[0], 1.);
    let alt = sim.secondary_view(&s, 70.).unwrap();
    assert_eq!((alt.from, alt.to), (3, 6));
    assert!((alt.blend - 0.5).abs() < 0.01);
    assert_eq!(alt.camera.pos.x, 300.);
    let mut released = sim.clone();
    let mut copy = s.clone();
    released.seek_preview(&mut copy, 0.25);
    assert!(released.in_cutscene_camera());
    assert!(released.secondary_view(&copy, 70.).is_none());
    sim.skip_cinematic(&mut s);
    assert_eq!(sim.player_pos.x, 100.);
    assert_eq!(sim.camera(70.).fov, 70.);
    assert_eq!(sim.screen_fade[3], 0.);
    assert!(sim.secondary_view(&s, 70.).is_none());
    assert!(!sim.in_cutscene_camera());
    input(&mut sim, "shot", "Enable");
    sim.step(&mut s, PlayerInput::default(), 0.01);
    assert!(
        sim.in_cutscene_camera(),
        "skipping does not disable future cameras"
    );
}

#[test]
fn master_spawn_and_camera_release() {
    let mut s = Scene::empty_level();
    let mut master = point(
        "info_player_start",
        "primary",
        Vec3::new(120., 0., 1.),
        &[("spawnflags", "1")],
    );
    master.kind = Kind::Spawn;
    s.entities.push(master);
    s.entities.push(point(
        "point_viewcontrol",
        "cam",
        Vec3::splat(123.),
        &[("wait", "0.025"), ("spawnflags", "4")],
    ));
    let mut sim = Simulation::start(&s);
    assert_eq!(sim.player_pos.x, 120.);
    input(&mut sim, "cam", "Enable");
    sim.step(&mut s, PlayerInput::default(), 0.01);
    assert!(sim.in_cutscene_camera());
    sim.step(&mut s, PlayerInput::default(), 0.04);
    assert!(!sim.in_cutscene_camera());
    s.entities
        .push(point("script_intro", "staging", Vec3::ZERO, &[]));
    let mut sim = Simulation::start(&s);
    input(&mut sim, "cam", "Enable");
    sim.step(&mut s, PlayerInput::default(), 0.01);
    assert!(!sim.in_cutscene_camera());
    assert_eq!(sim.player_pos.x, -200.);
}
