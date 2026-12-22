//! Import Source data without mounting or executing game binaries.
mod assets;
mod bsp;
mod content;
mod vmf;
use crate::{Entity, Kind, Mesh, Scene, Vec3, rotation};
use anyhow::{Context, Result, bail, ensure};
pub use assets::parse_phy_properties;
pub use content::{Content, GameInfoSummary, clean};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
};
use vformats::keyvalues::KvDocument as Kv;

struct Builder {
    fs: Content,
    scene: Scene,
    materials: HashMap<String, u32>,
    models: HashMap<(String, usize, usize), Option<usize>>,
    phy_info: HashMap<String, Option<(f32, Option<String>)>>,
}
fn numbers(text: &str) -> impl Iterator<Item = f32> + '_ {
    text.split(|c: char| c.is_ascii_whitespace() || "[](){},".contains(c))
        .filter_map(|n| n.parse::<f32>().ok().filter(|v| v.is_finite()))
}
fn vector(s: &str) -> Option<Vec3> {
    let mut a = numbers(s);
    Some(Vec3::new(a.next()?, a.next()?, a.next()?))
}
fn vec(kv: &Kv, key: &str) -> Vec3 {
    kv.get_str(key).and_then(vector).unwrap_or_default()
}
fn scalar(kv: &Kv, key: &str, default: f32) -> f32 {
    kv.get_str(key)
        .and_then(|s| numbers(s).next())
        .unwrap_or(default)
}
fn skip_material(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    lower.starts_with("tools/")
        || lower.starts_with("tools\\")
        || lower == "origin"
        || lower == "null"
}

impl Builder {
    fn push_mesh(&mut self, m: Mesh) -> usize {
        let i = self.scene.meshes.len();
        self.scene.meshes.push(Arc::new(m));
        i
    }
    fn entity_from_kv(&mut self, kv: &Kv) -> Entity {
        let class = kv.get_str("classname").unwrap_or("unknown");
        let kind = match class {
            "info_player_start"
            | "info_player_deathmatch"
            | "info_player_terrorist"
            | "info_player_counterterrorist"
            | "info_player_teamspawn"
            | "info_coop_spawn" => Kind::Spawn,
            "light" | "light_spot" | "light_dynamic" => Kind::Light,
            "func_door" | "func_movelinear" | "func_door_rotating" => Kind::Door,
            _ if class.starts_with("trigger_") => Kind::Trigger,
            _ if class.starts_with("prop_")
                || kv
                    .get_str("model")
                    .is_some_and(|v| v.to_lowercase().ends_with(".mdl")) =>
            {
                Kind::Prop
            }
            _ if class.starts_with("func_") => Kind::Brush,
            _ => Kind::Point,
        };
        let mut e = Entity::new(
            kv.get_str("targetname").unwrap_or(class),
            kind,
            vec(kv, "origin"),
        );
        e.angles = vec(kv, "angles");
        if kv.get_str("angles").is_none() {
            e.angles.y = scalar(kv, "angle", 0.);
        }
        for doc in std::iter::once(kv).chain(kv.blocks("connections")) {
            for p in &doc.pairs {
                if let Some(v) = p.value.as_str() {
                    e.properties.push((p.key.to_string(), v.to_string()));
                }
            }
        }
        match kind {
            Kind::Light => {
                let light = kv.get_str("_light").unwrap_or("255 240 215 240");
                e.tint = vector(light).unwrap_or(Vec3::splat(255.)) / 255.;
                e.power = numbers(light).nth(3).unwrap_or(250.).clamp(1., 2400.);
            }
            Kind::Prop => {
                if let Some(path) = kv.get_str("model")
                    && path.to_lowercase().ends_with(".mdl")
                {
                    let skin = scalar(kv, "skin", 0.) as usize;
                    let body = scalar(kv, "body", 0.) as usize;
                    e.mesh = self.model(path, skin, body).ok();
                    if let Some((mass, surf)) = self.phy_info(path) {
                        e.properties
                            .push(("xsource_phy_mass".into(), format!("{mass:.3}")));
                        if let Some(sp) = surf {
                            e.properties.push(("xsource_surfaceprop".into(), sp));
                        }
                    }
                    e.scale = Vec3::splat(
                        scalar(kv, "modelscale", scalar(kv, "uniformscale", 1.)).clamp(0.001, 100.),
                    );
                    e.solid = scalar(kv, "solid", 6.) > 0.;
                    if kv.get_str("rendercolor").is_some() {
                        e.tint = vec(kv, "rendercolor") / 255.;
                    }
                }
            }
            Kind::Door => {
                if class.eq_ignore_ascii_case("func_door_rotating") {
                    e.travel = Vec3::ZERO;
                    e.power = scalar(kv, "speed", 100.).clamp(1., 2048.);
                } else {
                    let dir = rotation(vec(kv, "movedir")) * Vec3::X;
                    e.travel = dir * scalar(kv, "movedistance", 112.);
                    e.power = scalar(kv, "speed", 100.).clamp(1., 2048.);
                }
            }
            _ => {}
        }
        if class == "light_environment" {
            let mut a = e.angles;
            a.x = scalar(kv, "pitch", a.x);
            self.scene.sun = -(rotation(a) * Vec3::X);
            self.scene.sun.z = self.scene.sun.z.abs().max(0.12);
        }
        e
    }
    fn start(&mut self) {
        let s = &mut self.scene;
        if let Some(e) = s.entities.iter().find(|e| e.kind == Kind::Spawn) {
            s.camera.pos = e.pos + Vec3::Z * 64.;
            s.camera.yaw = e.angles.y;
            s.camera.pitch = e.angles.x.clamp(-89., 89.);
        } else if let Some(e) = s.entities.iter().find(|e| {
            matches!(
                e.property("classname"),
                Some("point_viewcontrol" | "info_observer_point" | "info_player_logo")
            )
        }) {
            s.camera.pos = e.pos;
            s.camera.yaw = e.angles.y;
            s.camera.pitch = e.angles.x.clamp(-89., 89.);
        } else if let Some(e) = s.entities.iter().find(|e| e.mesh.is_some()) {
            let mut c = s.camera;
            s.focus(&mut c, e);
            s.camera = c;
        }
    }
    fn finish(mut self, pixel_uvs: bool) -> Result<Scene> {
        self.resolve(pixel_uvs);
        self.resolve_stage5_assets();
        let n = self.models.len();
        if n > 0 {
            self.scene.notes.insert(
                0,
                format!("Модели: {} / {n}", self.models.values().flatten().count()),
            );
        }
        self.scene.notes.extend(self.fs.warnings);
        self.scene.validate()?;
        Ok(self.scene)
    }
}

