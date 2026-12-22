use std::fs;
use xsource::{
    Entity, Kind, Scene, Vec3,
    import::{self, Content},
    sim::{PlayerInput, Simulation},
};

fn prop(entity: &mut Entity, k: &str, v: &str) {
    entity.properties.push((k.into(), v.into()));
}

fn point_entity(name: &str, class: &str, pos: Vec3) -> Entity {
    let mut e = Entity::new(name, Kind::Point, pos);
    prop(&mut e, "classname", class);
    prop(&mut e, "targetname", name);
    e
}

fn base_room() -> Scene {
    let mut s = Scene::new("io_test");
    s.entities.push(Entity::block(
        "floor",
        Vec3::new(0.0, 0.0, -8.0),
        Vec3::new(2048.0, 2048.0, 16.0),
        0,
    ));
    let spawn = Entity::new("spawn", Kind::Spawn, Vec3::ZERO);
    s.entities.push(spawn);
    s
}

#[test]
fn entity_io_logic_vm_chain() {
    let mut s = base_room();

    // Doors targeted by wildcard "door_*".
    let mut d1 = Entity::block(
        "door_a",
        Vec3::new(200.0, -40.0, 48.0),
        Vec3::new(16.0, 64.0, 96.0),
        0,
    );
    d1.kind = Kind::Door;
    d1.travel = Vec3::Z * 96.0;
    d1.power = 200.0;
    prop(&mut d1, "classname", "func_door");
    prop(&mut d1, "targetname", "door_a");
    let d1_id = s.entities.len();
    s.entities.push(d1);

    let mut d2 = Entity::block(
        "door_b",
        Vec3::new(200.0, 40.0, 48.0),
        Vec3::new(16.0, 64.0, 96.0),
        0,
    );
    d2.kind = Kind::Door;
    d2.travel = Vec3::Z * 96.0;
    d2.power = 200.0;
    prop(&mut d2, "classname", "func_door");
    prop(&mut d2, "targetname", "door_b");
    let d2_id = s.entities.len();
    s.entities.push(d2);

    // Relay (only_once) that cancels a sacrificial relay and feeds counter + branch.
    let mut relay_cancel = point_entity("relay_cancel", "logic_relay", Vec3::ZERO);
    prop(&mut relay_cancel, "OnTrigger", "door_a,Close,,0.2,-1");
    s.entities.push(relay_cancel);

    let mut relay_main = point_entity("relay_main", "logic_relay", Vec3::ZERO);
    prop(&mut relay_main, "spawnflags", "1"); // only once
    prop(
        &mut relay_main,
        "OnTrigger",
        "relay_cancel,CancelPending,,0,-1",
    );
    prop(&mut relay_main, "OnTrigger", "counter,Add,1,0,-1");
    prop(&mut relay_main, "OnTrigger", "branch,ToggleTest,,0,-1");
    s.entities.push(relay_main);

    // Counter 0..2 -> OutValue -> case.InValue; OnHitMax -> wildcard open (BSP ESC separator!).
    let mut counter = point_entity("counter", "math_counter", Vec3::ZERO);
    prop(&mut counter, "min", "0");
    prop(&mut counter, "max", "2");
    prop(&mut counter, "startvalue", "0");
    prop(&mut counter, "OutValue", "case,InValue,,0,-1");
    prop(
        &mut counter,
        "OnHitMax",
        "door_*\u{1b}Open\u{1b}\u{1b}0.1\u{1b}-1",
    );
    s.entities.push(counter);

    // Case matches "2" -> displays game_text.
    let mut case = point_entity("case", "logic_case", Vec3::ZERO);
    prop(&mut case, "Case01", "1");
    prop(&mut case, "Case02", "2");
    prop(&mut case, "OnCase02", "msg_ok,Display,,0,-1");
    prop(&mut case, "OnCase01", "branch,SetValue,1,0,-1");
    s.entities.push(case);

    // Branch: InitialValue 0 -> ToggleTest -> OnTrue -> msg_branch.
    let mut branch = point_entity("branch", "logic_branch", Vec3::ZERO);
    prop(&mut branch, "InitialValue", "0");
    prop(&mut branch, "OnTrue", "counter,Add,1,0.05,-1");
    s.entities.push(branch);

    // Timer starts disabled; auto enables it to verify PickRandom path doesn't crash.
    let mut timer = point_entity("timer", "logic_timer", Vec3::ZERO);
    prop(&mut timer, "StartDisabled", "1");
    prop(&mut timer, "RefireTime", "0.1");
    prop(&mut timer, "OnTimer", "rand_case,PickRandom,,0,-1");
    s.entities.push(timer);

    let mut rand_case = point_entity("rand_case", "logic_case", Vec3::ZERO);
    prop(&mut rand_case, "OnCase01", "msg_ok,Display,,0,-1");
    prop(&mut rand_case, "OnCase02", "msg_ok,Display,,0,-1");
    s.entities.push(rand_case);

    let mut msg_ok = point_entity("msg_ok", "game_text", Vec3::ZERO);
    prop(&mut msg_ok, "message", "Цепочка сработала");
    prop(&mut msg_ok, "holdtime", "5");
    s.entities.push(msg_ok);

    // logic_auto triggers relay_cancel and relay_main (twice to verify only_once).
    let mut auto = point_entity("auto", "logic_auto", Vec3::ZERO);
    prop(&mut auto, "OnMapSpawn", "relay_cancel,Trigger,,0,-1");
    prop(&mut auto, "OnMapSpawn", "relay_main,Trigger,,0.05,-1");
    prop(&mut auto, "OnMapSpawn", "relay_main,Trigger,,0.1,-1");
    prop(&mut auto, "OnMapSpawn", "timer,Enable,,0.05,-1");
    s.entities.push(auto);

    let mut sim = Simulation::start(&s);
    let input = PlayerInput::default();
    for _ in 0..90 {
        sim.step(&mut s, input, 1.0 / 60.0);
    }

    let door_a = sim.doors.iter().find(|d| d.entity == d1_id).unwrap();
    let door_b = sim.doors.iter().find(|d| d.entity == d2_id).unwrap();
    assert!(
        door_a.progress > 0.9,
        "door_a did not open: {}",
        door_a.progress
    );
    assert!(
        door_b.progress > 0.9,
        "door_b did not open: {}",
        door_b.progress
    );
    assert_eq!(
        sim.hud_message.as_ref().map(|m| m.text.as_str()),
        Some("Цепочка сработала")
    );
    assert!(sim.io.fired_count >= 6);
}

