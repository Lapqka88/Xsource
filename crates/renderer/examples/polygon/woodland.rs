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

// All levels share the stem, whorl angles, branch curvature and tip positions.
// Only the sampling of each cluster changes with distance.
// The dense shell uses the same centre line as the physical trunk.
// Flutes run up from the roots, then decay into smaller bark ridges.
fn fluted_trunk(
    s: &mut Scene,
    seed: u32,
    at: impl Fn(f32) -> Vec3,
    girth: impl Fn(f32) -> f32,
) -> usize {
    let mut m = Model::default();
    let mut r = Rand(seed);
    let phase = r.unit() * TAU;
    let point = |u: f32, t: f32| {
        let a = u * TAU;
        let h = t.max(0.);
        let flutes = (0.5 + 0.5 * (7. * a + 0.37 * (a * 3. + phase).sin() + h * 6.).cos()).powi(3);
        let rib = 0.033 * (a * 19. + h * 30. + phase).sin() + 0.017 * (a * 31. - h * 15.).cos();
        let k = girth(h) * (1. + flutes * 0.52 * (-h * 23.).exp() + rib);
        at(t) + Vec2::from_angle(a).extend(0.) * k
    };
    const N: u32 = 72;
    const ROWS: u32 = 58;
    for z in 0..=ROWS {
        let t = -0.022 + 1.022 * (z as f32 / ROWS as f32).powf(1.94);
        for j in 0..=N {
            let u = j as f32 / N as f32;
            let p = point(u, t);
            let across = point(u + 0.006, t) - point(u - 0.006, t);
            let up = point(u, (t + 0.002).min(1.)) - point(u, t - 0.002);
            m.vert(
                p,
                across.cross(up).normalize_or_zero(),
                vec2(u, -p.z * 0.69),
                BARK,
            );
            let i = z * (N + 1) + j;
            if z < ROWS && j < N {
                m.0.indices
                    .extend([i, i + 1, i + N + 2, i, i + N + 2, i + N + 1]);
            }
        }
    }
    for j in 0..12 {
        let u = r.unit();
        let t = r.between(0.055, 0.44);
        let n = Vec2::from_angle(u * TAU)
            .extend(r.between(-0.49, 0.38))
            .normalize();
        let p = point(u, t);
        let h = if j % 3 == 0 { 0.12 } else { 0.056 };
        m.turned(
            p - n * 0.039,
            n,
            &[(0., 0.063), (0.039, 0.048), (h, 0.023), (h + 0.003, 0.)],
            11,
            BARK,
        );
    }
    m.register(s)
}

