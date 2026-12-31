use super::*;
use landscape::site;

pub fn gate(s: &mut Scene) {
    let mut metal = Model::default();
    let mut mesh = Model::default();
    let mut fittings = Model::default();
    let mut r = Rand(24638);
    let posts = [(2.86, 0.758, 1.), (4.87, -3.57, -1.)];
    for (x, y, dir) in posts {
        let at = vec3(x, y, if dir > 0. { -0.018 } else { -0.16 });
        detail::hinges(&mut fittings, at, dir);
        for j in 0..10 {
            let post = at + Vec3::Y * (dir * 2.7 * j as f32);
            metal.block(post + Vec3::Z * 0.68, vec3(0.089, 0.085, 2.18), STEEL);
            let arm = if dir > 0. {
                vec3(-0.16, -0.17, 0.36)
            } else {
                vec3(-0.17, 0.33, 0.39)
            };
            let base = post + Vec3::Z * 1.72;
            metal.pole(base, base + arm, 0.054, 0.041, STEEL, 4);
            metal.bar(base + arm, base + arm + Vec3::Z * 0.004, 0.042, BLACK);
            if j == 9 {
                continue;
            }
            metal.bar(
                post + Vec3::Z * 0.88,
                post + vec3(0., dir * 2.7, 0.88),
                0.004,
                WIRE,
            );
            for z in [0.32, 1.695] {
                metal.block(
                    post + vec3(0., dir * 1.35, z),
                    vec3(0.035, 2.71, 0.037),
                    STEEL,
                );
            }
            for h in [0.17, 0.55, 0.92] {
                let mut a = base + arm * h;
                for k in 1..=15 {
                    let t = k as f32 / 15.;
                    let b =
                        base + arm * h + vec3(0., dir * 2.7 * t, -0.044 * (t * TAU * 0.5).sin());
                    mesh.bar(a, b, 0.0026, WIRE);
                    if j < 2 {
                        detail::barb(&mut fittings, a, dir);
                    }
                    let d = vec3(0.014, r.between(-0.012, 0.012), r.between(0.013, 0.026));
                    mesh.bar(a - d, a + d, 0.0026, STEEL);
                    mesh.bar(
                        a - vec3(-0.01, 0.01, 0.01),
                        a + vec3(-0.01, 0.01, 0.01),
                        0.0021,
                        WIRE,
                    );
                    a = b;
                }
            }
            // The bay sags as a single sheet. Weave the two families around
            // each crossing, with a different dent near every post.
            let dent = r.between(0.57, 2.12);
            let sag = r.between(0.017, 0.095);
            for slope in [-1., 1.] {
                for k in -13..=35 {
                    let p = k as f32 * 0.106;
                    let a = 0_f32.max(-p);
                    let b = 1.04_f32.min(2.7 - p);
                    if a >= b {
                        continue;
                    }
                    let point = |u: f32| {
                        let v = p + u;
                        let z = 1.006 + slope * (1.312 * u - 0.683);
                        let weight = (v * TAU / 5.4).sin();
                        let damage = (-((v - dent).powi(2) * 6. + (z - 0.58).powi(2) * 7.)).exp();
                        let wave = (v * 13. + z * 7.).sin();
                        post + vec3(
                            0.003 * slope + weight * (damage * 0.097 + 0.013 * wave),
                            dir * (v + weight * 0.015 * wave),
                            z - sag * weight + 0.023 * wave * weight,
                        )
                    };
                    let count = if j < 2 { 12 } else { 4 };
                    let mut last = point(a);
                    for i in 1..=count {
                        let next = point(a + (b - a) * i as f32 / count as f32);
                        mesh.pole(
                            last,
                            next,
                            0.00245,
                            0.00245,
                            if k % 4 == 0 { WIRE } else { STEEL },
                            3,
                        );
                        last = next;
                    }
                }
            }
        }
        let hinge = at + vec3(-0.032, -dir * 0.054, 0.);
        for z in [0.23, 1.48] {
            metal.bar(
                hinge + Vec3::Z * z,
                hinge + Vec3::Z * (z + 0.14),
                0.047,
                STEEL,
            );
            metal.block(
                hinge + vec3(0.025, dir * 0.14, z + 0.06),
                vec3(0.03, 0.29, 0.087),
                STEEL,
            );
        }
    }
    for (x, y, dir) in posts {
        let side = vec3(
            x - 0.018,
            y + dir * 0.178,
            if dir > 0. { 0. } else { -0.21 },
        );
        metal.block(side + Vec3::Z, vec3(0.032, 0.038, 1.51), STEEL);
        for z in [0.28, 1.45] {
            let collar = side + Vec3::Z * z;
            metal.bar(
                collar - Vec3::Y * 0.09,
                collar + Vec3::Y * 0.088,
                0.018,
                STEEL,
            );
            metal.bar(
                collar - Vec3::Z * 0.049,
                collar + Vec3::Z * 0.093,
                0.031,
                STEEL,
            );
        }
    }
    let p = vec3(2.725, 1.49, 1.14);
    let u = vec3(0.094, -0.785, 0.021);
    let v = vec3(0.024, -0.011, 0.936);
    let a = p - (u + v) * 0.5;
    mesh.face(
        [a, a + u, a + u + v, a + v],
        [Vec2::Y, Vec2::ONE, Vec2::X, Vec2::ZERO],
        SIGN,
    );
    mesh.face(
        [a, a + u, a + u + v, a + v].map(|p| p + Vec3::X * 0.006),
        [Vec2::Y, Vec2::ONE, Vec2::X, Vec2::ZERO],
        STEEL,
    );
    for t in [0.045, 0.955] {
        for z in [0.04, 0.96] {
            let center = a + t * u + z * v;
            fittings.bolt(center - Vec3::X * 0.001, -Vec3::X, 0.013);
            fittings.pole(center, center + Vec3::X * 0.12, 0.006, 0.006, STEEL, 10);
            fittings.bolt(center + Vec3::X * 0.068, Vec3::X, 0.011);
        }
    }
    // Returned lips around the stamped plate and the strap on its back.
    for (p, d) in [(a, u), (a + u, v), (a + v, u), (a, v)] {
        fittings.pole(p, p + d, 0.005, 0.005, STEEL, 8);
    }
    for u0 in [0.045, 0.955] {
        let p = a + u * u0 + Vec3::X * 0.031;
        fittings.block(p + v * 0.5, vec3(0.019, 0.038, 0.91), STEEL);
    }
    fittings.close_detail(s, "Петли, стяжки и крепёж ворот");
    metal.add(s, "Контрольно-пропускной пункт", true);
    mesh.add(s, "Рабица, колючая проволока и знак", false);
}

