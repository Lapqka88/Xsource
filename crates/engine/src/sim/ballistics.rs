//! Fixed-step game projectiles and transient pressure fronts. Distances are
//! metres here. Convert at the scene queries, sounds and animation boundary.
use super::{
    FIXED_STEP, Simulation,
    units::{to_hammer, to_meters},
    workshop::{trace_except, trace_surface},
};
use crate::{Scene, Vec2, Vec3};
use std::collections::BTreeSet;
mod air;
pub(super) mod effects;
mod marks;
pub use effects::{Effect, Fire, Mote};
pub use marks::{Decal, DecalKind, MAX_DECALS};
mod sound;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Payload {
    Tracer,
    Shell,
    Flare,
}
impl Payload {
    pub fn next(self) -> Self {
        match self {
            Self::Shell => Self::Tracer,
            Self::Tracer => Self::Flare,
            Self::Flare => Self::Shell,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Shell => "Фугас",
            Self::Tracer => "Трассер",
            Self::Flare => "Зажигательный",
        }
    }
}
#[derive(Clone, Debug)]
pub struct Round {
    pub pos: Vec3,
    pub velocity: Vec3,
    pub kind: Payload,
    pub travel: f32,
    pub rebounds: u8,
    range: f32,
    damage: f32,
    wet: bool,
    workshop: bool,
}

#[derive(Clone, Debug)]
struct Front {
    pos: Vec3,
    power: f32,
    radius: f32,
    wet: bool,
    field: BTreeSet<u32>,
    touched: BTreeSet<usize>,
    player: bool,
}

#[derive(Default, Clone, Debug)]
pub struct Ordnance {
    pub selected: Option<Payload>,
    pub rounds: Vec<Round>,
    pub particles: Vec<Mote>,
    pub decals: Vec<Decal>,
    pub fires: Vec<Fire>,
    air: air::Air,
    fronts: Vec<Front>,
    sounds: Vec<sound::Arrival>,
    seed: u32,
    visual_seed: u32,
    cooldown: f32,
    tick: u32,
    pub impacts: u32,
    pub detonations: u32,
    pub last_distance: f32,
    pub excavated_m3: f64,
    pub escaped_m3: f64,
    pub echoes: u32,
}
impl Ordnance {
    fn rand(&mut self) -> f32 {
        self.seed = self.seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (self.seed >> 8) as f32 / 16777216.
    }
    /// Local velocity disturbance in m/s and normalized thermal excess, in world metres.
    pub fn air_at(&self, p: Vec3) -> (Vec3, f32) {
        let gas = self.air.at(p);
        (gas.truncate(), gas.w)
    }
    pub fn active_fronts(&self) -> usize {
        self.fronts.len()
    }
}

impl Simulation {
    /// Fire from the camera in the standalone range. No external assets needed.
    pub fn launch(&mut self, s: &mut Scene, kind: Payload) -> bool {
        if self.ordnance.cooldown > 0. || self.health <= 0. || self.wilderness.is_none() {
            return false;
        }
        let p = to_meters(self.player_pos + Vec3::Z * self.eye_height);
        let dir = crate::rotation(Vec3::new(self.pitch, self.yaw, 0.)) * Vec3::X;
        let (speed, damage, gap) = match kind {
            Payload::Shell => (35., 155., 0.78),
            Payload::Flare => (24., 30., 0.42),
            Payload::Tracer => (174., 32., 0.092),
        };
        if self.ordnance.rounds.len() >= 256 {
            return false;
        }
        self.ordnance.cooldown = gap;
        let velocity = dir * speed + to_meters(self.player_vel);
        self.ordnance.rounds.push(Round {
            pos: p,
            velocity,
            kind,
            damage,
            travel: 0.,
            range: 500.,
            rebounds: 0,
            wet: false,
            workshop: false,
        });
        self.ordnance.muzzle(
            p + dir * 0.65 - Vec3::Z * 0.07,
            dir,
            match kind {
                Payload::Tracer => effects::Flash::Rifle,
                Payload::Shell => effects::Flash::Launcher,
                Payload::Flare => effects::Flash::Flare,
            },
        );
        self.ordnance.report(s, p, sound::Cue::Launch, 0., 0.48);
        self.combat.flash(
            None,
            to_hammer(p),
            to_hammer(p + dir * 0.25),
            self.ordnance.tick,
            false,
        );
        true
    }
    pub(super) fn fire_workshop(&mut self, p: Vec3, dir: Vec3, damage: f32, range: f32) {
        if self.ordnance.rounds.len() >= 256 {
            return;
        }
        self.ordnance.rounds.push(Round {
            pos: p,
            velocity: dir * 196.,
            kind: Payload::Tracer,
            damage,
            travel: 0.,
            range,
            rebounds: 0,
            wet: false,
            workshop: true,
        });
    }

