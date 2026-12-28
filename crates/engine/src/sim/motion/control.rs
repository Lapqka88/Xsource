use super::{CHEST, Controller, FEET, MotionState, PELVIS, Phase};
use crate::Vec3;
use rapier3d::prelude::*;

#[derive(Default)]
struct Contacts {
    feet: [bool; 2],
    floor: Option<f32>,
    body_down: bool,
    hit: Vec3,
}

impl Controller {
    fn contacts(&self, world: &PhysicsWorld) -> Contacts {
        let mut result = Contacts::default();
        for (i, &h) in self.handles.iter().enumerate() {
            let body = &world.bodies[h];
            for &collider in body.colliders() {
                for pair in world.narrow_phase.contact_pairs_with(collider) {
                    if !pair.has_any_active_contact() {
                        continue;
                    }
                    let (other, sign) = if pair.collider1 == collider {
                        (pair.collider2, -1.)
                    } else {
                        (pair.collider1, 1.)
                    };
                    if world.colliders[other]
                        .parent()
                        .is_some_and(|p| self.handles.contains(&p))
                    {
                        continue;
                    }
                    for m in pair.solver_manifolds() {
                        let normal = m.data.normal * sign;
                        if normal.z < 0.58 {
                            for contact in m.data.solver_contacts.iter() {
                                let applied =
                                    m.points[contact.contact_indices()[0] as usize].data.impulse;
                                result.hit += normal * applied;
                            }
                            continue;
                        }
                        for c in m.data.solver_contacts.iter() {
                            let (p, q) = m.data.solver_contact_world_points(c, &world.bodies);
                            let z = (p.z + q.z) * 0.5;
                            result.floor = Some(result.floor.map_or(z, |f| f.min(z)));
                            if let Some(foot) = FEET.iter().position(|&id| i == id) {
                                result.feet[foot] = true;
                            } else if matches!(i, 0..=2 | 6 | 12) {
                                result.body_down = true;
                            }
                        }
                    }
                }
            }
        }
        result
    }

    fn centroid(&self, world: &PhysicsWorld) -> Option<(Vec3, Vec3)> {
        let mut mass = 0.;
        let mut center = Vec3::ZERO;
        let mut momentum = Vec3::ZERO;
        for &h in &self.handles {
            let b = &world.bodies[h];
            if !b.is_enabled() || !b.is_dynamic() {
                return None;
            }
            mass += b.mass();
            center += b.center_of_mass() * b.mass();
            momentum += b.linvel() * b.mass();
        }
        Some((center / mass, momentum / mass))
    }

    pub(super) fn state(&self, world: &PhysicsWorld) -> Option<MotionState> {
        let (center_m, velocity_mps) = self.centroid(world)?;
        Some(MotionState {
            entities: self.entities,
            npc: self.npc_id(),
            steps: self.walker.as_ref().map_or(0, |w| w.gait.steps),
            feet_m: FEET.map(|i| world.bodies[self.handles[i]].translation()),
            running: self.walker.as_ref().is_some_and(|w| w.run),
            paused: self.walker.as_ref().is_some_and(|w| w.paused),
            phase: self.phase,
            phase_seconds: self.elapsed,
            center_m,
            velocity_mps,
            supported_feet: self.contacts(world).feet,
        })
    }

    pub(in crate::sim) fn note_impulse(&mut self, entity: usize, impulse: Vec3) {
        if self.entities.contains(&entity) {
            self.impact += impulse;
        }
    }

    // Reserve room for the upright torso and head, ignoring the prone
    // character itself. A blocked actor waits rather than pushing up through
    // the underside of an obstacle on every recovery attempt.
    fn room_to_rise(&self, world: &PhysicsWorld, feet: Vec3) -> bool {
        let volume = Capsule::new_z(0.61, 0.206);
        let pose = Pose::from_translation(feet + Vec3::Z);
        let query = world.query_pipeline_with_filter(QueryFilter::default().exclude_sensors());
        !query
            .intersect_shape(pose, &volume)
            .any(|(_, c)| c.parent().is_none_or(|h| !self.handles.contains(&h)))
    }

