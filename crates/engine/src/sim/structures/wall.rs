//! An opt-in range fixture built from ordinary prop_physics entities.
//! Adjacent planks share the same slant cut at each joint. Every piece is
//! a closed convex prism and its mass comes from the actual collision hull.
use super::super::units::{to_hammer, to_meters};
use crate::{
    Entity, Kind, Material, Mesh, Scene, Texture, Vec2, Vec3, Vertex, rotation,
    wild::{Config, Landscape},
};
use std::sync::Arc;

const HALF: f32 = 1.65;
const POST: f32 = 1.36;
const ROW: f32 = 0.235;
const MID: f32 = 1.25;

fn hash(x: u32, y: u32) -> f32 {
    let mut h = x.wrapping_mul(0x93d7_65dd) ^ y.wrapping_mul(0x631e_72af);
    h = (h ^ (h >> 15)).wrapping_mul(0x85eb_ca6b);
    (h ^ (h >> 16)) as f32 / u32::MAX as f32
}

fn grain(p: Vec2) -> f32 {
    let f = p.fract();
    let w = f * f * (3. - 2. * f);
    let [x, y] = p.as_uvec2().to_array();
    let a = hash(x, y) * (1. - w.x) + hash(x + 1, y) * w.x;
    let b = hash(x, y + 1) * (1. - w.x) + hash(x + 1, y + 1) * w.x;
    a + (b - a) * w.y
}

// Common UV frame across all cut faces. Chipped paint, knots, end checks
// and nail heads stay in place when a piece is detached.
fn timber() -> Material {
    const W: u32 = 1536;
    const H: u32 = 1024;
    let mut pixels = Vec::with_capacity((W * H * 4) as usize);
    for j in 0..H {
        let v = (j as f32 + 0.5) / H as f32;
        let row = (v * 8.) as u32;
        let t = (v * 8.).fract();
        for i in 0..W {
            let u = (i as f32 + 0.5) / W as f32;
            let position = Vec2::new((u - 0.5) * 2. * HALF, (v - 0.5) * 8. * ROW);
            let knot = Vec2::new((u - hash(row, 347)) * 14., (t - hash(row, 83)) * 5.).length();
            let phase =
                v * 218. + grain(Vec2::new(u * 5., v * 54.)) * 1.8 + 1.6 * (-knot * knot).exp();
            let cut = grain(Vec2::new(u * 23., phase * 2.7));
            let hair = grain(Vec2::new(u * 91., phase * 5.2));
            let weather = grain(Vec2::new(u * 13., v * 21.));
            let fleck = hash(i, j);
            let ridge = (phase * 3.1).sin().abs().powi(8);
            let tone = 0.38
                + cut * 0.26
                + hair * 0.39
                + weather * 0.25
                + fleck * 0.26
                + hash(931, row) * 0.16
                - ridge * 0.19;
            let mut color =
                Vec3::new(145., 109., 75.).lerp(Vec3::new(158., 148., 126.), weather) * tone;
            color *= 1. - 0.65 * (-4. * knot * knot).exp();
            if t.min(1. - t) < 0.065 {
                color *= 0.63 + 0.29 * fleck;
            }
            if cut < 0.18 {
                color *= 0.61;
            }
            let radius = position.length() + (fleck - 0.5) * 0.019;
            let stripe = (radius - 0.51).abs() < 0.039 || (radius - 0.30).abs() < 0.012;
            let mark = radius < 0.145
                || ((position.x.abs() < 0.012 || position.y.abs() < 0.012)
                    && (0.44..0.65).contains(&radius));
            if (stripe || mark) && cut * 0.78 + hair * 0.42 + fleck > 0.48 {
                let paint = if stripe {
                    Vec3::new(230., 221., 194.)
                } else {
                    Vec3::new(213., 68., 19.)
                };
                color = color.lerp(paint, 0.57 + fleck * 0.36);
            }
            let nail = Vec2::new(position.x.abs() - POST, ((t - 0.5).abs() - 0.24) * ROW);
            if nail.length() < 0.012 {
                color = Vec3::splat(35. + (nail.y * 75. + 0.5).clamp(0., 1.) * 80.);
            }
            pixels.extend(color.to_array().map(|f| f.clamp(0., 255.) as u8));
            pixels.push(255);
        }
    }
    let mut m = Material::new("range/oak", 0xffffff);
    m.texture = Some(Arc::new(Texture {
        width: W,
        height: H,
        pixels,
    }));
    m.roughness = 0.91;
    m
}

