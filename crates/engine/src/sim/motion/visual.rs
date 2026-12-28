//! Procedural test rig. All dimensions below are in metres until vertices enter the scene.
use crate::{
    Camera, Entity, Kind, Material, Mesh, Scene, Vec2, Vec3, Vertex,
    sim::{STAND_EYE, units::to_hammer},
};
use glam::vec3;
use std::f32::consts::TAU;

fn finish(
    scene: &mut Scene,
    name: &str,
    rgb: u32,
    roughness: f32,
    metal: f32,
    emission: f32,
) -> u32 {
    let name = format!("Стенд / {name}");
    if let Some(id) = scene.materials.iter().position(|m| m.name == name) {
        return id as u32;
    }
    let id = scene.materials.len() as u32;
    scene.materials.push(Material {
        roughness,
        metal,
        emission,
        ..Material::new(&name, rgb)
    });
    id
}

fn attach(scene: &mut Scene, name: &str, mesh: Mesh) -> Entity {
    let mut entity = Entity::new(name, Kind::Prop, Vec3::ZERO);
    entity.mesh = Some(scene.meshes.len());
    entity.solid = false;
    scene.meshes.push(mesh.into());
    entity
}

fn vertex(p: Vec3, n: Vec3, mat: u32) -> Vertex {
    Vertex::new(to_hammer(p), n, Vec2::ZERO, mat)
}

fn quad(mesh: &mut Mesh, corners: [Vec3; 4], mat: u32) {
    let [a, b, _, d] = corners;
    let n = (b - a).cross(d - a).normalize();
    mesh.polygon(&corners.map(|p| vertex(p, n, mat)));
}

struct Part {
    mesh: Mesh,
    size: Vec3,
}

impl Part {
    // Sections are [height, fore/aft offset, depth, width] in fractions of the envelope.
    // Shared vertices across section seams give continuous shading on the moulded shells.
    fn mould(&mut self, mat: u32, centre: Vec3, extent: Vec3, power: f32, sections: &[[f32; 4]]) {
        const N: usize = 24;
        let size = self.size * extent;
        let offset = self.size * centre;
        let ring = |i: usize, j: usize| {
            let [z, x, depth, width] = sections[i];
            let d = Vec2::from_angle(TAU * j as f32 / N as f32);
            let r = (d.x.abs().powf(power) + d.y.abs().powf(power)).powf(-1. / power) * 0.5;
            offset + size * vec3(x + d.x * depth * r, d.y * width * r, z)
        };
        let last = sections.len() - 1;
        let start = self.mesh.vertices.len() as u32;
        for i in 0..=last {
            for j in 0..N {
                let t = ring(i, (j + 1) % N) - ring(i, (j + N - 1) % N);
                let up = ring((i + 1).min(last), j) - ring(i.saturating_sub(1), j);
                self.mesh
                    .vertex(vertex(ring(i, j), t.cross(up).normalize(), mat));
                if i < last {
                    let a = start + (i * N + j) as u32;
                    let b = start + (i * N + (j + 1) % N) as u32;
                    let k = N as u32;
                    self.mesh.indices.extend([a, b, b + k, a, b + k, a + k]);
                }
            }
        }
        for (row, n) in [(0, Vec3::NEG_Z), (last, Vec3::Z)] {
            let cap = std::array::from_fn::<_, N, _>(|j| {
                vertex(ring(row, if row == 0 { N - 1 - j } else { j }), n, mat)
            });
            self.mesh.polygon(&cap);
        }
    }

    fn shell(&mut self, mat: u32, sections: &[[f32; 4]]) {
        self.mould(mat, Vec3::ZERO, Vec3::ONE, 2.6, sections);
    }

    fn pad(&mut self, mat: u32, centre: Vec3, extent: Vec3) {
        self.mould(
            mat,
            centre,
            extent,
            3.8,
            &[
                [-0.5, 0., 0.74, 0.74],
                [-0.42, 0., 0.94, 0.94],
                [-0.25, 0., 1., 1.],
                [0.25, 0., 1., 1.],
                [0.42, 0., 0.94, 0.94],
                [0.5, 0., 0.74, 0.74],
            ],
        );
    }

