use super::*;
/// Matches ordnance.wgsl. All positions, velocities and radii are world SI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Effect {
    Smoke,
    Flame,
    Dust,
    Steam,
    Spark,
    Clod,
    Drop,
    Trace,
    Shock,
    // Values 9 through 12 belong to surface decals.
    Ember = 13,
}
#[derive(Clone, Debug)]
pub struct Mote {
    pub pos: Vec3,
    pub velocity: Vec3,
    pub radius: f32,
    pub age: f32,
    pub life: f32,
    pub seed: f32,
    pub kind: Effect,
}
#[derive(Clone, Debug)]
pub struct Fire {
    pub pos: Vec3,
    pub fuel: f32,
    pub heat: f32,
    pub moisture: f32,
    pub age: f32,
    next_spread: f32,
}
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Burst {
    Ground,
    Air,
    Charge,
}
pub(in crate::sim) enum Flash {
    Sidearm,
    Rifle,
    Scatter,
    Launcher,
    Flare,
}

impl Ordnance {
    // Visual variation has its own sequence. Changing particle detail must
    // not change craters, ignition, or the next gameplay random number.
    fn visual(&mut self) -> f32 {
        self.visual_seed = self
            .visual_seed
            .wrapping_mul(1664525)
            .wrapping_add(1013904223);
        (self.visual_seed >> 8) as f32 / 16777216.
    }
    pub(in crate::sim) fn muzzle(&mut self, p: Vec3, dir: Vec3, class: Flash) {
        let (scale, lobes, length, lifetime) = match class {
            Flash::Sidearm => (0.037, 3, 1.8, 0.057),
            Flash::Rifle => (0.048, 5, 3.4, 0.061),
            Flash::Scatter => (0.081, 8, 2.6, 0.088),
            Flash::Launcher => (0.097, 6, 1.4, 0.126),
            Flash::Flare => (0.049, 4, 1.7, 0.154),
        };
        self.air.muzzle(p, dir * length, scale);
        let side = dir.any_orthonormal_vector();
        let phase = self.visual() * std::f32::consts::TAU;
        for k in 0..lobes {
            let angle = phase + std::f32::consts::TAU * k as f32 / lobes as f32;
            let radial = angle.cos() * side + angle.sin() * side.cross(dir);
            let jet = dir * length * (0.6 + self.visual()) + radial * (0.38 + self.visual());
            let origin = p + jet * scale * 0.54;
            self.emit(
                Effect::Flame,
                origin,
                jet,
                scale * (if k == 0 { 1.3 } else { 0.73 }),
                lifetime,
            );
            if k % 2 == 0 {
                self.emit(
                    Effect::Smoke,
                    origin,
                    jet * 0.59 + Vec3::Z * 0.32,
                    scale * 0.66,
                    lifetime * 6.,
                );
                self.emit(
                    Effect::Spark,
                    origin,
                    jet * 3.,
                    scale * 0.054,
                    lifetime * 1.75,
                );
            }
        }
    }
    // Sample the travelled segment, including near misses. Never inject
    // water volume or change the trajectory in response to a visual wake.
    pub(in crate::sim) fn wake(&mut self, sim: &mut Simulation, a: Vec3, b: Vec3, energy: f32) {
        let ab = b - a;
        let Some(axis) = ab.try_normalize() else {
            return;
        };
        let power = (energy / 45.).clamp(0.2, 2.).sqrt();
        self.air.wake(a, b, axis, power);
        for m in &mut self.particles {
            if !matches!(m.kind, Effect::Smoke | Effect::Dust | Effect::Steam) {
                continue;
            }
            let r = m.pos - a;
            let radial = r - ab * (r.dot(ab) / ab.length_squared()).clamp(0., 1.);
            let t = 1. - radial.length_squared() / (m.radius + 0.26).powi(2);
            if t > 0. {
                m.velocity += (axis + radial.normalize_or_zero() * 2.) * t * power;
            }
        }
        let Some(w) = sim.wilderness.as_mut() else {
            return;
        };
        let count = (ab.length() / 0.38).ceil().clamp(1., 16.) as usize;
        for i in 0..count {
            let p = a.lerp(b, (i as f32 + 0.5) / count as f32);
            let xy = p.truncate();
            let soil = w.surface(xy);
            let height = p.z - soil.h.max(soil.water);
            if !(0.0..0.75).contains(&height) {
                continue;
            }
            let load = power * (1. - height / 0.75);
            if soil.depth() > 0.01 {
                if height < 0.19
                    && let Some(s) = w.shore.as_mut().filter(|s| s.contains(xy))
                {
                    s.water.disturb(
                        s.local(xy),
                        0.17,
                        axis.truncate() * 0.08 * load,
                        0.035 * load,
                    );
                }
            } else {
                w.gust_at(xy, axis.truncate() * 3., 0.35, load);
                if height < 0.24 && soil.wet + w.air.rain() < 0.65 && self.visual() < 0.38 {
                    self.emit(
                        Effect::Dust,
                        xy.extend(soil.h + 0.04),
                        axis * 0.52 + Vec3::Z * 0.37,
                        0.065 * power,
                        0.47,
                    );
                }
            }
        }
    }

