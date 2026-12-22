//! Report animation dependencies and resolved motions without exporting assets.
use anyhow::{Context, Result};
use std::{collections::HashSet, env, path::Path};
use xsource::import::{Content, clean};
fn dependencies(fs: &Content, key: &str, seen: &mut HashSet<String>) -> Result<()> {
    if seen.len() >= 128 || !seen.insert(key.to_owned()) {
        return Ok(());
    }
    let data = fs.read(key)?;
    let word = |i: usize| {
        data.get(i..i + 4)
            .map(|b| i32::from_le_bytes(b.try_into().unwrap()))
            .and_then(|v| usize::try_from(v).ok())
            .unwrap_or(0)
    };
    let n = word(336).min(256);
    let mut includes = vec![];
    for i in 0..n {
        let base = word(340) + i * 8;
        let name = base + word(base + 4);
        if let Some(b) = data.get(name..)
            && let Some(length) = b.iter().take(256).position(|&v| v == 0)
            && let Some(path) = clean(&String::from_utf8_lossy(&b[..length]))
            && path.ends_with(".mdl")
        {
            includes.push(path);
        }
    }
    println!(
        "{key} bones={} anim={} seq={} external={} linked={includes:?}",
        word(156),
        word(180),
        word(188),
        word(352)
    );
    for k in includes {
        if fs.exists(&k) {
            dependencies(fs, &k, seen)?;
        }
    }
    Ok(())
}
fn main() -> Result<()> {
    let mut args = env::args().skip(1);
    let root = args.next().context("rig GAME_DIR MODEL [MODEL...]")?;
    let mut fs = Content::default();
    fs.mount(Path::new(&root))?;
    let mut seen = HashSet::new();
    for model in args {
        dependencies(&fs, &model, &mut seen)?;
    }
    Ok(())
}
