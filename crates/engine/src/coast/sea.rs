//! Conservative shallow-water flow with wet/dry hydrostatic reconstruction.
//! The lab has a single open sea face. A streamed region has four exterior
//! faces connected to the surrounding macro-scale ocean or watershed.
mod flow;
mod history;
pub(crate) use history::WaterState;
mod reach;
mod residue;
mod solid;
mod spray;
use super::{
    CELL, EXTENT, Ground, HEIGHT, WIDTH,
    ground::{FILM_DEPTH, PORE_DEPTH},
    interpolate,
};
use crate::{Vec2, Vec3};
use reach::OpenEdges;
pub use spray::Droplet;
const W: usize = (WIDTH - 1) / 2 + 1;
const H: usize = (HEIGHT - 1) / 2 + 1;
const N: usize = W * H;
pub const FLOW_WIDTH: usize = W;
pub const FLOW_HEIGHT: usize = H;
pub const FLOW_STEP: f32 = CELL * 2.;
const DX: f32 = FLOW_STEP;
const AREA: f32 = DX * DX;
const GRAVITY: f32 = 9.81;
const EPS: f32 = 1.0e-5;

#[derive(Clone, Copy, Debug, Default)]
pub struct WaterSample {
    pub surface: f32,
    pub depth: f32,
    pub velocity: Vec2,
    pub foam: f32,
    pub sediment: f32,
    /// Nonvolatile solute and surface oil in kg/m², including dry residue.
    pub residue: Vec2,
}

#[derive(Clone, Copy, Default, Debug)]
pub(super) struct Column {
    pub depth: f32,
    pub bed: f32,
    pub foam: f32,
    pub sediment: f32,
    /// Nonvolatile solute and surface oil in kg/m², including dry residue.
    pub residue: Vec2,
}
impl Column {
    #[inline]
    fn level(self) -> f32 {
        self.bed + self.depth
    }
}

#[derive(Clone, Debug)]
pub struct Sea {
    pub(super) cells: Vec<Column>,
    /// Depth-integrated momentum (m²/s) at the cell centre.
    pub(super) q: Vec<Vec2>,
    // Separate outputs allow adjacent rows to read the same old interface.
    next_cells: Vec<Column>,
    next_q: Vec<Vec2>,
    max_signal: f32,
    // Residual foam adheres to the wet bed after the current recedes.
    strand: Vec<f32>,
    residue_added: glam::DVec2,
    residue_out: glam::DVec2,
    pub(super) cover: Vec<f32>,
    pub(super) time: f32,
    pub(super) surge_start: Option<f32>,
    pub(super) open: bool,
    edges: Option<Box<OpenEdges>>,
    spray: Vec<Droplet>,
    wind: Vec2,
    pub(super) datum: f32,
    pub(super) initial: f64,
    pub(super) exchange: f64,
    pub(super) absorbed: f64,
    pub(super) supplied: f64,
    pub(super) evaporation: f64,
    initial_soil_m3: f64,
    drain_m3: f64,
    initial_sediment_m3: f64,
    pub(super) sand_out: f64,
    pub(super) max_depth: f32,
    pub(super) tick: u64,
}

impl Sea {
    pub fn new(ground: &Ground, level: f32, open: bool) -> Self {
        let datum = if level.is_finite() {
            level.clamp(-4., 2.)
        } else {
            0.
        };
        let mut cells: Vec<_> = (0..N)
            .map(|i| {
                let p = Self::bed_index(i);
                let bed = ground.z[p];
                let depth = (datum - bed).max(0.);
                Column {
                    depth,
                    bed,
                    ..Column::default()
                }
            })
            .collect();
        if open {
            Self::connect_to_sea(&mut cells);
        }
        let initial = cells.iter().map(|c| c.depth as f64).sum::<f64>() * AREA as f64;
        let max_depth = cells.iter().map(|c| c.depth).fold(0., f32::max);
        Self {
            cells,
            q: vec![Vec2::ZERO; N],
            next_cells: vec![Column::default(); N],
            next_q: vec![Vec2::ZERO; N],
            max_signal: (GRAVITY * max_depth).sqrt(),
            strand: vec![0.; N],
            residue_added: glam::DVec2::ZERO,
            residue_out: glam::DVec2::ZERO,
            cover: vec![0.; N],
            time: 0.,
            surge_start: None,
            open,
            edges: None,
            spray: Vec::new(),
            wind: Vec2::ZERO,
            datum,
            initial,
            exchange: 0.,
            absorbed: 0.,
            supplied: 0.,
            evaporation: 0.,
            initial_soil_m3: ground.stored_water_m3(),
            drain_m3: 0.,
            initial_sediment_m3: -ground.net_transfer_m3(),
            sand_out: 0.,
            max_depth,
            tick: 0,
        }
    }

