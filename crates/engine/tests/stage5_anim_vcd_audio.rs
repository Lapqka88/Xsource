use bincode::Options;
use flate2::{Compression, write::ZlibEncoder};
use serde::Serialize;
use std::{fs, io::Write, sync::Arc};
use xsource::{
    Bounds, Camera, Entity, Kind, Mat4, Material, Mesh, Quat, Scene, Texture, Vec2, Vec3, Vertex,
    anim::{AnimPlayer, AnimationClip, Bone, BoneTrack, SequenceInfo, SkeletonData, SkinVertex},
    audio::{
        AudioClip, AudioMixer, decode_mp3_info, decode_wav, parse_closecaption,
        parse_manifest_paths, parse_sound_scripts_text,
    },
    choreo::{ChoreoEventKind, parse_vcd},
    sim::{PlayerInput, Simulation},
};

fn prop(entity: &mut Entity, k: &str, v: &str) {
    entity.properties.push((k.into(), v.into()));
}

fn make_rigged_mesh() -> Mesh {
    let verts = vec![
        Vertex::new(Vec3::new(0.0, -5.0, 0.0), Vec3::X, Vec2::ZERO, 0),
        Vertex::new(Vec3::new(0.0, 5.0, 0.0), Vec3::X, Vec2::new(1.0, 0.0), 0),
        Vertex::new(Vec3::new(0.0, 0.0, 10.0), Vec3::X, Vec2::new(0.5, 1.0), 0),
    ];
    let bones = vec![
        Bone {
            name: "root".into(),
            parent: -1,
            bind_pos: Vec3::ZERO,
            bind_rot: Quat::IDENTITY,
            inverse_bind: Mat4::IDENTITY,
        },
        Bone {
            name: "arm".into(),
            parent: 0,
            bind_pos: Vec3::ZERO,
            bind_rot: Quat::IDENTITY,
            inverse_bind: Mat4::IDENTITY,
        },
    ];
    let clips = vec![
        AnimationClip {
            name: "@idle".into(),
            fps: 10.0,
            frame_count: 2,
            looping: true,
            tracks: vec![BoneTrack {
                bone: 1,
                positions: vec![Vec3::ZERO, Vec3::ZERO],
                rotations: vec![Quat::IDENTITY, Quat::IDENTITY],
            }],
        },
        AnimationClip {
            name: "@wave".into(),
            fps: 10.0,
            frame_count: 3,
            looping: false,
            tracks: vec![BoneTrack {
                bone: 1,
                positions: vec![Vec3::ZERO, Vec3::Z * 20.0, Vec3::Z * 40.0],
                rotations: vec![Quat::IDENTITY; 3],
            }],
        },
        AnimationClip {
            name: "@alt".into(),
            fps: 10.0,
            frame_count: 2,
            looping: true,
            tracks: vec![BoneTrack {
                bone: 1,
                positions: vec![Vec3::Y * 40.0, Vec3::Y * 40.0],
                rotations: vec![Quat::IDENTITY; 2],
            }],
        },
    ];
    let sequences = vec![
        SequenceInfo {
            name: "idle".into(),
            activity: "ACT_IDLE".into(),
            clip_index: 0,
            looping: true,
            pose_param_x: None,
            pose_range_x: [0.0, 1.0],
            blend_clips: vec![0],
        },
        SequenceInfo {
            name: "wave".into(),
            activity: "ACT_SIGNAL_FORWARD".into(),
            clip_index: 1,
            looping: false,
            pose_param_x: None,
            pose_range_x: [0.0, 1.0],
            blend_clips: vec![1],
        },
        SequenceInfo {
            name: "blend_move".into(),
            activity: String::new(),
            clip_index: 0,
            looping: true,
            pose_param_x: Some("blend_x".into()),
            pose_range_x: [0.0, 1.0],
            blend_clips: vec![0, 2],
        },
    ];
    let skin_verts = verts
        .iter()
        .map(|v| SkinVertex {
            bind_pos: v.pos,
            bind_normal: v.normal,
            bones: [1, 0, 0],
            weights: [1.0, 0.0, 0.0],
        })
        .collect();
    let mut mesh = Mesh {
        vertices: verts,
        indices: vec![0, 1, 2],
        bounds: Bounds {
            min: Vec3::new(0.0, -5.0, 0.0),
            max: Vec3::new(0.0, 5.0, 10.0),
        },
        skeleton: Some(Arc::new(SkeletonData {
            bones,
            attachments: vec![],
            face: None,
            layers: Default::default(),
            clips,
            sequences,
            vertices: skin_verts,
        })),
        version: 0,
    };
    mesh.bounds.include(Vec3::new(0.0, 5.0, 10.0));
    mesh
}

