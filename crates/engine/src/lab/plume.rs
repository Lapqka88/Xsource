//! Bounded Lagrangian plume for flame, vapour, smoke and hot particles.
//! The material budget lives on the surface. Optical parcel weights are
//! only a sampling of the measured mass and heat release of each patch.
use super::Exhaust;
use crate::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

pub const MAX_PARCELS: usize = 4096;
pub const MAX_CINDERS: usize = 768;

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Parcel {
    pub p: Vec3,
    pub v: Vec3,
    pub age: f32,
    pub radius: f32,
    pub kelvin: f32,
    pub vapor: f32,
    pub soot: f32,
    pub power: f32,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Cinder {
    pub p: Vec3,
    pub v: Vec3,
    pub life: f32,
    pub heat: f32,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Hotspot {
    pub p: Vec3,
    pub owner: usize,
    pub watts: f32,
    pub red: f32,
}
impl Hotspot {
    pub fn irradiance(&self, p: Vec3, rise: Vec3) -> f32 {
        let d = p - self.p;
        let r2 = d.length_squared();
        if r2 > 1.8 || r2 < 1e-8 {
            return 0.;
        }
        let up = d.dot(rise);
        let lateral = (r2 - up * up).max(0.);
        let plume = if up > 0. {
            (-lateral / (0.005 + 0.093 * up * up)).exp() * (-2.51 * up).exp()
        } else {
            0.
        };
        self.watts * (0.016 + 0.133 * plume) / (r2 + 0.0061)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Plume {
    pub gas: Vec<Parcel>,
    pub sparks: Vec<Cinder>,
    pub sources: Vec<Hotspot>,
    seed: u32,
    clock: f32,
}

fn random(seed: &mut u32) -> f32 {
    *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
    (*seed >> 8) as f32 * (1. / 16777216.)
}
impl Default for Plume {
    fn default() -> Self {
        Self {
            gas: Vec::new(),
            sparks: Vec::new(),
            sources: Vec::new(),
            seed: 0x42bc755,
            clock: 0.,
        }
    }
}

impl Plume {
    pub fn advance(&mut self, dt: f32, wind: Vec3, surface: impl Fn(Vec2) -> f32) {
        self.clock += dt;
        let clock = self.clock;
        self.sources.clear();
        self.gas.retain_mut(|a| {
            a.age += dt;
            let heat = ((a.kelvin - 295.) / 1300.).clamp(0., 1.35);
            let u = a.p * 5.7 + Vec3::new(clock * 1.65, -clock * 2.7, -clock * 6.2);
            let eddy = Vec3::new(
                (u.y + u.z).sin() + (u.z * 2.17 - u.y).cos() * 0.43,
                (u.x - u.z).sin() + (u.x * 0.7 + u.z * 1.3).sin() * 0.48,
                (u.x - u.y).cos(),
            );
            let buoyancy = Vec3::Z * (9.81 * (1. - 295. / a.kelvin.max(295.)));
            let slip = wind * 0.69 - a.v;
            a.v += (buoyancy + slip * (1.17 + slip.length() * 0.51) + eddy * (1.38 + heat * 2.57))
                * dt;
            a.p += a.v * dt;
            a.radius = (a.radius + dt * (0.060 + 0.084 * heat)).min(0.61);
            a.kelvin = 295. + (a.kelvin - 295.) / (1. + dt * (2.63 + wind.length() * 0.27));
            a.soot /= 1. + dt * 0.61;
            a.vapor /= 1. + dt * 1.55;
            a.power /= 1. + dt * 2.95;
            a.age < 3.2
                && a.p.is_finite()
                && a.p.z > surface(a.p.truncate()) - 0.03
                && (a.soot + a.vapor > 0.007 || a.kelvin > 540.)
        });
        self.sparks.retain_mut(|a| {
            a.life -= dt;
            a.v += (wind * 0.54 - a.v) * (dt * 1.77) - Vec3::Z * dt * 5.77;
            a.p += a.v * dt;
            a.heat /= 1. + dt * 1.33;
            a.life > 0. && a.p.z > surface(a.p.truncate())
        });
    }

    pub fn strike(&mut self, point: Vec3, axis: Vec3, speed: f32, count: usize) {
        for _ in 0..count.min(MAX_CINDERS.saturating_sub(self.sparks.len())) {
            let a = random(&mut self.seed) * std::f32::consts::TAU;
            let tilt = random(&mut self.seed) * 1.76 - 0.88;
            let ray = Vec2::from_angle(a).extend(tilt);
            let v = (axis + ray * 0.94).normalize_or_zero()
                * (speed * (0.29 + 0.72 * random(&mut self.seed)));
            self.sparks.push(Cinder {
                p: point,
                v,
                life: 0.12 + 0.93 * random(&mut self.seed),
                heat: 0.48 + 0.52 * random(&mut self.seed),
            });
        }
    }

    pub fn release(&mut self, owner: usize, p: Vec3, normal: Vec3, out: Exhaust, dt: f32) {
        let watts = out.flame_w + out.ember_w * 0.47;
        let red = out.ember_w * 0.47;
        if watts > 1. {
            if let Some(h) = self
                .sources
                .iter_mut()
                .rev()
                .take(16)
                .find(|h| h.owner == owner && h.p.distance_squared(p) < 0.107_f32.powi(2))
            {
                h.watts += watts;
                h.p += (p - h.p) * (watts / h.watts);
                h.red += red;
            } else if self.sources.len() < 512 {
                self.sources.push(Hotspot {
                    owner,
                    p,
                    watts,
                    red,
                });
            }
            if random(&mut self.seed) < dt * watts * 0.00028 {
                self.strike(p, normal * 0.34 + Vec3::Z, 2.4, 1);
            }
        }
        let steam = out.vapor_kg / dt;
        let emission = out.gas_kg / dt;
        let strength = out.flame_w / 3700. + steam * 92. + emission * 364.;
        let chance = (dt * strength * 31.).min(1.);
        if self.gas.len() >= MAX_PARCELS || chance < 0.0004 || random(&mut self.seed) > chance {
            return;
        }
        let jitter = Vec3::new(
            random(&mut self.seed) - 0.5,
            random(&mut self.seed) - 0.5,
            random(&mut self.seed),
        );
        let hot = (out.flame_w / (310. + out.flame_w)).sqrt();
        let weight = (dt * 60. / chance.max(0.01)).min(45.);
        self.gas.push(Parcel {
            p: p + jitter * 0.047 + normal * 0.007,
            v: jitter * 0.51 + normal * 0.095 + Vec3::Z * (0.23 + 0.52 * hot),
            age: 0.,
            radius: 0.042 + random(&mut self.seed) * 0.024,
            kelvin: 390. + hot * 1600.,
            vapor: (steam * 31. * weight).min(1.7),
            soot: (emission * 354. * weight).min(2.4),
            power: (out.flame_w * weight / 4500.).min(3.1),
        });
    }
}
