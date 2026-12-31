use super::*;
use landscape::{radius, route, site, width};
use serde_json::Value;

fn slice<'a>(g: &Value, data: &'a [u8], index: &Value, kind: &str) -> Result<(&'a [u8], usize)> {
    let number = |x: &Value| x.as_u64().context("Нет индекса glTF").map(|v| v as usize);
    let a = &g["accessors"][number(index)?];
    let b = &g["bufferViews"][number(&a["bufferView"])?];
    let count = number(&a["count"])?;
    let stride = match (a["componentType"].as_u64(), kind) {
        (Some(5126), "VEC3") => 12,
        (Some(5126), "VEC2") => 8,
        (Some(5123), "SCALAR") => 2,
        (Some(5125), "SCALAR") => 4,
        _ => anyhow::bail!("Неизвестный тип glTF"),
    };
    ensure!(
        a["type"] == kind
            && b["buffer"] == 0
            && b["byteStride"].is_null()
            && count <= 500000
            && count * stride <= number(&b["byteLength"])?,
        "Неверное представление glTF"
    );
    let offset = |v: &Value| v["byteOffset"].as_u64().unwrap_or_default() as usize;
    ensure!(
        offset(a)
            .checked_add(count * stride)
            .context("Слишком большой диапазон")?
            <= number(&b["byteLength"])?,
        "Выход за границы представления glTF"
    );
    let start = offset(b)
        .checked_add(offset(a))
        .context("Слишком большой адрес")?;
    let buf = data
        .get(start..)
        .and_then(|b| b.get(..count * stride))
        .context("Неполный буфер glTF")?;
    Ok((buf, stride))
}

fn herbs(s: &mut Scene, dir: &Path, name: &str, ids: &[usize], mat: u32) -> Result<Vec<usize>> {
    let g: Value = serde_json::from_slice(&fs::read(dir.join(format!("{name}_4k.gltf")))?)?;
    let data = fs::read(dir.join(format!("{name}.bin")))?;
    let mut list = vec![];
    for &id in ids {
        let p = &g["meshes"][id]["primitives"][0];
        let attr = &p["attributes"];
        let pos = slice(&g, &data, &attr["POSITION"], "VEC3")?.0;
        let normal = slice(&g, &data, &attr["NORMAL"], "VEC3")?.0;
        let uv = slice(&g, &data, &attr["TEXCOORD_0"], "VEC2")?.0;
        let (ix, step) = slice(&g, &data, &p["indices"], "SCALAR")?;
        ensure!(
            pos.len() == normal.len() && pos.len() / 12 == uv.len() / 8,
            "Ошибочные вершины"
        );
        let v3 = |b: &[u8]| {
            let [x, y, z] = b
                .as_chunks::<4>()
                .0
                .first_chunk::<3>()
                .unwrap()
                .map(f32::from_le_bytes);
            vec3(x, -z, y)
        };
        let mut m = Model::default();
        for ((p, n), t) in pos
            .as_chunks::<12>()
            .0
            .iter()
            .zip(normal.as_chunks::<12>().0.iter())
            .zip(uv.as_chunks::<8>().0.iter())
        {
            let a = t.first_chunk::<4>().unwrap();
            let b = t.last_chunk::<4>().unwrap();
            m.vert(
                v3(p),
                v3(n),
                vec2(f32::from_le_bytes(*a), f32::from_le_bytes(*b)),
                mat,
            );
        }
        m.0.indices.extend(ix.chunks_exact(step).map(|p| {
            if step == 2 {
                u16::from_le_bytes(p.try_into().unwrap()) as u32
            } else {
                u32::from_le_bytes(p.try_into().unwrap())
            }
        }));
        ensure!(
            m.0.indices.len().is_multiple_of(3)
                && m.0
                    .indices
                    .iter()
                    .all(|i| (*i as usize) < m.0.vertices.len()),
            "Неверный индекс треугольника glTF"
        );
        list.push(m.register(s));
    }
    Ok(list)
}