fn make_pcm16_wav(sample_rate: u32, samples: &[i16]) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for &s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

fn make_float32_stereo_wav(sample_rate: u32, frames: usize) -> Vec<u8> {
    let data_len = (frames * 2 * 4) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&3u16.to_le_bytes()); // IEEE float
    out.extend_from_slice(&2u16.to_le_bytes()); // stereo
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&(sample_rate * 8).to_le_bytes());
    out.extend_from_slice(&8u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for i in 0..frames {
        let v = ((i as f32 * 0.05).sin()) * 0.5;
        out.extend_from_slice(&v.to_le_bytes());
        out.extend_from_slice(&(-v).to_le_bytes());
    }
    out
}

#[test]
fn xscene_v1_backwards_compat_and_v2_roundtrip() {
    #[derive(Serialize)]
    struct MeshV1 {
        vertices: Vec<Vertex>,
        indices: Vec<u32>,
        bounds: Bounds,
    }
    #[derive(Serialize)]
    struct SceneV1 {
        name: String,
        camera: Camera,
        sun: Vec3,
        sunlight: f32,
        haze: f32,
        materials: Vec<Material>,
        meshes: Vec<Arc<MeshV1>>,
        entities: Vec<Entity>,
        lightmap: Option<Arc<Texture>>,
        notes: Vec<String>,
    }

    let tmp_v1 = std::env::temp_dir().join(format!("xsource-v1-{}.xscene", std::process::id()));
    let cube = Mesh::cube();
    let cyl = Mesh::cylinder(8);
    let legacy = SceneV1 {
        name: "legacy_v1".into(),
        camera: Camera::default(),
        sun: Vec3::Z,
        sunlight: 2.0,
        haze: 0.0001,
        materials: vec![Material::new("mat", 0xffffff)],
        meshes: vec![
            Arc::new(MeshV1 {
                vertices: cube.vertices,
                indices: cube.indices,
                bounds: cube.bounds,
            }),
            Arc::new(MeshV1 {
                vertices: cyl.vertices,
                indices: cyl.indices,
                bounds: cyl.bounds,
            }),
        ],
        entities: vec![Entity::block("floor", Vec3::ZERO, Vec3::splat(64.0), 0)],
        lightmap: None,
        notes: vec!["old".into()],
    };
    {
        let mut buf = Vec::new();
        buf.write_all(b"XSC1").unwrap();
        let mut z = ZlibEncoder::new(buf, Compression::fast());
        bincode::options().serialize_into(&mut z, &legacy).unwrap();
        let bytes = z.finish().unwrap();
        fs::write(&tmp_v1, bytes).unwrap();
    }
    let loaded_v1 = Scene::load(&tmp_v1).expect("Scene::load must read XSC1");
    let _ = fs::remove_file(&tmp_v1);
    assert_eq!(loaded_v1.name, "legacy_v1");
    assert_eq!(loaded_v1.entities.len(), 1);
    assert!(loaded_v1.vcd_scenes.is_empty());

    // Roundtrip XSC2 with skeleton, vcd, soundscripts, audio clip, and captions.
    let mut s = Scene::new("stage5_v2");
    s.meshes.push(Arc::new(make_rigged_mesh()));
    s.vcd_scenes
        .insert("scenes/intro.vcd".into(), "actor \"gman\" {}".into());
    s.sound_scripts.extend(parse_sound_scripts_text(
        "\"Test.Hello\" { \"channel\" \"CHAN_VOICE\" \"volume\" \"0.75\" \"wave\" \"vo/hello.wav\" }",
    ));
    s.audio_clips.insert(
        "sound/vo/hello.wav".into(),
        Arc::new(AudioClip {
            sample_rate: 22050,
            channels: 1,
            samples: vec![0.0, 0.5, -0.5],
            duration: 3.0 / 22050.0,
            loop_start: None,
        }),
    );
    s.captions.insert("test.hello".into(), "Привет!".into());

    let tmp_v2 = std::env::temp_dir().join(format!("xsource-v2-{}.xscene", std::process::id()));
    s.save(&tmp_v2).unwrap();
    let header = fs::read(&tmp_v2).unwrap();
    assert_eq!(&header[0..4], b"XSC2");
    let loaded_v2 = Scene::load(&tmp_v2).unwrap();
    let _ = fs::remove_file(&tmp_v2);
    assert!(loaded_v2.meshes[2].skeleton.is_some());
    assert!(loaded_v2.vcd_scenes.contains_key("scenes/intro.vcd"));
    assert!(loaded_v2.sound_scripts.contains_key("test.hello"));
    assert!(loaded_v2.audio_clips.contains_key("sound/vo/hello.wav"));
    assert_eq!(
        loaded_v2.captions.get("test.hello").map(String::as_str),
        Some("Привет!")
    );
}