    pub fn set_wind(&mut self, wind: Vec2) {
        if wind.is_finite() {
            self.wind = wind.clamp_length_max(50.)
        }
    }
    pub fn water_m3(&self) -> f64 {
        self.cells.iter().map(|c| c.depth as f64).sum::<f64>() * AREA as f64
    }

    // The pore grid has twice the linear resolution. A signed exchange
    // consumes real column water and dilutes incoming momentum on drainage.
    pub(in crate::coast) fn seep(&mut self, site: usize, take: f32) -> f32 {
        let col = &mut self.cells[site];
        let before = col.depth;
        col.depth = (before - 0.25 * take).clamp(0., before.max(6.));
        if before > 0. && col.depth < before {
            self.q[site] *= col.depth / before;
        }
        let actual = before - col.depth;
        self.absorbed += f64::from(actual) * f64::from(AREA);
        self.max_depth = self.max_depth.max(col.depth);
        actual * 4.
    }
    pub fn mass_error_m3(&self) -> f64 {
        self.water_m3() + self.airborne_m3() + self.absorbed
            - self.initial
            - self.exchange
            - self.supplied
            - self.drain_m3
    }

    /// Balance including both reservoirs in the sand, evaporation and
    /// moisture carried by airborne grains and material in the player's hand.
    pub fn coupled_error_m3(&self, bed: &Ground, carried_m3: f64) -> f64 {
        self.water_m3()
            + self.airborne_m3()
            + bed.stored_water_m3()
            + bed.pore_delta_m3()
            + carried_m3
            + self.evaporation
            - self.initial
            - self.initial_soil_m3
            - self.exchange
            - self.supplied
    }

    pub fn ocean_exchange_m3(&self) -> f64 {
        self.exchange
    }
    pub fn infiltration_m3(&self) -> f64 {
        self.absorbed
    }
    pub fn evaporation_m3(&self) -> f64 {
        self.evaporation
    }
    /// Missing loose volume since the patch was loaded or handed off.
    /// Include the change in carried material (hand and falling grains).
    /// A shifted bed may contain just one side of an earlier excavation.
    pub fn sediment_error_m3(&self, bed: &Ground, carried_delta_m3: f64) -> f64 {
        self.initial_sediment_m3 + bed.net_transfer_m3()
            - self.suspended_m3()
            - self.sand_out
            - carried_delta_m3
    }

    pub fn sediment_out_m3(&self) -> f64 {
        self.sand_out
    }
    pub fn suspended_m3(&self) -> f64 {
        self.cells.iter().map(|c| c.sediment as f64).sum::<f64>() * AREA as f64
    }
    pub fn age(&self) -> f32 {
        self.time
    }
    pub fn peak_depth(&self) -> f32 {
        self.max_depth
    }

    pub fn trigger_surge(&mut self) -> bool {
        if !self.open || self.surge_start.is_some() {
            return false;
        }
        self.surge_start = Some(self.time);
        true
    }

    pub fn surge_time(&self) -> Option<f32> {
        self.surge_start.map(|s| self.time - s)
    }

    fn bed_index(i: usize) -> usize {
        (i / W) * 2 * WIDTH + (i % W) * 2
    }

    pub fn point(i: usize) -> Vec2 {
        Vec2::new((i % W) as f32, (i / W) as f32) * DX - EXTENT
    }

    pub fn sample(&self, p: Vec2) -> WaterSample {
        if !Ground::contains(p) {
            return WaterSample {
                surface: self.datum,
                depth: (self.datum - super::beach_height(p)).max(0.),
                ..Default::default()
            };
        }
        let at = |get: fn(&Self, usize) -> f32| interpolate(p, W, H, DX, |i| get(self, i));
        let depth = at(|s, i| s.cells[i].depth);
        WaterSample {
            surface: at(|s, i| s.cells[i].level()),
            depth,
            velocity: Vec2::new(at(|s, i| s.velocity(i).x), at(|s, i| s.velocity(i).y)),
            foam: at(|s, i| s.cells[i].foam),
            sediment: at(|s, i| s.cells[i].sediment) / depth.max(0.005),
            residue: Vec2::new(
                at(|s, i| s.cells[i].residue.x),
                at(|s, i| s.cells[i].residue.y),
            ),
        }
    }