fn spray(m: &mut Model, p: Vec3, axis: Vec3, lateral: Vec3, id: usize) {
    let (a, b, c, d) = match id % 3 {
        0 => (0.308, 0.395, 0.637, 0.767),
        1 => (0.65, 0.028, 0.94, 0.371),
        _ => (0.193, 0.045, 0.414, 0.312),
    };
    m.face(
        [
            p - lateral,
            p + lateral,
            p + lateral + axis,
            p - lateral + axis,
        ],
        [vec2(a, d), vec2(c, d), vec2(c, b), vec2(a, b)],
        PINE,
    );
}

fn pine(s: &mut Scene, r: &mut Rand, lod: usize) -> (usize, usize) {
    let mut wood = Model::default();
    let mut leaves = Model::default();
    let lean = vec3(r.between(-1.28, 1.28), r.between(-1.1, 1.1), 0.);
    let at = |t: f32| Vec3::Z * (t * 18.) + lean * t * t;
    let sections = if lod == 2 { 2 } else { 7 };
    let radius = |t: f32| 0.015 + 0.236 * (1. - t) + 0.11 * (-21. * t).exp();
    for j in 0..sections {
        let t = j as f32 / sections as f32;
        let end = (j + 1) as f32 / sections as f32;
        wood.pole(
            at(t) - Vec3::Z * if j == 0 { 0.36 } else { 0.02 },
            at(end),
            radius(t),
            radius(end),
            BARK,
            [12, 6, 4][lod],
        );
    }
    let count = [89, 56, 28][lod];
    let lower = if lod == 2 {
        0.12
    } else {
        r.between(0.22, 0.46)
    };
    for j in 0..count {
        let t = 0.075 + 0.913 * (j as f32 / count as f32);
        let d = Vec2::from_angle(j as f32 * 2.396 + r.between(-0.31, 0.31)).extend(0.);
        let y = Vec3::Z.cross(d);
        let dead = t < lower;
        if dead && (lod == 2 || r.unit() > 0.6) {
            continue;
        }
        let size = (1. - t).powf(0.57) * r.between(2.3, 4.7) * if dead { 0.57 } else { 1. };
        let base = at(t);
        let mid = base + (d * 0.52 + Vec3::Z * r.between(-0.15, 0.03)) * size;
        let tip = base + (d + Vec3::Z * (t * 0.57 - 0.31) + y * r.between(-0.16, 0.16)) * size;
        let w = if dead { 0.025 } else { 0.059 };
        if lod < 2 {
            leaves.pole(base, mid, w, w * 0.52, BARK, 5);
            leaves.pole(mid, tip, w * 0.55, 0.012, BARK, 4);
        }
        if dead {
            for _ in 0..4 {
                let b = mid.lerp(tip, r.unit());
                leaves.pole(
                    b,
                    b + y * r.between(-0.43, 0.43) + Vec3::Z * r.between(-0.28, 0.16),
                    0.012,
                    0.002,
                    BARK,
                    3,
                );
            }
            continue;
        }
        let span = [0.98, 1.39, 2.14][lod] * (size * 0.39 + 0.62);
        for k in 0..[11, 5, 3][lod] {
            let sign = if k % 2 == 0 { 1. } else { -1. };
            let t = r.between(0.08, 0.96);
            let root = if t < 0.5 {
                base.lerp(mid, t * 2.)
            } else {
                mid.lerp(tip, t * 2. - 1.)
            };
            let dir = (d * r.between(0.38, 1.12)
                + y * sign * r.between(0.08, 0.83)
                + Vec3::Z * r.between(-0.36, 0.7))
            .normalize();
            let cross = Vec3::Z.cross(dir).normalize();
            let sideways = (cross + Vec3::Z * r.between(-1.5, 1.5)).normalize();
            let length = span * r.between(0.64, 1.22);
            spray(
                &mut leaves,
                root,
                dir * length,
                sideways * length * 0.47,
                r.pick(3),
            );
        }
    }
    (wood.register(s), leaves.register(s))
}