    pub(super) fn advance_ordnance(&mut self, s: &mut Scene) {
        let mut state = std::mem::take(&mut self.ordnance);
        state.cooldown = (state.cooldown - FIXED_STEP).max(0.);
        state.tick = state.tick.wrapping_add(1);
        state.update_effects(self);
        state.age_decals(self, s);
        let mut rounds = std::mem::take(&mut state.rounds);
        rounds.retain_mut(|r| state.fly(self, s, r));
        state.rounds = rounds;
        let mut fronts = std::mem::take(&mut state.fronts);
        fronts.retain_mut(|f| f.advance(self, s));
        state.fronts = fronts;
        if let Some(w) = &mut self.wilderness {
            w.action_sites.clear();
            w.action_sites
                .extend(state.fronts.iter().map(|f| f.pos.truncate()));
            w.action_sites.extend(
                state
                    .rounds
                    .iter()
                    .filter(|r| r.kind != Payload::Tracer)
                    .map(|r| r.pos.truncate())
                    .take(6),
            );
            w.action_sites
                .extend(state.fires.iter().map(|f| f.pos.truncate()).take(8));
        }
        state.play_arrivals(self, s);
        self.ordnance = state;
    }
    /// Game damage scale, shared by Workshop and the range.
    pub fn detonate(&mut self, s: &mut Scene, p: Vec3, damage: f32) {
        if !p.is_finite() || !damage.is_finite() || damage <= 0. {
            return;
        }
        let mut state = std::mem::take(&mut self.ordnance);
        state.burst(self, s, p, damage);
        self.ordnance = state;
    }
}

fn drag(v: Vec3, wind: Vec3, wet: bool, dt: f32) -> Vec3 {
    let rel = v - wind;
    let damping = if wet { 1.24 } else { 0.00165 };
    wind + rel / (1. + dt * damping * rel.length()) - Vec3::Z * (9.81 * dt)
}

