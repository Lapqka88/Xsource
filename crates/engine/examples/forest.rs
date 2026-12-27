//! Reproducible, GPU-free world generator and spawn audit.
use anyhow::{Result, ensure};
use std::time::Instant;
use xsource::{
    Vec2,
    wild::{Config, Landmark, Landscape, VISITS},
};
fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let mut config = Config::default();
    let mut save = None;
    let mut start = Landmark::Forest;
    let mut weather = xsource::sim::Weather::default();
    while let Some(k) = args.next() {
        let value = args
            .next()
            .ok_or_else(|| anyhow::anyhow!("После {k} требуется значение"))?;
        match k.as_str() {
            "--seed" => config.seed = value.parse()?,
            "--span" => config.span = value.parse()?,
            "--density" => config.density = value.parse()?,
            "--relief" => config.relief = value.parse()?,
            "--save" => save = Some(value),
            "--weather" => weather = value.parse().map_err(anyhow::Error::msg)?,
            "--start" => start = value.parse().map_err(anyhow::Error::msg)?,
            _ => anyhow::bail!("Неизвестный параметр {k}"),
        }
    }
    let timer = Instant::now();
    let w = Landscape::generate(config).map_err(anyhow::Error::msg)?;
    println!(
        "seed={} span={}m side={} tiles={} trees={} seconds={:.3}",
        config.seed,
        config.span,
        w.side,
        w.tiles.len(),
        w.trees.len(),
        timer.elapsed().as_secs_f32()
    );
    let mut counts = std::collections::BTreeMap::new();
    for a in &w.grid {
        *counts.entry(a.biome()).or_insert(0_u32) += 1;
    }
    println!("{counts:?}");
    for m in VISITS {
        let (p, yaw, pitch) = config.view(m);
        let a = w.at(p.truncate());
        let mut d = 1000_f32;
        for i in w.tile_ids(p.truncate(), 36.) {
            for t in w.trees_in(i) {
                d = d.min(t.pos.truncate().distance(p.truncate()) - t.radius);
            }
            w.scatter(i, |t| {
                if t.radius > 0.15 {
                    d = d.min(t.pos.truncate().distance(p.truncate()) - t.radius)
                }
            });
        }
        println!(
            "{m:?} ({:.2}, {:.2}, {:.2}) {yaw:.1} {pitch:.1} {} canopy={:.2} dz={:.2} normal_z={:.2} clearance={d:.2}",
            p.x,
            p.y,
            p.z,
            a.biome(),
            a.canopy,
            a.h - a.water,
            w.normal(p.truncate()).z
        );
    }
    let mut dry = 0;
    for i in 0..=1024 {
        let x = (i as f32 / 1024. - 0.5) * config.span as f32;
        let s = w.at(Vec2::new(x, config.channel(x).y));
        if s.depth() < 0.01 {
            dry += 1;
        }
    }
    println!("dry_samples={dry}/1025");
    if let Some(path) = save {
        ensure!(!std::path::Path::new(&path).exists(), "Файл уже существует");
        let mut s = config.scene(start).map_err(anyhow::Error::msg)?;
        weather.apply(&mut s);
        s.save(std::path::Path::new(&path))?;
    }
    Ok(())
}