    pub(in crate::sim) fn emit(
        &mut self,
        kind: Effect,
        pos: Vec3,
        velocity: Vec3,
        radius: f32,
        life: f32,
    ) {
        if self.particles.len() >= 3072 {
            return;
        }
        let seed = self.visual();
        self.particles.push(Mote {
            pos,
            velocity,
            radius,
            life,
            age: 0.,
            kind,
            seed,
        });
    }
    fn fan(&mut self) -> Vec3 {
        let d = Vec2::from_angle(self.rand() * std::f32::consts::TAU);
        let z = self.rand();
        (d * (1. - z * z).sqrt()).extend(z)
    }
    pub(super) fn streak(&mut self, a: Vec3, b: Vec3, kind: Payload, wet: bool) {
        if wet {
            self.emit(Effect::Steam, a, Vec3::Z, 0.04, 0.19);
            return;
        }
        let length = match kind {
            Payload::Tracer => 0.016,
            _ => 0.038,
        };
        self.emit(Effect::Trace, b, b - a, length, 0.046);
        if kind != Payload::Tracer {
            self.emit(Effect::Smoke, a, Vec3::Z * 0.4, 0.075, 0.44);
            self.emit(Effect::Spark, b, Vec3::Z, 0.04, 0.055);
        }
    }
    pub(super) fn hit_debris(
        &mut self,
        p: Vec3,
        n: Vec3,
        hard: bool,
        wet: bool,
        energy: f32,
        moisture: f32,
    ) {
        let force = (energy / 32.).clamp(0.16, 3.).sqrt();
        for _ in 0..(10. * force).ceil() as usize {
            let d = self.fan();
            let speed = 2. + self.rand() * 5.;
            let age = 0.15 + 0.38 * self.rand();
            let kind = if wet {
                Effect::Drop
            } else if hard {
                Effect::Spark
            } else {
                Effect::Clod
            };
            self.emit(kind, p, (n + d) * speed * force, 0.015, age)
        }
        self.emit(
            if wet || moisture > 0.83 {
                Effect::Steam
            } else {
                Effect::Dust
            },
            p,
            n * force,
            0.12 * force * (1. - 0.62 * moisture),
            0.59 * (1. - 0.52 * moisture),
        );
    }
    pub(in crate::sim) fn splash(&mut self, p: Vec3, k: f32) {
        for i in 0..(340. * k) as usize {
            let dir = self.fan();
            let vel = (dir + Vec3::Z * (0.68 + 0.9 * dir.z)) * (2.5 + 3.1 * self.rand()) * k;
            let r = 0.002 + 0.013 * self.rand().powi(2);
            if i % 9 == 0 {
                let v = vel * Vec3::new(0.67, 0.67, 0.72);
                self.emit(Effect::Steam, p + dir * 0.35, v, k * (0.068 + r * 3.), 1.42);
            }
            if i % 14 == 0 {
                self.emit(Effect::Steam, p + dir * 0.26, dir * 4.2, k * 0.102, 1.05);
            }
            self.emit(Effect::Drop, p + dir * 0.16, vel, r, 2.4);
        }
    }
    pub(super) fn fireball(&mut self, p: Vec3, k: f32, dust: f32, shape: Burst) {
        self.emit(Effect::Shock, p, Vec3::ZERO, k, 0.24);
        let axis = self.fan();
        let (count, spread, rise, smoke) = match shape {
            Burst::Ground => (24, 1.12, 1.38, 1.13),
            Burst::Air => (20, 1., 0.84, 0.76),
            Burst::Charge => (14, 0.73, 1.56, 0.92),
        };
        self.air
            .blast(p, k * spread, if shape == Burst::Air { 0. } else { rise });
        for i in 0..count {
            let mut dir = self.fan();
            if shape == Burst::Air && i % 2 == 0 {
                dir.z = -dir.z;
            }
            let jet = (dir.dot(axis) * 1.7).cos().abs();
            let v = dir * Vec3::new(spread, spread, rise) * (4.6 + self.rand() * 7. + jet * 3.) * k;
            let start = p + dir * (0.11 + self.rand() * 0.48);
            let r = (0.38 + self.rand() * 0.70) * k;
            let life = 0.26 + 0.64 * self.rand();
            self.emit(Effect::Flame, start, v, r, life);
            self.emit(
                Effect::Smoke,
                start,
                v * 0.72,
                r * 0.85 * smoke,
                (life * 5. + 1.) * smoke,
            );
            if i < 18 && shape != Burst::Air {
                let edge = (dir.truncate().normalize_or_zero() * (6. + self.rand() * 11.))
                    .extend(0.65 + 1.6 * self.rand());
                self.emit(
                    Effect::Dust,
                    start,
                    edge * k,
                    r * dust.sqrt(),
                    life * 2. + 0.94,
                );
            }
        }
        for i in 0..(296. * k).ceil() as usize {
            let dir = self.fan();
            let v = dir * (3. + self.rand().powi(2) * 24.) * k;
            let r = 0.006 + self.rand().powi(3) * 0.049;
            let life = 0.49 + self.rand() * 1.23;
            if i % 3 == 0 && shape != Burst::Air {
                self.emit(Effect::Clod, p + dir * 0.24, v * 0.75, r, life + 0.53);
            } else {
                self.emit(
                    Effect::Spark,
                    p + dir * 0.28,
                    v * 1.41,
                    r * 0.35,
                    life * 0.7,
                );
            }
        }
    }

