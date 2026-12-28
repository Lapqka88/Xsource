use super::{Builder, Content, vector};
use crate::{Material, Mesh, Texture, Vertex};
use anyhow::{Context, Result, bail, ensure};
use glam::Vec3;
use rayon::prelude::*;
use std::{collections::HashMap, sync::Arc};
use vformats::{Limits, mdl, phy, vmt, vtf};

/// Read only declarative fields from a local weapon KeyValues file. Do not
/// evaluate commands, includes, conditions or code supplied by a mod.
pub(super) fn weapon_fields(fs: &Content, class: &str) -> Vec<(String, String)> {
    if !class.starts_with("weapon_")
        || class.len() > 96
        || !class
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_')
    {
        return vec![];
    }
    let Ok(bytes) = fs.read(&format!("scripts/{class}.txt")) else {
        return vec![];
    };
    if bytes.len() > 128 * 1024 {
        return vec![];
    }
    let text = String::from_utf8_lossy(&bytes);
    let Ok(doc) = vformats::keyvalues::parse(text.trim_end_matches('\0'), &Limits::default())
    else {
        return vec![];
    };
    let Some(data) = doc.blocks("weapondata").next() else {
        return vec![];
    };
    let mut fields = Vec::new();
    for key in [
        "worldmodel",
        "viewmodel",
        "clip_size",
        "default_clip",
        "primary_ammo",
        "bucket",
        "damage",
        "fire_rate",
    ] {
        if let Some(v) = data
            .get_str(key)
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.len() < 256)
        {
            fields.push((format!("xsource_{key}"), v.to_owned()));
        }
    }
    if let Some(s) = data
        .blocks("sounddata")
        .next()
        .and_then(|d| d.get_str("single_shot"))
    {
        fields.push(("xsource_fire_sound".into(), s.to_owned()));
    }
    fields
}

/// Extract total mass (kg) and first surfaceprop from a Source `.phy` file's trailing KeyValues.
pub fn parse_phy_properties(bytes: &[u8]) -> Option<(f32, Option<String>)> {
    let limits = Limits::default();
    let file = phy::parse_lossy(bytes, &limits).ok()?;
    let doc = file.text.and_then(|t| t.keyvalues(&limits))?;
    let mut total_mass = 0.0_f32;
    let mut surfaceprop: Option<String> = None;
    for solid in doc.blocks("solid") {
        if let Some(m) = solid
            .get_str("mass")
            .and_then(|s| s.trim().parse::<f32>().ok())
            .filter(|v| v.is_finite() && *v > 0.0)
        {
            total_mass += m;
        }
        if surfaceprop.is_none()
            && let Some(sp) = solid
                .get_str("surfaceprop")
                .map(str::trim)
                .filter(|s| !s.is_empty())
        {
            surfaceprop = Some(sp.to_owned());
        }
    }
    if surfaceprop.is_none() {
        surfaceprop = doc
            .blocks("editparams")
            .next()
            .and_then(|ep| ep.get_str("surfaceprop"))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
    }
    if total_mass <= 0.0 {
        return None;
    }
    Some((total_mass.clamp(0.05, 50_000.0), surfaceprop))
}

