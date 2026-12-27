//! Finite stock of loose sand. Packets carry volume between a hand, the
//! heightfield and local patches on solid bodies. Dust is a separate tracer.
use super::{Coast, Touch};
use crate::{
    Camera, Scene, Vec2, Vec3,
    coast::{EXTENT, Ground, LOAD_WATER, SandResponse},
    rotation,
    sim::{
        FIXED_STEP, PlayerInput, Simulation,
        units::{to_hammer, to_meters},
    },
};

const CAPACITY: f32 = 0.0037;
const FLOW: f32 = 0.00265;
const PACKETS: usize = 512;
const PATCHES: usize = 224;
const GRAVITY: f32 = 9.81;
const DENSITY: f32 = 1560.;

#[derive(Clone, Copy, Debug, Default)]
pub struct Packet {
    pub position: Vec3,
    pub velocity: Vec3,
    pub volume_m3: f32,
    pub wet: f32,
    pub seed: f32,
    contacts: u16,
}

/// Patch is expressed in rotated, scaled local metres like the GPU material.
#[derive(Clone, Copy, Debug)]
pub struct Coating {
    pub entity: usize,
    pub local: Vec3,
    pub normal: Vec3,
    pub volume_m3: f32,
    pub wet: f32,
    pub seed: f32,
}

impl Coating {
    pub fn radius_m(&self) -> f32 {
        // A conical pile, with flatter skirts for dry, poorly bonded grains.
        (self.volume_m3 * (2.91 - 0.96 * self.wet)).cbrt()
    }
}

#[derive(Clone, Debug, Default)]
pub struct Grains {
    pub hand_m3: f32,
    pub wet: f32,
    pub palm: Vec3,
    pub falling: Vec<Packet>,
    pub coats: Vec<Coating>,
    pub dug_m3: f64,
    pub returned_m3: f64,
    pub suspended_m3: f64,
    pub washed_m3: f64,
    pub stuck_m3: f64,
    pouring: bool,
    scooping: bool,
    random: u32,
}

impl Grains {
    pub fn radius_m(&self) -> f32 {
        (self.hand_m3 * (0.75 / std::f32::consts::PI)).cbrt()
    }
    pub fn inventory_m3(&self) -> f64 {
        self.hand_m3 as f64
            + self.falling.iter().map(|g| g.volume_m3 as f64).sum::<f64>()
            + self.coats.iter().map(|g| g.volume_m3 as f64).sum::<f64>()
    }
    pub fn pore_water_m3(&self) -> f64 {
        let water = self.hand_m3 * self.wet
            + self
                .falling
                .iter()
                .map(|g| g.volume_m3 * g.wet)
                .sum::<f32>()
            + self.coats.iter().map(|g| g.volume_m3 * g.wet).sum::<f32>();
        f64::from(water * LOAD_WATER)
    }
    pub fn residual_m3(&self) -> f64 {
        self.dug_m3 - self.returned_m3 - self.suspended_m3 - self.inventory_m3()
    }
    fn rand(&mut self) -> f32 {
        self.random = self.random.wrapping_mul(1664525).wrapping_add(1013904223);
        (self.random >> 8) as f32 * (1. / 16777216.)
    }

    fn emit(&mut self, aim: Vec3, player_vel: Vec3, fast: bool) {
        let s = SandResponse::from_moisture(self.wet, 0.);
        let viscosity = 1. - s.bond * 0.39 + s.saturated * 0.24;
        let volume = self
            .hand_m3
            .min(FLOW * FIXED_STEP * viscosity * if fast { 3.4 } else { 1. });
        let count = if fast {
            4
        } else if s.bond > 0.67 {
            1
        } else {
            2
        };
        if volume <= 0. || self.falling.len() + count > PACKETS {
            return;
        }
        let offset = aim - self.palm;
        // Start a slow pour close to horizontal. The initial velocity is
        // bounded, so distant targets require moving or throwing the sand.
        let fall = (-2. * offset.z / GRAVITY).max(0.).sqrt();
        let range = offset.truncate().length();
        let time = fall.max(range / 5.2).clamp(0.12, 0.76);
        let v = (offset / time + Vec3::Z * (0.5 * GRAVITY * time)).clamp_length_max(5.4);
        for _ in 0..count {
            let r = Vec3::new(self.rand(), self.rand(), self.rand()) * 2. - Vec3::ONE;
            let seed = self.rand();
            self.falling.push(Packet {
                position: self.palm + r * 0.012,
                velocity: v
                    + r * (0.089 - 0.054 * s.bond + 0.017 * s.saturated)
                    + player_vel * 0.35,
                volume_m3: volume / count as f32,
                wet: self.wet,
                seed,
                ..Default::default()
            });
        }
        self.hand_m3 -= volume;
        if self.hand_m3 <= 0. {
            self.pouring = false;
        }
    }

