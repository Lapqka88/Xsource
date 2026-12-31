//! Native trials for declarative Workshop items. No script or OS callbacks.
use super::{
    FIXED_STEP, Inventory, PlayerInput, Simulation, motion,
    units::{to_hammer, to_meters},
};
use crate::{
    Camera, Entity, Kind, Mat4, Material, Scene, Vec3,
    import::{Content, workshop::Item},
    io::prop_f32,
    rotation,
};
use anyhow::{Context, Result, ensure};
use std::sync::Arc;

fn place(room: &mut Scene, mut source: Scene) -> Result<usize> {
    let slot = source
        .entities
        .first()
        .and_then(|e| e.mesh)
        .context("Нет меша")?;
    ensure!(slot < source.meshes.len(), "Неверный меш");
    let mut mesh = source.meshes.swap_remove(slot);
    ensure!(
        !mesh.vertices.is_empty() && !mesh.indices.is_empty(),
        "Пустой меш"
    );
    let offset = u32::try_from(room.materials.len())?;
    for v in &mut Arc::make_mut(&mut mesh).vertices {
        ensure!(
            (v.material as usize) < source.materials.len(),
            "Неверный материал"
        );
        v.material = v
            .material
            .checked_add(offset)
            .context("Переполнение материалов")?;
    }
    room.materials.append(&mut source.materials);
    let mut e = Entity::new(source.name, Kind::Prop, Vec3::ZERO);
    e.solid = false;
    e.hidden = true;
    e.mesh = Some(room.meshes.len());
    room.meshes.push(mesh);
    room.entities.push(e);
    Ok(room.entities.len() - 1)
}

