//! Authoring the second beach as an ordinary editable Xscene. Nothing in
//! the simulation depends on these positions or the order of the objects.
use super::{BRASS, COTTON, ENAMEL, FLOAT, beach, daylight, geology, ground_from_scene};
use crate::{
    Entity, Kind, Material, Mesh, Scene, Vec2, Vec3, Vertex,
    lab::Liquid,
    sim::{
        STAND_EYE,
        units::{to_hammer, to_meters},
    },
};
use std::f32::consts::{PI, TAU};
use std::sync::Arc;

fn mesh(s: &mut Scene, m: Mesh) -> usize {
    let id = s.meshes.len();
    s.meshes.push(Arc::new(m));
    id
}
fn item(name: &str, at: Vec3, id: usize, material: u32) -> Entity {
    let mut e = Entity::new(name, Kind::Prop, to_hammer(at));
    e.mesh = Some(id);
    e.material = Some(material);
    e
}
fn set(e: &mut Entity, k: &str, v: &str) {
    e.properties.push((k.into(), v.into()));
}
fn solid(e: &mut Entity, kind: &str, collider: &str, dynamic: bool) {
    set(e, "classname", "prop_physics");
    set(e, "xsource_material", kind);
    set(e, "xsource_collider", collider);
    if !dynamic {
        set(e, "spawnflags", "8");
    }
}

fn log(length: f32, radius: f32, seed: u32) -> Mesh {
    const RINGS: usize = 28;
    const SIDES: usize = 24;
    let mut m = Mesh::default();
    let mut caps = [Vec::new(), Vec::new()];
    let k = seed as f32 * 0.71;
    for x in 0..=RINGS {
        let t = x as f32 / RINGS as f32;
        for i in 0..=SIDES {
            let a = TAU * (i % SIDES) as f32 / SIDES as f32;
            let (s, c) = a.sin_cos();
            let ridge = (a * 7. + t * 1.6 + k).sin() * 0.03 + (a * 3. - t * 0.9 + k).cos() * 0.037;
            let r = radius * (1.015 - 0.042 * t + ridge);
            let d = Vec3::new(0., c, s);
            let end = (0.23 - 0.23 * (PI * t).sin()) * radius * (a * 3. + k).cos();
            let point = Vec3::new(
                length * (t - 0.5) + end,
                0.008 * (t * 4.1 + k).cos(),
                0.004 * (t * 8. + k).sin(),
            ) + d * r;
            let p = to_hammer(point);
            m.vertex(Vertex::new(p, d, Vec2::new(t, i as f32 / SIDES as f32), 5));
            if (x == 0 || x == RINGS) && i < SIDES {
                let j = usize::from(x == RINGS);
                caps[j].push(Vertex::new(
                    p,
                    Vec3::X * (2. * j as f32 - 1.),
                    Vec2::new(c, s) * 0.5 + 0.5,
                    5,
                ));
            }
        }
    }
    // grid U runs about the circumference, V along the axis.
    geology::grid(&mut m, 0, SIDES + 1, RINGS + 1);
    caps[0].reverse();
    for cap in caps {
        m.polygon(&cap);
    }
    m
}

fn sphere() -> Mesh {
    let mut m = Mesh::default();
    for j in 0..=24 {
        let v = j as f32 / 24.;
        let (h, r) = ((v - 0.5) * PI).sin_cos();
        for i in 0..=36 {
            let u = i as f32 / 36.;
            let n = (Vec2::from_angle(TAU * u) * r).extend(h);
            m.vertex(Vertex::new(n * 0.5, n, Vec2::new(u, v), 10));
        }
    }
    geology::grid(&mut m, 0, 37, 25);
    m
}

fn panel() -> Mesh {
    let mut m = Mesh::default();
    for y in 0..=22 {
        for x in 0..=24 {
            let u = x as f32 / 24.;
            let v = y as f32 / 22.;
            let p = Vec3::new(u - 0.5, 0.025 * (u * TAU * 4. + v).sin(), 0.5 - v);
            m.vertex(Vertex::new(p, Vec3::NEG_Y, Vec2::new(u, v), 7));
        }
    }
    geology::grid(&mut m, 0, 25, 23);
    m
}

fn block(name: &str, at: Vec3, size: Vec3, material: u32, locked: bool) -> Entity {
    let mut e = item(name, at, 0, material);
    e.scale = to_hammer(size);
    if locked {
        solid(&mut e, "steel", "box", false);
    } else {
        e.solid = false;
    }
    e
}

fn tubs(s: &mut Scene, z: f32) {
    let ball = mesh(s, sphere());
    for (i, phase) in Liquid::ALL.into_iter().enumerate() {
        let at = Vec3::new(0.94 + i as f32 * 0.548, -5.52, z + 0.194);
        let size = Vec3::new(0.465, 0.428, 0.354);
        let t = 0.023;
        let outer = size + Vec3::new(2. * t, 2. * t, 0.);
        let mut base = block(
            &format!("Чаша · {}", phase.name()),
            at - Vec3::Z * 0.105,
            Vec3::new(outer.x, outer.y, 0.21),
            9,
            true,
        );
        set(&mut base, "xsource_liquid", phase.key());
        set(&mut base, "xsource_fill", "0.69");
        set(&mut base, "xsource_depth", "0.354");
        set(&mut base, "xsource_wall", "0.023");
        s.entities.push(base);
        for (dir, w) in [
            (Vec3::X, Vec3::new(t, size.y, size.z)),
            (Vec3::Y, Vec3::new(outer.x, t, size.z)),
        ] {
            for sign in [-1., 1.] {
                let p = at + dir * ((size.dot(dir) + t) * sign * 0.5) + Vec3::Z * size.z * 0.5;
                s.entities.push(block("Эмаль", p, w, 9, true));
                for (offset, thick) in [(0.5 * size.z, 0.016), (-0.49 * size.z, 0.011)] {
                    s.entities.push(block(
                        "Латунная окантовка",
                        p + Vec3::Z * offset,
                        w.truncate().extend(thick) + Vec3::new(0.008, 0.008, 0.),
                        8,
                        false,
                    ));
                }
            }
        }
        let mut probe = item("Поплавок · 950 кг/м³", at + Vec3::Z * 0.293, ball, 10);
        probe.scale = to_hammer(Vec3::splat(0.144));
        solid(&mut probe, "plastic", "sphere", true);
        set(&mut probe, "coast_item", "float");
        s.entities.push(probe);
    }
}

