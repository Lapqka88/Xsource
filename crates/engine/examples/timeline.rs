//! Local diagnostic. Observe map cameras, actor bindings and completion I/O
//! without executing any game code or sending frames to a display.
use anyhow::{Context, Result, ensure};
use std::{env, path::Path};
use xsource::{
    import,
    sim::{PlayerInput, Simulation},
};
fn main() -> Result<()> {
    let mut args = env::args().skip(1);
    let path = args.next().context("timeline MAP [SECONDS] [SKIP_AT]")?;
    let seconds = args
        .next()
        .as_deref()
        .unwrap_or("60")
        .parse::<usize>()?
        .min(900);
    let skip = args.next().map(|s| s.parse::<usize>()).transpose()?;
    let mut scene = import::load(Path::new(&path), &[])?;
    let mut sim = Simulation::start(&scene);
    for (idx, e) in scene.entities.iter().enumerate() {
        if let Ok(pattern) = env::var("XSOURCE_ENTITY_FILTER")
            && pattern.split(',').any(|s| {
                !s.is_empty()
                    && e.properties
                        .iter()
                        .any(|(_, v)| v.to_ascii_lowercase().contains(&s.to_ascii_lowercase()))
            })
        {
            println!(
                "ENTITY #{idx} {:?} {:?} {:?}",
                e.pos,
                scene.bounds(e),
                e.properties
            );
        }
        if matches!(
            e.property("classname"),
            Some(
                "script_intro"
                    | "point_viewcontrol"
                    | "point_teleport"
                    | "env_zoom"
                    | "func_tracktrain"
                    | "cycler_actor"
            )
        ) {
            let params = e
                .properties
                .iter()
                .filter(|(k, _)| {
                    matches!(
                        k.to_lowercase().as_str(),
                        "target"
                            | "targetattachment"
                            | "rate"
                            | "orientationtype"
                            | "height"
                            | "startspeed"
                            | "speed"
                            | "origin"
                            | "angles"
                            | "targetname"
                            | "classname"
                            | "fov"
                            | "spawnflags"
                            | "wait"
                            | "parentname"
                            | "zoomrate"
                            | "fovrate"
                            | "camera"
                    )
                })
                .collect::<Vec<_>>();
            println!("#{idx} {:?} {:?} {params:?}", e.pos, scene.bounds(e));
        }
    }
    let mut camera_ticks = 0;
    let mut last = String::new();
    for frame in 0..seconds * 60 {
        if skip.is_some_and(|s| s * 60 == frame) {
            sim.skip_cinematic(&mut scene);
        }
        let input = PlayerInput {
            yaw: sim.yaw,
            pitch: sim.pitch,
            ..Default::default()
        };
        sim.step(&mut scene, input, 1. / 60.);
        if frame == 0 {
            let mut cast = std::collections::BTreeMap::<_, (usize, usize, Vec<String>)>::new();
            let stats = sim.inspect_cast(&scene, |id, e, actor, ok| {
                if actor.is_some_and(|i| {
                    scene.entities[i].property("classname") == Some("cycler_actor")
                }) && e.kind != xsource::choreo::ChoreoEventKind::Speak
                {
                    println!(
                        "DIRECTION #{id} {:?} {:.2}..{:.2} {:?} {:?}",
                        e.kind, e.start, e.end, e.param, e.param2
                    );
                }
                let actor_name = actor.map_or_else(
                    || format!("?{}", scene.entities[id].property("target1").unwrap_or("-")),
                    |i| {
                        format!(
                            "{}#{}",
                            scene.entities[i].property("classname").unwrap_or("-"),
                            i
                        )
                    },
                );
                let line = cast.entry((e.actor.clone(), actor_name)).or_default();
                line.0 += 1;
                line.1 += usize::from(ok);
                if matches!(
                    e.kind,
                    xsource::choreo::ChoreoEventKind::Gesture
                        | xsource::choreo::ChoreoEventKind::Sequence
                ) && !ok
                    && line.2.len() < 4
                    && !line.2.contains(&e.param)
                {
                    line.2.push(e.param.clone());
                }
            });
            for ((role, actor), (count, animated, missed)) in cast {
                println!(
                    "CAST {role} {actor} {count} events {animated} motions missing={missed:?}"
                );
            }
            for (idx, e) in scene.entities.iter().enumerate() {
                if let Some(skel) = e
                    .mesh
                    .and_then(|i| scene.meshes.get(i))
                    .and_then(|m| m.skeleton.as_ref())
                {
                    let seqs = skel
                        .sequences
                        .iter()
                        .take(48)
                        .map(|s| {
                            (
                                &s.name,
                                skel.clips
                                    .get(s.clip_index as usize)
                                    .map(|c| c.tracks.len()),
                            )
                        })
                        .collect::<Vec<_>>();
                    println!(
                        "RIG #{idx} {} {:?} {seqs:?}",
                        e.property("classname").unwrap_or("-"),
                        e.property("targetname")
                    );
                }
            }
            println!("STATS {stats:?}");
        }
        let cam = sim.camera(65.);
        ensure!(
            cam.pos.is_finite() && cam.fov.is_finite() && cam.forward().is_finite(),
            "non-finite cinematic camera"
        );
        for entry in sim.io.event_log.drain(..) {
            println!("IO {entry}");
        }
        let mode = if sim.in_cutscene_camera() {
            "cut"
        } else {
            "play"
        };
        if mode == "cut" {
            camera_ticks += 1;
        }
        if mode != last || frame % 60 == 0 {
            if let Ok(key) = env::var("XSOURCE_TIMELINE_TRACK") {
                for (id, e) in scene.entities.iter().enumerate().filter(|(_, e)| {
                    e.property("targetname")
                        .is_some_and(|name| name.starts_with(&key))
                }) {
                    let progress = sim
                        .doors
                        .iter()
                        .find(|d| d.entity == id)
                        .map_or(0., |d| d.progress);
                    println!(
                        "TRACK {:.2} #{id} {} pos={:.1} yaw={:.1} travel={:.1} progress={progress:.2} visible={}",
                        sim.time, e.name, e.pos, e.angles.y, e.travel, !e.hidden
                    );
                }
            }
            if let Some((id, e)) = scene
                .entities
                .iter()
                .enumerate()
                .find(|(_, e)| e.property("classname") == Some("cycler_actor"))
            {
                if let Some(jaw) = sim.facial_control(&scene, id, "jaw_drop") {
                    let flex = |n| sim.facial_control(&scene, id, n).unwrap_or_default();
                    println!(
                        "FACE {:.2} #{id} jaw={jaw:.3} part={:.3} brow={:.3} blink={:.3}",
                        sim.time,
                        flex("left_part"),
                        flex("left_inner_raiser"),
                        flex("blink")
                    );
                }
                let points = e
                    .mesh
                    .and_then(|m| scene.meshes[m].skeleton.as_ref())
                    .map(|rig| {
                        rig.attachments
                            .iter()
                            .take(8)
                            .map(|a| {
                                (
                                    &a.name,
                                    sim.attachment(&scene, id, &a.name).map(|p| {
                                        (p.transform_point3(xsource::Vec3::ZERO) - e.pos).round()
                                    }),
                                )
                            })
                            .collect::<Vec<_>>()
                    });
                println!(
                    "ACTOR {:.2} #{id} angle={:.0} points={points:?}",
                    sim.time, e.angles
                );
            }
            if frame % 300 == 0 {
                for (i, e) in scene
                    .entities
                    .iter()
                    .enumerate()
                    .filter(|(_, e)| e.property("classname") == Some("func_tracktrain"))
                {
                    println!(
                        "TRAIN {:.1} #{} pos={:.0} angle={:.0} solid={} visible={} ",
                        sim.time, i, e.pos, e.angles, e.solid, !e.hidden
                    );
                }
            }
            println!(
                "FRAME {:.2} {mode} pos={:.0} view={:.0} yaw={:.1} pitch={:.1} fov={:.0} alpha={:.2} voices={} health={:.0}",
                sim.time,
                sim.player_pos,
                cam.pos,
                cam.yaw,
                cam.pitch,
                cam.fov,
                sim.screen_fade[3],
                sim.audio.played_count,
                sim.health
            );
            last = mode.to_owned();
        }
    }
    println!(
        "{} camera ticks of {} | final {} | next={:?}",
        camera_ticks,
        seconds * 60,
        last,
        sim.next_level
    );
    Ok(())
}
