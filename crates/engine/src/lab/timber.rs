//! Periodic cylindrical surface grid in the object's local coordinate frame.
//! The grain runs along +X. Heat travels faster along it than around the bark.
use super::{Environment, Exhaust, Mixture, Patch, Substrate};
use crate::{Quat, Vec3};
use serde::{Deserialize, Serialize};
pub const SECTORS: usize = 10;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Timber {
    pub entity: usize,
    pub half: Vec3,
    pub rings: usize,
    pub skin: Vec<Patch>,
    pub heat: Vec<f32>,
    pub gas_kg: f64,
    pub oil_gas_kg: f64,
    pub vapor_kg: f64,
    pub center: Vec3,
    pub rotation: Quat,
    pub mass_at_start: f32,
    offsets: Vec<Vec3>,
}

impl Timber {
    pub fn new(entity: usize, half: Vec3, center: Vec3, rotation: Quat) -> Option<Self> {
        if !half.is_finite()
            || half.min_element() <= 0.
            || half.max_element() > 8.
            || !center.is_finite()
            || !rotation.is_normalized()
        {
            return None;
        }
        let rings = ((2. * half.x / 0.055).ceil() as usize).clamp(3, 56);
        let mut offsets = Vec::with_capacity(rings * SECTORS);
        let mut skin = Vec::with_capacity(rings * SECTORS);
        let spacing = 2. * half.x / rings as f32;
        for i in 0..rings {
            let x = (i as f32 + 0.5) * spacing - half.x;
            for j in 0..SECTORS {
                let angle = std::f32::consts::TAU * j as f32 / SECTORS as f32;
                let (s, c) = angle.sin_cos();
                let delta = Vec3::new(x, c * half.y, s * half.z);
                offsets.push(delta);
                let arc = std::f32::consts::TAU / SECTORS as f32 * (s * half.y).hypot(c * half.z);
                skin.push(Patch::new(Substrate::Pine, spacing * arc));
            }
        }
        let heat = vec![0.; skin.len()];
        Some(Self {
            entity,
            half,
            rings,
            skin,
            heat,
            gas_kg: 0.,
            oil_gas_kg: 0.,
            vapor_kg: 0.,
            center,
            rotation,
            mass_at_start: 0.,
            offsets,
        })
    }

    pub fn point(&self, i: usize) -> Vec3 {
        self.center + self.rotation * self.offsets[i]
    }
    pub fn water_kg(&self) -> f64 {
        self.skin.iter().map(|p| f64::from(p.water_kg)).sum()
    }
    pub fn surface_fraction(&self) -> f32 {
        let remaining: f32 = self.skin.iter().map(|p| p.fuel_kg).sum();
        let initial: f32 = self.skin.iter().map(|p| p.initial_kg).sum();
        remaining / initial
    }
    pub fn soak(&mut self, p: Vec3, r: f32, kg: f32, temp: f32) -> f32 {
        self.wet(p, r, Mixture::fresh(kg), temp).water_kg
    }
    pub fn wet(&mut self, p: Vec3, r: f32, liquid: Mixture, temp: f32) -> Mixture {
        if !p.is_finite() || !r.is_finite() || r <= 0. {
            return Mixture::default();
        }
        let local = self.rotation.inverse() * (p - self.center);
        let weight = |&at: &Vec3| (1. - at.distance_squared(local) / (r * r)).max(0.);
        let sum: f32 = self.offsets.iter().map(weight).sum();
        let mut total = Mixture::default();
        if sum <= 0. {
            return total;
        }
        for (c, at) in self.skin.iter_mut().zip(&self.offsets) {
            let w = weight(at);
            if w > 0. {
                total.add(c.retain(liquid.portion(w / sum), temp));
            }
        }
        total
    }