// Rebind each vertex from the hands' reference pose to the view model's
// reference pose. Both rigs may have the same names at different indices.
fn merge_hands(s: &mut Scene, id: usize, mut hands: Scene) -> Result<()> {
    let source = hands
        .entities
        .first()
        .and_then(|e| e.mesh)
        .context("Нет модели рук")?;
    let Some(h) = hands.meshes.get(source) else {
        return Ok(());
    };
    let Some(hr) = &h.skeleton else { return Ok(()) };
    let model = Arc::make_mut(&mut s.meshes[s.entities[id].mesh.unwrap()]);
    let Some(skeleton) = &mut model.skeleton else {
        return Ok(());
    };
    let rig = Arc::make_mut(skeleton);
    if model.vertices.len() != rig.vertices.len() || h.vertices.len() != hr.vertices.len() {
        return Ok(());
    }
    let mut table = vec![];
    for b in &hr.bones {
        let Some(n) = rig
            .bones
            .iter()
            .position(|q| q.name.eq_ignore_ascii_case(&b.name))
            .or_else(|| {
                let part = motion::bone_part(&b.name)?;
                if !matches!(part,3..=5 | 9..=11) {
                    return None;
                }
                let mut hits = rig
                    .bones
                    .iter()
                    .enumerate()
                    .filter(|(_, q)| motion::bone_part(&q.name) == Some(part));
                let (i, _) = hits.next()?;
                hits.next().is_none().then_some(i)
            })
        else {
            table.push(None);
            continue;
        };
        let m = rig.bones[n].inverse_bind.inverse() * b.inverse_bind;
        table.push((m.is_finite() && n <= 255).then_some((n as u8, m)));
    }
    for _ in 0..hr.bones.len().min(16) {
        let mut changed = false;
        for (i, b) in hr.bones.iter().enumerate() {
            if table[i].is_none()
                && let Some(&Some(mapping)) = table.get(b.parent as usize)
            {
                table[i] = Some(mapping);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let base = u32::try_from(s.materials.len())?;
    let start = u32::try_from(model.vertices.len())?;
    let mut vertices = Vec::with_capacity(h.vertices.len());
    let mut skin = Vec::with_capacity(h.vertices.len());
    for (v, sv) in h.vertices.iter().zip(&hr.vertices) {
        let mut sv = *sv;
        // Rebind the whole weighted skin. Choosing the strongest bone only
        // splits elbows and cuffs along the 50/50 boundary between bones.
        let mut transform = Mat4::ZERO;
        let mut total = 0.;
        for i in 0..3 {
            if sv.weights[i] <= 0.00001 {
                sv.weights[i] = 0.;
                sv.bones[i] = 0;
                continue;
            }
            let Some(&(idx, m)) = table.get(sv.bones[i] as usize).and_then(Option::as_ref) else {
                sv.weights[i] = 0.;
                sv.bones[i] = 0;
                continue;
            };
            sv.bones[i] = idx;
            transform += m * sv.weights[i];
            total += sv.weights[i];
        }
        let m = if total > 0.00001 {
            sv.weights = sv.weights.map(|w| w / total);
            transform * total.recip()
        } else {
            let target = if sv.bind_pos.x > 0. {
                "_L_Forearm"
            } else {
                "_R_Forearm"
            };
            let Some((idx, m)) = hr
                .bones
                .iter()
                .enumerate()
                .find_map(|(i, b)| table[i].filter(|_| b.name.ends_with(target)))
            else {
                return Ok(());
            };
            sv.bones = [idx, 0, 0];
            sv.weights = [1., 0., 0.];
            m
        };
        sv.bind_pos = m.transform_point3(sv.bind_pos);
        sv.bind_normal = m.transform_vector3(sv.bind_normal).normalize_or_zero();
        let mut vert = *v;
        vert.material = vert
            .material
            .checked_add(base)
            .context("Слишком много материалов")?;
        vert.pos = sv.bind_pos;
        vert.normal = sv.bind_normal;
        vertices.push(vert);
        skin.push(sv);
    }
    model.vertices.extend(vertices);
    model
        .indices
        .extend(h.indices.iter().map(|&index| start + index));
    rig.vertices.extend(skin);
    s.materials.append(&mut hands.materials);
    Ok(())
}

pub fn room(fs: &mut Content, key: &str, d: &Item) -> Result<Scene> {
    let kind = d.kind.as_str();
    if kind == "supply" {
        return motion::model_room(fs.preview_model(key)?, true);
    }
    if kind == "actor" {
        let mut s = motion::model_room(fs.preview_model(key)?, false)?;
        if d.class.contains("scientist")
            && let Some(npc) = s
                .entities
                .iter_mut()
                .find(|e| e.property("xsource_walk_route").is_some())
        {
            npc.properties.push(("xsource_raider".into(), "1".into()));
            super::field_audio::prepare(&mut s, fs, false);
        }
        return Ok(s);
    }
    ensure!(
        matches!(
            kind,
            "rotor"
                | "gun"
                | "bow"
                | "blast"
                | "melee"
                | "hands"
                | "heal"
                | "gravity"
                | "bait"
                | "pda"
                | "use"
        ),
        "Неизвестный тип опыта"
    );
    let base = if kind == "rotor" {
        airfield()
    } else {
        motion::walk_scene()
    };
    let arms = default_arms(fs, d).map(str::to_string);
    equip(fs, base, key, d, arms.as_deref())
}
fn default_arms<'a>(fs: &'a Content, d: &Item) -> Option<&'a str> {
    let gloves = "models/arty/stalker/gunslinger mod/hands/hand_01.mdl";
    if d.class.starts_with("iwp_") && fs.exists(gloves) {
        Some(gloves)
    } else {
        fs.keys().find(|k| k.ends_with("/c_arms_human.mdl"))
    }
}
fn equip(fs: &mut Content, mut s: Scene, key: &str, d: &Item, arms: Option<&str>) -> Result<Scene> {
    let kind = d.kind.as_str();
    let iwp = d.class.starts_with("iwp_");
    let launcher = d.class.contains("launcher") || iwp && kind == "blast";
    let rocket = d.class.contains("rocket") || d.class == "iwp_rpg7";
    s.name = format!("Мастерская • {}", d.title);
    let field = crate::wild::Config::from_scene(&s).is_some();
    super::field_audio::prepare(&mut s, fs, field);
    let marker = s
        .entities
        .iter_mut()
        .find(|e| e.kind == Kind::Spawn)
        .context("Нет старта")?;
    marker.properties.extend([
        ("xsource_trial".into(), kind.into()),
        ("xsource_tool".into(), d.class.clone()),
        ("heal".into(), d.heal.to_string()),
        ("regen".into(), d.regen.to_string()),
        ("heal_time".into(), d.heal_time.to_string()),
        ("pellets".into(), d.pellets.to_string()),
        ("optic".into(), d.optic.to_string()),
        ("kick".into(), d.recoil.to_string()),
        ("spread".into(), d.spread.to_string()),
        ("delay".into(), d.delay.to_string()),
        ("reach".into(), d.reach.to_string()),
        ("automatic".into(), d.automatic.to_string()),
        ("launcher".into(), launcher.to_string()),
        ("rocket".into(), rocket.to_string()),
        (
            "sticky".into(),
            (d.class.ends_with("_c4") || d.class.ends_with("_satchel") || d.class == "slam")
                .to_string(),
        ),
    ]);
    if kind == "rotor" {
        let id = place(&mut s, fs.preview_model(key)?)?;
        let e = &mut s.entities[id];
        e.hidden = false;
        e.properties.push(("DefaultAnim".into(), "spin".into()));
        e.properties.push(("xsource_craft".into(), "1".into()));
        e.pos.z = -s.meshes[e.mesh.unwrap()].bounds.min.z;
    } else {
        let native =
            !iwp && key.starts_with("models/weapons/") && d.view.starts_with("models/weapons/v_");
        let class = if !native && matches!(kind, "melee" | "hands" | "heal" | "use" | "pda") {
            "weapon_melee".to_string()
        } else {
            format!("weapon_{}", d.class)
        };
        let view = if d.view.is_empty() { key } else { &d.view };
        let id = place(&mut s, fs.preview_model(view)?)?;
        s.entities[id]
            .properties
            .push(("xsource_first_person".into(), class.clone()));
        if iwp {
            s.entities[id]
                .properties
                .push(("xsource_iwp".into(), kind.into()));
            if let Some([x, y, z]) = d.irons {
                s.entities[id]
                    .properties
                    .push(("xsource_irons".into(), format!("{y} {} {z}", -x)));
            }
        }
        if kind == "hands" {
            s.entities[id]
                .properties
                .push(("xsource_fists".into(), "1".into()));
        } else if !native
            && let Some(path) = arms
            && fs.exists(path)
        {
            merge_hands(&mut s, id, fs.preview_model(path)?)?;
        }
        let mut weapon = Entity::new(&d.title, Kind::Point, Vec3::ZERO);
        weapon.hidden = true;
        weapon.properties = vec![
            ("classname".into(), class),
            ("xsource_equipped".into(), "1".into()),
            ("xsource_clip_size".into(), d.clip.clamp(1, 250).to_string()),
            (
                "xsource_damage".into(),
                d.damage.clamp(10., 500.).to_string(),
            ),
            (
                "xsource_fire_rate".into(),
                (60. / d.rpm.clamp(if iwp { 15. } else { 40. }, 1000.)).to_string(),
            ),
            ("ammo".into(), "240".into()),
        ];
        let path = format!("sound/{}", d.sound.trim_start_matches("sound/"));
        if (path.ends_with(".mp3") || path.ends_with(".wav") || path.ends_with(".ogg"))
            && let Ok(data) = fs.read(&path)
            && data.len() <= 8 << 20
            && let Ok(clip) = crate::audio::decode_audio(&path, &data)
        {
            s.audio_clips.insert(path.clone(), Arc::new(clip));
            weapon.properties.push(("xsource_fire_sound".into(), path));
        }
        s.entities.push(weapon);
        let auxiliary = native && matches!(d.class.as_str(), "ar2" | "smg1");
        if auxiliary
            || matches!(kind, "bow" | "blast" | "bait")
            || kind == "melee" && !native && !iwp
        {
            let projectile = if auxiliary {
                Some("models/weapons/ar2_grenade.mdl".to_owned())
            } else if d.class == "rocket_launcher" && native {
                Some("models/weapons/w_missile.mdl".to_owned())
            } else if d.class == "crossbow" {
                Some("models/crossbow_bolt.mdl".to_owned())
            } else if kind == "bow" {
                key.rsplit_once('/')
                    .map(|(dir, _)| format!("{dir}/wood_arrow.mdl"))
            } else if iwp && launcher {
                Some(
                    if rocket {
                        "models/weapons/iwp/attachments/og7.mdl"
                    } else {
                        "models/weapons/sandswep/projectiles/40mm.mdl"
                    }
                    .to_owned(),
                )
            } else if d.class.contains("launcher") {
                key.rsplit_once('/').map(|(dir, _)| {
                    format!(
                        "{dir}/{}.mdl",
                        if d.class.contains("rocket") {
                            "rocket"
                        } else {
                            "gl_ammo"
                        }
                    )
                })
            } else {
                None
            };
            let path = projectile
                .as_deref()
                .filter(|k| fs.exists(k))
                .unwrap_or(key);
            let id = place(&mut s, fs.preview_model(path)?)?;
            s.entities[id]
                .properties
                .push(("xsource_projectile".into(), "1".into()));
        }
        let mut impact = Entity::new("Импульс", Kind::Light, Vec3::ZERO);
        impact.tint = Vec3::new(1., 0.46, 0.12);
        impact.solid = false;
        impact.hidden = true;
        impact
            .properties
            .push(("xsource_impact".into(), "1".into()));
        s.entities.push(impact);
    }
    s.validate()?;
    Ok(s)
}

// Assembly happens on a clone so a malformed MDL cannot invalidate the active session.
#[derive(Clone, Debug)]
pub struct Kit {
    pub suit: String,
    pub hands: Option<String>,
    pub tool: String,
    pub props: Vec<(String, Vec3, f32, bool)>,
}
/// Optional local training sounds. Never pulls in game models or scripts.
pub fn training_audio(s: &mut Scene, fs: &Content) {
    super::field_audio::prepare(s, fs, false);
    if let Some(e) = s
        .entities
        .iter_mut()
        .find(|e| e.property("classname") == Some("weapon_trainer"))
    {
        e.properties.push((
            "xsource_fire_sound".into(),
            "sound/weapons/smg1/smg1_fire1.wav".into(),
        ));
    }
}
impl Kit {
    pub fn new(items: &crate::import::workshop::Items) -> Self {
        let find = |suffix: &str| {
            items
                .keys()
                .find(|k| k.ends_with(suffix))
                .cloned()
                .unwrap_or_default()
        };
        Self {
            suit: find("/hazmat.mdl"),
            hands: None,
            tool: if items.contains_key("models/weapons/w_smg1.mdl") {
                "models/weapons/w_smg1.mdl".into()
            } else {
                find("/w_ak47u.mdl")
            },
            props: Vec::new(),
        }
    }
    pub fn assemble(
        &self,
        fs: &mut Content,
        items: &crate::import::workshop::Items,
        mut s: Scene,
    ) -> Result<Scene> {
        let (start, yaw) = {
            let spawn = s
                .entities
                .iter_mut()
                .find(|e| e.kind == Kind::Spawn)
                .context("Нет старта")?;
            spawn
                .properties
                .push(("xsource_motion_lab".into(), "1".into()));
            (spawn.pos, spawn.angles.y)
        };
        let suit = items.get(&self.suit);
        if let Some(d) = items.get(&self.tool) {
            let arms = self
                .hands
                .clone()
                .or_else(|| {
                    if d.class.starts_with("iwp_") {
                        default_arms(fs, d).map(str::to_string)
                    } else {
                        None
                    }
                })
                .or_else(|| suit.map(|a| a.view.clone()).filter(|p| !p.is_empty()));
            s = equip(fs, s, &self.tool, d, arms.as_deref())?;
            if d.kind == "rotor" {
                let craft = s
                    .entities
                    .iter_mut()
                    .find(|e| e.property("xsource_craft").is_some())
                    .context("Нет аппарата")?;
                craft.pos += start;
                craft.angles.y = yaw;
            }
        }
        if suit.is_some()
            && let Some(d) = items.get(&self.tool)
            && matches!(
                d.kind.as_str(),
                "gun" | "bow" | "melee" | "gravity" | "blast"
            )
        {
            let id = place(&mut s, fs.preview_model(&self.tool)?)?;
            s.entities[id]
                .properties
                .push(("xsource_carried".into(), "1".into()));
        }
        if suit.is_some() {
            let id = place(&mut s, fs.preview_model(&self.suit)?)?;
            let e = &mut s.entities[id];
            e.pos = start;
            e.angles.y = yaw;
            e.properties.push(("xsource_avatar".into(), "1".into()));
        }
        for (path, pos, angle, npc) in &self.props {
            let id = place(&mut s, fs.preview_model(path)?)?;
            let e = &mut s.entities[id];
            e.pos = *pos;
            e.angles.y = *angle;
            e.hidden = false;
            if *npc {
                e.properties = vec![
                    ("classname".into(), "npc_citizen".into()),
                    ("xsource_walk_route".into(), "1".into()),
                    ("xsource_active_ragdoll".into(), "1".into()),
                    ("DefaultAnim".into(), "idle".into()),
                ];
                if hostile(path) {
                    e.properties.push(("xsource_raider".into(), "1".into()));
                    let rifle = if path.starts_with("models/hlvr/")
                        && fs.exists("models/hlvr/weapons/irifle/w_irifle.mdl")
                    {
                        "models/hlvr/weapons/irifle/w_irifle.mdl"
                    } else {
                        "models/weapons/w_smg1.mdl"
                    };
                    if let Ok(model) = fs.preview_model(rifle) {
                        let weapon = place(&mut s, model)?;
                        let gun = &mut s.entities[weapon];
                        gun.hidden = false;
                        gun.pos = *pos + Vec3::Z * 48.;
                        gun.properties
                            .push(("xsource_attachment".into(), "1".into()));
                        s.entities[id]
                            .properties
                            .push(("xsource_rifle".into(), weapon.to_string()));
                    }
                }
            } else {
                // A dropped prop is a rigid snapshot. Keep the mesh and the
                // collider in the same centered frame even for offset MDL roots.
                let mesh = Arc::make_mut(&mut s.meshes[e.mesh.context("Нет геометрии предмета")?]);
                mesh.skeleton = None;
                mesh.recenter();
                e.solid = true;
                e.properties
                    .push(("classname".into(), "prop_physics".into()));
                e.properties.push(("xsource_drop".into(), "1".into()));
                if let Some(d) = items.get(path).filter(|d| d.kind == "supply") {
                    e.properties.push((
                        "xsource_supply".into(),
                        if d.class == "sandswep_ammo_box" {
                            "1"
                        } else {
                            "3"
                        }
                        .into(),
                    ));
                }
            }
        }
        super::blood::attach(&mut s);
        s.validate()?;
        Ok(s)
    }
}

pub fn hostile(path: &str) -> bool {
    (path.starts_with("models/hlvr/characters/") && path.ends_with("_hlvr_npc.mdl"))
        || path.ends_with("/scientist.mdl")
        || matches!(
            path,
            "models/combine_soldier.mdl"
                | "models/combine_super_soldier.mdl"
                | "models/combine_soldier_prisonguard.mdl"
                | "models/police.mdl"
        )
}
fn airfield() -> Scene {
    let mut s = Scene::new("Лётная площадка");
    let base = s.materials.len() as u32;
    s.materials.push(Material::new("Асфальт", 0x47535d));
    s.materials.push(Material::new("Разметка", 0xf4af2a));
    s.materials.push(Material::new("Светлая полоса", 0xdddcd6));
    s.sunlight = 2.1;
    s.entities.push(Entity::block(
        "Поле",
        to_hammer(Vec3::NEG_Z),
        to_hammer(Vec3::new(180., 180., 2.)),
        base,
    ));
    for n in -8..=8 {
        for side in [-1., 1.] {
            for axis in [false, true] {
                let p = Vec3::new(n as f32 * 10., side * 6., 0.);
                let mut e = Entity::block(
                    "Метка",
                    to_hammer(if axis { Vec3::new(p.y, p.x, 0.) } else { p }),
                    to_hammer(if axis {
                        Vec3::new(0.18, 6., 0.015)
                    } else {
                        Vec3::new(6., 0.18, 0.015)
                    }),
                    base + if axis { 1 } else { 2 },
                );
                e.solid = false;
                s.entities.push(e);
            }
        }
    }
    for y in [-1.5, 0., 1.5] {
        let size = if y == 0. {
            Vec3::new(0.4, 3., 0.03)
        } else {
            Vec3::new(4., 0.4, 0.03)
        };
        let mut e = Entity::block("Посадка", to_hammer(Vec3::Y * y), to_hammer(size), base + 2);
        e.solid = false;
        s.entities.push(e);
    }
    let mut spawn = Entity::new("Пилот", Kind::Spawn, to_hammer(Vec3::new(-6., 0., 0.1)));
    spawn
        .properties
        .push(("xsource_motion_lab".into(), "1".into()));
    s.entities.push(spawn);
    s
}

#[derive(Clone, Debug)]
pub struct Trial {
    pub kind: String,
    pub tool: String,
    secondary: bool,
    pub alternate_ammo: u8,
    secondary_flight: bool,
    pub(super) zoom: bool,
    pub hits: u32,
    pub height: f32,
    pub speed: f32,
    pub points: f32,
    reach: f32,
    delay: f32,
    heal: f32,
    regen: f32,
    heal_rate: f32,
    pellets: u8,
    pub optic: f32,
    pub magnification: f32,
    pub(super) kick: f32,
    spread: f32,
    remaining: f32,
    automatic: bool,
    pressed: bool,
    launcher: bool,
    rocket: bool,
    sticky: bool,
    projectile: Option<usize>,
    impact: Option<usize>,
    craft: Option<usize>,
    flight: Option<Shot>,
    flash: f32,
    velocity: Vec3,
    cam: Option<Camera>,
    ground: f32,
}
#[derive(Clone, Debug)]
struct Shot {
    pos: Vec3,
    vel: Vec3,
    age: f32,
    damage: f32,
    stuck: bool,
}
impl Trial {
    pub(super) fn start(s: &Scene, inventory: &mut Inventory, hp: &mut f32) -> Option<Self> {
        let marker = s
            .entities
            .iter()
            .find(|e| e.kind == Kind::Spawn && e.property("xsource_motion_lab") == Some("1"))?;
        let kind = marker.property("xsource_trial")?.to_owned();
        let find = |k: &str| s.entities.iter().position(|e| e.property(k) == Some("1"));
        let flag = |k: &str| marker.property(k) == Some("true");
        let craft = find("xsource_craft");
        if kind == "rotor" {
            craft?;
        } else {
            let weapon = &s.entities[find("xsource_equipped")?];
            if !inventory.give(weapon, hp) {
                return None;
            }
        }
        if kind == "heal" {
            *hp = 35.;
        }
        let num = |key| prop_f32(marker, key, 0.).clamp(0., 8192.);
        Some(Self {
            kind,
            tool: marker.property("xsource_tool").unwrap_or("").into(),
            secondary: false,
            alternate_ammo: 3,
            secondary_flight: false,
            zoom: false,
            hits: 0,
            height: 0.,
            speed: 0.,
            points: 0.,
            heal: num("heal").min(100.),
            regen: num("regen").min(100.),
            heal_rate: if num("heal_time") > 0. {
                num("regen").min(100.) / num("heal_time").max(0.1)
            } else {
                3.
            },
            pellets: num("pellets").clamp(1., 16.) as u8,
            optic: num("optic").min(12.),
            magnification: num("optic").min(12.),
            kick: if num("kick") > 0. {
                num("kick").clamp(0.3, 8.)
            } else {
                1.8
            },
            spread: num("spread").min(0.15),
            remaining: 0.,
            reach: num("reach"),
            delay: num("delay").min(6.),
            automatic: flag("automatic"),
            pressed: false,
            launcher: flag("launcher"),
            rocket: flag("rocket"),
            sticky: flag("sticky"),
            projectile: find("xsource_projectile"),
            impact: find("xsource_impact"),
            craft,
            flight: None,
            flash: 0.,
            velocity: Vec3::ZERO,
            cam: None,
            ground: craft.map_or(0., |i| {
                s.entities[i].pos.z
                    - if crate::wild::Config::from_scene(s).is_some() {
                        marker.pos.z
                    } else {
                        0.
                    }
            }),
        })
    }
    pub(super) fn camera(&self, fov: f32) -> Option<Camera> {
        self.cam.map(|cam| Camera { fov, ..cam })
    }

    fn fly(&mut self, craft: &mut Entity, input: PlayerInput, sim: &mut Simulation) {
        let dt = FIXED_STEP;
        let rot = rotation(Vec3::Y * input.yaw);
        let desired = Vec3::new(input.forward, -input.right, 0.).clamp_length_max(1.);
        let lift = i32::from(input.jump) - i32::from(input.crouch);
        let acceleration = rot * desired * 8. + Vec3::Z * (lift as f32 * 6.)
            - self.velocity * Vec3::new(0.6, 0.6, 1.3);
        self.velocity += acceleration * dt;
        let mut p = to_meters(craft.pos - Vec3::Z * self.ground) + self.velocity * dt;
        let (bound, level) = if let Some(w) = &sim.wilderness {
            let travel = self.velocity.with_z(0.);
            let direction = travel.normalize_or_zero();
            if travel.length() > 0.05
                && let Some((_, normal, _)) = w.shot(
                    &sim.rigids,
                    to_meters(craft.pos) + Vec3::Z * 0.85,
                    direction,
                    1.15 + travel.length() * dt,
                )
            {
                p -= travel * dt;
                self.velocity -= direction * travel.length();
                self.velocity += normal.with_z(0.) * 0.85;
            }
            // Sample both skids, not just the hub. At the tidal boundary the
            // uphill skid or the water can be above the centre of the craft.
            let mut level = f32::NEG_INFINITY;
            for (x, y) in [
                (0., 0.),
                (0.92, 0.57),
                (0.92, -0.57),
                (-0.92, 0.57),
                (-0.92, -0.57),
            ] {
                let surface = w.surface((p + rot * Vec3::new(x, y, 0.)).truncate());
                level = level.max(surface.h).max(surface.water);
            }
            ((w.world.config.span as f32 * 0.5 - 9.).max(20.), level)
        } else {
            (78., 0.)
        };
        let limited = p.clamp(
            Vec3::new(-bound, -bound, level),
            Vec3::new(bound, bound, level + 155.),
        );
        for axis in 0..3 {
            if p[axis] != limited[axis] {
                self.velocity[axis] = 0.;
            }
        }
        p = limited;
        if p.z - level < 0.02 {
            self.velocity *= 0.86;
        }
        self.height = p.z - level;
        if sim.wilderness.is_some() {
            sim.player_pos = to_hammer(p + Vec3::Z * 0.65);
            sim.player_vel = Vec3::ZERO;
            sim.noclip = true;
        }
        self.speed = self.velocity.length();
        craft.pos = to_hammer(p) + Vec3::Z * self.ground;
        let tilt = (self.height / 0.48).min(1.);
        craft.angles = Vec3::new(desired.x * 10. * tilt, input.yaw, desired.y * 14. * tilt);
        let look = craft.pos + to_hammer(Vec3::Z * 0.65);
        let rot = rot * crate::Quat::from_rotation_z(0.23);
        let mut cam = Camera {
            pos: look - rot * to_hammer(Vec3::X * 7.5) + to_hammer(Vec3::Z * 2.35),
            fov: 55.,
            yaw: 0.,
            pitch: 0.,
        };
        cam.look_at(look + rot * to_hammer(Vec3::X * 1.6));
        self.cam = Some(cam);
    }

    pub(super) fn resupply(&self, sim: &mut Simulation, s: &Scene) -> bool {
        let eye = sim.player_pos + Vec3::Z * sim.eye_height;
        let dir = rotation(Vec3::new(sim.pitch, sim.yaw, 0.)) * Vec3::X;
        let Some(count) = trace(sim, s, eye, dir, to_hammer(3.))
            .and_then(|hit| s.entities.get(hit.entity))
            .and_then(|e| e.property("xsource_supply"))
            .and_then(|value| value.parse::<u16>().ok())
        else {
            return false;
        };
        if let Some(w) = sim.inventory.active().filter(|w| w.capacity > 0) {
            let rounds = w.capacity.saturating_mul(count.min(3));
            let ammo = w.ammo.clone();
            sim.inventory.add_ammo(&ammo, rounds);
        }
        true
    }

    pub(super) fn update(&mut self, sim: &mut Simulation, s: &mut Scene, mut input: PlayerInput) {
        let dt = FIXED_STEP;
        if let Some(i) = self.craft {
            if let Some(craft) = s.entities.get_mut(i) {
                self.fly(craft, input, sim);
            }
            return;
        }
        let hp = self.remaining.min(dt * self.heal_rate);
        sim.health = (sim.health + hp).min(100.);
        self.remaining -= hp;
        self.flash = (self.flash - dt).max(0.);
        if let Some(e) = self.impact.and_then(|i| s.entities.get_mut(i)) {
            e.hidden = self.flash <= 0.;
        }
        if let Some(mut shot) = self.flight.take() {
            let start = shot.pos;
            let speed = shot.vel.length();
            let dir = shot.vel.normalize_or_zero();
            let hit = if shot.stuck || speed < 0.001 {
                None
            } else {
                trace(sim, s, shot.pos, dir, dt * speed)
            };
            shot.age += dt;
            let mut end =
                shot.age > 6. || self.tool == "slam" && input.secondary_action && shot.age > 0.18;
            if let Some(hit) = hit {
                shot.pos += dir * hit.distance;
                if self.kind == "blast" && !self.launcher && self.delay > 0. {
                    shot.pos += hit.normal * 1.1;
                    shot.vel = (shot.vel - 1.6 * hit.normal * shot.vel.dot(hit.normal)) * 0.58;
                    shot.stuck = self.sticky || shot.vel.length() < 40.;
                } else {
                    end = true;
                }
            } else if !shot.stuck {
                shot.pos += shot.vel * dt;
                if !self.rocket && !(self.secondary_flight && self.tool == "ar2") {
                    shot.vel.z -= to_hammer(9.81) * dt;
                }
            }
            if self.rocket && shot.pos != start {
                let mut ordnance = std::mem::take(&mut sim.ordnance);
                ordnance.wake(sim, to_meters(start), to_meters(shot.pos), shot.damage);
                sim.ordnance = ordnance;
            }
            if self.kind == "blast" && !self.launcher && shot.age >= self.delay.max(0.5) {
                end = true;
            }
            if let Some(e) = self.projectile.and_then(|i| s.entities.get_mut(i)) {
                e.pos = shot.pos;
                e.angles.y = dir.y.atan2(dir.x).to_degrees();
                e.angles.x = -dir.z.clamp(-1., 1.).asin().to_degrees();
                e.angles.z = if self.kind == "melee" {
                    shot.age * 720.
                } else {
                    0.
                };
                e.hidden = end;
            }
            if end {
                self.strike(sim, s, shot.pos, dir, hit.map(|h| h.entity), shot.damage);
                self.secondary_flight = false;
            } else {
                self.flight = Some(shot);
            }
        }

        let eye = sim.player_pos + Vec3::Z * sim.eye_height;
        let mut dir = rotation(Vec3::new(sim.pitch, sim.yaw, 0.)) * Vec3::X;
        if sim.third_person {
            let cam = sim.camera(s.camera.fov);
            let p =
                cam.pos + dir * trace(sim, s, cam.pos, dir, 8192.).map_or(8192., |h| h.distance);
            if (p - eye).dot(dir) > 0. {
                dir = (p - eye).normalize_or_zero();
            }
        }
        if !sim.third_person && matches!(self.kind.as_str(), "gun" | "bow" | "blast") {
            let cam = sim.camera(s.camera.fov);
            dir = cam.forward();
        }
        if self.kind == "gravity" {
            if input.secondary_action && !self.secondary {
                if sim.held_prop.take().is_some() {
                    sim.field_sound(s, "weapons/physcannon/physcannon_drop", None, 0.4, 1.);
                } else if let Some(hit) = trace(sim, s, eye, dir, to_hammer(6.))
                    && sim.body_state(hit.entity).is_some()
                {
                    sim.held_prop = Some(hit.entity);
                    sim.field_sound(s, "weapons/physcannon/physcannon_pickup", None, 0.42, 1.);
                }
            }
            if input.primary_action && sim.held_prop.is_some() {
                sim.throw_held_prop(s);
                input.primary_action = false;
            }
        }
        let secondary = input.secondary_action && !self.secondary;
        self.secondary = input.secondary_action;
        self.zoom = self.tool == "crossbow" && (input.secondary_action || input.aim);
        if secondary
            && matches!(self.tool.as_str(), "smg1" | "ar2")
            && self.alternate_ammo > 0
            && self.flight.is_none()
            && sim.inventory.fire_auxiliary()
        {
            self.alternate_ammo -= 1;
            self.secondary_flight = true;
            let pulse = self.tool == "ar2";
            sim.field_sound(
                s,
                if pulse {
                    "weapons/ar2/ar2_altfire"
                } else {
                    "weapons/grenade_launcher1"
                },
                None,
                0.65,
                1.,
            );
            sim.combat
                .flash(None, eye, eye + dir * 350., sim.inventory.shot, false);
            self.flight = Some(Shot {
                pos: eye,
                vel: to_hammer(dir * if pulse { 45. } else { 27. }),
                age: 0.,
                damage: if pulse { 175. } else { 120. },
                stuck: false,
            });
            return;
        }
        let double = self.tool == "shotgun"
            && input.secondary_action
            && sim.inventory.active().is_some_and(|w| w.clip > 1);
        let trigger = input.primary_action
            || double
            || input.secondary_action && self.kind == "melee" && self.projectile.is_some();
        input.primary_action =
            trigger && (self.automatic || !self.pressed) && self.flight.is_none();
        self.pressed = trigger;
        let Some((damage, range, sound)) = sim.inventory.advance(input, dt) else {
            return;
        };
        if self.kind == "gun" || self.launcher {
            use super::ballistics::effects::Flash;
            let flash = if self.launcher {
                Flash::Launcher
            } else if double || self.pellets > 1 || self.tool == "shotgun" {
                Flash::Scatter
            } else if sim.inventory.active().is_some_and(|w| w.capacity <= 15) {
                Flash::Sidearm
            } else {
                Flash::Rifle
            };
            let muzzle = if sim.third_person {
                s.entities
                    .iter()
                    .find(|e| e.property("xsource_carried").is_some())
                    .map(|e| e.pos + dir * 15.)
            } else {
                sim.muzzle(&sim.camera(s.camera.fov))
            };
            sim.ordnance
                .muzzle(to_meters(muzzle.unwrap_or(eye + dir * 22.)), dir, flash);
        }
        if double {
            sim.inventory.weapons[sim.inventory.selected].clip -= 1;
            sim.field_sound(s, "weapons/shotgun/shotgun_dbl_fire", None, 0.76, 1.);
        } else if !sound.is_empty() {
            sim.play_sound_ref(
                s,
                &sound,
                None,
                None,
                0.65,
                0.982 + (sim.inventory.shot % 5) as f32 * 0.009,
                600.,
                false,
                None,
            );
        }
        if self.kind == "heal" {
            sim.health = (sim.health + self.heal).min(100.);
            self.remaining = self.regen;
            return;
        }
        if matches!(self.kind.as_str(), "use" | "pda") {
            return;
        }
        if self.kind == "blast"
            || self.kind == "bait"
            || self.kind == "bow"
            || self.kind == "melee" && input.secondary_action && self.projectile.is_some()
        {
            let speed = if self.kind == "bow" {
                38.
            } else if self.launcher {
                28.
            } else {
                10.
            };
            let up = if speed < 20. { 2.4 } else { 0. };
            self.flight = Some(Shot {
                pos: eye,
                vel: to_hammer(dir * speed + Vec3::Z * up),
                age: 0.,
                damage,
                stuck: false,
            });
        } else {
            let range = if self.kind == "gravity" {
                to_hammer(14.)
            } else if self.reach > 0. {
                self.reach.min(range)
            } else {
                range
            };
            let count = if double {
                14
            } else if self.tool == "shotgun" {
                7
            } else {
                self.pellets
            };
            let cone = if self.spread > 0. {
                self.spread / (count as f32).sqrt()
            } else {
                0.022
            };
            let seed = sim.inventory.shot;
            let right = dir.cross(Vec3::Z).normalize_or_zero();
            for i in 0..count {
                let angle = i as f32 * 2.4 + seed as f32 * 1.35;
                let ray = (dir
                    + (right * angle.cos() + right.cross(dir) * angle.sin())
                        * (cone * (1. - 0.136 * sim.aim_fraction))
                        * (i as f32).sqrt())
                .normalize_or_zero();
                if self.kind == "gun" && sim.wilderness.is_some() {
                    if i == 0 {
                        sim.combat.flash(None, eye, eye + ray * 10., seed, false);
                    }
                    sim.fire_workshop(to_meters(eye), ray, damage, to_meters(range));
                    continue;
                }
                let hit = trace(sim, s, eye, ray, range);
                let end = eye + ray * hit.map_or(range, |h| h.distance);
                if i == 0 && self.kind == "gun" {
                    let muzzle = if sim.third_person {
                        s.entities
                            .iter()
                            .find(|e| e.property("xsource_carried").is_some())
                            .map(|e| e.pos + dir * 14.)
                            .unwrap_or(eye)
                    } else {
                        eye
                    };
                    sim.combat.flash(None, muzzle, end, seed, hit.is_some());
                }
                if let Some(hit) = hit {
                    self.strike(sim, s, end, ray, Some(hit.entity), damage);
                }
            }
        }
    }

    pub(super) fn impact_flash(&mut self, s: &mut Scene, pos: Vec3) {
        if let Some(e) = self.impact.and_then(|i| s.entities.get_mut(i)) {
            e.pos = pos;
            e.power = 18.;
            e.hidden = false;
            self.flash = 0.06;
        }
    }

    fn strike(
        &mut self,
        sim: &mut Simulation,
        s: &mut Scene,
        pos: Vec3,
        dir: Vec3,
        direct: Option<usize>,
        damage: f32,
    ) {
        if self.kind == "bait" {
            sim.combat.bait = Some((pos, sim.time + 6.));
            sim.field_sound(s, "weapons/bugbait/bugbait_squeeze1", Some(pos), 0.45, 0.7);
            return;
        }
        if self.kind == "blast" || self.secondary_flight {
            sim.detonate(s, to_meters(pos), damage);
            return;
        }
        let n = sim.inventory.shot;
        if self.flash <= 0. {
            let flesh = direct.is_some_and(|id| sim.motion_states().any(|m| m.npc == Some(id)));
            let stem = if flesh {
                "physics/flesh/flesh_impact_bullet"
            } else {
                "weapons/fx/rics/ric"
            };
            sim.field_sound(
                s,
                &format!("{stem}{}", 1 + n % 5),
                Some(pos),
                0.26,
                0.97 + 0.016 * (n % 5) as f32,
            );
        }
        if let Some(w) = &mut sim.wilderness
            && direct == Some(usize::MAX)
            && w.impact(&mut sim.rigids, to_meters(pos), dir, damage)
        {
            self.hits += 1;
            sim.inventory.hit_feedback = 0.16;
        }
        self.impact_flash(s, pos);
        if let Some(id) = direct.filter(|id| *id < s.entities.len()) {
            sim.damage_scenery(s, id, damage);
            sim.apply_impulse_at(id, dir * damage.min(32.), pos);
        }
        let targets = sim
            .motion_states()
            .filter_map(|m| m.npc.map(|id| (id, m.center_m)))
            .chain(
                sim.motions
                    .iter()
                    .filter_map(|a| a.clip_state())
                    .map(|(id, _)| (id, to_meters(s.entities[id].pos) + Vec3::Z)),
            )
            .collect::<Vec<_>>();
        for (id, _) in targets {
            if direct != Some(id) {
                continue;
            }
            let axis = dir;
            let factor = 1.;
            let strength = (damage * 1.6).clamp(26., 165.);
            if let Some(g) = sim.combat.guards.get_mut(&id) {
                if g.hp > 0. && self.kind != "gravity" {
                    sim.spray.emit(pos, axis, damage * factor);
                }
                g.wounded(damage * factor);
            }
            if sim
                .motions
                .iter()
                .any(|a| a.clip_state().is_some_and(|(target, _)| target == id))
                || sim.apply_impulse_at(id, axis * factor * strength, pos)
            {
                self.hits += 1;
                self.points += damage * factor;
                sim.inventory.hit_feedback = 0.16;
            }
        }
    }
}

fn trace(sim: &Simulation, s: &Scene, eye: Vec3, dir: Vec3, reach: f32) -> Option<crate::RayHit> {
    trace_except(sim, s, eye, dir, reach, None)
}
pub(super) fn trace_except(
    sim: &Simulation,
    s: &Scene,
    eye: Vec3,
    dir: Vec3,
    reach: f32,
    ignore: Option<usize>,
) -> Option<crate::RayHit> {
    trace_surface(sim, s, eye, dir, reach, ignore).map(|(hit, _)| hit)
}

// Generated bodies have stable field IDs outside the scene's entity table.
pub(super) fn trace_surface(
    sim: &Simulation,
    s: &Scene,
    eye: Vec3,
    dir: Vec3,
    reach: f32,
    ignore: Option<usize>,
) -> Option<(crate::RayHit, Option<crate::wild::Object>)> {
    let direct = s.trace(eye, dir, reach, |id, e| {
        Some(id) != ignore
            && !e.hidden
            && e.mesh.is_some()
            && (e.solid || e.property("xsource_walk_route").is_some())
    });
    if let Some(w) = &sim.wilderness
        && let Some((t, normal, object)) = w.shot(
            &sim.rigids,
            to_meters(eye),
            dir,
            to_meters(direct.map_or(reach, |h| h.distance)),
        )
    {
        return Some((
            crate::RayHit {
                entity: usize::MAX,
                normal,
                distance: to_hammer(t),
                material: None,
            },
            object,
        ));
    }
    direct.map(|hit| (hit, None))
}