#[test]
fn tracktrain_speed_cap_does_not_start_motion_and_first_stop_is_consumed() {
    let mut s = base_room();
    let mut a = point_entity("a", "path_track", Vec3::new(0., 0., 8.));
    prop(&mut a, "target", "b");
    prop(&mut a, "OnPass", "vehicle,Stop,,0,1");
    s.entities.push(a);
    s.entities
        .push(point_entity("b", "path_track", Vec3::new(0., 200., 8.)));
    let mut t = Entity::block(
        "vehicle",
        Vec3::new(250., 0., 8.),
        Vec3::new(96., 96., 16.),
        0,
    );
    for (key, value) in [
        ("classname", "func_tracktrain"),
        ("targetname", "vehicle"),
        ("target", "a"),
        ("startspeed", "200"),
        ("speed", "0"),
    ] {
        prop(&mut t, key, value);
    }
    let train = s.entities.len();
    s.entities.push(t);
    let mut lamp = point_entity("lamp", "info_target", Vec3::new(270., 0., 40.));
    prop(&mut lamp, "parentname", "vehicle");
    let lamp_id = s.entities.len();
    s.entities.push(lamp);
    let mut start = point_entity("auto", "logic_auto", Vec3::ZERO);
    prop(&mut start, "OnMapSpawn", "vehicle,SetSpeed,0.5,0.5,1");
    s.entities.push(start);
    let mut sim = Simulation::start(&s);
    for _ in 0..20 {
        sim.step(&mut s, PlayerInput::default(), 1. / 60.);
    }
    assert_eq!(s.entities[train].pos, Vec3::new(0., 0., 8.));
    assert!(s.entities[lamp_id].pos.distance(Vec3::new(0., 20., 40.)) < 0.01);
    assert_eq!(
        sim.io
            .event_log
            .iter()
            .filter(|s| s.contains(":: Stop("))
            .count(),
        1
    );
    for _ in 0..40 {
        sim.step(&mut s, PlayerInput::default(), 1. / 60.);
    }
    assert!((s.entities[train].pos.y - 50.).abs() < 2.);
}

