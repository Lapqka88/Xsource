//! Finite solute and surface-film reservoirs coupled to the HLL mass flux.
//! Depth is water-equivalent. The passive fractions do not raise a separate
//! free surface. A film can still flow over the sand after infiltration.
use super::{AREA, DX, EXTENT, Ground, H, Sea, W, WaterSample};
use crate::{Vec2, Vec3, lab::Mixture};

fn index(p: Vec2) -> usize {
    let v = ((p + EXTENT) / DX).round().as_uvec2();
    (v.y as usize).min(H - 1) * W + (v.x as usize).min(W - 1)
}

impl WaterSample {
    pub fn density_kg_m3(&self) -> f32 {
        let c = (self.residue.x / self.depth.max(1e-5)).min(1000. / 3.);
        (1000. + c) / (1. + c / 3000.)
    }
}

impl Sea {
    pub fn withdraw_surface(&mut self, p: Vec2, kg: f32) -> Mixture {
        if !Ground::contains(p) {
            return Mixture::default();
        }
        self.withdraw(p.extend(self.cells[index(p)].level()), kg)
    }

    pub fn residue_at(&self, p: Vec2) -> Vec2 {
        if Ground::contains(p) {
            self.cells[index(p)].residue
        } else {
            Vec2::ZERO
        }
    }
    pub fn visible_residue_at(&self, i: usize) -> f32 {
        // One signed display channel. If oil covers the salt, only the upper
        // film is visible. The solver retains both inventories independently.
        let c = self.cells[i];
        let coat = (c.residue.y * 6.).min(1.);
        if coat > 0.001 {
            coat
        } else {
            -((c.residue.x - c.depth * (1000. / 3.)).max(0.) * 4.5).min(1.)
        }
    }

    /// Deposit a parcel, returning the accepted component masses. Salt and
    /// oil stay above the porous bed when its water soaks in.
    pub fn add_mixture(&mut self, p: Vec2, m: Mixture) -> Mixture {
        if !Ground::contains(p)
            || !m.components().is_finite()
            || m.components().min_element() < 0.
            || m.mass_kg() > 500.
        {
            return Mixture::default();
        }
        let water_kg = self.add_water(p, m.water_kg * 0.001) * 1000.;
        let residue = Vec2::new(m.salt_kg, m.oil_kg);
        self.cells[index(p)].residue += residue / AREA;
        self.residue_added += residue.as_dvec2();
        Mixture { water_kg, ..m }
    }

    /// Withdraw near the free surface. Only the top centimetre (or a dry
    /// surface in contact) can wet a solid with the immiscible fraction.
    pub fn withdraw(&mut self, p: Vec3, kg: f32) -> Mixture {
        let xy = p.truncate();
        if !Ground::contains(xy) || !p.is_finite() || !(kg.is_finite() && kg > 0.) {
            return Mixture::default();
        }
        let i = index(xy);
        let c = self.cells[i];
        if p.z > c.level() + 0.003 || p.z < c.bed - 0.032 {
            return Mixture::default();
        }
        let oil_kg = if p.z >= c.level() - 0.012 {
            (c.residue.y * AREA).min(kg)
        } else {
            0.
        };
        let ratio = (c.residue.x / (c.depth * 1000.).max(1e-10)).min(1. / 3.);
        let wanted = (kg - oil_kg) / (1. + ratio);
        let water_kg = -self.add_water(xy, -wanted * 0.001) * 1000.;
        let salt_kg = (water_kg * ratio).min(c.residue.x * AREA);
        let removed = Vec2::new(salt_kg, oil_kg);
        self.cells[i].residue = (c.residue - removed / AREA).max(Vec2::ZERO);
        self.residue_added -= removed.as_dvec2();
        Mixture {
            water_kg,
            salt_kg,
            oil_kg,
        }
    }

    pub fn residue_kg(&self) -> glam::DVec2 {
        self.cells
            .iter()
            .map(|c| c.residue.as_dvec2())
            .sum::<glam::DVec2>()
            * f64::from(AREA)
    }

    pub fn residue_error_kg(&self) -> glam::DVec2 {
        self.residue_kg() + self.residue_out - self.residue_added
    }

    pub(super) fn spread_film(&mut self, dt: f32) {
        // Viscous gravity flow over exposed sand. A thin adhered layer is
        // immobile on dry land. Offshore transport happens in the HLL sweep.
        let k = (dt * 2.7).min(0.19);
        let reverse = self.tick.is_multiple_of(2);
        let len = self.cells.len();
        for j in 0..len {
            let i = if reverse { len - j - 1 } else { j };
            let c = self.cells[i];
            if c.depth > 0.001 || c.residue.y <= 0.061 {
                continue;
            }
            let mut oil = c.residue.y;
            for n in [i.wrapping_sub(1), i + 1, i.wrapping_sub(W), i + W] {
                if n >= len || (i % W).abs_diff(n % W) > 1 {
                    continue;
                }
                let dst = self.cells[n];
                let pressure = oil - dst.residue.y + 880. * (c.level() - dst.level());
                let moved = (pressure * k).clamp(0., (oil - 0.06).max(0.) * 0.24);
                oil -= moved;
                self.cells[n].residue.y += moved;
            }
            self.cells[i].residue.y = oil;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn current_advects_solution_and_exposed_film_without_making_residue() {
        let mut bed = Ground::default();
        let mut water = Sea::new(&bed, 0., false);
        let dry = Vec2::new(1.56, -3.36);
        let wet = Vec2::new(0., 4.);
        let dose = Mixture::from_volumes([0.00015, 0., 0.0004]);
        water.add_mixture(wet, dose);
        water.add_mixture(dry, Mixture::from_volumes([0.00032, 0., 0.]));
        let initial = water.sample(wet);
        let dry_film = water.sample(dry).residue.y;
        assert!(initial.density_kg_m3() > 1001.);
        water.disturb(wet, 0.31, Vec2::new(2., 0.), 0.04);
        for _ in 0..50 {
            water.step(&mut bed, 1. / 60.);
        }
        assert!(water.sample(wet).residue.x < initial.residue.x * 0.94);
        assert!(water.sample(dry).residue.y < dry_film * 0.8);
        let delta = water.residue_error_kg();
        assert!(delta.abs().max_element() < 2e-6, "{delta:?}");
        assert!(water.mass_error_m3().abs() < 0.0002);
    }

    #[test]
    fn shoreline_pump_selects_the_surface_film_and_the_lower_liquid() {
        let bed = Ground::default();
        let mut water = Sea::new(&bed, 0., false);
        let p = Vec2::new(0., -3.2);
        let dose = Mixture::from_volumes([0.0001, 0., 0.0004]);
        water.add_mixture(p, dose);
        let level = water.sample(p).surface;
        let oil = water.withdraw(p.extend(level), 0.041);
        assert!((oil.oil_kg - 0.041).abs() < 1e-6 && oil.water_kg == 0.);
        let brine = water.withdraw(p.extend(level - 0.02), 0.036);
        assert!((brine.salt_kg - 0.009).abs() < 1e-6 && brine.oil_kg == 0.);
        assert!(water.residue_error_kg().abs().max_element() < 1e-6);
    }
}
