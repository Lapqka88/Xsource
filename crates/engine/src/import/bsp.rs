use super::{Builder, skip_material, vmf::terrain};
use crate::{Entity, Kind, Mesh, Texture, Vertex};
use anyhow::{Context, Result, bail, ensure};
use glam::{Vec2, Vec3, Vec4};
use std::{collections::BTreeMap, sync::Arc};
use vformats::{
    Limits,
    bsp::{self, ColorRgbExp, Face, texture_flags as flags},
};

// Pack each face's first light style into an atlas. RGB is square-root
// encoded to keep shadow detail while reserving headroom for HDR texels.
struct Atlas {
    w: usize,
    x: usize,
    y: usize,
    h: usize,
    data: Vec<u8>,
}
impl Atlas {
    fn new() -> Self {
        Self {
            w: 4096,
            x: 0,
            y: 0,
            h: 0,
            data: vec![],
        }
    }
    fn insert(&mut self, face: &Face, light: &[ColorRgbExp]) -> Option<(Vec2, Vec2)> {
        if face.light_offset < 0 || face.lightmap_size.iter().any(|&s| !(0..2048).contains(&s)) {
            return None;
        }
        let start = face.light_offset as usize / 4;
        let [w, h] = face.lightmap_size.map(|s| s as usize + 1);
        let block = light.get(start..start + w * h)?;
        if self.x + w > self.w {
            self.x = 0;
            self.y += self.h;
            self.h = 0;
        }
        if self.y + h > 4096 {
            return None;
        }
        let origin = Vec2::new(self.x as f32, self.y as f32) + 0.5;
        self.h = self.h.max(h);
        self.data.resize(self.w * (self.y + self.h) * 4, 0);
        for (j, row) in block.chunks_exact(w).enumerate() {
            let start = ((self.y + j) * self.w + self.x) * 4;
            for (s, d) in row.iter().zip(self.data[start..].as_chunks_mut::<4>().0) {
                let scale = (s.exponent as f32).exp2() * 0.25;
                for (i, c) in [s.r, s.g, s.b].into_iter().enumerate() {
                    d[i] = ((c as f32 * scale).sqrt() * 255.).round() as u8;
                }
                d[3] = 255;
            }
        }
        self.x += w;
        Some((origin, Vec2::new(w as f32 - 1., h as f32 - 1.)))
    }
    fn finish(self) -> Option<Arc<Texture>> {
        (!self.data.is_empty()).then(|| {
            Arc::new(Texture {
                width: self.w as u32,
                height: (self.y + self.h) as u32,
                pixels: self.data,
            })
        })
    }
}
fn project(pos: Vec3, a: [[f32; 4]; 2]) -> Vec2 {
    let p = pos.extend(1.);
    Vec2::new(p.dot(Vec4::from_array(a[0])), p.dot(Vec4::from_array(a[1])))
}
fn face_points(
    f: &Face,
    edges: &[[u16; 2]],
    surf: &[i32],
    points: &[[f32; 3]],
) -> Option<Vec<Vec3>> {
    if f.first_edge < 0 || !(3..=4096).contains(&f.edge_count) {
        return None;
    }
    let i = f.first_edge as usize;
    surf.get(i..i + f.edge_count as usize)?
        .iter()
        .map(|s| {
            let pair = edges.get(s.unsigned_abs() as usize)?;
            let v = pair[usize::from(*s < 0)];
            Some(Vec3::from_array(*points.get(v as usize)?))
        })
        .collect()
}
fn mesh_entity(b: &mut Builder, mut m: Mesh, mut e: Entity) {
    if m.indices.is_empty() {
        return;
    }
    e.pos += m.recenter();
    e.mesh = Some(b.push_mesh(m));
    b.scene.entities.push(e);
}
pub(super) fn load(b: &mut Builder, data: &[u8]) -> Result<()> {
    if data.starts_with(&30_i32.to_le_bytes()) {
        bail!("GoldSrc BSP 30. Нужна карта Source 1 (VBSP 19–21).");
    }
    let l = Limits::default();
    let header = bsp::parse(data, &l)?;
    let mut hdr = Vec::new();
    // On HDR-only builds the normal face lump may be absent, or have
    // different offsets. Keep the matching lighting/face pair together.
    let use_hdr = header.lump(53).is_some_and(|v| !v.is_empty())
        && header.lump(58).is_some_and(|v| !v.is_empty());
    let map = if use_hdr {
        hdr.extend_from_slice(data);
        hdr.copy_within(8 + 58 * 16..8 + 59 * 16, 8 + 7 * 16);
        bsp::parse(&hdr, &l)?
    } else {
        header
    };
    let points = map.vertices(&l)?;
    let planes = map.planes(&l)?;
    let edges = map.edges(&l)?;
    let surf = map.surfedges(&l)?;
    let faces = map.faces(&l)?;
    let infos = map.texinfos(&l)?;
    let tex = map.texdatas(&l)?;
    let names = map.texdata_strings(&l)?;
    let disps = map.displacement_infos(&l).unwrap_or_default();
    let dverts = map.displacement_verts(&l).unwrap_or_default();
    let lighting = if use_hdr {
        map.lighting_hdr(&l)
    } else {
        map.lighting(&l)
    }
    .unwrap_or_default();
    let models = map.models(&l)?;
    let mut atlas = Atlas::new();
    if let Some(pak) = map.lump(40)
        && let Err(e) = b.fs.embed(pak)
    {
        b.scene.notes.push(format!("BSP PAK: {e}"));
    }
    let mut objects = BTreeMap::new();
    match map.entities(&l) {
        Ok(entities) => {
            for doc in entities {
                let e = b.entity_from_kv(&doc);
                if e.property("classname") == Some("worldspawn") {
                    continue;
                }
                if let Some(n) = e
                    .property("model")
                    .and_then(|m| m.strip_prefix('*'))
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    objects.insert(n, e);
                } else {
                    b.scene.entities.push(e);
                }
            }
        }
        Err(e) => b.scene.notes.push(format!("Entities: {e}")),
    }
    let mut count = 0;
    let mut terrain_count = 0;
    let mut chunks = BTreeMap::<[i32; 3], Mesh>::new();
    ensure!(!models.is_empty(), "BSP без worldspawn");
    for (i, model) in models.iter().enumerate() {
        let mut sub = Mesh::default();
        let mut parent = objects
            .remove(&i)
            .unwrap_or_else(|| Entity::new(format!("*{i}"), Kind::Brush, Vec3::ZERO));
        let first = usize::try_from(model.first_face).context("Bad first face")?;
        let len = usize::try_from(model.face_count).context("Bad face count")?;
        let Some(list) = faces.get(first..first + len) else {
            continue;
        };
        for f in list {
            let Some(info) = infos.get(f.texinfo as usize) else {
                continue;
            };
            if info.flags & (flags::SKY | flags::SKY2D | flags::NODRAW) != 0 {
                continue;
            }
            let Some(t) = tex.get(info.texdata as usize) else {
                continue;
            };
            let Some(name) = names.get(t.name_index as usize) else {
                continue;
            };
            if skip_material(name) && parent.kind != Kind::Trigger {
                continue;
            }
            let Some(positions) = face_points(f, &edges, &surf, &points) else {
                continue;
            };
            let Some(p) = planes.get(f.plane as usize) else {
                continue;
            };
            let normal = Vec3::from_array(p.normal) * if f.side != 0 { -1. } else { 1. };
            let material = b.material(name);
            let size = Vec2::new(t.width.max(1) as f32, t.height.max(1) as f32);
            let mins = Vec2::new(f.lightmap_mins[0] as f32, f.lightmap_mins[1] as f32);
            let light = atlas.insert(f, &lighting);
            let vs = positions
                .iter()
                .map(|&pos| {
                    let uv = project(pos, info.texture_vecs) / size;
                    let lm = light.map_or(Vec2::splat(-1.), |(base, limit)| {
                        base + (project(pos, info.lightmap_vecs) - mins).clamp(Vec2::ZERO, limit)
                    });
                    Vertex {
                        pos,
                        normal,
                        uv,
                        lm,
                        material,
                    }
                })
                .collect::<Vec<_>>();
            let target = if i == 0 {
                let key = (positions[0] / 1024.).floor().as_ivec3().to_array();
                chunks.entry(key).or_default()
            } else {
                &mut sub
            };
            if let Some(d) = disps.get(f.displacement as usize)
                && vs.len() == 4
                && (2..=4).contains(&d.power)
                && d.vert_start >= 0
            {
                let n = (1 << d.power) + 1;
                let start = d.vert_start as usize;
                if let Some(block) = dverts.get(start..start + n * n) {
                    let offsets = block
                        .iter()
                        .map(|v| Vec3::from_array(v.vector) * v.dist)
                        .collect::<Vec<_>>();
                    terrain(
                        target,
                        [vs[0], vs[1], vs[2], vs[3]],
                        Vec3::from_array(d.start_position),
                        n,
                        &offsets,
                    );
                    terrain_count += 1;
                    continue;
                }
            }
            target.polygon(&vs);
            count += 1;
        }
        if i != 0 {
            // BSP submodels are stored relative to their entity origins.
            if parent.kind == Kind::Point {
                parent.kind = Kind::Brush;
                parent.solid = true;
            }
            if parent.kind == Kind::Trigger {
                parent.hidden = true;
            }
            let preserve_pivot = parent.property("classname").is_some_and(|c| {
                c.eq_ignore_ascii_case("func_door_rotating")
                    || c.eq_ignore_ascii_case("func_tracktrain")
                    || c.eq_ignore_ascii_case("func_rotating")
            });
            if preserve_pivot {
                if !sub.indices.is_empty() {
                    parent.mesh = Some(b.push_mesh(sub));
                    b.scene.entities.push(parent);
                }
            } else {
                let center = sub.bounds.center();
                if center.is_finite() {
                    parent.pos += crate::rotation(parent.angles) * center - center;
                }
                mesh_entity(b, sub, parent);
            }
        }
    }
    for ([x, y, z], chunk) in chunks {
        mesh_entity(
            b,
            chunk,
            Entity::new(format!("Сектор {x} {y} {z}"), Kind::World, Vec3::ZERO),
        );
    }
    match map.static_props(&l) {
        Ok(Some(props)) => {
            for p in props.props {
                let Some(path) = props.models.get(p.model_index as usize) else {
                    continue;
                };
                let Ok(id) = b.model(path, p.skin.max(0) as usize, 0) else {
                    continue;
                };
                let mut e = Entity::new(
                    path.rsplit(['/', '\\']).next().unwrap_or(path),
                    Kind::Prop,
                    p.origin.into(),
                );
                e.properties = vec![
                    ("model".into(), path.clone()),
                    ("skin".into(), p.skin.to_string()),
                ];
                e.angles = p.angles.into();
                e.scale = Vec3::splat(p.uniform_scale.unwrap_or(1.).clamp(0.001, 100.));
                e.solid = p.solid != 0;
                e.mesh = Some(id);
                if let Some([r, g, bl, _]) = p.diffuse_modulation {
                    e.tint = Vec3::new(r as f32, g as f32, bl as f32) / 255.;
                }
                b.scene.entities.push(e);
            }
        }
        Err(e) => b.scene.notes.push(format!("Static props: {e}")),
        Ok(None) => {}
    }
    b.scene.lightmap = atlas.finish();
    b.scene.notes.insert(
        0,
        format!(
            "VBSP v{}  •  {count} граней  •  {terrain_count} участков рельефа  •  {}",
            map.version(),
            if use_hdr { "HDR" } else { "LDR" }
        ),
    );
    if b.scene.lightmap.is_some() {
        b.scene.sunlight = 1.2;
    }
    Ok(())
}
