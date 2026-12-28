//! The single SI rigid body world for dynamic and kinematic scene entities.
use super::{
    FIXED_STEP, PropBody,
    colliders::{self, Geometry},
    collision::CollisionIndex,
    materials::{self, PhysicalMaterial},
    units::to_meters,
};
use crate::{
    Entity, Kind, Scene, Vec3, Volume,
    io::{prop_bool, prop_flags},
    rotation,
};
use rapier3d::prelude::*;
use std::fmt;

pub(super) const SUBSTEPS: usize = 2;

#[derive(Clone, Copy, Debug)]
struct Scenery {
    id: usize,
    handle: RigidBodyHandle,
    position: Vec3,
    angles: Vec3,
}

/// Material lookup indexed by entity, outside the mutable solver.
#[derive(Clone, Default)]
struct Surfaces(Vec<Option<&'static PhysicalMaterial>>);

struct ContactMedia<'a> {
    materials: &'a Surfaces,
    coast: Option<&'a super::Coast>,
}

impl PhysicsHooks for ContactMedia<'_> {
    fn modify_solver_contacts(&self, ctx: &mut ContactModificationContext) {
        let rapier3d::pipeline::ModifiableContacts::Rigid(m) = &mut ctx.contacts else {
            return;
        };
        let Some(contact) = m.solver_contacts.first() else {
            return;
        };
        let velocity = |id: Option<RigidBodyHandle>, point| {
            id.and_then(|id| ctx.bodies.get(id))
                .map_or(Vec3::ZERO, |b| b.velocity_at_point(point))
        };
        let rel =
            velocity(ctx.rigid_body1, contact.anchor1) - velocity(ctx.rigid_body2, contact.anchor2);
        let slip = rel - *m.normal * rel.dot(*m.normal);
        let coeff = |h: ColliderHandle, point: Vec3| {
            let id = (ctx.colliders[h].user_data as usize).checked_sub(1)?;
            let mat = self.materials.0.get(id).copied().flatten()?;
            let mut wet = 0.;
            let mut grip = 1.;
            if let Some(coast) = self.coast {
                if id == coast.ground_id {
                    let response = coast.ground.response(point.truncate());
                    let oil = coast.water.residue_at(point.truncate()).y;
                    grip = response.friction * (1. - 0.68 * (oil * 7.).clamp(0., 1.));
                    wet = response.saturated;
                } else if let Some(map) = coast.moisture.get(id)
                    && let Some(parent) = ctx.colliders[h].parent()
                {
                    let local = ctx.bodies[parent].position().inverse() * point;
                    wet = if map.size >= 2 {
                        let spot = map.at(local);
                        0.41 * spot.x + 0.59 * spot.y
                    } else {
                        coast.immersion.get(id).map_or(0., |i| i.wet)
                    };
                    grip = 1. - 0.33 * wet;
                }
            }
            Some((
                (if slip.length_squared() < 0.04 * 0.04 {
                    mat.static_friction
                } else {
                    mat.dynamic_friction
                }) * grip,
                mat.restitution * (1. - 0.57 * wet),
            ))
        };
        let (friction, restitution) = match (
            coeff(ctx.collider1, contact.anchor1),
            coeff(ctx.collider2, contact.anchor2),
        ) {
            (Some((a, ra)), Some((b, rb))) => ((a * b).sqrt(), ra.max(rb)),
            (Some(c), None) | (None, Some(c)) => c,
            _ => (0.32, 0.28),
        };
        *m.friction = friction;
        *m.restitution = if rel.dot(*m.normal).abs() < 0.5 {
            0.
        } else {
            restitution
        };
    }
}

#[derive(Default)]
pub(super) struct RigidWorld {
    pub world: PhysicsWorld,
    surfaces: Surfaces,
    scenery: Vec<Scenery>,
    moving: Vec<(RigidBodyHandle, Pose, Pose)>,
}

impl fmt::Debug for RigidWorld {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RigidWorld")
            .field("bodies", &self.world.bodies.len())
            .field("colliders", &self.world.colliders.len())
            .finish_non_exhaustive()
    }
}

// PhysicsPipeline and CCD work buffers are transient. Preserve the island
// graph, contact warm starts and joint handles in Player checkpoints.
impl Clone for RigidWorld {
    fn clone(&self) -> Self {
        let w = &self.world;
        Self {
            world: PhysicsWorld {
                gravity: w.gravity,
                integration_parameters: w.integration_parameters,
                islands: w.islands.clone(),
                broad_phase: w.broad_phase.clone(),
                narrow_phase: w.narrow_phase.clone(),
                bodies: w.bodies.clone(),
                colliders: w.colliders.clone(),
                impulse_joints: w.impulse_joints.clone(),
                multibody_joints: w.multibody_joints.clone(),
                soft_bodies: w.soft_bodies.clone(),
                ..Default::default()
            },
            surfaces: self.surfaces.clone(),
            scenery: self.scenery.clone(),
            moving: Vec::new(),
        }
    }
}

pub(super) fn pose(e: &Entity) -> Pose {
    Pose::from_parts(to_meters(e.pos), rotation(e.angles))
}

fn collider(shape: Geometry, entity: usize, mat: Option<&PhysicalMaterial>) -> ColliderBuilder {
    ColliderBuilder::new(shape.shape)
        .position(shape.local)
        .user_data(entity as u128 + 1)
        .friction(mat.map_or(0.32, |m| m.dynamic_friction))
        .restitution(mat.map_or(0.28, |m| m.restitution))
}

