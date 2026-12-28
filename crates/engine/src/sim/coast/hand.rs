//! The same fixed-tick actions drive Player, Studio, tests and input replays.
use super::super::{GrabSettings, PlayerInput, Simulation, units::to_meters};
use crate::{Scene, Vec3, coast::Ground};
use rapier3d::parry::query::Ray;

const REACH: f32 = 4.3;
const LIFT_KG: f32 = 38.;
const PULL_N: f32 = 590.;

/// Single-press commands are latched until the next tick. Continuous commands
/// (press, roll etc.) are resampled on each simulation step.
#[derive(Clone, Copy, Default, Debug)]
pub struct CoastInput {
    pub game: bool,
    pub mark: bool,
    pub grab: bool,
    pub scoop: bool,
    pub dig: bool,
    pub dump: bool,
    pub tamp: bool,
    pub release: bool,
    pub throw: bool,
    pub tap: bool,
    pub press: bool,
    pub scrape: bool,
    pub push: bool,
    pub spin: bool,
    pub strong: bool,
    pub surge: bool,
    pub light: bool,
    pub help: bool,
    pub heat: bool,
    pub hose: bool,
    pub unpin: bool,
    pub wind: bool,
    pub thermal: bool,
    pub refill: bool,
    pub sample: bool,
}

impl CoastInput {
    pub(in crate::sim) fn latch(&mut self, other: Self) {
        self.game |= other.game;
        self.mark |= other.mark;
        self.grab |= other.grab;
        self.scoop |= other.scoop;
        self.dig |= other.dig;
        self.dump |= other.dump;
        self.tamp |= other.tamp;
        self.release |= other.release;
        self.throw |= other.throw;
        self.tap |= other.tap;
        self.press |= other.press;
        self.scrape |= other.scrape;
        self.push |= other.push;
        self.spin |= other.spin;
        self.strong ^= other.strong;
        self.surge |= other.surge;
        self.light |= other.light;
        self.help ^= other.help;
        self.heat |= other.heat;
        self.hose |= other.hose;
        self.unpin |= other.unpin;
        self.wind ^= other.wind;
        self.thermal ^= other.thermal;
        self.refill |= other.refill;
        self.sample |= other.sample;
    }