#[test]
fn staged_actors_wait_for_start_and_for_the_slowest_partner() {
    let mut scene = base_room();
    let base = scene.entities.len();
    for (suffix, x) in [("one", 20.), ("two", 100.)] {
        let name = format!("actor_{suffix}");
        scene
            .entities
            .push(point_entity(&name, "prop_dynamic", Vec3::new(0., 200., 0.)));
        let mut mark = point_entity("duet", "scripted_sequence", Vec3::new(x, 200., 0.));
        for (key, value) in [
            ("m_iszEntity", name.as_str()),
            ("m_fMoveTo", "1"),
            ("m_iszIdle", "idle"),
            ("OnBeginSequence", &format!("started_{suffix},Trigger,,0,1")),
            ("OnEndSequence", &format!("finished_{suffix},Trigger,,0,1")),
        ] {
            prop(&mut mark, key, value);
        }
        scene.entities.push(mark);
    }
    let mut auto = point_entity("start", "logic_auto", Vec3::ZERO);
    prop(&mut auto, "OnMapSpawn", "duet,MoveToPosition,,0,1");
    prop(&mut auto, "OnMapSpawn", "duet,BeginSequence,,0.8,1");
    scene.entities.push(auto);
    let mut sim = Simulation::start(&scene);
    sim.seek_preview(&mut scene, 0.7);
    assert_eq!(scene.entities[base].pos.x, 20.);
    assert!(scene.entities[base + 2].pos.x < 100.);
    assert!(!sim.io.event_log.iter().any(|v| v.contains("started_")));
    sim.seek_preview(&mut scene, 0.35);
    assert!(!sim.io.event_log.iter().any(|v| v.contains("started_")));
    sim.seek_preview(&mut scene, 0.5);
    assert_eq!(scene.entities[base + 2].pos.x, 100.);
    let beginnings = sim
        .io
        .event_log
        .iter()
        .filter(|v| v.contains("started_"))
        .collect::<Vec<_>>();
    assert_eq!(beginnings.len(), 2);
    assert_eq!(
        beginnings[0].split_once(" -> ").unwrap().0,
        beginnings[1].split_once(" -> ").unwrap().0
    );
    assert_eq!(
        sim.io
            .event_log
            .iter()
            .filter(|v| v.contains("finished_"))
            .count(),
        2
    );
}

#[test]
fn start_on_spawn_can_hold_an_idle_then_cancel_without_playing_the_action() {
    let mut scene = base_room();
    let id = scene.entities.len();
    scene
        .entities
        .push(point_entity("actor", "prop_dynamic", Vec3::ZERO));
    let goal = Vec3::new(90., 90., 40.);
    let mut mark = point_entity("mark", "scripted_sequence", goal);
    for (key, val) in [
        ("m_iszEntity", "actor"),
        ("m_iszIdle", "idle"),
        ("spawnflags", "16"),
        ("m_fMoveTo", "4"),
        ("OnBeginSequence", "started,Trigger,,0,1"),
        ("OnCancelFailedSequence", "canceled,Trigger,,0,1"),
    ] {
        prop(&mut mark, key, val);
    }
    let mut auto = point_entity("auto", "logic_auto", Vec3::ZERO);
    prop(&mut auto, "OnMapSpawn", "mark,CancelSequence,,0.3,1");
    scene.entities.extend([mark, auto]);
    let mut sim = Simulation::start(&scene);
    sim.seek_preview(&mut scene, 0.6);
    assert_eq!(scene.entities[id].pos, goal);
    assert!(
        !sim.io
            .event_log
            .iter()
            .any(|s| s.contains("started,") || s.contains("-> started "))
    );
    assert!(sim.io.event_log.iter().any(|s| s.contains("-> canceled ")));
}