fn stone(s: &mut Scene, r: &mut Rand) -> usize {
    let mut m = Model::default();
    for i in 0..=7 {
        let a = i as f32 * TAU / 14.;
        for j in 0..=12 {
            let b = j as f32 * TAU / 12.;
            let n = vec3(a.sin() * b.cos(), a.sin() * b.sin(), a.cos());
            let k = 1. + 0.092 * (n.x * 5. + n.z * 4.).sin() + 0.065 * (n.y * 6. - n.x * 2.).cos();
            let p = n * vec3(0.94, 0.76, 0.64) * k;
            m.vert(p, n, vec2(b * 0.35, a * 0.38), ROCK);
            let id = i * 13 + j;
            if i < 7 && j < 12 {
                m.0.indices
                    .extend([id, id + 13, id + 14, id, id + 14, id + 1]);
            }
        }
    }
    let scale = r.between(0.66, 1.14);
    for v in &mut m.0.vertices {
        v.pos.z *= scale;
    }
    m.0.bounds.min.z *= scale;
    m.0.bounds.max.z *= scale;
    m.register(s)
}

pub fn forest(s: &mut Scene, dir: &Path) -> Result<()> {
    let mut r = Rand(64346);
    let grass = herbs(
        s,
        dir,
        "grass_medium_01",
        &[0, 2, 3, 4, 5, 6, 7, 11, 12, 13, 16],
        GRASS,
    )?;
    let nettle = herbs(s, dir, "nettle_plant", &[0, 2, 3], NETTLE)?;
    let weed = herbs(s, dir, "weed_plant_02", &[1, 2, 3], WEED)?;
    let tree: Vec<_> = (0..12).map(|i| pine(s, &mut r, i / 4)).collect();
    let rocks: Vec<_> = (0..4).map(|_| stone(s, &mut r)).collect();
    let mut sites = vec![
        (4.95, 2.97, 0.96),
        (9.7, 4.93, 0.9),
        (6.6, -5.38, 0.77),
        (11.3, -9.6, 0.94),
        (15.1, 7.44, 0.95),
        (21.7, 12., 1.04),
        (23.1, -17.5, 0.8),
    ];
    for j in 0..3600 {
        let x = if j < 1000 {
            r.between(-40., 155.)
        } else {
            r.between(-146., 510.)
        };
        let y = if j < 1000 {
            r.between(-74., 74.)
        } else {
            r.between(-248., 248.)
        };
        let open = if x < 75. {
            (x.max(0.) * 0.49 + 5.).min(31.)
        } else {
            27. + 10. * (x * 0.039).sin()
        };
        if (y - route(x)).abs() < open && x < 216.
            || radius(x, y) < 84.
            || x > 193. && x < 383. && y.abs() < 114.
        {
            continue;
        }
        if sites
            .iter()
            .any(|&(a, b, _)| (x - a) * (x - a) + (y - b) * (y - b) < 10.)
        {
            continue;
        }
        sites.push((x, y, r.between(0.58, 1.16)));
    }
    for j in 0..1100 {
        let x = r.between(363., 485.);
        let y = r.between(-174., 142.);
        if j % 3 != 0 || y.abs() < 110. {
            sites.push((x, y, r.between(0.37, 0.79)));
        }
    }
    for (x, y, k) in sites {
        let p = site(x, y);
        let lod = if p.length() < 36. {
            0
        } else if p.length() < 92. {
            1
        } else {
            2
        };
        let (a, b) = tree[lod * 4 + r.pick(4)];
        let angle = r.unit() * 360.;
        instance(s, a, "Сосна", p, angle, k, true);
        instance(s, b, "Крона", p, angle, k, false);
        s.entities.last_mut().unwrap().tint =
            vec3(1., r.between(0.8, 1.11), 0.91) * r.between(0.65, 1.09);
    }
    // Dense tussocks with a low centre and a few taller seed heads. Reuse
    // real blade UVs to keep the verge consistent out to the road bend.
    let mut tufts = vec![];
    for _ in 0..6 {
        let mut m = Model::default();
        for j in 0..16 {
            let u = Vec2::from_angle(r.unit() * TAU);
            let p = (u * r.between(0.014, 0.36)).extend(-0.04);
            let h = r.between(0.088, 0.305);
            let d = u.extend(0.) * h * r.between(0.12, 0.92);
            let across = u.perp().extend(0.) * h * 0.32;
            let a = if j % 3 == 0 {
                vec2(0.197, 0.749)
            } else if j % 3 == 1 {
                vec2(0.235, 0.893)
            } else {
                vec2(0.572, 0.867)
            };
            let b = if j % 3 == 0 {
                vec2(0.448, 0.889)
            } else if j % 3 == 1 {
                vec2(0.493, 0.99)
            } else {
                vec2(0.788, 0.992)
            };
            let q = p + d + Vec3::Z * h;
            m.face(
                [p - across, p + across, q + across, q - across],
                [vec2(a.x, b.y), b, vec2(b.x, a.y), a],
                GRASS,
            );
        }
        tufts.push(m.register(s));
    }
    for j in 0..6700 {
        let x = if j < 2100 {
            r.between(-3., 29.)
        } else {
            r.between(-16., 121.)
        };
        let side = if r.unit() < 0.5 { 1. } else { -1. };
        let gap = if j < 2100 {
            r.unit() * 7.
        } else {
            r.unit() * 25.
        };
        let y = route(x) + side * (width(x) + gap + 0.12);
        if (45.4..55.).contains(&x) && (-0.8..10.4).contains(&y)
            || (36.5..46.).contains(&x) && (-29.1..-17.8).contains(&y)
        {
            continue;
        }
        let scale = (0.92 + 0.29 * (x * 0.9 + y * 0.21).cos())
            * r.between(0.32, 1.)
            * if j < 2100 { 1. } else { 1.44 };
        instance(
            s,
            tufts[r.pick(tufts.len())],
            "Сухая трава",
            site(x, y),
            r.unit() * 360.,
            scale,
            false,
        );
        s.entities.last_mut().unwrap().tint =
            vec3(1., r.between(0.94, 1.16), r.between(0.96, 1.22)) * r.between(0.78, 1.16);
    }
    for j in 0..3450 {
        let x = if j < 1530 {
            r.between(-4., 23.)
        } else {
            r.between(-15., 103.)
        };
        let side = if r.unit() < 0.5 { 1. } else { -1. };
        let gap = if j < 1530 {
            r.unit().powi(2) * 9.
        } else {
            r.unit() * 25.
        };
        let y = route(x) + side * (width(x) + gap);
        if (45.4..55.).contains(&x) && (-0.8..10.4).contains(&y)
            || (36.5..46.).contains(&x) && (-29.1..-17.8).contains(&y)
        {
            continue;
        }
        let p = site(x, y);
        let chance = r.unit();
        let k = if x > 24. {
            r.between(0.94, 1.98)
        } else {
            r.between(0.76, 1.54)
        };
        let (id, scale) = if chance < 0.085 && x < 24. {
            (nettle[r.pick(nettle.len())], k * 1.65)
        } else if chance < 0.18 {
            (weed[r.pick(weed.len())], k * 1.15)
        } else if chance < 0.23 {
            (rocks[r.pick(rocks.len())], k * r.between(0.042, 0.2))
        } else {
            (
                grass[r.pick(if x > 24. { 5 } else { grass.len() })],
                k * 1.21,
            )
        };
        instance(
            s,
            id,
            "Обочина",
            p - Vec3::Z * 0.021,
            r.unit() * 360.,
            scale,
            false,
        );
        s.entities.last_mut().unwrap().tint =
            vec3(1., r.between(0.69, 1.09), r.between(0.71, 1.17)) * r.between(0.57, 1.12);
    }
    // Slender, bent stems catch the skylight between the broader leaves.
    // The stalks on different sides of each tuft have independent lean.
    let mut stalks = vec![];
    for _ in 0..9 {
        let mut m = Model::default();
        for j in 0..57 {
            let u = Vec2::from_angle(r.unit() * TAU);
            let p = (u * r.between(0.01, 0.64)).extend(-0.066);
            let h = r.between(0.19, 0.51);
            let tip = p + Vec3::Z * h + u.extend(0.) * h * r.between(0.18, 1.22);
            let k = p.lerp(tip, 0.44) + Vec3::Z * 0.06;
            let w = u.perp().extend(0.) * r.between(0.003, 0.011);
            let start = m.0.vertices.len() as u32;
            for (pos, t) in [
                (p - w, 0.),
                (p + w, 0.),
                (k - w * 0.65, 0.53),
                (k + w * 0.65, 0.53),
                (tip, 1.),
            ] {
                m.vert(
                    pos,
                    (Vec3::Z * 0.6 - u.extend(0.)).normalize(),
                    vec2(0.856, 0.51 - t * 0.18),
                    GRASS,
                );
            }
            m.0.indices
                .extend([0, 1, 2, 2, 1, 3, 2, 3, 4].map(|i| i + start));
            if j % 9 == 0 {
                let b = tip + Vec3::Z * 0.083;
                m.pole(tip, b, 0.006, 0.001, PAINT, 3);
            }
        }
        stalks.push(m.register(s));
    }
    for j in 0..5800 {
        let x = if j < 1000 {
            r.between(-1., 18.)
        } else {
            r.between(4., 116.)
        };
        let side = if j % 2 == 0 { 1. } else { -1. };
        let y = route(x)
            + side * (width(x) - 0.07 + r.unit().powf(1.42) * if j < 1000 { 4.5 } else { 19. });
        if (44.4..55.).contains(&x) && (-0.8..11.4).contains(&y)
            || (35.5..46.).contains(&x) && (-29.1..-17.8).contains(&y)
        {
            continue;
        }
        let scale = (0.89 + 0.29 * (x * 1.95 + y * 0.49).sin()) * r.between(0.45, 1.28);
        instance(
            s,
            stalks[r.pick(stalks.len())],
            "Сухостой",
            site(x, y),
            r.unit() * 360.,
            scale,
            false,
        );
        s.entities.last_mut().unwrap().tint = vec3(1., 0.93, 0.89) * r.between(1.12, 1.75);
    }
    for j in 0..1350 {
        let x = r.between(4., 229.);
        let y = route(x) + if j % 2 == 0 { 1. } else { -1. } * (width(x) + r.between(0.55, 32.));
        if (34.5..57.).contains(&x) || (76.5..87.).contains(&x) {
            continue;
        }
        let k = r.between(0.10, 0.68);
        instance(
            s,
            rocks[r.pick(rocks.len())],
            "Валун",
            site(x, y) - Vec3::Z * k * 0.18,
            r.unit() * 360.,
            k,
            k > 0.38,
        );
    }
    // Impact ejecta, concentrated near the rim and scattered into the basin.
    for j in 0..1690 {
        let d = Vec2::from_angle(r.unit() * TAU);
        let dist = if j < 1260 {
            r.between(29., 41.)
        } else {
            r.between(3., 72.)
        };
        let p = vec2(278., -48.) + d * dist;
        if p.x < 244. && (p.y + 41.).abs() < 3. {
            continue;
        }
        let size = 0.16 + r.unit().powi(3) * 1.46;
        instance(
            s,
            rocks[r.pick(rocks.len())],
            "Обломок породы",
            site(p.x, p.y) - Vec3::Z * (size * 0.21),
            r.unit() * 360.,
            size,
            size > 0.42,
        );
        s.entities.last_mut().unwrap().tint = Vec3::splat(r.between(0.73, 1.44));
    }
    let mut fallen = Model::default();
    for _ in 0..174 {
        let x = r.between(2., 123.);
        let y = route(x) + if r.unit() < 0.5 { 1. } else { -1. } * (width(x) + r.between(1., 23.));
        if (33.5..59.).contains(&x) || (76.5..87.).contains(&x) {
            continue;
        }
        let dir = Vec2::from_angle(r.unit() * TAU) * r.between(0.32, 2.1);
        let width = r.between(0.017, 0.067);
        let a = site(x, y) + Vec3::Z * width * 0.41;
        let b = site(x + dir.x, y + dir.y) + Vec3::Z * width * 0.61;
        fallen.pole(a, b, width, width * 0.31, BARK, 5);
        for _ in 0..5 {
            let p = a.lerp(b, r.between(0.18, 0.96));
            let q = p
                + (dir * 0.21 + dir.perp() * r.between(-0.32, 0.32)).extend(r.between(0.01, 0.23));
            fallen.pole(p, q, width * 0.37, 0.004, BARK, 4);
        }
    }
    fallen.add(s, "Валежник", false);
    for _ in 0..390 {
        let x = r.between(0., 36.);
        let y = route(x) + r.between(-2.87, 2.87);
        let p = site(x, y);
        let k = if (y - route(x)).abs() > 1.95 {
            0.088
        } else {
            0.022
        };
        instance(
            s,
            rocks[r.pick(4)],
            "Щебень",
            p,
            r.unit() * 360.,
            r.between(0.012, k),
            false,
        );
    }
    Ok(())
}