/// Determine the game directory from a file under maps/, models/ or materials/.
pub fn root_for(file: &Path) -> PathBuf {
    for p in file.ancestors().skip(1) {
        if p.file_name().is_some_and(|s| {
            ["maps", "models", "materials"]
                .iter()
                .any(|v| s.eq_ignore_ascii_case(v))
        }) {
            return p.parent().unwrap_or(p).to_owned();
        }
    }
    file.parent().unwrap_or_else(|| Path::new(".")).to_owned()
}
pub fn load(file: &Path, mounts: &[PathBuf]) -> Result<Scene> {
    if file
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("xscene"))
    {
        return Scene::load(file);
    }
    let file = file.canonicalize().context("Файл не найден")?;
    let root = root_for(&file);
    let mut fs = Content::default();
    fs.mount(&root)?;
    for m in mounts {
        fs.mount(m)?;
    }
    let path = file.strip_prefix(&root).unwrap_or(&file);
    let mut key = clean(&path.to_string_lossy()).context("Invalid path")?;
    if key.ends_with(".vtf") || key.ends_with(".vmt") {
        if !key.starts_with("materials/") {
            key = format!("materials/{key}");
        }
        fs.add(&key, content::read_limited(&file, 256 << 20)?);
    }
    if key.ends_with(".mdl") && !key.starts_with("models/") {
        for ext in ["mdl", "vvd", "dx90.vtx", "dx80.vtx", "vtx", "sw.vtx"] {
            let p = file.with_extension(ext);
            if p.is_file() {
                fs.add(
                    &format!("{}.{ext}", key.trim_end_matches(".mdl")),
                    content::read_limited(&p, 256 << 20)?,
                );
            }
        }
    }
    if key.ends_with(".bsp") || key.ends_with(".vmf") {
        fs.add(&key, content::read_limited(&file, 1024 << 20)?);
    }
    open(fs, &key)
}

pub fn open(mut fs: Content, path: &str) -> Result<Scene> {
    let key = clean(path).context("Invalid asset name")?;
    let label = key.rsplit('/').next().unwrap_or(&key);
    let mut scene = Scene::new(label);
    scene.haze = 0.000045;
    let ext = key.rsplit_once('.').map_or("", |(_, s)| s);
    if ext == "vtf" {
        let data = fs.read(&key)?;
        let mat = assets::name(&key);
        fs.add(&format!("materials/{mat}.vmt"), Vec::new());
        fs.add(&format!("materials/{mat}.vtf"), data);
    }
    let mut b = Builder {
        fs,
        scene,
        materials: HashMap::new(),
        models: HashMap::new(),
        phy_info: HashMap::new(),
    };
    match ext {
        "vmf" | "bsp" => {
            let bytes = b.fs.read(&key)?;
            if ext == "vmf" {
                vmf::load(&mut b, &bytes)?;
            } else {
                bsp::load(&mut b, &bytes)?;
            }
            b.start();
        }
        "mdl" => {
            let mesh = b.model(&key, 0, 0)?;
            let mut e = Entity::new(label, Kind::Prop, Vec3::ZERO);
            e.properties.push(("model".into(), key.clone()));
            e.mesh = Some(mesh);
            let bounds = b.scene.bounds(&e);
            let size = bounds.size().length().max(4.);
            let c = &mut b.scene.camera;
            c.pos = bounds.center() + Vec3::new(0.85, -0.78, 0.37) * size;
            c.look_at(bounds.center());
            b.scene.entities.push(e);
        }
        "vtf" | "vmt" => {
            let mat = b.material(&key);
            let mut plate = Entity::block(label, Vec3::ZERO, Vec3::new(2., 192., 192.), mat);
            plate.solid = false;
            b.scene.entities.push(plate);
            b.scene.camera.pos = Vec3::new(-200., 0., 0.);
            b.scene.camera.pitch = 0.;
        }
        _ => bail!("Поддерживаются BSP, VMF, MDL, VMT, VTF и Xscene"),
    }
    let mut scene = b.finish(ext == "vmf")?;
    if matches!(ext, "vtf" | "vmt") {
        let t = scene.materials[1]
            .texture
            .as_ref()
            .with_context(|| scene.notes.join("\n"))?;
        scene.entities[0].scale.y = 192. * t.width as f32 / t.height as f32;
        scene.camera.pos.x = -200. * (t.width as f32 / t.height as f32).max(1.);
        scene
            .notes
            .insert(0, format!("{} × {} px", t.width, t.height));
    }
    ensure!(!scene.entities.is_empty(), "No objects could be read");
    Ok(scene)
}
