//! A connection owns one editing buffer. Previewing game physics never
//! changes it. Only object and environment deltas are kept in undo history.
use crate::{Settings, input::*};
use anyhow::{Context, Result, bail, ensure};
use rmcp::model::CallToolResult;
use serde_json::{Value, json};
use std::{collections::VecDeque, path::PathBuf, sync::Arc};
use xsource::{
    Camera, Entity, Kind, Scene, Vec3, coast,
    sim::{
        STAND_EYE, Simulation, TICK_HZ, Weather, motion,
        units::{to_hammer, to_meters},
    },
    wild::{self, Config, Landscape, VISITS},
};

pub struct Play {
    pub scene: Scene,
    pub sim: Simulation,
}

enum Change {
    Entity(usize, Box<Entity>),
    Environment(Camera, Vec3, f32, f32, Weather),
}

pub struct Session {
    pub settings: Settings,
    pub edit: Scene,
    pub motion_lab: bool,
    pub play: Option<Play>,
    pub landscape: Option<Arc<Landscape>>,
    pub copies: Vec<PathBuf>,
    history: VecDeque<Change>,
}

pub fn camera_info(c: Camera) -> Value {
    json!({"position_m":to_meters(c.pos), "pitch_deg":c.pitch, "yaw_deg":c.yaw, "fov_deg":c.fov})
}

fn describe(id: usize, e: &Entity) -> Value {
    json!({"id":id, "name":e.name.chars().take(256).collect::<String>(),
        "kind":format!("{:?}",e.kind), "position_m":to_meters(e.pos), "angles_deg":e.angles,
        "scale":e.scale, "visible":!e.hidden, "solid":e.solid, "mesh":e.mesh})
}

fn position(p: [f32; 3]) -> Result<Vec3> {
    let v = Vec3::from_array(p);
    ensure!(
        v.is_finite() && v.abs().max_element() <= 16_384.,
        "Координаты должны быть в пределах 16 384 м от начала осей"
    );
    Ok(to_hammer(v))
}

pub fn yaw(value: f32) -> Result<f32> {
    ensure!(
        value.is_finite() && value.abs() <= 3600.,
        "Недопустимый азимут"
    );
    Ok(value)
}
pub fn pitch(value: f32) -> Result<f32> {
    ensure!(
        (-89.9..=89.9).contains(&value),
        "Наклон должен быть в пределах ±89,9°"
    );
    Ok(value)
}

impl Session {
    pub fn new(settings: Settings) -> Self {
        Self {
            settings,
            edit: xsource::demo(),
            motion_lab: false,
            play: None,
            landscape: None,
            copies: Vec::new(),
            history: VecDeque::new(),
        }
    }

    pub fn editing(&self) -> Result<()> {
        ensure!(
            self.play.is_none(),
            "Сначала завершите пробную игру через simulation_stop"
        );
        Ok(())
    }

    pub fn active(&self) -> (&Scene, Option<&Simulation>) {
        self.play
            .as_ref()
            .map_or((&self.edit, None), |game| (&game.scene, Some(&game.sim)))
    }

    pub fn info(&self) -> Value {
        let (s, sim) = self.active();
        let camera = sim.map_or(s.camera, |p| p.camera(s.camera.fov));
        let forest = Config::from_scene(s).map(|config| {
            let landmarks: Vec<Value> = VISITS
                .iter()
                .map(|m| json!({"key": m.key(), "name": m.label()}))
                .collect();
            let weather = sim
                .and_then(|p| p.wilderness.as_deref())
                .map_or_else(|| Weather::from_scene(s), |w| w.weather);
            json!({
                "layout": config.layout.marker(), "seed": config.seed, "span_m": config.span,
                "density": config.density, "relief": config.relief,
                "weather": weather.key(), "landmarks": landmarks
            })
        });
        let play = sim.map(|p| {
            let motion: Vec<_> = p.motion_states().take(16).map(|state| {
                let phase = match state.phase {
                    motion::Phase::Balancing => "balancing",
                    motion::Phase::Walking => "walking",
                    motion::Phase::Staggering => "staggering",
                    motion::Phase::Bracing => "bracing",
                    motion::Phase::Fallen => "fallen",
                    motion::Phase::Recovering => "recovering",
                };
                json!({
                    "entities": state.entities, "phase": phase, "phase_s": state.phase_seconds,
                    "center_m": state.center_m, "velocity_m_s": state.velocity_mps,
                    "supported_feet": state.supported_feet, "feet_m":state.feet_m,
                    "npc":state.npc,"steps":state.steps,"paused":state.paused,"running":state.running
                })
            }).collect();
            let forest = p.wilderness.as_deref().map(|w| json!({
                "trees": w.world.trees.len(), "moved": w.moved.len(),
                "resident_tiles": w.resident_tiles(), "resident_objects": w.resident_objects(),
                "held_id": w.held, "focus_id": w.focus.map(|o| o.id),
                "bent_plants": w.bent_plants(), "shore_center_m": w.shore.as_ref().map(|a| a.origin),
                "message": w.message
            }));
            json!({
                "ticks": p.tick_count(), "tick_hz": TICK_HZ, "time_s": p.time,
                "feet_m": to_meters(p.player_pos), "velocity_m_s": to_meters(p.player_vel),
                "grounded": p.grounded, "health": p.health, "forest": forest, "motion": motion,
                "water_m3": p.coast.as_ref().map(|c| c.water.water_m3())
            })
        });
        json!({
            "scene": s.name.chars().take(256).collect::<String>(),
            "mode": if sim.is_some() {"play"} else {"edit"},
            "entities": s.entities.len(), "meshes": s.meshes.len(), "materials": s.materials.len(),
            "camera": camera_info(camera), "sun_deg": s.sun.normalize().z.clamp(-1.,1.).asin().to_degrees(),
            "world": forest, "beach": coast::is_beach(s), "motion_lab": self.motion_lab, "simulation": play,
            "undo_depth": self.history.len(), "copies": self.copies.len(),
            "local_source": self.settings.local.is_some()
        })
    }