    fn bearing(&mut self, mat: u32, z: f32, diameter: f32) {
        self.mould(
            mat,
            Vec3::Z * z,
            Vec3::splat(diameter) / self.size,
            2.,
            &[
                [-0.5, 0., 0.16, 0.16],
                [-0.43, 0., 0.5, 0.5],
                [-0.25, 0., 0.87, 0.87],
                [0., 0., 1., 1.],
                [0.25, 0., 0.87, 0.87],
                [0.43, 0., 0.5, 0.5],
                [0.5, 0., 0.16, 0.16],
            ],
        );
    }

    // Quartered optical fiducials stay circular, even on narrow or asymmetric parts.
    fn target(&mut self, centre: Vec3, axis: Vec3, radius: f32, black: u32, white: u32) {
        let c = self.size * centre;
        let u = Vec3::Z.cross(axis);
        let point = |angle: f32| (u * angle.cos() + Vec3::Z * angle.sin()) * radius;
        for i in 0..32 {
            let a = point(TAU * i as f32 / 32.);
            let b = point(TAU * (i + 1) as f32 / 32.);
            let base = c - axis * radius * 0.52;
            quad(&mut self.mesh, [base + a, base + b, c + b, c + a], black);
            quad(
                &mut self.mesh,
                [c + a, c + b, c + b * 0.88, c + a * 0.88],
                black,
            );
            let ink = if i / 8 % 2 == 0 { white } else { black };
            self.mesh
                .polygon(&[c, c + a * 0.88, c + b * 0.88].map(|p| vertex(p, axis, ink)));
        }
    }
}

