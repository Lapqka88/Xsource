//! Import Source data without mounting or executing game binaries.
pub mod actors;
mod assets;
mod bsp;
mod compiled;
mod content;
pub mod gma_index;
mod lightmap;
mod linked;
mod normal;
mod sky;
mod vmf;
mod volumes;
pub mod workshop;
use crate::{Entity, Kind, Mesh, Scene, Vec3, rotation};
use anyhow::{Context, Result, bail, ensure};
pub use assets::parse_phy_properties;
pub use content::{Content, GameInfoSummary, clean, read_limited};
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
        || lower.contains("dev/dev_windowportal")
        || lower == "origin"
        || lower == "null"
}

pub(super) fn is_hidden_nonsolid_brush(class: &str) -> bool {
    matches!(
        class.to_ascii_lowercase().as_str(),
        "func_areaportal"
            | "func_areaportalwindow"
            | "func_occluder"
            | "func_dustmotes"
            | "func_dustcloud"
            | "func_smokevolume"
            | "func_precipitation"
            | "func_clip_vphysics"
            | "func_playerinfected_clip"
            | "func_playerclip"
            | "func_clip"
            | "func_nav_blocker"
            | "func_viscluster"
            | "func_buyzone"
            | "func_bomb_target"
            | "func_hostage_rescue"
    )
}

pub(super) fn is_ladder_brush(class: &str) -> bool {
    matches!(
        class.to_ascii_lowercase().as_str(),
        "func_useableladder" | "func_ladder"
    )
}

pub(super) fn is_visible_nonsolid_brush(class: &str) -> bool {
    matches!(
        class.to_ascii_lowercase().as_str(),
        "func_illusionary" | "func_water_analog" | "func_lod"
    )
}

pub(super) fn preserve_brush_pivot(class: &str) -> bool {
    matches!(
        class.to_ascii_lowercase().as_str(),
        "func_door_rotating"
            | "func_tracktrain"
            | "func_train"
            | "func_rotating"
            | "func_rot_button"
            | "momentary_rot_button"
    )
}

fn default_entity_model(class: &str) -> Option<&'static str> {
    match class.to_ascii_lowercase().as_str() {
        "npc_barney" => Some("models/barney.mdl"),
        "npc_metropolice" => Some("models/police.mdl"),
        "npc_alyx" => Some("models/alyx.mdl"),
        "npc_kleiner" => Some("models/kleiner.mdl"),
        "npc_eli" => Some("models/eli.mdl"),
        "npc_mossman" => Some("models/mossman.mdl"),
        "npc_breen" => Some("models/breen.mdl"),
        "npc_gman" => Some("models/gman.mdl"),
        "npc_monk" => Some("models/monk.mdl"),
        "npc_vortigaunt" => Some("models/vortigaunt.mdl"),
        "npc_citizen" => Some("models/humans/group01/male_01.mdl"),
        "npc_cscanner" => Some("models/combine_scanner.mdl"),
        "npc_combine_camera" => Some("models/combine_camera/combine_camera.mdl"),
        "npc_turret_floor" => Some("models/combine_turrets/floor_turret.mdl"),
        "npc_pigeon" => Some("models/pigeon.mdl"),
        "npc_crow" => Some("models/crow.mdl"),
        "npc_seagull" => Some("models/seagull.mdl"),
        "npc_strider" => Some("models/combine_strider.mdl"),
        "npc_combinegunship" => Some("models/gunship.mdl"),
        "npc_combine_s" => Some("models/combine_soldier.mdl"),
        "npc_antlion" => Some("models/antlion.mdl"),
        "npc_antlionguard" => Some("models/antlion_guard.mdl"),
        "npc_manhack" => Some("models/manhack.mdl"),
        "npc_headcrab" => Some("models/headcrabclassic.mdl"),
        "npc_headcrab_fast" => Some("models/headcrab.mdl"),
        "npc_headcrab_black" | "npc_headcrab_poison" => Some("models/headcrabblack.mdl"),
        "npc_zombie" => Some("models/zombie/classic.mdl"),
        "npc_zombie_torso" => Some("models/zombie/classic_torso.mdl"),
        "npc_fastzombie" => Some("models/zombie/fast.mdl"),
        "npc_poisonzombie" => Some("models/zombie/poison.mdl"),
        "npc_rollermine" => Some("models/roller.mdl"),
        "npc_helicopter" => Some("models/combine_helicopter.mdl"),
        "npc_dog" => Some("models/dog.mdl"),
        "npc_missiledefense" => Some("models/missiledefense.mdl"),
        "npc_combine_dropship" => Some("models/combine_dropship.mdl"),
        "npc_ichthyosaur" => Some("models/ichthyosaur.mdl"),
        "item_suit" => Some("models/items/hevsuit.mdl"),
        "item_battery" => Some("models/items/battery.mdl"),
        "item_healthkit" => Some("models/items/healthkit.mdl"),
        "item_healthvial" => Some("models/items/healthvial.mdl"),
        "item_suitcharger" => Some("models/props_combine/suit_charger001.mdl"),
        "weapon_crowbar" => Some("models/weapons/w_crowbar.mdl"),
        _ => None,
    }
}