    pub fn open(&mut self, o: Open) -> Result<CallToolResult> {
        self.editing()?;
        ensure!(
            matches!(o.source, Source::Copy) == o.copy_id.is_some(),
            "Номер copy_id обязателен только для source=copy"
        );
        ensure!(
            matches!(o.source, Source::Forest)
                || (o.layout.is_none()
                    && o.seed.is_none()
                    && o.span_m.is_none()
                    && o.density.is_none()
                    && o.relief.is_none()
                    && o.landmark.is_none()),
            "Параметры генератора доступны только для forest"
        );
        let s = match o.source {
            Source::Demo => xsource::demo(),
            Source::Chamber => {
                xsource::import::load(&self.settings.root.join("examples/test_chamber.vmf"), &[])?
            }
            Source::Beach => coast::beach(),
            Source::Camp => coast::camp(),
            Source::Motion => motion::test_scene(),
            Source::Walk => motion::walk_scene(),
            Source::Local => xsource::import::load(
                self.settings
                    .local
                    .as_deref()
                    .context("При запуске сервера не указан --scene")?,
                &[],
            )?,
            Source::Copy => self.load_copy(o.copy_id.context("Укажите copy_id")?)?,
            Source::Forest => {
                let d = Config::default();
                let config = Config {
                    seed: o.seed.unwrap_or(d.seed),
                    span: o.span_m.unwrap_or(d.span),
                    density: o.density.unwrap_or(d.density),
                    relief: o.relief.unwrap_or(d.relief),
                    layout: match o.layout {
                        Some(Layout::Valley1) => wild::Layout::Original,
                        Some(Layout::Valley2) => wild::Layout::Lowlands,
                        Some(Layout::Valley3) => wild::Layout::Highlands,
                        Some(Layout::Valley4) => wild::Layout::Woodland,
                        Some(Layout::Valley5) => wild::Layout::Glades,
                        Some(Layout::Valley6) | None => wild::Layout::Thickets,
                    },
                };
                let start = o
                    .landmark
                    .as_deref()
                    .unwrap_or("forest")
                    .parse()
                    .map_err(anyhow::Error::msg)?;
                config.scene(start).map_err(anyhow::Error::msg)?
            }
        };
        s.validate()?;
        if Config::from_scene(&s) != Config::from_scene(&self.edit) {
            self.landscape = None;
        }
        self.history.clear();
        self.edit = s;
        self.motion_lab = matches!(o.source, Source::Motion | Source::Walk);
        Ok(CallToolResult::structured(self.info()))
    }

    fn remember(&mut self, change: Change) {
        if self.history.len() >= 64 {
            self.history.pop_front();
        }
        self.history.push_back(change);
    }

    pub fn undo(&mut self) -> Result<CallToolResult> {
        self.editing()?;
        let s = &mut self.edit;
        match self
            .history
            .pop_back()
            .context("Нет изменений для отмены")?
        {
            Change::Entity(id, item) => s.entities[id] = *item,
            Change::Environment(camera, sun, sunlight, haze, weather) => {
                s.camera = camera;
                s.sun = sun;
                s.sunlight = sunlight;
                s.haze = haze;
                weather.apply(s);
            }
        }
        Ok(CallToolResult::structured(self.info()))
    }