#[test]
fn skeletal_animation_skinning_blending_and_pose_params() {
    let mut s = Scene::new("anim_test");
    s.entities.push(Entity::block(
        "floor",
        Vec3::new(0.0, 0.0, -8.0),
        Vec3::new(512.0, 512.0, 16.0),
        0,
    ));
    let mesh_id = s.meshes.len();
    s.meshes.push(Arc::new(make_rigged_mesh()));

    let mut actor_a = Entity::new("actor_a", Kind::Prop, Vec3::ZERO);
    actor_a.mesh = Some(mesh_id);
    prop(&mut actor_a, "classname", "prop_dynamic");
    prop(&mut actor_a, "targetname", "actor_a");
    prop(&mut actor_a, "DefaultAnim", "idle");
    prop(&mut actor_a, "OnAnimationDone", "door_done,Open,,0,-1");
    let a_id = s.entities.len();
    s.entities.push(actor_a);

    let mut actor_b = Entity::new("actor_b", Kind::Prop, Vec3::new(100.0, 0.0, 0.0));
    actor_b.mesh = Some(mesh_id);
    prop(&mut actor_b, "classname", "prop_dynamic");
    prop(&mut actor_b, "targetname", "actor_b");
    prop(&mut actor_b, "DefaultAnim", "idle");
    let b_id = s.entities.len();
    s.entities.push(actor_b);

    let mut door = Entity::block(
        "door_done",
        Vec3::new(200.0, 0.0, 48.0),
        Vec3::new(16.0, 64.0, 96.0),
        0,
    );
    door.kind = Kind::Door;
    door.travel = Vec3::Z * 96.0;
    door.power = 400.0;
    prop(&mut door, "classname", "func_door");
    prop(&mut door, "targetname", "door_done");
    let door_id = s.entities.len();
    s.entities.push(door);

    let mut auto = Entity::new("auto", Kind::Point, Vec3::ZERO);
    prop(&mut auto, "classname", "logic_auto");
    prop(&mut auto, "OnMapSpawn", "actor_a,SetAnimation,wave,0,-1");
    s.entities.push(auto);

    let mut sim = Simulation::start(&s);
    let input = PlayerInput::default();
    for _ in 0..30 {
        sim.step(&mut s, input, 1.0 / 60.0);
    }

    let ma = s.entities[a_id].mesh.unwrap();
    let mb = s.entities[b_id].mesh.unwrap();
    assert_ne!(ma, mb, "shared animated mesh must clone per entity");
    assert!(s.meshes[ma].version > 0);
    assert!(
        s.meshes[mb].vertices[0].pos.z.abs() < 0.01,
        "actor_b should remain in idle pose: {:?}",
        s.meshes[mb].vertices[0].pos
    );
    let door_state = sim.doors.iter().find(|d| d.entity == door_id).unwrap();
    assert!(
        door_state.progress > 0.5,
        "OnAnimationDone did not open door"
    );

    // Verify 1D pose-parameter blending directly.
    let skel = s.meshes[ma].skeleton.as_ref().unwrap();
    let mut player = AnimPlayer::new(2, true);
    player.set_pose_param("blend_x", 0.5);
    let mats = player.sample_bone_matrices(skel);
    let pos = mats[1].transform_point3(Vec3::ZERO);
    assert!(
        (pos.y - 20.0).abs() < 0.5,
        "pose param blend mismatch: {pos:?}"
    );
}

