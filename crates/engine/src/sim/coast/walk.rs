//! Capsule against the moving coastal props. Reuse Rapier shapes, including
//! newly broken-off chips. Small debris can be kicked without trapping a foot.
use crate::{
    Vec3,
    sim::{
        Simulation,
        units::{to_hammer, to_meters},
    },
};
use rapier3d::parry::{math::Pose, query::contact, shape::Capsule};

const RADIUS: f32 = 0.212;
const MASS: f32 = 78.;

impl Simulation {
    pub(in crate::sim) fn coast_stride(&mut self, height_hu: f32, dt: f32) {
        let half = to_meters(height_hu) * 0.5;
        let capsule = Capsule::new_z(half - RADIUS, RADIUS);
        let mut velocity = to_meters(self.player_vel);
        let mut origin = to_meters(self.player_pos) + velocity * dt;
        let ground = &self.coast.as_ref().unwrap().ground;
        self.grounded = false;
        for pass in 0..3 {
            let mut changed = false;
            origin.z = origin.z.max(ground.elevation(origin.truncate()));
            for prop in &self.props {
                if self.held_prop == Some(prop.entity) || self.killed.contains(&prop.entity) {
                    continue;
                }
                let world = &mut self.rigids.world;
                let b = &mut world.bodies[prop.handle];
                if !b.is_enabled() || b.colliders().is_empty() {
                    continue;
                }
                let c = &world.colliders[b.colliders()[0]];
                let bounds = c.compute_aabb();
                if (origin.truncate() - bounds.center().truncate())
                    .abs()
                    .cmpgt(bounds.half_extents().truncate() + glam::Vec2::splat(RADIUS))
                    .any()
                    || bounds.maxs.z < origin.z
                    || bounds.mins.z > origin.z + 2. * half
                {
                    continue;
                }
                let pos = Pose::from_translation(origin + Vec3::Z * half);
                let Ok(Some(hit)) = contact(&pos, &capsule, c.position(), c.shape(), 0.0015) else {
                    continue;
                };
                let normal = hit.normal2;
                let speed = (velocity - b.velocity_at_point(hit.point2)).dot(normal);
                let small = prop.mass_kg < 6. && bounds.maxs.z < origin.z + 0.19;
                if pass == 0 && speed < 0. && b.is_dynamic() {
                    let impulse = (-speed).min(4.0) / (1. / MASS + 1. / prop.mass_kg);
                    b.apply_impulse_at_point(-normal * impulse, hit.point2, true);
                }
                if small {
                    continue;
                }
                if hit.dist < 0. {
                    origin += normal * (-hit.dist + 0.00015);
                    changed = true;
                }
                if normal.z > 0.54 && velocity.z <= 0.15 {
                    self.grounded = true;
                    velocity.z = velocity.z.max(0.);
                } else if speed < 0. {
                    velocity -= normal * speed.max(-4.5);
                }
            }
            if !changed {
                break;
            }
        }
        self.player_pos = to_hammer(origin);
        self.player_vel = to_hammer(velocity);
        self.stand_on_beach(dt);
    }
}