    #[inline]
    fn velocity(&self, i: usize) -> Vec2 {
        self.q[i] / self.cells[i].depth.max(0.005)
    }

    /// Data for the renderer in row-major order. Surface and depth are
    /// metres, velocities in m/s. Dry cells still carry a valid bed level.
    pub fn sample_at(&self, i: usize) -> WaterSample {
        let c = self.cells[i];
        WaterSample {
            surface: c.level(),
            depth: c.depth,
            velocity: self.velocity(i),
            foam: c.foam,
            sediment: c.sediment / c.depth.max(0.005),
            residue: c.residue,
        }
    }

    pub fn stranded_foam(&self, i: usize) -> f32 {
        self.strand[i]
    }

    pub fn solid_thickness(&self, i: usize) -> f32 {
        self.cover[i]
    }

    /// Inject grains into a wet part of the near-surface current (m³).
    /// At a partly emerged stone the nearest column can be dry, so choose
    /// the nearest actual water within one small splash rather than the bed.
    pub(crate) fn suspend(&mut self, p: Vec2, volume_m3: f32) -> f32 {
        if volume_m3 <= 0. || !volume_m3.is_finite() || !Ground::contains(p) {
            return 0.;
        }
        let Some((i, _)) = Self::circle(p, 0.23)
            .filter(|(i, d)| self.cells[*i].depth > 0.001 && d.length_squared() <= 0.23 * 0.23)
            .min_by(|(_, a), (_, b)| a.length_squared().total_cmp(&b.length_squared()))
        else {
            return 0.;
        };
        let c = &mut self.cells[i];
        let before = c.sediment;
        // Limit the solids concentration. Excess remains a clump and sinks.
        let room = (c.depth * 0.24 - before).max(0.);
        c.sediment += (volume_m3 / AREA).min(room);
        (c.sediment - before) * AREA
    }

    pub(crate) fn release_pores(&mut self, p: Vec2, volume_m3: f32) {
        if volume_m3 > 0. {
            let returned = self.add_water(p, volume_m3);
            self.supplied -= f64::from(returned);
            self.drain_m3 += f64::from(returned);
        }
    }

    pub fn add_water(&mut self, p: Vec2, volume_m3: f32) -> f32 {
        if !Ground::contains(p) || !volume_m3.is_finite() {
            return 0.;
        }
        let v = ((p + EXTENT) / DX).round().as_uvec2();
        let i = (v.y as usize).min(H - 1) * W + (v.x as usize).min(W - 1);
        let c = &mut self.cells[i];
        let before = c.depth;
        c.depth = (before + volume_m3 / AREA).clamp(0., before.max(6.));
        let moved = (c.depth - before) * AREA;
        self.supplied += moved as f64;
        self.max_depth = self.max_depth.max(c.depth);
        moved
    }

    fn circle(p: Vec2, radius: f32) -> impl Iterator<Item = (usize, Vec2)> {
        let g = (p + EXTENT) / DX;
        let r = Vec2::splat(radius / DX);
        let lo = (g - r).max(Vec2::ZERO).as_uvec2();
        let hi = (g + r)
            .min(Vec2::new((W - 1) as f32, (H - 1) as f32))
            .as_uvec2();
        (lo.y as usize..=hi.y as usize).flat_map(move |y| {
            (lo.x as usize..=hi.x as usize).map(move |x| {
                let i = y * W + x;
                (i, Self::point(i) - p)
            })
        })
    }

    /// The topography changes, the stored liquid volume does not. Water is
    /// accelerated by the resulting pressure gradient on the next step.
    pub fn clear_obstacles(&mut self) {
        self.cover.fill(0.);
    }