impl RigidWorld {
    pub(super) fn set_material(
        &mut self,
        entity: usize,
        material: Option<&'static PhysicalMaterial>,
    ) {
        if self.surfaces.0.len() <= entity {
            self.surfaces.0.resize(entity + 1, None);
        }
        self.surfaces.0[entity] = material;
    }

    pub fn new(
        scene: &Scene,
        collision: &CollisionIndex,
        has_bodies: bool,
        gravity: f32,
        articulated: impl Fn(usize) -> bool,
    ) -> Self {
        let mut result = Self::default();
        let world = &mut result.world;
        world.gravity = Vec3::NEG_Z * to_meters(gravity);
        let p = &mut world.integration_parameters;
        p.dt = FIXED_STEP / SUBSTEPS as f32;
        p.max_ccd_substeps = 4;
        p.num_solver_iterations = 8;
        // Keep compression under gravity below 1 cm for ten 40 cm boxes.
        p.contact_softness.natural_frequency = 120.;
        p.static_contact_softness.natural_frequency = 180.;
        p.normalized_allowed_linear_error = 0.0002;
        p.normalized_max_linear_velocity = 60.;
        if !has_bodies {
            return result;
        }
        let mut solid_hulls = vec![false; scene.space.hulls.len()];
        for (index, h) in scene.space.hulls.iter().enumerate() {
            if h.kind == Volume::Solid
                && let Some((pose, shape)) = colliders::brush(h)
            {
                world.insert_collider(ColliderBuilder::new(shape).position(pose), None);
                solid_hulls[index] = true;
            }
        }
        result.surfaces.0.resize(scene.entities.len(), None);
        for (i, e) in scene.entities.iter().enumerate() {
            if articulated(i)
                || e.mesh.is_none()
                || materials::is_body(e)
                || e.kind == Kind::Trigger
            {
                continue;
            }
            if !e.solid
                && !matches!(
                    e.property("classname"),
                    Some("func_brush" | "func_wall_toggle" | "func_monitor")
                )
            {
                continue;
            }
            let Some(shape) = colliders::scenery(scene, e, collision, &solid_hulls) else {
                continue;
            };
            let mat = materials::surface(e);
            result.surfaces.0[i] = mat;
            let col = collider(shape, i, mat);
            if e.kind == Kind::World
                || (e.kind == Kind::Prop
                    && e.property("classname").is_none()
                    && e.property("model").is_some())
            {
                let position = pose(e) * col.position;
                world.insert_collider(col.position(position), None);
                continue;
            }
            let body = RigidBodyBuilder::kinematic_position_based()
                .pose(pose(e))
                .enabled(e.solid);
            let (handle, _) = world.insert(body, col);
            result.scenery.push(Scenery {
                id: i,
                handle,
                position: e.pos,
                angles: e.angles,
            });
        }
        result
    }

    pub fn spawn(&mut self, scene: &Scene, entity: usize) -> Option<PropBody> {
        let e = &scene.entities[entity];
        let shape = colliders::dynamic(scene, e)?;
        let settings = materials::BodySettings::from_shape(scene, e, &shape)?;
        let flags = prop_flags(e);
        let mut body = if flags & 8 == 0 {
            RigidBodyBuilder::dynamic()
        } else {
            RigidBodyBuilder::fixed()
        };
        body = body
            .pose(pose(e))
            .sleeping(flags & 1 != 0)
            .ccd_enabled(true)
            .angular_damping(0.08)
            .user_data(entity as u128 + 1);
        if e.property("coast_item") == Some("shell") {
            body = body.angular_damping(1.7);
        }
        if prop_bool(e, "xsource_lock_rotation", false) {
            body = body.lock_rotations();
        }
        self.set_material(entity, settings.material);
        let kind = shape.kind;
        let col = collider(shape, entity, settings.material)
            .mass(settings.mass_kg)
            .active_hooks(ActiveHooks::MODIFY_SOLVER_CONTACTS);
        Some(PropBody {
            entity,
            previous_pos: e.pos,
            previous_rotation: rotation(e.angles),
            material: settings.material,
            mass_kg: settings.mass_kg,
            handle: self.world.insert(body, col).0,
            collider: kind,
            grab: super::GrabSettings::from_entity(e),
        })
    }

    pub fn sync_scenery(&mut self, scene: &Scene) {
        self.moving.clear();
        for link in &mut self.scenery {
            let e = &scene.entities[link.id];
            let h = link.handle;
            if self.world.bodies[h].is_enabled() != e.solid {
                self.world.bodies[h].set_enabled(e.solid);
            }
            if e.pos != link.position || e.angles != link.angles {
                let end = pose(e);
                let start = *self.world.bodies[h].position();
                if start.translation.distance_squared(end.translation) > 4. {
                    // Spawn snaps and path_track teleports impart no velocity.
                    self.world.bodies[h].set_position(end, true);
                } else {
                    self.moving.push((h, start, end));
                }
                link.position = e.pos;
                link.angles = e.angles;
            }
        }
    }

    pub fn substep(&mut self, ordinal: usize, coast: Option<&super::Coast>) {
        let t = (ordinal + 1) as f32 / SUBSTEPS as f32;
        for &(handle, start, end) in &self.moving {
            let target = Pose::from_parts(
                start.translation.lerp(end.translation, t),
                start.rotation.slerp(end.rotation, t),
            );
            self.world.bodies[handle].set_next_kinematic_position(target);
        }
        self.world.step_with_events(
            &ContactMedia {
                materials: &self.surfaces,
                coast,
            },
            &(),
        );
    }
}
