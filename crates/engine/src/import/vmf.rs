use super::{
    Builder, Kv, apply_brush_entity_flags, is_hidden_nonsolid_brush, is_ladder_brush, numbers,
    preserve_brush_pivot, skip_material, vector,
};
use crate::{Bounds, Entity, Hull, Kind, Mesh, Vertex, Volume};
use anyhow::{Context, Result, ensure};
use glam::{DVec3, Vec2, Vec3};
use vformats::{Limits, keyvalues};

struct Plane<'a, 'b> {
    n: Vec3,
    d: f32,
    doc: &'a Kv<'b>,
}
fn plane<'a, 'b>(doc: &'a Kv<'b>) -> Option<Plane<'a, 'b>> {
    let mut vals = numbers(doc.get_str("plane")?);
    let mut point = || Some(Vec3::new(vals.next()?, vals.next()?, vals.next()?));
    let (a, b, c) = (point()?, point()?, point()?);
    // Hammer records points clockwise as seen from outside the solid.
    let n = (c - a).cross(b - a).try_normalize()?;
    Some(Plane {
        n,
        d: n.dot(a),
        doc,
    })
}
fn clip(points: Vec<DVec3>, plane: &Plane) -> Vec<DVec3> {
    let mut out = Vec::new();
    let Some(&mut_prev) = points.last() else {
        return out;
    };
    let mut prev = mut_prev;
    let mut d0 = plane.n.as_dvec3().dot(prev) - plane.d as f64;
    for cur in points {
        let d1 = plane.n.as_dvec3().dot(cur) - plane.d as f64;
        if (d0 > 0.001) != (d1 > 0.001) {
            out.push(prev.lerp(cur, (d0 / (d0 - d1)).clamp(0., 1.)));
        }
        if d1 <= 0.001 {
            out.push(cur);
        }
        prev = cur;
        d0 = d1;
    }
    out.dedup_by(|a, b| a.distance_squared(*b) < 0.0001);
    if out.len() > 2 && out[0].distance_squared(*out.last().unwrap()) < 0.0001 {
        out.pop();
    }
    out
}
fn corners(planes: &[Plane], i: usize) -> Vec<Vec3> {
    let p = &planes[i];
    let u = p.n.any_orthonormal_vector();
    let v = p.n.cross(u);
    let mut poly = [-u - v, u - v, u + v, -u + v]
        .map(|d| p.n.as_dvec3() * p.d as f64 + d.as_dvec3() * 65536.)
        .to_vec();
    for (j, other) in planes.iter().enumerate() {
        if i != j {
            poly = clip(poly, other);
        }
        if poly.len() < 3 {
            return vec![];
        }
    }
    poly.into_iter().map(|p| p.as_vec3()).collect()
}
fn axis(doc: &Kv, key: &str, default: Vec3) -> (Vec3, f32) {
    let Some(s) = doc.get_str(key) else {
        return (default * 4., 0.);
    };
    let mut vals = numbers(s).skip(3);
    let shift = vals.next().unwrap_or(0.);
    let scale = vals.next().filter(|s| s.abs() > 0.00001).unwrap_or(0.25);
    (vector(s).unwrap_or(default) / scale, shift)
}

