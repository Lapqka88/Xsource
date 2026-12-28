//! Offline audit of the optional local model catalog. Exports no assets.
use xsource::{
    import::{
        Content,
        actors::{self, Group},
    },
    sim::{FIXED_STEP, PlayerInput, Simulation, motion},
};
fn main() -> anyhow::Result<()> {
    let mut fs = Content::default();
    let mut args = std::env::args_os().skip(1);
    let root = args
        .next()
        .ok_or_else(|| anyhow::anyhow!("Укажите каталог игры"))?;
    let workshop = args.next();
    let models = workshop
        .as_deref()
        .map(|dir| xsource::import::workshop::mount(&mut fs, std::path::Path::new(dir)))
        .transpose()?;
    fs.mount(std::path::Path::new(&root))?;
    let all = models.unwrap_or_else(|| actors::catalog(&fs));
    let mut passed = 0;
    let mut active = 0;
    let mut failures = 0;
    for key in &all {
        if workshop.is_none() && actors::group(key) == Group::Other {
            continue;
        }
        let mut scene = match fs
            .preview_model(key)
            .and_then(|s| motion::model_room(s, false))
        {
            Ok(scene) => scene,
            Err(e) => {
                eprintln!("{key} — {e}");
                failures += 1;
                continue;
            }
        };
        let mut sim = Simulation::start(&scene);
        let physical = sim.motion_states().any(|a| a.npc.is_some());
        for _ in 0..if physical { 90 } else { 3 } {
            sim.step(
                &mut scene,
                PlayerInput {
                    yaw: sim.yaw,
                    pitch: sim.pitch,
                    ..Default::default()
                },
                FIXED_STEP,
            );
        }
        let steps = sim.motion_states().next().map_or(0, |s| s.steps);
        if physical && steps < 2
            || scene
                .meshes
                .iter()
                .any(|m| m.vertices.iter().any(|v| !v.pos.is_finite()))
        {
            eprintln!("{key} — сбой шага или деформации");
            failures += 1;
            continue;
        }
        passed += 1;
        active += usize::from(physical);
        println!("{}  {key}", if physical { "Шаг" } else { "Обзор" });
    }
    println!(
        "Моделей в каталоге {}, проверено {passed}, ходьба {active}, осмотр {}, ошибок {failures}",
        all.len(),
        passed - active
    );
    anyhow::ensure!(
        failures == 0 && passed > 0,
        "Проверьте состав локальных ресурсов"
    );
    Ok(())
}