pub(super) fn apply_brush_entity_flags(e: &mut Entity) {
    let class = e.property("classname").unwrap_or("").to_ascii_lowercase();
    let rendermode = e
        .property("rendermode")
        .and_then(|s| s.trim().parse::<i32>().ok())
        .unwrap_or(0);
    let start_disabled = e
        .property("StartDisabled")
        .and_then(|s| s.trim().parse::<i32>().ok())
        .unwrap_or(0)
        != 0;
    let spawnflags = e
        .property("spawnflags")
        .and_then(|s| s.trim().parse::<u32>().ok())
        .unwrap_or(0);

    if e.kind == Kind::Trigger || is_ladder_brush(&class) {
        e.hidden = true;
        e.solid = false;
        return;
    }
    if is_hidden_nonsolid_brush(&class) {
        e.hidden = true;
        e.solid = false;
        return;
    }
    if is_visible_nonsolid_brush(&class) {
        let lod_solid = class == "func_lod"
            && e.property("Solid")
                .and_then(|s| s.trim().parse::<i32>().ok())
                .unwrap_or(0)
                == 1;
        e.solid = lod_solid;
    }
    if matches!(
        class.as_str(),
        "func_brush" | "func_wall_toggle" | "func_monitor"
    ) {
        let solidity = e
            .property("Solidity")
            .and_then(|s| s.trim().parse::<i32>().ok())
            .unwrap_or(0);
        if start_disabled {
            e.hidden = true;
            e.solid = solidity == 2;
        } else {
            e.solid = solidity != 1;
        }
    }
    if class == "func_tracktrain" && spawnflags & 8 != 0 {
        e.solid = false;
    }
    if class == "func_rotating" && spawnflags & 64 != 0 {
        e.solid = false;
    }
    if rendermode == 10 {
        e.hidden = true;
        if !(matches!(class.as_str(), "func_brush" | "func_wall_toggle")
            && e.property("Solidity")
                .and_then(|s| s.trim().parse::<i32>().ok())
                .unwrap_or(0)
                == 2)
        {
            e.solid = false;
        }
    }
}