// The chipped edge consists of two broken lips with aggregate between
// them. Reinforcement behind the breach belongs to the trim mesh.
fn shattered_sill(
    m: &mut Model,
    trim: &mut Model,
    c: Vec3,
    axis: Vec3,
    n: Vec3,
    w: f32,
    r: &mut Rand,
) {
    let gouge = r.between(-0.19, 0.19);
    let mut chips = Rand(c.x.to_bits().wrapping_add(c.y.to_bits()) ^ 0x547b);
    let mut previous = c - axis * w * 0.5 + Vec3::Z * 0.96;
    for i in 1..=42 {
        let t = i as f32 / 42. - 0.5;
        let h = 0.96 - (1. - (t - gouge).abs() * 3.17).max(0.) * r.between(0.54, 0.93);
        let point = c + axis * (w * t) + Vec3::Z * h;
        let a = previous.with_z(c.z);
        let b = point.with_z(c.z);
        let edge = n * 0.15;
        let uv = [Vec2::Y, Vec2::ONE, Vec2::X, Vec2::ZERO]
            .map(|u| vec2((i as f32 + u.x) * w / (42. * 3.6), u.y * 0.27));
        for d in [1., -1.] {
            m.face([a, b, point, previous].map(|p| p + edge * d), uv, WALL);
        }
        m.face(
            [previous - edge, point - edge, point + edge, previous + edge],
            uv,
            ROCK,
        );
        if h < 0.92 {
            let chip = point.lerp(previous, chips.unit()) + n * chips.between(-0.14, 0.14);
            trim.chip(
                chip,
                vec3(0.034, 0.043, 0.035) * chips.between(0.31, 1.52),
                ROCK,
                &mut chips,
            );
        }
        if h < 0.72 && i % 8 == 0 {
            let elbow = point + Vec3::Z * r.between(0.11, 0.29);
            trim.bar(point, elbow, 0.012, STEEL);
            trim.bar(
                elbow,
                elbow + n * r.between(0.04, 0.28) + axis * 0.09,
                0.011,
                STEEL,
            );
        }
        previous = point;
    }
    for z in [0.62, 0.82] {
        let a = c + Vec3::Z * z;
        let mid = a + axis * gouge * w - Vec3::Z * 0.052;
        trim.bar(a - axis * w * 0.49, mid, 0.014, STEEL);
        trim.bar(mid, a + axis * w * 0.49, 0.014, STEEL);
        for end in [a - axis * w * 0.49, a + axis * w * 0.49] {
            let d = (end - mid).normalize();
            for j in 1..18 {
                let t = j as f32 / 18.;
                trim.turned(
                    mid.lerp(end, t),
                    d,
                    &[(0., 0.013), (0.003, 0.017), (0.007, 0.013)],
                    7,
                    STEEL,
                );
            }
        }
    }
}

