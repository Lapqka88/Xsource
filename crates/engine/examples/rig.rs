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
    if word(260) > 0 && env::var_os("XSOURCE_RIG_FLEX").is_some() {
        println!(
            "{key} flexes={} controllers={} rules={} flags={:#x} scale={:?}",
            word(260),
            word(268),
            word(276),
            word(152),
            f32::from_bits(word(392) as u32)
        );
        for (table, stride, off, label) in [(260, 4, 0, "shapes"), (268, 20, 4, "channels")] {
            let mut names = Vec::new();
            for index in 0..word(table).min(512) {
                let at = word(table + 4) + index * stride;
                let bytes = data.get(at + word(at + off)..).unwrap_or_default();
                let len = bytes.iter().take(96).position(|&b| b == 0).unwrap_or(0);
                names.push(String::from_utf8_lossy(&bytes[..len]));
            }
            println!("  {label} {}", names.join(", "));
        }
        let mut operations = std::collections::BTreeMap::new();
        for i in 0..word(276).min(512) {
            let base = word(280) + i * 12;
            let ops = (0..word(base + 4).min(128))
                .map(|j| {
                    let p = base + word(base + 8) + j * 8;
                    *operations.entry(word(p)).or_insert(0) += 1;
                    (word(p), word(p + 4))
                })
                .collect::<Vec<_>>();
            if i < 8 {
                println!("  rule {} {ops:?}", word(base));
            }
        }
        println!("  ops {operations:?}");
    }
    for part in 0..word(232).min(128) {
        let p = word(236) + part * 16;
        for k in 0..word(p + 4).min(128) {
            let m = p + word(p + 12) + 148 * k;
            let count = word(m + 100);
            if count > 0 {
                for mi in 0..word(m + 72).min(64) {
                    let ma = m + word(m + 76) + mi * 116;
                    if mi == 0 && env::var_os("XSOURCE_RIG_FLEX").is_some() {
                        for j in 0..word(ma + 16).min(128) {
                            let at = ma + word(ma + 20) + j * 60;
                            let target = |k| {
                                data.get(at + k..at + k + 4)
                                    .map(|v| f32::from_le_bytes(v.try_into().unwrap()))
                                    .unwrap_or_default()
                            };
                            if word(at) < 16 {
                                println!(
                                    "    weight {} {:?} count={}",
                                    word(at),
                                    [target(4), target(8), target(12), target(16)],
                                    word(at + 20)
                                );
                            }
                        }
                    }
                    println!(
                        "  mesh {mi} material={} vertices={} flexes={} type={} param={}",
                        word(ma),
                        word(ma + 8),
                        word(ma + 16),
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
                if env::var_os("XSOURCE_RIG_FLEX").is_some() {
                    for j in [0, 1] {
                        println!(
                            "    lid {} {:?} {:?}",
                            word(base + 116 + 4 * j),
                            [0, 4, 8].map(|k| word(base + 68 + 12 * j + k)),
                            [0, 4, 8].map(|k| float(92 + 12 * j + k))
                        );
                    }
                }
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
