//! Headless smoke check for local content. No screenshots or asset exports.
use anyhow::{Context, Result, ensure};
use std::{
    env,
    path::{Path, PathBuf},
    time::Instant,
};
use xsource::{
    Kind, Scene, import,
    project::extract_changelevels,
    sim::{PlayerInput, Simulation},
};

fn inspect(path: &Path, ticks: usize, verbose: bool, walk: bool) -> Result<()> {
    let start = Instant::now();
    let mut scene = if path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("xscene"))
    {
        Scene::load(path)?
    } else {
        import::load(path, &[])?
    };
    let import_ms = start.elapsed().as_secs_f32() * 1000.;
    let skinned = scene.meshes.iter().filter(|m| m.skeleton.is_some()).count();
    let targets = extract_changelevels(&scene);
    let anchors = scene
        .entities
        .iter()
        .filter(|e| e.kind == Kind::Spawn)
        .count();
    let trigger_count = scene
        .entities
        .iter()
        .filter(|e| e.kind == Kind::Trigger)
        .count();
    let loaded = scene
        .materials
        .iter()
        .filter(|m| m.texture.is_some())
        .count();
    if verbose {
        for note in scene.notes.iter().filter(|s| s.starts_with("Анимации:")) {
            println!("{note}");
        }
        for (i, e) in scene.entities.iter().enumerate() {
            if let Some(class) = e.property("xsource_first_person")
                && let Some(mesh) = e.mesh
            {
                let m = &scene.meshes[mesh];
                println!(
                    "HELD {class} | bounds={:?} sequences={:?}",
                    m.bounds,
                    m.skeleton.as_ref().map(|s| s
                        .sequences
                        .iter()
                        .take(16)
                        .map(|q| q.name.as_str())
                        .collect::<Vec<_>>())
                );
            }
            let class = e.property("classname").unwrap_or("");
            if e.kind == Kind::Spawn
                || matches!(
                    class,
                    "point_viewcontrol"
                        | "info_landmark"
                        | "trigger_changelevel"
                        | "func_tracktrain"
                )
            {
                let props = e
                    .properties
                    .iter()
                    .filter(|(k, _)| {
                        matches!(
                            k.to_ascii_lowercase().as_str(),
                            "map"
                                | "landmark"
                                | "target"
                                | "targetname"
                                | "spawnflags"
                                | "parentname"
                                | "wait"
                                | "speed"
                                | "startspeed"
                                | "origin"
                        )
                    })
                    .collect::<Vec<_>>();
                println!(
                    "{i} {class} {:?}, bounds={:?} {props:?}",
                    e.pos,
                    scene.bounds(e)
                );
            }
        }
        println!(
            "{} audio clips, {} VCDs, {} animated meshes",
            scene.audio_clips.len(),
            scene.vcd_scenes.len(),
            skinned
        );
    }
    let start_simulation = Instant::now();
    let mut sim = Simulation::start(&scene);
    let start_ms = start_simulation.elapsed().as_secs_f64() * 1000.;
    if verbose {
        let mut seen = std::collections::BTreeSet::new();
        for a in &sim.npcs.agents {
            let e = &scene.entities[a.entity];
            let model = e.property("model").unwrap_or("-");
            if seen.insert((a.class.clone(), model)) {
                let rig = e
                    .mesh
                    .and_then(|i| scene.meshes.get(i))
                    .and_then(|m| m.skeleton.as_ref());
                let bounds = scene.bounds(e);
                let motion = rig.map(|r| {
                    (
                        r.bones.len(),
                        r.clips.iter().filter(|c| !c.tracks.is_empty()).count(),
                        r.sequences.len(),
                    )
                });
                println!(
                    "ACTOR {} {model} rig={motion:?} bounds_z={:.1}..{:.1} hidden={}",
                    a.class,
                    bounds.min.z - e.pos.z,
                    bounds.max.z - e.pos.z,
                    e.hidden
                );
            }
        }
    }
    let mut mixed_nonzero = 0usize;
    let mut audio_peak = 0u16;
    let mut captions_seen = 0;
    sim.audio.external_pull = verbose;
    let before = sim.player_pos;
    let begin = Instant::now();
    let mut grounded = 0;
    let mut max_tick = 0f32;
    let mut physics_ms = Vec::new();
    let mut contacts = 0usize;
    let mut phases = [0.; 4];
    let mut body_contacts = vec![0usize; scene.entities.len()];
    for t in 0..ticks {
        let input = PlayerInput {
            yaw: sim.yaw,
            pitch: sim.pitch,
            forward: if walk { 1. } else { 0. },
            ..Default::default()
        };
        let clock = Instant::now();
        sim.step(&mut scene, input, 1. / 60.);
        if t == 1 && verbose {
            for w in &sim.inventory.weapons {
                let Some(e) = scene
                    .entities
                    .iter()
                    .find(|e| e.property("xsource_first_person") == Some(w.class.as_str()))
                else {
                    continue;
                };
                let Some(mesh) = e.mesh.and_then(|i| scene.meshes.get(i)) else {
                    continue;
                };
                if let Some(rig) = &mesh.skeleton {
                    let seq = rig
                        .find_sequence("ACT_VM_IDLE")
                        .or_else(|| rig.find_sequence("idle"))
                        .unwrap_or(0);
                    let mut v = mesh.vertices.clone();
                    let mats = xsource::anim::AnimPlayer::new(seq, true).sample_bone_matrices(rig);
                    let bounds = xsource::anim::skin_mesh(rig, &mats, &mut v);
                    let center =
                        v.iter().map(|v| v.pos).sum::<xsource::Vec3>() / v.len().max(1) as f32;
                    println!("POSE {} #{seq} {bounds:?} center={center:?}", w.class);
                }
            }
        }
        max_tick = max_tick.max(clock.elapsed().as_secs_f32() * 1000.);
        physics_ms.push(sim.frame_stats().bodies_ms);
        contacts += sim.frame_stats().contacts;
        if verbose {
            for hit in sim.contacts() {
                for id in [Some(hit.entity), hit.other].into_iter().flatten() {
                    if let Some(count) = body_contacts.get_mut(id) {
                        *count += 1;
                    }
                }
            }
        }
        let s = sim.frame_stats();
        for (sum, ms) in
            phases
                .iter_mut()
                .zip([s.broad_phase_ms, s.narrow_phase_ms, s.solver_ms, s.ccd_ms])
        {
            *sum += ms;
        }
        ensure!(
            sim.body_states().all(|body| {
                body.center_m.is_finite()
                    && body.kinetic_energy_j().is_finite()
                    && scene.entities[body.entity].angles.is_finite()
            }),
            "invalid body at tick {t}"
        );
        let cam = sim.camera(65.);
        if verbose {
            let mut output = [0i16; 1470];
            sim.audio
                .mix_stereo_i16(&scene.audio_clips, cam.pos, cam.right(), 44100, &mut output);
            let peak = output
                .iter()
                .map(|v| v.unsigned_abs())
                .max()
                .unwrap_or_default();
            mixed_nonzero += usize::from(peak > 0);
            audio_peak = audio_peak.max(peak);
            captions_seen += usize::from(!sim.subtitles.is_empty());
        }
        ensure!(
            sim.player_pos.is_finite()
                && sim.player_vel.is_finite()
                && cam.pos.is_finite()
                && cam.forward().is_finite(),
            "invalid pose at tick {t}"
        );
        grounded += usize::from(sim.grounded);
        if verbose && (t < 3 || t % 60 == 59) {
            println!(
                "tick {} | player {:?} | grounded {} | cam {:?} | cut {} | next {:?} | events {}",
                t + 1,
                sim.player_pos,
                sim.grounded,
                cam,
                sim.in_cutscene_camera(),
                sim.next_level,
                sim.io.fired_count
            );
        }
    }
    let mean = begin.elapsed().as_secs_f32() * 1000. / ticks.max(1) as f32;
    if !physics_ms.is_empty() {
        let [broad, narrow, solver, ccd] = phases.map(|ms| ms / physics_ms.len() as f64);
        println!(
            "PHASES {} | broad_ms={broad:.3} narrow_ms={narrow:.3} solver_ms={solver:.3} ccd_ms={ccd:.3}",
            scene.name
        );
        physics_ms.sort_unstable_by(f64::total_cmp);
        let percentile = |p: usize| physics_ms[(physics_ms.len() * p).div_ceil(100) - 1];
        println!(
            "PHYSICS {} | init_ms={start_ms:.1} bodies={} active={} contacts={contacts} avg_ms={:.3} p50={:.3} p95={:.3} p99={:.3}",
            scene.name,
            sim.body_states().count(),
            sim.frame_stats().active_bodies,
            physics_ms.iter().sum::<f64>() / physics_ms.len() as f64,
            percentile(50),
            percentile(95),
            percentile(99)
        );
    }
    if verbose {
        let mut hot: Vec<_> = body_contacts.iter().copied().enumerate().collect();
        hot.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        for (i, n) in hot.into_iter().filter(|(_, n)| *n > 0).take(10) {
            let e = &scene.entities[i];
            let mesh = e.mesh.and_then(|m| scene.meshes.get(m));
            println!(
                "CONTACT #{i} n={n} shape={:?} tris={} name={}",
                sim.body_state(i).map(|s| s.collider),
                mesh.map_or(0, |m| m.indices.len() / 3),
                e.property("model").unwrap_or(&e.name)
            );
        }
        let mut events = 0;
        let mut roles = std::collections::BTreeMap::<String, usize>::new();
        let mut speak = 0;
        let mut sounds = 0;
        for text in scene.vcd_scenes.values() {
            let compiled = xsource::choreo::parse_vcd(text)?;
            for event in compiled.events {
                events += 1;
                if !event.actor.is_empty() {
                    *roles.entry(event.actor.clone()).or_default() += 1;
                }
                if event.kind == xsource::choreo::ChoreoEventKind::Speak {
                    speak += 1;
                    if scene
                        .sound_scripts
                        .get(&event.param.to_ascii_lowercase())
                        .is_some_and(|s| s.waves.iter().any(|w| scene.audio_clips.contains_key(w)))
                    {
                        sounds += 1;
                    }
                }
            }
        }
        println!("VCD roles={roles:?}");
        println!(
            "VCD events={events} speech_with_audio={sounds}/{speak} mixed_ticks={mixed_nonzero}/{ticks} audio_peak={audio_peak} with_subtitles={captions_seen} voices={}",
            sim.audio.played_count
        );
        println!(
            "MP3 clips with PCM: {}",
            scene
                .audio_clips
                .iter()
                .filter(|(k, c)| k.ends_with(".mp3") && !c.samples.is_empty())
                .count()
        );
        println!(
            "Health {:.0}, suit {}, armor {:.0}, weapons {:?}",
            sim.health,
            sim.inventory.suit,
            sim.inventory.armor,
            sim.inventory
                .weapons
                .iter()
                .map(|w| (&w.class, w.capacity, w.slot))
                .collect::<Vec<_>>()
        );
        let cam = sim.camera(65.);
        for (x, y) in [(0., 0.), (0., 0.8), (-0.45, 0.85), (0.5, 0.), (0., -0.9)] {
            let dir = cam.ray(xsource::Vec2::new(x, y), 16. / 9.);
            if let Some(hit) =
                scene.trace(cam.pos, dir, 65000., |_, e| !e.hidden && e.mesh.is_some())
            {
                let e = &scene.entities[hit.entity];
                let material = hit
                    .material
                    .map(|m| scene.materials[m as usize].name.as_str())
                    .unwrap_or("-");
                println!(
                    "Ray {x},{y}: #{} {} {:?} {} {material}, {:.1} HU, bounds {:?}",
                    hit.entity,
                    e.name,
                    e.kind,
                    e.property("classname").unwrap_or("-"),
                    hit.distance,
                    scene.bounds(e)
                );
            }
        }
        for line in &sim.io.event_log {
            println!("{line}");
        }
    }
    println!(
        "{} | entities={} triangles={} textures={}/{} spawns={} triggers={} skinned={} exits={} load_ms={:.1} tick_avg_ms={:.3} tick_max_ms={:.2} grounded={}/{} delta_z={:.1} camera={} next={}",
        scene.name,
        scene.entities.len(),
        scene.triangles(),
        loaded,
        scene.materials.len().saturating_sub(1),
        anchors,
        trigger_count,
        skinned,
        targets.len(),
        import_ms,
        mean,
        max_tick,
        grounded,
        ticks,
        sim.player_pos.z - before.z,
        sim.in_cutscene_camera(),
        sim.next_level.as_deref().unwrap_or("-")
    );
    if let Some(note) = scene.notes.iter().find(|s| s.starts_with("Сцены:")) {
        println!("VCD {} | {note}", scene.name);
    }
    scene.validate()?;
    Ok(())
}
fn main() -> Result<()> {
    let mut args = env::args().skip(1);
    let root = PathBuf::from(
        args.next()
            .context("probe MAP_OR_DIRECTORY [--ticks N] [--verbose] [--walk]")?,
    );
    let mut ticks = 60;
    let mut verbose = false;
    let mut walk = false;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--ticks" => ticks = args.next().context("missing tick count")?.parse()?,
            "--verbose" => verbose = true,
            "--walk" => walk = true,
            _ => anyhow::bail!("Unknown argument {arg}"),
        }
    }
    let mut maps = if root.is_dir() {
        std::fs::read_dir(root)?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("bsp")))
            .collect()
    } else {
        vec![root]
    };
    maps.sort();
    let mut failed = 0;
    let mut skipped = 0;
    for path in &maps {
        if path.metadata()?.len() == 0 {
            skipped += 1;
            println!("SKIP {:?} (empty)", path.file_name());
            continue;
        }
        if let Err(err) = inspect(path, ticks, verbose, walk) {
            failed += 1;
            eprintln!("ERROR {:?} {err:#}", path.file_name());
        }
    }
    println!(
        "{} checked | {failed} failed | {skipped} empty",
        maps.len() - skipped
    );
    ensure!(
        failed == 0 && skipped < maps.len(),
        "Some levels could not be simulated"
    );
    Ok(())
}