#[test]
fn nested_toggle_doors_keep_motion_on_a_moving_parent_in_reverse_file_order() {
    let mut s = base_room();
    let mut leaf = point_entity("leaf", "func_door", Vec3::new(10., 100., 50.));
    let mut joint = point_entity("joint", "func_door", Vec3::new(0., 100., 50.));
    for e in [&mut leaf, &mut joint] {
        e.kind = Kind::Door;
        prop(e, "spawnflags", "32");
        prop(e, "speed", "100");
        prop(e, "wait", "0.1");
    }
    leaf.travel = Vec3::X * 20.;
    joint.travel = Vec3::Y * 5.;
    prop(&mut leaf, "parentname", "joint");
    prop(&mut joint, "parentname", "platform");
    prop(&mut joint, "OnFullyOpen", "leaf,Open,,0,1");
    let platform = point_entity("platform", "info_target", Vec3::new(0., 100., 50.));
    let mut auto = point_entity("start", "logic_auto", Vec3::ZERO);
    prop(&mut auto, "OnMapSpawn", "joint,Open,,0.1,1");
    prop(&mut auto, "OnMapSpawn", "leaf,ClearParent,,0.8,1");
    prop(&mut auto, "OnMapSpawn", "leaf,Close,,1,1");
    let id = s.entities.len();
    s.entities.extend([leaf, joint, platform, auto]);
    let mut sim = Simulation::start(&s);
    sim.seek_preview(&mut s, 0.05);
    s.entities[id + 2].pos.x += 100.;
    s.entities[id + 2].angles.y = 90.;
    sim.step(&mut s, PlayerInput::default(), 1. / 60.);
    assert!(s.entities[id].pos.distance(Vec3::new(100., 110., 50.)) < 0.01);
    sim.seek_preview(&mut s, 0.6);
    assert!(s.entities[id].pos.distance(Vec3::new(95., 130., 50.)) < 0.01);
    sim.seek_preview(&mut s, 0.25);
    s.entities[id + 2].pos.x = 250.;
    sim.seek_preview(&mut s, 0.5);
    assert!(s.entities[id].pos.distance(Vec3::new(95., 110., 50.)) < 0.01);
}

#[test]
fn camera_train_eases_authored_angles_on_the_short_arc() {
    let mut s = base_room();
    let mut a = point_entity("east", "path_track", Vec3::new(0., 0., 128.));
    let mut b = point_entity("west", "path_track", Vec3::new(100., 0., 128.));
    a.angles = Vec3::new(-10., 350., 0.);
    b.angles = Vec3::new(30., 10., 0.);
    prop(&mut a, "target", "west");
    prop(&mut a, "orientationtype", "2");
    prop(&mut b, "orientationtype", "2");
    s.entities.extend([a, b]);
    let mut camera = point_entity("dolly", "func_tracktrain", Vec3::ZERO);
    for (name, value) in [
        ("target", "east"),
        ("startspeed", "100"),
        ("speed", "100"),
        ("orientationtype", "3"),
    ] {
        prop(&mut camera, name, value);
    }
    let id = s.entities.len();
    s.entities.push(camera);
    let mut sim = Simulation::start(&s);
    sim.seek_preview(&mut s, 0.25);
    let e = &s.entities[id];
    let t = e.pos.x / 100.;
    assert!((t - 0.25).abs() < 0.02);
    let ease = t * t * (3. - 2. * t);
    assert!((e.angles.x - (-10. + 40. * ease)).abs() < 0.1);
    assert!((e.angles.y - (350. + 20. * ease)).abs() < 0.1);
}