#[test]
fn sparse_facial_deltas_survive_roundtrip_and_never_accumulate() {
    use xsource::anim::{
        flex::{Controller, Delta, Expression, FaceRig, Patch, Term},
        skin_face,
    };
    let mut scene = Scene::empty_level();
    let mut mesh = make_rigged_mesh();
    let rig = Arc::make_mut(mesh.skeleton.as_mut().unwrap());
    rig.face = Some(FaceRig {
        controllers: vec![Controller {
            name: "jaw_drop".into(),
            min: 0.,
            max: 1.,
        }],
        shapes: vec!["open".into(), "side".into()],
        expressions: vec![
            Expression {
                shape: 0,
                terms: vec![Term::Input(0), Term::Scalar(0.5), Term::Product],
            },
            Expression {
                shape: 1,
                terms: vec![Term::Weight(0), Term::Scalar(0.25), Term::Plus],
            },
        ],
        patches: vec![Patch {
            shape: 0,
            pair: Some(1),
            ramp: [0., 1., 1., 2.],
            deltas: vec![Delta {
                vertex: 0,
                side: 255,
                position: Vec3::Z * 2.,
                normal: Vec3::Y * 0.2,
            }],
        }],
    });
    let id = scene.meshes.len();
    scene.meshes.push(Arc::new(mesh));
    let path = std::env::temp_dir().join(format!("xsource-face-{}.xscene", std::process::id()));
    scene.save(&path).unwrap();
    assert_eq!(&fs::read(&path).unwrap()[..4], b"XSC7");
    let mut scene = Scene::load(&path).unwrap();
    fs::remove_file(path).unwrap();
    let mesh = Arc::make_mut(&mut scene.meshes[id]);
    let rig = mesh.skeleton.as_ref().unwrap();
    let face = rig.face.as_ref().unwrap();
    let weights = face.weights(&[1.]);
    assert_eq!(weights, [0.5, 0.75]);
    for _ in 0..3 {
        skin_face(rig, &[Mat4::IDENTITY; 2], &mut mesh.vertices, &weights);
        assert!((mesh.vertices[0].pos - rig.vertices[0].bind_pos - Vec3::Z * 1.5).length() < 1e-5);
        assert!((mesh.vertices[0].normal.length() - 1.).abs() < 1e-5);
    }
    let mut bad = face.clone();
    bad.patches[0].deltas[0].vertex = u32::MAX;
    assert!(bad.validate(3).is_err());
    let mut bad = face.clone();
    bad.expressions[0].terms = vec![Term::Minus];
    assert!(bad.validate(3).is_err());
}

