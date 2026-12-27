use super::{
    CELL, EXTENT, Footprint, Ground, HEIGHT, WIDTH, beach_height,
    geology::{self, Stream},
};
use crate::{
    Camera, Entity, Kind, Material, Mesh, Scene, Vec2, Vec3, Vertex, rotation,
    sim::{
        FIXED_STEP, STAND_EYE,
        units::{to_hammer, to_meters},
    },
};
use std::sync::Arc;

pub fn is_beach(s: &Scene) -> bool {
    s.entities
        .iter()
        .any(|e| e.property("xsource_ground") == Some("sand"))
}

/// Elevation above the horizon in degrees. Azimuth runs along the coast.
pub fn daylight(s: &mut Scene, degrees: f32) {
    if !degrees.is_finite() {
        return;
    }
    let (a, b) = degrees.clamp(-8., 85.).to_radians().sin_cos();
    let bearing = if crate::wild::Config::from_scene(s).is_some_and(crate::wild::Config::highlands)
    {
        -68_f32
    } else {
        46_f32
    };
    let (y, x) = bearing.to_radians().sin_cos();
    s.sun = Vec3::new(x * b, y * b, a);
    s.sunlight = 2.65 + 1.6 * a;
    s.haze = 0.00015;
}

/// The starting bed is reconstructed from authoring properties, so saving an
/// unplayed scene needs no serialized live physics objects.
pub fn ground_from_scene(s: &Scene) -> Ground {
    let mut ground = Ground::default();
    let mut stamps = Vec::new();
    for e in &s.entities {
        if e.property("xsource_preload") != Some("1") || stamps.len() >= 64 {
            continue;
        }
        let Some(mesh) = e.mesh.and_then(|m| s.meshes.get(m)) else {
            continue;
        };
        let r = to_meters(mesh.bounds.size() * e.scale.abs()) * 0.5;
        let p = to_meters(e.pos.truncate());
        let force = 9.81 * 2520. * 4.4 * r.element_product();
        let profile = crate::sim::weathered_hull(mesh, e).and_then(|shape| {
            super::Imprint::from_hull(
                &ground,
                shape.as_convex_polyhedron()?,
                rapier3d::prelude::Pose::from_parts(p.extend(0.), rotation(e.angles)),
            )
        });
        stamps.push((
            Footprint {
                center: p,
                axis: (rotation(e.angles) * Vec3::X).truncate(),
                radii: r.truncate() * 0.98,
                impulse: force * FIXED_STEP,
                slip: Vec2::ZERO,
            },
            profile,
        ));
    }
    for _ in 0..14 {
        for (c, shape) in &stamps {
            ground.press(*c, FIXED_STEP, shape.as_ref());
        }
        ground.settle();
    }
    ground
}

fn terrain(bed: &Ground) -> Mesh {
    // Stretch just the outer rings of the apron. The centre is exactly the
    // sampling lattice used for pressure and sediment transport.
    const OUT: usize = 39;
    let mut m = Mesh::default();
    let axis = |i: usize, n: usize, r: f32| {
        let local = i as i32 - OUT as i32;
        let d = (-local).max(local + 1 - n as i32);
        if d <= 0 {
            local as f32 * CELL - r
        } else {
            let far = r + CELL * (1.18_f32.powi(d) - 1.) / 0.18;
            if local < 0 { -far } else { far }
        }
    };
    let w = WIDTH + OUT * 2;
    let h = HEIGHT + OUT * 2;
    m.vertices.reserve(w * h);
    m.indices.reserve(6 * (w - 1) * (h - 1));
    for row in 0..h {
        for col in 0..w {
            let p = Vec2::new(axis(col, WIDTH, EXTENT.x), axis(row, HEIGHT, EXTENT.y));
            let (z, n) = if (OUT..OUT + WIDTH).contains(&col) && (OUT..OUT + HEIGHT).contains(&row)
            {
                let i = (row - OUT) * WIDTH + col - OUT;
                (bed.heights()[i], bed.normal(p))
            } else {
                (beach_height(p).clamp(-12., 5.), bed.normal(p))
            };
            m.vertex(Vertex::new(to_hammer(p.extend(z)), n, p, 0));
        }
    }
    geology::grid(&mut m, 0, w, h);
    m
}

fn insert(s: &mut Scene, mesh: Mesh) -> usize {
    let index = s.meshes.len();
    s.meshes.push(Arc::new(mesh));
    index
}

fn prop(p: Vec2, yaw: f32, mesh: usize, name: &str, substance: &str, kind: &str) -> Entity {
    let mut e = Entity::new(name, Kind::Prop, to_hammer(p.extend(0.)));
    e.angles.y = yaw;
    e.mesh = Some(mesh);
    for (key, value) in [
        ("classname", "prop_physics"),
        ("xsource_material", substance),
        ("xsource_collider", "support_hull"),
        ("coast_item", kind),
    ] {
        e.properties.push((key.into(), value.into()));
    }
    e
}