fn pine(s: &mut Scene, seed: u32) -> (usize, usize, [usize; 3]) {
    let mut r = Rand(seed);
    let mut wood = Model::default();
    let mut crowns: [Model; 3] = std::array::from_fn(|_| Model::default());
    let lean = vec3(r.between(-1.3, 1.3), r.between(-0.88, 0.88), 0.);
    let height = r.between(16., 22.1);
    let reach = r.between(2.81, 4.32);
    let radius = r.between(0.165, 0.245);
    let start = r.between(0.28, 0.51);
    let at = |t: f32| Vec3::Z * (t * height) + lean * (t * t * 0.81 + 0.07 * (t * 8.).sin());
    let girth = |t: f32| 0.012 + radius * (1. - t).powf(0.74) + 0.085 * (-40. * t).exp();
    let levels = [0., 0.035, 0.13, 0.31, 0.53, 0.71, 0.88, 1.];
    for pair in levels.windows(2) {
        let [a, b] = [pair[0], pair[1]];
        wood.pole(
            at(a) - Vec3::Z * if a == 0. { 0.45 } else { 0.018 },
            at(b),
            girth(a),
            girth(b),
            BARK,
            8,
        );
    }
    let trunk = fluted_trunk(s, seed, at, girth);
    for i in 0..7 {
        let d = Vec2::from_angle(i as f32 * 2.39).extend(0.);
        let start = d * 0.08 + Vec3::Z * r.between(0.19, 0.52);
        let end = d * r.between(0.56, 1.26) - Vec3::Z * 0.13;
        let side = Vec3::Z.cross(d);
        let curve = |u: f32| {
            start.lerp(end, u) + side * 0.092 * (u * 5.).sin() - Vec3::Z * 0.11 * (u * 3.).sin()
        };
        for j in 0..9 {
            let u = j as f32 / 9.;
            crowns[0].pole(
                curve(u),
                curve(u + 1. / 9.),
                0.151 - 0.13 * u,
                0.14 - 0.13 * u,
                BARK,
                11,
            );
            if j == 3 || j == 5 {
                let p = curve(u);
                crowns[0].pole(
                    p,
                    p + d * 0.25 + side * if j == 3 { 0.31 } else { -0.41 } - Vec3::Z * 0.24,
                    0.064,
                    0.007,
                    BARK,
                    8,
                );
            }
        }
    }
    for i in 0..76 {
        let t = 0.084 + (i as f32 + r.between(0.02, 0.95)) * 0.012;
        let origin = at(t);
        let d = Vec2::from_angle(i as f32 * 2.39996 + r.between(-0.45, 0.45)).extend(0.);
        let y = Vec3::Z.cross(d);
        let bare = t < start || r.unit() < 0.08;
        if bare && r.unit() < 0.34 {
            continue;
        }
        let length = reach
            * (1. - t).powf(0.42)
            * r.between(0.48, 1.24)
            * if bare { r.between(0.11, 0.81) } else { 1. };
        let curl = r.between(-0.29, 0.29);
        let rise = if bare {
            r.between(-0.44, 0.13)
        } else {
            t * 0.77 - 0.44 + r.between(-0.15, 0.19)
        };
        let sag = r.between(0.036, 0.17);
        let along = |u: f32| {
            origin
                + length
                    * (d * u
                        + y * curl * u * u
                        + Vec3::Z * (u * rise - sag * (u * (TAU * 0.5)).sin()))
        };
        let girth = if bare { 0.021 } else { 0.018 + length * 0.009 };
        for (lod, crown) in crowns.iter_mut().enumerate() {
            if lod == 2 && (bare || i % 5 == 0) {
                continue;
            }
            let mut rng = Rand(seed.wrapping_add(7817 * i + 27));
            let segments = [5, 2, 0][lod];
            for j in 0..segments {
                let a = j as f32 / segments as f32;
                let b = (j + 1) as f32 / segments as f32;
                crown.pole(
                    along(a),
                    along(b),
                    girth * (1.07 - a),
                    girth * (1.07 - b),
                    BARK,
                    if lod == 0 { 5 } else { 3 },
                );
            }
            if bare {
                if lod == 0 && length > 0.63 {
                    for j in 0..5 {
                        let p = along(rng.between(0.34, 0.97));
                        let end = p
                            + (y * if j % 2 == 0 { 1. } else { -1. } + d * 0.7)
                                * rng.between(0.12, 0.52)
                            + Vec3::Z * rng.between(-0.2, 0.11);
                        crown.pole(p, end, 0.009, 0.002, BARK, 4);
                    }
                }
                continue;
            }
            let count = [11, 7, 5][lod];
            for j in 0..count {
                let u = 0.21 + 0.76 * (j as f32 + 0.4) / count as f32;
                let p = along(u);
                let lateral = y * if j % 2 == 0 { 1. } else { -1. };
                let dir = (d * rng.between(0.29, 0.84)
                    + lateral * (1.1 - u)
                    + Vec3::Z * rng.between(-0.16, 0.43))
                .normalize();
                let span = (length * 0.21 + 0.29) * rng.between(0.61, 1.12);
                let tip = p + dir * span;
                let side = Vec3::Z.cross(dir).normalize();
                if lod == 0 {
                    crown.pole(p, tip, 0.014, 0.003, BARK, 4);
                    for k in 0..7 {
                        let b = p.lerp(tip, 0.29 + 0.11 * k as f32);
                        let lateral = side * if k % 2 == 0 { 1. } else { -1. };
                        let v = (dir
                            + lateral * rng.between(0.16, 1.55)
                            + Vec3::Z * rng.between(-0.18, 1.13))
                        .normalize();
                        let w = (v.cross(lateral) + side * rng.between(-1., 1.)).normalize();
                        let a = v * rng.between(0.23, 0.49);
                        let h = w * a.length() * 0.22;
                        crown.face(
                            [b - h, b + h, b + a + h, b + a - h],
                            [
                                vec2(0.042, 0.404),
                                vec2(0.215, 0.404),
                                vec2(0.215, 0.048),
                                vec2(0.042, 0.048),
                            ],
                            NEEDLES,
                        );
                    }
                }
                let len = span * [1.11, 1.77, 3.35][lod];
                let v = (side + Vec3::Z * rng.between(-1.51, 1.51)).normalize();
                spray(crown, p, dir * len, v * len * 0.55, rng.pick(3));
            }
        }
    }
    (wood.register(s), trunk, crowns.map(|m| m.register(s)))
}

