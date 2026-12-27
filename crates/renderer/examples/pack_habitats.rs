//! Bake the verified local habitat meshes and their collision envelopes.
//! No network, glTF URI dereference or executable asset metadata here.
#[path = "pack_habitats/crown.rs"]
mod crown;
#[path = "pack_habitats/simplify.rs"]
mod simplify;
use anyhow::{Context, Result, ensure};
use std::{
    fs::File,
    io::{BufReader, BufWriter, Seek, SeekFrom, Write},
    path::Path,
};
use xsource::{
    Mesh, Quat, Vec3,
    wild::{
        Collection, Detail, Form, LEVELS, SCULPT,
        catalog::{CUTOUT_BIT, MODELS},
        read_collection,
    },
};

fn limits(index: usize) -> [usize; 3] {
    match index {
        67..=75 => [12500, 3200, 540],
        0 | 3..=5 | 13..=22 | 38..=46 | 51..=56 | 76 | 81 => [11500, 2300, 290],
        1 | 2 | 7 | 24..=26 | 63 => [7500, 930, 105],
        27 | 36 | 49 | 57..=61 | 66 | 80 => [4200, 840, 140],
        34 | 37 | 78 | 79 => [240, 52, 16],
        _ => [2100, 450, 72],
    }
}
fn support(vs: &[Mesh]) -> Vec<Vec3> {
    let mut pts = Vec::new();
    for x in -1..=1 {
        for y in -1..=1 {
            for z in -1..=1 {
                if x == 0 && y == 0 && z == 0 {
                    continue;
                }
                let d = Vec3::new(x as f32, y as f32, z as f32);
                let mut best = f32::NEG_INFINITY;
                let mut pt = Vec3::ZERO;
                for v in vs.iter().flat_map(|m| &m.vertices) {
                    let h = v.pos.dot(d);
                    if h > best {
                        best = h;
                        pt = v.pos;
                    }
                }
                if !pts.contains(&pt) {
                    pts.push(pt);
                }
            }
        }
    }
    pts
}

fn bounds(parts: &[Mesh]) -> (Vec3, Vec3) {
    parts
        .iter()
        .flat_map(|m| &m.vertices)
        .fold((Vec3::splat(1e6), Vec3::splat(-1e6)), |(a, b), v| {
            (a.min(v.pos), b.max(v.pos))
        })
}
fn normalise(id: usize, parts: &mut [Mesh]) -> Vec3 {
    let (a, b) = bounds(parts);
    let wood = matches!(id, 1 | 2 | 7 | 24..=26 | 63);
    if wood && (b - a).y > (b - a).x {
        let r = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
        for v in parts.iter_mut().flat_map(|m| &mut m.vertices) {
            v.pos = r * v.pos;
            v.normal = r * v.normal;
        }
    }
    let (a, b) = bounds(parts);
    let span = (b - a).max(Vec3::splat(0.0001));
    let tree = matches!(id, 67..=75);
    let mut base = ((a + b) * 0.5).truncate().extend(a.z);
    let solid = matches!(id,0..=5|7..=10|13..=22|24..=26|28|35|38..=47|52..=56|63|64|76|81);
    if tree {
        // Determine the root centre from the bottom slice, never the crown bounds.
        let mut sum = Vec3::ZERO;
        let mut n = 0.;
        for v in parts.iter().flat_map(|m| &m.vertices) {
            if v.pos.z - a.z < span.z * 0.032 {
                sum += v.pos;
                n += 1.;
            }
        }
        if n > 0. {
            base = (sum / n).truncate().extend(a.z);
        }
    }
    let scale = if tree {
        Vec3::new(1. / span.z, 1. / span.z, 1. / span.z)
    } else if solid {
        Vec3::new(2., 2., 1.) / span
    } else {
        Vec3::splat(1. / span.z.max(span.truncate().max_element() / 5.))
    };
    for v in parts.iter_mut().flat_map(|m| &mut m.vertices) {
        v.pos = (v.pos - base) * scale;
        v.normal = (v.normal / scale).try_normalize().unwrap_or(Vec3::Z);
    }
    span
}
fn process(source: usize, mut parts: Vec<Mesh>) -> Result<Form> {
    ensure!(!parts.is_empty(), "Пустой набор");
    let original_size = normalise(source, &mut parts);
    let support = if matches!(source,0..=5|7..=10|13..=22|24..=26|28|35|38..=47|52..=56|63|64|76|81)
    {
        support(&parts)
    } else {
        Vec::new()
    };
    let mut levels: [Detail; LEVELS] = Default::default();
    let budget = limits(source);
    let total: usize = parts.iter().map(|p| p.indices.len()).sum();
    for m in &parts {
        let cutout = m.vertices[0].material & CUTOUT_BIT != 0;
        let tree = matches!(source, 67..=75);
        let crown = (cutout && m.indices.len() > 12000)
            .then(|| crown::Crown::from_mesh(m))
            .flatten();
        let f = (m.indices.len() as f32 / total as f32).sqrt();
        for (i, d) in levels.iter_mut().enumerate() {
            let limit =
                ((budget[i] as f32 * f) as usize).max(if tree { [1550, 400, 80][i] } else { 8 });
            if let Some(cards) = &crown
                && (tree || m.indices.len() > limit * 5)
            {
                cards.emit(
                    d,
                    if tree {
                        [8200, 1650, 215][i]
                    } else {
                        limit / 2
                    },
                );
            } else {
                simplify::surface(m, limit, i, d);
            }
        }
    }
    for l in &levels {
        ensure!(
            !l.indices.is_empty() && l.vertices.len() <= 250000 && l.indices.len() <= 600000,
            "Нарушен бюджет уровней детализации"
        );
    }
    Ok(Form {
        source,
        original_size,
        levels,
        support,
    })
}
fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().collect();
    ensure!(
        args.len() == 3,
        "Укажите каталог glTF и имя нового файла .xveg"
    );
    let dir = Path::new(&args[1]);
    let path = Path::new(&args[2]);
    let mut out = BufWriter::new(File::create_new(path)?);
    out.write_all(SCULPT)?;
    out.write_all(&[0; 4])?;
    let mut n = 0u32;
    let mut inputs = 0usize;
    let mut count = [0usize; LEVELS];
    let mut vertices = 0;
    for (id, name) in MODELS.iter().enumerate() {
        read_collection(dir, id, |i, parts| {
            let orig: usize = parts.iter().map(|m| m.indices.len() / 3).sum();
            inputs += orig;
            let f = process(id, parts).with_context(|| format!("{name} [{i}]"))?;
            let tris = f.levels.each_ref().map(|d| d.indices.len() / 3);
            for j in 0..LEVELS {
                count[j] += tris[j];
                vertices += f.levels[j].vertices.len();
            }
            println!("{name} [{i}] {orig} -> {tris:?}, hull {}", f.support.len());
            f.write(&mut out)?;
            n += 1;
            Ok(())
        })
        .with_context(|| format!("Импорт {name}"))?;
    }
    out.seek(SeekFrom::Start(8))?;
    out.write_all(&n.to_le_bytes())?;
    out.flush()?;
    drop(out);
    println!(
        "{} моделей из {} наборов · {inputs} -> {count:?} · {vertices} вершин",
        n,
        MODELS.len()
    );
    let check = Collection::read(BufReader::new(File::open(path)?))?;
    ensure!(check.forms.len() == n as usize, "Потеряны модели");
    println!("Геометрия проверена, {} байт", path.metadata()?.len());
    Ok(())
}
