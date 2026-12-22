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
        if h.flags & mdl::FLAG_STATIC_PROP == 0 && !h.bones.is_empty() {
            let dirs = h.texture_paths.clone();
            let mut resolve_mat = |label: &str| {
                let path = dirs
                    .iter()
                    .map(|d| name(&format!("{d}/{label}")))
                    .find(|k| self.fs.exists(&format!("materials/{k}.vmt")))
                    .unwrap_or_else(|| name(label));
                self.material(&path)
            };
            if let Ok(skinned) =
                crate::anim::assemble_skinned_mdl(&h, &v, &t, &header, skin, body, &mut resolve_mat)
            {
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
        const MAX_TOTAL_AUDIO: usize = 64 * 1024 * 1024;

        // 1. Load .vcd scenes referenced by logic_choreographed_scene entities.
        let mut vcd_refs = Vec::new();
        let mut sound_refs = BTreeSet::<String>::new();
        let mut soundscape_refs = BTreeSet::<String>::new();
        for e in &self.scene.entities {
            let class = e.property("classname").unwrap_or("");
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
        for raw_path in vcd_refs {
            let key = raw_path.trim_start_matches('/').to_owned();
            if self.scene.vcd_scenes.contains_key(&key) {
                continue;
            }
            if let Ok(bytes) = self.fs.read(&key) {
                let text = String::from_utf8_lossy(&bytes).into_owned();
                if let Ok(parsed) = crate::choreo::parse_vcd(&text) {
                    for ev in &parsed.events {
                        if ev.kind == crate::choreo::ChoreoEventKind::Speak
                            && !ev.param.trim().is_empty()
                        {
                            sound_refs.insert(ev.param.trim().to_owned());
                        }
                    }
                }
                self.scene.vcd_scenes.insert(key, text);
            }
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

            // 3. Decode and embed referenced audio clips (capped at 64 MiB PCM).
            let mut total_bytes = 0usize;
            for wk in wave_keys {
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