// Broken panes are separate from walkable walls. Window bays are openings,
// including on the side wall and at the back of the communications building.
fn building(s: &mut Scene, at: Vec3, bays: i32, floors: i32) {
    let mut m = Model::default();
    let mut trim = Model::default();
    let mut rng = Rand(12345 + bays as u32);
    let mut hardware = Model::default();
    let w = bays as f32 * 3.35;
    let depth = 8.;
    let h = floors as f32 * 3.36;
    let center = at + vec3(depth / 2., 0., 0.);
    m.block(center - Vec3::Z * 1.73, vec3(depth, w, 3.46), WALL);
    for f in 0..floors {
        let z = f as f32 * 3.36;
        let ceiling = center + Vec3::Z * (z + 3.26);
        m.block(ceiling, vec3(depth + 0.38, w + 0.38, 0.2), WALL);
        for side in 0..4 {
            let axis = if side % 2 == 0 { Vec3::Y } else { Vec3::X };
            let n = [-Vec3::X, -Vec3::Y, Vec3::X, Vec3::Y][side];
            let across = if side % 2 == 0 { bays } else { 2 };
            let span = if side % 2 == 0 { w } else { depth };
            let step = span / across as f32;
            let base =
                center + n * (if side % 2 == 0 { depth } else { w } * 0.5 - 0.15) + Vec3::Z * z;
            let wall = |p: Vec3, size: f32, height: f32| {
                (p, axis * size + Vec3::Z * height + n.abs() * 0.30)
            };
            for k in 0..=across {
                let p = base + axis * (k as f32 * step - span * 0.5);
                let (a, b) = wall(p, 0.75, 3.2);
                m.block(a + Vec3::Z * 1.6, b, WALL);
                let streak = p + n * 0.154;
                for _ in 0..6 {
                    let l = rng.between(0.25, 2.6);
                    trim.rect(
                        streak + axis * rng.between(-0.3, 0.3) + Vec3::Z * 3.15,
                        axis * rng.between(0.012, 0.066),
                        -Vec3::Z * l,
                        PAINT,
                    );
                }
                if k == across {
                    continue;
                }
                let c = p + axis * (step * 0.5);
                let door =
                    side == 0 && k == if floors == 1 { across - 1 } else { across / 2 } && f == 0;
                let (a, b) = wall(c, step - 0.75, 0.61);
                m.block(a + Vec3::Z * 2.855, b, WALL);
                if door {
                    // Corrugated awning, rusted stays and exposed door frame.
                    let canopy = c + Vec3::Z * 2.7 + n * 0.68;
                    trim.block(canopy, vec3(1.34, 2.7, 0.07), STEEL);
                    for i in -9..=9 {
                        trim.block(
                            canopy + axis * (i as f32 * 0.14) + Vec3::Z * 0.051,
                            vec3(1.39, 0.054, 0.043),
                            STEEL,
                        );
                    }
                    for edge in [-1., 1.] {
                        let outer = c + axis * (1.12 * edge) + n * 0.17;
                        trim.bar(
                            outer + Vec3::Z * 1.97,
                            outer + n * 0.93 + Vec3::Z * 2.67,
                            0.029,
                            STEEL,
                        );
                        trim.block(
                            c + axis * (0.902 * edge) + n * 0.16 + Vec3::Z * 1.26,
                            vec3(0.13, 0.106, 2.52),
                            STEEL,
                        );
                    }
                    let wide = step - 0.75;
                    for sign in [-1., 1.] {
                        let (a, b) = wall(c + axis * (wide * 0.5 - 0.215) * sign, 0.43, 2.55);
                        m.block(a + Vec3::Z * 1.275, b, WALL);
                    }
                    for step in 0..5 {
                        let p = c + n * (0.32 + step as f32 * 0.31)
                            - Vec3::Z * (0.056 + step as f32 * 0.12);
                        m.block(p, vec3(0.34, 2.23, 0.13), WALL);
                    }
                    continue;
                }
                let wrecked = (k + f + side as i32) % 3 == 0;
                if wrecked {
                    shattered_sill(&mut m, &mut trim, c, axis, n, step - 0.75, &mut rng);
                } else {
                    let (a, b) = wall(c, step - 0.75, 0.96);
                    m.block(a + Vec3::Z * 0.48, b, WALL);
                    trim.block(
                        c + n * 0.13 + Vec3::Z * 0.943,
                        axis * (step - 0.65) + n.abs() * 0.31 + Vec3::Z * 0.08,
                        PAINT,
                    );
                }
                for edge in [-0.5, 0., 0.5] {
                    if wrecked && edge == 0. {
                        continue;
                    }
                    let p = c + axis * (step - 0.78) * edge;
                    trim.block(
                        p + Vec3::Z * 1.76,
                        Vec3::splat(0.078) + Vec3::Z * 1.52,
                        PAINT,
                    );
                }
                trim.block(
                    c + Vec3::Z * 2.08,
                    axis * (step - 0.77) + Vec3::splat(0.064),
                    PAINT,
                );
                // Return channels, a folded metal drip edge and anchor heads.
                for side in [-1., 1.] {
                    let jamb = c + axis * (step - 0.78) * 0.5 * side;
                    for sign in [-1., 1.] {
                        hardware.block(
                            jamb + n * sign * 0.065 + Vec3::Z * 1.76,
                            axis.abs() * 0.10 + n.abs() * 0.021 + Vec3::Z * 1.59,
                            STEEL,
                        );
                    }
                    for z in [1.09, 1.77, 2.4] {
                        hardware.bolt(jamb + n * 0.076 + Vec3::Z * z, n, 0.016);
                    }
                }
                if !wrecked {
                    let sill = c + n * 0.296 + Vec3::Z * 0.954;
                    hardware.block(
                        sill,
                        axis.abs() * (step - 0.63) + n.abs() * 0.02 + Vec3::Z * 0.079,
                        STEEL,
                    );
                    hardware.block(
                        sill - Vec3::Z * 0.047 + n * 0.012,
                        axis.abs() * (step - 0.63) + n.abs() * 0.037 + Vec3::Z * 0.016,
                        WIRE,
                    );
                    for j in -2..=2 {
                        let a = c + axis * (step - 0.78) * (j as f32 * 0.18) + n * 0.051;
                        trim.block(
                            a + Vec3::Z * 1.76,
                            Vec3::splat(0.029) + Vec3::Z * 1.56,
                            STEEL,
                        );
                    }
                    trim.block(
                        c + n * 0.05 + Vec3::Z * 1.39,
                        axis * (step - 0.76) + Vec3::splat(0.039),
                        STEEL,
                    );
                }
                for b in [-1., 1.] {
                    if rng.unit() > 0.33 {
                        let p = c + axis * ((step - 0.8) * 0.25 * b) + Vec3::Z * 2.31;
                        let edge = axis * (0.24 * (step - 0.8));
                        let z = Vec3::Z * 0.22;
                        let bottom = p + z * rng.between(-1., 0.35);
                        trim.face(
                            [
                                p - edge + z,
                                p + edge + z,
                                bottom + edge,
                                bottom - edge + z * rng.between(-0.15, 0.62),
                            ],
                            [Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y],
                            GLASS,
                        );
                    }
                }
            }
            let cap = base + n * 0.26 + Vec3::Z * 3.37;
            trim.block(
                cap,
                axis * (span + 0.58) + n.abs() * 0.28 + Vec3::Z * 0.13,
                STEEL,
            );
        }
    }
    for level in 0..floors {
        let at = center + Vec3::Z * (level as f32 * 3.36 + 1.6);
        for side in [-1., 1.] {
            m.block(
                at + Vec3::Y * side * (w * 0.5 - 1.3),
                vec3(depth - 1., 0.15, 3.06),
                WALL,
            );
        }
        m.block(at + Vec3::X * 2.7, vec3(0.14, w - 1., 3.06), WALL);
        trim.block(
            at + Vec3::Z * 1.52,
            vec3(depth - 0.65, w - 0.6, 0.03),
            BLACK,
        );
        if level > 0 {
            trim.block(
                at - Vec3::Z * 1.42,
                vec3(depth - 0.67, w - 0.6, 0.04),
                BLACK,
            );
        }
    }
    if floors > 1 {
        let base = center + Vec3::X * 1.8;
        m.block(base + Vec3::Z * 1.54, vec3(0.27, w - 1.6, 3.08), WALL);
        m.block(base + Vec3::Z * 4.88, vec3(0.25, w - 1.6, 3.04), BLACK);
        dish(&mut trim, center + Vec3::Z * h - Vec3::Y * 2.08);
        // Stripped relay cabinets against the back wall, and a workbench.
        for j in 0..4 {
            let cabinet = center + vec3(1.26, j as f32 * 0.78 - 1.25, 0.);
            m.block(cabinet + Vec3::Z * 0.99, vec3(0.61, 0.72, 1.98), STEEL);
            let front = cabinet - Vec3::X * 0.321;
            for k in 0..8 {
                let face = front + Vec3::Z * (0.23 + 0.222 * k as f32);
                trim.block(face, vec3(0.046, 0.64, 0.19), PAINT);
                for i in -2..=2 {
                    let pin = face + Vec3::Y * (0.093 * i as f32) - Vec3::X * 0.03;
                    trim.bar(pin, pin - Vec3::X * 0.04, 0.022, BLACK);
                    trim.block(pin + Vec3::Z * 0.051, vec3(0.006, 0.054, 0.011), STEEL);
                }
            }
        }
        let bench = at + vec3(1.04, -2.72, 0.);
        m.block(bench + Vec3::Z * 0.81, vec3(0.86, 1.47, 0.08), STEEL);
        for x in [-0.32, 0.32] {
            for y in [-0.62, 0.62] {
                let p = bench + vec3(x, y, 0.);
                m.bar(p, p + Vec3::Z * 0.78, 0.042, STEEL);
            }
        }
        for y in [-1., 1.] {
            let down = at + vec3(-0.05, y * (w * 0.5 - 0.37), 0.);
            trim.bar(down, down + Vec3::Z * h, 0.083, STEEL);
            trim.bar(down, down - Vec3::X * 0.32 - Vec3::Z * 0.17, 0.083, STEEL);
        }
    }
    // A disconnected feeder cable hangs from ceramic mounts below the roof.
    if floors == 2 {
        let start = at + vec3(-0.28, -w * 0.46, h - 0.15);
        for j in 0..=3 {
            let end = start + Vec3::Y * 3. * j as f32;
            trim.bar(end + Vec3::X * 0.32, end - Vec3::X * 0.12, 0.023, STEEL);
            trim.bar(end - Vec3::Z * 0.081, end + Vec3::Z * 0.036, 0.047, PAINT);
            if j == 3 {
                break;
            }
            let point = |u: f32| {
                end + Vec3::Y * (u * 3.) - Vec3::Z * (u * (1. - u) * (0.71 + 0.33 * j as f32))
            };
            for k in 0..12 {
                let u = k as f32 / 12.;
                trim.bar(point(u), point(u + 1. / 12.), 0.012, BLACK);
            }
        }
        let top = start + Vec3::Y * 9.;
        let end = top + vec3(-0.031, 0.14, -3.04);
        trim.bar(top, end, 0.016, BLACK);
        trim.block(end + Vec3::X * 0.078, vec3(0.21, 0.31, 0.51), STEEL);
    }
    let yaw = if floors == 2 { 0.62 } else { 0.12 };
    let angle = glam::Quat::from_rotation_z(yaw);
    let pivot = to_hammer(at);
    for model in [&mut m, &mut trim, &mut hardware] {
        model.0.bounds = Default::default();
        for v in &mut model.0.vertices {
            v.pos = pivot + angle * (v.pos - pivot);
            v.normal = angle * v.normal;
            model.0.bounds.include(v.pos);
        }
    }
    // Negative lightmap X keeps the real-time material. Y stores wall
    // height in metres from the sill for the rising damp gradient.
    for v in m.0.vertices.iter_mut().chain(&mut trim.0.vertices) {
        if v.material == WALL {
            v.lm.y = -1. - (xsource::sim::units::to_meters(v.pos.z) - at.z).max(0.);
        }
    }
    m.add(
        s,
        if floors > 1 {
            "Станция связи"
        } else {
            "Караульная"
        },
        true,
    );
    trim.add(s, "Переплёты, отливы и антенна", false);
    hardware.close_detail(s, "Швеллеры, окантовки и анкеры");
}

