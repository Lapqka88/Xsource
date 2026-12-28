//! Stream the same seeded terrain and trees that the viewport sees. Only objects
//! with a history need an entry after their original tile has gone out of range.
mod bend;
mod bodies;
mod contact;
mod hydrology;
mod shore;
pub use shore::Shore;
mod walk;
mod waves;
mod weir;
use super::{
    FIXED_STEP, PlayerInput, Simulation,
    rigid::RigidWorld,
    units::{to_hammer, to_meters},
};
use crate::{
    Quat, Scene, Vec2, Vec3, rotation,
    wild::{Config, Landmark, Landscape, Object, Species, VISITS},
};
use bodies::{Active, Chunk};
use rapier3d::prelude::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
pub use waves::Waves;

mod weather;
pub use weather::{Atmosphere, Lightning, Weather};

#[derive(Clone, Debug)]
pub struct FieldBody {
    pub source: Object,
    pub pos: Vec3,
    pub rotation: Quat,
    pub linvel: Vec3,
    pub angvel: Vec3,
    pub wet: f32,
    pub sleeping: bool,
    pub submerged: f32,
    handle: Option<RigidBodyHandle>,
    prev_pos: Vec3,
    prev_rot: Quat,
}
impl FieldBody {
    pub fn pose(&self, alpha: f32) -> (Vec3, Quat) {
        (
            self.prev_pos.lerp(self.pos, alpha),
            self.prev_rot.slerp(self.rotation, alpha),
        )
    }
}
#[derive(Clone, Debug)]
pub struct Wilderness {
    pub world: Arc<Landscape>,
    pub shore: Option<Box<Shore>>,
    // Persistent fine solvers for edited sites, ordered by last use.
    reaches: Vec<Shore>,
    pub waves: Waves,
    brush: bend::Brush,
    pub brush_drag: f32,
    pub sand_focus: Option<Vec3>,
    pub grains: super::Grains,
    pub earth: crate::coast::EarthLoad,
    shovel_timer: f32,
    memory: crate::coast::SoilMemory,
    bed: contact::Bed,
    pub shapes: Option<Arc<crate::wild::Collection>>,
    chunks: BTreeMap<usize, Chunk>,
    active: BTreeMap<u32, Active>,
    pub moved: BTreeMap<u32, FieldBody>,
    pub cuts: BTreeMap<u32, f32>,
    // Short-lived simulation islands around remote events.
    pub(super) action_sites: Vec<Vec2>,
    /// Burnt fuel cells in world coordinates. Components are x, y and
    /// radius in metres. Shared by spread, the ground and the herb layer.
    pub burns: BTreeMap<(i32, i32), Vec3>,
    pub held: Option<u32>,
    pub focus: Option<Object>,
    pub distance: f32,
    pub weather: Weather,
    pub air: Atmosphere,
    pub wet: f32,
    pub wind: Vec2,
    pub gusts: bool,
    pub strong: bool,
    pub help: bool,
    pub swing: f32,
    pub message: String,
    pub message_time: f32,
    pub depth: f32,
    pub swimming: bool,
    hand_target: Vec3,
    grip: Vec3,
    grab_distance: f32,
    cooldown: f32,
    time: f32,
}
impl Wilderness {
    pub(super) fn new(
        config: Config,
        weather: Weather,
        feet: Vec3,
        r: &mut RigidWorld,
    ) -> Option<Self> {
        let mut result = Self {
            world: Landscape::shared(config).ok()?,
            shore: None,
            reaches: Vec::new(),
            waves: Waves::default(),
            brush: Default::default(),
            brush_drag: 0.,
            sand_focus: None,
            grains: Default::default(),
            earth: Default::default(),
            shovel_timer: 0.,
            memory: Default::default(),
            bed: Default::default(),
            shapes: crate::wild::Collection::local(),
            chunks: BTreeMap::new(),
            active: BTreeMap::new(),
            moved: BTreeMap::new(),
            cuts: BTreeMap::new(),
            action_sites: Vec::new(),
            burns: BTreeMap::new(),
            held: None,
            focus: None,
            distance: 0.,
            weather,
            air: Atmosphere::new(weather, config.seed),
            wet: weather.rain() * 0.62,
            wind: weather.wind(),
            gusts: false,
            strong: false,
            help: false,
            swing: 0.,
            message: String::new(),
            message_time: 0.,
            depth: 0.,
            swimming: false,
            hand_target: Vec3::ZERO,
            grip: Vec3::ZERO,
            grab_distance: 1.55,
            cooldown: 0.,
            time: 0.,
        };
        r.world
            .narrow_phase
            .set_query_dispatcher(super::coast::BedQueries);
        r.world.integration_parameters.max_ccd_substeps = 2;
        result.stream(r, to_meters(feet));
        result.shift_shore(to_meters(feet), false);
        result.sync_shore(r);
        Some(result)
    }
    /// Burn mask for a patch of the ground cover. Query once per patch.
    pub fn burn_marks(&self, center: Vec2, half: f32) -> Vec<Vec3> {
        if self.burns.is_empty() {
            return Vec::new();
        }
        let reach = half + 2.55;
        let lo = (center.x - reach).floor() as i32;
        let hi = (center.x + reach).floor() as i32;
        self.burns
            .range((lo, i32::MIN)..=(hi, i32::MAX))
            .filter_map(|(_, b)| ((b.y - center.y).abs() <= reach).then_some(*b))
            .collect()
    }
    pub fn resident_tiles(&self) -> usize {
        self.chunks.len()
    }
    pub fn resident_objects(&self) -> usize {
        self.active.len() + self.moved.values().filter(|b| b.handle.is_some()).count()
    }
    pub fn has_collider(&self, id: u32) -> bool {
        self.active.contains_key(&id) || self.moved.get(&id).is_some_and(|b| b.handle.is_some())
    }
    fn note(&mut self, text: &str) {
        self.message = text.to_owned();
        self.message_time = 2.
    }
    fn update_air(&mut self, k: super::CoastInput, feet: Vec3, sprint: bool) {
        self.time += FIXED_STEP;
        self.cooldown = (self.cooldown - FIXED_STEP).max(0.);
        self.swing = (self.swing - FIXED_STEP * 3.1).max(0.);
        self.message_time = (self.message_time - FIXED_STEP).max(0.);
        if k.help {
            self.help = !self.help
        }
        if k.strong {
            self.strong = !self.strong;
            self.note(if self.strong {
                "Усиленный захват"
            } else {
                "Обычный захват"
            });
        }
        if k.surge {
            self.weather = self.weather.next();
            self.note(self.weather.label());
        }
        if k.unpin {
            if sprint {
                if self.offshore_swell(feet.truncate()) {
                    self.note("Импульс в море в 112 м к западу");
                } else {
                    self.note("Для дальней волны перейди на прибой (8) и выжди 5 секунд");
                }
            } else if self.surge() {
                self.note("Идёт волна");
            } else {
                self.note("Подойди к воде или дождись спада волны");
            }
        }
        if k.wind {
            self.gusts = !self.gusts;
        }
        let gust = 1. + 0.19 * (self.time * 1.72).sin() + 0.12 * (self.time * 3.35).cos();
        self.air.step(
            self.weather,
            &mut self.wind,
            gust * if self.gusts { 2.8 } else { 1. },
            &self.world,
            feet,
        );
        self.wet = (self.wet
            + FIXED_STEP * (self.air.rain() * (1. - self.wet) * 0.18 - 0.007 * self.wet))
            .clamp(0., 1.);
    }
    fn action(
        &mut self,
        r: &mut RigidWorld,
        input: PlayerInput,
        eye: Vec3,
        dir: Vec3,
        velocity: Vec3,
    ) {
        let key = input.coast;
        let hit = self.trace(r, eye, dir);
        self.focus = hit.map(|(o, _)| o);
        self.distance = hit.map_or(0., |(_, d)| d);
        self.shovel_timer = (self.shovel_timer - FIXED_STEP).max(0.);
        if key.dig || key.dump || key.tamp {
            if self.shovel_timer == 0. {
                self.shovel_timer = 0.19;
                self.earth_tool(key, eye, dir, hit.map_or(3.85, |h| h.1.min(3.85)));
            }
            return;
        }
        if self.sand_hand(input, eye, dir, velocity, hit.map_or(4., |h| h.1)) {
            return;
        }
        if let Some(id) = self.held {
            if key.throw || input.interact || key.release {
                if key.throw
                    && let Some(field) = self.moved.get(&id)
                    && let Some(h) = field.handle
                {
                    let b = &mut r.world.bodies[h];
                    let speed = if self.strong {
                        18.
                    } else {
                        (175. / b.mass()).sqrt().min(14.)
                    };
                    b.apply_impulse(dir * speed * b.mass(), true);
                }
                self.held = None;
            }
        } else if let Some((o, d)) = hit {
            let wood = o.kind.tree() && !self.moved.contains_key(&o.id);
            let p = eye + dir * d;
            if (key.press || key.tap || key.scrape) && d <= 2.75 && self.cooldown <= 0. && wood {
                self.cooldown = 0.43;
                self.swing = 1.;
                let cut = self.cuts.entry(o.id).or_default();
                let area = std::f32::consts::PI * o.radius * o.radius;
                *cut = (*cut + 0.013 * (560. / o.kind.density()) / area).min(1.);
                if *cut >= 1. {
                    self.release_object(r, o);
                    if let Some(h) = self.moved[&o.id].handle {
                        let b = &mut r.world.bodies[h];
                        let direction =
                            dir.truncate().try_normalize().unwrap_or(Vec2::X).extend(0.);
                        // The hinge releases with a small angular impulse. After
                        // this, gravity, inertia and actual neighbours decide the fall.
                        b.apply_impulse_at_point(
                            direction * o.mass_kg() * 0.55,
                            o.pos + Vec3::Z * o.height * 0.73,
                            true,
                        );
                    }
                    self.note("Ствол падает");
                }
            } else if (key.grab || input.interact || key.push) && d < 3.8 {
                if wood {
                    self.note("ПКМ   Рубить у основания")
                } else if o.kind == Species::Stump || o.kind == Species::Shrub {
                    self.note("Корни держат в земле")
                } else if !self.strong && o.mass_kg() > if key.push { 450. } else { 36. } {
                    self.note("Слишком тяжело • G   Усилить захват")
                } else {
                    self.release_object(r, o);
                    if let Some(h) = self.moved[&o.id].handle {
                        let b = &mut r.world.bodies[h];
                        if key.push {
                            b.apply_impulse_at_point(
                                dir * FIXED_STEP
                                    * (b.mass() * 22.).min(if self.strong {
                                        120000.
                                    } else {
                                        510.
                                    }),
                                p,
                                true,
                            );
                        } else {
                            self.held = Some(o.id);
                            self.grip = b.position().inverse() * p;
                            self.grab_distance = d.clamp(1.05, 2.1);
                        }
                    }
                }
            }
        }
        self.grab_distance = (self.grab_distance - f32::from(input.cycle) * 0.15).clamp(0.74, 3.8);
        self.hand_target = eye + dir * self.grab_distance;
    }
}
impl Simulation {
    pub(super) fn wild_controls(&mut self, scene: &mut Scene, input: PlayerInput) {
        let w = self.wilderness.as_mut().unwrap();
        if let Some(mark) = input
            .slot
            .checked_sub(1)
            .and_then(|i| VISITS.get(i as usize))
            .copied()
        {
            let (feet, yaw, pitch) = w.world.config.view(mark);
            self.yaw = yaw;
            self.pitch = pitch;
            self.player_pos = to_hammer(feet);
            self.player_vel = Vec3::ZERO;
            self.noclip = mark == Landmark::Vista;
            self.grounded = false;
            self.clock.previous_eye = None;
            w.held = None;
            w.note(mark.label());
        }
        if input.coast.light {
            crate::coast::daylight(
                scene,
                if scene.sun.z > 0.67 {
                    8.
                } else if scene.sun.z < 0.24 {
                    34.
                } else {
                    62.
                },
            );
        }
        let feet = to_meters(self.player_pos);
        w.stream(&mut self.rigids, feet);
        w.shift_shore(
            feet,
            input.coast.dig || input.coast.dump || input.coast.tamp,
        );
        w.settle_stones(&mut self.rigids, feet);
        w.update_air(input.coast, feet, input.sprint);
        w.push_brush(feet, to_meters(self.player_vel), self.noclip, FIXED_STEP);
        let eye = feet + Vec3::Z * to_meters(self.eye_height);
        let dir = rotation(Vec3::new(self.pitch, self.yaw, 0.)) * Vec3::X;
        w.action(
            &mut self.rigids,
            input,
            eye,
            dir,
            to_meters(self.player_vel),
        );
        if self.noclip {
            w.swimming = false;
            w.depth = (w.surface(feet.truncate()).water - feet.z).max(0.);
        }
    }
}
