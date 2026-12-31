use super::*;
use rayon::prelude::*;

pub fn clouds(dir: &Path) -> Result<[Arc<Texture>; 6]> {
    let image = image::open(dir.join("overcast_soil_puresky_8k.hdr"))?.into_rgb32f();
    ensure!(image.dimensions() == (8192, 4096), "Нужно небо HDR 8K");
    Ok(std::array::from_fn(|face| {
        let mut pixels = vec![0; 1024 * 1024 * 4];
        pixels.par_chunks_mut(4).enumerate().for_each(|(i, rgba)| {
            let u = 2. * (i % 1024) as f32 / 1023. - 1.;
            let v = 2. * (i / 1024) as f32 / 1023. - 1.;
            let d = match face {
                0 => vec3(-u, -1., -v),
                1 => vec3(1., -u, -v),
                2 => vec3(u, 1., -v),
                3 => vec3(-1., u, -v),
                4 => vec3(v, -u, 1.),
                _ => vec3(-v, -u, -1.),
            }
            .normalize();
            let x = (0.735 - d.y.atan2(d.x) / TAU).rem_euclid(1.) * 8192.;
            let y = (0.5 - d.z.max(-0.02).asin() * 2. / TAU) * 4096.;
            let c = Vec3::from_array(image.get_pixel(x as u32 % 8192, y as u32).0);
            let light = c.dot(vec3(0.21, 0.72, 0.07));
            let density = (vec3(0.419, 0.456, 0.507) * light.powf(1.48)).max(Vec3::splat(0.062));
            let mapped = (density / (1. + density * 0.52)).powf(1. / 2.2) * 255.;
            rgba.copy_from_slice(&[mapped.x as u8, mapped.y as u8, mapped.z as u8, 255]);
        });
        Arc::new(Texture {
            width: 1024,
            height: 1024,
            pixels,
        })
    }))
}

pub fn route(x: f32) -> f32 {
    let t = (x * 0.095).clamp(0., 1.);
    -0.81 - 0.152 * x
        + t * (1.24 * ((x - 6.) * 0.164).sin() + 0.56 * (x * 0.29).cos())
        + 1.01 * (-((x - 8.31) / 2.98).powi(2)).exp()
        + 0.05 * (x * 1.1).cos()
}
pub fn width(x: f32) -> f32 {
    2.10 + 0.125 * (x * 1.05).sin()
        + 0.092 * (x * 3.77).cos()
        + 0.057 * (x * 13.21).cos()
        + 0.27 * (x * 0.28).sin()
        - 0.27 * (-((x - 9.) / 1.63).powi(2)).exp()
}
pub fn radius(x: f32, y: f32) -> f32 {
    let d = vec2(x - 278., y + 48.) * 1.07;
    let a = d.y.atan2(d.x);
    d.length() * (1. + 0.035 * (a * 9.).sin() + 0.011 * (a * 23.).cos())
}
pub fn elevation(x: f32, y: f32) -> f32 {
    let r = radius(x, y);
    let offset = (y - route(x)).abs();
    let verge = ((offset - width(x)) * 0.31).clamp(0., 1.);
    let edge = ((offset - 24.) / 44.).clamp(0., 1.);
    let grade = -0.11 * (x - 6.).clamp(0., 195.)
        - 0.022 * x.min(215.)
        - 0.65 * (-((x - 20.) / 7.6).powi(2)).exp()
        - 1.32 * (-((x - 64.) / 12.).powi(2)).exp()
        - 0.33 * (-((x - 39.) / 12.).powi(2)).exp();
    let hills = (x * 0.11 + y * 0.083).cos() * 0.32
        + (x * 0.29 - y * 0.43).cos() * 0.12
        + (x * 1.032 + y * 1.532).sin() * 0.049
        + (x * 3.12 - y * 2.85).sin() * 0.028;
    let shoulder = edge
        * (7. + 6. * (y * 0.04 + x * 0.025).sin() + 3. * (x * 0.06 - y * 0.015).sin())
        * (1. - ((x - 130.) / 125.).clamp(0., 1.));
    let ridge = 16. * ((x - 355.) / 122.).clamp(0., 1.)
        + (0.015 * x + 0.021 * y).sin() * 4. * ((x - 120.) / 190.).clamp(0., 1.);
    let rim = (2.07 - 0.068 * (278. - x).clamp(-50., 50.)) * (-((r - 43.) / 9.).powi(2)).exp();
    let radial = vec2(x - 278., y + 48.);
    let theta = radial.y.atan2(radial.x);
    let groove = theta * 33. + 1.9 * (theta * 9. + r * 0.07).cos() + 0.13 * r;
    let runnel = (0.5 + 0.5 * groove.sin()).powi(6) * (1.32 + 0.94 * (theta * 7.7).cos());
    let scars =
        (0.34 * (theta * 17.).sin() + 0.14 * (theta * 61.).cos() + 0.23 * (theta * 99.).sin()
            - runnel)
            * (-((r - 35.) / 9.).powi(2)).exp();
    let bowl = scars - 16. * (1. - (r / 42.).powi(2)).max(0.)
        + (0.26 * (x * 0.68).sin() * (y * 1.38).cos() + 0.14 * (y * 1.3 + x).cos())
            * (-((r - 42.) / 12.).powi(2)).exp();
    let apron = -8. * (-((x - 155.) / 56.).powi(2)).exp() + 3. * ((x - 194.) / 49.).clamp(0., 1.);
    let crown = (1. - (offset / 2.6).powi(2)).max(0.) * 0.042;
    let rut = -(0.008 + 0.017 * (x * 0.45).cos()) * (-((offset - 1.08) / 0.31).powi(2)).exp();
    let crumble =
        ((-5.1 * (offset - width(x)).abs()).exp()) * (0.014 * (x * 12.7 + y * 5.2).sin() - 0.028);
    // A fractured lip surrounds each depression. The displacement belongs
    // to the walkable surface and affects both contact and silhouette.
    let mut pothole = 0.;
    if (0.0..70.).contains(&x) && offset < 2.8 {
        for (u, v, rx, ry) in [
            (5.9, -0.36, 0.41, 0.28),
            (7.7, -2.14, 0.62, 0.21),
            (11.3, -1.85, 0.54, 0.41),
            (19.6, -4.27, 0.73, 0.36),
            (33.7, -6.26, 0.85, 0.52),
            (59.2, -9.6, 0.91, 0.56),
        ] {
            if (x - u).abs() > rx * 1.6 {
                continue;
            }
            let edge = vec2((x - u) / rx, (y - v) / ry).length()
                + 0.097 * (x * 25. + y * 14.).sin()
                + 0.061 * (x * 44. - y * 22.).cos();
            pothole += 0.013 * (-((edge - 1.07) * 6.).powi(2)).exp()
                - 0.055 * ((1. - edge) * 4.).clamp(0., 1.);
        }
    }
    let broken = (crown + rut + crumble + pothole + 0.005 * (x * 8.6 + y * 6.2).cos())
        * (1. - ((x - 92.) / 30.).clamp(0., 1.));
    grade
        + apron
        + verge * hills
        + shoulder
        + ridge
        + rim
        + bowl
        + 0.021 * (x * 1.34).sin()
        + broken
}
pub fn site(x: f32, y: f32) -> Vec3 {
    vec3(x, y, elevation(x, y))
}
fn grid(start: f32, segments: &[(f32, usize)]) -> Vec<f32> {
    let mut v = vec![start];
    for &(to, n) in segments {
        let from = *v.last().unwrap();
        for j in 1..=n {
            v.push(from + (to - from) * j as f32 / n as f32);
        }
    }
    v
}