pub(super) fn terrain(
    mesh: &mut Mesh,
    corners: [Vertex; 4],
    start: Vec3,
    side: usize,
    offsets: &[Vec3],
) {
    if offsets.len() < side * side || side < 2 {
        return;
    }
    let first = (0..4)
        .min_by(|&i, &j| {
            corners[i]
                .pos
                .distance_squared(start)
                .total_cmp(&corners[j].pos.distance_squared(start))
        })
        .unwrap();
    let [a, mut b, c, mut d] = [0, 1, 2, 3].map(|i| corners[(first + i) % 4]);
    // BSP surfedges and clipped VMF brushes traverse the base quad in
    // opposite directions. Make the first row point along the same edge
    // in both formats, keeping UVs and the lightmap attached to corners.
    if (b.pos - a.pos).cross(d.pos - a.pos).dot(a.normal) < 0. {
        std::mem::swap(&mut b, &mut d);
    }
    let base = mesh.vertices.len() as u32;
    for y in 0..side {
        for x in 0..side {
            let u = x as f32 / (side - 1) as f32;
            let v = y as f32 / (side - 1) as f32;
            let pos = a.pos.lerp(b.pos, u).lerp(d.pos.lerp(c.pos, u), v) + offsets[y * side + x];
            let uv = a.uv.lerp(b.uv, u).lerp(d.uv.lerp(c.uv, u), v);
            let lm = a.lm.lerp(b.lm, u).lerp(d.lm.lerp(c.lm, u), v);
            mesh.vertex(Vertex {
                pos,
                uv,
                lm,
                normal: Vec3::ZERO,
                material: a.material,
            });
            if x == 0 || y == 0 {
                continue;
            }
            let r = base + (y * side + x) as u32;
            let s = side as u32;
            let faces = if (x + y) % 2 == 0 {
                [[r - s - 1, r - s, r], [r - s - 1, r, r - 1]]
            } else {
                [[r - s - 1, r - s, r - 1], [r - 1, r - s, r]]
            };
            for tri in faces {
                let [p, q, t] = tri.map(|i| mesh.vertices[i as usize].pos);
                let mut n = (q - p).cross(t - p).normalize_or_zero();
                if n.dot(a.normal) < 0. {
                    n = -n;
                }
                for i in tri {
                    mesh.vertices[i as usize].normal += n;
                }
                mesh.indices.extend(tri);
            }
        }
    }
    for v in &mut mesh.vertices[base as usize..] {
        v.normal = v.normal.try_normalize().unwrap_or(a.normal);
    }
}

fn displace(mesh: &mut Mesh, vertices: &[Vertex], disp: &Kv) -> Option<()> {
    let power = disp.get_str("power")?.parse::<usize>().ok()?;
    if !(2..=4).contains(&power) {
        return None;
    }
    let n = (1 << power) + 1;
    let start = vector(disp.get_str("startposition")?)?;
    let normals = disp.blocks("normals").next()?;
    let distances = disp.blocks("distances").next()?;
    let elevation = super::scalar(disp, "elevation", 0.);
    let mut offsets = Vec::new();
    for y in 0..n {
        let k = format!("row{y}");
        let mut ns = numbers(normals.get_str(&k)?);
        let mut ds = numbers(distances.get_str(&k)?);
        for _ in 0..n {
            offsets.push(
                Vec3::new(ns.next()?, ns.next()?, ns.next()?) * ds.next()?
                    + vertices[0].normal * elevation,
            );
        }
    }
    terrain(mesh, vertices.try_into().ok()?, start, n, &offsets);
    Some(())
}

// A clip has no render triangles. Keep its actual half-spaces so a ramp
// doesn't turn into an invisible rectangular wall. Never bake a submodel.
fn tool_volume(planes: &[Plane], polygons: &[Vec<Vec3>]) -> Option<Hull> {
    let classify = |p: &Plane| match p
        .doc
        .get_str("material")?
        .replace('\\', "/")
        .to_ascii_lowercase()
        .as_str()
    {
        "tools/toolsplayerclip" | "tools/toolsclip" => Some(Volume::PlayerClip),
        "tools/toolsnodraw" => Some(Volume::Solid),
        _ => None,
    };
    let kind = classify(planes.first()?)?;
    if !planes.iter().all(|p| classify(p) == Some(kind)) {
        return None;
    }
    let mut bounds = Bounds::default();
    for &point in polygons.iter().flatten() {
        // An open solid can retain vertices of the temporary clipping quad.
        if !point.is_finite() || point.abs().max_element() > 32768. {
            return None;
        }
        bounds.include(point);
    }
    (bounds.min.cmplt(bounds.max).all() && polygons.iter().filter(|p| p.len() >= 3).count() >= 4)
        .then(|| Hull {
            bounds,
            kind,
            planes: planes.iter().map(|p| p.n.extend(p.d)).collect(),
        })
}