#[test]
fn camera_tracks_an_animated_attachment_after_roundtrip() {
    use xsource::anim::Attachment;
    let mut scene = Scene::empty_level();
    let mut mesh = make_rigged_mesh();
    let rig = Arc::make_mut(mesh.skeleton.as_mut().unwrap());
    rig.attachments.push(Attachment {
        name: "eye".into(),
        bone: 1,
        bind_transform: Mat4::from_translation(Vec3::Z * 64.),
    });
    let id = scene.meshes.len();
    scene.meshes.push(Arc::new(mesh));
    let mut actor = Entity::new("performer", Kind::Point, Vec3::ZERO);
    actor.mesh = Some(id);
    prop(&mut actor, "targetname", "actor");
    prop(&mut actor, "classname", "prop_dynamic");
    prop(&mut actor, "DefaultAnim", "wave");
    scene.entities.push(actor);
    let mut camera = Entity::new("test camera", Kind::Point, Vec3::new(-100., 0., 64.));
    for (k, v) in [
        ("classname", "point_viewcontrol"),
        ("target", "actor"),
        ("targetattachment", "Eye"),
        ("targetname", "cam"),
        ("spawnflags", "12"),
    ] {
        prop(&mut camera, k, v);
    }
    scene.entities.push(camera);
    let mut auto = Entity::new("auto", Kind::Point, Vec3::ZERO);
    prop(&mut auto, "classname", "logic_auto");
    prop(&mut auto, "OnMapSpawn", "cam,Enable,,0,1");
    scene.entities.push(auto);
    let path =
        std::env::temp_dir().join(format!("xsource-attachments-{}.xscene", std::process::id()));
    scene.save(&path).unwrap();
    assert_eq!(&fs::read(&path).unwrap()[..4], b"XSC6");
    let mut s = Scene::load(&path).unwrap();
    fs::remove_file(&path).unwrap();
    let mut sim = Simulation::start(&s);
    sim.step(&mut s, PlayerInput::default(), 0.);
    assert!(sim.camera(70.).pitch.abs() < 0.01);
    for _ in 0..6 {
        sim.step(&mut s, PlayerInput::default(), 1. / 60.);
    }
    assert!((sim.camera(70.).pitch + 11.31).abs() < 0.03);
}

#[test]
fn composite_motion_roundtrip_preserves_mask_time_and_local_pose() {
    use xsource::anim::SequenceLayer;
    let mut scene = Scene::new("layer test");
    let mut mesh = make_rigged_mesh();
    let rig = Arc::make_mut(mesh.skeleton.as_mut().unwrap());
    rig.clips[0].tracks.clear();
    rig.layers.insert(
        0,
        vec![SequenceLayer {
            clip: 1,
            curve: [0.; 4],
            weights: vec![0., 0.5],
            flags: 0,
            additive: true,
        }],
    );
    let id = scene.meshes.len();
    scene.meshes.push(Arc::new(mesh));
    let path = std::env::temp_dir().join(format!("xsource-layers-{}.xscene", std::process::id()));
    scene.save(&path).unwrap();
    assert_eq!(&fs::read(&path).unwrap()[..4], b"XSC5");
    let mut loaded = Scene::load(&path).unwrap();
    fs::remove_file(&path).unwrap();
    let rig = Arc::make_mut(
        Arc::make_mut(&mut loaded.meshes[id])
            .skeleton
            .as_mut()
            .unwrap(),
    );
    let mut player = AnimPlayer::new(0, true);
    player.time = 0.05;
    let pose = player.sample_bone_matrices(rig);
    assert_eq!(pose[0], Mat4::IDENTITY);
    assert!((pose[1].transform_point3(Vec3::ZERO).z - 10.).abs() < 0.001);
    rig.layers.get_mut(&0).unwrap()[0].clip = u32::MAX;
    assert!(loaded.validate().is_err());
}

