//! Component masses in kilograms. The brine recipe is 0.9 kg of water
//! and 0.3 kg of nonvolatile solute per litre. Volumes are additive here.
//! The immiscible fraction occupies the upper layer of a vessel.
use super::{Basin, Liquid};
use crate::Vec3;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize, PartialEq)]
pub struct Mixture {
    pub water_kg: f32,
    pub salt_kg: f32,
    pub oil_kg: f32,
}

impl Mixture {
    pub fn fresh(kg: f32) -> Self {
        Self {
            water_kg: kg,
            ..Default::default()
        }
    }

    pub fn from_volumes([oil, water, brine]: [f64; 3]) -> Self {
        Self {
            water_kg: (1000. * water + 900. * brine) as f32,
            salt_kg: (300. * brine) as f32,
            oil_kg: (Liquid::Oil.density() as f64 * oil) as f32,
        }
    }

    pub fn components(self) -> Vec3 {
        Vec3::new(self.water_kg, self.salt_kg, self.oil_kg)
    }

    pub fn mass_kg(self) -> f32 {
        self.components().element_sum()
    }

    pub fn volume_m3(self) -> f32 {
        self.water_kg * 0.001 + self.salt_kg / 3000. + self.oil_kg / Liquid::Oil.density()
    }

    pub fn name(self) -> &'static str {
        if self.oil_kg > 1e-7 && self.water_kg > 1e-7 {
            "Смесь"
        } else if self.oil_kg > 1e-7 {
            "Масло"
        } else if self.salt_kg > 1e-7 {
            "Рассол"
        } else {
            "Вода"
        }
    }

    pub fn portion(self, fraction: f32) -> Self {
        let f = fraction.clamp(0., 1.);
        Self {
            water_kg: self.water_kg * f,
            salt_kg: self.salt_kg * f,
            oil_kg: self.oil_kg * f,
        }
    }

    pub fn take(&mut self, kg: f32) -> Self {
        if !kg.is_finite() || kg <= 0. {
            return Self::default();
        }
        let m = self.mass_kg();
        if kg >= m {
            return std::mem::take(self);
        }
        let part = self.portion(kg / m);
        self.remove(part);
        part
    }

    pub fn add(&mut self, other: Self) {
        self.water_kg += other.water_kg;
        self.salt_kg += other.salt_kg;
        self.oil_kg += other.oil_kg;
    }

    pub fn remove(&mut self, other: Self) {
        self.water_kg = (self.water_kg - other.water_kg).max(0.);
        self.salt_kg = (self.salt_kg - other.salt_kg).max(0.);
        self.oil_kg = (self.oil_kg - other.oil_kg).max(0.);
    }
}

impl Basin {
    /// A finite withdrawal from an oil cap or the well-mixed aqueous phase.
    /// For immersion only the contacted phase is accessible.
    pub fn withdraw(&mut self, requested_m3: f64, point: Option<Vec3>) -> Mixture {
        if requested_m3 <= 0. || !requested_m3.is_finite() {
            return Mixture::default();
        }
        if let Some(p) = point
            && (!p.is_finite()
                || !self.contains(p.truncate())
                || p.z < self.bottom.z
                || p.z > self.surface(p.truncate()))
        {
            return Mixture::default();
        }
        let top = point.is_none_or(|p| p.z > self.interface() || self.water_volume() < 1e-12);
        let oil = if top {
            requested_m3.min(self.amounts[0])
        } else {
            0.
        };
        let lower = if point.is_some() && oil > 0. {
            0.
        } else {
            requested_m3 - oil
        };
        let ratio = (lower / self.water_volume().max(1e-15)).min(1.);
        let volumes = [oil, self.amounts[1] * ratio, self.amounts[2] * ratio];
        for (stored, taken) in self.amounts.iter_mut().zip(volumes) {
            *stored -= taken;
        }
        Mixture::from_volumes(volumes)
    }

