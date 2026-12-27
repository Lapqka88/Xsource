//! Lumped surface energy, bound water and finite solid fuel. The mass
//! bookkeeping is in kg, capacity in J/K and incoming power in W. Rates
//! and areal loadings are art-directable game parameters, not fire data.
use super::Mixture;
use serde::{Deserialize, Serialize};

const WATER_CP: f32 = 4182.;
const LATENT: f32 = 2_257_000.;
const SIGMA: f32 = 5.6704e-8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Substrate {
    Cotton,
    Pine,
}

#[derive(Clone, Copy, Debug)]
pub struct Environment {
    pub air_c: f32,
    pub wind_mps: f32,
    /// Available fraction of ambient air, attenuated by immersion.
    pub ventilation: f32,
    pub humidity: f32,
}

impl Default for Environment {
    fn default() -> Self {
        Self {
            air_c: 22.,
            wind_mps: 1.4,
            ventilation: 1.,
            humidity: 0.53,
        }
    }
}

#[derive(Debug, Default, Clone, Copy, Serialize, Deserialize)]
pub struct Exhaust {
    pub vapor_kg: f32,
    pub gas_kg: f32,
    /// Portion of the gas that came from the liquid fuel.
    pub oil_gas_kg: f32,
    pub flame_w: f32,
    pub ember_w: f32,
}

/// An area of exposed material. For a log this represents a surface layer,
/// for a sheet it represents the full thickness between adjacent threads.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Patch {
    pub kind: Substrate,
    pub area_m2: f32,
    pub initial_kg: f32,
    pub fuel_kg: f32,
    pub char_kg: f32,
    pub ash_kg: f32,
    pub water_kg: f32,
    pub salt_kg: f32,
    pub oil_kg: f32,
    pub temp_c: f32,
    pub oxygen: f32,
    pub output: Exhaust,
}

fn ramp(x: f32, lo: f32, hi: f32) -> f32 {
    let a = ((x - lo) / (hi - lo)).clamp(0., 1.);
    a * a * (3. - 2. * a)
}

impl Mixture {
    fn capacity_j_k(self) -> f32 {
        self.water_kg * WATER_CP + self.salt_kg * 850. + self.oil_kg * 1930.
    }
}

impl Patch {
    pub fn new(kind: Substrate, area_m2: f32) -> Self {
        let area_m2 = if area_m2.is_finite() {
            area_m2.clamp(1e-7, 100.)
        } else {
            1e-4
        };
        let initial_kg = area_m2
            * match kind {
                Substrate::Cotton => 0.275,
                // A 4 mm active layer. A cold core also conducts away heat.
                Substrate::Pine => 2.08,
            };
        Self {
            kind,
            area_m2,
            initial_kg,
            fuel_kg: initial_kg,
            char_kg: 0.,
            ash_kg: 0.,
            water_kg: 0.,
            salt_kg: 0.,
            oil_kg: 0.,
            temp_c: 22.,
            oxygen: 1.,
            output: Exhaust::default(),
        }
    }

    pub fn mass_kg(&self) -> f32 {
        self.fuel_kg + self.char_kg + self.ash_kg + self.water_kg + self.salt_kg + self.oil_kg
    }

    pub fn capacity_j_k(&self) -> f32 {
        let cp = if self.kind == Substrate::Cotton {
            1360.
        } else {
            1580.
        };
        let solid = self.fuel_kg * cp + self.char_kg * 1090. + self.ash_kg * 890.;
        solid.max(self.initial_kg * 42.) + self.contents().capacity_j_k()
    }

    pub fn holding_kg(&self) -> f32 {
        let ratio = if self.kind == Substrate::Cotton {
            1.68
        } else {
            0.38
        };
        self.initial_kg * ratio
    }