    pub(in crate::sim) fn held(self) -> Self {
        Self {
            press: self.press,
            heat: self.heat,
            hose: self.hose,
            scoop: self.scoop,
            dig: self.dig,
            dump: self.dump,
            tamp: self.tamp,
            scrape: self.scrape,
            push: self.push,
            spin: self.spin,
            ..Default::default()
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Touch {
    pub entity: usize,
    pub point: Vec3,
    pub normal: Vec3,
    pub distance: f32,
}

#[derive(Clone, Debug, Default)]
pub struct Hand {
    pub focus: Option<Touch>,
    pub grip: Option<usize>,
    pub strong: bool,
    pub help: bool,
    pub lifting: bool,
    pub distance: f32,
    pub radius: f32,
    pub weight_kg: f32,
    pub pressing: bool,
    pub spinning: bool,
    pub pushing: bool,
    pub notice: Option<(&'static str, f32)>,
    pub(super) local: Vec3,
    pub(super) strike: u8,
    latched: bool,
}

impl Hand {
    pub fn message(&self) -> Option<&'static str> {
        self.notice
            .and_then(|(msg, time)| (time > 0.).then_some(msg))
    }

    pub(super) fn note(&mut self, msg: &'static str) {
        self.notice = Some((msg, 1.55));
    }

    pub(super) fn detach(&mut self) {
        self.grip = None;
        self.lifting = false;
        self.latched = false;
        self.weight_kg = 0.;
        self.strike = 0;
    }
}

impl Simulation {
    /// Query metres along a normalised ray. Intersect the live sand and actual
    /// solid proxies, never the undisplaced authoring mesh.
    pub fn touch_coast(
        &self,
        eye: Vec3,
        dir: Vec3,
        reach: f32,
        ignore: Option<usize>,
    ) -> Option<Touch> {
        let coast = self.coast.as_ref()?;
        let dir = dir.try_normalize()?;
        if !eye.is_finite() || !(0.00001..=40.).contains(&reach) {
            return None;
        }
        let ray = Ray::new(eye, dir);
        let mut range = reach;
        let mut result = None;
        let world = &self.rigids.world;
        for prop in &self.props {
            if ignore == Some(prop.entity) || self.killed.contains(&prop.entity) {
                continue;
            }
            let b = &world.bodies[prop.handle];
            if !b.is_enabled() {
                continue;
            }
            for &handle in b.colliders() {
                let c = &world.colliders[handle];
                let bounds = c.compute_aabb();
                if !rapier3d::parry::query::RayCast::intersects_local_ray(&bounds, &ray, range) {
                    continue;
                }
                let Some(hit) = c
                    .shape()
                    .cast_ray_and_get_normal(c.position(), &ray, range, true)
                else {
                    continue;
                };
                range = hit.time_of_impact;
                result = Some(Touch {
                    entity: prop.entity,
                    point: eye + dir * range,
                    normal: hit.normal.try_normalize().unwrap_or(-dir),
                    distance: range,
                });
            }
        }
        let below = |d: f32| {
            let p = eye + dir * d;
            Ground::contains(p.truncate()) && p.z <= coast.ground.elevation(p.truncate())
        };
        let mut a = 0.;
        while a < range {
            let mut b = (a + 0.021).min(range);
            if below(b) {
                for _ in 0..8 {
                    let t = 0.5 * (a + b);
                    if below(t) {
                        b = t;
                    } else {
                        a = t;
                    }
                }
                let p = eye + dir * b;
                return Some(Touch {
                    entity: coast.ground_id,
                    point: p,
                    normal: coast.ground.normal(p.truncate()),
                    distance: b,
                });
            }
            a = b;
        }
        result
    }

    pub(in crate::sim) fn coast_controls(&mut self, scene: &mut Scene, input: PlayerInput) {
        let keys = input.coast;
        let camera = self.camera(scene.camera.fov);
        let eye = to_meters(camera.pos);
        let dir = camera.forward();
        let held = self.coast.as_ref().unwrap().hand.grip;
        let focus = self.touch_coast(eye, dir, REACH, held);
        let coast = self.coast.as_mut().unwrap();
        let hand = &mut coast.hand;
        hand.notice = hand.notice.map(|(s, t)| (s, t - super::super::FIXED_STEP));
        hand.help ^= keys.help;
        hand.focus = focus;
        hand.spinning = keys.spin;
        hand.pressing = keys.press || keys.scrape || keys.tap;
        hand.pushing = keys.push;
        hand.strike = hand.strike.saturating_sub(1);
        if keys.surge && coast.water.trigger_surge() {
            hand.note("Волна идёт к берегу");
        }
        if keys.light {
            let angle = if scene.sun.z > 0.42 {
                -4.5
            } else if scene.sun.z < 0. {
                4.7
            } else {
                67.
            };
            crate::coast::daylight(scene, angle);
        }
        if keys.strong {
            hand.strong = !hand.strong;
            hand.note(if hand.strong {
                "Усиленный захват"
            } else {
                "Обычный захват"
            });
        }
        if coast.material_controls(eye, dir, input) {
            return;
        }
        if coast.work_sand(camera, to_meters(self.player_vel), input) {
            return;
        }
        let hand = &mut coast.hand;
        let mut launch = None;
        if let Some(id) = held {
            hand.lifting = hand.strong || hand.weight_kg <= LIFT_KG;
            hand.distance = (hand.distance - input.cycle as f32 * 0.156)
                .clamp(0.39 + hand.radius, REACH.max(hand.radius + 0.39));
            if keys.tap && hand.lifting {
                hand.strike = 11;
            }
            if keys.throw
                || input.interact
                || (keys.release && !hand.latched)
                || self.killed.contains(&id)
            {
                if keys.throw && hand.lifting {
                    let speed = if hand.strong {
                        9.7
                    } else {
                        (84. / hand.weight_kg.max(0.01)).min(10.8)
                    };
                    launch = Some((id, hand.weight_kg * speed * dir));
                }
                hand.detach();
            }
        } else if (keys.grab || input.interact || keys.push)
            && let Some(hit) = focus
            && let Ok(i) = self.props.binary_search_by_key(&hit.entity, |b| b.entity)
        {
            let prop = &self.props[i];
            let body = &self.rigids.world.bodies[prop.handle];
            if body.is_enabled() && body.is_dynamic() {
                let col = &self.rigids.world.colliders[body.colliders()[0]];
                let radius = col
                    .shape()
                    .compute_local_aabb()
                    .half_extents()
                    .max_element()
                    .clamp(0.012, 2.);
                hand.radius = radius;
                hand.local = body.position().inverse() * hit.point;
                hand.grip = Some(hit.entity);
                hand.weight_kg = prop.mass_kg;
                hand.latched = input.interact;
                hand.lifting = hand.strong || prop.mass_kg <= LIFT_KG;
                hand.distance = (0.68 + 1.62 * radius).clamp(0.68, REACH);
                if !hand.lifting && !keys.push {
                    hand.note("Тяжёлый камень   ·   СКМ толкать   ·   G усилить");
                }
                if keys.release && !hand.latched {
                    hand.detach();
                }
            }
        }
        if hand.grip.is_some()
            && !hand.latched
            && !keys.push
            && !input.primary_action
            && !keys.grab
            && !keys.release
        {
            hand.detach();
        }
        self.held_prop = hand.grip.filter(|_| hand.lifting && !hand.pushing);
        if let Some((id, j)) = launch
            && self.apply_impulse(id, j)
        {
            self.coast
                .as_mut()
                .unwrap()
                .trials
                .cast(id, to_meters(scene.entities[id].pos.truncate()));
        }
    }

    pub(in crate::sim) fn solve_coast_hand(&mut self) {
        let Some(coast) = self.coast.as_ref() else {
            return;
        };
        let hand = &coast.hand;
        let Some(id) = hand.grip else {
            return;
        };
        let Some(i) = self.body_index(id) else {
            return;
        };
        let camera = self.camera(65.);
        let eye = to_meters(camera.pos);
        let dir = camera.forward();
        let right = camera.right();
        let up = right.cross(dir);
        let p = &self.props[i];
        let world = &mut self.rigids.world;
        let dt = world.integration_parameters.dt;
        let b = &mut world.bodies[p.handle];
        if !b.is_dynamic() || !b.is_enabled() {
            return;
        }
        let center = b.center_of_mass();
        if center.distance_squared(eye) > (REACH + hand.radius + 1.).powi(2) {
            self.coast.as_mut().unwrap().hand.detach();
            self.held_prop = None;
            return;
        }
        let mass = p.mass_kg;
        let limit = if hand.strong { mass * 67. } else { PULL_N };
        if !hand.lifting || hand.pushing {
            let point = *b.position() * hand.local;
            let velocity = b.velocity_at_point(point);
            let force = if hand.pushing {
                let along = dir.truncate().normalize_or_zero().extend(0.27).normalize();
                let speed = (3.1 - velocity.dot(along)).max(0.);
                along * (mass * 6. * speed).min(if hand.strong { mass * 18. } else { 1030. })
            } else {
                let target = eye + dir * hand.distance;
                ((target - point) * 1540. - velocity * 214.).clamp_length_max(limit)
            };
            b.apply_impulse_at_point(force * dt, point, true);
            return;
        }
        let contact = hand.focus.filter(|_| hand.pressing || hand.strike > 0);
        let mut goal =
            eye + dir * hand.distance + (right * 0.103 - up * 0.143) * (1. + hand.radius);
        if let Some(hit) = contact {
            let c = &world.colliders[b.colliders()[0]];
            let offset = c.shape().as_support_map().map_or(hand.radius, |shape| {
                let extreme = shape.support_point(c.position(), -hit.normal);
                (center - extreme).dot(hit.normal)
            });
            let drive = if hand.strike > 0 { 0.078 } else { 0.007 };
            goal = hit.point + hit.normal * (offset - drive);
        }
        let velocity = if contact.is_some() {
            Vec3::ZERO
        } else {
            to_meters(self.player_vel)
        };
        let spring = GrabSettings {
            max_force_n: if hand.strike > 0 {
                limit.min(mass * 144.).max((mass * 103.).min(890.))
            } else {
                limit.min(mass * 43.)
            },
            frequency_hz: if contact.is_some() { 6.2 } else { 4.7 },
            ..p.grab
        };
        let force = spring.force(
            goal - center,
            velocity - b.linvel(),
            mass,
            world.gravity,
            dt,
        );
        b.apply_impulse(force * dt, true);
        // Torque is a bounded change of angular momentum. No pose edits.
        let spin = if hand.spinning {
            right * 3.4
        } else {
            Vec3::ZERO
        };
        let delta = (spin - b.angvel()) * (1. - (-dt * 13.).exp());
        let r = *b.rotation();
        let torque = r
            * (b.mass_properties()
                .local_mprops
                .reconstruct_inertia_matrix()
                * (r.inverse() * delta));
        b.apply_torque_impulse(torque.clamp_length_max(limit * hand.radius * dt), true);
    }
}
