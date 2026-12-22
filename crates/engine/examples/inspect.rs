use anyhow::{Context, Result};
use std::{env, path::PathBuf, time::Instant};
use xsource::{Kind, import};
fn main() -> Result<()> {
    let mut args = env::args_os().skip(1).map(PathBuf::from);
    let path = args
        .next()
        .context("inspect <map or model> [game directories...]")?;
    let roots = args.collect::<Vec<_>>();
    let t = Instant::now();
    let s = if path.is_file() {
        import::load(&path, &roots)?
    } else {
        let mut fs = import::Content::default();
        for m in &roots {
            fs.mount(m)?;
        }
        import::open(fs, &path.to_string_lossy())?
    };
    println!(
        "{}: {} entities, {} meshes, {} triangles, {:?}, camera {:?}",
        s.name,
        s.entities.len(),
        s.meshes.len(),
        s.triangles(),
        t.elapsed(),
        s.camera
    );
    println!(
        "{} spawns | {} lights | {} props | {} doors | lightmap {:?}",
        s.entities.iter().filter(|e| e.kind == Kind::Spawn).count(),
        s.entities.iter().filter(|e| e.kind == Kind::Light).count(),
        s.entities.iter().filter(|e| e.kind == Kind::Prop).count(),
        s.entities.iter().filter(|e| e.kind == Kind::Door).count(),
        s.lightmap.map(|l| (l.width, l.height))
    );
    let faces: Vec<_> = s
        .meshes
        .iter()
        .filter_map(|m| m.skeleton.as_ref()?.face.as_ref())
        .collect();
    if !faces.is_empty() {
        println!(
            "Мимика: {} моделей  •  {} форм  •  {} деформаций",
            faces.len(),
            faces.iter().map(|f| f.shapes.len()).sum::<usize>(),
            faces
                .iter()
                .flat_map(|f| &f.patches)
                .map(|p| p.deltas.len())
                .sum::<usize>()
        );
    }
    if !s.vcd_scenes.is_empty() {
        let mut events = 0;
        let mut tracks = 0;
        let mut samples = 0;
        for text in s.vcd_scenes.values() {
            if let Ok(clip) = xsource::choreo::parse_vcd(text) {
                for e in clip.events {
                    if !e.flexes.is_empty() {
                        events += 1;
                    }
                    tracks += e.flexes.len();
                    samples += e
                        .flexes
                        .iter()
                        .map(|f| f.values.len() + f.balance.len())
                        .sum::<usize>();
                }
            }
        }
        println!("Мимика VCD  •  событий {events}  •  дорожек {tracks}  •  ключей {samples}");
    }
    for note in s.notes {
        println!("{note}");
    }
    Ok(())
}
