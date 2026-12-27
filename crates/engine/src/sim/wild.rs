//! Stream the same seeded terrain and trees that the viewport sees. Only objects
//! with a history need an entry after their original tile has gone out of range.
mod bend;
mod bodies;
mod contact;
mod shore;
pub use shore::Shore;
mod walk;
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

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Weather {
    #[default]
    Clear,
    Mist,
    Rain,
    Thunder,
}
impl Weather {
    pub fn label(self) -> &'static str {
        match self {
            Self::Clear => "Ясно",
            Self::Mist => "Туман",
            Self::Rain => "Дождь",
            Self::Thunder => "Гроза",
        }
    }
    pub fn next(self) -> Self {
        match self {
            Self::Clear => Self::Mist,
            Self::Mist => Self::Rain,
            Self::Rain => Self::Thunder,
            Self::Thunder => Self::Clear,
        }
    }
    pub fn rain(self) -> f32 {
        match self {
            Self::Rain => 0.62,
            Self::Thunder => 1.,
            _ => 0.,
        }
    }
    pub fn wind(self) -> Vec2 {
        Vec2::new(0.86, 0.51)
            * match self {
                Self::Clear => 2.1,
                Self::Mist => 0.73,
                Self::Rain => 4.8,
                Self::Thunder => 10.5,
            }
    }
}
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
    brush: bend::Brush,
    pub brush_drag: f32,
    pub sand_focus: Option<Vec3>,
    pub grains: super::Grains,
    memory: crate::coast::SoilMemory,
    bed: contact::Bed,
    pub shapes: Option<Arc<crate::wild::Collection>>,
    chunks: BTreeMap<usize, Chunk>,
    active: BTreeMap<u32, Active>,
    pub moved: BTreeMap<u32, FieldBody>,
    pub cuts: BTreeMap<u32, f32>,
    pub held: Option<u32>,
    pub focus: Option<Object>,
    pub distance: f32,
    pub weather: Weather,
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
    pub(super) fn new(config: Config, feet: Vec3, r: &mut RigidWorld) -> Option<Self> {
        let mut result = Self {
            world: Landscape::shared(config).ok()?,
            shore: None,
            brush: Default::default(),
            brush_drag: 0.,
            sand_focus: None,
            grains: Default::default(),
            memory: Default::default(),
            bed: Default::default(),
            shapes: crate::wild::Collection::local(),
            chunks: BTreeMap::new(),
            active: BTreeMap::new(),
            moved: BTreeMap::new(),
            cuts: BTreeMap::new(),
            held: None,
            focus: None,
            distance: 0.,
            weather: Weather::Clear,
            wet: 0.,
            wind: Weather::Clear.wind(),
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
        result.shift_shore(to_meters(feet));
        result.sync_shore(r);
        Some(result)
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
    fn update_air(&mut self, k: super::CoastInput) {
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
            if self.surge() {
                self.note("Идёт волна");
            } else {
                self.note("Подойди к воде или дождись спада волны");
            }
        }
        if k.wind {
            self.gusts = !self.gusts;
        }
        let gust = 1. + 0.19 * (self.time * 1.72).sin() + 0.12 * (self.time * 3.35).cos();
        self.wind = self.wind.lerp(
            self.weather.wind() * gust * if self.gusts { 2.8 } else { 1. },
            0.03,
        );
        self.wet = (self.wet
            + FIXED_STEP * (self.weather.rain() * (1. - self.wet) * 0.18 - 0.007 * self.wet))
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
        w.shift_shore(feet);
        w.update_air(input.coast);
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