pub fn camp() -> Scene {
    let mut s = beach();
    s.name = "Берег • Мастерская у воды".into();
    daylight(&mut s, 8.5);
    for (name, rgb, style) in [
        ("Хлопок · небелёный", 0xe6cf9e, COTTON),
        ("Латунь · патина", 0xd3a260, BRASS),
        ("Эмаль · глубокая синяя", 0x295363, ENAMEL),
        ("Буй · тёплый белый", 0xffedcd, FLOAT),
        ("Хлопок · индиго", 0x5e919b, COTTON),
    ] {
        let mut m = Material::new(name, rgb);
        m.style = style;
        s.materials.push(m);
    }
    s.entities.retain(|e| {
        let p = to_meters(e.pos);
        !(e.property("coast_item").is_some()
            && (0.32..4.53).contains(&p.x)
            && (-8.0..-4.11).contains(&p.y))
    });
    let ground = ground_from_scene(&s);
    let at = Vec2::new(2.40, -7.45);
    let feet = to_hammer(at.extend(ground.elevation(at)));
    s.camera.pos = feet + Vec3::Z * STAND_EYE;
    s.camera.yaw = 90.;
    s.camera.pitch = 19.;
    s.entities[1].pos = feet;
    s.entities[1].angles = Vec3::new(s.camera.pitch, s.camera.yaw, 0.);
    let height = ground.elevation(Vec2::new(2.4, -4.58));
    let z = height + 1.914;
    for (i, (x, len, pitch)) in [(0.97, 2.28, -90.), (3.83, 2.28, -90.), (2.4, 3.16, 0.)]
        .into_iter()
        .enumerate()
    {
        let m = mesh(&mut s, log(len, 0.047, i as u32));
        let p = Vec3::new(x, -4.58, if i == 2 { z } else { z - 1.026 });
        let mut e = item(
            if i == 2 {
                "Поперечина"
            } else {
                "Стойка"
            },
            p,
            m,
            5,
        );
        e.angles.x = pitch;
        solid(&mut e, "wood", "support_hull", false);
        set(&mut e, "xsource_timber", "1");
        s.entities.push(e);
    }
    let grid = mesh(&mut s, panel());
    for (i, x) in [1.745, 3.055].into_iter().enumerate() {
        let mut e = item(
            if i == 0 {
                "Полотно · индиго"
            } else {
                "Полотно · хлопок"
            },
            Vec3::new(x, -4.625, z - 0.658),
            grid,
            if i == 0 { 11 } else { 7 },
        );
        e.scale = to_hammer(Vec3::new(1.088, 1., 1.16));
        e.solid = false;
        set(&mut e, "xsource_fabric", "cotton");
        set(&mut e, "xsource_slack", "0.067");
        set(&mut e, "xsource_material", "cotton");
        s.entities.push(e);
        for side in [-1., 1.] {
            s.entities.push(block(
                "Прищепка",
                Vec3::new(x + side * 0.544, -4.633, z - 0.042),
                Vec3::new(0.025, 0.036, 0.133),
                8,
                false,
            ));
        }
    }
    let p = Vec2::new(3.405, -5.365);
    let bed = ground.elevation(p);
    let mut hearth = block(
        "Плита очага",
        p.extend(bed + 0.006),
        Vec3::new(0.984, 0.784, 0.132),
        3,
        true,
    );
    hearth.properties.retain(|(k, _)| k != "xsource_material");
    set(&mut hearth, "xsource_material", "limestone");
    s.entities.push(hearth);
    for i in 0..13 {
        let d = Vec2::from_angle(TAU * (i as f32 / 13.));
        let v = p + d * Vec2::new(0.55, 0.454);
        let m = mesh(
            &mut s,
            geology::stone(Vec3::new(0.245, 0.158, 0.153), 9867 * i + 43, 12, 3),
        );
        let mut rock = item("Камень очага", v.extend(bed + 0.108), m, 3);
        rock.angles.y = d.to_angle().to_degrees() + 90.;
        solid(&mut rock, "limestone", "support_hull", false);
        set(&mut rock, "coast_item", "stone");
        s.entities.push(rock);
    }
    for i in 0..6 {
        let m = mesh(&mut s, log(0.67 - 0.044 * (i / 2) as f32, 0.061, i + 84));
        let delta = if i % 2 == 0 { 0.12 } else { -0.12 };
        let off = if i / 2 == 1 { Vec2::X } else { Vec2::Y };
        let at = (p + off * delta).extend(bed + 0.152 + 0.142 * (i / 2) as f32);
        let mut e = item("Полено · сосна", at, m, 5);
        e.angles.y = if i / 2 == 1 { 84. } else { 5. * delta };
        solid(&mut e, "wood", "support_hull", true);
        set(&mut e, "coast_item", "wood");
        set(&mut e, "xsource_timber", "1");
        s.entities.push(e);
    }
    tubs(&mut s, ground.elevation(Vec2::new(1.5, -5.52)));
    s
}
