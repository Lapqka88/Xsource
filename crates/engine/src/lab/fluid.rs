//! Finite vessels with an immiscible surface layer, a mixed aqueous
//! layer and damped sloshing modes. Stored amounts are cubic metres.
//! A floating object displaces volume iteratively at each hydrostatic step.
use crate::{Vec2, Vec3};
use serde::{Deserialize, Serialize};
use std::f32::consts::PI;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[repr(usize)]
pub enum Liquid {
    Oil,
    #[default]
    Water,
    Brine,
}

impl Liquid {
    pub const ALL: [Self; 3] = [Self::Oil, Self::Water, Self::Brine];
    pub fn name(self) -> &'static str {
        match self {
            Self::Oil => "Масло",
            Self::Water => "Вода",
            Self::Brine => "Рассол",
        }
    }
    pub fn density(self) -> f32 {
        match self {
            Self::Oil => 880.,
            Self::Water => 1000.,
            Self::Brine => 1200.,
        }
    }
    pub fn viscosity(self) -> f32 {
        match self {
            Self::Oil => 0.072,
            Self::Water => 0.001,
            Self::Brine => 0.0024,
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            Self::Oil => "oil",
            Self::Water => "water",
            Self::Brine => "brine",
        }
    }
}

impl std::str::FromStr for Liquid {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|k| k.key() == s)
            .ok_or_else(|| "Укажите oil, water или brine".to_owned())
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Mode {
    pub amplitude: f32,
    pub velocity: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Basin {
    pub entity: usize,
    /// Centre of the floor, interior dimensions along X/Y and rim height.
    pub bottom: Vec3,
    pub size: Vec3,
    pub amounts: [f64; 3],
    pub crystals_kg: f64,
    pub spill: [f64; 3],
    pub modes: [Mode; 5],
    pub displaced_m3: f32,
    pub displaced_aqueous_m3: f32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct FloatSample {
    pub fraction: f32,
    pub aqueous_fraction: f32,
    pub density: f32,
    pub viscosity: f32,
    pub buoyancy_n: f32,
    pub drag_n: Vec3,
}

impl Basin {
    pub fn new(entity: usize, bottom: Vec3, size: Vec3, liquid: Liquid, fill: f32) -> Option<Self> {
        if !bottom.is_finite()
            || !size.is_finite()
            || size.min_element() <= 0.04
            || size.max_element() > 4.
            || !fill.is_finite()
        {
            return None;
        }
        let mut b = Self {
            entity,
            bottom,
            size,
            amounts: [0.; 3],
            crystals_kg: 0.,
            spill: [0.; 3],
            modes: [Mode::default(); 5],
            displaced_m3: 0.,
            displaced_aqueous_m3: 0.,
        };
        b.amounts[liquid as usize] = f64::from(size.element_product() * fill.clamp(0., 1.));
        Some(b)
    }
    pub fn contains(&self, p: Vec2) -> bool {
        (p - self.bottom.truncate())
            .abs()
            .cmplt(self.size.truncate() * 0.5)
            .all()
    }
    pub fn area(&self) -> f32 {
        self.size.x * self.size.y
    }
    pub fn volume(&self) -> f64 {
        self.amounts.iter().sum()
    }
    pub fn water_volume(&self) -> f64 {
        self.amounts[1] + self.amounts[2]
    }
    pub fn mass_kg(&self) -> f64 {
        self.crystals_kg
            + Liquid::ALL
                .into_iter()
                .map(|l| self.amounts[l as usize] * f64::from(l.density()))
                .sum::<f64>()
    }
    pub fn aqueous_density(&self) -> f32 {
        1000. + 200. * (self.amounts[2] / self.water_volume().max(1e-10)) as f32
    }
    pub fn level(&self) -> f32 {
        self.bottom.z + ((self.volume() as f32 + self.displaced_m3) / self.area()).min(self.size.z)
    }
    pub fn interface(&self) -> f32 {
        self.bottom.z
            + ((self.water_volume() as f32 + self.displaced_aqueous_m3) / self.area())
                .min(self.size.z)
    }
    pub fn surface(&self, p: Vec2) -> f32 {
        let q = (p - self.bottom.truncate()) / self.size.truncate() + 0.5;
        let x = (PI * q.x).cos();
        let y = (PI * q.y).cos();
        let waves = [x, y, 2. * x * x - 1., 2. * y * y - 1., x * y];
        let displacement: f32 = self
            .modes
            .iter()
            .zip(waves)
            .map(|(m, shape)| m.amplitude * shape)
            .sum();
        (self.level() + displacement).clamp(self.bottom.z, self.bottom.z + self.size.z)
    }
    pub fn add(&mut self, phase: Liquid, m3: f64) {
        if m3 > 0. && m3.is_finite() {
            self.amounts[phase as usize] += m3.min(100.);
            self.dissolve();
            self.overflow();
        }
    }

    pub(super) fn overflow(&mut self) {
        let room = f64::from((self.size.element_product() - self.displaced_m3).max(0.));
        let excess = (self.volume() - room).max(0.);
        if excess == 0. {
            return;
        }
        let oil = excess.min(self.amounts[0]);
        let ratio = ((excess - oil) / self.water_volume().max(1e-12)).min(1.);
        for (i, v) in [oil, self.amounts[1] * ratio, self.amounts[2] * ratio]
            .into_iter()
            .enumerate()
        {
            self.amounts[i] -= v;
            self.spill[i] += v;
        }
    }

    /// Submerged fraction of an ellipsoid intersecting a horizontal plane.
    pub fn sample(&self, center: Vec3, radii: Vec3, volume: f32, velocity: Vec3) -> FloatSample {
        if !self.contains(center.truncate())
            || volume <= 0.
            || self.volume() <= 1e-10
            || center.z + radii.z < self.bottom.z
        {
            return FloatSample::default();
        }
        let fraction = |z: f32| {
            let h = (0.5 + 0.5 * (z - center.z) / radii.z.max(0.001)).clamp(0., 1.);
            h * h * (3. - 2. * h)
        };
        let surface = self.surface(center.truncate());
        let total = fraction(surface);
        if total <= 0. {
            return FloatSample::default();
        }
        let lower = if self.water_volume() < 1e-10 {
            0.
        } else if self.amounts[0] < 1e-10 {
            total
        } else {
            fraction(self.interface() + 0.33 * (surface - self.level())).min(total)
        };
        let ratio = lower / total;
        let brine = (self.amounts[2] / self.water_volume().max(1e-12)) as f32;
        let density = Liquid::Oil.density() * (1. - ratio) + self.aqueous_density() * ratio;
        let viscosity = Liquid::Oil.viscosity() * (1. - ratio) + (0.001 + 0.0014 * brine) * ratio;
        let cross = Vec3::new(radii.y * radii.z, radii.x * radii.z, radii.x * radii.y);
        let area = PI * (cross * velocity.normalize_or_zero()).length();
        // Vertical motion of the waterline radiates surface waves even
        // near zero velocity. Use the actual cross section at the cut.
        let z = ((surface - center.z) / radii.z.max(0.001)).clamp(-1., 1.);
        let cut = PI * radii.x * radii.y * (1. - z * z);
        let radiation = density * cut * (9.81 * radii.z).sqrt() * 0.43;
        let drag = 0.5 * density * 0.68 * area * velocity.length()
            + 6. * PI * viscosity * radii.max_element();
        FloatSample {
            fraction: total,
            aqueous_fraction: lower,
            density,
            viscosity,
            buoyancy_n: 9.81 * density * volume * total,
            drag_n: -velocity * drag * total.powf(0.68) - Vec3::Z * velocity.z * radiation,
        }
    }

    /// Momentum of entering material excites the zero-mean surface modes.
    pub fn excite(&mut self, p: Vec2, impulse: Vec3) {
        if !self.contains(p) || !impulse.is_finite() {
            return;
        }
        let q = (p - self.bottom.truncate()) / self.size.truncate() + 0.5;
        let x = (PI * q.x).cos();
        let y = (PI * q.y).cos();
        let kick = impulse / (self.mass_kg() as f32).max(0.3);
        for (m, j) in self.modes.iter_mut().zip([
            x * kick.z - kick.x,
            y * kick.z - kick.y,
            (2. * x * x - 1.) * kick.z,
            (2. * y * y - 1.) * kick.z,
            x * y * kick.z,
        ]) {
            m.velocity = (m.velocity + j * 2.7).clamp(-0.45, 0.45);
        }
    }
    pub fn step(&mut self, displaced: f32, aqueous: f32, dt: f32) {
        if !displaced.is_finite() || !aqueous.is_finite() || !dt.is_finite() || dt <= 0. {
            return;
        }
        let dt = dt.min(0.03334);
        self.displaced_m3 = displaced.clamp(0., self.size.element_product() * 0.82);
        self.displaced_aqueous_m3 = aqueous.clamp(0., self.displaced_m3);
        self.overflow();
        let h = (self.level() - self.bottom.z).max(0.01);
        let k = Vec2::splat(PI) / self.size.truncate();
        let damping = 1.6 + 3.4 * (self.amounts[0] / self.volume().max(1e-9)) as f32;
        for (m, k) in self
            .modes
            .iter_mut()
            .zip([k.x, k.y, k.x * 2., k.y * 2., k.length()])
        {
            let w2 = 9.81 * k * (k * h).tanh();
            m.velocity = (m.velocity - dt * w2 * m.amplitude) / (1. + damping * dt);
            m.amplitude = (m.amplitude + dt * m.velocity).clamp(-0.032, 0.032);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn vessel(l: Liquid) -> Basin {
        Basin::new(0, Vec3::ZERO, Vec3::new(0.46, 0.42, 0.34), l, 0.69).unwrap()
    }
    #[test]
    fn one_probe_sinks_in_oil_and_floats_at_two_distinct_levels() {
        let r = 0.072_f32;
        let radius = Vec3::splat(r);
        let v = 4. * PI * r.powi(3) / 3.;
        let kg = v * 950.;
        for phase in Liquid::ALL {
            let mut tank = vessel(phase);
            let mut z = 0.24;
            let mut speed = 0.;
            for _ in 0..960 {
                let b = tank.sample(Vec3::Z * z, radius, v, Vec3::Z * speed);
                speed += (b.buoyancy_n + b.drag_n.z - 9.81 * kg) / (kg * 120.);
                z += speed / 120.;
                if z < r {
                    z = r;
                    speed = 0.;
                }
                tank.step(b.fraction * v, b.aqueous_fraction * v, 1. / 120.);
            }
            let b = tank.sample(Vec3::Z * z, radius, v, Vec3::ZERO);
            eprintln!(
                "{phase:?} z={z:.4} m volume fraction={:.4} speed={speed:.5}",
                b.fraction
            );
            assert!(speed.abs() < 0.02);
            if phase == Liquid::Oil {
                assert_eq!(z, r);
            } else {
                assert!((b.fraction - 950. / phase.density()).abs() < 0.009);
            }
        }
    }

    #[test]
    fn brine_dilutes_below_oil_and_overflow_removes_the_upper_phase_first() {
        let mut tank = vessel(Liquid::Water);
        let initial = tank.volume();
        tank.add(Liquid::Brine, 0.01);
        tank.add(Liquid::Oil, 0.015);
        assert!(tank.amounts[0] > 0. && tank.spill[0] > 0.);
        assert_eq!(tank.spill[1] + tank.spill[2], 0.);
        assert!(tank.aqueous_density() > 1000. && tank.aqueous_density() < 1200.);
        let z = (tank.level() + tank.interface()) * 0.5;
        assert_eq!(
            tank.sample(Vec3::Z * z, Vec3::splat(0.008), 0.000002, Vec3::ZERO)
                .density,
            880.
        );
        tank.excite(Vec2::new(0.12, 0.), Vec3::NEG_Z);
        for _ in 0..180 {
            tank.step(0.014, 0.011, 1. / 60.);
        }
        assert!((tank.volume() + tank.spill.iter().sum::<f64>() - initial - 0.025).abs() < 1e-9);
        assert!(tank.modes.iter().all(|m| m.amplitude.abs() < 0.002));
    }
}
