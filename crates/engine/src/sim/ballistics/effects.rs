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
impl Ordnance {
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
        let seed = self.rand();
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
    pub(super) fn hit_debris(&mut self, p: Vec3, n: Vec3, hard: bool, wet: bool) {
        for _ in 0..10 {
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
            self.emit(kind, p, (n + d) * speed, 0.015, age)
        }
        self.emit(
            if wet { Effect::Steam } else { Effect::Dust },
            p,
            n,
            0.12,
            0.59,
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
    pub(super) fn fireball(&mut self, p: Vec3, k: f32, dust: f32) {
        self.emit(Effect::Shock, p, Vec3::ZERO, k, 0.24);
        for i in 0..22 {
            let dir = self.fan();
            let v = dir * (4.6 + self.rand() * 9.) * k;
            let start = p + dir * (0.11 + self.rand() * 0.48);
            let r = (0.38 + self.rand() * 0.70) * k;
            let life = 0.26 + 0.64 * self.rand();
            self.emit(Effect::Flame, start, v, r, life);
            self.emit(Effect::Smoke, start, v * 0.72, r * 0.85, life * 5. + 1.);
            if i < 18 {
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
        for i in 0..296 {
            let dir = self.fan();
            let v = dir * (3. + self.rand().powi(2) * 24.) * k;
            let r = 0.006 + self.rand().powi(3) * 0.049;
            let life = 0.49 + self.rand() * 1.23;
            if i % 3 == 0 {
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
        self.particles.retain_mut(|m| {
            m.age += dt;
            if m.age >= m.life {
                return false;
            }
            match m.kind {
                Effect::Shock | Effect::Trace => return true,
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
                    let goal = wind * (0.38 + u * 0.45) + Vec3::Z * buoyancy + swirl * (1. - u);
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