pub(super) fn segment(scene: &mut Scene, index: usize, size: Vec3) -> Entity {
    let resin = finish(scene, "Ударопрочная смола", 0xf6a621, 0.33, 0.08, 0.);
    let ivory = finish(scene, "Слоновая кость", 0xe7ede9, 0.36, 0.04, 0.);
    let ink = finish(scene, "Углерод", 0x131921, 0.68, 0., 0.);
    let rubber = finish(scene, "Неопрен", 0x283642, 0.72, 0., 0.);
    let steel = finish(scene, "Шарниры", 0x738695, 0.34, 0.62, 0.);
    let lens = finish(scene, "Визор", 0x102331, 0.15, 0.3, 0.);
    let led = finish(scene, "Индикатор", 0x70efff, 0.25, 0., 2.);
    let mut p = Part {
        mesh: Mesh::default(),
        size,
    };
    let side = if index < 9 { 1. } else { -1. };
    let out = Vec3::Y * side;
    let width = size.x.min(size.y);
    match if index >= 9 { index - 6 } else { index } {
        0 => {
            p.shell(
                rubber,
                &[
                    [-0.5, 0., 0.52, 0.52],
                    [-0.3, -0.05, 0.84, 0.89],
                    [0., -0.03, 0.96, 1.],
                    [0.32, 0., 0.9, 0.96],
                    [0.47, 0., 0.78, 0.83],
                ],
            );
            p.pad(ink, Vec3::Z * 0.28, vec3(1., 1., 0.27));
            p.pad(steel, vec3(0.47, 0., 0.28), vec3(0.12, 0.29, 0.23));
            p.pad(led, vec3(0.532, 0., 0.28), vec3(0.01, 0.16, 0.04));
            for s in [-1., 1.] {
                p.pad(resin, vec3(0., s * 0.425, -0.04), vec3(0.62, 0.18, 0.45));
            }
        }
        1 => {
            p.shell(
                rubber,
                &[
                    [-0.53, 0., 0.78, 0.62],
                    [-0.25, -0.02, 0.85, 0.69],
                    [0.16, 0., 0.96, 0.92],
                    [0.37, -0.04, 0.8, 0.99],
                    [0.47, -0.04, 0.58, 0.52],
                ],
            );
            for i in 0..3 {
                let t = i as f32;
                p.pad(
                    ink,
                    vec3(-0.02, 0., -0.4 + 0.093 * t),
                    vec3(0.87 + t * 0.025, 0.7 + t * 0.024, 0.067),
                );
            }
            p.shell(
                resin,
                &[
                    [-0.16, 0., 0.83, 0.73],
                    [-0.13, 0., 0.98, 0.82],
                    [0.12, 0.025, 1.04, 0.96],
                    [0.28, 0., 1., 1.],
                    [0.37, -0.025, 0.89, 0.98],
                    [0.45, -0.04, 0.72, 0.72],
                    [0.48, -0.04, 0.61, 0.41],
                ],
            );
            p.pad(ink, vec3(-0.04, 0., 0.477), vec3(0.63, 0.41, 0.062));
            p.bearing(steel, 0.515, 0.119);
            p.target(vec3(0.56, 0., 0.102), Vec3::X, 0.072, ink, ivory);
            p.target(vec3(-0.528, 0., 0.15), Vec3::NEG_X, 0.065, ink, ivory);
            for s in [-1., 1.] {
                // The socket stays on the rib cage while the upper arm pivots
                // about the corresponding ball, even with both arms extended.
                let pivot = vec3(0., s * 0.265, 0.185) / size;
                p.pad(
                    rubber,
                    pivot - Vec3::Y * s * 0.134,
                    vec3(0.31, 0.256, 0.151),
                );
                p.pad(steel, pivot - Vec3::Y * s * 0.071, vec3(0.24, 0.105, 0.113));
                p.pad(ink, vec3(0.404, s * 0.256, 0.25), vec3(0.12, 0.192, 0.065));
                p.pad(
                    ivory,
                    vec3(0.459, s * 0.256, 0.25),
                    vec3(0.058, 0.128, 0.027),
                );
            }
        }
        2 => {
            p.shell(
                resin,
                &[
                    [-0.45, 0.13, 0.46, 0.51],
                    [-0.4, 0.08, 0.73, 0.71],
                    [-0.23, 0., 0.91, 0.93],
                    [0.01, -0.04, 0.95, 1.],
                    [0.22, -0.056, 0.9, 0.97],
                    [0.36, -0.05, 0.77, 0.84],
                    [0.45, -0.055, 0.57, 0.65],
                    [0.5, -0.06, 0.25, 0.29],
                ],
            );
            p.shell(
                ink,
                &[
                    [-0.22, 0.05, 0.88, 0.91],
                    [-0.13, 0., 1.04, 1.04],
                    [0.12, -0.015, 1.02, 1.045],
                    [0.155, -0.03, 0.98, 1.01],
                ],
            );
            p.shell(
                lens,
                &[
                    [-0.17, 0.26, 0.49, 0.62],
                    [-0.09, 0.234, 0.615, 0.92],
                    [0.055, 0.23, 0.63, 0.942],
                    [0.122, 0.23, 0.558, 0.887],
                ],
            );
            p.pad(led, vec3(0.546, 0., 0.01), vec3(0.017, 0.28, 0.016));
            for s in [-1., 1.] {
                p.target(
                    vec3(-0.065, s * 0.55, -0.01),
                    Vec3::Y * s,
                    0.042,
                    ink,
                    ivory,
                );
            }
            p.pad(ink, vec3(0.44, 0., -0.29), vec3(0.085, 0.36, 0.087));
        }
        3 => {
            p.bearing(rubber, 0.49, width * 0.81);
            p.shell(
                resin,
                &[
                    [-0.345, 0., 0.73, 0.75],
                    [-0.16, 0.04, 0.91, 0.88],
                    [0.13, 0.035, 0.99, 0.94],
                    [0.26, 0., 1.08, 1.09],
                    [0.4, 0., 1., 1.],
                    [0.5, 0., 0.52, 0.62],
                ],
            );
            p.pad(ink, Vec3::Z * -0.345, vec3(0.79, 0.8, 0.09));
            p.pad(ivory, Vec3::Z * -0.218, vec3(0.881, 0.865, 0.068));
            p.target(vec3(0., side * 0.558, 0.25), out, width * 0.29, ink, ivory);
            p.bearing(rubber, -0.47, width * 0.74);
        }
        4 => {
            p.shell(
                ivory,
                &[
                    [-0.43, 0., 0.68, 0.68],
                    [-0.36, 0., 0.71, 0.75],
                    [0.13, -0.035, 0.99, 0.99],
                    [0.28, -0.04, 1., 1.],
                    [0.385, 0., 0.72, 0.76],
                ],
            );
            p.pad(ink, Vec3::Z * -0.407, vec3(0.78, 0.8, 0.14));
            p.pad(
                resin,
                out * 0.407 + Vec3::Z * 0.075,
                vec3(0.6, 0.245, 0.475),
            );
            p.bearing(steel, 0.457, width * 0.73);
            p.bearing(rubber, -0.49, width * 0.6);
        }
        5 => {
            p.pad(rubber, Vec3::Z * 0.1, vec3(0.95, 0.84, 0.61));
            p.pad(ink, Vec3::Z * 0.375, vec3(0.9, 0.91, 0.2));
            p.pad(resin, out * 0.36 + Vec3::Z * 0.106, vec3(0.78, 0.19, 0.32));
            p.pad(
                ink,
                vec3(0.411, -0.31 * side, -0.003),
                vec3(0.35, 0.48, 0.5),
            );
            for i in 0..4 {
                let x = (i as f32 - 1.5) * 0.231;
                p.pad(
                    ink,
                    vec3(x, -side * 0.055, -0.272 + x.abs() * 0.122),
                    vec3(0.217, 0.74, 0.471 - x.abs() * 0.23),
                );
            }
        }
        6 => {
            p.bearing(rubber, 0.414, width * 0.88);
            p.shell(
                resin,
                &[
                    [-0.385, 0., 0.72, 0.74],
                    [-0.29, 0.02, 0.8, 0.84],
                    [0.09, 0.031, 0.99, 1.],
                    [0.273, 0., 1., 0.98],
                    [0.387, -0.02, 0.81, 0.79],
                ],
            );
            p.pad(ink, Vec3::Z * -0.345, vec3(0.79, 0.815, 0.094));
            p.pad(
                ivory,
                out * 0.422 + Vec3::Z * 0.052,
                vec3(0.51, 0.22, 0.437),
            );
            p.bearing(rubber, -0.48, width * 0.78);
        }
        7 => {
            p.bearing(steel, 0.472, width * 0.77);
            p.shell(
                ivory,
                &[
                    [-0.446, 0., 0.62, 0.61],
                    [-0.18, -0.015, 0.723, 0.71],
                    [0.125, -0.076, 1., 1.],
                    [0.272, -0.06, 0.963, 0.96],
                    [0.386, 0., 0.723, 0.789],
                ],
            );
            p.pad(resin, vec3(0.284, 0., 0.415), vec3(0.443, 0.847, 0.307));
            p.target(vec3(0.522, 0., 0.409), Vec3::X, width * 0.254, ink, ivory);
            p.pad(ink, Vec3::Z * -0.374, vec3(0.711, 0.714, 0.097));
            p.bearing(rubber, -0.482, width * 0.647);
        }
        8 => {
            p.pad(ink, Vec3::Z * -0.356, vec3(1., 1., 0.288));
            p.pad(steel, Vec3::Z * -0.189, vec3(0.997, 0.98, 0.09));
            p.shell(
                rubber,
                &[
                    [-0.161, 0., 1., 1.],
                    [0., 0., 0.98, 0.98],
                    [0.194, -0.034, 0.888, 0.941],
                    [0.375, -0.198, 0.536, 0.821],
                    [0.508, -0.215, 0.465, 0.761],
                ],
            );
            p.pad(resin, vec3(0.355, 0., -0.013), vec3(0.279, 0.952, 0.361));
            p.pad(ink, vec3(-0.18, 0., 0.425), vec3(0.525, 0.913, 0.212));
        }
        _ => unreachable!("invalid motion segment"),
    }
    attach(scene, "Манекен", p.mesh)
}

