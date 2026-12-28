use super::{AXES, CHEST, Controller, FEET, PELVIS, Phase, link};
use crate::{Quat, Vec3};
use rapier3d::prelude::*;

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

impl Controller {
    pub(super) fn muscles(&self, world: &mut PhysicsWorld, grounded: bool, dt: f32) {
        let local = self.facing.inverse() * self.direction;
        let t = self.elapsed;
        let stumble = self.phase == Phase::Staggering;
        let brace = self.phase == Phase::Bracing;
        let rise = self.phase == Phase::Recovering;
        let loose = self.phase == Phase::Fallen;
        let extension = if rise { smooth((t - 0.8) / 0.97) } else { 1. };
        let reaction = if brace {
            smooth(t / 0.09)
        } else if stumble {
            smooth(t / 0.09) * (1. - smooth((t - 0.2) / 0.53))
        } else {
            0.
        };
        let bend = 0.075 + 0.88 * (1. - extension) + 0.23 * reaction;
        let offset = if stumble {
            self.step * smooth(t / 0.68)
        } else {
            Vec3::ZERO
        };
        let resting = self
            .walker
            .as_ref()
            .filter(|_| self.phase == Phase::Balancing);
        let breath = resting.map_or(0., |_| (t * 1.54).sin() * smooth(t / 0.8));
        let shift = resting.map_or(0., |_| (t * 0.93).sin() * smooth(t / 1.3));
        let root = self.origin + offset;
        let gait = self
            .walker
            .as_ref()
            .map(|w| &w.gait)
            .filter(|_| self.phase == Phase::Walking);
        let gait_hip = gait.map_or(root, |g| {
            root + self.facing * Vec3::new(0., g.sway, g.height)
        });
        let legs = gait.map(|g| {
            [
                g.angles(0, gait_hip, self.facing),
                g.angles(1, gait_hip, self.facing),
            ]
        });
        let strength = if loose {
            0.
        } else if brace {
            0.18
        } else if rise {
            0.12 + 0.88 * smooth(t / 0.75)
        } else {
            1.
        };
        let cycle = |foot: usize| {
            if stumble {
                (t / 0.34 - if foot != self.lead { 1. } else { 0. }).clamp(0., 1.)
            } else {
                0.
            }
        };
        for (j, &handle) in self.joints.iter().enumerate() {
            let i = j + 1;
            let spec = link(i);
            let side = if i < 9 { 1. } else { -1. };
            let foot = usize::from(side < 0.);
            let swing = cycle(foot);
            let lift = (std::f32::consts::PI * swing).sin().max(0.);
            let reach = self.facing.inverse() * (self.step * smooth(swing) - offset);
            let fold = bend + lift * 0.39;
            let target = if let (Some(g), Some(angles)) = (gait, &legs) {
                match i {
                    1 => Vec3::new(
                        g.sway * 0.65,
                        0.045 + 0.05 * g.drive,
                        g.arms * 0.14 + g.gaze * 0.42,
                    ),
                    2 => Vec3::new(
                        -g.sway * 0.50,
                        -0.02 * g.drive,
                        g.gaze * 0.58 - g.arms * 0.095,
                    ),
                    3 | 9 => Vec3::new(side * 0.14, 0.015 + g.arms * side * 0.42, 0.),
                    4 | 10 => Vec3::Y * (-0.18 - g.drive * 0.28 + g.arms * side * 0.10),
                    5 | 11 => Vec3::Y * 0.09,
                    _ => angles[foot][i - if foot == 0 { 6 } else { 12 }],
                }
            } else {
                match i {
                    1 => Vec3::new(
                        local.y * reaction * 0.18,
                        0.07 + 0.39 * (1. - extension) - local.x * reaction * 0.21 - 0.016 * breath,
                        0.,
                    ),
                    2 if resting.is_some() => {
                        Vec3::new(0.012 * shift, 0.012 * breath, resting.unwrap().attention)
                    }
                    2 if brace => Vec3::Y * (reaction * (0.27 + 0.48 * (-local.x).max(0.))),
                    2 => Vec3::Y * (0.15 * reaction - 0.055),
                    4 | 10 if brace && local.x < -0.25 => Vec3::Y * (-0.15),
                    3 | 9 => Vec3::new(
                        side * (0.1 + reaction * 0.53) + (local.y * 0.81 * reaction),
                        0.11 - 1.23 * local.x * reaction - 0.58 * (1. - extension),
                        0.,
                    ),
                    4 | 10 => Vec3::Y * (-0.24 - 0.38 * reaction - 0.47 * (1. - extension)),
                    5 | 11 => Vec3::Y * 0.19 * reaction,
                    6 | 12 => Vec3::new(reach.y * 1.14, -fold - reach.x * 1.16, 0.),
                    7 | 13 => Vec3::Y * (fold * 2.),
                    _ => Vec3::new(-reach.y * 1.14, -fold + reach.x * 1.16, 0.),
                }
            };
            let aim = if matches!(self.phase, Phase::Walking | Phase::Balancing) {
                self.walker.as_ref().map_or(0., |w| w.aim)
            } else {
                0.
            };
            let raised = match i {
                3 => Vec3::new(0.10, -1.06, -0.31),
                4 => Vec3::Y * -0.84,
                9 => Vec3::new(-0.15, -0.67, 0.12),
                10 => Vec3::Y * -1.42,
                5 | 11 => Vec3::Y * 0.32,
                _ => target,
            };
            let target = target.lerp(raised, aim);
            let joint = &mut world.impulse_joints.get_mut(handle, true).unwrap().data;
            let k = if gait.is_some() && matches!(i,6..=8|12..=14) {
                2400.
            } else if brace && matches!(i,2..=5|9..=11) {
                2350.
            } else if matches!(i,3..=5|9..=11) {
                1120.
            } else {
                1150.
            };
            let gain = if brace && matches!(i,2..=5|9..=11) {
                0.95
            } else {
                strength
            };
            for (a, axis) in AXES.into_iter().enumerate() {
                let [min, max] = spec.limits[a];
                if min < max {
                    joint
                        .set_motor_position(
                            axis,
                            target[a].clamp(min, max),
                            gain * k,
                            2. * (gain * k).sqrt(),
                        )
                        .set_motor_max_force(axis, gain * spec.torque);
                }
            }
        }
        if brace {
            self.brace(world, dt, reaction);
        }
        // External balance assistance requires support. In flight the joint
        // motors exchange momentum only between segments.
        if !grounded || loose || brace {
            return;
        }
        // Sit up before driving the pelvis. This keeps the feet within reach
        // of the floor while the knees fold under the body.
        let sit = if rise { smooth((t - 0.18) / 0.58) } else { 1. };
        let hip_z = 0.945 - 0.81 * (1. - bend.cos()) - (1. - sit) * 0.41;
        let hip = if gait.is_some() {
            gait_hip
        } else {
            root + Vec3::Z * hip_z + self.facing * Vec3::Y * (0.017 * shift)
        };
        let chest = hip
            + self.facing
                * Vec3::new(
                    0.014 + 0.1 * (1. - extension),
                    0.,
                    0.34 - 0.07 * (1. - extension),
                );
        let gravity = world.gravity.length();
        let mut assist = |i: usize, goal: Vec3, k: f32, limit: f32, weight: f32| {
            let body = &mut world.bodies[self.handles[i]];
            let error = goal - body.translation();
            let motion = gait.map_or(Vec3::ZERO, |g| match i {
                8 => g.speed[0],
                14 => g.speed[1],
                _ => g.velocity,
            });
            let accel = (error * k
                + (motion - body.linvel()) * 1.7 * k.sqrt()
                + Vec3::Z * gravity * weight)
                .clamp_length_max(limit);
            body.apply_impulse(accel * dt * body.mass(), true);
        };
        let gain = if rise {
            0.35 + 0.65 * smooth(t / 0.8)
        } else {
            1.
        };
        if let Some(g) = gait {
            assist(PELVIS, hip, 550., 53., 0.76);
            assist(
                CHEST,
                chest + self.facing * Vec3::X * 0.03 * g.drive,
                295.,
                44.,
                0.65,
            );
            for (foot, i) in FEET.into_iter().enumerate() {
                assist(i, g.feet[foot], 3400., 240., -1.6);
            }
        } else {
            assist(PELVIS, hip, 320. * gain, 46., 0.6 * sit);
            assist(CHEST, chest, 175. * gain, 29., 0.52);
            for (foot, i) in FEET.into_iter().enumerate() {
                let swing = cycle(foot);
                let mut goal = self.origin + self.facing * link(i).center;
                goal += self.step * smooth(swing);
                goal.z += 0.073 * (swing * std::f32::consts::PI).sin();
                assist(i, goal, 1260. * gain, 135., -1.0);
            }
        }
        // Ankle and trunk stabilisers are torque limited. Use the short
        // rotation to the stance frame, even after rolling onto the back.
        for (i, pitch, stiffness, limit) in [
            (PELVIS, 0., 250., 78.),
            (CHEST, 0.07 + 0.38 * (1. - extension), 180., 85.),
            (FEET[0], 0., 850., 40.),
            (FEET[1], 0., 850., 40.),
        ] {
            let b = &mut world.bodies[self.handles[i]];
            let pitch = gait.map_or(pitch, |g| match i {
                8 => g.tilt[0],
                14 => g.tilt[1],
                CHEST => 0.05 + 0.05 * g.drive,
                _ => 0.,
            });
            let q = self.facing * Quat::from_rotation_y(pitch) * b.rotation().inverse();
            let error = if q.w < 0. { -q } else { q };
            let k: f32 = stiffness * gain;
            let angular_accel = error.to_scaled_axis() * k - b.angvel() * (1.9 * k.sqrt());
            let inertia = b
                .mass_properties()
                .local_mprops
                .reconstruct_inertia_matrix();
            let torque = *b.rotation() * (inertia * (b.rotation().inverse() * angular_accel));
            b.apply_torque_impulse(torque.clamp_length_max(limit) * dt, true);
        }
    }
    // In addition to elbow/shoulder angles, aim the palms at the predicted
    // impact side in world space. Apply a balanced pair of impulses at the
    // same point, so reaching in flight cannot steer the whole character.
    fn brace(&self, world: &mut PhysicsWorld, dt: f32, gain: f32) {
        let chest = self.handles[CHEST];
        for (hand, side) in [(5, 1.), (11, -1.)] {
            let wrist = self.handles[hand];
            let torso = &world.bodies[chest];
            let palm = &world.bodies[wrist];
            let p = palm.center_of_mass();
            let shoulder = torso.position() * (link(hand - 2).pivot - link(CHEST).center);
            let reach =
                self.direction * 0.39 - Vec3::Z * 0.48 + self.facing * Vec3::Y * side * 0.11;
            let goal = shoulder + reach;
            let force = (goal - p) * 655. + (torso.linvel() - palm.linvel()) * 35.;
            let impulse = force.clamp_length_max(126.) * (gain * dt);
            world.bodies[wrist].apply_impulse(impulse, true);
            world.bodies[chest].apply_impulse_at_point(-impulse, p, true);
        }
    }
}
