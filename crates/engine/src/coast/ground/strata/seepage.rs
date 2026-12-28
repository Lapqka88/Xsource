//! Face fluxes in the edited volume. Hydraulic head is approximated by
//! mobile pore-water height plus a capillary suction term. Use a single
//! transaction for both sides, including the 2:1 interface to open water.
use super::*;
use crate::coast::{FLOW_WIDTH, Sea};

impl Core {
    // Return the actual signed change of water column in the pores. A
    // scour may cut through several layers with different saturations.
    // Newly settled grains can only trap water still present at this face.
    pub(in crate::coast::ground) fn exchange_sediment(&mut self, dz: f32, available: f32) -> f32 {
        let before = self.water();
        let kind = self.top_kind();
        let saturation = if dz > 0. {
            (available / (dz * kind.law().porosity)).clamp(0., 1.)
        } else {
            0.
        };
        self.surface_shift(dz, kind, saturation);
        ((self.water() - before) / f64::from(AREA)) as f32
    }

    fn water(&self) -> f64 {
        self.0
            .iter()
            .map(|b| f64::from(b.capacity()) * f64::from(b.wet) * f64::from(AREA))
            .sum()
    }
}
impl Band {
    fn head(self, datum: f32) -> f32 {
        datum + self.lo + self.wet * self.height() - 0.093 * (1. - self.wet)
    }
    fn water(self) -> f32 {
        self.wet * self.capacity()
    }
    fn space(self) -> f32 {
        (1. - self.wet) * self.capacity()
    }
    fn absorb(&mut self, amount: f32) {
        self.wet = ((self.water() + amount) / self.capacity().max(1e-10)).clamp(0., 1.);
    }
}
impl Ground {
    pub(crate) fn deep_water_m3(&self) -> f64 {
        self.strata.cores.values().map(Core::water).sum()
    }
    pub(crate) fn pore_delta_m3(&self) -> f64 {
        self.deep_water_m3() - self.strata.initial_pores
    }
    pub(in crate::coast::ground) fn init_core(&mut self, i: usize) {
        if self.strata.cores.get(i).is_none() {
            let c = self.generate(i);
            self.strata.initial_pores += c.water();
            self.strata.cores.insert(i, c);
        }
    }
    fn seep_face(&mut self, sea: &mut Sea, i: usize, j: usize, dt: f32) {
        let size = self.strata.cores[i].0.len();
        let other = self.strata.cores.get(j).map_or(0, |c| c.0.len());
        let a = self.initial[i];
        let b = self.initial[j];
        let site = (j / WIDTH / 2) * FLOW_WIDTH + (j % WIDTH / 2);
        // Iterate touching layers below the neighbour's exposed surface.
        // Only the lower index initiates a paired transaction.
        for band in 0..size {
            let mut layer = self.strata.cores[i].0[band];
            let conductance = layer.kind.law().permeability_mps;
            let z0 = a + layer.lo;
            let z1 = a + layer.hi;
            if i < j && other > 0 {
                let target = self.strata.cores.get_mut(j).unwrap();
                for q in &mut target.0 {
                    let contact = z1.min(b + q.hi) - z0.max(b + q.lo);
                    if contact <= 0. {
                        continue;
                    }
                    let k2 = q.kind.law().permeability_mps;
                    let k = 2. * conductance * k2 / (conductance + k2);
                    let head = layer.head(a) - q.head(b);
                    let flux = dt * contact / AREA * k * head;
                    let amount =
                        flux.clamp(-q.water().min(layer.space()), layer.water().min(q.space()));
                    q.absorb(amount);
                    layer.absorb(-amount);
                }
            }
            // A neighbouring lower bed exposes a lateral seepage face.
            // No artificial inflow from dry air or a dry channel bed.
            let sill = z0.max(self.z[j]);
            if z1 > sill + EPS {
                let col = sea.cells[site];
                let level = col.bed + col.depth;
                let head = layer.head(a);
                let inwards = level > head;
                let wetted = if inwards { level } else { head };
                let face = (z1.min(wetted) - sill).max(0.);
                let gradient = (level.max(sill) - head) / CELL;
                let flux = conductance * face * dt * gradient / CELL;
                let take = flux.clamp(-layer.water(), layer.space());
                if take.abs() > 1e-9 && (!inwards || col.depth > 0.) {
                    layer.absorb(sea.seep(site, take));
                }
            }
            self.strata.cores.get_mut(i).unwrap().0[band] = layer;
        }
    }

    pub(crate) fn seepage(&mut self, sea: &mut Sea, dt: f32) {
        if self.strata.cores.is_empty() {
            return;
        }
        self.permeate(dt);
        let phase = self.strata.tick;
        for page in self.strata.cores.pages() {
            for i in self.strata.cores.phase(page, phase) {
                for j in neighbours(i) {
                    self.seep_face(sea, i, j, dt * 8.);
                }
            }
        }
    }
}