// Paint is rendered as one non-solid mesh. Nothing protrudes from the collision floor.
fn rectangle(mesh: &mut Mesh, c: Vec3, width: Vec3, height: Vec3, mat: u32) {
    let u = width * 0.5;
    let v = height * 0.5;
    quad(mesh, [c - u - v, c + u - v, c + u + v, c - u + v], mat);
}

fn floor_marks(mesh: &mut Mesh, white: u32, amber: u32, grey: u32) {
    let z = Vec3::Z * 0.001;
    for (r, width, colour) in [
        (0.96, 0.008, white),
        (1., 0.033, amber),
        (2., 0.012, grey),
        (3., 0.012, grey),
        (4., 0.012, grey),
    ] {
        for i in 0..192 {
            let a = Vec2::from_angle(TAU * i as f32 / 192.).extend(0.);
            let b = Vec2::from_angle(TAU * (i + 1) as f32 / 192.).extend(0.);
            quad(
                mesh,
                [
                    z + a * (r - width),
                    z + a * r,
                    z + b * r,
                    z + b * (r - width),
                ],
                colour,
            );
        }
    }
    for i in 0..72 {
        let d = Vec2::from_angle(TAU * i as f32 / 72.).extend(0.);
        let (len, w, ink) = if i % 18 == 0 {
            (0.184, 0.052, amber)
        } else if i % 3 == 0 {
            (0.095, 0.021, white)
        } else {
            (0.045, 0.011, grey)
        };
        rectangle(
            mesh,
            z + d * (1.025 + len * 0.5),
            d * len,
            Vec3::Z.cross(d) * w,
            ink,
        );
    }
    for i in 0..4 {
        let d = Vec2::from_angle(TAU * i as f32 / 4.).extend(0.);
        let t = Vec3::Z.cross(d);
        for j in 13..50 {
            let major = j % 10 == 0;
            let len = if major {
                0.35
            } else if j % 5 == 0 {
                0.187
            } else {
                0.08
            };
            rectangle(
                mesh,
                z * 1.6 + d * (j as f32 * 0.1),
                d * if major { 0.046 } else { 0.015 },
                t * len,
                if major { amber } else { grey },
            );
        }
        // Open corners of the square caution perimeter.
        for s in [-1., 1.] {
            rectangle(mesh, z + d * 5. + t * s * 2.83, d * 0.04, t * 4.29, amber);
        }
    }
}

