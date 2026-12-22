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
    for note in s.notes {
        println!("{note}");
    }
    Ok(())
}