    fn stick(&mut self, packet: Packet, hit: Touch, scene: &Scene) -> f32 {
        let e = &scene.entities[hit.entity];
        let r = rotation(e.angles).inverse();
        let outer = hit.point + hit.normal * 0.081;
        // Correct the small gap between a convex support and a weathered
        // visible surface once per new spot, outside the terrain solver.
        let mut local = r * (hit.point - to_meters(e.pos));
        let mut normal = r * hit.normal;
        let soil = SandResponse::from_moisture(packet.wet, 0.);
        let support = hit.normal.z - (0.788 - 0.296 * soil.bond + 0.059 * soil.saturated);
        if support < 0. {
            return 0.;
        }
        let slow = packet.velocity.length_squared() < 0.59;
        let cling = if slow || packet.volume_m3 < 0.000001 {
            1.
        } else {
            (0.27 + support * 1.47 + soil.bond * 0.28).min(0.96)
        };
        let volume = packet.volume_m3 * cling;
        let nearest = self
            .coats
            .iter_mut()
            .filter(|s| s.entity == hit.entity)
            .min_by(|a, b| {
                a.local
                    .distance_squared(local)
                    .total_cmp(&b.local.distance_squared(local))
            });
        if let Some(patch) = nearest
            && local.distance(patch.local) < 0.042 + patch.radius_m() * 0.21
            && patch.normal.dot(normal) > 0.42
        {
            let capacity = 0.00012 + 0.00134 * support + 0.00019 * soil.bond;
            let accepted = volume.min((capacity - patch.volume_m3).max(0.));
            patch.wet += (packet.wet - patch.wet) * accepted / (patch.volume_m3 + accepted);
            patch.volume_m3 += accepted;
            return accepted;
        }
        if self.coats.len() >= PATCHES {
            return 0.;
        }
        if let Some(exact) =
            scene.trace_one(hit.entity, to_hammer(outer), -hit.normal, to_hammer(0.29))
        {
            local = r * (outer - hit.normal * to_meters(exact.distance) - to_meters(e.pos));
            if exact.normal.dot(hit.normal) > 0.38 {
                normal = r * exact.normal;
            }
        }
        self.coats.push(Coating {
            entity: hit.entity,
            local,
            normal,
            volume_m3: volume,
            wet: packet.wet,
            seed: packet.seed,
        });
        volume
    }
}

impl Coast {
    pub(super) fn work_sand(&mut self, camera: Camera, velocity: Vec3, input: PlayerInput) -> bool {
        let h = &self.hand;
        let eye = to_meters(camera.pos);
        let f = camera.forward();
        let right = camera.right();
        let up = right.cross(f);
        let palm = eye + f * 0.55 + right * 0.116 - up * 0.132;
        self.grains.work(
            &mut self.ground,
            input,
            velocity,
            SandTarget {
                palm,
                f,
                origin: Vec2::ZERO,
                occupied: h.grip.is_some(),
                sand: h
                    .focus
                    .filter(|p| p.entity == self.ground_id)
                    .map(|p| p.point),
                focus: h.focus.map(|p| p.point),
            },
        )
    }
}
pub(in crate::sim) struct SandTarget {
    pub palm: Vec3,
    pub f: Vec3,
    pub origin: Vec2,
    pub occupied: bool,
    pub sand: Option<Vec3>,
    pub focus: Option<Vec3>,
}
impl Grains {
    pub(in crate::sim) fn work(
        &mut self,
        ground: &mut Ground,
        input: PlayerInput,
        velocity: Vec3,
        target: SandTarget,
    ) -> bool {
        let SandTarget {
            palm,
            f,
            origin,
            occupied,
            sand,
            focus,
        } = target;
        let g = self;
        let cmd = input.coast;
        let filtered = if g.hand_m3 > 0. && palm.distance_squared(g.palm) < 0.19 {
            g.palm.lerp(palm, 0.54)
        } else {
            palm
        };
        g.palm = filtered;
        if occupied {
            return false;
        }
        let carrying = g.hand_m3 > 0.;
        let dig = cmd.grab || cmd.scoop || input.interact;
        let tapped = cmd.grab || input.interact;
        if carrying && (cmd.throw || input.interact || (cmd.grab && !cmd.scoop)) {
            g.pouring = true;
            g.scooping = false;
        } else if dig && sand.is_some() && !g.pouring && (!carrying || cmd.scoop) {
            g.scooping = true;
        }
        if !input.primary_action && !cmd.scoop && !tapped {
            g.scooping = false;
        }
        if g.scooping
            && let Some(s) = sand
        {
            let p = s.truncate() - origin;
            let take = (CAPACITY - g.hand_m3).min(if input.interact { CAPACITY } else { 0.000275 });
            if take > 1e-9_f32 {
                let (volume, water) = ground.transfer_load(p, 0.179, -take, Some(0.));
                let got = -volume;
                if got > 0. {
                    g.wet = ((g.wet * g.hand_m3 - water / LOAD_WATER) / (g.hand_m3 + got))
                        .clamp(0., 1.);
                    g.hand_m3 += got;
                    g.dug_m3 += got as f64;
                }
            }
        }
        if g.hand_m3 > 0. && (cmd.press || cmd.tap || cmd.scrape || g.pouring) {
            g.scooping = false;
            let aim = focus.unwrap_or(g.palm + f * 1.76 - Vec3::Z * 0.48);
            g.emit(aim, velocity, g.pouring);
        }
        carrying || g.hand_m3 > 0. || g.scooping
    }
}

