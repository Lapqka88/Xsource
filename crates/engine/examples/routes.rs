//! Exercise level I/O with generated inputs. This diagnostic does not play through a map.
use anyhow::{Context, Result, ensure};
use std::{collections::BTreeMap, env, fs, path::PathBuf};
use xsource::{
    Scene, Vec3, import,
    io::PendingEvent,
    sim::{PlayerInput, Simulation, Transition},
};

fn key(name: &str) -> String {
    let name = name.trim().replace('\\', "/");
    let name = name.rsplit('/').next().unwrap_or("").to_ascii_lowercase();
    name.strip_suffix(".bsp").unwrap_or(&name).to_owned()
}

fn force_exit(original: &Scene, initial: &Simulation, id: usize) -> Option<Transition> {
    let mut scene = original.clone();
    let area = scene.bounds(&scene.entities[id]);
    let mut sim = initial.clone();
    // The floor is often *inside* a changelevel volume. Sample usable player
    // hulls near its centre. Report volumes where we can only force the I/O.
    let mut fallback = None;
    let mut grounded = None;
    'outer: for d in [Vec3::ZERO, Vec3::X, Vec3::NEG_X, Vec3::Y, Vec3::NEG_Y] {
        let xy = area.center() + area.size() * d * 0.3;
        let count = ((area.size().z + 64.) / 8.).ceil().clamp(1., 128.) as usize;
        for i in 0..=count {
            let pos = xy.with_z(area.min.z - 63. + i as f32 * (area.size().z + 62.) / count as f32);
            if !sim.can_place_player(&scene, pos, false) {
                continue;
            }
            fallback.get_or_insert(pos);
            if !sim.can_place_player(&scene, pos - Vec3::Z * 8., false) {
                grounded = Some(pos);
                break 'outer;
            }
        }
    }
    sim.player_pos = grounded.or(fallback).unwrap_or_else(|| {
        println!("NO_FREE_HULL {} #{id}", original.name);
        area.center()
    });
    sim.player_vel = Vec3::ZERO;
    // This also covers maps where the volume only reacts to entity I/O.
    for input in ["Enable", "ChangeLevel"] {
        sim.io.schedule(PendingEvent {
            fire_at: 0.,
            seq: 0,
            caller: Some(id),
            activator: None,
            target: "!self".into(),
            input: input.into(),
            param: String::new(),
        });
    }
    sim.step(&mut scene, PlayerInput::default(), 1. / 60.);
    sim.take_transition(&scene)
}

fn main() -> Result<()> {
    let root = PathBuf::from(
        env::args_os()
            .nth(1)
            .context("routes DIRECTORY_WITH_BSP_FILES")?,
    );
    let mut files = BTreeMap::<String, PathBuf>::new();
    let mut incoming = BTreeMap::<String, Vec<(String, Transition)>>::new();
    let mut edges = 0;
    let mut missing = 0;
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let path = entry.path();
        if path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("bsp"))
            && entry.metadata()?.len() > 0
        {
            files.insert(key(&entry.file_name().to_string_lossy()), path);
        }
    }
    ensure!(!files.is_empty(), "No non-empty BSP files in directory");
    for (source, path) in &files {
        let scene = import::load(path, &[])?;
        let initial = Simulation::start(&scene);
        for (id, e) in scene.entities.iter().enumerate() {
            if !e
                .property("classname")
                .is_some_and(|s| s.eq_ignore_ascii_case("trigger_changelevel"))
            {
                continue;
            }
            let destination = key(e.property("map").unwrap_or_default());
            edges += 1;
            if !files.contains_key(&destination) {
                println!("MISSING {source} -> {destination}");
                missing += 1;
                continue;
            }
            match force_exit(&scene, &initial, id) {
                Some(t) if key(&t.destination) == destination => incoming
                    .entry(destination)
                    .or_default()
                    .push((source.clone(), t)),
                _ => println!("BLOCKED {source} -> {destination}"),
            }
        }
    }
    let mut placed = 0;
    let mut spawned = 0;
    let mut returned = 0;
    for (dest, list) in incoming {
        let scene = import::load(&files[&dest], &[])?;
        let initial = Simulation::start(&scene);
        for (source, t) in list {
            let mut fresh = scene.clone();
            let mut sim = initial.clone();
            let anchor = sim.arrive(&fresh, &t);
            let start = sim.player_pos;
            for _ in 0..30 {
                let input = PlayerInput {
                    yaw: sim.yaw,
                    pitch: sim.pitch,
                    ..Default::default()
                };
                sim.step(&mut fresh, input, 1. / 60.);
                ensure!(
                    sim.player_pos.is_finite(),
                    "{source} -> {dest}: invalid position"
                );
            }
            if sim.next_level.as_deref().map(key).as_ref() == Some(&source) {
                returned += 1;
                println!("RETURN {source} -> {dest}");
            }
            if anchor {
                placed += 1
            } else {
                spawned += 1
            }
            println!(
                "{} {source} -> {dest} | landmark={:?} delta_z={:.1} grounded={}",
                if anchor { "LANDMARK" } else { "SPAWN" },
                t.landmark.as_ref().map(|(name, _)| name),
                sim.player_pos.z - start.z,
                sim.grounded
            );
        }
    }
    let blocked = edges - placed - spawned - missing;
    println!(
        "{} maps | {edges} exits | {placed} landmark | {spawned} spawn | {returned} returned | {missing} missing | {blocked} blocked",
        files.len()
    );
    ensure!(
        missing + blocked + returned == 0,
        "Not all exits transferred correctly"
    );
    Ok(())
}