    pub(in crate::sim) fn ignite(&mut self, sim: &Simulation, p: Vec3, energy: f32) {
        let Some(w) = &sim.wilderness else { return };
        let cell = (p.x.floor() as i32, p.y.floor() as i32);
        if w.burns.contains_key(&cell)
            || self.fires.len() >= 48
            || self.fires.iter().any(|f| f.pos.distance_squared(p) < 0.68)
        {
            return;
        }
        let a = w.surface(p.truncate());
        if a.depth() > 0.008 || a.snow > 0.36 || (a.h - p.z).abs() > 1.95 {
            return;
        }
        let vegetation = match crate::coast::Soil::habitat(a) {
            crate::coast::Soil::BeachSand
            | crate::coast::Soil::RiverSand
            | crate::coast::Soil::Mud
            | crate::coast::Soil::Scree
            | crate::coast::Soil::Stony => 0.,
            _ => (0.43 + 0.57 * a.canopy) * (1. - a.rock),
        };
        let moisture = (a.wet * 0.54 + w.air.rain() * 0.82 + w.wet * 0.4).clamp(0., 1.);
        if vegetation < 0.08 || energy < 0.2 + moisture {
            return;
        }
        self.fires.push(Fire {
            pos: p.truncate().extend(a.h + 0.1),
            fuel: vegetation,
            moisture,
            heat: energy,
            age: 0.,
            next_spread: 1.75 + self.fires.len() as f32 * 0.041,
        });
    }