fn stone(s: &mut Scene, r: &mut Rand) -> usize {
    let mut m = Model::default();
    let profile = r.between(0.39, 0.84);
    let stretch = vec3(1., r.between(0.43, 0.85), r.between(0.27, 0.62));
    let shear = r.between(-0.49, 0.49);
    for i in 0..=7 {
        let a = i as f32 * TAU / 14.;
        for j in 0..=12 {
            let b = j as f32 * TAU / 12.;
            let n = vec3(a.sin() * b.cos(), a.sin() * b.sin(), a.cos());
            let k = 1. + 0.128 * (n.x * 5. + n.z * 4.).sin() + 0.065 * (n.y * 6. - n.x * 2.).cos();
            let block = n.signum() * n.abs().powf(profile) * stretch * k;
            let p = block + Vec3::X * shear * block.z;
            let face = n.signum() * n.abs().powf(2. - profile) / stretch;
            m.vert(
                p,
                (face - Vec3::Z * shear * face.x).normalize(),
                vec2(b * 0.35, a * 0.38),
                ROCK,
            );
            let id = i * 13 + j;
            if i < 7 && j < 12 {
                m.0.indices
                    .extend([id, id + 13, id + 14, id, id + 14, id + 1]);
            }
        }
    }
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
    let tree: Vec<_> = (0..9).map(|i| pine(s, 0x2367a6 + 397553 * i)).collect();
    let rocks: Vec<_> = (0..4).map(|_| stone(s, &mut r)).collect();
    r = Rand(891875);
    let mut sites = vec![
        (5.1, 2.71, 0.85),
        (6.2, 4.75, 1.02),
        (9.7, 4.93, 0.9),
        (7.5, -6.21, 0.96),
        (9.42, -7.42, 0.85),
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
            sites.push((x, y, r.between(0.35, 0.64)));
        }
    }
    // Young pines colonise both shoulders behind the checkpoint.
    for j in 0..90 {
        let x = r.between(57., 182.);
        let y = route(x) + if j % 2 == 0 { 1. } else { -1. } * r.between(15.8, 29.);
        if (x < 88. && y > -1.)
            || sites
                .iter()
                .any(|&(a, b, _)| (a - x).powi(2) + (b - y).powi(2) < 5.)
        {
            continue;
        }
        sites.push((x, y, r.between(0.24, 0.67)));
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
        let (a, trunk, levels) = tree[r.pick(tree.len())];
        let b = levels[lod];
        let angle = r.unit() * 360.;
        instance(s, a, "Сосна", p, angle, k, true);
        s.entities
            .last_mut()
            .unwrap()
            .properties
            .push(("xsource_lod".into(), format!("{trunk} {a} {a}")));
        instance(s, b, "Крона", p, angle, k, false);
        s.entities.last_mut().unwrap().properties.push((
            "xsource_lod".into(),
            format!("{} {} {}", levels[0], levels[1], levels[2]),
        ));
        s.entities.last_mut().unwrap().tint =
            vec3(1., r.between(0.8, 1.11), 0.91) * r.between(0.65, 1.09);
    }
    // Young foreground limbs arch over the opening. Secondary fork length
    // and angle vary along each leader. Needles follow their own final twig.
    let mut limbs = Model::default();
    for (a, b) in [
        (vec3(5.1, 2.71, 3.81), vec3(4.7, 0.65, 3.11)),
        (vec3(5.1, 2.71, 4.14), vec3(6.7, 1.05, 3.73)),
        (vec3(7.5, -6.21, 4.94), vec3(6.55, -3.81, 3.79)),
    ] {
        let d = b - a;
        let center =
            |t: f32| a + d * t + vec3(0.056 * (9. * t).sin(), 0., -0.18 * (t * TAU * 0.5).sin());
        for j in 0..15 {
            let u = j as f32 / 15.;
            limbs.pole(
                center(u),
                center(u + 1. / 15.),
                0.042 * (1.17 - u),
                0.042 * (1.11 - u),
                BARK,
                6,
            );
            let dir = vec3(
                if j % 2 == 0 { 1. } else { -1. },
                d.y * 0.31,
                r.between(-0.31, 0.33),
            );
            let base = center(u);
            let tip = base + dir * r.between(0.23, 0.63);
            limbs.pole(base, tip, 0.017, 0.004, BARK, 5);
            for k in 0..8 {
                let b = base.lerp(tip, 0.35 + 0.078 * k as f32);
                let fork = b + vec3(
                    r.between(-0.26, 0.24),
                    r.between(-0.27, 0.24),
                    r.between(-0.09, 0.27),
                );
                limbs.pole(b, fork, 0.006, 0.001, BARK, 3);
                // Pairs of tapered needles project outside the alpha-tested sprays.
                let axis = (fork - b).normalize_or_zero();
                let (u, w) = axis.any_orthonormal_pair();
                for j in 0..39 {
                    let t = j as f32 / 39.;
                    let root = b.lerp(fork, 0.37 + t * 0.63);
                    let (sn, cs) = (j as f32 * 2.39996).sin_cos();
                    let d = u * sn + w * cs;
                    let edge = (w * sn - u * cs) * 0.0016;
                    let height = 0.058 + 0.017 * (t * 33.).sin();
                    let tip = root + (axis * 0.77 + d * 0.61) * height;
                    let i = limbs.0.vertices.len() as u32;
                    for p in [root - edge, root + edge, tip] {
                        limbs.vert(p, d, Vec2::ZERO, PIN);
                    }
                    limbs.0.indices.extend([i, i + 1, i + 2]);
                }
                for _ in 0..7 {
                    let v = vec3(
                        r.between(-0.16, 0.16),
                        r.between(-0.15, 0.15),
                        r.between(0.044, 0.23),
                    );
                    let h = v.cross(Vec3::Y).normalize() * v.length() * 0.22;
                    limbs.face(
                        [fork - h, fork + h, fork + v + h, fork + v - h],
                        [
                            vec2(0.043, 0.403),
                            vec2(0.213, 0.403),
                            vec2(0.213, 0.053),
                            vec2(0.043, 0.053),
                        ],
                        NEEDLES,
                    );
                }
            }
        }
    }
    limbs.close_detail(s, "Сосновые лапы над КПП");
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
        let patch = (x * 0.87 + y * 0.47).sin() * 0.5 + (y * 0.84 - x * 0.53).cos() * 0.5;
        let scale =
            (0.68 + 0.31 * patch + 0.14 * (x * 1.95 + y * 0.49).sin()) * r.between(0.32, 1.19);
        instance(
            s,
            stalks[r.pick(stalks.len())],
            "Сухостой",
            site(x, y),
            r.unit() * 360.,
            scale,
            false,
        );
        s.entities.last_mut().unwrap().tint = vec3(1., 0.93, 0.89) * r.between(1.04, 1.66);
    }
    let shrubs = herbs(s, dir, "shrub_03", &[0, 1, 2, 3], SCRUB)?;
    let moss = herbs(s, dir, "moss_01", &[0, 1, 2, 3, 4], MOSS)?;
    for j in 0..137 {
        let x = if j < 41 {
            r.between(-2., 31.)
        } else {
            r.between(24., 174.)
        };
        let side = if j % 2 == 0 { 1. } else { -1. };
        let y =
            route(x) + side * (width(x) + 0.75 + r.unit().powi(2) * if j < 41 { 6.5 } else { 24. });
        if (35.5..57.).contains(&x) && (y > -0.5 || y < -16.) || (76.5..88.).contains(&x) {
            continue;
        }
        let size = if j < 41 {
            r.between(0.73, 1.62)
        } else {
            r.between(1.43, 3.36)
        };
        let hue = vec3(1., r.between(0.76, 1.07), r.between(0.74, 1.12)) * r.between(0.68, 1.18);
        for _ in 0..3 + r.pick(5) {
            let v = Vec2::from_angle(r.unit() * TAU) * r.between(0., 0.38) * size;
            let p = site(x + v.x, y + v.y);
            instance(
                s,
                shrubs[r.pick(4)],
                "Кустарник",
                p - Vec3::Z * 0.021,
                r.unit() * 360.,
                size * r.between(0.67, 1.31),
                false,
            );
            s.entities.last_mut().unwrap().tint = hue;
        }
    }
    for (x, y) in [
        (2.41, 1.91),
        (2.14, 1.59),
        (3.62, -3.23),
        (5.4, -3.88),
        (5.25, 2.68),
        (9.49, 4.81),
        (6.9, -4.75),
        (44., 5.96),
    ] {
        for j in 0..218 {
            let d = Vec2::from_angle(r.unit() * TAU) * r.between(0.01, 0.57);
            let p = site(x + d.x, y + d.y);
            let (id, scale) = if j < 178 {
                (moss[r.pick(moss.len())], r.between(1.1, 3.7))
            } else if j < 196 {
                (nettle[r.pick(nettle.len())], r.between(1.2, 2.37))
            } else {
                (weed[r.pick(weed.len())], r.between(0.92, 1.68))
            };
            instance(
                s,
                id,
                "Мох и травы",
                p - Vec3::Z * 0.007,
                r.unit() * 360.,
                scale,
                false,
            );
        }
    }
    for j in 0..1350 {
        let x = r.between(4., 229.);
        let y = route(x) + if j % 2 == 0 { 1. } else { -1. } * (width(x) + r.between(0.55, 32.));
        if (34.5..57.).contains(&x) || (76.5..87.).contains(&x) {
            continue;
        }
        let k = r.between(0.11, 0.71);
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
        let size = 0.11 + r.unit().powi(4) * 1.03;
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
    // Understorey patches. Mix woody, spent seed heads and arching blades
    // around a shared root, with smaller offshoots nearer the outer edge.
    let mut brush = vec![];
    for _ in 0..7 {
        let mut m = Model::default();
        for j in 0..16 {
            let a = Vec2::from_angle(j as f32 * 2.4 + r.unit() * 0.5);
            let d = a.extend(0.);
            let transverse = a.perp().extend(0.);
            let base = d * r.between(0.01, 0.14) - Vec3::Z * 0.065;
            let peak = base + Vec3::Z * r.between(0.28, 0.91) + d * r.between(0.18, 0.66);
            let mid = base.lerp(peak, 0.46) + Vec3::Z * r.between(-0.081, 0.11);
            m.pole(base, mid, 0.011, 0.006, BARK, 3);
            m.pole(mid, peak, 0.006, 0.0015, BARK, 3);
            for k in 0..5 {
                let p = mid.lerp(peak, 0.18 * k as f32);
                let side = transverse * if k % 2 == 0 { 1. } else { -1. };
                let q = p
                    + side * r.between(0.06, 0.24)
                    + d * 0.059
                    + Vec3::Z * r.between(-0.042, 0.15);
                m.pole(p, q, 0.0038, 0.0011, BARK, 3);
                let w = d * r.between(0.013, 0.044);
                let tip = q + side * 0.065 + Vec3::Z * r.between(-0.105, 0.11);
                m.face(
                    [q, q.lerp(tip, 0.4) + w, tip, q.lerp(tip, 0.56) - w],
                    [Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y].map(|v| v * 0.04 + a),
                    LITTER,
                );
            }
        }
        brush.push(m.register(s));
    }
    for i in 0..575 {
        let x = r.between(3.2, 110.);
        let side = if i % 2 == 0 { 1. } else { -1. };
        let y = route(x) + side * (width(x) + 0.4 + r.unit().powf(1.34) * 35.);
        if (34.3..57.).contains(&x) && !(-16.4..-1.).contains(&y)
            || (74.5..89.).contains(&x) && y > -6.
        {
            continue;
        }
        let size = r.between(0.36, 1.38);
        instance(
            s,
            brush[r.pick(brush.len())],
            "Сухие кусты",
            site(x, y),
            r.unit() * 360.,
            size,
            false,
        );
        s.entities.last_mut().unwrap().tint = vec3(1.32, 1.15, 0.87) * r.between(0.74, 1.43);
        for j in 0..5 {
            let offset = Vec2::from_angle(r.unit() * TAU) * r.between(0.12, 1.2);
            let p = site(x + offset.x, y + offset.y);
            let id = if j < 3 {
                stalks[r.pick(9)]
            } else {
                tufts[r.pick(6)]
            };
            instance(
                s,
                id,
                "Подлесок",
                p,
                r.unit() * 360.,
                size * r.between(0.64, 1.39),
                false,
            );
            s.entities.last_mut().unwrap().tint = vec3(1.3, 1.11, 0.91);
        }
    }
    for (x, y) in [
        (43., 0.4),
        (43.7, 10.8),
        (38.6, -16.2),
        (32., -21.7),
        (27., 0.8),
    ] {
        for j in 0..48 {
            let d = Vec2::from_angle(r.unit() * TAU) * r.between(0.1, 2.4);
            let p = site(x + d.x, y + d.y);
            let k = r.between(0.04, 0.38);
            if j % 3 == 0 {
                let t = Vec2::from_angle(r.unit() * TAU).extend(0.) * k;
                fallen.pole(
                    p - Vec3::Z * 0.025,
                    p + t + Vec3::Z * (k * 0.41),
                    k * 0.41,
                    k * 0.34,
                    WALL,
                    4,
                );
            } else {
                instance(
                    s,
                    rocks[r.pick(4)],
                    "Щебень",
                    p - Vec3::Z * 0.028,
                    r.unit() * 360.,
                    k,
                    false,
                );
            }
        }
    }
    for (x, y) in [
        (2.3, 1.3),
        (2.62, 0.69),
        (4.1, 1.24),
        (5.7, -3.99),
        (6.1, -3.65),
        (7.7, 1.72),
        (5., 0.93),
    ] {
        for j in 0..34 {
            let d = Vec2::from_angle(r.unit() * TAU) * r.between(0.05, 0.59);
            let p = site(x + d.x, y + d.y);
            let (id, scale) = if j < 12 {
                (stalks[r.pick(9)], r.between(0.49, 1.13))
            } else if j < 17 {
                (brush[r.pick(7)], r.between(0.4, 0.95))
            } else {
                (weed[r.pick(weed.len())], r.between(1.11, 2.1))
            };
            instance(s, id, "Бурьян", p, r.unit() * 360., scale, false);
            s.entities.last_mut().unwrap().tint = vec3(1.27, 1.1, 0.89) * r.between(0.9, 1.46);
        }
    }
    fallen.add(s, "Валежник и бетонная крошка", false);
    // Each patch shares two meshes. Cast the same uneven clump on both
    // levels, keeping the longest blades when it covers only a few pixels.
    let mut groundcover = Vec::new();
    for _ in 0..8 {
        let mut close = Model::default();
        let mut far = Model::default();
        for j in 0..84 {
            let a = Vec2::from_angle(r.unit() * TAU);
            let d = Vec2::from_angle(r.unit() * TAU);
            let p = (a * r.between(0., 0.9)).extend(-0.09);
            let h = r.between(0.13, 0.41);
            let tip = p + d.extend(0.) * h * 0.68 + Vec3::Z * h;
            let w = d.perp().extend(0.) * r.between(0.003, 0.014);
            for (lod, m) in [&mut close, &mut far].into_iter().enumerate() {
                if lod == 1 && j % 3 != 0 {
                    continue;
                }
                let edge = w * (1. + lod as f32 * 0.78);
                let idx = m.0.vertices.len() as u32;
                for (vertex, t) in [(p - edge, 0.), (p + edge, 0.), (tip, 1.)] {
                    m.vert(
                        vertex,
                        (Vec3::Z * 0.68 - d.extend(0.)).normalize(),
                        vec2(0.856, 0.51 - 0.18 * t),
                        GRASS,
                    );
                }
                m.0.indices.extend([idx, idx + 1, idx + 2]);
            }
        }
        groundcover.push((close.register(s), far.register(s)));
    }
    for j in 0..4600 {
        let x = if j < 2900 {
            r.between(-1., 80.)
        } else {
            r.between(77., 202.)
        };
        let side = if j % 2 == 0 { 1. } else { -1. };
        let off = if x < 117. { width(x) + 0.4 } else { 0. };
        let y = route(x) + side * (off + r.unit().powf(1.63) * 40.);
        if (42.2..57.).contains(&x) && (-1.1..14.5).contains(&y)
            || (35.9..47.).contains(&x) && (-29.1..-16.6).contains(&y)
            || (76.4..88.).contains(&x) && (-5.1..7.5).contains(&y)
        {
            continue;
        }
        let size = (1. + 0.34 * (0.66 * x + 0.38 * y).sin()) * r.between(0.65, 1.52);
        let (near, far) = groundcover[r.pick(8)];
        let p = site(x, y);
        instance(
            s,
            if p.length() < 30. { near } else { far },
            "Злаки",
            p,
            r.unit() * 360.,
            size,
            false,
        );
        let e = s.entities.last_mut().unwrap();
        e.tint = vec3(1.2, 1.11, 1.04) * r.between(0.87, 1.37);
        e.properties
            .push(("xsource_lod".into(), format!("{near} {far} {far}")));
    }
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
