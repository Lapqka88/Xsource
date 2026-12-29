//! Exercise registered local items without opening a window or exporting game assets.
use anyhow::{Context, Result, ensure};
use std::path::PathBuf;
use xsource::{
    Vec3,
    import::{
        Content,
        workshop::{definitions, mount},
    },
    sim::{FIXED_STEP, PlayerInput, Simulation, units::to_hammer, workshop},
};
fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1).map(PathBuf::from);
    let game = args.next().context("Укажите папку игровых данных")?;
    let root = args.next().context("Укажите каталог Workshop")?;
    let json = args.next().context("Укажите файл описаний")?;
    let mut content = Content::default();
    let keys = mount(&mut content, &root)?;
    let mut items = definitions(&json, &keys)?;
    xsource::import::workshop::read_loadout(&content, &root, &keys, &mut items)?;
    let hands = items
        .values()
        .filter(|d| d.class.starts_with("gunslinger_"))
        .count();
    let pack = items
        .values()
        .filter(|d| d.class.starts_with("iwp_"))
        .collect::<Vec<_>>();
    println!(
        "IWP {} • руки {} • звуки {} • прицелы {}",
        pack.len(),
        hands,
        pack.iter().filter(|d| !d.sound.is_empty()).count(),
        pack.iter().filter(|d| d.irons.is_some()).count()
    );
    if std::env::args_os().any(|a| a == "--profiles") {
        for (key, d) in &items {
            if d.class.starts_with("iwp_") {
                println!(
                    "{key} {} {} {} {} {}",
                    d.kind, d.clip, d.damage, d.rpm, d.sound
                );
            }
        }
        return Ok(());
    }
    content.mount(&game)?;
    xsource::import::workshop::arsenal(&content, &mut items);
    if std::env::args_os().any(|a| a == "--rigs") {
        for (key, d) in &items {
            if !key.contains("launcher")
                && !key.contains("rpg")
                && !key.contains("ak103")
                && !key.contains("ak47")
                && !key.contains("hazmat")
            {
                continue;
            }
            for path in [key, &d.view] {
                if path.is_empty() {
                    continue;
                }
                let model = content.preview_model(path)?;
                for m in model.meshes.iter().skip(2) {
                    println!("{} {:?} to {:?}", path, m.bounds.min, m.bounds.max);
                    if let Some(rig) = &m.skeleton {
                        println!(
                            "bones {} links {:?}",
                            rig.bones.len(),
                            rig.attachments
                                .iter()
                                .map(|a| (&a.name, a.bone, a.bind_transform.w_axis.truncate()))
                                .collect::<Vec<_>>()
                        );
                        println!(
                            "roots {:?}",
                            rig.bones
                                .iter()
                                .filter(|b| b.parent < 0
                                    || b.name.to_ascii_lowercase().contains("hand")
                                        && !b.name.contains("Finger"))
                                .take(8)
                                .map(|b| (&b.name, b.inverse_bind.inverse().w_axis.truncate()))
                                .collect::<Vec<_>>()
                        );
                        println!(
                            "clips {:?}",
                            rig.sequences
                                .iter()
                                .filter_map(|s| {
                                    let c = rig.clips.get(s.clip_index as usize)?;
                                    Some((&s.name, c.frame_count, c.fps, c.tracks.len()))
                                })
                                .take(19)
                                .collect::<Vec<_>>()
                        );
                    }
                }
            }
        }
        return Ok(());
    }
    if std::env::args_os().any(|a| a == "--catalog") {
        let mut valid = 0;
        for key in &keys {
            match content.preview_model(key) {
                Ok(s) => {
                    valid += 1;
                    if key.contains("iwp_") || key.contains("gunslinger mod/") {
                        let mut missing = std::collections::BTreeSet::new();
                        for v in s.meshes.iter().skip(2).flat_map(|m| &m.vertices) {
                            let mat = &s.materials[v.material as usize];
                            if mat.texture.is_none() {
                                missing.insert(&mat.name);
                            }
                        }
                        if !missing.is_empty() {
                            println!("VMT {key} {missing:?}");
                        }
                        if key.ends_with("v_iwp_ak103.mdl") || key.ends_with("hand_01.mdl") {
                            for m in s.meshes.iter().skip(2) {
                                if let Some(rig) = &m.skeleton {
                                    println!(
                                        "RIG {key} {} {} {:?}",
                                        m.vertices.len(),
                                        rig.bones.len(),
                                        rig.sequences
                                            .iter()
                                            .take(26)
                                            .map(|s| &s.name)
                                            .collect::<Vec<_>>()
                                    );
                                }
                            }
                        }
                    }
                    if key.ends_with("_hlvr_npc.mdl")
                        && let Some(sk) = s.meshes.iter().find_map(|m| m.skeleton.as_ref())
                    {
                        println!(
                            "{key} • bones {} clips {} {:?}",
                            sk.bones.len(),
                            sk.sequences.len(),
                            sk.sequences
                                .iter()
                                .take(6)
                                .map(|c| &c.name)
                                .collect::<Vec<_>>()
                        );
                    }
                }
                Err(e) => println!("ERR {key} {e}"),
            }
        }
        println!("Геометрия {valid} из {}", keys.len());
        ensure!(valid == keys.len(), "Ошибки при загрузке каталога");
        return Ok(());
    }
    let mut failed = 0;
    for (key, d) in &items {
        let mut scene = match workshop::room(&mut content, key, d) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("ОШИБКА {} — {e}", d.class);
                failed += 1;
                continue;
            }
        };
        let mut sim = Simulation::start(&scene);
        if d.class.starts_with("iwp_") && !d.sound.is_empty() {
            ensure!(
                scene
                    .audio_clips
                    .get(&format!("sound/{}", d.sound))
                    .is_some_and(|clip| !clip.samples.is_empty()
                        && clip.samples.iter().all(|s| s.is_finite())),
                "Отсутствует звук {}",
                d.class
            );
        }
        let mut input = PlayerInput {
            yaw: sim.yaw,
            pitch: sim.pitch,
            ..Default::default()
        };
        let mut peak = 0f32;
        for i in 0..if d.kind == "blast" {
            420
        } else if d.kind == "actor" {
            150
        } else {
            90
        } {
            let mut cam = sim.camera(49.);
            if let Some(m) = sim.motion_states().next() {
                // Lead a moving target for a 10 m/s throw. The game itself never adjusts aim.
                let aim = m.center_m + Vec3::Z * 0.25;
                let lead = if d.kind == "melee" {
                    let t = (xsource::sim::units::to_meters(cam.pos) - aim).length() / 10.;
                    Vec3::new(1.25 * t, 0., 4.905 * t * t - 2.4 * t)
                } else {
                    Vec3::ZERO
                };
                cam.look_at(to_hammer(aim + lead));
                input.yaw = cam.yaw;
                input.pitch = cam.pitch;
            }
            input.jump = d.kind == "rotor";
            input.forward = if input.jump { 0.6 } else { 0. };
            input.primary_action =
                i == 10 && (d.kind != "melee" || key.starts_with("models/weapons/"));
            input.secondary_action = i == 10 && d.kind == "melee";
            sim.step(&mut scene, input, FIXED_STEP);
            peak = peak.max(sim.inventory.flash);
        }
        let state = sim.trial.as_ref();
        let hits = state.map_or(0, |t| t.hits);
        let held = sim.held_view(&sim.camera(49.)).is_some();
        let steps = sim.motion_states().next().map_or(0, |m| m.steps);
        let ok = match d.kind.as_str() {
            "actor" => steps >= 2,
            "rotor" => state.is_some_and(|t| t.height > 1. && t.speed > 1.),
            "heal" => held && sim.health > 35.,
            "pda" | "use" => held && hits == 0 && sim.trial.is_some(),
            "supply" => !held,
            "gun" => held && hits > 0 && peak > 0.,
            "melee" if key.starts_with("models/weapons/") => held && sim.trial.is_some(),
            "gravity" => held && hits > 0,
            "bait" => held && sim.trial.is_some(),
            "bow" | "melee" => held && hits > 0,
            "blast" => {
                held && peak > 0.
                    && scene
                        .entities
                        .iter()
                        .filter(|e| e.property("xsource_projectile").is_some())
                        .all(|e| e.hidden)
            }
            "hands" => held,
            _ => false,
        } && scene.validate().is_ok()
            && scene
                .meshes
                .iter()
                .all(|m| m.vertices.iter().all(|v| v.pos.is_finite()));
        println!(
            "{} {} • {} • шаги {steps} • попадания {hits} • здоровье {:.1} • вид {held} • звуков {}",
            if ok { "OK" } else { "ОШИБКА" },
            d.class,
            d.kind,
            sim.health,
            scene.audio_clips.len()
        );
        failed += usize::from(!ok);
    }
    println!(
        "Моделей {}, записей {}, ошибок {failed}",
        keys.len(),
        items.len()
    );
    ensure!(
        failed == 0 && !items.is_empty(),
        "Проверьте журнал испытаний"
    );
    if args
        .next()
        .is_some_and(|s| s == std::path::Path::new("--field"))
    {
        use xsource::{
            sim::units::to_meters,
            wild::{Config, Landmark},
        };
        let config = Config {
            seed: 731,
            ..Default::default()
        };
        let base = config.scene(Landmark::Field).map_err(anyhow::Error::msg)?;
        let mut kit = workshop::Kit::new(&items);
        let spawn = base.spawn().context("Нет старта")?;
        let eye = to_meters(spawn.pos);
        let npc = eye + Vec3::X * 4.;
        let world = xsource::wild::Landscape::shared(config).map_err(anyhow::Error::msg)?;
        let floor = world.at(npc.truncate()).h;
        kit.props.push((
            kit.suit.clone(),
            to_hammer(npc.with_z(floor + 0.05)),
            180.,
            true,
        ));
        kit.props.push((
            kit.tool.clone(),
            spawn.pos + to_hammer(Vec3::new(1.5, 1.5, 1.)),
            0.,
            false,
        ));
        let mut field = kit.assemble(&mut content, &items, base.clone())?;
        let mut sim = Simulation::start(&field);
        let mut mix_peak = 0i32;
        let mut clipped = 0usize;
        let mut spatial = false;
        sim.audio.external_pull = true;
        let drop = field
            .entities
            .iter()
            .position(|e| e.property("xsource_drop").is_some())
            .unwrap();
        ensure!(
            sim.body_state(drop).is_some(),
            "Предмет не включён в физику"
        );
        let initial = field.entities[drop].pos.z;
        let mut steps = 0;
        for i in 0..180 {
            let state = sim.motion_states().next().context("Нет физического NPC")?;
            steps = steps.max(state.steps);
            let mut cam = sim.camera(53.);
            cam.look_at(to_hammer(state.center_m + Vec3::Z * 0.19));
            let input = PlayerInput {
                yaw: cam.yaw,
                pitch: cam.pitch,
                primary_action: i == 80,
                ..Default::default()
            };
            sim.step(&mut field, input, FIXED_STEP);
            let mut pcm = [0i16; 1600];
            sim.audio
                .mix_stereo_i16(&field.audio_clips, cam.pos, cam.right(), 48000, &mut pcm);
            spatial |= pcm.as_chunks::<2>().0.iter().any(|p| p[0] != p[1]);
            for v in pcm {
                mix_peak = mix_peak.max(i32::from(v).abs());
                clipped += usize::from(v == i16::MIN || v == i16::MAX);
            }
        }
        println!(
            "Стерео 48 кГц • пиковый отсчёт {mix_peak} • насыщение {clipped} • разные каналы {spatial} • клипов {}",
            field.audio_clips.len()
        );
        if field
            .audio_clips
            .contains_key("sound/ambient/wind/wind1.wav")
        {
            ensure!(mix_peak > 0 && spatial, "Нет звука окружения");
        }
        let hits = sim.trial.as_ref().unwrap().hits;
        println!(
            "Поле • шагов {steps} • попаданий {hits} • падение предмета {:.2} м",
            to_meters(initial - field.entities[drop].pos.z)
        );
        ensure!(
            steps > 0 && hits > 0 && field.entities[drop].pos.z < initial,
            "Проверьте спавн и выстрел"
        );
        ensure!(sim.held_view(&sim.camera(53.)).is_some());
        sim.set_third_person(&mut field, true);
        ensure!(sim.third_person && sim.held_view(&sim.camera(53.)).is_none());
        sim.set_third_person(&mut field, false);
        kit.props.clear();
        // Validate both animation modes for every installed armed addon.
        for key in keys.iter().filter(|k| k.ends_with("_hlvr_npc.mdl")) {
            kit.props.clear();
            kit.props
                .push((key.clone(), to_hammer(npc.with_z(floor + 0.05)), 180., true));
            if let Some(prop) = keys.iter().find(|k| k.ends_with("chair_swivel_02.mdl")) {
                kit.props.push((
                    prop.clone(),
                    spawn.pos + to_hammer(Vec3::new(1.5, 1.5, 1.)),
                    0.,
                    false,
                ));
            }
            let mut field = kit.assemble(&mut content, &items, base.clone())?;
            let mut sim = Simulation::start(&field);
            let id = *sim.combat.guards.keys().next().context("Нет бойца")?;
            if let Some(i) = field
                .entities
                .iter()
                .position(|e| e.property("xsource_drop").is_some())
            {
                ensure!(sim.body_state(i).is_some(), "Нет коллайдера кресла");
            }
            for i in 0..159 {
                sim.physical_animation = !(20..104).contains(&i);
                let mut cam = sim.camera(53.);
                cam.look_at(field.entities[id].pos + Vec3::Z * 49.);
                sim.step(
                    &mut field,
                    PlayerInput {
                        pitch: cam.pitch,
                        yaw: cam.yaw,
                        aim: true,
                        primary_action: i == 83,
                        ..Default::default()
                    },
                    FIXED_STEP,
                );
                if i == 90 {
                    println!(
                        "{key} • клипы {} • выстрелы {} • капли {}",
                        sim.clip_count(),
                        sim.combat.guards[&id].shots,
                        sim.blood_count()
                    );
                    ensure!(
                        sim.clip_count() == 1
                            && sim.aim_fraction > 0.95
                            && sim.blood_count() > 0
                            && sim.combat.guards[&id].shots > 0,
                        "Нет клипа, огня или попадания"
                    );
                }
            }
            ensure!(sim.motion_states().any(|m| m.npc == Some(id)) && sim.clip_count() == 0);
            field.validate()?;
        }
        kit.props.clear();
        kit.tool = items
            .iter()
            .find(|(_, d)| d.kind == "rotor")
            .context("Нет миникоптера")?
            .0
            .clone();
        let mut field = kit.assemble(&mut content, &items, base)?;
        let mut sim = Simulation::start(&field);
        for _ in 0..135 {
            sim.step(
                &mut field,
                PlayerInput {
                    jump: true,
                    forward: 0.25,
                    ..Default::default()
                },
                FIXED_STEP,
            );
        }
        let t = sim.trial.as_ref().unwrap();
        println!(
            "Полёт • высота {:.2} м • скорость {:.2} м/с",
            t.height, t.speed
        );
        ensure!(t.height > 2. && t.speed > 1.);
    }
    Ok(())
}