fn solid(b: &mut Builder, doc: &Kv, parent: Option<&Entity>) -> bool {
    let mut planes = doc.blocks("side").filter_map(plane).collect::<Vec<_>>();
    if !(4..=256).contains(&planes.len()) {
        return false;
    }
    let mut polygons = (0..planes.len())
        .map(|i| corners(&planes, i))
        .collect::<Vec<_>>();
    if polygons.iter().all(Vec::is_empty) {
        for p in &mut planes {
            p.n = -p.n;
            p.d = -p.d;
        }
        polygons = (0..planes.len()).map(|i| corners(&planes, i)).collect();
    }
    let mut mesh = Mesh::default();
    let has_disp = planes.iter().any(|p| p.doc.get("dispinfo").is_some());
    if parent.is_none()
        && !has_disp
        && let Some(hull) = tool_volume(&planes, &polygons)
    {
        std::sync::Arc::make_mut(&mut b.scene.space)
            .hulls
            .push(hull);
        return true;
    }
    let mut invisible = true;
    for (side, points) in planes.iter().zip(polygons) {
        if points.len() < 3 {
            continue;
        }
        let mat = side
            .doc
            .get_str("material")
            .unwrap_or("dev/dev_measuregeneric01");
        let hidden = skip_material(mat);
        if has_disp && side.doc.get("dispinfo").is_none() {
            continue;
        }
        invisible &= hidden;
        let id = if hidden { 0 } else { b.material(mat) };
        let (u, x) = axis(side.doc, "uaxis", Vec3::X);
        let (v, y) = axis(side.doc, "vaxis", Vec3::NEG_Y);
        let vertices = points
            .into_iter()
            .map(|p| Vertex::new(p, side.n, Vec2::new(p.dot(u) + x, p.dot(v) + y), id))
            .collect::<Vec<_>>();
        if let Some(d) = side.doc.blocks("dispinfo").next()
            && displace(&mut mesh, &vertices, d).is_some()
        {
            continue;
        }
        if !hidden
            || parent.is_some_and(|e| {
                e.kind == Kind::Trigger || is_ladder_brush(e.property("classname").unwrap_or(""))
            })
        {
            mesh.polygon(&vertices);
        }
    }
    if mesh.indices.is_empty() {
        return invisible;
    }
    let preserve_pivot = parent.is_some_and(|p| {
        p.property("origin").is_some() && p.property("classname").is_some_and(preserve_brush_pivot)
    });
    let mut e = parent.cloned().unwrap_or_else(|| {
        Entity::new(
            format!("Браш {}", doc.get_str("id").unwrap_or("?")),
            Kind::Brush,
            Vec3::ZERO,
        )
    });
    if preserve_pivot {
        let origin = e.pos;
        for v in &mut mesh.vertices {
            v.pos -= origin;
        }
        mesh.bounds.min -= origin;
        mesh.bounds.max -= origin;
    } else {
        let pos = mesh.recenter();
        e.pos = pos;
        e.angles = Vec3::ZERO;
    }
    e.mesh = Some(b.push_mesh(mesh));
    apply_brush_entity_flags(&mut e);
    if parent.is_none() && invisible {
        e.hidden = true;
        e.solid = planes.iter().any(|plane| {
            matches!(
                plane
                    .doc
                    .get_str("material")
                    .unwrap_or("")
                    .to_ascii_lowercase()
                    .as_str(),
                "tools/toolsplayerclip"
                    | "tools/toolsclip"
                    | "tools/toolsnodraw"
                    | "tools/toolsblockbullets"
            )
        });
    }
    b.scene.entities.push(e);
    true
}
pub(super) fn load(b: &mut Builder, data: &[u8]) -> Result<()> {
    let input = String::from_utf8_lossy(data);
    let doc = keyvalues::parse(
        input.trim_start_matches('\u{feff}').trim_end_matches('\0'),
        &Limits {
            max_entries: 4_000_000,
            ..Default::default()
        },
    )?;
    let world = doc.blocks("world").next().context("VMF без блока world")?;
    b.load_sky(world.get_str("skyname").unwrap_or(""));
    let mut skipped = 0;
    for item in world.blocks("solid") {
        if !solid(b, item, None) {
            skipped += 1;
        }
    }
    for kv in doc.blocks("entity") {
        let mut entity = b.entity_from_kv(kv);
        let class = entity.property("classname").unwrap_or("").to_owned();
        if kv.blocks("solid").next().is_some() {
            if is_hidden_nonsolid_brush(&class) {
                entity.hidden = true;
                entity.solid = false;
                b.scene.entities.push(entity);
            } else {
                for item in kv.blocks("solid") {
                    if !solid(b, item, Some(&entity)) {
                        skipped += 1;
                    }
                }
            }
        } else {
            b.scene.entities.push(entity);
        }
    }
    b.scene
        .notes
        .push(format!("VMF  •  пропущено некорректных брашей: {skipped}"));
    ensure!(
        b.scene.meshes.len() > 2 || !b.scene.entities.is_empty() || !b.scene.space.hulls.is_empty(),
        "В карте VMF нет доступных объектов"
    );
    Ok(())
}