    // At start only the shoreline communicating with the offshore boundary
    // is flooded. Once the simulation runs, isolated puddles keep their water.
    fn connect_to_sea(cells: &mut [Column]) {
        let mut seen = vec![false; N];
        let mut stack = Vec::new();
        for i in N - W..N {
            if cells[i].depth > 0. {
                stack.push(i);
                seen[i] = true;
            }
        }
        while let Some(i) = stack.pop() {
            for j in [
                if i % W > 0 { i - 1 } else { i },
                if i % W + 1 < W { i + 1 } else { i },
                if i >= W { i - W } else { i },
                if i + W < N { i + W } else { i },
            ] {
                if !seen[j] && cells[j].depth > 0. {
                    seen[j] = true;
                    stack.push(j);
                }
            }
        }
        for (c, wet) in cells.iter_mut().zip(seen) {
            if !wet {
                c.depth = 0.;
            }
        }
    }

    pub(crate) fn set_initial_cover(&mut self, ground: &Ground) {
        if self.tick != 0 || self.supplied != 0. {
            return;
        }
        self.max_depth = 0.;
        for (i, c) in self.cells.iter_mut().enumerate() {
            c.bed = ground.z[Self::bed_index(i)] + self.cover[i];
            c.depth = (self.datum - c.bed).max(0.);
            self.max_depth = self.max_depth.max(c.depth);
        }
        if self.open {
            Self::connect_to_sea(&mut self.cells);
        }
        self.initial = self.water_m3();
    }

    pub fn obstacle(&mut self, ground: &Ground, center: Vec3, radii: Vec3, axis: Vec2) {
        if !center.is_finite() || !radii.is_finite() || radii.min_element() <= 0. {
            return;
        }
        let radius = radii.truncate().max_element().clamp(DX, 2.4);
        let axis = axis.try_normalize().unwrap_or(Vec2::X);
        for (i, d) in Self::circle(center.truncate(), radius) {
            let u = Vec2::new(d.dot(axis), axis.perp_dot(d)) / radii.truncate();
            let f = 1. - u.length_squared();
            if f <= 0. {
                continue;
            }
            let dz = radii.z * f.sqrt();
            self.occupy(ground, i, center.z - dz, center.z + dz);
        }
    }

    /// Exchange horizontal momentum and inject the outward rim of an impact.
    /// No height is added for a splash.
    pub fn disturb(&mut self, p: Vec2, radius: f32, impulse: Vec2, outward: f32) {
        if !Ground::contains(p)
            || !radius.is_finite()
            || !impulse.is_finite()
            || !outward.is_finite()
        {
            return;
        }
        let r = radius.clamp(1.7 * DX, 2.);
        let weight = |d: Vec2| (1. - d.length_squared() / (r * r)).max(0.);
        let sum: f32 = Self::circle(p, r)
            .map(|(i, d)| weight(d) * self.cells[i].depth.min(0.25))
            .sum();
        if sum < 0.0001 {
            return;
        }
        for (i, d) in Self::circle(p, r) {
            let h = self.cells[i].depth;
            if h < EPS {
                continue;
            }
            let w = weight(d);
            let current = impulse * (h.min(0.25) / (sum * 1000. * AREA));
            let kick = d * (outward.clamp(-6., 6.) * h.min(0.8) / r);
            let dv = (current + kick) * w;
            self.q[i] = (self.q[i] + dv).clamp_length_max(6.5 * h);
            let c = &mut self.cells[i];
            c.foam = (c.foam + dv.length() * 0.32 / h.max(0.06)).min(1.);
        }
    }

    /// Inflow is prescribed only at the seaward face. The outgoing
    /// characteristic is free to leave, even while another wave comes in.
    fn incident(&self, x: f32) -> f32 {
        let t = self.time;
        let swell = 0.103 * (t * 1.63 + x * 0.089).sin()
            + 0.042 * (t * 2.85 - x * 0.21 + 1.79).sin()
            + 0.025 * (t * 0.73 + x * 0.33 + 0.9).sin();
        let Some(s) = self.surge_time() else {
            return swell;
        };
        let t = s - 0.027 * x;
        let pulse = |center: f32, width: f32| {
            ((1. - ((t - center) / width).abs()).max(0.) * std::f32::consts::FRAC_PI_2)
                .sin()
                .powi(2)
        };
        swell - 0.19 * pulse(1., 0.84) + 1.03 * pulse(3.65, 1.82) + 0.28 * pulse(5.12, 1.94)
            - 0.18 * pulse(8.7, 2.35)
    }