fn dish(m: &mut Model, at: Vec3) {
    let c = at + Vec3::Z * 2.62;
    for u in [-1., 1.] {
        for v in [-1., 1.] {
            m.bar(at + vec3(u * 1.21, v * 0.93, 0.), c, 0.074, STEEL);
            m.bar(
                at + vec3(u * 1.21, v * 0.93, 0.),
                at + vec3(-u * 1.21, v * 0.93, 1.04),
                0.043,
                STEEL,
            );
        }
    }
    let d = vec3(-0.96, -0.065, 0.81).normalize();
    let (a, b) = d.any_orthonormal_pair();
    let bowl = |j: i32, t: f32| {
        let (sn, cs) = (j as f32 * TAU / 24.).sin_cos();
        c + (a * sn + b * cs) * t * 2.18 + d * t * t * 0.62
    };
    for j in 0..24 {
        m.bar(bowl(j, 0.), bowl(j, 1.), 0.024, WIRE);
        for k in 1..=5 {
            let t = k as f32 * 0.2;
            m.bar(bowl(j, t), bowl(j + 1, t), 0.016, STEEL);
            if (j * 17 + k * 13) % 11 != 0 {
                m.face(
                    [
                        bowl(j, t),
                        bowl(j + 1, t),
                        bowl(j + 1, t - 0.2),
                        bowl(j, t - 0.2),
                    ],
                    [Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y],
                    WALL,
                );
            }
        }
        if j % 6 == 0 {
            m.bar(bowl(j, 1.), c + d * 1.94, 0.023, STEEL);
        }
    }
    m.bar(c + d * 1.88, c + d * 2.2, 0.125, STEEL);
}

