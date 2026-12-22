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