pub(super) fn name(s: &str) -> String {
    let s = s.trim().replace('\\', "/").to_ascii_lowercase();
    s.trim_start_matches('/')
        .trim_start_matches("materials/")
        .trim_end_matches(".vmt")
        .trim_end_matches(".vtf")
        .replace("//", "/")
}
fn parameters(fs: &Content, key: &str, depth: u32) -> HashMap<String, String> {
    let mut props = HashMap::new();
    if depth >= 8 {
        return props;
    }
    let Ok(bytes) = fs.read(&format!("materials/{key}.vmt")) else {
        return props;
    };
    let text = String::from_utf8_lossy(&bytes);
    let Ok(doc) = vmt::parse(
        text.trim_start_matches('\u{feff}').trim_end_matches('\0'),
        &Limits::default(),
    ) else {
        return props;
    };
    if let Some(p) = doc.patch() {
        props = parameters(fs, &name(&p.include), depth + 1);
        for o in p.overrides {
            props.insert(o.key.to_ascii_lowercase(), o.value.to_string());
        }
    } else {
        props.insert("shader".into(), doc.shader.to_ascii_lowercase());
        for p in doc.kv.pairs {
            if let Some(value) = p.value.as_str() {
                props.insert(p.key.to_ascii_lowercase(), value.to_owned());
            }
        }
    }
    props
}
pub(super) fn decode_texture(raw: &[u8], limit: u32) -> Result<(Texture, [u32; 2])> {
    let l = Limits::default();
    let src = vtf::parse(raw, &l)?;
    let mut level = 0;
    while level + 1 < src.mip_count() && (src.width().max(src.height()) >> level) > limit {
        level += 1;
    }
    let tex = src.decode_rgba(0, 0, level, &l)?;
    let (width, height, pixels) = if tex.width.max(tex.height) > limit {
        let image = image::RgbaImage::from_raw(tex.width, tex.height, tex.rgba)
            .context("Invalid VTF pixels")?;
        let small = image::DynamicImage::ImageRgba8(image)
            .thumbnail(limit, limit)
            .to_rgba8();
        (small.width(), small.height(), small.into_raw())
    } else {
        (tex.width, tex.height, tex.rgba)
    };
    Ok((
        Texture {
            width,
            height,
            pixels,
        },
        [src.width(), src.height()],
    ))
}
fn iris_composite(white: Option<&Texture>, iris: &Texture) -> Texture {
    let side = (iris.width.max(iris.height) * 2).clamp(64, 512);
    let sample = |tex: &Texture, u: f32, v: f32| -> [u8; 4] {
        let x = (tex.width as f32 * u.clamp(0., 1.)) as u32;
        let y = (tex.height as f32 * v.clamp(0., 1.)) as u32;
        let i = ((y.min(tex.height - 1) * tex.width + x.min(tex.width - 1)) * 4) as usize;
        tex.pixels[i..i + 4].try_into().unwrap()
    };
    let mut pixels = Vec::with_capacity((side * side * 4) as usize);
    for y in 0..side {
        for x in 0..side {
            let u = (x as f32 + 0.5) / side as f32;
            let v = (y as f32 + 0.5) / side as f32;
            let mut base = white.map_or([205, 200, 192, 255], |t| sample(t, u, v));
            let (s, t) = (2. * u - 0.5, 2. * v - 0.5);
            if (0.0..1.0).contains(&s) && (0.0..1.0).contains(&t) {
                let top = sample(iris, s, t);
                let a = top[3] as f32 / 255.;
                for k in 0..3 {
                    base[k] = (base[k] as f32 * (1. - a) + top[k] as f32 * a).round() as u8;
                }
            }
            base[3] = 255;
            pixels.extend(base);
        }
    }
    Texture {
        width: side,
        height: side,
        pixels,
    }
}

struct LoadedMaterial {
    material: Material,
    surface_key: Option<&'static str>,
    size: [u32; 2],
    normal_error: Option<String>,
}

