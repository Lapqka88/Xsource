use super::Coast;
use crate::{
    Vec2, Vec3,
    coast::{Sea, WaterSample},
    sim::{
        PlayerInput, PropBody, Simulation,
        rigid::RigidWorld,
        units::{to_hammer, to_meters},
    },
};

#[derive(Default, Debug, Clone, Copy)]
pub struct Immersion {
    pub fraction: f32,
    pub wet: f32,
    pub waterline_m: f32,
    pub velocity: Vec2,
    pub impact_mps: f32,
    pub volume_m3: f32,
}

/// Probe just outside the footprint. A rock excludes liquid from its interior,
/// so using the centre level alone would mistake its dry top for a wave.
fn rim(sea: &Sea, p: Vec2, r: Vec2, axis: Vec2) -> (WaterSample, Vec2) {
    if r.max_element() < 0.068 {
        return (sea.sample(p), Vec2::ZERO);
    }
    let mut surface = 0.;
    let mut q = Vec2::ZERO;
    let mut depth = 0.;
    let mut weight = 0.;
    let mut residue = Vec2::ZERO;
    let mut moment = Vec2::ZERO;
    let mut first = Vec2::ZERO;
    let mut second = Vec2::ZERO;
    for d in [
        Vec2::X,
        Vec2::NEG_X,
        Vec2::Y,
        Vec2::NEG_Y,
        Vec2::new(0.707, 0.707),
        Vec2::new(-0.707, 0.707),
        Vec2::new(0.707, -0.707),
        Vec2::new(-0.707, -0.707),
    ] {
        let v = d * (r + Vec2::splat(0.068));
        let delta = axis * v.x + axis.perp() * v.y;
        let sample = sea.sample(p + delta);
        if sample.depth < 0.003 {
            continue;
        }
        let w = (sample.depth * 24.).min(1.);
        surface += w * sample.surface;
        first += delta * w;
        second += delta * delta * w;
        moment += delta * (w * sample.surface);
        q += sample.velocity * w;
        depth += sample.depth;
        residue += sample.residue;
        weight += w;
    }
    if weight == 0. {
        return (WaterSample::default(), Vec2::ZERO);
    }
    let residual = moment - first * (surface / weight);
    let variance = second - first * first / weight;
    let slope = (residual / (variance + Vec2::splat(0.012))).clamp_length_max(0.68);
    (
        WaterSample {
            surface: (surface - first.dot(slope)) / weight,
            velocity: (q / weight).clamp_length_max(6.7),
            depth: depth / 8.,
            residue: residue * 0.125,
            ..Default::default()
        },
        slope,
    )
}

