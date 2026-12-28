//! Repeatable headless measurement of the actual skinned NPC, including contacts.
use xsource::{
    Vec3,
    sim::{
        FIXED_STEP, PlayerInput, Simulation, TICK_HZ,
        motion::{self, Phase},
    },
};

fn main() -> Result<(), String> {
    let cases: Vec<_> = std::env::args().skip(1).collect();
    if cases.first().is_some_and(|s| s == "--map") {
        return map(&cases[1..]);
    }
    if cases.is_empty() {
        for case in ["walk", "run", "stop", "fall"] {
            measure(case)?;
        }
    } else {
        for case in cases {
            measure(&case)?;
        }
    }
    Ok(())
}

fn measure(case: &str) -> Result<(), String> {
    let mut scene = motion::walk_scene();
    let mut sim = Simulation::start(&scene);
    let initial = sim.motion_states().next().unwrap();
    let mut last = initial;
    let mut distance = 0.;
    let mut single = [0; 2];
    let mut falls = 0;
    let seconds = match case {
        "walk" => 60,
        "run" => {
            sim.toggle_run();
            60
        }
        "stop" | "fall" => 10,
        _ => {
            return Err(format!(
                "Неизвестный сценарий {case}. Выберите walk, run, stop или fall."
            ));
        }
    };
    println!("\n{case} • {seconds} с");
    for i in 0..seconds * TICK_HZ {
        if i == 90 && case == "fall" {
            assert!(sim.apply_impulse(initial.npc.unwrap(), Vec3::Y * 185.));
        }
        if case == "stop" && (i == 90 || i == 210) {
            sim.toggle_walk();
        }
        let input = PlayerInput {
            yaw: sim.yaw,
            pitch: sim.pitch,
            ..Default::default()
        };
        sim.step(&mut scene, input, FIXED_STEP);
        let s = sim.motion_states().next().unwrap();
        let delta = s.center_m - last.center_m;
        distance += delta.truncate().length();
        for (j, n) in single.iter_mut().enumerate() {
            *n += u32::from(s.supported_feet[j] && !s.supported_feet[1 - j]);
        }
        if s.phase != last.phase {
            falls += u32::from(s.phase == Phase::Fallen);
            let name = match s.phase {
                Phase::Balancing => "Равновесие",
                Phase::Walking => "Ходьба",
                Phase::Fallen => "На полу",
                Phase::Staggering => "Шаг для опоры",
                Phase::Bracing => "Защита при падении",
                Phase::Recovering => "Подъём",
            };
            println!(
                "{:6.2} с  {name:<20}  z = {:.2} м   шагов {}",
                (i + 1) as f32 * FIXED_STEP,
                s.center_m.z,
                s.steps
            );
        }
        last = s;
    }
    println!(
        "Путь центра масс по горизонтали {distance:.2} м, шагов {}, падений {falls}. Опора только на левую / правую стопу {:.2} / {:.2} с.",
        last.steps,
        single[0] as f32 * FIXED_STEP,
        single[1] as f32 * FIXED_STEP
    );
    Ok(())
}

fn map(args: &[String]) -> Result<(), String> {
    let (path, dirs) = args
        .split_first()
        .ok_or("Укажите файл карты и каталоги ресурсов")?;
    let roots: Vec<_> = dirs.iter().map(std::path::PathBuf::from).collect();
    let mut scene =
        xsource::import::load(std::path::Path::new(path), &roots).map_err(|e| e.to_string())?;
    let mut sim = Simulation::start(&scene);
    let actors: Vec<_> = sim.motion_states().filter_map(|s| s.npc).collect();
    let candidate = actors
        .iter()
        .filter_map(|&id| scene.entities[id].mesh)
        .max_by_key(|&m| scene.meshes[m].skeleton.as_ref().map(|s| s.bones.len()))
        .map(|m| scene.meshes[m].clone());
    println!(
        "NPC в карте {}, подключено скелетов {}",
        sim.npcs.agents.len(),
        actors.len()
    );
    let mut seen = std::collections::HashSet::new();
    for agent in &sim.npcs.agents {
        let e = &scene.entities[agent.entity];
        if !seen.insert(e.mesh) {
            continue;
        }
        let Some(skeleton) = e.mesh.and_then(|m| scene.meshes[m].skeleton.as_ref()) else {
            continue;
        };
        println!(
            "NPC #{} • костей {} • физика {}",
            agent.entity,
            skeleton.bones.len(),
            if actors.contains(&agent.entity) {
                "да"
            } else {
                "нет"
            }
        );
    }
    for _ in 0..TICK_HZ {
        let input = PlayerInput {
            yaw: sim.yaw,
            pitch: sim.pitch,
            ..Default::default()
        };
        sim.step(&mut scene, input, FIXED_STEP);
    }
    let states: Vec<_> = sim.motion_states().filter(|s| s.npc.is_some()).collect();
    println!(
        "Через секунду активны {}, с опорой {}, в падении {}, шагов {}",
        states.len(),
        states
            .iter()
            .filter(|s| s.supported_feet.contains(&true))
            .count(),
        states
            .iter()
            .filter(|s| matches!(s.phase, Phase::Bracing | Phase::Fallen))
            .count(),
        states.iter().map(|s| s.steps).sum::<u32>()
    );
    if let Some(model) = candidate {
        // Exercise an actual imported skin even when every map actor is scripted.
        // Only a private in-memory mesh copy is used. No assets are exported.
        let mut lab = motion::walk_scene();
        let id = lab
            .entities
            .iter()
            .position(|e| e.property("xsource_walk_route").is_some())
            .unwrap();
        let mesh = lab.entities[id].mesh.unwrap();
        let mut copy = (*model).clone();
        for v in &mut copy.vertices {
            v.material = 0;
        }
        lab.meshes[mesh] = copy.into();
        let mut test = Simulation::start(&lab);
        let mut max_changed = 0;
        for i in 0..TICK_HZ * 3 {
            let input = PlayerInput {
                yaw: test.yaw,
                pitch: test.pitch,
                ..Default::default()
            };
            test.step(&mut lab, input, FIXED_STEP);
            if i % 10 == 0 {
                let current = &lab.meshes[mesh];
                if current
                    .vertices
                    .iter()
                    .any(|v| !v.pos.is_finite() || !v.normal.is_finite())
                {
                    return Err("Повреждённая вершина после переноса позы".into());
                }
                let moved = current
                    .vertices
                    .iter()
                    .zip(&model.vertices)
                    .filter(|(a, b)| a.pos.distance(b.pos) > 4.)
                    .count();
                max_changed = max_changed.max(moved);
            }
        }
        let state = test
            .motion_states()
            .next()
            .ok_or("Скелет не привязался в зале")?;
        println!(
            "На стенде за 3 с у модели из карты костей {}, шагов {}, смещённых вершин более чем на 4 HU до {} из {}.",
            model.skeleton.as_ref().unwrap().bones.len(),
            state.steps,
            max_changed,
            model.vertices.len()
        );
        if max_changed == 0 || state.steps < 5 {
            return Err("Нет движения модели".into());
        }
    }
    Ok(())
}