fn load_material(fs: &Content, key: &str, limit: u32) -> Result<LoadedMaterial> {
    let mut mat = Material::new(key, 0xffffff);
    let params = parameters(fs, key, 0);
    let get = |s: &str| params.get(s).map(String::as_str).unwrap_or("");
    let surface_key = crate::sim::materials::lookup(get("$surfaceprop")).map(|m| m.key);
    let enabled = |s: &str| matches!(get(s).trim(), "1" | "1.0" | "true");
    let mut normal_error = None;
    // Process water before its procedural colour path. Do not substitute
    // similarly named textures for an absent or explicitly flat normal.
    for slot in ["$bumpmap", "$normalmap", "$dudvmap"] {
        let candidate = name(get(slot));
        if candidate.is_empty()
            || candidate.contains("flat_normal")
            || candidate.starts_with("_rt_")
        {
            continue;
        }
        let result = fs
            .read(&format!("materials/{candidate}.vtf"))
            .and_then(|raw| super::normal::decode(raw, limit.min(1024), enabled("$ssbump")));
        match result {
            Ok(tex) => {
                mat.detail.normal = Some(Arc::new(tex));
                normal_error = None;
                break;
            }
            Err(err) => normal_error = Some(format!("{key} · {slot} {candidate} — {err}")),
        }
    }
    if get("shader") == "water" {
        mat.color = Vec3::new(0.18, 0.42, 0.48);
        mat.style = 8;
        mat.roughness = 0.14;
        return Ok(LoadedMaterial {
            material: mat,
            surface_key,
            size: [512, 512],
            normal_error,
        });
    }
    let base = if get("$basetexture").is_empty() {
        key.to_owned()
    } else {
        name(get("$basetexture"))
    };
    if matches!(get("shader"), "eyes" | "eyerefract")
        && !get("$iris").is_empty()
        && let Ok(raw) = fs.read(&format!("materials/{}.vtf", name(get("$iris"))))
        && let Ok((iris, size)) = decode_texture(&raw, limit.min(256))
    {
        let white = fs
            .read(&format!("materials/{base}.vtf"))
            .ok()
            .and_then(|data| decode_texture(&data, limit.min(256)).ok());
        mat.texture = Some(Arc::new(iris_composite(
            white.as_ref().map(|(t, _)| t),
            &iris,
        )));
        mat.style = Material::EYE;
        mat.roughness = 0.22;
        return Ok(LoadedMaterial {
            material: mat,
            surface_key,
            size,
            normal_error,
        });
    }
    let unit = |s: &str| {
        get(s)
            .trim()
            .parse::<f32>()
            .ok()
            .filter(|v| v.is_finite())
            .map(|v| v.clamp(0., 1.))
    };
    mat.detail.unlit = get("shader") == "unlitgeneric";
    if enabled("$additive") {
        mat.style = Material::ADDITIVE;
    }
    if enabled("$selfillum") {
        mat.emission = 1.;
    }
    let surface = get("$surfaceprop").to_ascii_lowercase();
    if !get("$envmap").is_empty() {
        mat.detail.env_mask_alpha = enabled("$basealphaenvmapmask");
        // A cubemap alone is not evidence of a metal. Tile and glass
        // retain their diffuse albedo and a dielectric Fresnel response.
        (mat.metal, mat.roughness) = if surface.contains("metal") {
            (0.53, 0.34)
        } else if surface.contains("glass") || key.contains("glass") {
            (0.02, 0.16)
        } else {
            (0., 0.51)
        };
    }
    if enabled("$phong") {
        mat.roughness = get("$phongexponent")
            .parse::<f32>()
            .ok()
            .filter(|x| x.is_finite() && *x > 0.)
            .map(|x| (2. / (2. + x)).sqrt().sqrt().clamp(0.18, 0.8))
            .unwrap_or(0.45);
    }
    for k in ["$color", "$color2"] {
        let s = get(k);
        if let Some(c) = vector(s) {
            mat.color *= if s.contains('{') { c / 255. } else { c };
        }
    }
    mat.alpha_test = enabled("$alphatest");
    mat.detail.alpha_reference = unit("$alphatestreference");
    mat.detail.opacity = unit("$alpha");
    mat.detail.translucent = enabled("$translucent")
        || mat.style == Material::ADDITIVE
        || mat.detail.opacity.is_some_and(|v| v < 1.);
    let raw = fs
        .read(&format!("materials/{base}.vtf"))
        .or_else(|_| fs.read(&format!("{base}.vtf")))?;
    let (mut tex, size) = decode_texture(&raw, limit)?;
    // Source keeps the exponent in the red channel of a separate linear
    // texture. Reuse alpha only on opaque surfaces with no other use for it.
    let exponent = name(get("$phongexponenttexture"));
    if get("shader") == "vertexlitgeneric"
        && enabled("$phong")
        && !exponent.is_empty()
        && !mat.alpha_test
        && !mat.detail.translucent
        && mat.emission == 0.
        && !mat.detail.env_mask_alpha
        && !enabled("$basemapalphaphongmask")
        && mat.detail.normal.is_some()
        && mat.style == 0
        && let Ok(raw) = fs.read(&format!("materials/{exponent}.vtf"))
        && let Ok((mask, _)) = decode_texture(&raw, limit.min(1024))
    {
        mat.style = Material::PHONG_MASK;
        // $color2 is a linear multiplier. The world shader expands Material.color.
        mat.color = mat.color.max(Vec3::ZERO).powf(1. / 2.2);
        let mut total = 0u64;
        for (i, p) in tex.pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let x = (i % tex.width as usize) * mask.width as usize / tex.width as usize;
            let y = (i / tex.width as usize) * mask.height as usize / tex.height as usize;
            let exponent = 1. + mask.pixels[4 * (x + y * mask.width as usize)] as f32 * 0.58;
            let rough = (2. / (exponent + 2.)).sqrt().sqrt().clamp(0.38, 0.9);
            p[3] = (rough * 255.).round() as u8;
            total += u64::from(p[3]);
        }
        mat.roughness = total as f32 / (255. * tex.width as f32 * tex.height as f32);
    }
    mat.texture = Some(Arc::new(tex));
    Ok(LoadedMaterial {
        material: mat,
        surface_key,
        size,
        normal_error,
    })
}