fn rest_height(s: &Scene, e: &Entity, bed: &Ground) -> f32 {
    let m = &s.meshes[e.mesh.unwrap()];
    let r = rotation(e.angles);
    let at = e.pos.truncate();
    m.vertices
        .iter()
        .map(|v| {
            let point = r * (v.pos * e.scale);
            let z = bed.elevation(to_meters(at + point.truncate()));
            to_hammer(z) - point.z
        })
        .fold(f32::NEG_INFINITY, f32::max)
}

/// A self-contained level, also usable on the CPU without Studio or a GPU.
pub fn beach() -> Scene {
    let mut s = Scene::new("Берег • Отлив");
    let mut random = Stream(0x54a84de);
    daylight(&mut s, 4.7);
    s.materials = [
        ("Песок · кварц", 0xe7b379, super::SAND),
        ("Гранит · дымчатый", 0x91857e, super::STONE),
        ("Гнейс · светлый", 0xb2a394, super::STONE),
        ("Известняк · тёмный", 0x746966, super::STONE),
        ("Раковина · перламутр", 0xf4dfcc, super::SHELL),
        ("Плавник", 0x976441, super::WOOD),
        ("Свежий скол", 0xd3c2a8, super::FRACTURE),
    ]
    .map(|(name, rgb, style)| {
        let mut m = Material::new(name, rgb);
        m.style = style;
        m
    })
    .into();

    let mut ground = Entity::new("Пляж • подвижное основание", Kind::World, Vec3::ZERO);
    ground.solid = false;
    ground
        .properties
        .push(("xsource_ground".into(), "sand".into()));
    ground
        .properties
        .push(("xsource_material".into(), "sand".into()));
    s.entities.push(ground);
    let at = Vec2::new(-4.3, -4.05);
    let feet = to_hammer(at.extend(beach_height(at)));
    s.camera = Camera {
        pos: feet + Vec3::Z * STAND_EYE,
        yaw: 31.5,
        pitch: 14.5,
        fov: 63.,
    };
    let mut spawn = Entity::new("Начало", Kind::Spawn, feet);
    spawn.angles = Vec3::new(s.camera.pitch, s.camera.yaw, 0.);
    s.entities.push(spawn);

    // From dry foreground to the outer shoal. Leave an open strip for rolling.
    let layout = [
        (-0.74, -3.22, 1.95, 1.28, 1.05, -18., 1),
        (0.77, -3.92, 0.74, 0.68, 0.51, 22., 2),
        (-1.98, -2.47, 0.49, 0.36, 0.28, 52., 3),
        (-3.17, -2.02, 0.62, 0.48, 0.41, 77., 2),
        (-2.39, -3.46, 0.25, 0.22, 0.16, 25., 1),
        (-3.32, -3.11, 0.17, 0.11, 0.105, 16., 2),
        (0.82, -0.32, 1.51, 1.21, 0.94, 63., 3),
        (-0.17, 0.51, 0.68, 0.74, 0.50, -5., 1),
        (1.97, -0.20, 0.43, 0.36, 0.44, 12., 2),
        (-2.99, 1.38, 1.29, 1.03, 0.63, 22., 1),
        (-3.88, 1.46, 0.64, 0.50, 0.40, 57., 2),
        (-5.77, -0.77, 1.75, 1.71, 1.25, 27., 3),
        (-7.18, -0.95, 0.88, 0.82, 0.94, 15., 1),
        (-6.89, -5.30, 1.76, 1.12, 1.19, 64., 2),
        (4.39, -3.06, 1.73, 1.45, 0.91, 22., 2),
        (5.86, -2.49, 1.65, 1.13, 1.41, 79., 1),
        (4.92, 1.12, 1.15, 0.82, 0.79, 72., 2),
        (6.34, 1.83, 1.79, 1.34, 0.93, 35., 3),
        (-0.81, 4.51, 1.29, 0.78, 1.01, 72., 1),
        (2.03, 5.69, 1.41, 1.32, 1.22, -14., 3),
    ];
    let mut occupied = vec![(at, 0.55)];
    for (i, (x, y, w, d, h, yaw, mat)) in layout.into_iter().enumerate() {
        let p = Vec2::new(x, y);
        let size = Vec3::new(w, d, h);
        let steps = if w > 1. {
            60
        } else if w > 0.4 {
            34
        } else {
            21
        };
        let index = insert(
            &mut s,
            geology::stone(size, 54 + 75269 * i as u32, steps, mat),
        );
        let name = if w > 0.8 {
            "Валун"
        } else {
            "Камень"
        };
        let mut e = prop(
            p,
            yaw,
            index,
            &format!("{name} {:02}", i + 1),
            if mat == 3 { "limestone" } else { "granite" },
            "stone",
        );
        if w > 0.28 {
            e.properties.push(("xsource_preload".into(), "1".into()));
        }
        s.entities.push(e);
        occupied.push((p, w.max(d) * 0.55));
    }

    let bed = ground_from_scene(&s);
    let sand = insert(&mut s, terrain(&bed));
    s.entities[0].mesh = Some(sand);
    for i in 2..s.entities.len() {
        s.entities[i].pos.z = rest_height(&s, &s.entities[i], &bed);
    }

    let pebbles: Vec<_> = (0..16)
        .map(|i| {
            insert(
                &mut s,
                geology::stone(
                    Vec3::new(1., random.range(0.55, 0.94), random.range(0.41, 0.81)),
                    i * 8533 + 451,
                    8,
                    1 + i % 3,
                ),
            )
        })
        .collect();
    let shells: Vec<_> = (0..4)
        .map(|i| insert(&mut s, geology::shell(1., i * 17, 4)))
        .collect();
    let twig = insert(
        &mut s,
        geology::stone(Vec3::new(1., 0.108, 0.092), 7171, 12, 5),
    );
    for i in 0..92 {
        let (kind, id, w, name, substance) = if i % 3 == 0 {
            (
                "shell",
                shells[i % shells.len()],
                random.range(0.048, 0.124),
                "Ракушка",
                "ceramic",
            )
        } else if i % 11 == 0 {
            ("wood", twig, random.range(0.24, 0.57), "Плавник", "wood")
        } else {
            (
                "stone",
                pebbles[i % pebbles.len()],
                random.range(0.052, 0.29),
                "Галька",
                "granite",
            )
        };
        let mut p = Vec2::ZERO;
        for _ in 0..50 {
            p = match i {
                0 => Vec2::new(-3.28, -3.66),
                1 => Vec2::new(-2.87, -3.96),
                3 => Vec2::new(-3.08, -3.54),
                6 => Vec2::new(-3.50, -3.17),
                2..=28 => Vec2::new(random.range(-4.9, 0.4), random.range(-4.7, -0.6)),
                _ => Vec2::new(random.range(-7.3, 7.9), random.range(-5.4, 2.4)),
            };
            if occupied
                .iter()
                .all(|&(other, r)| p.distance(other) > r + w * 0.57)
            {
                break;
            }
        }
        if !occupied
            .iter()
            .all(|&(other, r)| p.distance(other) > r + w * 0.48)
        {
            continue;
        }
        let mut e = prop(
            p,
            random.range(0., 360.),
            id,
            &format!("{name} {:02}", i + 1),
            substance,
            kind,
        );
        e.scale = Vec3::splat(w);
        e.pos.z = rest_height(&s, &e, &bed);
        s.entities.push(e);
        occupied.push((p, w * 0.53));
    }

    // Only the distant scenery and the smallest gravel are non-interactive.
    let reefs: Vec<_> = (0..9)
        .map(|i| {
            insert(
                &mut s,
                geology::stone(
                    Vec3::new(1.7, random.range(0.9, 1.9), random.range(0.85, 1.55)),
                    i * 43627,
                    15,
                    1 + i % 3,
                ),
            )
        })
        .collect();
    for i in 0..64 {
        let x = if i % 2 == 0 { 1. } else { -1. } * random.range(11.9, 53.);
        let y = random.range(-9., 4.);
        let p = Vec2::new(x, y);
        let r = random.range(0.21, 1.53);
        let mut e = Entity::new(
            "Дальний риф",
            Kind::Prop,
            to_hammer(p.extend(beach_height(p) + 0.045 * r)),
        );
        e.mesh = Some(reefs[i % reefs.len()]);
        e.scale = Vec3::splat(r);
        e.angles = Vec3::new(random.range(-25., 26.), random.range(0., 360.), 0.);
        e.solid = false;
        s.entities.push(e);
    }
    let mut debris = Mesh::default();
    let chips: Vec<_> = (0..6)
        .map(|i| {
            insert(
                &mut s,
                geology::stone(
                    Vec3::new(1., random.range(0.6, 0.88), random.range(0.36, 0.79)),
                    i * 183,
                    3,
                    1 + i % 3,
                ),
            )
        })
        .collect();
    for i in 0..950 {
        let p = Vec2::new(random.range(-12., 12.), random.range(-7.2, 3.8));
        let w = random.range(0.005, 0.039);
        let z = bed.elevation(p);
        let m = &s.meshes[chips[i % chips.len()]];
        let angle = rotation(Vec3::new(0., random.range(0., 360.), 0.));
        let base = debris.vertices.len() as u32;
        for mut v in m.vertices.iter().copied() {
            v.normal = angle * v.normal;
            v.pos = to_hammer(p.extend(z)) + angle * v.pos * w;
            v.lm = Vec2::new(-8., z);
            debris.vertex(v);
        }
        debris.indices.extend(m.indices.iter().map(|j| base + j));
    }
    let mut gravel = Entity::new("Мелкая крошка", Kind::Prop, Vec3::ZERO);
    gravel.mesh = Some(insert(&mut s, debris));
    gravel.solid = false;
    gravel
        .properties
        .push(("coast_item".into(), "gravel".into()));
    s.entities.push(gravel);
    s
}