pub fn valley(s: &mut Scene) {
    let xx = grid(
        -210.,
        &[
            (-16., 52),
            (-2., 62),
            (18., 400),
            (65., 392),
            (121., 224),
            (220., 75),
            (335., 200),
            (380., 32),
            (590., 45),
        ],
    );
    let yy = grid(
        -360.,
        &[
            (-42., 46),
            (-4., 76),
            (-3., 4),
            (-2.45, 4),
            (-1.95, 14),
            (1.95, 65),
            (2.45, 14),
            (3., 3),
            (4., 4),
            (42., 76),
            (360., 46),
        ],
    );
    let mut mesh = Model::default();
    // Share vertices along strips except at material boundaries. Only
    // two rows of indices need to be kept as the grid advances.
    let mut rows = vec![vec![(u32::MAX, 0); yy.len()]; 2];
    for x in xx.windows(2) {
        rows.swap(0, 1);
        rows[1].fill((u32::MAX, 0));
        for (column, y) in yy.windows(2).enumerate() {
            let path = x[0] < 121.;
            let mat = if path && y[0] >= -2.45 && y[1] <= 2.45 {
                ROAD
            } else if path && y[0] >= -3. && y[1] <= 3. {
                if y[0].abs() < 2.86 && y[1].abs() < 2.86 {
                    MUD
                } else {
                    GRIT
                }
            } else if radius(x[0], route(x[0]) + y[0]) < 50. {
                ROCK
            } else if radius(x[0], route(x[0]) + y[0]) < 64. + 3.4 * (x[0] * 0.55).sin() {
                GRIT
            } else if y[0].abs() < 22. || x[0] > 130. {
                FIELD
            } else {
                LITTER
            };
            let scale = match mat {
                ROAD => 5.3,
                GRIT => 1.35,
                MUD => 1.48,
                FIELD => 3.5,
                ROCK => 3.7,
                _ => 2.8,
            };
            let mut corners = [0; 4];
            for (slot, (a, b)) in corners.iter_mut().zip([(0, 0), (1, 0), (1, 1), (0, 1)]) {
                let cell = &mut rows[a][column + b];
                if cell.0 == mat {
                    *slot = cell.1;
                    continue;
                }
                *slot = mesh.0.vertices.len() as u32;
                *cell = (mat, *slot);
                let u = x[a];
                let lateral = y[b];
                let warp = if lateral.abs() <= 2.45 {
                    lateral / 2.45
                } else {
                    lateral.signum() * (1. - (lateral.abs() - 2.45) / 3.).max(0.)
                };
                let v = route(u) + lateral + warp * (width(u) - 2.45);
                let p = site(u, v);
                let h = if mat == ROAD && u < 65. { 0.036 } else { 0.12 };
                let n = vec3(
                    elevation(u - h, v) - elevation(u + h, v),
                    elevation(u, v - h) - elevation(u, v + h),
                    2. * h,
                )
                .normalize();
                mesh.vert(
                    p,
                    n,
                    (vec2(p.x, -p.y)
                        + if mat == ROAD {
                            Vec2::ZERO
                        } else {
                            vec2(
                                (p.x * 0.31 + p.y * 0.14).sin(),
                                (p.y * 0.49 - p.x * 0.14).cos(),
                            ) * 0.59
                        })
                        / scale,
                    mat,
                );
                let vertex = mesh.0.vertices.last_mut().unwrap();
                if mat == ROAD {
                    vertex.lm = vec2(-3., -1. - (width(u) - (v - route(u)).abs()).max(0.));
                }
                if mat == ROCK {
                    vertex.lm = vec2(-4., -1. - ((radius(u, v) - 34.) / 12.).clamp(0., 1.));
                }
            }
            let [a, b, c, d] = corners;
            mesh.0.indices.extend([a, b, c, a, c, d]);
        }
    }
    mesh.add(s, "Долина, дорога и воронка", true);
    let mut r = Rand(36575);
    let mut damage = Model::default();
    // Raised edges and fissures follow the surface and stop at the gravel.
    for _ in 0..83 {
        let mut x = r.between(0.8, 72.);
        let mut y = route(x) + r.between(-1.9, 1.9);
        let mut dir = Vec2::from_angle(r.unit() * TAU);
        let mut last = site(x, y);
        for j in 0..r.pick(18) + 4 {
            dir = Vec2::from_angle(r.between(-0.65, 0.65)).rotate(dir);
            let d = dir * r.between(0.06, 0.24);
            x += d.x;
            y += d.y;
            if (y - route(x)).abs() > width(x) {
                break;
            }
            let end = site(x, y);
            let lift = Vec3::Z * 0.0019;
            damage.bar(
                last + lift,
                end + lift,
                r.between(0.0015, 0.005) / (1. + j as f32 * 0.08),
                BLACK,
            );
            last = end;
        }
    }
    // Wide splits with uneven broken lips, minor forks and pockets of dirt.
    for j in 0..47 {
        let start = if j < 14 {
            r.between(2.4, 11.8)
        } else {
            r.between(11., 68.)
        };
        let mut x = start;
        let mut y = route(x) + r.between(-1.85, 1.81);
        let mut dir = Vec2::from_angle(r.unit() * TAU);
        for k in 0..26 {
            let from = site(x, y);
            dir = Vec2::from_angle(r.between(-0.74, 0.74)).rotate(dir);
            let d = dir * r.between(0.035, 0.15);
            x += d.x;
            y += d.y;
            if (y - route(x)).abs() > width(x) + 0.05 {
                break;
            }
            let end = site(x, y);
            let wide = r.between(0.008, 0.042) * (1. - k as f32 / 31.);
            let tangent = dir.perp().extend(0.) * wide;
            let up = Vec3::Z * 0.005;
            let a = from + up;
            let b = end + up;
            damage.face(
                [a - tangent, b - tangent, b + tangent, a + tangent],
                [Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y].map(|v| v * 0.115 + vec2(x, y)),
                MUD,
            );
            damage.bar(a, b, wide * 0.22, BLACK);
            if r.unit() < 0.45 {
                let piece = from + tangent * 1.18;
                damage.block(
                    piece + up,
                    vec3(wide * 0.75, wide * 1.03, wide * 0.39),
                    GRAVEL,
                );
            }
        }
    }
    // The depth and colour passes submerge these raised lips under pooled water.
    for v in &mut damage.0.vertices {
        v.lm.x = -6.;
    }
    damage.add(s, "Трещины покрытия", false);
    // Keep small fragments in local batches instead of one large mesh,
    // so distant or occluded stretches need not be submitted together.
    for section in 0..12 {
        let mut chips = Model::default();
        for j in 0..195 {
            let x = (section as f32 + r.unit()) * 7.;
            let side = if j % 2 == 0 { 1. } else { -1. };
            let y = route(x) + side * (width(x) + r.between(-0.15, 0.55));
            let size = 0.009 + 0.078 * r.unit().powi(2);
            let shape = vec3(
                r.between(0.55, 1.8),
                r.between(0.47, 1.15),
                r.between(0.14, 0.61),
            );
            let material = [ROCK, GRAVEL, MUD, GRIT][r.pick(4)];
            chips.chip(site(x, y), size * shape, material, &mut r);
        }
        chips.close_detail(s, "Осыпь на кромке асфальта");
    }
}