    pub(super) fn enter(&mut self, phase: Phase) {
        if self.phase == Phase::Walking
            && let Some(w) = &mut self.walker
        {
            w.gait.stop();
        }
        self.phase = phase;
        self.elapsed = 0.;
        self.settled = 0.;
    }

    pub(in crate::sim) fn drive(&mut self, world: &mut PhysicsWorld) {
        let Some((center, velocity)) = self.centroid(world) else {
            return;
        };
        let dt = world.integration_parameters.dt;
        let contacts = self.contacts(world);
        let hit = std::mem::take(&mut self.impact) + contacts.hit;
        let support = contacts.feet.contains(&true);
        let chest = &world.bodies[self.handles[CHEST]];
        let up = (*chest.rotation() * Vec3::Z).z;
        let pelvis = world.bodies[self.handles[PELVIS]].translation();
        self.elapsed += dt;
        self.unsupported = if contacts.floor.is_some() {
            0.
        } else {
            self.unsupported + dt
        };
        if let Some(z) = contacts.floor {
            self.origin.z = z;
        }
        let height = pelvis.z - self.origin.z;
        let falling = self.unsupported > 0.11 || up < 0.58 || height < 0.57;
        let horizontal = velocity.with_z(0.);
        let deviation = horizontal - self.walker.as_ref().map_or(Vec3::ZERO, |w| w.gait.velocity);
        let push = hit.with_z(0.);
        let down = self.walker.as_ref().is_some_and(|w| w.down);
        if down && self.phase != Phase::Fallen {
            self.enter(Phase::Fallen);
        }
        let recover = self.phase == Phase::Recovering;
        if matches!(
            self.phase,
            Phase::Balancing | Phase::Walking | Phase::Staggering | Phase::Recovering
        ) {
            if push.length() > 105.
                || (!recover && (falling || deviation.length() > 1.65))
                || (recover && self.unsupported > 0.2)
            {
                self.direction = (push + horizontal * 20.).normalize_or_zero();
                self.enter(Phase::Bracing);
            } else if !recover
                && (push.length() > 10.
                    || (self.phase == Phase::Balancing && horizontal.length() > 0.44))
            {
                self.direction = (push + horizontal * 22.).normalize_or_zero();
                self.lead = usize::from(self.direction.dot(self.facing * Vec3::Y) < 0.);
                // Capture point of an inverted pendulum at the current COM height.
                let tau =
                    ((center.z - self.origin.z).max(0.1) / world.gravity.length().max(1.)).sqrt();
                let predicted = (center - self.origin).with_z(0.) + horizontal * tau;
                self.step = predicted.clamp_length_max(0.38);
                self.enter(Phase::Staggering);
            }
        }
        match self.phase {
            Phase::Staggering if self.elapsed > 0.76 => {
                self.origin += self.step;
                self.enter(Phase::Balancing);
            }
            Phase::Bracing
                if contacts.body_down || (contacts.floor.is_some() && self.elapsed > 0.85) =>
            {
                self.enter(Phase::Fallen);
            }
            Phase::Fallen if !down => {
                if contacts.floor.is_some()
                    && velocity.length() < 0.42
                    && chest.angvel().length() < 1.6
                {
                    self.settled += dt;
                    if self.settled > 0.53 {
                        let feet = center.with_z(self.origin.z);
                        if self.room_to_rise(world, feet) {
                            self.origin = feet;
                            self.enter(Phase::Recovering);
                        } else {
                            self.settled = 0.36;
                        }
                    }
                } else {
                    self.settled = 0.;
                }
            }
            Phase::Recovering if self.elapsed > 1.8 && support && height > 0.8 && up > 0.87 => {
                self.enter(Phase::Balancing);
            }
            Phase::Recovering if self.elapsed > 3.2 => self.enter(Phase::Fallen),
            _ => {}
        }
        if matches!(self.phase, Phase::Balancing | Phase::Walking) && self.walker.is_some() {
            self.walk(world, dt, contacts.feet);
        }
        self.muscles(world, contacts.floor.is_some(), dt);
    }
}