    pub fn objects(&self, o: Objects) -> Result<CallToolResult> {
        let (s, _) = self.active();
        let limit = o.limit.unwrap_or(30);
        ensure!((1..=100).contains(&limit), "Лимит должен быть от 1 до 100");
        let offset = o.offset.unwrap_or_default();
        let key = o.filter.unwrap_or_default().to_lowercase();
        ensure!(key.len() <= 1024, "Слишком длинный фильтр");
        let mut matches = 0;
        let mut entries = Vec::new();
        for (id, e) in s.entities.iter().enumerate() {
            if o.id.is_some_and(|target| target != id) {
                continue;
            }
            if !key.is_empty()
                && !e.name.to_lowercase().contains(&key)
                && !format!("{:?}", e.kind).to_lowercase().contains(&key)
            {
                continue;
            }
            if matches >= offset && entries.len() < limit {
                entries.push(describe(id, e));
            }
            matches += 1;
        }
        Ok(CallToolResult::structured(
            json!({"offset":offset, "matched":matches, "objects":entries}),
        ))
    }

    pub fn transform(&mut self, t: Transform) -> Result<CallToolResult> {
        self.editing()?;
        ensure!(
            t.position_m.is_some()
                || t.angles_deg.is_some()
                || t.scale.is_some()
                || t.hidden.is_some(),
            "Задайте хотя бы одно изменение"
        );
        let e = self
            .edit
            .entities
            .get(t.id)
            .context("Нет сущности с таким индексом")?;
        ensure!(
            e.kind != Kind::World && e.property("xsource_ground").is_none(),
            "Системную геометрию мира нельзя перемещать как отдельный предмет"
        );
        let mut next = e.clone();
        if let Some(pos) = t.position_m {
            next.pos = position(pos)?;
        }
        if let Some(angles) = t.angles_deg {
            next.angles = Vec3::from_array(angles);
            ensure!(
                next.angles.is_finite() && next.angles.abs().max_element() <= 3600.,
                "Недопустимые углы"
            );
        }
        if let Some(scale) = t.scale {
            next.scale = Vec3::from_array(scale);
            ensure!(
                next.scale.is_finite()
                    && next.scale.min_element() >= 0.001
                    && next.scale.max_element() <= 65_536.,
                "Недопустимый масштаб"
            );
        }
        if let Some(hidden) = t.hidden {
            next.hidden = hidden;
        }
        let old = std::mem::replace(&mut self.edit.entities[t.id], next);
        if let Err(e) = self.edit.validate() {
            self.edit.entities[t.id] = old;
            return Err(e);
        }
        self.remember(Change::Entity(t.id, Box::new(old)));
        Ok(CallToolResult::structured(describe(
            t.id,
            &self.edit.entities[t.id],
        )))
    }

    pub fn view(&mut self, v: View) -> Result<CallToolResult> {
        self.editing()?;
        let s = &self.edit;
        let mut camera = s.camera;
        let world = Config::from_scene(s);
        if let Some(mark) = v.landmark.as_deref() {
            ensure!(v.position_m.is_none(), "Выберите закладку или позицию");
            let (feet, yaw, pitch) = world
                .context("Закладки доступны в долине")?
                .view(mark.parse().map_err(anyhow::Error::msg)?);
            camera.pos = to_hammer(feet) + Vec3::Z * STAND_EYE;
            camera.yaw = yaw;
            camera.pitch = pitch;
        } else if let Some(pos) = v.position_m {
            camera.pos = position(pos)?;
        } else if v.target_m.is_none()
            && v.yaw_deg.is_none()
            && v.pitch_deg.is_none()
            && v.sun_deg.is_none()
            && v.weather.is_none()
            && v.fov_deg.is_none()
        {
            bail!("Задайте ракурс, солнце или погоду");
        }
        if let Some(target) = v.target_m {
            ensure!(
                v.yaw_deg.is_none() && v.pitch_deg.is_none(),
                "Задайте цель или углы"
            );
            let point = position(target)?;
            ensure!(
                camera.pos.distance(point) > 0.01,
                "Цель должна отличаться от точки съёмки"
            );
            camera.look_at(point);
        }
        if let Some(a) = v.yaw_deg {
            camera.yaw = yaw(a)?;
        }
        if let Some(a) = v.pitch_deg {
            camera.pitch = pitch(a)?;
        }
        if let Some(fov) = v.fov_deg {
            ensure!(
                (15.0..=110.).contains(&fov),
                "Поле зрения должно быть от 15 до 110 градусов"
            );
            camera.fov = fov;
        }
        if let Some(deg) = v.sun_deg {
            ensure!(
                (-8.0..=85.).contains(&deg),
                "Угол солнца должен быть от −8 до 85 градусов"
            );
        }
        let weather = if let Some(mode) = v.weather {
            ensure!(world.is_some(), "Погода доступна только в долине");
            Some(mode.parse::<Weather>().map_err(anyhow::Error::msg)?)
        } else {
            None
        };
        self.remember(Change::Environment(
            s.camera,
            s.sun,
            s.sunlight,
            s.haze,
            Weather::from_scene(s),
        ));
        self.edit.camera = camera;
        if let Some(deg) = v.sun_deg {
            coast::daylight(&mut self.edit, deg);
        }
        if let Some(weather) = weather {
            weather.apply(&mut self.edit);
        }
        Ok(CallToolResult::structured(self.info()))
    }
}