    pub fn step(&mut self, ground: &mut Ground, dt: f32) {
        if !dt.is_finite() || dt <= 0. {
            return;
        }
        let dt = dt.min(0.05);
        self.time += dt;
        self.tick += 1;
        if self.surge_time().is_some_and(|t| t > 12.) {
            self.surge_start = None;
        }
        for (i, c) in self.cells.iter_mut().enumerate() {
            c.bed = ground.z[Self::bed_index(i)] + self.cover[i];
        }
        let signal = self.max_signal.max((GRAVITY * self.max_depth).sqrt());
        let count = ((dt * signal / (0.85 * DX)).ceil() as usize).clamp(1, 12);
        for sub in 0..count {
            self.flow(
                dt / count as f32,
                (self.tick + sub as u64).is_multiple_of(2),
            );
        }
        self.wash(ground, dt);
        ground.seepage(self, dt);
        if self.edges.is_some() {
            self.splash(dt);
        }
        if self.residue_added.y - self.residue_out.y > 1e-8 && self.tick.is_multiple_of(3) {
            self.spread_film(dt * 3.);
        }
        if self.tick.is_multiple_of(6) {
            self.erode(ground, 6. * dt);
        }
    }

    fn erode(&mut self, ground: &mut Ground, dt: f32) {
        for i in W..N - W {
            if i % W == 0 || i % W == W - 1 {
                continue;
            }
            let j = Self::bed_index(i);
            let c = &mut self.cells[i];
            if c.depth < 0.002 && c.sediment == 0. {
                continue;
            }
            let speed = self.q[i].length() / c.depth.max(0.016);
            let loose = ground.skin[j].churn;
            let soil = ground.soil_response(j, ground.skin[j].wet);
            let shear = ((speed - soil.erosion_speed_mps).max(0.) * 0.76).min(1.7);
            let shallow = (1. - c.depth / 0.75).clamp(0., 1.);
            let mut capacity = 0.009 * shear * shallow * c.depth.min(0.17) * (0.12 + loose);
            // Excess bed stress relative to the water column weight.
            // The mobile layer can support a dense sediment plume, bounded
            // below the solids limit used for individual entrained clumps.
            if shear > 0. && c.depth >= 0.002 && self.cover[i] < 0.012 {
                let excess = (speed * speed - soil.erosion_speed_mps.powi(2))
                    / (GRAVITY * c.depth.max(0.04));
                capacity += 0.16 * ground.mobile_fill(j) * excess.min(1.) * c.depth.min(0.18);
            }
            let v = if c.depth < 0.002 {
                c.sediment
            } else if c.sediment > capacity {
                (c.sediment - capacity) * (dt * 1.05).min(1.)
            } else {
                (c.sediment - capacity) * (dt * 0.59).min(1.)
            };
            if v.abs() > 0.000002 {
                let (moved, pores) = ground.exchange_layer(j, v, c.depth);
                c.sediment = (c.sediment - moved).max(0.);
                if pores != 0. {
                    self.seep(i, pores * 4.);
                }
            }
        }
    }