impl Simulation {
    pub(in crate::sim) fn update_grains(&mut self, scene: &Scene, dt: f32) {
        let Some(c) = self.coast.as_mut() else {
            return;
        };
        let g = &mut c.grains;
        if g.falling.is_empty() && g.coats.is_empty() {
            return;
        }
        let mut releases = Vec::new();
        for patch in &mut g.coats {
            if g.falling.len() + releases.len() >= PACKETS {
                break;
            }
            let e = &scene.entities[patch.entity];
            let orientation = rotation(e.angles);
            let normal = orientation * patch.normal;
            let p = to_meters(e.pos) + orientation * patch.local;
            let sample = c.water.sample(p.truncate());
            let wet = sample.depth > 0.001 && p.z < sample.surface + 0.009;
            let submerged = c
                .immersion
                .get(patch.entity)
                .is_some_and(|i| i.fraction > 0.02 && i.waterline_m > p.z);
            let mut velocity = Vec3::ZERO;
            if let Ok(i) = self.props.binary_search_by_key(&patch.entity, |b| b.entity) {
                velocity = self.rigids.world.bodies[self.props[i].handle].velocity_at_point(p);
            }
            let wash = wet || submerged;
            let soil = SandResponse::from_moisture(patch.wet, 0.);
            let unstable = normal.z < 0.74 - 0.275 * soil.bond + 0.058 * soil.saturated
                || self.killed.contains(&patch.entity);
            if !wash && !unstable && velocity.length_squared() < 11. {
                continue;
            }
            let rate = if wash {
                7. + sample.velocity.length() * 5.
            } else {
                13.
            };
            let amount = if patch.volume_m3 < 0.000002 || self.killed.contains(&patch.entity) {
                patch.volume_m3
            } else {
                patch.volume_m3 * (dt * rate).min(1.)
            };
            patch.volume_m3 -= amount;
            let mut remaining = amount;
            if wash {
                g.washed_m3 += f64::from(amount);
                let moved = c.water.suspend(p.truncate(), amount);
                g.suspended_m3 += f64::from(moved);
                c.water
                    .release_pores(p.truncate(), moved * LOAD_WATER * patch.wet);
                remaining -= moved;
                if remaining <= 1e-10 {
                    continue;
                }
            }
            // The visual mesh is slightly rougher than its collision hull.
            // Start the released clump on the exterior of the actual solid.
            let mut position = p;
            if let Ok(i) = self.props.binary_search_by_key(&patch.entity, |b| b.entity) {
                let body = &self.rigids.world.bodies[self.props[i].handle];
                let collider = &self.rigids.world.colliders[body.colliders()[0]];
                let at = collider
                    .shape()
                    .project_point(collider.position(), p, false);
                if at.is_inside {
                    position = at.point;
                }
            }
            releases.push(Packet {
                position: position + normal * 0.009,
                velocity: velocity + normal * 0.15 + sample.velocity.extend(0.) * 0.46,
                wet: patch.wet,
                volume_m3: remaining,
                seed: patch.seed,
                contacts: 0,
            });
        }
        g.coats.retain(|p| p.volume_m3 > 0.);
        g.falling.extend(releases);
        let mut current = std::mem::take(&mut g.falling);
        current.retain_mut(|p| {
            let start = p.position;
            let coast = self.coast.as_ref().unwrap();
            let sample = coast.water.sample(start.truncate());
            let under = sample.depth > 0.001 && start.z < sample.surface;
            if under {
                p.velocity = p.velocity.lerp(sample.velocity.extend(-0.49), dt * 8.6);
            }
            let accel = if under {
                Vec3::NEG_Z * 1.3
            } else {
                Vec3::NEG_Z * GRAVITY
            };
            let travel = (p.velocity + accel * (0.5 * dt)) * dt;
            let d = travel.length();
            let hit = self.touch_coast(start, travel, d + 0.00015, None);
            p.position += travel;
            p.velocity += accel * dt;
            let outside = !Ground::contains(p.position.truncate());
            if outside {
                let lim = EXTENT - Vec2::splat(0.09);
                let xy = p.position.truncate().clamp(-lim, lim);
                p.position = xy.extend(p.position.z);
            }
            let ground_id = coast.ground_id;
            if under {
                let c = self.coast.as_mut().unwrap();
                let moved = c.water.suspend(start.truncate(), p.volume_m3);
                c.grains.suspended_m3 += f64::from(moved);
                c.water
                    .release_pores(start.truncate(), moved * LOAD_WATER * p.wet);
                p.volume_m3 -= moved;
                if p.volume_m3 <= 1e-10 {
                    return false;
                }
            }
            if let Some(surface) = hit
                && surface.entity != ground_id
            {
                let v0 = p.velocity;
                let world = &self.rigids.world;
                let i = self
                    .props
                    .binary_search_by_key(&surface.entity, |b| b.entity)
                    .unwrap();
                let body = &world.bodies[self.props[i].handle];
                let surface_speed = body.velocity_at_point(surface.point);
                let mut n = surface.normal;
                let mut at = surface.point;
                if surface.distance < 1e-5 {
                    let col = &world.colliders[body.colliders()[0]];
                    let outside = col.shape().project_point(col.position(), start, false);
                    if outside.is_inside {
                        n = (outside.point - start).try_normalize().unwrap_or(n);
                        at = outside.point;
                    }
                }
                let rel = v0 - surface_speed;
                let vn = rel.dot(n);
                let speed = (-vn).max(0.);
                let c = self.coast.as_mut().unwrap();
                let kept = if under
                    || c.immersion
                        .get(surface.entity)
                        .is_some_and(|s| s.fraction > 0.01 && s.waterline_m > at.z)
                {
                    0.
                } else {
                    c.grains.stick(
                        *p,
                        Touch {
                            point: at,
                            normal: n,
                            ..surface
                        },
                        scene,
                    )
                };
                c.grains.stuck_m3 += kept as f64;
                let tangent = rel - vn * n;
                let noise = Vec3::new((p.seed * 33.).cos(), (p.seed * 33.).sin(), 0.);
                let side = (noise - n * noise.dot(n)).normalize_or_zero();
                let downhill = n * n.z - Vec3::Z;
                // Large incoming speeds scatter grains. Later contacts have
                // no normal kick. Excess above a full cell runs down its rim.
                let side_speed = if p.contacts == 0 { speed * 0.29 } else { 0. };
                let spill = if kept == 0. && n.z > 0.64 && tangent.length_squared() < 0.16 {
                    (downhill.normalize_or_zero() + side * 0.49) * 0.32
                } else {
                    Vec3::ZERO
                };
                let bounce = (speed - 0.44).max(0.) * (0.112 - 0.083 * p.wet);
                p.position = at + n * 0.0025;
                p.velocity = surface_speed
                    + tangent * (0.83 - 0.22 * p.wet)
                    + n * bounce
                    + side * side_speed
                    + spill;
                p.contacts = p.contacts.saturating_add(1);
                let impulse = (v0 * p.volume_m3 - p.velocity * (p.volume_m3 - kept)) * DENSITY;
                self.apply_impulse_at(surface.entity, impulse, to_hammer(at));
                p.volume_m3 -= kept;
                return p.volume_m3 > 0.;
            }
            let c = self.coast.as_mut().unwrap();
            if hit.is_some() || p.position.z <= c.ground.elevation(p.position.truncate()) {
                let xy = p.position.truncate();
                let soil = SandResponse::from_moisture(p.wet, 0.);
                let (moved, absorbed) = c.ground.transfer_load(
                    xy,
                    0.084 - 0.019 * soil.bond + 0.025 * soil.saturated,
                    p.volume_m3,
                    Some(p.wet),
                );
                c.water
                    .release_pores(xy, moved * LOAD_WATER * p.wet - absorbed);
                c.grains.returned_m3 += moved as f64;
                p.volume_m3 = (p.volume_m3 - moved).max(0.);
                if p.volume_m3 > 2e-9 {
                    p.position.z = c.ground.elevation(xy) + 0.01;
                    p.velocity = Vec3::NEG_Z * 0.14;
                    return true;
                }
                return false;
            }
            true
        });
        self.coast.as_mut().unwrap().grains.falling = current;
    }
}