fn segment(cuts: [[f32; 2]; 2], row: u32, mat: u32) -> (Mesh, Vec3) {
    let bottom = (row as f32 - 4.) * ROW + 0.004;
    let top = bottom + ROW - 0.008;
    let yz = [
        Vec2::new(cuts[0][0], bottom),
        Vec2::new(cuts[1][0], bottom),
        Vec2::new(cuts[1][1], top),
        Vec2::new(cuts[0][1], top),
    ];
    let mut m = Mesh::default();
    let corner = |k: usize, x: f32| to_hammer(Vec3::new(x, yz[k].x, yz[k].y));
    let vertex = |k: usize, x: f32, n: Vec3| {
        let uv = Vec2::new(yz[k].x / (2. * HALF) + 0.5, 0.5 + yz[k].y / (8. * ROW));
        Vertex::new(corner(k, x), n, uv, mat)
    };
    for side in [-1., 1.] {
        let mut face = [0, 1, 2, 3].map(|k| vertex(k, side * 0.028, Vec3::X * side));
        if side < 0. {
            face.reverse();
        }
        m.polygon(&face);
    }
    for i in 0..4 {
        let j = (i + 1) % 4;
        let edge = corner(j, 0.) - corner(i, 0.);
        let n = edge.cross(Vec3::X).normalize();
        let mut side = [
            vertex(i, -0.028, n),
            vertex(j, -0.028, n),
            vertex(j, 0.028, n),
            vertex(i, 0.028, n),
        ];
        for v in &mut side {
            v.uv = Vec2::new(
                0.06 + to_meters(v.pos.y) * 0.03,
                0.13 + to_meters(v.pos.x) * 0.15,
            );
        }
        m.polygon(&side);
    }
    let center = m.recenter();
    (m, to_meters(center))
}

fn bond(e: &mut Entity, group: &str, name: String, links: String, anchor: bool, limit: f32) {
    e.properties = vec![
        ("classname".into(), "prop_physics".into()),
        ("spawnflags".into(), "8".into()),
        ("xsource_material".into(), "wood".into()),
        ("xsource_structure".into(), group.into()),
        ("xsource_member".into(), name),
        ("xsource_links".into(), links),
        ("xsource_anchor".into(), u8::from(anchor).to_string()),
        ("xsource_strength".into(), limit.to_string()),
    ];
}

/// Add a panel at the selected landmark before starting the simulation.
/// Returns the centre for the initial camera, in Hammer units.
pub fn place_barricade(s: &mut Scene) -> anyhow::Result<Vec3> {
    let config = Config::from_scene(s).ok_or_else(|| anyhow::anyhow!("Для щита нужна долина"))?;
    let world = Landscape::shared(config).map_err(anyhow::Error::msg)?;
    let spawn = s
        .spawn()
        .ok_or_else(|| anyhow::anyhow!("Точка старта не найдена"))?;
    let feet = to_meters(spawn.pos);
    let yaw = Vec3::Y * spawn.angles.y;
    let q = rotation(yaw);
    let xy = (feet + q * Vec3::X * 7.6).truncate();
    anyhow::ensure!(
        xy.abs().max_element() + 3. < world.extent()
            && !s
                .entities
                .iter()
                .any(|e| e.property("xsource_structure") == Some("range_wall")),
        "Не удалось поставить щит"
    );
    let a = world.at(xy);
    let center = xy.extend(a.h.max(a.water) + MID);
    let mat = s.materials.len() as u32;
    s.materials.push(timber());
    s.materials.push(Material::new("range/posts", 0x6a4830));
    for (name, y) in [("left", -POST), ("right", POST)] {
        let base = center + q * Vec3::new(0.099, y, 0.);
        let bottom = world.at(base.truncate()).h - 0.11;
        let top = center.z + ROW * 4. + 0.08;
        let h = (top - bottom).clamp(0.15, 12.);
        let p = base.truncate().extend(top - h * 0.5);
        let mut e = Entity::block(
            "Стойка",
            to_hammer(p),
            to_hammer(Vec3::new(0.14, 0.14, h)),
            mat + 1,
        );
        e.kind = Kind::Prop;
        e.angles = yaw;
        bond(&mut e, "range_wall", name.into(), String::new(), true, 154.);
        s.entities.push(e);
    }
    for row in 0..8 {
        let mut cuts = vec![[-HALF; 2]];
        for k in 1..7 {
            let at = HALF * ((k as f32) / 3.5 - 1.) + 0.187 * (hash(k, row + 324) - 0.5);
            let angle = (hash(k + 765, row) - 0.5) * 0.185;
            cuts.push([at + angle, at - angle]);
        }
        cuts.push([HALF; 2]);
        for (k, c) in cuts.windows(2).enumerate() {
            let (m, p) = segment([c[0], c[1]], row, mat);
            let mut e = Entity::new("Доска", Kind::Prop, to_hammer(center + q * p));
            e.mesh = Some(s.meshes.len());
            s.meshes.push(Arc::new(m));
            e.angles = yaw;
            let mut links = if k == 0 {
                "left".to_owned()
            } else {
                format!("{row}_{}", k - 1)
            };
            if k == 6 {
                links.push_str(" right");
            }
            bond(
                &mut e,
                "range_wall",
                format!("{row}_{k}"),
                links,
                false,
                39. + hash(k as u32, row + 42) * 37.,
            );
            s.entities.push(e);
        }
    }
    Ok(to_hammer(center))
}