impl Ordnance {
    fn fly(&mut self, sim: &mut Simulation, s: &mut Scene, r: &mut Round) -> bool {
        let wind = sim.wilderness.as_ref().map_or(Vec3::ZERO, |w| {
            if r.wet {
                w.flow(r.pos.truncate())
            } else {
                w.wind.extend(0.)
            }
        });
        let v = drag(r.velocity, wind, r.wet, FIXED_STEP);
        let step = (v + r.velocity) * (0.5 * FIXED_STEP);
        r.velocity = v;
        let dir = step.normalize_or_zero();
        let distance = step.length().min(r.range - r.travel);
        if distance < 1e-5 || r.wet && v.length() < 1.8 {
            return false;
        }
        let hit = trace_surface(sim, s, to_hammer(r.pos), dir, to_hammer(distance), None);
        let mut d = hit.map_or(distance, |(h, _)| to_meters(h.distance));
        let mut entered = false;
        if !r.wet
            && let Some(w) = sim.wilderness.as_ref()
        {
            let submerged = |p: Vec3| {
                let a = w.surface(p.truncate());
                a.depth() > 0.008 && p.z < a.water
            };
            // Trace the free surface as well as solid geometry, including
            // shallow streams narrower than a single 60 Hz travel segment.
            let parts = (d / 0.32).ceil().max(1.) as usize;
            for k in 1..=parts {
                let mut end = d * k as f32 / parts as f32;
                if submerged(r.pos + dir * end) {
                    let mut lo = d * (k - 1) as f32 / parts as f32;
                    for _ in 0..7 {
                        let m = 0.5 * (lo + end);
                        if submerged(r.pos + dir * m) {
                            end = m
                        } else {
                            lo = m
                        }
                    }
                    d = end;
                    entered = true;
                    break;
                }
            }
        }
        let start = r.pos;
        r.pos += dir * d;
        r.travel += d;
        self.streak(start, r.pos, r.kind, r.wet);
        if !r.wet {
            self.wake(sim, start, r.pos, r.damage);
        }
        if r.workshop
            && (entered || hit.is_some())
            && let Some(trial) = &mut sim.trial
        {
            trial.impact_flash(s, to_hammer(r.pos));
        }
        if entered {
            self.impacts += 1;
            self.last_distance = r.travel;
            r.wet = true;
            if r.kind == Payload::Shell {
                self.burst(sim, s, r.pos, r.damage);
                return false;
            }
            if let Some(w) = &mut sim.wilderness {
                w.strike_water(r.pos.truncate(), 0.55, dir.truncate() * 11., 1.4);
                if let Some(b) = w.shore.as_mut().filter(|b| b.contains(r.pos.truncate())) {
                    b.water
                        .disturb(b.local(r.pos.truncate()), 0.2, dir.truncate() * 0.1, 0.14);
                }
            }
            self.splash(r.pos, 0.27);
            r.velocity *= 0.34;
            r.damage *= 0.22;
            return r.kind == Payload::Tracer;
        }
        let Some((hit, object)) = hit else {
            return r.travel < r.range;
        };
        self.impacts += 1;
        self.last_distance = r.travel;
        let n = if hit.normal.dot(dir) > 0. {
            -hit.normal
        } else {
            hit.normal
        };
        let p = r.pos + n * 0.022;
        self.imprint(sim, s, &hit, object, r, n);
        if r.kind == Payload::Shell {
            self.burst(sim, s, p, r.damage);
            return false;
        }
        let field = hit.entity == usize::MAX;
        let mut hard = (!field)
            .then(|| sim.body_state(hit.entity))
            .flatten()
            .and_then(|b| b.material)
            .map_or(!field, |m| {
                matches!(
                    m.key,
                    "steel" | "aluminum" | "concrete" | "brick" | "copper"
                )
            });
        if let Some(w) = &mut sim.wilderness
            && field
        {
            let a = w.surface(p.truncate());
            hard = object.map_or_else(
                || a.h > p.z - 0.09 && crate::coast::Soil::habitat(a).law().bearing_pa > 16000.,
                |o| {
                    matches!(
                        o.kind,
                        crate::wild::Species::Rock | crate::wild::Species::Pebble
                    )
                },
            );
            if w.impact(&mut sim.rigids, r.pos, dir, r.damage) {
                sim.inventory.hit_feedback = 0.16;
                if let Some(t) = &mut sim.trial {
                    t.hits += 1;
                }
            }
        } else {
            let actor = sim.combat.guards.contains_key(&hit.entity);
            hard &= !actor;
            let damage = if r.kind == Payload::Flare && sim.structures.is_member(hit.entity) {
                sim.structures.ignite(hit.entity);
                r.damage * 0.16
            } else {
                r.damage
            };
            strike_target(sim, s, hit.entity, r.pos, dir, damage, false);
        }
        if r.kind == Payload::Flare && !sim.structures.is_member(hit.entity) {
            self.ignite(sim, p, 1.);
        }
        let moisture = sim.wilderness.as_ref().map_or(0., |w| {
            let ground = w.surface(p.truncate());
            (w.air.rain() * 0.7 + w.wet * 0.5 + if field { ground.wet * 0.65 } else { 0. }).min(1.)
        });
        self.hit_debris(p, n, hard, r.wet, r.damage, moisture);
        if !r.workshop || self.tick.is_multiple_of(3) {
            let t = to_meters(sim.player_pos).distance(p) / 340.;
            self.report(s, p, sound::Cue::Tap, t, 0.24);
        }
        if hard && r.kind == Payload::Tracer && !r.wet && r.rebounds == 0 && -dir.dot(n) < 0.31 {
            r.velocity = (v - 2. * n * v.dot(n)) * 0.51;
            r.pos = p;
            r.damage *= 0.30;
            r.rebounds += 1;
            return true;
        }
        false
    }

