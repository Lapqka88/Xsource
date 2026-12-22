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
    for part in 0..word(232).min(128) {
        let p = word(236) + part * 16;
        for k in 0..word(p + 4).min(128) {
            let m = p + word(p + 12) + 148 * k;
            let count = word(m + 100);
            if count > 0 {
                for mi in 0..word(m + 72).min(64) {
                    let ma = m + word(m + 76) + mi * 116;
                    println!(
                        "  mesh {mi} material={} vertices={} type={} param={}",
                        word(ma),
                        word(ma + 8),
                        word(ma + 24),
                        word(ma + 28)
                    );
                }
            }
            for eye in 0..count.min(8) {
                let base = m + word(m + 104) + eye * 172;
                let float = |j| {
                    data.get(base + j..base + j + 4)
                        .map(|v| f32::from_le_bytes(v.try_into().unwrap()))
                        .unwrap_or_default()
                };
                println!(
                    "  eye {eye}/{count} model={k} part={part} bone={} tex={} offset={} r={} iris={}",
                    word(base + 4),
                    word(base + 52),
                    float(20),
                    float(24),
                    float(60)
                );
                println!(
                    "    org/up/forward {:?} {:?} {:?}",
                    [float(8), float(12), float(16)],
                    [float(28), float(32), float(36)],
                    [float(40), float(44), float(48)]
                );
            }
        }
    }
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
    if let Ok(filter) = env::var("XSOURCE_RIG_FILTER") {
        let seqs = xsource::anim::parse_mdl_sequences(&data, word(180).min(4096));
        let external = fs
            .read(&format!("{}.ani", key.trim_end_matches(".mdl")))
            .ok();
        for (i, s) in seqs
            .iter()
            .enumerate()
            .filter(|(_, s)| {
                filter
                    .split(',')
                    .any(|needle| s.name.eq_ignore_ascii_case(needle))
            })
            .take(32)
        {
            let desc = word(184) + s.clip_index as usize * 100;
            let block = word(desc + 52);
            let offset = word(desc + 56);
            let at = word(356) + block * 8;
            let first = if block == 0 {
                data.get(desc + offset..)
            } else {
                external.as_deref().and_then(|b| b.get(word(at) + offset..))
            }
            .and_then(|b| b.get(..8));
            println!(
                "  {i} {} flags={:x} clip={} frames={} flags={:x} block={block} offset={offset} external={} channels={first:?} sections={}/{}",
                s.name,
                word(word(192) + i * 212 + 12),
                s.clip_index,
                word(desc + 16),
                word(desc + 12),
                external.as_ref().map_or(0, Vec::len),
                word(desc + 80),
                word(desc + 84)
            );
            let seq = word(192) + i * 212;
            for j in 0..word(seq + 148).min(16) {
                let base = seq + word(seq + 152) + 24 * j;
                let child = word(base) & 0xffff;
                let curve: Vec<_> = (0..4)
                    .map(|k| {
                        data.get(base + 8 + 4 * k..base + 12 + 4 * k)
                            .map_or(0., |s| f32::from_le_bytes(s.try_into().unwrap()))
                    })
                    .collect();
                if let Some(c) = seqs.get(child) {
                    println!(
                        "    layer {child} {} clip={} flags={:x} seqflags={:x} frames={} curve={curve:?}",
                        c.name,
                        c.clip_index,
                        word(base + 4),
                        word(word(192) + child * 212 + 12),
                        word(word(184) + c.clip_index as usize * 100 + 16)
                    );
                }
            }
        }
    }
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