fn wall_marks(mesh: &mut Mesh, origin: Vec3, right: Vec3, white: u32, amber: u32, walk: bool) {
    let up = Vec3::Z;
    for y in [-4.5, -1.5, 1.5, 4.5] {
        let base = origin + right * y;
        rectangle(mesh, base + up * 1.5, right * 0.013, up * 3., white);
        for j in 1..=30 {
            let major = j % 10 == 0;
            let len = if major {
                0.31
            } else if j % 5 == 0 {
                0.158
            } else {
                0.072
            };
            rectangle(
                mesh,
                base + right * len * 0.5 + up * (j as f32 * 0.1),
                right * len,
                up * if major { 0.035 } else { 0.011 },
                if major { amber } else { white },
            );
        }
    }

    // Stencilled bay number.
    let point = |x: f32, z: f32| origin + right * x + up * (z + 1.5);
    for (x, z, w, h) in [
        (-0.58, 0., 0.165, 0.86),
        (-0.02, 0., 0.165, 0.86),
        (-0.30, 0.429, 0.56, 0.164),
        (-0.30, -0.429, 0.56, 0.164),
    ] {
        rectangle(mesh, point(x, z), right * w, up * h, white);
    }
    if walk {
        for (x, z, w, h) in [
            (0.518, 0.429, 0.66, 0.164),
            (0.765, 0.215, 0.166, 0.43),
            (0.518, 0., 0.66, 0.164),
            (0.271, -0.215, 0.166, 0.43),
            (0.518, -0.429, 0.66, 0.164),
        ] {
            rectangle(mesh, point(x, z), right * w, up * h, white);
        }
    } else {
        rectangle(mesh, point(0.477, 0.), right * 0.178, up * 1.022, white);
        quad(
            mesh,
            [
                point(0.18, 0.17),
                point(0.389, 0.312),
                point(0.389, 0.511),
                point(0.18, 0.369),
            ],
            white,
        );
    }
    for i in 0..6 {
        let x = i as f32 * 0.201 - 0.654;
        quad(
            mesh,
            [
                point(x, -0.71),
                point(x + 0.12, -0.71),
                point(x + 0.174, -0.62),
                point(x + 0.053, -0.62),
            ],
            amber,
        );
    }
}