#[test]
fn tracktrain_moves_fires_onpass_and_carries_player() {
    let mut s = base_room();

    // Three path tracks along +X.
    let mut t1 = point_entity("t1", "path_track", Vec3::new(0.0, 0.0, 8.0));
    prop(&mut t1, "target", "t2");
    s.entities.push(t1);

    let mut t2 = point_entity("t2", "path_track", Vec3::new(120.0, 0.0, 8.0));
    prop(&mut t2, "target", "t3");
    prop(&mut t2, "speed", "240");
    prop(&mut t2, "OnPass", "rot_door,Open,,0,-1");
    s.entities.push(t2);

    let mut t3 = point_entity("t3", "path_track", Vec3::new(240.0, 0.0, 8.0));
    prop(&mut t3, "OnPass", "msg_arrived,Display,,0,-1");
    s.entities.push(t3);

    // Train platform (top surface at z = 16 when centered at z = 8).
    let mut train = Entity::block(
        "train",
        Vec3::new(0.0, 0.0, 8.0),
        Vec3::new(96.0, 96.0, 16.0),
        0,
    );
    prop(&mut train, "classname", "func_tracktrain");
    prop(&mut train, "targetname", "train");
    prop(&mut train, "target", "t1");
    prop(&mut train, "speed", "120");
    prop(&mut train, "startspeed", "240");
    let train_id = s.entities.len();
    s.entities.push(train);

    // Parented light rides on top of the train.
    let mut lamp = Entity::new("train_lamp", Kind::Light, Vec3::new(0.0, 0.0, 48.0));
    prop(&mut lamp, "classname", "light");
    prop(&mut lamp, "parentname", "train");
    let lamp_id = s.entities.len();
    s.entities.push(lamp);

    // Rotating door opened by t2 OnPass.
    let mut rdoor = Entity::block(
        "rot_door",
        Vec3::new(300.0, 0.0, 48.0),
        Vec3::new(12.0, 64.0, 96.0),
        0,
    );
    rdoor.kind = Kind::Door;
    rdoor.travel = Vec3::ZERO;
    prop(&mut rdoor, "classname", "func_door_rotating");
    prop(&mut rdoor, "targetname", "rot_door");
    prop(&mut rdoor, "distance", "90");
    prop(&mut rdoor, "speed", "180");
    let rdoor_id = s.entities.len();
    s.entities.push(rdoor);

    let mut msg = point_entity("msg_arrived", "game_text", Vec3::ZERO);
    prop(&mut msg, "message", "Прибыли");
    s.entities.push(msg);

    let mut sim = Simulation::start(&s);
    sim.player_pos = Vec3::new(0.0, 0.0, 16.0);
    sim.grounded = true;

    let input = PlayerInput::default();
    for _ in 0..140 {
        sim.step(&mut s, input, 1.0 / 60.0);
    }

    assert!(
        (s.entities[train_id].pos.x - 240.0).abs() < 1.0,
        "train did not reach t3: {:?}",
        s.entities[train_id].pos
    );
    assert!(
        sim.player_pos.x > 200.0,
        "player was not carried by train: {:?}",
        sim.player_pos
    );
    assert!(
        (s.entities[lamp_id].pos.x - 240.0).abs() < 1.0,
        "parented lamp did not follow train: {:?}",
        s.entities[lamp_id].pos
    );
    assert!(
        (s.entities[rdoor_id].angles.y - 90.0).abs() < 1.0,
        "rotating door did not open: {:?}",
        s.entities[rdoor_id].angles
    );
    assert_eq!(
        sim.hud_message.as_ref().map(|m| m.text.as_str()),
        Some("Прибыли")
    );
}

