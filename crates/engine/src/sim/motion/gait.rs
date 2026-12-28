//! Alternating footholds in world space, not an animation clock. Swing targets
//! feed the same joint drives and contact solver as falls and recovery.
use super::{Controller, FEET, Phase, link};
use crate::{Quat, Vec3};
use rapier3d::prelude::*;

#[derive(Clone, Debug, Default)]
pub(super) struct Gait {
    pub(super) steps: u32,
    pub(super) velocity: Vec3,
    pub(super) request: Vec3,
    pub(super) look: f32,
    side: usize,
    planted: [Vec3; 2],
    swing: Option<Swing>,
    pub(super) feet: [Vec3; 2],
    pub(super) speed: [Vec3; 2],
    slope: [f32; 2],
    pub(super) tilt: [f32; 2],
    pub(super) gaze: f32,
    pub(super) sway: f32,
    pub(super) height: f32,
    pub(super) drive: f32,
    pub(super) arms: f32,
}
#[derive(Clone, Debug)]
struct Swing {
    start: Vec3,
    goal: Vec3,
    time: f32,
    span: f32,
    clearance: f32,
    lifted: bool,
}

fn smooth(t: f32) -> f32 {
    t * t * (3. - 2. * t)
}

impl Gait {
    pub(super) fn stop(&mut self) {
        // Keep the frame's heading through the second solver substep.
        // Clearing it here turns a stopped actor toward world +X again.
        *self = Self {
            steps: self.steps,
            look: self.look,
            ..Default::default()
        };
    }

    /// Horizontal projection at the ankle plus a pair of height probes under
    /// the toes and heel. Reject unsafe drops instead of stepping into space.
    fn floor(world: &PhysicsWorld, point: Vec3, axis: Vec3) -> Option<(Vec3, f32)> {
        let query =
            world.query_pipeline_with_filter(QueryFilter::exclude_dynamic().exclude_sensors());
        let probe = |p: Vec3| {
            let ray = Ray::new(p + Vec3::Z * 0.29, Vec3::NEG_Z);
            let (_, hit) = query.cast_ray_and_get_normal(&ray, 0.65, true)?;
            (hit.normal.z > 0.67).then_some(ray.origin.z - hit.time_of_impact)
        };
        let z = probe(point)?;
        let toe = probe(point + axis * 0.097).unwrap_or(z);
        let heel = probe(point - axis * 0.097).unwrap_or(z);
        let tilt = ((heel - toe) / 0.194).atan().clamp(-0.31, 0.31);
        let floor = if (toe - heel).abs() > 0.07 {
            toe.max(heel).max(z)
        } else {
            z
        };
        Some((point.with_z(floor + 0.052), tilt))
    }

    /// Two-link solution for a downwards leg in the pelvis frame, bending
    /// the knee towards +X. Roll is solved before the sagittal plane.
    pub(super) fn angles(&self, foot: usize, hip: Vec3, facing: Quat) -> [Vec3; 3] {
        let i = FEET[foot];
        let axis = Quat::from_rotation_y(self.tilt[foot]);
        let ankle =
            facing.inverse() * (self.feet[foot] - hip) + axis * (link(i).pivot - link(i).center);
        let v = ankle - (link(i - 2).pivot - link(0).center);
        let roll = v.y.atan2(-v.z).clamp(-0.61, 0.61);
        let d = v.length().clamp(0.35, 0.8099);
        let a = 0.41;
        let b = 0.40;
        let knee = ((d * d - a * a - b * b) / (2. * a * b))
            .clamp(-1., 1.)
            .acos();
        let angle = (-v.x).atan2(v.y.hypot(v.z)) - (b * knee.sin()).atan2(a + b * knee.cos());
        [
            Vec3::new(roll, angle, 0.),
            Vec3::Y * knee,
            Vec3::new(-roll, self.tilt[foot] - angle - knee, 0.),
        ]
    }
}