#[test]
fn slotted_actors_track_live_targets_pause_and_release_their_pose() {
    let mut scene = Scene::new("roles");
    let mesh = scene.meshes.len();
    scene.meshes.push(Arc::new(make_rigged_mesh()));
    let mut performer = Entity::new("actor", Kind::Point, Vec3::ZERO);
    performer.mesh = Some(mesh);
    prop(&mut performer, "targetname", "actor");
    prop(&mut performer, "classname", "prop_dynamic");
    prop(&mut performer, "DefaultAnim", "idle");
    scene.entities.push(performer);
    let mut mark = Entity::new("mark", Kind::Point, Vec3::X * 40.);
    prop(&mut mark, "targetname", "mark");
    scene.entities.push(mark);
    let mut director = Entity::new("director", Kind::Point, Vec3::ZERO);
    for (k, v) in [
        ("classname", "logic_choreographed_scene"),
        ("targetname", "director"),
        ("target1", "actor"),
        ("Target8", "mark"),
        ("SceneFile", "scenes/slots.vcd"),
    ] {
        prop(&mut director, k, v);
    }
    scene.entities.push(director);
    scene.vcd_scenes.insert(
        "scenes/slots.vcd".into(),
        r#"
        actor "!tArGeT1" {
            channel "body" {
                event gesture "wave" { time 0.0 1.0 param "wave" }
                event face "look" { time 0.0 0.50 param "!Target8" }
            }
        }
        actor "!target0" { event sequence "invalid" { time 0 1 param "wave" } }
        actor "!target9" { event sequence "invalid" { time 0 1 param "wave" } }
        actor "!activator" { event gesture "test" { time 0.9 1 param "wave" } }
    "#
        .into(),
    );
    let mut sim = Simulation::start(&scene);
    let signal = |sim: &mut Simulation, input: &str| {
        sim.io.schedule(xsource::io::PendingEvent {
            fire_at: sim.time,
            seq: 0,
            activator: Some(0),
            caller: None,
            target: "director".into(),
            input: input.into(),
            param: String::new(),
        })
    };
    let advance = |sim: &mut Simulation, scene: &mut Scene, n: usize| {
        for _ in 0..n {
            sim.step(scene, PlayerInput::default(), 1. / 60.);
        }
    };
    signal(&mut sim, "Start");
    advance(&mut sim, &mut scene, 12);
    let stats = sim.choreography_coverage(&scene);
    assert_eq!(
        (stats.roles, stats.bound, stats.motions, stats.animated),
        (5, 3, 4, 2)
    );
    let z = |scene: &Scene| scene.meshes[mesh].vertices[0].pos.z;
    assert!((z(&scene) - 8.).abs() < 1.);
    signal(&mut sim, "Pause");
    advance(&mut sim, &mut scene, 15);
    assert!((z(&scene) - 8.).abs() < 1.);
    scene.entities[1].pos = Vec3::Y * 100.;
    signal(&mut sim, "Resume");
    advance(&mut sim, &mut scene, 24);
    let yaw = scene.entities[0].angles.y;
    assert!((45.0..60.0).contains(&yaw), "live yaw {yaw}");
    assert!((z(&scene) - 24.).abs() < 1.);
    scene.entities[1].pos = -Vec3::X * 100.;
    advance(&mut sim, &mut scene, 8);
    assert_eq!(scene.entities[0].angles.y, yaw);
    signal(&mut sim, "Cancel");
    advance(&mut sim, &mut scene, 2);
    assert!(z(&scene).abs() < 0.01);
}

