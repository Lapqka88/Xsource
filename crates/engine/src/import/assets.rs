use super::{Builder, Content, vector};
use crate::{Material, Mesh, Texture, Vertex};
use anyhow::{Context, Result, bail, ensure};
use glam::Vec3;
use rayon::prelude::*;
use std::{collections::HashMap, sync::Arc};
use vformats::{Limits, mdl, phy, vmt, vtf};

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
fn load_material(fs: &Content, key: &str, limit: u32) -> Result<(Material, [u32; 2])> {
    let mut mat = Material::new(key, 0xffffff);
    let params = parameters(fs, key, 0);
    let get = |s: &str| params.get(s).map(String::as_str).unwrap_or("");
    if get("shader") == "water" {
        mat.color = Vec3::new(0.18, 0.42, 0.48);
        mat.style = 8;
        mat.roughness = 0.14;
        return Ok((mat, [512, 512]));
    }
    let base = if get("$basetexture").is_empty() {
        key.to_owned()
    } else {
        name(get("$basetexture"))
    };
    if get("$selfillum") == "1" || get("shader") == "unlitgeneric" {
        mat.emission = 0.67;
    }
    if !get("$envmap").is_empty() {
        mat.metal = 0.35;
        mat.roughness = 0.32;
    }
    if get("$phong") == "1" {
        mat.roughness = 0.45;
    }
    for k in ["$color", "$color2"] {
        let s = get(k);
        if let Some(c) = vector(s) {
            mat.color *= if s.contains('{') { c / 255. } else { c };
        }
    }
    mat.alpha_test = get("$alphatest") == "1" || get("$translucent") == "1";
    let raw = fs
        .read(&format!("materials/{base}.vtf"))
        .or_else(|_| fs.read(&format!("{base}.vtf")))?;
    let (tex, size) = decode_texture(&raw, limit)?;
    mat.texture = Some(Arc::new(tex));
    Ok((mat, size))
}

impl Builder {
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
        let edge = match n {
            0..=8 => 2048,
            9..=96 => 1024,
            97..=440 => 512,
            441..=1600 => 256,
            1601..=5000 => 128,
            _ => 64,
        };
        let mut dims = vec![[256, 256]; self.scene.materials.len()];
        let fs = &self.fs;
        let results = self.scene.materials[1..]
            .par_iter_mut()
            .zip(dims[1..].par_iter_mut())
            .map(|(mat, dim)| match load_material(fs, &mat.name, edge) {
                Ok((m, d)) => {
                    *mat = m;
                    *dim = d;
                    None
                }
                Err(e) => Some(format!("{} — {e}", mat.name)),
            })
            .collect::<Vec<_>>();
        let misses = results.iter().flatten().count();
        self.scene.notes.push(format!(
            "Текстуры: {} / {n}  •  предел {edge} px",
            n - misses
        ));
        if misses > 0 {
            self.scene
                .notes
                .extend(results.into_iter().flatten().take(10));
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
        let h = match mdl::parse_mdl(&header, &l) {
            Ok(h) => h,
            Err(e) if header.len() >= 188 && e.to_string().contains("mdl animation") => {
                // Some models reference external animation blocks. For a
                // static preview retry the same geometry in its bind pose.
                header[180..188].fill(0);
                let static_model = mdl::parse_mdl(&header, &l)?;
                self.scene
                    .notes
                    .push(format!("{key} — использована базовая поза"));
                static_model
            }
            Err(e) => return Err(e.into()),
        };
        let v = mdl::parse_vvd(&self.fs.read(&format!("{stem}.vvd"))?, &l)?;
        let raw = ["dx90.vtx", "dx80.vtx", "vtx", "sw.vtx"]
            .iter()
            .find_map(|ext| self.fs.read(&format!("{stem}.{ext}")).ok())
            .with_context(|| format!("Missing {stem}.dx90.vtx"))?;
        let t = mdl::parse_vtx(&raw, &l)?;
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