fn tower(s: &mut Scene, p: Vec3) {
    let mut m = Model::default();
    let h = 16.3;
    let mut fasteners = Model::default();
    let foot = |x: f32, y: f32, z: f32| p + vec3(x * (2.94 - z * 0.09), y * (2.94 - z * 0.09), z);
    for a in [-1., 1.] {
        for b in [-1., 1.] {
            m.block(foot(a, b, -1.32), vec3(1., 1., 3.5), WALL);
            m.pole(foot(a, b, 0.), foot(a, b, h), 0.225, 0.13, STEEL, 8);
            for k in 0..5 {
                let z = k as f32 * 3.26;
                let other = if a * b > 0. { (-a, b) } else { (a, -b) };
                let at = |z| foot(other.0, other.1, z);
                let node = foot(a, b, z);
                let out = vec3(a, b, 0.).normalize();
                let tangent = Vec3::Z.cross(out);
                let pad = node + out * (0.21 - z * 0.005);
                fasteners.rect(
                    pad - tangent * 0.31 - Vec3::Z * 0.29,
                    tangent * 0.62,
                    Vec3::Z * 0.58,
                    STEEL,
                );
                for dx in [-0.23, 0.23] {
                    for dz in [-0.19, 0., 0.19] {
                        fasteners.bolt(pad + tangent * dx + Vec3::Z * dz, out, 0.028);
                    }
                }
                m.bar(foot(a, b, z), at(z), 0.083, STEEL);
                m.bar(foot(a, b, z), at(z + 3.26), 0.058, STEEL);
                m.bar(foot(a, b, z + 3.26), at(z), 0.058, STEEL);
            }
        }
    }
    for a in [-1., 1.] {
        m.bar(
            p + vec3(0., a * 0.34, 0.),
            p + vec3(0., a * 0.34, h),
            0.058,
            STEEL,
        );
    }
    for j in 1..54 {
        let a = p + Vec3::Z * (j as f32 * 0.3);
        m.bar(a - Vec3::Y * 0.34, a + Vec3::Y * 0.34, 0.034, STEEL);
    }
    fasteners.close_detail(s, "Узлы крепления связей вышки");
    let base = p + Vec3::Z * h;
    m.block(base, vec3(5.25, 5.25, 0.32), STEEL);
    m.block(base + Vec3::Z * 0.9, vec3(4., 4., 1.74), WALL);
    for j in 0..4 {
        let d = [Vec3::X, Vec3::Y, -Vec3::X, -Vec3::Y][j];
        let u = Vec3::Z.cross(d);
        for k in -2..=2 {
            let at = base + d * 2. + u * (k as f32 * 0.96);
            m.block(at + Vec3::Z * 2.45, vec3(0.125, 0.125, 1.58), STEEL);
            let rail = base + d * 2.55 + u * (k as f32 * 1.26);
            m.bar(rail, rail + Vec3::Z * 1.23, 0.031, STEEL);
        }
        for z in [0.63, 1.22] {
            let q = base + Vec3::Z * z + d * 2.55;
            m.bar(q - u * 2.59, q + u * 2.59, 0.027, STEEL);
        }
        let r = base + Vec3::Z * 3.34;
        let a = r + (d - u) * 2.65;
        let b = r + (d + u) * 2.65;
        m.face(
            [a, b, r + Vec3::Z * 0.65, r + Vec3::Z * 0.65],
            [Vec2::ZERO, Vec2::X, Vec2::Y, Vec2::Y],
            STEEL,
        );
    }
    m.block(base + Vec3::Z * 3.25, vec3(5.31, 5.31, 0.21), STEEL);
    m.bar(base + Vec3::Z * 3.35, base + Vec3::Z * 5.88, 0.025, STEEL);
    m.add(s, "Дозорная вышка", true);
}

pub fn post(s: &mut Scene) {
    building(s, site(46., 4.23) + Vec3::Z * 0.22, 3, 2);
    building(s, site(37., -22.99) + Vec3::Z * 0.16, 3, 1);
    tower(s, site(53., -24.9) + Vec3::Z * 0.4);
    building(s, site(78., 1.4) + Vec3::Z * 0.44, 2, 1);
}