#[test]
fn cameras_effects_buttons_brushes_and_triggers() {
    let mut s = base_room();

    // Button fires fade, shake, camera enable, brush disable, breakable break, and teleport after delay.
    let mut btn = Entity::block(
        "ctrl_btn",
        Vec3::new(64.0, 0.0, 48.0),
        Vec3::new(16.0, 24.0, 24.0),
        0,
    );
    prop(&mut btn, "classname", "func_button");
    prop(&mut btn, "targetname", "ctrl_btn");
    prop(&mut btn, "wait", "1");
    prop(&mut btn, "OnPressed", "fade,Fade,,0,-1");
    prop(&mut btn, "OnPressed", "shake,StartShake,,0,-1");
    prop(&mut btn, "OnPressed", "cam,Enable,,0,-1");
    prop(&mut btn, "OnPressed", "panel,Disable,,0,-1");
    prop(&mut btn, "OnPressed", "glass,Break,,0,-1");
    prop(&mut btn, "OnPressed", "msg,Display,,0,-1");
    prop(&mut btn, "OnPressed", "cam,Disable,,0.2,-1");
    prop(&mut btn, "OnPressed", "tp,Teleport,,0.25,-1");
    s.entities.push(btn);

    let mut cam = point_entity("cam", "point_viewcontrol", Vec3::new(0.0, -200.0, 120.0));
    prop(&mut cam, "target", "cam_target");
    s.entities.push(cam);

    let cam_target = point_entity("cam_target", "info_target", Vec3::new(0.0, 0.0, 64.0));
    s.entities.push(cam_target);

    let mut fade = point_entity("fade", "env_fade", Vec3::ZERO);
    prop(&mut fade, "rendercolor", "10 20 30");
    prop(&mut fade, "renderamt", "200");
    prop(&mut fade, "duration", "0.2");
    prop(&mut fade, "holdtime", "0.5");
    s.entities.push(fade);

    let mut shake = point_entity("shake", "env_shake", Vec3::ZERO);
    prop(&mut shake, "amplitude", "12");
    prop(&mut shake, "frequency", "15");
    prop(&mut shake, "duration", "1.0");
    prop(&mut shake, "spawnflags", "1");
    s.entities.push(shake);

    let mut panel = Entity::block(
        "panel",
        Vec3::new(300.0, 0.0, 48.0),
        Vec3::new(16.0, 64.0, 96.0),
        0,
    );
    prop(&mut panel, "classname", "func_brush");
    prop(&mut panel, "targetname", "panel");
    let panel_id = s.entities.len();
    s.entities.push(panel);

    let mut glass = Entity::block(
        "glass",
        Vec3::new(360.0, 0.0, 48.0),
        Vec3::new(8.0, 64.0, 96.0),
        0,
    );
    prop(&mut glass, "classname", "func_breakable");
    prop(&mut glass, "targetname", "glass");
    prop(&mut glass, "OnBreak", "msg,Display,,0,-1");
    let glass_id = s.entities.len();
    s.entities.push(glass);

    let mut msg = point_entity("msg", "game_text", Vec3::ZERO);
    prop(&mut msg, "message", "Эффекты активны");
    prop(&mut msg, "holdtime", "2.0");
    s.entities.push(msg);

    let tp = point_entity("tp", "point_teleport", Vec3::new(-300.0, 100.0, 2.0));
    s.entities.push(tp);

    // Push trigger at teleport destination pushes along +Y.
    let mut push = Entity::block(
        "push",
        Vec3::new(-300.0, 100.0, 40.0),
        Vec3::new(80.0, 80.0, 80.0),
        0,
    );
    push.kind = Kind::Trigger;
    push.hidden = true;
    push.solid = false;
    prop(&mut push, "classname", "trigger_push");
    prop(&mut push, "pushdir", "0 90 0");
    prop(&mut push, "speed", "250");
    s.entities.push(push);

    // trigger_once & trigger_multiple counting touches via math_counter.
    let mut once = Entity::block(
        "once",
        Vec3::new(-300.0, 100.0, 40.0),
        Vec3::new(80.0, 80.0, 80.0),
        0,
    );
    once.kind = Kind::Trigger;
    once.hidden = true;
    once.solid = false;
    prop(&mut once, "classname", "trigger_once");
    prop(&mut once, "OnStartTouch", "tp_count,Add,1,0,-1");
    s.entities.push(once);

    let mut mult = Entity::block(
        "mult",
        Vec3::new(-300.0, 100.0, 40.0),
        Vec3::new(80.0, 80.0, 80.0),
        0,
    );
    mult.kind = Kind::Trigger;
    mult.hidden = true;
    mult.solid = false;
    prop(&mut mult, "classname", "trigger_multiple");
    prop(&mut mult, "wait", "0.05");
    prop(&mut mult, "OnStartTouch", "tp_count,Add,1,0,-1");
    s.entities.push(mult);

    let mut tp_count = point_entity("tp_count", "math_counter", Vec3::ZERO);
    prop(&mut tp_count, "min", "0");
    prop(&mut tp_count, "max", "2");
    prop(&mut tp_count, "OnHitMax", "panel,Enable,,0,-1");
    s.entities.push(tp_count);

    let mut sim = Simulation::start(&s);
    sim.player_pos = Vec3::new(0.0, 0.0, 0.0);
    let mut input = PlayerInput {
        interact: true,
        ..Default::default()
    };
    sim.step(&mut s, input, 1.0 / 60.0);
    input.interact = false;

    assert!(sim.in_cutscene_camera());
    assert!(s.entities[panel_id].hidden && !s.entities[panel_id].solid);
    assert!(s.entities[glass_id].hidden && !s.entities[glass_id].solid);
    assert_eq!(
        sim.hud_message.as_ref().map(|m| m.text.as_str()),
        Some("Эффекты активны")
    );

    let cam_a = sim.camera(65.0);
    for _ in 0..6 {
        sim.step(&mut s, input, 1.0 / 60.0);
    }
    let cam_b = sim.camera(65.0);
    assert!(
        cam_a.pos.distance(cam_b.pos) > 0.05,
        "env_shake did not perturb camera"
    );
    assert!(
        sim.screen_fade[3] > 0.2,
        "env_fade alpha did not rise: {:?}",
        sim.screen_fade
    );

    for _ in 0..30 {
        sim.step(&mut s, input, 1.0 / 60.0);
    }
    assert!(
        !sim.in_cutscene_camera(),
        "point_viewcontrol did not disable"
    );
    assert!(
        sim.player_pos.y > 102.0 || sim.player_vel.y > 20.0,
        "player was not teleported and pushed: pos={:?} vel={:?}",
        sim.player_pos,
        sim.player_vel
    );
    assert!(
        !s.entities[panel_id].hidden && s.entities[panel_id].solid,
        "panel should have been re-enabled by trigger_once + trigger_multiple hitting max"
    );
}

