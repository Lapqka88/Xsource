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
        for (i, e) in scene.entities.iter().enumerate() {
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
    let mut sim = Simulation::start(&scene);
    let mut mixed_nonzero = 0usize;
    let mut audio_peak = 0u16;
    let mut captions_seen = 0;
    sim.audio.external_pull = verbose;
    let before = sim.player_pos;
    let begin = Instant::now();
    let mut grounded = 0;
    let mut max_tick = 0f32;
    for t in 0..ticks {
        let input = PlayerInput {
            yaw: sim.yaw,
            pitch: sim.pitch,
            forward: if walk { 1. } else { 0. },
            ..Default::default()
        };
        let clock = Instant::now();
        sim.step(&mut scene, input, 1. / 60.);
        max_tick = max_tick.max(clock.elapsed().as_secs_f32() * 1000.);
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
    if verbose {
        let mut events = 0;
        let mut speak = 0;
        let mut sounds = 0;
        for text in scene.vcd_scenes.values() {
            let compiled = xsource::choreo::parse_vcd(text)?;
            for event in compiled.events {
                events += 1;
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