impl Builder {
    /// Load first-person assets from the same roots as the map. These hidden
    /// meshes are excluded from collision, scripts and the editor camera.
    fn load_view_models(&mut self, inventory: Option<&crate::sim::Inventory>) {
        let mut models = std::collections::BTreeMap::new();
        for e in &self.scene.entities {
            if let (Some(class), Some(path)) =
                (e.property("classname"), e.property("xsource_viewmodel"))
                && class.starts_with("weapon_")
                && models.len() < 48
            {
                models.insert(class.to_ascii_lowercase(), path.to_owned());
            }
        }
        if let Some(inv) = inventory {
            for w in &inv.weapons {
                if !models.contains_key(&w.class)
                    && let Some((_, path)) = assets::weapon_fields(&self.fs, &w.class)
                        .into_iter()
                        .find(|(key, _)| key == "xsource_viewmodel")
                {
                    models.insert(w.class.clone(), path);
                }
            }
        }
        let mut loaded = 0usize;
        let total = models.len();
        for (class, path) in models {
            let Some(key) =
                clean(&path).filter(|s| s.starts_with("models/") && s.ends_with(".mdl"))
            else {
                continue;
            };
            if !self.fs.exists(&key) {
                continue;
            }
            let Ok(id) = self.model(&key, 0, 0) else {
                continue;
            };
            let mut e = Entity::new(
                format!("Вид от первого лица · {class}"),
                Kind::Point,
                Vec3::ZERO,
            );
            e.mesh = Some(id);
            e.hidden = true;
            e.properties = vec![
                ("xsource_first_person".into(), class),
                ("model".into(), key),
            ];
            self.scene.entities.push(e);
            loaded += 1;
        }
        if total > 0 {
            self.scene
                .notes
                .push(format!("Модели от первого лица: {loaded} / {total}"));
        }
    }
    fn push_mesh(&mut self, m: Mesh) -> usize {
        let i = self.scene.meshes.len();
        self.scene.meshes.push(Arc::new(m));
        i
    }
    fn entity_from_kv(&mut self, kv: &Kv) -> Entity {
        let class = kv.get_str("classname").unwrap_or("unknown");
        let class_lower = class.to_ascii_lowercase();
        let explicit_mdl = kv
            .get_str("model")
            .filter(|v| v.to_ascii_lowercase().ends_with(".mdl"));
        let gear = assets::weapon_fields(&self.fs, &class_lower);
        let fallback_mdl = gear
            .iter()
            .find(|(k, _)| k == "xsource_worldmodel")
            .map(|(_, v)| v.as_str())
            .or_else(|| default_entity_model(&class_lower))
            .filter(|p| explicit_mdl.is_none() && self.fs.exists(p));
        let kind = match class_lower.as_str() {
            "info_player_start"
            | "info_player_deathmatch"
            | "info_player_terrorist"
            | "info_player_counterterrorist"
            | "info_player_teamspawn"
            | "info_coop_spawn" => Kind::Spawn,
            "light" | "light_spot" | "light_dynamic" => Kind::Light,
            "func_door" | "func_movelinear" | "func_door_rotating" | "prop_door_rotating" => {
                Kind::Door
            }
            _ if class_lower.starts_with("trigger_") => Kind::Trigger,
            _ if class_lower.starts_with("prop_")
                || explicit_mdl.is_some()
                || fallback_mdl.is_some() =>
            {
                Kind::Prop
            }
            _ if class_lower.starts_with("func_") => Kind::Brush,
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
        e.properties.extend(gear.iter().cloned());
        if let Some(path) = fallback_mdl {
            e.properties.push(("model".into(), path.into()));
        }
        let is_npc_or_pickup = (class_lower.starts_with("npc_") && class_lower != "npc_furniture")
            || matches!(
                class_lower.as_str(),
                "generic_actor" | "cycler_actor" | "monster_generic"
            )
            || class_lower.starts_with("item_")
            || class_lower.starts_with("weapon_");
        match kind {
            Kind::Light => {
                let light = kv.get_str("_light").unwrap_or("255 240 215 240");
                e.tint = vector(light).unwrap_or(Vec3::splat(255.)) / 255.;
                e.power = numbers(light).nth(3).unwrap_or(250.).clamp(1., 2400.);
            }
            Kind::Prop => {
                if let Some(path) = explicit_mdl.or(fallback_mdl) {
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
                    e.solid = if is_npc_or_pickup {
                        false
                    } else {
                        scalar(kv, "solid", 6.) > 0.
                    };
                    if kv.get_str("rendercolor").is_some() {
                        e.tint = vec(kv, "rendercolor") / 255.;
                    }
                    if scalar(kv, "rendermode", 0.) as i32 == 10
                        || scalar(kv, "StartDisabled", 0.) as i32 != 0
                    {
                        e.hidden = true;
                    }
                }
            }
            Kind::Door => {
                if class_lower == "prop_door_rotating" {
                    if let Some(path) = explicit_mdl {
                        let skin = scalar(kv, "skin", 0.) as usize;
                        let body = scalar(kv, "body", 0.) as usize;
                        e.mesh = self.model(path, skin, body).ok();
                        e.scale = Vec3::splat(
                            scalar(kv, "modelscale", scalar(kv, "uniformscale", 1.))
                                .clamp(0.001, 100.),
                        );
                        if kv.get_str("rendercolor").is_some() {
                            e.tint = vec(kv, "rendercolor") / 255.;
                        }
                    }
                    e.solid = true;
                    e.travel = Vec3::ZERO;
                    e.power = scalar(kv, "speed", 100.).clamp(1., 2048.);
                } else if class_lower == "func_door_rotating" {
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
        if class_lower == "env_fog_controller"
            && scalar(kv, "fogenable", 1.) != 0.
            && (self.scene.environment.fog.is_none()
                || scalar(kv, "spawnflags", 0.) as i32 & 1 != 0)
        {
            let start = scalar(kv, "fogstart", 0.);
            let end = scalar(kv, "fogend", 0.);
            if end > start && end > 0. {
                self.scene.environment.fog = Some(crate::Fog {
                    color: (vec(kv, "fogcolor") / 255.).clamp(Vec3::ZERO, Vec3::ONE),
                    start,
                    end,
                    density: scalar(kv, "fogmaxdensity", 1.).clamp(0., 1.),
                });
            }
        }
        if class_lower == "light_environment" {
            let mut a = e.angles;
            a.x = scalar(kv, "pitch", a.x);
            self.scene.sun = -(rotation(a) * Vec3::X);
            self.scene.sun.z = self.scene.sun.z.abs().max(0.12);
        }
        e
    }
    fn start(&mut self) {
        let s = &mut self.scene;
        if let Some(e) = s.spawn() {
            let (p, a) = (e.pos, e.angles);
            s.camera.pos = p + Vec3::Z * 64.;
            s.camera.yaw = a.y;
            s.camera.pitch = a.x.clamp(-89., 89.);
        } else if let Some(e) = s.entities.iter().find(|e| {
            matches!(
                e.property("classname"),
                Some("point_viewcontrol" | "info_observer_point" | "info_player_logo")
            )
        }) {
            s.camera.pos = e.pos;
            s.camera.yaw = e.angles.y;
            s.camera.pitch = e.angles.x.clamp(-89., 89.);
        } else if let Some(e) = s.entities.iter().find(|e| !e.hidden && e.mesh.is_some()) {
            let mut c = s.camera;
            s.focus(&mut c, e);
            s.camera = c;
        }
    }
    fn place_model(&mut self, key: &str, label: &str) -> Result<()> {
        let mesh = self.model(key, 0, 0)?;
        let mut e = Entity::new(label, Kind::Prop, Vec3::ZERO);
        e.properties.push(("model".into(), key.into()));
        e.mesh = Some(mesh);
        let bounds = self.scene.bounds(&e);
        let size = bounds.size().length().max(4.);
        let c = &mut self.scene.camera;
        c.pos = bounds.center() + Vec3::new(0.85, -0.78, 0.37) * size;
        c.look_at(bounds.center());
        self.scene.entities.push(e);
        Ok(())
    }

    fn finish(mut self, pixel_uvs: bool) -> Result<Scene> {
        self.resolve(pixel_uvs);
        self.resolve_stage5_assets();
        self.link_animations();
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

impl Content {
    /// Load one local model, keeping the mounted VPK index for the next selection.
    pub fn preview_model(&mut self, path: &str) -> Result<Scene> {
        let key = clean(path)
            .filter(|k| k.starts_with("models/") && k.ends_with(".mdl"))
            .context("Ожидается модель MDL из каталога models")?;
        let label = key.rsplit('/').next().unwrap_or(&key);
        let mut b = Builder {
            fs: std::mem::take(self),
            scene: Scene::new(label),
            materials: HashMap::new(),
            models: HashMap::new(),
            phy_info: HashMap::new(),
        };
        let result = b.place_model(&key, label);
        if result.is_ok() {
            b.resolve(false);
            b.resolve_stage5_assets();
            b.link_animations();
        }
        *self = b.fs;
        result?;
        b.scene.validate()?;
        Ok(b.scene)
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

/// A map opened directly should also see its sibling maps, even without
/// an explicit --mount. Avoid implicitly scanning arbitrary parent folders.
pub fn map_root(path: &Path) -> Option<PathBuf> {
    let path = path.canonicalize().ok()?;
    if !path.is_file()
        || !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("bsp") || ext.eq_ignore_ascii_case("vmf"))
    {
        return None;
    }
    let root = root_for(&path);
    (root.join("maps").is_dir() || root.join("gameinfo.txt").is_file()).then_some(root)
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
        for ext in ["mdl", "vvd", "dx90.vtx", "dx80.vtx", "vtx", "sw.vtx", "ani"] {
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

pub fn open(fs: Content, path: &str) -> Result<Scene> {
    open_with_inventory(fs, path, None)
}
pub fn open_with_inventory(
    mut fs: Content,
    path: &str,
    inventory: Option<&crate::sim::Inventory>,
) -> Result<Scene> {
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
            b.load_view_models(inventory);
        }
        "mdl" => b.place_model(&key, label)?,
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