    pub fn contents(&self) -> Mixture {
        Mixture {
            water_kg: self.water_kg,
            salt_kg: self.salt_kg,
            oil_kg: self.oil_kg,
        }
    }
    pub fn free_kg(&self) -> f32 {
        (self.holding_kg() - self.contents().mass_kg()).max(0.)
    }
    pub fn oil_fraction(&self) -> f32 {
        (self.oil_kg / self.holding_kg()).clamp(0., 1.)
    }
    pub fn saturation(&self) -> f32 {
        (self.water_kg / self.holding_kg()).min(1.)
    }
    pub fn integrity(&self) -> f32 {
        (self.fuel_kg / self.initial_kg).clamp(0., 1.)
    }

    /// Retain the admissible amount and mix enthalpy. The caller must pass
    /// rejected liquid onward rather than erasing it from the inventory.
    pub fn absorb(&mut self, kg: f32, temp_c: f32) -> f32 {
        self.retain(Mixture::fresh(kg), temp_c).water_kg
    }

    pub fn retain(&mut self, incoming: Mixture, temp_c: f32) -> Mixture {
        let v = incoming.components();
        if !v.is_finite() || v.min_element() < 0. || !temp_c.is_finite() || incoming.mass_kg() <= 0.
        {
            return Mixture::default();
        }
        let capacity = self.capacity_j_k();
        let mut available = incoming;
        let part = available.take(self.free_kg());
        let before = self.contents();
        self.water_kg += part.water_kg;
        self.salt_kg += part.salt_kg;
        self.oil_kg += part.oil_kg;
        let mut added = self.contents();
        added.remove(before);
        let heat = added.capacity_j_k();
        self.temp_c += (temp_c.clamp(-40., 100.) - self.temp_c) * (heat / (capacity + heat));
        added
    }

    /// Salt follows the solvent until the pore starts to crystallize.
    /// Oil has a slower independent flux; dry residue is not transferred.
    pub fn wick_into(&mut self, dest: &mut Self, water: f32, oil: f32) -> f32 {
        let water = water.clamp(0., self.water_kg);
        let salt = water * (self.salt_kg / self.water_kg.max(1e-12)).min(1. / 3.);
        let moved = dest.retain(
            Mixture {
                water_kg: water,
                salt_kg: salt,
                oil_kg: oil.clamp(0., self.oil_kg),
            },
            self.temp_c,
        );
        self.water_kg = (self.water_kg - moved.water_kg).max(0.);
        self.salt_kg = (self.salt_kg - moved.salt_kg).max(0.);
        self.oil_kg = (self.oil_kg - moved.oil_kg).max(0.);
        moved.mass_kg()
    }

    /// Same power at both ends of a conductive link, capped at equilibrium.
    pub fn exchange_w(&self, other: &Self, conductance: f32, dt: f32) -> f32 {
        let reduced = (1. / self.capacity_j_k() + 1. / other.capacity_j_k()).recip();
        (other.temp_c - self.temp_c) * conductance.max(0.).min(0.2 * reduced / dt.max(1e-5))
    }