pub(super) fn stage(walk: bool) -> Scene {
    let mut scene = Scene::new("Испытательный зал 01 • Активный манекен");
    let floor = finish(&mut scene, "Полимерный пол", 0x384652, 0.51, 0.1, 0.);
    let wall = finish(&mut scene, "Панели", 0x253442, 0.64, 0.07, 0.);
    let frame = finish(&mut scene, "Профиль", 0x101a24, 0.46, 0.25, 0.);
    let trim = finish(&mut scene, "Плинтус", 0x516575, 0.39, 0.37, 0.);
    let white = finish(&mut scene, "Разметка", 0xc0d6df, 0.51, 0., 0.);
    let amber = finish(&mut scene, "Сигнальная краска", 0xf09d2e, 0.57, 0., 0.06);
    let muted = finish(&mut scene, "Деления", 0x7d919e, 0.54, 0., 0.);
    let lamp = finish(&mut scene, "Светильник", 0xade8ff, 0.46, 0., 3.2);
    scene.sun = vec3(0.50, -0.41, 0.78).normalize();
    scene.sunlight = 2.1;
    scene.haze = 0.000018;
    scene.entities.push(Entity::block(
        "Пол",
        to_hammer(Vec3::NEG_Z * 0.1),
        to_hammer(vec3(12.4, 12.4, 0.2)),
        floor,
    ));

    let mut paint = Mesh::default();
    floor_marks(&mut paint, white, amber, muted);
    for inward in [Vec3::X, Vec3::Y, Vec3::NEG_X, Vec3::NEG_Y] {
        let right = Vec3::Z.cross(inward);
        let mut panel = |name: &str, pos: Vec3, size: Vec3, material: u32, solid: bool| {
            let centre = inward * (pos.x - 6.) + right * pos.y + Vec3::Z * pos.z;
            let span = inward.abs() * size.x + right.abs() * size.y + Vec3::Z * size.z;
            let mut e = Entity::block(name, to_hammer(centre), to_hammer(span), material);
            e.solid = solid;
            scene.entities.push(e);
        };
        panel(
            "Стена",
            vec3(-0.1, 0., 2.6),
            vec3(0.2, 12., 5.2),
            wall,
            true,
        );
        panel(
            "Цоколь",
            vec3(0.02, 0., 0.12),
            vec3(0.04, 12., 0.24),
            frame,
            false,
        );
        panel(
            "Защитная полоса",
            vec3(0.043, 0., 0.206),
            vec3(0.01, 12., 0.034),
            trim,
            false,
        );
        panel(
            "Ферма",
            vec3(0.11, 0., 3.41),
            vec3(0.22, 12., 0.32),
            frame,
            false,
        );
        panel(
            "Карниз",
            vec3(0.53, 0., 5.05),
            vec3(1.06, 12., 0.3),
            frame,
            false,
        );
        for i in -2..2 {
            let y = i as f32 * 3. + 1.5;
            panel(
                "Ребро",
                vec3(0.038, y - 0.20, 1.7),
                vec3(0.076, 0.154, 3.38),
                frame,
                false,
            );
            panel(
                "Маяк",
                vec3(0.08, y - 0.20, 2.973),
                vec3(0.016, 0.044, 0.43),
                lamp,
                false,
            );
            panel(
                "Световая панель",
                vec3(0.23, y, 3.416),
                vec3(0.032, 2.547, 0.082),
                lamp,
                false,
            );
        }
        wall_marks(&mut paint, inward * (-5.996), right, white, amber, walk);
    }
    let marks = attach(&mut scene, "Метровая шкала", paint);
    scene.entities.push(marks);
    for (pos, tint, range) in [
        (vec3(-1.6, 1.95, 2.35), vec3(0.31, 0.72, 1.0), 5.9),
        (vec3(1.25, 1.41, 2.4), vec3(1., 0.85, 0.66), 4.8),
        (vec3(-4.86, -2.8, 2.86), vec3(0.36, 0.68, 0.94), 4.45),
    ] {
        let mut light = Entity::new("Прожектор", Kind::Light, to_hammer(pos));
        light.tint = tint;
        light.power = to_hammer(range);
        scene.entities.push(light);
    }
    let mut spawn = Entity::new("Наблюдатель", Kind::Spawn, to_hammer(vec3(3.3, 1.9, 0.03)));
    let mut aim = Camera {
        pos: spawn.pos + Vec3::Z * STAND_EYE,
        ..Camera::default()
    };
    aim.look_at(to_hammer(Vec3::Z * 1.31));
    spawn.angles = vec3(aim.pitch, aim.yaw, 0.);
    scene.entities.push(spawn);
    scene.camera.pos = to_hammer(vec3(3.3, 1.9, 1.42));
    scene.camera.look_at(to_hammer(Vec3::Z * 0.90));
    scene.camera.fov = 36.;
    scene
}