impl Coast {
    pub(in crate::sim) fn couple_water(
        &mut self,
        props: &[PropBody],
        rigids: &mut RigidWorld,
        dt: f32,
    ) {
        self.water.clear_obstacles();
        if let Some(last) = props.last() {
            self.immersion.resize(last.entity + 1, Immersion::default());
            self.moisture.resize_with(last.entity + 1, Default::default);
        }
        let starting = self.water.age() == 0.;
        for p in props {
            let b = &mut rigids.world.bodies[p.handle];
            if !b.is_enabled() || b.colliders().is_empty() {
                continue;
            }
            let col = &rigids.world.colliders[b.colliders()[0]];
            let volume = &mut self.immersion[p.entity];
            if volume.volume_m3 <= 0. {
                volume.volume_m3 = col.shape().mass_properties(1.).mass().max(0.);
            }
            let center = b.center_of_mass();
            let local = col.shape().compute_local_aabb().half_extents();
            let axis = (*b.rotation() * Vec3::X)
                .truncate()
                .try_normalize()
                .unwrap_or(Vec2::X);
            let projected = |d: Vec3| (local * (b.rotation().inverse() * d)).length().max(0.004);
            let r = Vec3::new(
                projected(axis.extend(0.)),
                projected(axis.perp().extend(0.)),
                projected(Vec3::Z),
            );
            let radius = r.truncate().max_element();
            let in_tank = self.camp.as_ref().is_some_and(|c| {
                c.tanks
                    .iter()
                    .any(|t| t.contains(center.truncate()) && center.z >= t.bottom.z - 0.01)
            });
            // An object inside a vessel displaces that vessel's contents.
            // Applying the exterior water column as well would double its lift.
            let (sample, slope) = if in_tank {
                (WaterSample::default(), Vec2::ZERO)
            } else {
                rim(&self.water, center.truncate(), r.truncate(), axis)
            };
            let h = ((sample.surface - center.z + r.z) / (2. * r.z)).clamp(0., 1.);
            let fraction = if sample.depth > 0.0008 {
                h * h * (3. - 2. * h)
            } else {
                0.
            };
            let speed = b.linvel();
            let entering = fraction > 0. && volume.fraction == 0. && !starting;
            volume.impact_mps = if entering { (-speed.z).max(0.) } else { 0. };
            volume.waterline_m = if sample.depth > 0.0008 {
                sample.surface
            } else {
                center.z - r.z
            };
            volume.velocity = sample.velocity;
            volume.fraction = fraction;
            let wet_map = &mut self.moisture[p.entity];
            if wet_map.size == 0 && self.wet_budget >= 125 {
                let aabb = col.shape().compute_local_aabb();
                let extent = aabb.mins.abs().max(aabb.maxs.abs());
                wet_map.allocate(extent, &mut self.wet_budget);
            }
            let support = self.ground.elevation(center.truncate());
            let contact = if center.z - r.z < support + 0.048 {
                self.ground.wetness(center.truncate())
            } else {
                0.
            };
            wet_map.expose(
                *b.position(),
                volume,
                slope,
                Vec2::new(support, contact),
                dt,
            );
            volume.wet = if wet_map.size > 0 {
                wet_map.peak
            } else if fraction > 0. {
                1.
            } else {
                (volume.wet - dt * 0.015).max(contact * 0.43)
            };
            if radius > 0.045 && !in_tank {
                self.water.obstacle(&self.ground, center, r, axis);
            }
            if fraction > 0. && b.is_dynamic() {
                let displaced = volume.volume_m3 * fraction;
                let density = sample.density_kg_m3();
                let buoyancy = density * 9.81 * displaced;
                let relative = sample.velocity.extend(0.) - speed;
                let direction = b.rotation().inverse() * relative.normalize_or_zero();
                let projection = Vec3::new(local.y * local.z, local.x * local.z, local.x * local.y);
                let area =
                    std::f32::consts::PI * fraction.powf(0.68) * (direction * projection).length();
                let drag = relative * relative.length() * (0.5 * density * 1.07 * area);
                let lateral = drag.truncate().length();
                let can_move = !b.is_sleeping()
                    || buoyancy > p.mass_kg * 9.81
                    || lateral > (p.mass_kg * 9.81 - buoyancy).max(0.) * 0.24;
                if can_move {
                    let j = (drag * dt).clamp_length_max(p.mass_kg * relative.length() * 0.79);
                    let lift = (buoyancy * dt).min(1.8 * p.mass_kg);
                    let at = center - Vec3::Z * (0.48 * r.min_element() * (1. - fraction));
                    b.add_force_at_point((j + Vec3::Z * lift) / dt, at, true);
                    // Quadratic drag also dissipates rotation under water.
                    let spin = b.angvel();
                    b.set_angvel(
                        spin / (1. + dt * fraction * (1.9 + spin.length() * 0.06)),
                        false,
                    );
                    let splash = if entering {
                        volume.impact_mps * 1.1
                    } else {
                        0.
                    };
                    if j.length_squared() > 0.0001 || splash > 0.1 {
                        self.water.disturb(
                            center.truncate(),
                            radius * 1.44 + 0.078,
                            -j.truncate(),
                            splash,
                        );
                    }
                }
            }
        }
        if starting {
            self.water.set_initial_cover(&self.ground);
        }
    }
}

impl Simulation {
    pub(in crate::sim) fn move_in_surf(
        &mut self,
        input: PlayerInput,
        target: &mut Vec2,
        dt: f32,
    ) -> bool {
        let Some(coast) = self.coast.as_mut() else {
            return false;
        };
        let feet = to_meters(self.player_pos);
        let sample = coast.water.sample(feet.truncate());
        let depth = (sample.surface - feet.z).min(sample.depth);
        if depth < 0.015 {
            return false;
        }
        let v = to_meters(self.player_vel);
        let immersion = (depth / 1.26).clamp(0., 1.);
        let current = sample.velocity.clamp_length_max(4.5);
        let slip = v.truncate() - current;
        if v.length_squared() > 0.03 {
            let push = slip * (dt * 37. * immersion);
            coast.water.disturb(
                feet.truncate(),
                0.42,
                push,
                (v.truncate().length() + (-v.z).max(0.)) * dt * 1.35,
            );
        }
        *target = *target * (1. - 0.42 * immersion) + to_hammer(current * immersion * 0.61);
        if depth < 1.17 {
            return false;
        }
        let eye = to_meters(self.eye_height);
        let desired = if input.crouch {
            -1.35
        } else if input.jump {
            1.91
        } else {
            let buoyant = ((sample.surface - feet.z - eye + 0.21) * 2.1).clamp(-0.9, 1.35);
            let dive = -input.forward * self.pitch.to_radians().sin() * 2.2;
            buoyant + dive
        };
        self.player_vel.z = to_hammer(v.z + (desired - v.z) * (dt * 4.8).min(1.));
        self.grounded = false;
        true
    }
}