    /// One solver substep. Moisture first absorbs sensible heat, then latent
    /// heat. Pyrolysis converts virgin fuel into gas and a char residue.
    /// The ember reaction consumes the latter on a longer time scale.
    pub fn step(&mut self, incoming_w: f32, air: Environment, dt: f32) -> Exhaust {
        self.output = Exhaust::default();
        if !(dt > 0.
            && dt.is_finite()
            && incoming_w.is_finite()
            && air.air_c.is_finite()
            && air.wind_mps.is_finite()
            && air.ventilation.is_finite()
            && air.humidity.is_finite())
        {
            return self.output;
        }
        let dt = dt.min(0.05);
        let wood = self.kind == Substrate::Pine;
        let area = self.area_m2;
        let wind = air.wind_mps.abs().min(35.);
        let supply = air.ventilation.clamp(0., 1.);
        let humid = air.humidity.clamp(0., 1.);
        let ambient = air.air_c.clamp(-40., 900.);
        let recovery = (3.4 + wind * 1.1) * dt;
        self.oxygen = ((self.oxygen + supply * recovery) / (1. + recovery)).min(supply);
        let t = self.temp_c;
        let radiation = 0.86 * SIGMA * ((t + 273.15).powi(4) - (ambient + 273.15).powi(4));
        let convection = (t - ambient) * (9. + 5.7 * wind.sqrt() + if wood { 13. } else { 0. });
        let mut energy = (incoming_w - (convection + radiation) * area) * dt;

        let mut out = Exhaust::default();
        let cp = self.capacity_j_k();
        if self.water_kg > 0. {
            let below_boiling = (100. - t) * cp;
            let excess = (energy - below_boiling).max(0.);
            let breeze = (1. - humid) * (1. + wind * 0.68) * (0.00042 + 0.0027 * ramp(t, 28., 98.));
            // Away from boiling, the surface may cool below ambient.
            let cool = ((t - ambient + 7.) * cp + energy).max(0.) / LATENT;
            let evaporated = (excess / LATENT)
                .max((breeze * dt * area).min(cool))
                .min(self.water_kg);
            self.water_kg -= evaporated;
            out.vapor_kg = evaporated;
            energy -= evaporated * LATENT;
        }
        // Vapor leaves at the boiling point. Only the remaining solid is
        // further heated when all bound water has evaporated.
        let boiling = (100. - t) * cp;
        self.temp_c = if t < 100. && energy > boiling && out.vapor_kg > 0. {
            100. + (energy - boiling) / self.capacity_j_k()
        } else {
            t + energy / cp
        };
        if self.temp_c > 215. && self.water_kg < self.holding_kg() * 0.001 {
            let heat = self.temp_c;
            let fraction = self.integrity();
            let activation = if wood {
                ramp(heat, 247., 420.)
            } else {
                ramp(heat, 236., 353.)
            };
            let seal = if wood { 0.35 + 0.65 * fraction } else { 1. };
            let rate = if wood { 0.036 } else { 0.64 };
            let pyrol =
                (rate * activation * seal * (0.11 + 0.89 * self.oxygen) * dt * self.initial_kg)
                    .min(self.fuel_kg);
            let residue = if wood { 0.264 } else { 0.12 };
            let ignition = if wood {
                ramp(heat, 321., 398.)
            } else {
                ramp(heat, 289., 341.)
            };
            let gas = pyrol * (1. - residue);
            let glowing = (self.initial_kg
                * if wood { 0.008 } else { 0.029 }
                * dt
                * ramp(heat, 292., 492.)
                * self.oxygen)
                .min(self.char_kg);
            let oxidized = gas * ignition * ramp(self.oxygen, 0.06, 0.33);
            self.fuel_kg -= pyrol;
            self.char_kg += pyrol * residue - glowing;
            self.ash_kg += 0.079 * glowing;
            out.gas_kg = gas + glowing * 0.921;
            out.flame_w = oxidized * 16_200_000. / dt;
            out.ember_w = glowing * 27_800_000. / dt;
            let local = (out.flame_w * if wood { 0.145 } else { 0.112 } + out.ember_w * 0.29) * dt
                - pyrol * 380_000.;
            self.temp_c += local / self.capacity_j_k();
            self.oxygen = (self.oxygen - (oxidized + glowing) * 8.4 / area).max(0.);
        }
        // The liquid coating is a separate, finite fuel inventory. It cannot
        // produce flame without oxygen or while the solvent is boiling off.
        if self.oil_kg > 0. && self.temp_c > 214. && self.water_kg < self.holding_kg() * 0.001 {
            let rate = 0.081 * ramp(self.temp_c, 214., 344.) * self.oxygen;
            let oil = (area * rate * dt).min(self.oil_kg);
            self.oil_kg -= oil;
            out.gas_kg += oil;
            out.oil_gas_kg = oil;
            let heat = oil * 34_000_000.;
            out.flame_w += heat / dt;
            self.temp_c += heat * 0.095 / self.capacity_j_k();
            self.oxygen = (self.oxygen - oil * 9.7 / area).max(0.);
        }
        self.temp_c = self.temp_c.clamp(-50., 1180.);
        self.output = out;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const DT: f32 = 1. / 60.;
    fn heat(cell: &mut Patch, flux: f32, ticks: usize) -> f32 {
        (0..ticks)
            .map(|_| {
                cell.step(flux * cell.area_m2, Environment::default(), DT)
                    .flame_w
            })
            .fold(0., f32::max)
    }

    #[test]
    fn wet_fibres_absorb_the_same_pulse_without_a_flame() {
        let mut dry = Patch::new(Substrate::Cotton, 0.0025);
        let mut wet = dry;
        wet.absorb(1., 22.);
        let flame = heat(&mut dry, 229000., 40);
        let steam = heat(&mut wet, 229000., 40);
        eprintln!(
            "dry={:.2} C {:.2} W wet={:.2} C {:.2} W water={:.4} g",
            dry.temp_c,
            flame,
            wet.temp_c,
            steam,
            wet.water_kg * 1e3
        );
        assert!(flame > 100. && dry.integrity() < 0.99);
        assert!(heat(&mut dry, 0., 30) > 100.);
        assert_eq!(steam, 0.);
        assert_eq!(wet.integrity(), 1.);
        assert!(wet.temp_c <= 100.001 && wet.water_kg > 0.);
        assert!(heat(&mut wet, 229000., 380) > 100.);
    }

    #[test]
    fn finite_wood_fuel_leaves_char_and_ash_with_a_closed_mass_budget() {
        let mut wood = Patch::new(Substrate::Pine, 0.004);
        let mut gas = 0_f64;
        let mut energy = 0_f64;
        let mut red = false;
        for i in 0..5400 {
            let flux = if i < 200 { 590_000. } else { 0. };
            let out = wood.step(flux * wood.area_m2, Environment::default(), DT);
            gas += out.gas_kg as f64;
            energy += f64::from((out.flame_w + out.ember_w) * DT);
            if i == 220 {
                eprintln!("wood={:.2} C at 3.68 s {:.1} W", wood.temp_c, out.flame_w);
                assert!(out.flame_w > 100.);
            }
            red |= out.ember_w > 1. && out.flame_w < 0.01;
            assert!(wood.temp_c.is_finite() && wood.char_kg >= 0. && wood.fuel_kg >= 0.);
        }
        eprintln!(
            "wood remaining={:.4} char={:.6} kg ash={:.6} kg emitted={gas:.6} kg",
            wood.integrity(),
            wood.char_kg,
            wood.ash_kg
        );
        assert!(red && wood.integrity() < 0.01 && wood.ash_kg > 0.);
        assert!(energy < f64::from(wood.initial_kg) * 20_000_000.);
        assert!((gas + f64::from(wood.mass_kg() - wood.initial_kg)).abs() < 2e-6);
    }

    #[test]
    fn water_and_excluding_air_both_extinguish_but_only_water_removes_heat() {
        let mut cloth = Patch::new(Substrate::Cotton, 0.002);
        heat(&mut cloth, 235000., 46);
        assert!(cloth.output.flame_w > 50.);
        let mut covered = cloth;
        let blocked = Environment {
            ventilation: 0.,
            ..Default::default()
        };
        covered.step(0., blocked, DT);
        assert_eq!(covered.output.flame_w, 0.);
        let held = cloth.absorb(0.03, 20.);
        cloth.step(0., Environment::default(), DT);
        assert!(cloth.temp_c < covered.temp_c && cloth.output.flame_w == 0.);
        assert!(cloth.output.vapor_kg > 0.);
        assert!((held - cloth.water_kg - cloth.output.vapor_kg).abs() < 1e-8);
        assert_eq!(heat(&mut cloth, 0., 120), 0.);
    }

    #[test]
    fn conductive_exchange_is_antisymmetric_even_with_unequal_capacities() {
        let mut a = Patch::new(Substrate::Cotton, 0.004);
        let b = Patch::new(Substrate::Pine, 0.03);
        a.temp_c = 128.;
        let flux = a.exchange_w(&b, 1e7, DT);
        assert!(flux < 0.);
        assert_eq!(flux, -b.exchange_w(&a, 1e7, DT));
        assert!(a.temp_c + DT * flux / a.capacity_j_k() > b.temp_c - DT * flux / b.capacity_j_k());
    }
}