#[cfg(test)]
mod terrain_tests {
    use super::*;

    #[test]
    fn tool_only_world_brush_keeps_its_sloped_collision_and_mask() {
        use crate::{Volume, import, sim::Simulation};
        for (name, kind) in [
            ("TOOLS\\TOOLSPLAYERCLIP", Some(Volume::PlayerClip)),
            ("tools/toolsnodraw", Some(Volume::Solid)),
            ("tools/toolsskip", None),
        ] {
            let mut fs = import::Content::default();
            let mut vmf = String::from("world { solid {");
            for plane in [
                "(0 0 0) (128 0 0) (128 128 0)",
                "(0 128 128) (128 128 0) (128 0 0)",
                "(0 0 0) (0 128 0) (0 128 128)",
                "(0 0 0) (0 0 128) (128 0 0)",
                "(0 128 0) (128 128 0) (0 128 128)",
            ] {
                vmf.push_str(&format!(
                    r#" side {{ "plane" "{plane}" "material" "{name}" }}"#
                ));
            }
            vmf.push_str(r#" } } entity { "classname" "info_player_start" "origin" "-100 0 0" }"#);
            fs.add("clip.vmf", vmf.into_bytes());
            let scene = import::open(fs, "clip.vmf").unwrap();
            assert_eq!(scene.triangles(), 0);
            assert_eq!(scene.space.hulls.first().map(|h| h.kind), kind);
            let sim = Simulation::start(&scene);
            assert_eq!(
                sim.can_place_player(&scene, Vec3::new(32., 64., 64.), false),
                kind.is_none()
            );
            assert!(sim.can_place_player(&scene, Vec3::new(100., 64., 64.), false));
        }
    }

    #[test]
    fn bsp_and_vmf_windings_keep_the_same_displacement_rows() {
        let vertex = |x: f32, y: f32| Vertex {
            pos: Vec3::new(x, y, 0.),
            normal: Vec3::Z,
            uv: Vec2::new(x, y),
            lm: Vec2::new(x / 2., y / 2.),
            material: 1,
        };
        let [a, b, c, d] = [
            vertex(0., 0.),
            vertex(8., 0.),
            vertex(8., 4.),
            vertex(0., 4.),
        ];
        let mut offsets = [Vec3::ZERO; 25];
        offsets[1] = Vec3::Z * 2.;
        offsets[5] = Vec3::Z * 3.;
        for corners in [[c, d, a, b], [b, a, d, c]] {
            let mut mesh = Mesh::default();
            terrain(&mut mesh, corners, a.pos, 5, &offsets);
            assert_eq!(mesh.vertices[1].pos, Vec3::new(2., 0., 2.));
            assert_eq!(mesh.vertices[5].pos, Vec3::new(0., 1., 3.));
            assert_eq!(mesh.vertices[1].uv, Vec2::new(2., 0.));
            assert_eq!(mesh.vertices[5].lm, Vec2::new(0., 0.5));
            assert!(mesh.vertices.iter().all(|v| v.normal.z > 0.));
            assert_eq!(mesh.indices.len(), 4 * 4 * 6);
        }
    }
}