    fn burst(&mut self, sim: &mut Simulation, s: &mut Scene, p: Vec3, damage: f32) {
        if self.fronts.len() >= 24 {
            return;
        }
        let power = (damage / 150.).clamp(0.18, 1.52);
        let mut wet = false;
        let mut dust = 1.;
        let mut ground = false;
        self.detonations += 1;
        let seed = self.rand() * std::f32::consts::TAU;
        if let Some(w) = &mut sim.wilderness {
            let a = w.surface(p.truncate());
            wet = a.depth() > 0.01 && p.z <= a.water + 0.07;
            dust = (1. - a.wet * 0.84 - w.air.rain() * 0.63).clamp(0.05, 1.);
            ground = (p.z - a.h).abs() < 1.45;
            if ground {
                w.gust_at(p.truncate(), Vec2::ZERO, 2.6 * power.sqrt(), 1.6);
            }
            if a.depth() > 0.005 && p.z < a.water + 1.6 {
                w.strike_water(p.truncate(), 1.75, Vec2::ZERO, 72. * power);
                if let Some(b) = w.shore.as_mut().filter(|b| b.contains(p.truncate())) {
                    b.water
                        .disturb(b.local(p.truncate()), 1.2, Vec2::ZERO, 1.8 * power);
                }
            }
            if (p.z - a.h).abs() < 1.45 && p.truncate().abs().max_element() + 4. < w.world.extent()
            {
                let feet = to_meters(sim.player_pos);
                w.prepare_crater(feet, p);
                let (removed, escaped) = w.crater(p, power * if wet { 0.45 } else { 1. }, seed);
                self.excavated_m3 += removed;
                self.escaped_m3 += escaped;
            }
        }
        if wet {
            self.splash(p, power.sqrt() * 1.75);
        } else {
            let shape = if !ground {
                effects::Burst::Air
            } else if damage < 95. {
                effects::Burst::Charge
            } else {
                effects::Burst::Ground
            };
            self.fireball(p, power.sqrt(), dust, shape);
            self.ignite(sim, p, power.min(1.));
            if let Some(w) = &mut sim.wilderness
                && (w.surface(p.truncate()).h - p.z).abs() < 1.6
            {
                w.burns.insert(
                    (p.x.floor() as i32, p.y.floor() as i32),
                    p.truncate().extend(1.73 * power.sqrt()),
                );
            }
        }
        self.fronts.push(Front {
            pos: p,
            power: damage.min(240.),
            radius: 0.,
            wet,
            field: Default::default(),
            touched: Default::default(),
            player: false,
        });
        self.boom(sim, s, p, wet);
    }
}

fn shelter(sim: &Simulation, s: &Scene, p: Vec3, at: Vec3, ignore: Option<usize>) -> f32 {
    let diff = at - p;
    let d = diff.length();
    if d > 0.28
        && trace_except(sim, s, to_hammer(p), diff / d, to_hammer(d - 0.13), ignore).is_some()
    {
        0.13
    } else {
        1.
    }
}