    fn wash(&mut self, ground: &mut Ground, dt: f32) {
        let mut absorbed = 0_f64;
        let mut evaporation = 0_f64;
        for i in 0..N {
            let c = &mut self.cells[i];
            let speed = self.q[i].length() / c.depth.max(0.02);
            // The thin turbulent swash entrains bubbles. A quiescent wet
            // edge does not brighten on its own. Part of the foam remains
            // on the wet bed with a longer lifetime than the dry cell has.
            let rough = (speed / (GRAVITY * c.depth.max(0.013)).sqrt() - 0.39).clamp(0., 2.);
            let shallow = (1. - c.depth / 0.53).max(0.);
            let churn = rough * shallow;
            let source = (speed - 0.18).max(0.) * shallow * 0.9 + churn * 2.35;
            let fade = if c.depth < 0.0004 {
                4.7
            } else {
                0.72 + 0.29 * (1. - shallow)
            };
            let film = (c.residue.y * 8.).min(1.);
            c.foam = ((c.foam + source * dt * (1. - 0.87 * film))
                / (1. + dt * (fade + source + 2.4 * film)))
                .clamp(0., 1.);
            let thin = (1. - c.depth / 0.046).max(0.);
            let residue = if c.depth > 0.0004 && self.cover[i] < 0.004 {
                c.foam * thin
            } else {
                0.
            };
            self.strand[i] =
                (self.strand[i] * (1. - dt * (0.62 + speed.min(2.) * 0.28))).max(residue);
            if i >= N - W || (i + 1).is_multiple_of(W) {
                continue;
            }
            let j = Self::bed_index(i);
            let remaining = c.depth;
            let surface = c.level();
            // The liquid covers four finer bed samples. Each takes only what
            // remains above it. A thin film can wick into still-dry pores.
            let mut exchange = 0.;
            for k in [j, j + 1, j + WIDTH, j + WIDTH + 1] {
                let s = &mut ground.skin[k];
                let liquid = ((remaining - exchange) * 4.).max(0.);
                let covered =
                    liquid > 0.000015 && surface > ground.z[k] - 0.002 && self.cover[i] < 0.012;
                if covered {
                    let coat = ((1. - s.film) * (dt * 39.).min(1.) * FILM_DEPTH).min(liquid);
                    s.film += coat / FILM_DEPTH;
                    let ease = (1. - 0.46 * (s.packed / 0.045).clamp(0., 1.)) * (1. - 0.69 * film);
                    let gain =
                        ((1. - s.wet) * (dt * 4.64 * ease).min(1.) * PORE_DEPTH).min(liquid - coat);
                    s.wet += gain / PORE_DEPTH;
                    exchange += (coat + gain) * 0.25;
                    s.churn *= 1. - dt * (speed * 0.79).min(2.);
                } else if s.wet > 0. || s.film > 0. {
                    let wick = (s.film * FILM_DEPTH)
                        .min((1. - s.wet).max(0.) * PORE_DEPTH * (dt * 1.37).min(1.));
                    s.wet += wick / PORE_DEPTH;
                    s.film = (s.film - wick / FILM_DEPTH).max(0.);
                    let dry = s.wet.min(dt * 0.0043);
                    let fade = s.film.min(dt * (0.092 + 0.071 * (1. - s.wet)));
                    s.wet -= dry;
                    s.film -= fade;
                    evaporation += f64::from((dry * PORE_DEPTH + fade * FILM_DEPTH) * 0.25);
                }
            }
            c.depth = (c.depth - exchange).max(0.);
            absorbed += f64::from(exchange);
        }
        self.absorbed += absorbed * AREA as f64;
        self.evaporation += evaporation * AREA as f64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const DT: f32 = 1. / 60.;

    #[test]
    fn an_isolated_dry_hole_does_not_invent_water_at_startup() {
        let mut g = Ground::default();
        let p = Vec2::new(0., -3.);
        for _ in 0..9 {
            g.transfer(p, 0.42, -0.032);
        }
        assert!(g.elevation(p) < -0.18);
        let mut s = Sea::new(&g, 0., true);
        assert!(s.sample(p).depth < 0.001);
        s.set_initial_cover(&g);
        assert!(s.sample(p).depth < 0.001);
        assert!(s.add_water(p, 0.001) > 0.);
        s.step(&mut g, DT);
        assert!(s.sample(p).depth > 0.);
        assert!(s.mass_error_m3().abs() < 1e-5);
    }

    #[test]
    fn lake_at_rest_and_moving_obstruction_conserve_water() {
        let mut sand = Ground::default();
        let mut sea = Sea::new(&sand, 0., false);
        let total = sea.water_m3();
        for _ in 0..50 {
            sea.step(&mut sand, DT);
        }
        let max = sea.q.iter().map(|q| q.length()).fold(0., f32::max);
        assert!(max < 0.0001, "{max}");
        let p = Vec2::new(0.5, 4.8);
        for i in 0..90 {
            if i < 38 {
                sea.clear_obstacles();
                sea.obstacle(&sand, p.extend(-0.4), Vec3::splat(0.61), Vec2::X);
            } else {
                sea.clear_obstacles();
            }
            sea.step(&mut sand, DT);
            if i == 10 {
                assert!(sea.sample(p + Vec2::X * 0.68).velocity.length() > 0.05);
            }
        }
        eprintln!("total={total} delta={}", sea.mass_error_m3());
        assert!(
            sea.cells
                .iter()
                .all(|c| c.depth.is_finite() && c.depth >= 0.)
        );
        assert!(sea.mass_error_m3().abs() < total * 0.000002);
    }

    #[test]
    fn swash_foam_needs_motion_and_a_stranded_patch_decays() {
        let mut sand = Ground::default();
        let mut sea = Sea::new(&sand, 0., false);
        for _ in 0..10 {
            sea.step(&mut sand, DT);
        }
        assert!(sea.cells.iter().all(|c| c.foam < 1e-5));
        assert!(sea.strand.iter().all(|x| *x < 1e-5));
        let p = Vec2::new(0.9, 1.15);
        sea.disturb(p, 0.8, Vec2::new(0., -160.), 2.8);
        for _ in 0..26 {
            sea.step(&mut sand, DT);
        }
        let (i, &peak) = sea
            .strand
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap();
        assert!(peak > 0.035, "no residue {peak}");
        sea.cells[i].depth = 0.;
        sea.q[i] = Vec2::ZERO;
        for _ in 0..75 {
            sea.wash(&mut sand, DT);
        }
        assert!(sea.stranded_foam(i) > 0. && sea.stranded_foam(i) < peak * 0.55);
        assert!(sea.cells.iter().all(|c| (0.0..=1.0).contains(&c.foam)));
    }

    #[test]
    fn shared_faces_and_open_boundary_do_not_depend_on_the_pool_size() {
        let run = |n| {
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(n)
                .build()
                .unwrap();
            pool.install(|| {
                let mut bed = Ground::default();
                let mut sea = Sea::new(&bed, 0., true);
                sea.disturb(Vec2::new(0.3, 1.26), 0.52, Vec2::new(-63., 38.), 3.);
                sea.suspend(Vec2::new(0.25, 1.33), 0.00005);
                sea.trigger_surge();
                for _ in 0..65 {
                    sea.step(&mut bed, DT);
                }
                sea
            })
        };
        let a = run(1);
        let b = run(3);
        assert_eq!(a.exchange.to_bits(), b.exchange.to_bits());
        assert_eq!(a.sand_out.to_bits(), b.sand_out.to_bits());
        assert_eq!(a.q, b.q);
        assert_eq!(a.strand, b.strand);
        for (c, d) in a.cells.iter().zip(b.cells) {
            assert_eq!(c.depth.to_bits(), d.depth.to_bits());
            assert_eq!(c.sediment.to_bits(), d.sediment.to_bits());
            assert_eq!(c.foam.to_bits(), d.foam.to_bits());
        }
    }

    #[test]
    fn deep_surge_reaches_dry_sand_then_recedes() {
        let mut sand = Ground::default();
        let mut sea = Sea::new(&sand, 0., true);
        let beach = Vec2::new(1.7, -4.7);
        assert!(sea.sample(beach).depth == 0.);
        let mut peak = 0_f32;
        assert!(sea.trigger_surge());
        assert!(!sea.trigger_surge());
        for i in 0..970 {
            sea.step(&mut sand, DT);
            peak = peak.max(sea.sample(beach).depth);
            if i % 120 == 0 {
                eprintln!(
                    "t={:.1} z={:.3} velocity={:.2} top={:.2} volume={:.1} exchange={:.1} err={:.7}",
                    sea.time,
                    sea.sample(beach).depth,
                    sea.sample(beach).velocity.length(),
                    sea.max_depth,
                    sea.water_m3(),
                    sea.exchange,
                    sea.mass_error_m3()
                );
            }
        }
        assert!(peak > 0.38, "peak {peak}");
        assert!(sea.sample(beach).depth < peak * 0.25);
        assert!(sand.wetness(beach) > 0.57);
        assert!(sea.coupled_error_m3(&sand, 0.).abs() < 0.001);
        assert!(sea.evaporation_m3() > 0. && sea.infiltration_m3() > 0.);
        assert!(sea.q.iter().all(|q| q.is_finite()));
        assert!(sea.cells.iter().all(|c| c.depth >= 0. && c.depth < 8.));
        assert!(sea.mass_error_m3().abs() < 0.001);
        let sand_mass = sea.suspended_m3() + sea.sediment_out_m3() - sand.net_transfer_m3();
        eprintln!(
            "sand delta={sand_mass} suspended={} discharged={}",
            sea.suspended_m3(),
            sea.sediment_out_m3()
        );
        assert!(sea.suspended_m3() + sea.sediment_out_m3() > 1e-5);
        assert!(sand_mass.abs() < 0.00001);
    }
}
