//! Translational prop dynamics. Scene transforms and collision queries stay
//! in HU. Integrate velocities, impulses and the grab constraint in SI.
use super::{
    PROP_HOLD_DIST, PROP_MAX_PICKUP_MASS, PropBody, Simulation,
    collision::ContactTarget,
    materials::{self, PhysicalMaterial},
    prop_world_bounds,
    units::{to_hammer, to_meters},
};
use crate::{Bounds, Entity, Scene, Vec3, io::prop_f32, rotation};
use std::time::Instant;

const SUBSTEPS: u32 = 2;
const MAX_SPEED_MPS: f32 = 60.;
const REST_SPEED_MPS: f32 = 0.06;
const MAX_CONTACT_EVENTS: usize = 4096;

#[derive(Clone, Copy, Debug)]
pub struct BodyState {
    pub entity: usize,
    pub material: Option<&'static PhysicalMaterial>,
    pub velocity_mps: Vec3,
    pub mass_kg: f32,
    pub asleep: bool,
    pub motion_disabled: bool,
}
impl BodyState {
    pub fn kinetic_energy_j(self) -> f32 {
        0.5 * self.mass_kg * self.velocity_mps.length_squared()
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ContactEvent {
    pub entity: usize,
    pub other: Option<usize>,
    /// Center of the contacting AABB face. Not a triangle manifold.
    pub face_center_hu: Vec3,
    pub normal: Vec3,
    pub impulse_ns: Vec3,
}

#[derive(Clone, Copy, Debug)]
pub struct GrabSettings {
    pub max_mass_kg: f32,
    pub max_force_n: f32,
    pub frequency_hz: f32,
    pub damping_ratio: f32,
}

impl GrabSettings {
    pub fn from_entity(e: &Entity) -> Self {
        Self {
            max_mass_kg: prop_f32(e, "xsource_grab_kg", PROP_MAX_PICKUP_MASS).clamp(0., 500.),
            max_force_n: prop_f32(e, "xsource_grab_n", 1800.).clamp(0., 50000.),
            frequency_hz: prop_f32(e, "xsource_grab_hz", 4.).clamp(0.5, 12.),
            damping_ratio: prop_f32(e, "xsource_grab_damping", 1.).clamp(0.2, 3.),
        }
    }
}

impl PropBody {
    pub(super) fn refresh_bounds(&mut self, scene: &Scene) {
        let e = &scene.entities[self.entity];
        let b = scene.bounds(e);
        self.half_extents = (b.size() * 0.5).max(Vec3::splat(2.));
        self.center_offset = b.center() - e.pos;
        self.support = None;
    }

    fn state(&self) -> BodyState {
        BodyState {
            entity: self.entity,
            material: self.material,
            velocity_mps: self.velocity_mps,
            mass_kg: self.mass_kg,
            asleep: self.asleep,
            motion_disabled: self.motion_disabled,
        }
    }

    fn grab_force(&self, error_m: Vec3, target_mps: Vec3, gravity: f32, dt: f32) -> Vec3 {
        // Implicit damped spring with weight compensation and a force ceiling.
        let w = std::f32::consts::TAU * self.grab.frequency_hz;
        let damping = 2. * self.grab.damping_ratio * w;
        let relative = target_mps - self.velocity_mps;
        let acceleration = (error_m * (w * w) + relative * (damping + dt * w * w))
            / (1. + dt * (damping + dt * w * w));
        ((acceleration + Vec3::Z * gravity) * self.mass_kg).clamp_length_max(self.grab.max_force_n)
    }
}

fn coefficients(a: Option<&PhysicalMaterial>, b: Option<&PhysicalMaterial>) -> (f32, f32, f32) {
    match (a, b) {
        (Some(a), Some(b)) => (
            (a.static_friction * b.static_friction).sqrt(),
            (a.dynamic_friction * b.dynamic_friction).sqrt(),
            a.restitution.max(b.restitution),
        ),
        (Some(m), None) | (None, Some(m)) => (m.static_friction, m.dynamic_friction, m.restitution),
        _ => (0.48, 0.32, 0.28),
    }
}

impl Simulation {
    fn body_index(&self, entity: usize) -> Option<usize> {
        self.props
            .binary_search_by_key(&entity, |body| body.entity)
            .ok()
    }

    pub fn body_state(&self, entity: usize) -> Option<BodyState> {
        let i = self.body_index(entity)?;
        (!self.killed.contains(&entity)).then(|| self.props[i].state())
    }

    pub fn body_states(&self) -> impl Iterator<Item = BodyState> + '_ {
        self.props
            .iter()
            .filter(|b| !self.killed.contains(&b.entity))
            .map(PropBody::state)
    }

    /// Events for the last completed tick. Never apply them as forces again.
    pub fn contacts(&self) -> &[ContactEvent] {
        &self.contacts
    }

    /// Reject invalid or out-of-range commands atomically.
    pub fn apply_impulse(&mut self, entity: usize, impulse_ns: Vec3) -> bool {
        let Some(i) = self.body_index(entity) else {
            return false;
        };
        let p = &mut self.props[i];
        let next = p.velocity_mps + impulse_ns / p.mass_kg;
        if p.motion_disabled
            || self.killed.contains(&entity)
            || !next.is_finite()
            || next.length_squared() > MAX_SPEED_MPS * MAX_SPEED_MPS
        {
            return false;
        }
        if impulse_ns != Vec3::ZERO {
            p.velocity_mps = next;
            p.asleep = false;
            p.support = None;
        }
        true
    }

    pub(super) fn push_body(&mut self, scene: &Scene, next: Bounds, delta: Vec3) {
        let Some(id) = self.collision.player_obstacle(scene, next, self.held_prop) else {
            return;
        };
        let Some(body) = self.body_state(id) else {
            return;
        };
        if body.mass_kg > 60. || body.motion_disabled {
            return;
        }
        let dir = delta.normalize_or_zero();
        let closing = (to_meters(self.player_vel) - body.velocity_mps).dot(dir);
        if closing > 0. {
            // The character controller stops along this axis. Transfer only
            // the normal impulse of an inelastic contact with a 75 kg driver.
            let j = closing / (1. / 75. + body.mass_kg.recip());
            self.apply_impulse(id, dir * j);
        }
    }

    pub(super) fn update_props(&mut self, scene: &mut Scene, dt: f32) {
        self.contacts.clear();
        if self.props.is_empty() {
            return;
        }
        let start = Instant::now();
        let h = dt / SUBSTEPS as f32;
        let gravity = to_meters(self.gravity);
        let eye = self.player_pos + Vec3::Z * self.eye_height;
        let target = eye + rotation(Vec3::new(self.pitch, self.yaw, 0.)) * Vec3::X * PROP_HOLD_DIST;
        for _ in 0..SUBSTEPS {
            // Integrate all external forces before resolving any pair.
            for p in &mut self.props {
                if p.motion_disabled || self.killed.contains(&p.entity) {
                    continue;
                }
                let e = &scene.entities[p.entity];
                if p.asleep {
                    if p.support.is_none_or(|id| {
                        let mut probe = prop_world_bounds(e, p);
                        probe.min.z -= 0.05;
                        self.collision.supports(scene, id, probe)
                    }) {
                        continue;
                    }
                    p.asleep = false;
                }
                p.support = None;
                let mut acceleration = Vec3::NEG_Z * gravity;
                if self.held_prop == Some(p.entity) {
                    let error = to_meters(target - e.pos - p.center_offset);
                    if error.length_squared() > 5. * 5. || p.mass_kg * gravity > p.grab.max_force_n
                    {
                        self.held_prop = None;
                    } else {
                        acceleration +=
                            p.grab_force(error, to_meters(self.player_vel), gravity, h) / p.mass_kg;
                    }
                }
                p.velocity_mps =
                    (p.velocity_mps + acceleration * h).clamp_length_max(MAX_SPEED_MPS);
            }
            for i in 0..self.props.len() {
                let p = &self.props[i];
                let id = p.entity;
                if p.asleep || p.motion_disabled || self.killed.contains(&id) {
                    continue;
                }
                let mut grounded = false;
                for axis in 0..3 {
                    let p = &self.props[i];
                    let delta = to_hammer(p.velocity_mps[axis] * h);
                    if delta.abs() < 1e-6 {
                        continue;
                    }
                    let bounds = prop_world_bounds(&scene.entities[id], p);
                    let (travel, hit) = self.collision.sweep_axis(scene, bounds, id, axis, delta);
                    scene.entities[id].pos[axis] += travel;
                    if let Some(hit) = hit {
                        let mut normal = Vec3::ZERO;
                        normal[axis] = -delta.signum();
                        self.contact(scene, i, hit, normal);
                        grounded |= normal.z > 0.;
                    }
                }
                let p = &mut self.props[i];
                if grounded
                    && self.held_prop != Some(id)
                    && p.velocity_mps.length_squared() < REST_SPEED_MPS * REST_SPEED_MPS
                {
                    p.asleep = true;
                    p.velocity_mps = Vec3::ZERO;
                }
            }
        }
        self.clock.stats.bodies_ms += start.elapsed().as_secs_f64() * 1000.;
    }

    fn contact(&mut self, scene: &Scene, i: usize, target: ContactTarget, normal: Vec3) {
        let other = match target {
            ContactTarget::Hull => None,
            ContactTarget::Entity(id) => Some(id),
        };
        if normal.z > 0. {
            self.props[i].support = other;
        }
        let b = other.and_then(|id| self.body_index(id));
        let p = &self.props[i];
        let partner = b.map(|j| &self.props[j]);
        let relative = p.velocity_mps - partner.map_or(Vec3::ZERO, |q| q.velocity_mps);
        let closing = -relative.dot(normal);
        if closing <= 0. {
            return;
        }
        // A sleeping support can balance a small resting load without waking
        // the entire stack. A lateral push or impact wakes it immediately.
        let movable = b.filter(|&j| {
            let q = &self.props[j];
            !(q.motion_disabled || (q.asleep && normal.z > 0. && closing < 0.5))
        });
        let inv_mass = p.mass_kg.recip() + movable.map_or(0., |j| self.props[j].mass_kg.recip());
        let surface = partner.map_or_else(
            || other.and_then(|id| materials::surface(&scene.entities[id])),
            |q| q.material,
        );
        let (mu_static, mu_dynamic, bounce) = coefficients(p.material, surface);
        let restitution = if closing < 0.5 { 0. } else { bounce };
        let jn = (1. + restitution) * closing / inv_mass;
        let slip = relative + normal * closing;
        let stop = slip.length() / inv_mass;
        let jt = if stop <= mu_static * jn {
            stop
        } else {
            mu_dynamic * jn
        };
        let impulse = normal * jn - slip.normalize_or_zero() * jt;
        let entity = p.entity;
        let face_center_hu = scene.entities[entity].pos + p.center_offset - normal * p.half_extents;
        let mass = p.mass_kg;
        self.props[i].velocity_mps += impulse / mass;
        if let Some(j) = movable {
            let q = &mut self.props[j];
            q.velocity_mps -= impulse / q.mass_kg;
            q.asleep = false;
        }
        self.clock.stats.contacts += 1;
        if self.contacts.len() < MAX_CONTACT_EVENTS {
            self.contacts.push(ContactEvent {
                entity,
                other,
                face_center_hu,
                normal,
                impulse_ns: impulse,
            });
        }
    }
}