    pub fn added_mass_kg(&self) -> f64 {
        // Fuel from the coating belongs to the added mass. Its exhaust
        // must not be subtracted a second time from the dry cylinder.
        self.skin
            .iter()
            .map(|p| f64::from(p.contents().mass_kg()))
            .sum::<f64>()
            - (self.gas_kg - self.oil_gas_kg)
    }

    fn link(&mut self, i: usize, j: usize, along: bool, dt: f32, up: Vec3) {
        let a = &self.skin[i];
        let b = &self.skin[j];
        let conductance = if along { 0.146 } else { 0.063 };
        let flux = a.exchange_w(b, conductance, dt);
        let rise = up.dot((self.offsets[j] - self.offsets[i]).normalize_or_zero());
        let release = |c: &Patch| c.output.flame_w + c.output.ember_w * 0.19;
        // Hot gases rising up the side of a log preheat the upper sectors.
        let spread = if along { 0.111 } else { 0.082 };
        self.heat[i] += flux + (spread - 0.058 * rise) * release(b);
        self.heat[j] += -flux + (spread + 0.058 * rise) * release(a);
    }

    pub fn exchange(
        &mut self,
        air: Environment,
        wind: Vec3,
        dt: f32,
        submerged: impl Fn(Vec3) -> bool,
    ) -> Exhaust {
        let up = self.rotation.inverse() * (Vec3::Z + wind * 0.21).normalize_or_zero();
        for i in 0..self.skin.len() {
            let j = if (i + 1).is_multiple_of(SECTORS) {
                i + 1 - SECTORS
            } else {
                i + 1
            };
            self.link(i, j, false, dt, up);
            if i + SECTORS < self.skin.len() {
                self.link(i, i + SECTORS, true, dt, up);
            }
        }
        let mut output = Exhaust::default();
        for i in 0..self.skin.len() {
            let mut env = air;
            let source = std::mem::take(&mut self.heat[i]);
            let drowned = submerged(self.point(i));
            let patch = &mut self.skin[i];
            let flux = if drowned {
                env.ventilation = 0.;
                env.humidity = 1.;
                source - (patch.temp_c - 18.) * patch.area_m2 * 1710.
            } else {
                source
            };
            let out = patch.step(flux, env, dt);
            output.vapor_kg += out.vapor_kg;
            output.gas_kg += out.gas_kg;
            output.oil_gas_kg += out.oil_gas_kg;
            output.flame_w += out.flame_w;
            output.ember_w += out.ember_w;
        }
        self.gas_kg += f64::from(output.gas_kg);
        self.oil_gas_kg += f64::from(output.oil_gas_kg);
        self.vapor_kg += f64::from(output.vapor_kg);
        output
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hot_bark_moves_with_the_log_and_water_cools_only_the_exposed_face() {
        let mut log =
            Timber::new(0, Vec3::new(0.35, 0.062, 0.062), Vec3::Z, Quat::IDENTITY).unwrap();
        let index = log.rings / 2 * SECTORS;
        for i in 0..212 {
            if i < 190 {
                log.heat[index] = log.skin[index].area_m2 * 610_000.;
            }
            log.exchange(Environment::default(), Vec3::ZERO, 1. / 60., |_| false);
        }
        assert!(log.skin[index].output.flame_w > 1.);
        assert!(log.skin[index + SECTORS].temp_c > log.skin[0].temp_c + 12.);
        let old = log.point(index);
        log.rotation = Quat::from_rotation_x(std::f32::consts::PI);
        let p = log.point(index);
        assert!(p.y < 0. && old.y > 0.);
        let water = log.soak(p, 0.078, 0.25, 18.);
        log.exchange(Environment::default(), Vec3::ZERO, 1. / 60., |x| x.y < 0.);
        assert_eq!(log.skin[index].output.flame_w, 0.);
        assert!(log.skin[index].temp_c < 261.);
        assert_eq!(log.skin[index + SECTORS / 2].water_kg, 0.);
        assert!((log.water_kg() + log.vapor_kg - f64::from(water)).abs() < 1e-7);
    }
}