    /// Return a parcel. A water jet can dilute the denser phase and push
    /// oil over the rim. Collect overflow only after all components arrive.
    pub fn receive(&mut self, m: Mixture) {
        if !m.components().is_finite() || m.components().min_element() < 0. || m.volume_m3() > 100.
        {
            return;
        }
        self.crystals_kg += f64::from(m.salt_kg);
        self.amounts[0] += f64::from(m.oil_kg) / f64::from(Liquid::Oil.density());
        self.amounts[1] += f64::from(m.water_kg) * 0.001;
        self.dissolve();
        self.overflow();
    }

    pub(super) fn dissolve(&mut self) {
        let soluble = self.crystals_kg.min(self.amounts[1] * (1000. / 3.));
        self.amounts[1] = (self.amounts[1] - 0.003 * soluble).max(0.);
        self.amounts[2] += soluble / 300.;
        self.crystals_kg -= soluble;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn vessel(l: Liquid) -> Basin {
        Basin::new(0, Vec3::ZERO, Vec3::splat(0.5), l, 0.5).unwrap()
    }

    #[test]
    fn evaporation_leaves_salt_and_oil_is_a_separate_fuel() {
        use crate::lab::{Environment, Patch, Substrate};
        let mut wet = Patch::new(Substrate::Cotton, 0.01);
        let mut oily = wet;
        let salt = wet.retain(Mixture::from_volumes([0., 0., 0.000002]), 19.);
        let fuel = oily.retain(Mixture::from_volumes([0.000001, 0., 0.]), 19.);
        let mut gas = 0.;
        let mut steam = 0.;
        let mut released = 0.;
        let total = oily.mass_kg();
        for i in 0..300 {
            let flux = if i < 130 { 2570. } else { 0. };
            steam += wet.step(flux, Environment::default(), 1. / 60.).vapor_kg;
            let flame = oily.step(flux, Environment::default(), 1. / 60.);
            gas += flame.oil_gas_kg;
            released += flame.gas_kg;
        }
        assert!((steam - salt.water_kg).abs() < 1e-8);
        assert!(wet.salt_kg > 0. && (wet.salt_kg - salt.salt_kg).abs() < 1e-9);
        assert!(gas > 0.0001 && (gas + oily.oil_kg - fuel.oil_kg).abs() < 1e-8);
        assert!((total - oily.mass_kg() - released).abs() < 1e-7);
        let mut b = Basin::new(0, Vec3::ZERO, Vec3::splat(0.5), Liquid::Water, 0.).unwrap();
        b.receive(wet.contents());
        assert_eq!(b.volume(), 0.);
        assert!((b.crystals_kg - f64::from(wet.salt_kg)).abs() < 1e-8);
        b.add(Liquid::Water, 0.002);
        assert!(b.crystals_kg < 1e-9 && b.aqueous_density() > 1000.);
    }

    #[test]
    fn pump_transfers_oil_then_diluted_brine_without_making_liquid() {
        let mut a = vessel(Liquid::Brine);
        let mut b = vessel(Liquid::Water);
        a.add(Liquid::Oil, 0.00035);
        a.add(Liquid::Water, 0.009);
        let total = a.mass_kg() + b.mass_kg();
        let top = a.withdraw(0.0002, None);
        assert_eq!(top.water_kg, 0.);
        assert!((top.oil_kg - 0.176).abs() < 0.00001);
        b.receive(top);
        let wet = a.withdraw(0.001, Some(Vec3::Z * 0.03));
        assert_eq!(wet.oil_kg, 0.);
        assert!(wet.salt_kg > 0.2 && wet.salt_kg < 0.3);
        b.receive(wet);
        let mut mix = a.withdraw(0.0015, None);
        assert!(mix.salt_kg > 0. && mix.oil_kg > 0.);
        while mix.mass_kg() > 0. {
            b.receive(mix.take(0.002));
        }
        assert!((a.mass_kg() + b.mass_kg() - total).abs() < 0.00003);
        assert!(a.withdraw(1., Some(Vec3::X)).mass_kg() == 0.);
    }
}
