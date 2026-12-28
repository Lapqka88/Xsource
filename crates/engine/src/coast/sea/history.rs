//! State transported between fine reaches, independent of the camera.
//! Bed and boundary data come from the terrain, never from file offsets.
use super::*;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct WaterState {
    time: f32,
    surge: Option<f32>,
    tick: u64,
    cells: Vec<[f32; 9]>,
    drops: Vec<[f32; 8]>,
}

impl Sea {
    pub(crate) fn history(&self) -> WaterState {
        WaterState {
            time: self.time,
            surge: self.surge_start,
            tick: self.tick,
            cells: self
                .cells
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    [
                        c.depth,
                        self.q[i].x,
                        self.q[i].y,
                        c.foam,
                        c.sediment,
                        self.strand[i],
                        c.residue.x,
                        c.residue.y,
                        self.cover[i],
                    ]
                })
                .collect(),
            drops: self
                .spray
                .iter()
                .map(|d| {
                    [
                        d.position.x,
                        d.position.y,
                        d.position.z,
                        d.velocity.x,
                        d.velocity.y,
                        d.velocity.z,
                        d.volume_m3,
                        d.seed,
                    ]
                })
                .collect(),
        }
    }

    // Only call on a freshly reconstructed reach. Validate every field before
    // it can be used as a timestep bound, position, or mass in the solver.
    pub(crate) fn restore_water(
        &mut self,
        data: WaterState,
        ground: &Ground,
    ) -> anyhow::Result<()> {
        use anyhow::ensure;
        ensure!(
            data.cells.len() == N
                && data.drops.len() <= 4096
                && (0.0..=1e8).contains(&data.time)
                && data.tick < 10_000_000_000
                && data
                    .surge
                    .is_none_or(|start| (0.0..=data.time).contains(&start)),
            "Повреждена сетка воды"
        );
        self.time = data.time;
        self.tick = data.tick;
        self.surge_start = data.surge;
        for (i, [h, u, v, foam, solid, film, salt, oil, cover]) in
            data.cells.into_iter().enumerate()
        {
            ensure!(
                (0.0..=128.).contains(&h)
                    && (0.0..=1.001).contains(&foam)
                    && (0.0..=1.001).contains(&film)
                    && (0.0..=8.).contains(&solid)
                    && (0.0..=10000.).contains(&salt)
                    && (0.0..=10000.).contains(&oil)
                    && (0.0..=128.).contains(&cover)
                    && Vec2::new(u, v).length() <= 80. * h.max(0.004),
                "Повреждены значения потока"
            );
            self.cells[i] = Column {
                depth: h,
                bed: self.cells[i].bed + cover,
                foam,
                sediment: solid,
                residue: Vec2::new(salt, oil),
            };
            self.q[i] = Vec2::new(u, v);
            self.cover[i] = cover;
            self.strand[i] = film;
        }
        for [x, y, z, u, v, w, volume_m3, seed] in data.drops {
            let position = Vec3::new(x, y, z);
            let velocity = Vec3::new(u, v, w);
            ensure!(
                Ground::contains(position.truncate())
                    && z.abs() < 256.
                    && velocity.length() <= 100.
                    && (0.0..=0.01).contains(&volume_m3)
                    && seed.is_finite(),
                "Повреждены капли воды"
            );
            self.spray.push(Droplet {
                position,
                velocity,
                volume_m3,
                seed,
            });
        }
        self.rebase(ground);
        Ok(())
    }

    // Replace the shared strip, including spray. The source owns it until
    // handoff. Both centres are snapped to an integer multiple of DX.
    pub(crate) fn overlay(&mut self, at: Vec3, other: &Self, from: Vec3, ground: &Ground) {
        let delta = ((at - from).truncate() / DX).round().as_ivec2();
        let x0 = (-delta.x).max(0);
        let x1 = (W as i32 - delta.x).min(W as i32);
        let y0 = (-delta.y).max(0);
        let y1 = (H as i32 - delta.y).min(H as i32);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        for y in y0..y1 {
            for x in x0..x1 {
                let i = y as usize * W + x as usize;
                let j = (y + delta.y) as usize * W + (x + delta.x) as usize;
                self.cover[i] = other.cover[j];
                self.cells[i] = Column {
                    bed: ground.z[Self::bed_index(i)] + self.cover[i],
                    ..other.cells[j]
                };
                self.q[i] = other.q[j];
                self.strand[i] = other.strand[j];
            }
        }
        self.spray
            .retain(|d| !Ground::contains((d.position + (at - from)).truncate()));
        let room = 4096usize.saturating_sub(self.spray.len());
        self.spray.extend(
            other
                .spray
                .iter()
                .filter_map(|&p| {
                    let position = p.position + (from - at);
                    Ground::contains(position.truncate()).then_some(Droplet { position, ..p })
                })
                .take(room),
        );
        self.rebase(ground);
    }

    fn rebase(&mut self, ground: &Ground) {
        self.initial_soil_m3 = ground.stored_water_m3() + ground.pore_delta_m3();
        self.initial_sediment_m3 = self.suspended_m3() - ground.net_transfer_m3();
        let mut peak = Vec2::ZERO;
        let mut residue = glam::DVec2::ZERO;
        for (c, q) in self.cells.iter().zip(&self.q) {
            peak = peak.max(Vec2::new(
                c.depth,
                q.length() / c.depth.max(0.005) + (GRAVITY * c.depth).sqrt(),
            ));
            residue += c.residue.as_dvec2();
        }
        self.max_depth = peak.x;
        self.max_signal = peak.y;
        self.initial = self.water_m3() + self.airborne_m3();
        self.exchange = 0.;
        self.absorbed = 0.;
        self.supplied = 0.;
        self.evaporation = 0.;
        self.drain_m3 = 0.;
        self.sand_out = 0.;
        self.residue_added = residue * f64::from(AREA);
        self.residue_out = glam::DVec2::ZERO;
    }
}