    pub(super) fn update_effects(&mut self, sim: &mut Simulation) {
        let dt = FIXED_STEP;
        let wind = sim
            .wilderness
            .as_ref()
            .map_or(Vec3::ZERO, |w| w.wind.extend(0.));
        if self.tick.is_multiple_of(2) {
            self.air.step(sim, wind, &self.fires);
        }
        self.particles.retain_mut(|m| {
            m.age += dt;
            if m.age >= m.life {
                return false;
            }
            match m.kind {
                Effect::Shock | Effect::Trace => return true,
                Effect::Ember => {
                    // A heavier fragment loses lift, lands, and cools to ash.
                    let u = m.age / m.life;
                    m.velocity += (wind * 0.21 + self.air.at(m.pos).truncate() * 0.54 - m.velocity)
                        * (dt * 1.14);
                    m.velocity.z -= dt * (3.6 + 5.5 * u);
                    m.pos += m.velocity * dt;
                    if let Some(w) = &sim.wilderness {
                        let bed = w.surface(m.pos.truncate());
                        m.age += w.air.rain() * dt * 1.6;
                        if m.pos.z <= bed.water && bed.depth() > 0.001 {
                            return false;
                        }
                        if m.pos.z < bed.h + m.radius * 0.31 {
                            m.pos.z = bed.h + m.radius * 0.31;
                            m.velocity *= 0.54;
                            m.velocity.z = m.velocity.z.abs() * 0.46;
                        }
                    }
                }
                Effect::Drop | Effect::Clod | Effect::Spark => {
                    m.velocity.z -= dt * 9.81;
                    let resistance = if m.kind == Effect::Clod { 0.29 } else { 1.15 };
                    m.velocity += (wind * 0.36 - m.velocity) * (resistance * dt);
                    m.pos += m.velocity * dt;
                    if m.velocity.z < 0.
                        && let Some(w) = &sim.wilderness
                    {
                        let a = w.surface(m.pos.truncate());
                        if m.pos.z <= a.h.max(a.water) {
                            if m.kind == Effect::Clod && m.velocity.z < -2. && a.depth() < 0.01 {
                                m.velocity *= 0.41;
                                m.velocity.z *= -0.76;
                                m.pos.z = a.h + 0.01;
                            } else {
                                return false;
                            }
                        }
                    }
                }
                _ => {
                    let u = m.age / m.life;
                    let hot = m.kind == Effect::Flame;
                    let buoyancy = match m.kind {
                        Effect::Dust => -0.085,
                        Effect::Flame => 2.4,
                        Effect::Steam => 0.58,
                        _ => 1.9,
                    };
                    let swirl =
                        Vec2::from_angle(m.seed * std::f32::consts::TAU + m.age * 2.9).extend(0.);
                    let vortex = Vec3::new(
                        (m.pos.y * 1.7 + m.age * 1.4).sin(),
                        (m.pos.z * 2.5 - m.age).sin(),
                        (m.pos.x * 1.6 + m.age).cos(),
                    );
                    let gas = self.air.at(m.pos);
                    let goal = wind * (0.38 + u * 0.45)
                        + gas.truncate() * if m.kind == Effect::Dust { 0.58 } else { 1. }
                        + Vec3::Z * buoyancy
                        + (vortex * 0.75 + swirl * 0.68) * (1. - u);
                    if hot && let Some(w) = &sim.wilderness {
                        m.age += dt * w.air.rain() * 0.9;
                        let a = w.surface(m.pos.truncate());
                        if a.depth() > 0.01 && m.pos.z <= a.water {
                            m.kind = Effect::Steam;
                            m.velocity = Vec3::Z * 1.1;
                        }
                        if m.age >= m.life {
                            return false;
                        }
                    }
                    m.velocity += (goal - m.velocity) * dt * if hot { 5.6 } else { 3.4 };
                    m.pos += m.velocity * dt;
                }
            }
            true
        });
        if self.fires.is_empty() {
            return;
        }
        let mut fires = std::mem::take(&mut self.fires);
        let mut spread = Vec::new();
        if let Some(w) = &mut sim.wilderness {
            fires.retain_mut(|f| {
                let a = w.surface(f.pos.truncate());
                f.pos.z = a.h + 0.10;
                f.age += dt;
                if f.age >= 0.35 {
                    let key = (f.pos.x.floor() as i32, f.pos.y.floor() as i32);
                    w.burns.entry(key).or_insert(f.pos.truncate().extend(0.88));
                }
                let rain = w.air.rain();
                let submerged = a.depth() > 0.01;
                f.moisture = (f.moisture + dt * (rain * 0.72 - f.heat * 0.065)).clamp(0., 1.);
                let burn = f.fuel.min(0.17) * 5.88 * (1. - f.moisture);
                f.heat =
                    (f.heat + dt * (burn * 0.71 - f.moisture - rain * 1.18 - 0.31)).clamp(0., 1.);
                f.fuel = (f.fuel - f.heat * dt * 0.072).max(0.);
                if submerged || f.heat <= 0.01 {
                    self.emit(Effect::Steam, f.pos, Vec3::Z, 0.33, 1.3);
                    return false;
                }
                if self.tick.is_multiple_of(6) {
                    w.burn_roots(&mut sim.rigids, f.pos, 0.006 * f.heat);
                    let dir = self.fan();
                    let p = f.pos + dir * 0.32;
                    let rise = Vec3::Z * (0.88 + 1.5 * f.heat) + dir * 0.56;
                    self.emit(Effect::Flame, p, rise, 0.245 * f.heat, 0.47);
                    self.emit(Effect::Smoke, p, rise, 0.24 * f.heat, 2.25);
                    self.emit(Effect::Spark, p, rise * 1.6, 0.014, 0.73);
                    if self.tick.is_multiple_of(18) {
                        self.emit(Effect::Ember, p, rise * 0.41, 0.017, 2.6);
                    }
                    if to_meters(sim.player_pos).distance(f.pos) < 0.96 {
                        sim.inventory.damage(&mut sim.health, 1.24 * f.heat);
                    }
                }
                if f.age >= f.next_spread && f.heat > 0.60 && f.fuel > 0.15 {
                    f.next_spread = f.age + 2.7;
                    let v = wind.truncate().normalize_or_zero()
                        + Vec2::from_angle(self.rand() * std::f32::consts::TAU) * 1.24;
                    let p = f.pos + v.normalize_or_zero().extend(0.) * 1.32;
                    spread.push((p, f.heat * 0.84));
                }
                true
            });
        }
        self.fires = fires;
        for (p, e) in spread {
            self.ignite(sim, p, e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn visual_profiles_do_not_advance_the_gameplay_generator() {
        let count = |flash| {
            let mut state = Ordnance::default();
            state.muzzle(Vec3::ZERO, Vec3::X, flash);
            assert_eq!(state.seed, 0);
            assert!(
                state
                    .particles
                    .iter()
                    .all(|m| m.velocity.is_finite() && m.life > 0. && m.radius > 0.)
            );
            state.particles.len()
        };
        assert!(count(Flash::Sidearm) < count(Flash::Rifle));
        assert!(count(Flash::Launcher) < count(Flash::Scatter));
    }
    #[test]
    fn embers_fall_and_expire_on_the_fixed_clock() {
        let scene = crate::Scene::empty_level();
        let mut sim = Simulation::start(&scene);
        let mut state = Ordnance::default();
        state.emit(Effect::Ember, Vec3::Z * 3., Vec3::Z, 0.015, 1.);
        for _ in 0..45 {
            state.update_effects(&mut sim);
        }
        assert!(state.particles[0].pos.z < 3.);
        for _ in 0..20 {
            state.update_effects(&mut sim);
        }
        assert!(state.particles.is_empty());
    }
    #[test]
    fn air_and_ground_bursts_have_different_debris() {
        let mut state = Ordnance::default();
        state.fireball(Vec3::ZERO, 1., 1., Burst::Air);
        assert!(
            state
                .particles
                .iter()
                .all(|p| !matches!(p.kind, Effect::Clod | Effect::Dust))
        );
        assert!(
            state
                .particles
                .iter()
                .any(|p| p.kind == Effect::Smoke && p.velocity.z < 0.)
        );
        state.fireball(Vec3::ZERO, 1., 1., Burst::Ground);
        assert!(state.particles.iter().any(|p| p.kind == Effect::Dust));
        for _ in 0..12 {
            state.fireball(Vec3::ZERO, 1., 1., Burst::Charge);
        }
        assert_eq!(state.particles.len(), 3072);
    }
}
