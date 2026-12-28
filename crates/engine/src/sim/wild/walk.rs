//! Walk against the same streamed shapes as loose matter. Deep water uses
//! a damped swimmer controller, with the local river tangent as its rest frame.
use super::*;
use rapier3d::parry::{query::contact, shape::Capsule};
impl Wilderness {
    /// Radius of the swept player capsule in metres.
    pub const WALK_RADIUS: f32 = 0.235;
}
const RADIUS: f32 = Wilderness::WALK_RADIUS;

impl Simulation {
    pub(in crate::sim) fn wild_swim(
        &mut self,
        input: PlayerInput,
        target: &mut Vec2,
        dt: f32,
    ) -> bool {
        let w = self.wilderness.as_mut().unwrap();
        let p = to_meters(self.player_pos);
        let xy = p.truncate();
        let a = w.surface(xy);
        w.depth = (a.water - p.z).max(0.);
        w.swimming = w.depth > if w.swimming { 0.95 } else { 1.18 } && a.depth() > 1.1;
        let normal = w
            .shore
            .as_ref()
            .filter(|s| s.contains(xy))
            .map_or_else(|| w.world.normal(xy), |s| s.ground.normal(s.local(xy)));
        // The leg displacement stencils suppress velocity directly between
        // the feet. Estimate the incident current just outside that wake.
        let current = if w.depth > 0. {
            let at = w.flow(xy).truncate();
            let tangent = w.world.current(xy).truncate();
            let incoming = if tangent.length_squared() > 0.01 {
                tangent
            } else {
                at
            };
            let upstream = xy - incoming.normalize_or_zero() * 0.43;
            let side = incoming.normalize_or_zero().perp() * 0.19;
            (w.flow(upstream + side).truncate() + w.flow(upstream - side).truncate()) * 0.4
                + at * 0.2
        } else {
            Vec2::ZERO
        };
        if w.swimming {
            *target = target.clamp_length_max(to_hammer(1.38)) + to_hammer(current);
            let vz = if input.jump {
                1.8
            } else if input.crouch {
                -1.65
            } else {
                ((w.depth - 1.22) * 4.2).clamp(-1.5, 2.1)
            };
            self.player_vel.z += (to_hammer(vz) - self.player_vel.z) * (9. * dt).min(1.);
            self.grounded = false;
        } else {
            *target *= 1.
                / (1.
                    + w.brush_drag.min(1.34)
                    + w.depth * 0.77
                    + a.snow * 0.32
                    + w.wet * a.wet * 0.17);
            if w.depth > 0. {
                *target += to_hammer(current * w.depth * 0.5);
            }
            if self.grounded {
                let grip = 0.65 + 0.12 * w.wet + 0.065 * a.snow;
                let uphill = (-normal.truncate()).normalize_or_zero();
                *target -= uphill * target.dot(uphill).max(0.) * ((1. - normal.z) * 1.6).min(1.);
                if normal.z < grip {
                    *target += to_hammer(normal.truncate() * (grip - normal.z) * 12.);
                }
            }
        }
        w.swimming
    }
    pub(in crate::sim) fn wild_stride(&mut self, height: f32, dt: f32) {
        let half = to_meters(height) * 0.5;
        let capsule = Capsule::new_z(half - RADIUS, RADIUS);
        let mut v = to_meters(self.player_vel);
        let mut p = to_meters(self.player_pos) + v * dt;
        let w = self.wilderness.as_ref().unwrap();
        let limit = Vec2::splat(w.world.extent() - 0.35);
        p = p.truncate().clamp(-limit, limit).extend(p.z);
        let r = &mut self.rigids.world;
        let mut near = Vec::new();
        if let Some(h) = w.bed.ledge {
            near.push(h);
        }
        for a in w.active.values() {
            let o = a.object;
            let reach = o.radius
                + RADIUS
                + 0.2
                + if o.kind == Species::Driftwood {
                    o.height * 0.5
                } else if o.kind.tree() {
                    o.width * 0.71
                } else {
                    0.
                };
            if p.truncate().distance_squared(o.pos.truncate()) <= reach * reach {
                near.push(a.handle);
            }
        }
        for (&id, f) in &w.moved {
            if Some(id) != w.held
                && let Some(h) = f.handle
            {
                near.extend_from_slice(r.bodies[h].colliders());
            }
        }
        for a in &self.props {
            if !self.killed.contains(&a.entity) {
                near.extend_from_slice(r.bodies[a.handle].colliders());
            }
        }
        let was_grounded = self.grounded;
        self.grounded = false;
        for pass in 0..4 {
            let mut changed = false;
            p.z = p.z.max(w.surface(p.truncate()).h);
            for &h in &near {
                let c = &r.colliders[h];
                if c.is_sensor() || !c.is_enabled() {
                    continue;
                }
                let pos = Pose::from_translation(p + Vec3::Z * half);
                let Ok(Some(hit)) = contact(&pos, &capsule, c.position(), c.shape(), 0.002) else {
                    continue;
                };
                let normal = hit.normal2;
                let mut speed = v.dot(normal);
                if let Some(h) = c.parent() {
                    let b = &mut r.bodies[h];
                    speed -= b.velocity_at_point(hit.point2).dot(normal);
                    if pass == 0 && b.is_dynamic() && speed < 0. {
                        let j = (-speed).min(4.5) / (1. / 78. + 1. / b.mass().max(0.001));
                        b.apply_impulse_at_point(-normal * j, hit.point2, true);
                    }
                }
                let step = c.compute_aabb().maxs.z - p.z;
                if step < 0.18 && normal.z > 0.1 && was_grounded && v.z <= 0. {
                    p.z += step.max(0.);
                    self.grounded = true;
                    v.z = 0.;
                } else {
                    if hit.dist < 0. {
                        p += normal * (-hit.dist + 0.0002);
                        changed = true;
                    }
                    if normal.z > 0.55 && v.z <= 0.1 {
                        self.grounded = true;
                        v.z = v.z.max(0.);
                    } else if speed < 0. {
                        v -= normal * speed.max(-4.5);
                    }
                }
            }
            if !changed {
                break;
            }
        }
        let h = w.surface(p.truncate()).h;
        if p.z < h + 0.001 || was_grounded && v.z <= 0. && p.z < h + 0.138 {
            p.z = h;
            self.grounded = v.z <= 0.;
            v.z = v.z.max(0.);
        }
        self.player_pos = to_hammer(p);
        self.player_vel = to_hammer(v);
    }
}