#[test]
fn vcd_choreography_and_scripted_sequence() {
    let vcd_text = r#"
// Test choreography scene
actor "gman"
{
    channel "audio"
    {
        event speak "intro_line"
        {
            time 0.0 0.4
            param "Test.Speech"
            flexanimation {
                samples 0
            }
        }
        event lookat "look_player"
        {
            time 0.0 0.6
            param "!player"
        }
        event moveto "walk_to_mark"
        {
            time 0.05 0.5
            param "mark_1"
            param2 "run"
        }
        event firetrigger "trig_1"
        {
            time 0.1 0.1
            param "1"
        }
    }
}
"#;
    let parsed = parse_vcd(vcd_text).expect("vcd parse failed");
    assert_eq!(parsed.actors, vec!["gman"]);
    assert_eq!(parsed.events.len(), 4);
    assert_eq!(parsed.events[0].kind, ChoreoEventKind::Speak);
    assert!((parsed.duration - 0.6).abs() < 0.001);

    let mut s = Scene::new("choreo_test");
    s.entities.push(Entity::block(
        "floor",
        Vec3::new(0.0, 0.0, -8.0),
        Vec3::new(1024.0, 1024.0, 16.0),
        0,
    ));
    s.entities.push(Entity::new(
        "spawn",
        Kind::Spawn,
        Vec3::new(-120.0, 0.0, 0.0),
    ));
    s.vcd_scenes
        .insert("scenes/test.vcd".into(), vcd_text.into());
    s.captions
        .insert("test.speech".into(), "Проснитесь и пойте".into());

    let mut gman = Entity::new("gman_npc", Kind::Point, Vec3::ZERO);
    prop(&mut gman, "classname", "npc_gman");
    prop(&mut gman, "targetname", "gman_npc");
    let gman_id = s.entities.len();
    s.entities.push(gman);

    let mut mark = Entity::new("mark_1", Kind::Point, Vec3::new(0.0, 40.0, 0.0));
    prop(&mut mark, "classname", "info_target");
    prop(&mut mark, "targetname", "mark_1");
    s.entities.push(mark);

    let mut door = Entity::block(
        "seq_door",
        Vec3::new(200.0, 0.0, 48.0),
        Vec3::new(16.0, 64.0, 96.0),
        0,
    );
    door.kind = Kind::Door;
    door.travel = Vec3::Z * 96.0;
    door.power = 300.0;
    prop(&mut door, "classname", "func_door");
    prop(&mut door, "targetname", "seq_door");
    let door_id = s.entities.len();
    s.entities.push(door);

    let mut scene_ent = Entity::new("intro_scene", Kind::Point, Vec3::ZERO);
    prop(&mut scene_ent, "classname", "logic_choreographed_scene");
    prop(&mut scene_ent, "targetname", "intro_scene");
    prop(&mut scene_ent, "SceneFile", "scenes/test.vcd");
    prop(&mut scene_ent, "target1", "gman_npc");
    prop(&mut scene_ent, "OnTrigger1", "seq_door,Open,,0,-1");
    prop(
        &mut scene_ent,
        "OnCompletion",
        "seq_end,BeginSequence,,0,-1",
    );
    s.entities.push(scene_ent);

    let mut ss = Entity::new("seq_end", Kind::Point, Vec3::new(30.0, 40.0, 0.0));
    prop(&mut ss, "classname", "scripted_sequence");
    prop(&mut ss, "targetname", "seq_end");
    prop(&mut ss, "m_iszEntity", "gman_npc");
    prop(&mut ss, "m_fMoveTo", "2");
    prop(&mut ss, "OnEndSequence", "msg_done,Display,,0,-1");
    s.entities.push(ss);

    let mut msg_done = Entity::new("msg_done", Kind::Point, Vec3::ZERO);
    prop(&mut msg_done, "classname", "game_text");
    prop(&mut msg_done, "targetname", "msg_done");
    prop(&mut msg_done, "message", "Сцена завершена");
    s.entities.push(msg_done);

    let mut auto = Entity::new("auto", Kind::Point, Vec3::ZERO);
    prop(&mut auto, "classname", "logic_auto");
    prop(&mut auto, "OnMapSpawn", "intro_scene,Start,,0,-1");
    s.entities.push(auto);

    let mut sim = Simulation::start(&s);
    let input = PlayerInput::default();
    for _ in 0..160 {
        sim.step(&mut s, input, 1.0 / 60.0);
    }

    assert!(
        s.entities[gman_id].pos.y > 30.0,
        "gman did not move: {:?}",
        s.entities[gman_id].pos
    );
    assert!(
        sim.doors
            .iter()
            .find(|d| d.entity == door_id)
            .unwrap()
            .progress
            > 0.8
    );
    assert!(sim.audio.played_count >= 1);
    assert!(
        sim.subtitles
            .iter()
            .any(|sub| sub.text.contains("Проснитесь")),
        "missing subtitle: {:?}",
        sim.subtitles
    );
    assert_eq!(
        sim.hud_message.as_ref().map(|m| m.text.as_str()),
        Some("Сцена завершена")
    );
}

