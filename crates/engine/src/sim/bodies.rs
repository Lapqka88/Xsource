//! Control and observe the SI solver. Scene poses and target points are in HU.
use super::{
    ColliderKind, PROP_HOLD_DIST, PROP_MAX_PICKUP_MASS, PropBody, Simulation,
    materials::PhysicalMaterial,
    rigid::{self, RigidWorld},
    units::{to_hammer, to_meters},
};
use crate::{Bounds, Entity, Scene, Vec3, io::prop_f32, rotation};
use glam::{EulerRot, Mat3};
use rapier3d::prelude::*;
use std::time::Instant;

const MAX_SPEED_MPS: f32 = 60.;
const MAX_ANGULAR_SPEED: f32 = 100.;
const MAX_CONTACT_EVENTS: usize = 4096;

#[derive(Clone, Copy, Debug)]
pub struct BodyState {
    pub entity: usize,
    pub material: Option<&'static PhysicalMaterial>,
    pub collider: ColliderKind,
    pub center_m: Vec3,
    pub velocity_mps: Vec3,
    pub angular_velocity_rad_s: Vec3,
    pub inertia_kg_m2: Mat3,
    pub mass_kg: f32,
    pub asleep: bool,
    pub motion_disabled: bool,
}
impl BodyState {
    pub fn angular_momentum(self) -> Vec3 {
        self.inertia_kg_m2 * self.angular_velocity_rad_s
    }
    pub fn kinetic_energy_j(self) -> f32 {
        0.5 * (self.mass_kg * self.velocity_mps.length_squared()
            + self.angular_velocity_rad_s.dot(self.angular_momentum()))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ContactEvent {
    pub entity: usize,
    pub other: Option<usize>,
    pub point_hu: Vec3,
    pub normal: Vec3,
    /// Resolved normal impulse applied to entity. Observation only.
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

    pub(super) fn force(
        self,
        error_m: Vec3,
        relative_mps: Vec3,
        mass: f32,
        gravity: Vec3,
        dt: f32,
    ) -> Vec3 {
        let w = std::f32::consts::TAU * self.frequency_hz;
        let damping = 2. * self.damping_ratio * w;
        let acceleration = (error_m * (w * w) + relative_mps * (damping + dt * w * w))
            / (1. + dt * (damping + dt * w * w));
        ((acceleration - gravity) * mass).clamp_length_max(self.max_force_n)
    }
}

impl PropBody {
    pub(super) fn teleport(&mut self, rigids: &mut RigidWorld, e: &Entity) {
        self.previous_pos = e.pos;
        self.previous_rotation = rotation(e.angles);
        let b = &mut rigids.world.bodies[self.handle];
        b.set_position(rigid::pose(e), true);
        b.set_linvel(Vec3::ZERO, true);
        b.set_angvel(Vec3::ZERO, true);
    }

    fn state(&self, b: &RigidBody) -> BodyState {
        let r = Mat3::from_quat(*b.rotation());
        let local = b
            .mass_properties()
            .local_mprops
            .reconstruct_inertia_matrix();
        BodyState {
            entity: self.entity,
            material: self.material,
            collider: self.collider,
            center_m: b.center_of_mass(),
            velocity_mps: b.linvel(),
            angular_velocity_rad_s: b.angvel(),
            inertia_kg_m2: r * local * r.transpose(),
            mass_kg: self.mass_kg,
            asleep: b.is_sleeping(),
            motion_disabled: !b.is_dynamic() || !b.is_enabled(),
        }
    }
}

impl Simulation {
    pub(super) fn body_index(&self, entity: usize) -> Option<usize> {
        self.props
            .binary_search_by_key(&entity, |body| body.entity)
            .ok()
    }

    pub fn body_state(&self, entity: usize) -> Option<BodyState> {
        let p = &self.props[self.body_index(entity)?];
        (!self.killed.contains(&entity)).then(|| p.state(&self.rigids.world.bodies[p.handle]))
    }

    pub fn body_states(&self) -> impl Iterator<Item = BodyState> + '_ {
        self.props
            .iter()
            .filter(|b| !self.killed.contains(&b.entity))
            .map(|p| p.state(&self.rigids.world.bodies[p.handle]))
    }

    /// Events for the last completed tick. Never apply them as forces again.
    pub fn contacts(&self) -> &[ContactEvent] {
        &self.contacts
    }

    pub fn apply_impulse(&mut self, entity: usize, impulse_ns: Vec3) -> bool {
        self.impulse(entity, impulse_ns, None)
    }

    pub fn apply_impulse_at(&mut self, entity: usize, impulse_ns: Vec3, point_hu: Vec3) -> bool {
        self.impulse(entity, impulse_ns, Some(to_meters(point_hu)))
    }

    fn impulse(&mut self, entity: usize, impulse_ns: Vec3, point_m: Option<Vec3>) -> bool {
        if let Some(actor) = self.motions.iter_mut().find(|a| a.npc_id() == Some(entity)) {
            return !self.killed.contains(&entity)
                && actor.strike(&mut self.rigids.world, impulse_ns, point_m, None);
        }
        let Some(i) = self.body_index(entity) else {
            return false;
        };
        let p = &self.props[i];
        let b = &self.rigids.world.bodies[p.handle];
        let next = b.linvel() + impulse_ns / p.mass_kg;
        if !b.is_dynamic()
            || !b.is_enabled()
            || self.killed.contains(&entity)
            || !next.is_finite()
            || next.length_squared() > MAX_SPEED_MPS * MAX_SPEED_MPS
        {
            return false;
        }
        let point = point_m.unwrap_or(b.center_of_mass());
        let angular = b.angvel()
            + b.mass_properties().effective_world_inv_inertia
                * (point - b.center_of_mass()).cross(impulse_ns);
        if !angular.is_finite() || angular.length_squared() > MAX_ANGULAR_SPEED.powi(2) {
            return false;
        }
        if impulse_ns != Vec3::ZERO {
            self.rigids.world.bodies[p.handle].apply_impulse_at_point(impulse_ns, point, true);
            for actor in &mut self.motions {
                actor.note_impulse(entity, impulse_ns);
            }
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
            let j = closing / (1. / 75. + body.mass_kg.recip());
            self.apply_impulse(id, dir * j);
        }
    }

    fn solve_grab(&mut self) {
        if self.coast.is_some() {
            self.solve_coast_hand();
            return;
        }
        let Some(id) = self.held_prop else { return };
        let Some(i) = self.body_index(id) else {
            self.held_prop = None;
            return;
        };
        let p = &self.props[i];
        let world = &mut self.rigids.world;
        let b = &mut world.bodies[p.handle];
        let eye = self.player_pos + Vec3::Z * self.eye_height;
        let target = eye + rotation(Vec3::new(self.pitch, self.yaw, 0.)) * Vec3::X * PROP_HOLD_DIST;
        let error = to_meters(target) - b.center_of_mass();
        if self.killed.contains(&id)
            || !b.is_dynamic()
            || error.length_squared() > 25.
            || p.mass_kg * world.gravity.length() > p.grab.max_force_n
        {
            self.held_prop = None;
            return;
        }
        let h = world.integration_parameters.dt;
        let force = p.grab.force(
            error,
            to_meters(self.player_vel) - b.linvel(),
            p.mass_kg,
            world.gravity,
            h,
        );
        b.apply_impulse(force * h, true);
    }

    pub(super) fn update_props(&mut self, scene: &mut Scene, dt: f32) {
        self.contacts.clear();
        self.update_structures(scene, dt);
        self.update_grains(scene, dt);
        if let Some(coast) = self.coast.as_mut() {
            let start = Instant::now();
            coast.sync_bed(&mut self.rigids);
            self.clock.stats.ground_ms += start.elapsed().as_secs_f64() * 1000.;
            let start = Instant::now();
            coast.couple_water(&self.props, &mut self.rigids, dt);
            self.clock.stats.water_ms += start.elapsed().as_secs_f64() * 1000.;
            if coast.camp.is_some() {
                let lab = Instant::now();
                coast.material_step(
                    &mut self.props,
                    &mut self.rigids,
                    to_meters(self.player_pos),
                    dt,
                );
                self.clock.stats.materials_ms += lab.elapsed().as_secs_f64() * 1000.;
            }
        }
        if let Some(w) = &mut self.wilderness {
            let start = Instant::now();
            w.couple(&mut self.rigids, dt);
            w.step_shore(
                &self.rigids,
                to_meters(self.player_pos),
                to_meters(self.player_vel),
                self.noclip,
                dt,
            );
            self.clock.stats.water_ms += start.elapsed().as_secs_f64() * 1000.;
            let start = Instant::now();
            w.sync_shore(&mut self.rigids);
            self.clock.stats.ground_ms += start.elapsed().as_secs_f64() * 1000.;
        }
        if self.motions.is_empty()
            && self.props.is_empty()
            && self.wilderness.as_ref().is_none_or(|w| !w.simulating())
        {
            self.update_beach(dt);
            return;
        }
        let start = Instant::now();
        self.rigids.sync_scenery(scene);
        for p in &self.props {
            let b = &self.rigids.world.bodies[p.handle];
            let enabled = !self.killed.contains(&p.entity) && !b.colliders().is_empty();
            if b.is_enabled() != enabled {
                self.rigids.world.bodies[p.handle].set_enabled(enabled);
            }
        }
        for step in 0..rigid::SUBSTEPS {
            self.solve_grab();
            for actor in &mut self.motions {
                actor.drive(&mut self.rigids.world);
            }
            self.rigids.substep(step, self.coast.as_deref());
            let c = &self.rigids.world.physics_pipeline.counters;
            self.clock.stats.broad_phase_ms += c.broad_phase_time_ms();
            self.clock.stats.narrow_phase_ms += c.narrow_phase_time_ms();
            self.clock.stats.solver_ms += c.solver_time_ms();
            self.clock.stats.ccd_ms += c.ccd_time_ms();
            self.collect_contacts();
            if let Some(w) = &mut self.wilderness {
                w.collect_shore(&self.rigids);
            }
        }
        self.fracture_contacts();
        for p in &self.props {
            let b = &mut self.rigids.world.bodies[p.handle];
            if self.coast.is_some() {
                b.reset_forces(false);
                b.reset_torques(false);
            }
            if !b.is_enabled() {
                continue;
            }
            let e = &mut scene.entities[p.entity];
            e.pos = to_hammer(b.translation());
            let (yaw, pitch, roll) = b.rotation().to_euler(EulerRot::ZYX);
            e.angles = Vec3::new(pitch.to_degrees(), yaw.to_degrees(), roll.to_degrees());
        }
        if let Some(w) = &mut self.wilderness {
            w.press_shore(&mut self.rigids, dt);
            w.sync(&mut self.rigids);
        }
        if self.has_walkers() {
            self.sync_walkers(scene);
            self.update_anims(scene, dt);
        }
        self.clock.stats.bodies_ms += start.elapsed().as_secs_f64() * 1000.;
        self.update_beach(dt);
    }

    fn collect_contacts(&mut self) {
        let world = &self.rigids.world;
        for pair in world.contact_pairs() {
            if !pair.has_any_active_contact() {
                continue;
            }
            let [a, b] = [pair.collider1, pair.collider2].map(|h| &world.colliders[h]);
            let active = |c: &Collider| {
                c.parent().is_some_and(|h| {
                    let b = &world.bodies[h];
                    b.is_dynamic() && !b.is_sleeping()
                })
            };
            let (first, second, sign) = if active(a) {
                (a, b, -1.)
            } else if active(b) {
                (b, a, 1.)
            } else {
                continue;
            };
            let Some(entity) = (first.user_data as usize).checked_sub(1) else {
                continue;
            };
            let other = (second.user_data as usize).checked_sub(1);
            for manifold in pair.solver_manifolds() {
                let data = &manifold.data;
                // Only points selected for this solve transferred momentum.
                // Unselected manifold points can retain an earlier warm start.
                for contact in data.solver_contacts.iter() {
                    let id = contact.contact_indices()[0] as usize;
                    let impulse = manifold.points[id].data.impulse;
                    if impulse <= 0. {
                        continue;
                    }
                    self.clock.stats.contacts += 1;
                    if self.contacts.len() >= MAX_CONTACT_EVENTS {
                        continue;
                    }
                    let (p, q) = data.solver_contact_world_points(contact, &world.bodies);
                    let normal = data.normal * sign;
                    self.contacts.push(ContactEvent {
                        entity,
                        other,
                        point_hu: to_hammer((p + q) * 0.5),
                        normal,
                        impulse_ns: normal * impulse,
                    });
                }
            }
        }
    }
}