impl Controller {
    pub(super) fn walk(&mut self, world: &PhysicsWorld, dt: f32, support: [bool; 2]) {
        let g = &mut self.walker.as_mut().unwrap().gait;
        let body = |i: usize| world.bodies[self.handles[i]].translation();
        let pelvis = body(0);
        let forward = self.facing * Vec3::X;
        let desired = g
            .request
            .try_normalize()
            .unwrap_or_else(|| Quat::from_rotation_z(g.look) * Vec3::X);
        let yaw = forward.truncate().angle_to(desired.truncate());
        let speed = g.request.length();
        let moving = speed > 0.02 || yaw.abs() > 0.07;
        g.gaze += (yaw.clamp(-0.54, 0.54) - g.gaze) * dt * 9.;
        if self.phase != Phase::Walking {
            if !moving || !support.contains(&true) {
                return;
            }
            self.phase = Phase::Walking;
            self.elapsed = 0.;
            g.planted = FEET.map(body);
            g.feet = g.planted;
            g.height = 0.915;
        }
        // Reduce yaw rate if the forward foot would rotate across the
        // centreline of the other leg during a pivot.
        let spread = body(FEET[0]) - body(FEET[1]);
        let turn_rate = if spread.dot(forward) * yaw > 0. {
            (1.1 + (spread.dot(self.facing * Vec3::Y) - 0.08) * 11.).clamp(1.1, 3.45)
        } else {
            3.45
        };
        let turn = yaw.clamp(-turn_rate * dt, turn_rate * dt);
        self.facing = (Quat::from_rotation_z(turn) * self.facing).normalize();
        let axis = self.facing * Vec3::X;
        let desired_speed = speed * (axis.dot(desired) * 1.3).clamp(0., 1.);
        // Slow down when a planted foot falls behind on a tight turn or a
        // landing takes longer than expected. Do not outrun the stance leg.
        let stance = g.planted[1 - g.side];
        let behind = (self.origin - stance).dot(axis);
        let room = ((0.38 - behind) / 0.18).clamp(0., 1.);
        let request = axis * desired_speed * room;
        let accel = if desired_speed > g.velocity.length() {
            3.45
        } else {
            6.5
        };
        g.velocity += (request - g.velocity).clamp_length_max(accel * dt);
        let travel = g.velocity.length();
        let run = ((travel - 1.42) / 0.8).clamp(0., 1.);
        let lifting = travel > 0.035 || moving;
        let active = |i: usize| self.origin + self.facing * link(FEET[i]).center;
        if g.swing.is_none() && support.contains(&true) {
            let mut side = g.side;
            if !support[1 - side] {
                side = 1 - side;
            }
            if !lifting {
                let errors = [0, 1].map(|i| (active(i) - g.planted[i]).truncate().length());
                if errors[0].max(errors[1]) < 0.043 {
                    self.enter(Phase::Balancing);
                    return;
                }
                side = usize::from(errors[1] > errors[0]);
            }
            let span = if lifting {
                // A full cycle is two steps. Shorten it on pivots where
                // the trailing foot needs to clear the stance leg quickly.
                let cruise = 0.57 - 0.38 * ((desired_speed - 1.42) / 0.8).clamp(0., 0.55);
                let stride = (travel / 1.26).clamp(0., 1.) * (1. - yaw.abs().min(1.));
                0.36 + (cruise - 0.36) * stride
            } else {
                0.25
            };
            let drift = (pelvis - self.origin).with_z(0.).clamp_length_max(0.07);
            let lead = (g.velocity.lerp(axis * desired_speed, 0.55) * (1.43 * span))
                .clamp_length_max(1.02);
            let wanted = active(side) + lead * room.max(0.38) + drift * 0.5;
            if let Some((goal, tilt)) = Gait::floor(world, wanted, axis) {
                g.slope[side] = tilt;
                g.side = side;
                let start = body(FEET[side]);
                let mid = Gait::floor(world, start.lerp(goal, 0.5), axis).map_or(goal.z, |p| p.0.z);
                let clearance =
                    0.080 + 0.056 * run + ((mid - start.z.min(goal.z)).max(0.) * 0.85).min(0.19);
                g.swing = Some(Swing {
                    time: 0.,
                    span,
                    start,
                    goal,
                    lifted: false,
                    clearance,
                });
            } else {
                g.velocity = Vec3::ZERO;
            }
        }
        // Keep the virtual pelvis within a small reach of the actual one.
        // Obstacles therefore limit progress, including when navigation lags.
        let mut next = self.origin + g.velocity * dt;
        let offset = (next - pelvis).with_z(0.).clamp_length_max(0.145);
        next = (pelvis + offset).with_z(self.origin.z);
        let previous = g.feet;
        g.feet = g.planted;
        g.tilt = g.slope;
        if let Some(s) = &mut g.swing {
            let i = g.side;
            s.time += dt;
            let u = (s.time / s.span).clamp(0., 1.);
            // Replan a moving foothold during toe-off. A ninety degree turn
            // can otherwise cross the legs and leave both feet trailing.
            if u < 0.80 && yaw.abs() > 0.05 {
                let lead = g.velocity.lerp(axis * desired_speed, 0.65) * ((1.43 - u) * s.span);
                if let Some((goal, tilt)) = Gait::floor(world, active(i) + lead, axis) {
                    s.goal += (goal - s.goal).clamp_length_max(dt * 2.7);
                    g.slope[i] = tilt;
                }
            }
            let arc = (std::f32::consts::PI * u).sin().max(0.);
            // Roll over the trailing toes, clear the ground and approach
            // heel first. Settle the sole in the next double support.
            let roll = (std::f32::consts::TAU * u).sin();
            g.tilt[i] += roll * (0.18 + 0.07 * roll) * g.drive;
            let progress = smooth(u);
            g.feet[i] =
                s.start.lerp(s.goal, progress) + Vec3::Z * (arc * s.clearance * (1.20 - 0.40 * u));
            let sign = if i == 0 { 1. } else { -1. };
            let outward = self.facing * Vec3::Y * sign;
            let gap = (g.feet[i] - body(FEET[1 - i])).dot(outward);
            let lateral = (0.22 - gap).clamp(0., 0.19);
            g.feet[i] += outward * lateral;
            g.sway = -sign * arc * 0.039;
            let actual = body(FEET[i]);
            s.lifted |= !support[i] && actual.z > s.start.z + 0.018;
            if u >= 0.88 && support[i] && s.lifted {
                g.steps = g.steps.saturating_add(1);
                g.planted[i] = actual.with_z(s.goal.z);
                g.feet[i] = g.planted[i];
                g.side = 1 - i;
                g.swing = None;
            } else if s.time > s.span + 0.113 {
                // Failed landing, retry from the physical foot. Never count
                // a step on a timer or plant a foot on a fictitious plane.
                g.planted[i] = actual;
                if support[i] {
                    g.side = 1 - i;
                }
                g.swing = None;
                g.velocity *= 0.5;
            }
        }
        g.speed = std::array::from_fn(|i| ((g.feet[i] - previous[i]) / dt).clamp_length_max(6.5));
        let stride = g.feet[0] - g.feet[1];
        g.drive = (travel / 1.36).clamp(0., 1.5);
        // Lead the arm motors by their settling time, so that the hand
        // reaches its forward extreme as the opposite heel arrives.
        let swing_speed = (g.speed[0] - g.speed[1]).dot(axis);
        let wave = ((stride.dot(axis) + swing_speed.clamp(-4., 4.) * 0.09) / 0.64).clamp(-1., 1.);
        g.arms += (wave - g.arms) * dt * 17.;
        let reach = ((g.planted[1 - g.side] - next).dot(axis) - 0.052).abs();
        let target = 0.943 - 0.018 * run - (reach * reach * 0.56).min(0.091);
        g.height += (target - g.height) * (dt * 21.);
        self.origin = next;
    }
}