#[test]
fn audio_wav_mp3_soundscript_captions_and_3d_mixer() {
    // 1. PCM 16-bit WAV decode.
    let pcm: Vec<i16> = (0..441)
        .map(|i| ((i as f32 * 0.1).sin() * 20_000.0) as i16)
        .collect();
    let wav16 = make_pcm16_wav(44_100, &pcm);
    let clip16 = decode_wav(&wav16).unwrap();
    assert_eq!(clip16.sample_rate, 44_100);
    assert_eq!(clip16.samples.len(), 441);

    // 2. Float 32-bit stereo WAV decode.
    let wav32 = make_float32_stereo_wav(22_050, 200);
    let clip32 = decode_wav(&wav32).unwrap();
    assert_eq!(clip32.channels, 2);
    assert_eq!(clip32.samples.len(), 200);

    // 3. Synthetic MPEG-1 Layer III 128kbps 44.1kHz frames (417 bytes per frame).
    let mut mp3 = Vec::new();
    for _ in 0..4 {
        mp3.extend_from_slice(&[0xFF, 0xFB, 0x90, 0x64]);
        mp3.resize(mp3.len() + 413, 0);
    }
    let mp3_info = decode_mp3_info(&mp3).unwrap();
    assert_eq!(mp3_info.sample_rate, 44_100);
    assert!(mp3_info.duration > 0.09);
    let decoded = xsource::audio::decode_audio("synthetic.mp3", &mp3).unwrap();
    assert_eq!(decoded.sample_rate, 44100);
    assert!(!decoded.samples.is_empty() && decoded.samples.iter().all(|x| x.is_finite()));
    assert!(xsource::audio::decode_mp3(&mp3[..10]).is_err());

    // 4. Soundscript + manifest parsing.
    let manifest = parse_manifest_paths(
        "game_sounds_manifest { \"precache_file\" \"scripts/game_sounds_test.txt\" }",
    );
    assert_eq!(manifest, vec!["scripts/game_sounds_test.txt"]);
    let scripts = parse_sound_scripts_text(
        "\"Amb.Hum\" { \"volume\" \"0.6\" \"pitch\" \"95,105\" \"soundlevel\" \"SNDLVL_80dB\" \"wave\" \"*ambient/hum.wav\" }",
    );
    let entry = scripts.get("amb.hum").unwrap();
    assert!((entry.volume - 0.6).abs() < 0.01);
    assert_eq!(entry.waves, vec!["sound/ambient/hum.wav"]);

    // 5. UTF-16LE closecaption parsing with tags stripped.
    let cc_text =
        "\"lang\" { \"Tokens\" { \"vo.test\" \"<clr:255,176,0><B>Привет,<cr>мир!</B>\" } }";
    let mut cc_bytes = vec![0xFF, 0xFE];
    for u in cc_text.encode_utf16() {
        cc_bytes.extend_from_slice(&u.to_le_bytes());
    }
    let cc = parse_closecaption(&cc_bytes);
    assert_eq!(cc.get("vo.test").map(String::as_str), Some("Привет, мир!"));

    // 6. 3D stereo panning: source to listener's right (-Y when facing +X) must be louder on R channel.
    let mut clips = std::collections::BTreeMap::new();
    clips.insert(
        "sound/tone.wav".into(),
        Arc::new(AudioClip {
            sample_rate: 44_100,
            channels: 1,
            samples: vec![0.8; 1024],
            duration: 1024.0 / 44_100.0,
            loop_start: None,
        }),
    );
    let mut mixer = AudioMixer::default();
    mixer.play(
        "sound/tone.wav".into(),
        Some(Vec3::new(0.0, -100.0, 0.0)),
        1000.0,
        75.0,
        1.0,
        1.0,
        false,
        None,
    );
    let mut stereo = vec![0i16; 512];
    mixer.mix_stereo_i16(&clips, Vec3::ZERO, Vec3::NEG_Y, 44_100, &mut stereo);
    let energy_l: f64 = stereo.iter().step_by(2).map(|&s| (s as f64).abs()).sum();
    let energy_r: f64 = stereo
        .iter()
        .skip(1)
        .step_by(2)
        .map(|&s| (s as f64).abs())
        .sum();
    assert!(
        energy_r > energy_l * 2.0,
        "expected right pan: L={energy_l} R={energy_r}"
    );

    // 7. Soundscape activation in Simulation.
    let mut s = Scene::new("audio_sim");
    s.entities
        .push(Entity::new("spawn", Kind::Spawn, Vec3::ZERO));
    let mut sc = Entity::new("sc_station", Kind::Point, Vec3::new(10.0, 0.0, 0.0));
    prop(&mut sc, "classname", "env_soundscape");
    prop(&mut sc, "soundscape", "d1_trainstation.Plaza");
    prop(&mut sc, "radius", "500");
    s.entities.push(sc);
    let mut sim = Simulation::start(&s);
    sim.step(&mut s, PlayerInput::default(), 1.0 / 60.0);
    assert_eq!(
        sim.active_soundscape.as_deref(),
        Some("d1_trainstation.Plaza")
    );
}