// Read symbolic title aliases only. Formatting directives and unrelated
// text never become commands or map data.
fn title_tokens(text: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let mut name = String::new();
    let mut inside = false;
    for line in text.lines().take(65536) {
        let line = line.split("//").next().unwrap_or("").trim();
        match line {
            "{" => inside = true,
            "}" => {
                inside = false;
                name.clear();
            }
            _ if line.is_empty() || line.len() > 256 || line.starts_with('$') => continue,
            _ if !inside => name = line.to_ascii_lowercase(),
            _ if !name.is_empty() && line.starts_with('#') => {
                out.insert(
                    std::mem::take(&mut name),
                    line[1..].trim().to_ascii_lowercase(),
                );
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
#[path = "material_tests.rs"]
mod material_tests;

impl Builder {
    pub(super) fn load_sky(&mut self, sky: &str) {
        let sky = name(sky);
        if sky.is_empty() {
            return;
        }
        let face = |side: &str| -> Option<Arc<Texture>> {
            for prefix in [&sky[..], sky.trim_end_matches("_hdr")] {
                let key = format!("skybox/{prefix}{side}");
                let params = parameters(&self.fs, &key, 0);
                let ldr = params.get("$basetexture").map(|s| name(s)).unwrap_or(key);
                if let Ok(raw) = self.fs.read(&format!("materials/{ldr}.vtf"))
                    && let Ok((tex, _)) = decode_texture(&raw, 1024)
                {
                    return Some(Arc::new(tex));
                }
            }
            None
        };
        let faces: Option<Vec<_>> = ["ft", "rt", "bk", "lf", "up", "dn"]
            .into_par_iter()
            .map(face)
            .collect();
        if let Some(faces) = faces {
            self.scene.environment.skybox = faces.try_into().ok();
            self.scene.notes.push(format!("Небо: {sky} • 6 граней"));
        } else {
            self.scene
                .notes
                .push(format!("Небо {sky} неполное, используется процедурное"));
        }
    }
    pub(super) fn material(&mut self, s: &str) -> u32 {
        let key = name(s);
        if let Some(&i) = self.materials.get(&key) {
            return i;
        }
        let i = self.scene.materials.len() as u32;
        self.materials.insert(key.clone(), i);
        let mut m = Material::new(&key, 0x9aa5aa);
        m.style = 1;
        self.scene.materials.push(m);
        i
    }
    pub(super) fn resolve(&mut self, pixel_uvs: bool) {
        let n = self.materials.len();
        // Rank visible surfaces by distance to the initial view. Spend
        // the budget deterministically, refunding unused space per batch.
        let mut scores = vec![f32::INFINITY; n + 1];
        let focus: std::collections::HashSet<_> = self
            .scene
            .entities
            .iter()
            .filter(|e| {
                matches!(
                    e.property("classname"),
                    Some("point_viewcontrol" | "point_camera")
                )
            })
            .filter_map(|e| e.property("target"))
            .filter(|s| !s.is_empty())
            .map(str::to_ascii_lowercase)
            .collect();
        for e in &self.scene.entities {
            let first_person = e.property("xsource_first_person").is_some();
            if e.hidden && !first_person {
                continue;
            }
            let Some(mesh) = e.mesh.and_then(|i| self.scene.meshes.get(i)) else {
                continue;
            };
            let tr = e.transform();
            let closeup = mesh.skeleton.is_some()
                && e.property("targetname")
                    .is_some_and(|name| focus.contains(&name.to_ascii_lowercase()));
            for v in mesh.vertices.iter().step_by(3) {
                let p = tr.transform_point3(v.pos);
                let score = if closeup {
                    -1.
                } else if first_person {
                    0.
                } else {
                    self.scene.camera.pos.distance_squared(p)
                };
                let i = e.material.unwrap_or(v.material) as usize;
                if let Some(d) = scores.get_mut(i) {
                    *d = d.min(score);
                }
            }
        }
        let mut order = (1..=n).collect::<Vec<_>>();
        order.sort_by(|&a, &b| scores[a].total_cmp(&scores[b]));
        let mut dims = vec![[256, 256]; n + 1];
        let mut contacts = vec![None; n + 1];
        let fs = &self.fs;
        let mut misses = Vec::new();
        let mut used = 0usize;
        let mut normals = 0;
        let mut normal_errors = Vec::new();
        let budget: usize = 112 * 1024 * 1024;
        let mut largest = 0;
        for (j, batch) in order.chunks(16).enumerate() {
            let remaining = n - j * 16;
            let available = budget.saturating_sub(used) / remaining;
            let edge = if n <= 8 {
                2048
            } else if n <= 80 && available >= 512 * 512 || j == 0 && n <= 900 {
                1024
            } else if available >= 300 * 300 || (j < 4 && n < 2000) {
                512
            } else if available >= 150 * 150 {
                256
            } else if available >= 74 * 74 {
                128
            } else {
                64
            };
            let results: Vec<_> = batch
                .par_iter()
                .map(|&i| {
                    let key = &self.scene.materials[i].name;
                    let resolution = if scores[i] < 0. && j < 2 {
                        if key.contains("face") || key.contains("head") {
                            2048
                        } else {
                            1024
                        }
                    } else if j < 24
                        && key.starts_with("models/")
                        && (key.contains("face") || key.contains("head"))
                    {
                        edge.max(512)
                    } else {
                        edge
                    };
                    load_material(fs, key, resolution)
                })
                .collect();
            for (&i, result) in batch.iter().zip(results) {
                match result {
                    Ok(LoadedMaterial {
                        material: m,
                        surface_key,
                        size: d,
                        normal_error,
                    }) => {
                        if let Some(err) = normal_error {
                            normal_errors.push(err);
                        }
                        for t in m.texture.iter().chain(&m.detail.normal) {
                            largest = largest.max(t.width.max(t.height));
                            used += t.pixels.len() / 4;
                        }
                        normals += usize::from(m.detail.normal.is_some());
                        self.scene.materials[i] = m;
                        dims[i] = d;
                        contacts[i] = surface_key;
                    }
                    Err(e) => misses.push(format!("{} — {e}", self.scene.materials[i].name)),
                }
            }
        }
        self.scene.notes.push(format!(
            "Текстуры: {} / {n}  •  до {largest} px  •  {normals} карт нормалей  •  {} МиБ",
            n - misses.len(),
            used / 262144
        ));
        self.scene.notes.extend(misses.into_iter().take(10));
        self.scene.notes.push(format!(
            "Карты нормалей VMT: загружено {normals} из {}",
            normals + normal_errors.len()
        ));
        self.scene.notes.extend(normal_errors.into_iter().take(6));
        // A single entity-level surface is valid only on uniform geometry.
        // Keep authored and PHY data separate so Studio overrides are reversible.
        for e in &mut self.scene.entities {
            let Some(mesh) = e.mesh.and_then(|id| self.scene.meshes.get(id)) else {
                continue;
            };
            if e.property("xsource_vmt_surfaceprop").is_some() || e.kind == crate::Kind::Trigger {
                continue;
            }
            let Some(index) = e
                .material
                .or_else(|| mesh.vertices.first().map(|v| v.material))
            else {
                continue;
            };
            if let Some(Some(key)) = contacts.get(index as usize)
                && (e.material.is_some() || mesh.vertices.iter().all(|v| v.material == index))
            {
                e.properties
                    .push(("xsource_vmt_surfaceprop".into(), (*key).into()));
            }
        }
        if pixel_uvs {
            for e in &self.scene.entities {
                if matches!(
                    e.kind,
                    crate::Kind::Brush
                        | crate::Kind::Door
                        | crate::Kind::World
                        | crate::Kind::Trigger
                ) && let Some(i) = e.mesh
                    && i > 1
                {
                    for v in &mut Arc::make_mut(&mut self.scene.meshes[i]).vertices {
                        let [w, h] = dims[v.material as usize];
                        v.uv /= glam::vec2(w as f32, h as f32);
                    }
                }
            }
        }
    }
    fn read_model(&mut self, key: &str, skin: usize, body: usize) -> Result<usize> {
        let stem = key.trim_end_matches(".mdl");
        let l = Limits::default();
        let mut header = self.fs.read(key)?;
        // vformats parses the skeleton and geometry. Decode animation records
        // separately to retain channel flags, reference poses and sections.
        ensure!(header.len() >= 188, "Усечённый заголовок MDL");
        let table: [u8; 8] = header[180..188].try_into()?;
        header[180..188].fill(0);
        let h = mdl::parse_mdl(&header, &l)?;
        header[180..188].copy_from_slice(&table);
        let v = mdl::parse_vvd(&self.fs.read(&format!("{stem}.vvd"))?, &l)?;
        let raw = ["dx90.vtx", "dx80.vtx", "vtx", "sw.vtx"]
            .iter()
            .find_map(|ext| self.fs.read(&format!("{stem}.{ext}")).ok())
            .with_context(|| format!("Missing {stem}.dx90.vtx"))?;
        let t = mdl::parse_vtx(&raw, &l)?;
        if h.flags & mdl::FLAG_STATIC_PROP == 0 && !h.bones.is_empty() {
            let dirs = h.texture_paths.clone();
            let external = if header.get(352..356).is_some_and(|s| s != [0; 4]) {
                self.fs.read(&format!("{stem}.ani")).ok()
            } else {
                None
            };
            let mut resolve_mat = |label: &str| {
                let path = dirs
                    .iter()
                    .map(|d| name(&format!("{d}/{label}")))
                    .find(|k| self.fs.exists(&format!("materials/{k}.vmt")))
                    .unwrap_or_else(|| name(label));
                self.material(&path)
            };
            if let Ok(skinned) = crate::anim::assemble_model(
                &h,
                &v,
                &t,
                &header,
                external.as_deref(),
                skin,
                body,
                &mut resolve_mat,
            ) {
                return Ok(self.push_mesh(skinned));
            }
        }
        let read = mdl::assemble_lossy(&h, &v, &t)?;
        let model = read.model;
        let mut choices = Vec::new();
        let mut b = body;
        for &n in &model.bodygroups {
            choices.push(b % n.max(1));
            b /= n.max(1);
        }
        let mut mesh = Mesh::default();
        for part in model.meshes {
            if part.bodygroup_choice != choices.get(part.bodygroup).copied().unwrap_or(0) {
                continue;
            }
            let slot = part.material_index;
            let i = model
                .skin_tables
                .get(skin)
                .or_else(|| model.skin_tables.first())
                .and_then(|s| s.get(slot))
                .map_or(slot, |i| *i as usize);
            let Some(label) = model.material_names.get(i) else {
                continue;
            };
            let path = model
                .material_dirs
                .iter()
                .map(|d| name(&format!("{d}/{label}")))
                .find(|k| self.fs.exists(&format!("materials/{k}.vmt")))
                .unwrap_or_else(|| name(label));
            let mat = self.material(&path);
            let base = mesh.vertices.len() as u32;
            for v in part.vertices {
                mesh.vertex(Vertex::new(
                    Vec3::from_array(v.position),
                    Vec3::from_array(v.normal).normalize_or_zero(),
                    v.uv.into(),
                    mat,
                ));
            }
            mesh.indices
                .extend(part.indices.into_iter().map(|i| base + i));
        }
        ensure!(!mesh.indices.is_empty(), "Empty MDL: {key}");
        Ok(self.push_mesh(mesh))
    }
    pub(super) fn resolve_stage5_assets(&mut self) {
        use std::collections::BTreeSet;
        const MAX_TOTAL_AUDIO: usize = 128 * 1024 * 1024;

        // 1. Load .vcd scenes referenced by logic_choreographed_scene entities.
        let mut vcd_refs = Vec::new();
        let mut sound_refs = BTreeSet::<String>::new();
        let mut soundscape_refs = BTreeSet::<String>::new();
        for e in &self.scene.entities {
            let class = e.property("classname").unwrap_or("");
            if let Some(s) = e.property("xsource_fire_sound") {
                sound_refs.insert(s.to_owned());
            }
            if class.eq_ignore_ascii_case("logic_choreographed_scene")
                && let Some(sf) = e
                    .property("SceneFile")
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            {
                vcd_refs.push(sf.replace('\\', "/").to_ascii_lowercase());
            } else if class.eq_ignore_ascii_case("ambient_generic")
                && let Some(msg) = e
                    .property("message")
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            {
                sound_refs.insert(msg.to_owned());
            } else if (class.eq_ignore_ascii_case("env_soundscape")
                || class.eq_ignore_ascii_case("env_soundscape_triggerable"))
                && let Some(sc) = e
                    .property("soundscape")
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            {
                soundscape_refs.insert(sc.to_owned());
            }
        }
        vcd_refs.sort();
        vcd_refs.dedup();
        let total = vcd_refs.len();
        let image_bytes = if total > 0 {
            self.fs.read("scenes/scenes.image").ok()
        } else {
            None
        };
        let image =
            image_bytes
                .as_deref()
                .and_then(|bytes| match super::compiled::Image::open(bytes) {
                    Ok(image) => Some(image),
                    Err(err) => {
                        self.scene.notes.push(format!("scenes.image — {err}"));
                        None
                    }
                });
        let mut compiled = 0;
        let mut errors = 0;
        let mut vcd_bytes = 0usize;
        for raw_path in vcd_refs {
            let key = raw_path.trim_start_matches('/').to_owned();
            if self.scene.vcd_scenes.contains_key(&key) {
                continue;
            }
            if vcd_bytes >= 32 << 20 {
                break;
            }
            let text = if let Ok(bytes) = self.fs.read(&key) {
                Some(String::from_utf8_lossy(&bytes).into_owned())
            } else if let Some(image) = &image {
                match image.scene(&key) {
                    Ok(Some(text)) => {
                        compiled += 1;
                        Some(text)
                    }
                    Err(err) => {
                        errors += 1;
                        if errors < 3 {
                            self.scene.notes.push(format!("BVCD — {err}"));
                        }
                        None
                    }
                    _ => None,
                }
            } else {
                None
            };
            if let Some(text) = text {
                if let Ok(parsed) = crate::choreo::parse_vcd(&text) {
                    for ev in &parsed.events {
                        if ev.kind == crate::choreo::ChoreoEventKind::Speak
                            && !ev.param.trim().is_empty()
                        {
                            sound_refs.insert(ev.param.trim().to_owned());
                        }
                    }
                }
                vcd_bytes += text.len();
                self.scene.vcd_scenes.insert(key, text);
            }
        }
        if total > 0 {
            self.scene.notes.insert(
                1.min(self.scene.notes.len()),
                format!(
                    "Сцены: {} / {total}  •  BVCD: {compiled}  •  ошибок: {errors}",
                    self.scene.vcd_scenes.len()
                ),
            );
        }

        // 2. Parse soundscripts if any sounds or soundscapes are referenced.
        if !sound_refs.is_empty() || !soundscape_refs.is_empty() {
            let script_paths: Vec<String> =
                if let Ok(raw) = self.fs.read("scripts/game_sounds_manifest.txt") {
                    crate::audio::parse_manifest_paths(&String::from_utf8_lossy(&raw))
                } else {
                    self.fs
                        .keys()
                        .filter(|k| k.starts_with("scripts/game_sounds") && k.ends_with(".txt"))
                        .map(ToOwned::to_owned)
                        .collect()
                };
            let mut all_scripts = std::collections::BTreeMap::new();
            for sp in script_paths {
                if let Ok(raw) = self.fs.read(&sp) {
                    for (k, v) in
                        crate::audio::parse_sound_scripts_text(&String::from_utf8_lossy(&raw))
                    {
                        all_scripts.entry(k).or_insert(v);
                    }
                }
            }
            let mut wave_keys = BTreeSet::<String>::new();
            for sr in sound_refs.iter().chain(soundscape_refs.iter()) {
                let lower = sr.to_ascii_lowercase();
                if let Some(entry) = all_scripts.get(&lower) {
                    for w in &entry.waves {
                        wave_keys.insert(w.clone());
                    }
                    self.scene.sound_scripts.insert(lower, entry.clone());
                } else if let Some(wp) = vformats::soundscript::sound_wave_archive_path(sr)
                    && vformats::soundscript::is_raw_wave_reference(sr)
                {
                    wave_keys.insert(wp);
                }
            }

            // Decode referenced clips up to a per-map PCM budget.
            let mut total_bytes = 0usize;
            let mut waves = wave_keys.into_iter().collect::<Vec<_>>();
            waves.sort_by_key(|s| (!s.starts_with("sound/vo/"), s.ends_with(".mp3")));
            for wk in waves {
                if self.scene.audio_clips.contains_key(&wk) || total_bytes >= MAX_TOTAL_AUDIO {
                    continue;
                }
                if let Ok(raw) = self.fs.read(&wk)
                    && let Ok(clip) = crate::audio::decode_audio(&wk, &raw)
                {
                    let mem = clip.samples.len() * size_of::<f32>();
                    if total_bytes + mem <= MAX_TOTAL_AUDIO {
                        total_bytes += mem;
                        self.scene.audio_clips.insert(wk, Arc::new(clip));
                    }
                }
            }
        }

        self.load_titles();
        // 4. Load closecaptions (Russian preferred, English fallback) filtered to referenced keys.
        if !sound_refs.is_empty() {
            let cc_bytes = self
                .fs
                .read("resource/closecaption_russian.txt")
                .or_else(|_| self.fs.read("resource/closecaption_english.txt"));
            if let Ok(raw) = cc_bytes {
                let all_cc = crate::audio::parse_closecaption(&raw);
                for sr in &sound_refs {
                    let key = sr.trim_start_matches('#').to_ascii_lowercase();
                    if let Some(txt) = all_cc.get(&key) {
                        self.scene.captions.insert(key, txt.clone());
                    }
                }
            }
        }
    }
    fn load_titles(&mut self) {
        let keys: std::collections::BTreeSet<_> = self
            .scene
            .entities
            .iter()
            .filter(|e| {
                matches!(
                    e.property("classname"),
                    Some("env_message" | "game_text" | "env_hudhint")
                )
            })
            .filter_map(|e| e.property("message"))
            .map(|k| k.trim().trim_start_matches('#').to_ascii_lowercase())
            .filter(|k| !k.is_empty() && k.len() <= 256)
            .take(2048)
            .collect();
        if keys.is_empty() {
            return;
        }
        let aliases = self
            .fs
            .read("scripts/titles.txt")
            .ok()
            .map(|data| title_tokens(&String::from_utf8_lossy(&data)))
            .unwrap_or_default();
        for file in [
            "resource/hl2_russian.txt",
            "resource/valve_russian.txt",
            "resource/hl2_english.txt",
            "resource/valve_english.txt",
        ] {
            let Ok(raw) = self.fs.read(file) else {
                continue;
            };
            if raw.len() > 16 << 20 {
                continue;
            }
            let tokens = crate::audio::parse_closecaption(&raw);
            for key in &keys {
                let token = aliases.get(key).unwrap_or(key);
                if let Some(txt) = tokens.get(token) {
                    self.scene
                        .captions
                        .entry(format!("title:{key}"))
                        .or_insert_with(|| txt.clone());
                }
            }
        }
    }
    pub(super) fn phy_info(&mut self, key: &str) -> Option<(f32, Option<String>)> {
        let key = key.to_ascii_lowercase().replace('\\', "/");
        if let Some(cached) = self.phy_info.get(&key) {
            return cached.clone();
        }
        let stem = key.strip_suffix(".mdl").unwrap_or(&key);
        let parsed = self
            .fs
            .read(&format!("{stem}.phy"))
            .ok()
            .and_then(|bytes| parse_phy_properties(&bytes));
        self.phy_info.insert(key, parsed.clone());
        parsed
    }
    pub(super) fn model(&mut self, key: &str, skin: usize, body: usize) -> Result<usize> {
        let key = key.to_ascii_lowercase().replace('\\', "/");
        let cache = (key.clone(), skin, body);
        if let Some(&id) = self.models.get(&cache) {
            return id.context("Model load failed");
        }
        match self.read_model(&key, skin, body) {
            Ok(i) => {
                self.models.insert(cache, Some(i));
                Ok(i)
            }
            Err(e) => {
                self.models.insert(cache, None);
                if self.scene.notes.len() < 15 {
                    self.scene.notes.push(format!("{key} — {e}"));
                }
                bail!("{key}: {e}")
            }
        }
    }
}