impl Front {
    fn advance(&mut self, sim: &mut Simulation, s: &mut Scene) -> bool {
        self.radius = (self.radius + FIXED_STEP * if self.wet { 145. } else { 82. }).min(6.5);
        let p = self.pos;
        let radius = self.radius;
        let mut damage = self.power;
        if self.wet {
            damage *= 0.66;
        }
        if let Some(w) = &mut sim.wilderness
            && w.pressure(&mut sim.rigids, p, Vec3::Z, damage, radius, &mut self.field)
        {
            sim.inventory.hit_feedback = 0.16;
        }
        let eye = to_meters(sim.player_pos) + Vec3::Z * 0.86;
        let range = eye.distance(p);
        if !self.player && range <= radius {
            self.player = true;
            let f = shelter(sim, s, p, eye, None) * (1. - range / 6.5);
            sim.inventory
                .damage(&mut sim.health, damage.min(120.) * 0.44 * f);
        }
        let targets = sim
            .body_states()
            .map(|b| (b.entity, b.center_m))
            .chain(
                sim.brushes
                    .iter()
                    .filter(|b| b.is_breakable && !b.broken)
                    .map(|b| {
                        (
                            b.entity,
                            to_meters(s.bounds(&s.entities[b.entity]).center()),
                        )
                    }),
            )
            .chain(
                sim.motion_states()
                    .filter_map(|m| Some((m.npc?, m.center_m))),
            )
            .chain(
                sim.motions
                    .iter()
                    .filter_map(|m| m.clip_state())
                    .map(|(id, _)| (id, to_meters(s.entities[id].pos) + Vec3::Z)),
            )
            .filter(|&(_, center)| center.distance(p) <= radius)
            .collect::<Vec<_>>();
        for (id, center) in targets {
            if !self.touched.insert(id) {
                continue;
            }
            let delta = center - p;
            let mut axis = (delta.normalize_or_zero() + Vec3::Z * 0.24).normalize_or_zero();
            let mut point = center - Vec3::Z * 0.19;
            let factor = (1. - delta.length() / 6.5) * shelter(sim, s, p, center, Some(id));
            let mut load = damage * factor;
            if sim.structures.is_member(id) {
                // A short pulse couples most strongly to the panel facing the hit.
                let e = &s.entities[id];
                let q = crate::rotation(e.angles);
                let local = q.conjugate() * delta;
                let size = to_meters(s.meshes[e.mesh.unwrap()].bounds.size() * e.scale.abs());
                // Integrate the impulse along the panel normal. Radial-only
                // pressure wedges thin fragments between their neighbours.
                let k = if size.x <= size.y.min(size.z) {
                    0
                } else if size.y <= size.z {
                    1
                } else {
                    2
                };
                let normal = Vec3::AXES[k] * local[k].signum();
                let tangent = local - local[k] * Vec3::AXES[k];
                let flatness = 1. - size.min_element() / size.max_element();
                axis = (axis + q * normal * flatness * 3.6).normalize_or_zero();
                point = center
                    - q * (tangent.clamp(-size * 0.22, size * 0.22) + normal * size[k] * 0.48);
                load /= 1. + 1.68 * delta.length_squared();
                if load > 84. && !self.wet {
                    sim.structures.ignite(id);
                }
            }
            strike_target(sim, s, id, point, axis, load, true);
        }
        radius < 6.5
    }
}

fn strike_target(
    sim: &mut Simulation,
    s: &mut Scene,
    id: usize,
    p: Vec3,
    dir: Vec3,
    damage: f32,
    blast: bool,
) {
    sim.damage_scenery(s, id, damage);
    if let Some(g) = sim.combat.guards.get_mut(&id) {
        if g.hp > 0. {
            sim.spray.emit(to_hammer(p), dir, damage)
        }
        g.wounded(damage);
    }
    let push = if blast {
        (damage * 2.7).min(410.)
    } else {
        (damage * 1.6).min(165.)
    };
    // Do not discard the entire impact on a light prop when the rigid
    // world's angular-speed guard rejects the full lever arm.
    let mut accepted = false;
    let speed = if sim.structures.is_member(id) {
        9.
    } else {
        24.
    };
    let push = sim
        .body_state(id)
        .map_or(push, |b| push.min(b.mass_kg * speed));
    for factor in [1., 0.5, 0.25, 0.125] {
        if sim.apply_impulse_at(id, dir * push * factor, to_hammer(p)) {
            accepted = true;
            break;
        }
    }
    if accepted || sim.combat.guards.contains_key(&id) {
        sim.inventory.hit_feedback = 0.16;
        if let Some(t) = &mut sim.trial {
            t.hits += 1;
            t.points += damage;
        }
    }
}