#[test]
fn prop_physics_and_phy_parsing() {
    // 1. Verify synthetic .phy KeyValues mass + surfaceprop parsing and Content mounting.
    let mut phy_bytes = Vec::new();
    phy_bytes.extend_from_slice(&16_i32.to_le_bytes()); // header_size
    phy_bytes.extend_from_slice(&0_i32.to_le_bytes()); // id
    phy_bytes.extend_from_slice(&0_i32.to_le_bytes()); // solid_count
    phy_bytes.extend_from_slice(&0x1234_5678_u32.to_le_bytes()); // checksum
    phy_bytes.extend_from_slice(
        br#"solid {
    "mass" "2.5"
    "surfaceprop" "metal"
}
"#,
    );
    let parsed = import::parse_phy_properties(&phy_bytes).expect("phy parse failed");
    assert!((parsed.0 - 2.5).abs() < 0.001);
    assert_eq!(parsed.1.as_deref(), Some("metal"));

    let tmp_dir = std::env::temp_dir().join(format!("xsource-phy-test-{}", std::process::id()));
    let models_dir = tmp_dir.join("models");
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(&models_dir).unwrap();
    fs::write(models_dir.join("can.phy"), &phy_bytes).unwrap();
    let mut content = Content::default();
    content.mount(&tmp_dir).unwrap();
    let loaded_phy = content
        .read("models/can.phy")
        .expect("Content must mount .phy");
    assert_eq!(loaded_phy.len(), phy_bytes.len());
    let _ = fs::remove_dir_all(&tmp_dir);

    // 2. Verify prop_physics gravity landing, pickup (E), throw (LMB), and trash-can trigger.
    let mut s = base_room();
    let mut can = Entity::block(
        "can",
        Vec3::new(50.0, 0.0, 80.0),
        Vec3::new(10.0, 10.0, 14.0),
        0,
    );
    prop(&mut can, "classname", "prop_physics");
    prop(&mut can, "targetname", "can");
    prop(&mut can, "xsource_phy_mass", "1.5");
    prop(&mut can, "OnPlayerPickup", "msg_pick,Display,,0,-1");
    let can_id = s.entities.len();
    s.entities.push(can);

    let mut msg_pick = point_entity("msg_pick", "game_text", Vec3::ZERO);
    prop(&mut msg_pick, "message", "Банка подобрана");
    s.entities.push(msg_pick);

    let mut trash_door = Entity::block(
        "trash_door",
        Vec3::new(350.0, 0.0, 48.0),
        Vec3::new(16.0, 64.0, 96.0),
        0,
    );
    trash_door.kind = Kind::Door;
    trash_door.travel = Vec3::Z * 96.0;
    trash_door.power = 240.0;
    prop(&mut trash_door, "classname", "func_door");
    prop(&mut trash_door, "targetname", "trash_door");
    let door_id = s.entities.len();
    s.entities.push(trash_door);

    let mut bin_trigger = Entity::block(
        "bin_trig",
        Vec3::new(220.0, 0.0, 64.0),
        Vec3::new(120.0, 120.0, 128.0),
        0,
    );
    bin_trigger.kind = Kind::Trigger;
    bin_trigger.hidden = true;
    bin_trigger.solid = false;
    prop(&mut bin_trigger, "classname", "trigger_once");
    prop(&mut bin_trigger, "spawnflags", "8"); // accepts physics props
    prop(&mut bin_trigger, "OnTrigger", "trash_door,Open,,0,-1");
    s.entities.push(bin_trigger);

    let mut sim = Simulation::start(&s);
    sim.player_pos = Vec3::new(0.0, 0.0, 0.0);
    sim.grounded = true;
    let idle = PlayerInput::default();
    for _ in 0..90 {
        sim.step(&mut s, idle, 1.0 / 60.0);
    }
    assert!(
        s.entities[can_id].pos.z < 10.0,
        "can did not fall to floor: {:?}",
        s.entities[can_id].pos
    );

    // Move close and pick up the can.
    sim.player_pos = Vec3::new(20.0, 0.0, 0.0);
    let pick = PlayerInput {
        interact: true,
        pitch: 35.0,
        ..Default::default()
    };
    sim.step(&mut s, pick, 1.0 / 60.0);
    assert_eq!(sim.held_prop, Some(can_id));
    assert_eq!(
        sim.hud_message.as_ref().map(|m| m.text.as_str()),
        Some("Банка подобрана")
    );

    // Raise aim slightly and throw the can into bin_trig.
    let throw_input = PlayerInput {
        primary_action: true,
        pitch: -5.0,
        ..Default::default()
    };
    sim.step(&mut s, throw_input, 1.0 / 60.0);
    assert_eq!(sim.held_prop, None);

    for _ in 0..90 {
        sim.step(&mut s, idle, 1.0 / 60.0);
    }
    let door = sim.doors.iter().find(|d| d.entity == door_id).unwrap();
    assert!(
        door.progress > 0.9,
        "throwing prop into trigger did not open door (can pos={:?}, door progress={})",
        s.entities[can_id].pos,
        door.progress
    );
}
