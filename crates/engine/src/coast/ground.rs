#[cfg(test)]
mod excavation_tests;
mod patch;
mod strata;
use super::{EXTENT, interpolate};
use crate::{Vec2, Vec3};
pub(crate) use patch::SoilMemory;
use strata::Strata;
pub use strata::{EarthLoad, Soil, SoilLaw, Stratum};

pub const WIDTH: usize = 513;
pub const HEIGHT: usize = 449;
pub const CELL: f32 = 0.04;
const AREA: f32 = CELL * CELL;
// Equivalent water columns (m) in the upper, mobile part of the bed.
pub(super) const PORE_DEPTH: f32 = 0.0048;
pub(super) const FILM_DEPTH: f32 = 0.00029;
pub(crate) const LOAD_WATER: f32 = 0.22;
const TILE: usize = 16;
const COLS: usize = (WIDTH - 1) / TILE;
const ROWS: usize = (HEIGHT - 1) / TILE;

/// Natural undeformed bed. Extend value and slope across the simulation border.
pub fn beach_height(p: Vec2) -> f32 {
    let Vec2 { x, y } = p;
    let bars = (0.50 * x + 0.29 * y).sin() * 0.061
        + (1.33 * x - 0.8 * y).sin() * 0.018
        + ((0.79 * y).sin() + 0.25 * x + 0.92 * y).cos() * 0.046;
    let slope = -0.116 * y - 0.30 * (y - 2.6).max(0.) + 0.16 * (-y - 6.).max(0.);
    // Asymmetric wind ripples. Their long crests fork where two trains of
    // different wavelength meet. The shader adds only the finer harmonics.
    let a = (x * 1.78 + y * 0.91).sin();
    let b = (x * 3.13 - y * 3.81).cos();
    let phase = x * 9.3 + y * 38.1 + a * 3.4 + b * 1.26 + 0.38 * (x * 9.21 + y * 2.83).sin();
    let fork = 0.5 + 0.5 * (x * 0.88 - y * 1.92 + 0.63 * a).sin();
    let ridge = phase.sin()
        + 0.18 * (2. * phase + 1.12).sin()
        + 0.46 * fork * (phase * 0.81 - 2.31 * a).sin();
    let exposure = (-y * 0.61 - 0.74 + 0.18 * (x * 0.6 + y * 1.42).sin()).clamp(0., 1.);
    let patches = 0.57 + 0.27 * (x * 1.45 - y * 1.83 + a * 0.71).sin() + 0.16 * b;
    slope + bars + (0.00058 + 0.0030 * patches) * ridge * exposure
}

/// Effective response of the surface layer. The moisture index is the
/// fraction of the finite pore reservoir, not water mass / dry grain mass.
/// Coefficients are tunable for this beach, not universal soil constants.
#[derive(Clone, Copy, Debug)]
pub struct SandResponse {
    pub bond: f32,
    pub saturated: f32,
    pub bearing_pa: f32,
    pub repose: f32,
    pub friction: f32,
    pub erosion_speed_mps: f32,
}

impl SandResponse {
    #[inline]
    pub fn from_moisture(wet: f32, packed_m: f32) -> Self {
        let w = wet.clamp(0., 1.);
        let bond = 6.75 * w * (1. - w) * (1. - w);
        let t = ((w - 0.72) / 0.28).clamp(0., 1.);
        let saturated = t * t * (3. - 2. * t);
        let packed = (packed_m / 0.045).clamp(0., 1.);
        Self {
            bond,
            saturated,
            bearing_pa: 4400. + 6800. * bond - 1080. * saturated + 940. * packed,
            repose: 0.61 + 0.52 * bond - 0.087 * saturated + 0.045 * packed,
            friction: 1. + 0.26 * bond - 0.39 * saturated + 0.072 * packed,
            erosion_speed_mps: 0.51 + 0.42 * bond - 0.19 * saturated + 0.185 * packed,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Footprint {
    /// Centre of pressure in the tangent plane, not the centre of mass.
    pub center: Vec2,
    pub axis: Vec2,
    pub radii: Vec2,
    /// Normal momentum transferred during this tick, N s.
    pub impulse: f32,
    pub slip: Vec2,
}

#[derive(Default, Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub(super) struct Surface {
    pub wet: f32,
    pub film: f32,
    pub churn: f32,
    pub packed: f32,
}

#[derive(Debug, Clone)]
pub struct Ground {
    strata: Strata,
    datum: Vec2,
    pub(super) z: Vec<f32>,
    pub(super) initial: Vec<f32>,
    pub(super) skin: Vec<Surface>,
    active: Vec<u8>,
    dirty: Vec<bool>,
    pub(super) epoch: u64,
    pub(super) removed: f64,
    pub(super) deposited: f64,
}

impl Default for Ground {
    fn default() -> Self {
        let z: Vec<_> = (0..WIDTH * HEIGHT)
            .map(|i| beach_height(Self::point(i)))
            .collect();
        Self {
            strata: Default::default(),
            datum: Vec2::ZERO,
            skin: z
                .iter()
                .enumerate()
                .map(|(i, &h)| {
                    // A previous swash line. Variations in grain size and the
                    // local low spots break up otherwise identical height bands.
                    let p = Self::point(i);
                    let patch = 0.031 * (p.x * 2.7 + p.y * 0.91).sin()
                        + 0.016 * (p.x * 5.6 - p.y * 8.9).cos()
                        + 0.009 * (p.y * 24.3 + p.x * 9.1).sin();
                    let wet = ((0.325 + patch - h) / 0.28).clamp(0., 1.);
                    let film = ((0.140 + patch * 1.38 - h) / 0.093).clamp(0., 1.);
                    Surface {
                        wet,
                        film: film * wet,
                        ..Default::default()
                    }
                })
                .collect(),
            initial: z.clone(),
            z,
            active: vec![0; COLS * ROWS],
            dirty: vec![false; COLS * ROWS],
            epoch: 0,
            removed: 0.,
            deposited: 0.,
        }
    }
}

impl Ground {
    /// Restore a complete profile and invalidate every cached collision tile.
    pub fn replace_with(&mut self, mut other: Self) {
        other.epoch = self.epoch.wrapping_add(1);
        other.dirty.fill(true);
        *self = other;
    }

    #[inline]
    pub fn point(i: usize) -> Vec2 {
        Vec2::new((i % WIDTH) as f32, (i / WIDTH) as f32) * CELL - EXTENT
    }

    pub fn contains(p: Vec2) -> bool {
        p.abs().cmple(EXTENT).all()
    }

    pub fn elevation(&self, p: Vec2) -> f32 {
        if Self::contains(p) {
            interpolate(p, WIDTH, HEIGHT, CELL, |i| self.z[i])
        } else {
            beach_height(p)
        }
    }

    pub fn normal(&self, p: Vec2) -> Vec3 {
        let h = |d| self.elevation(p - d) - self.elevation(p + d);
        Vec3::new(h(Vec2::X * CELL), h(Vec2::Y * CELL), 2. * CELL).normalize()
    }

    pub fn wetness(&self, p: Vec2) -> f32 {
        interpolate(p, WIDTH, HEIGHT, CELL, |i| self.skin[i].wet)
    }

    pub fn compaction(&self, p: Vec2) -> f32 {
        interpolate(p, WIDTH, HEIGHT, CELL, |i| self.skin[i].packed)
    }

    pub(super) fn soil_response(&self, i: usize, wet: f32) -> SandResponse {
        self.surface_kind(i).response(wet, self.skin[i].packed)
    }
    pub fn response(&self, p: Vec2) -> SandResponse {
        self.material(p)
            .response(self.wetness(p), self.compaction(p))
    }

    pub fn version(&self) -> u64 {
        self.epoch
    }

    pub fn heights(&self) -> &[f32] {
        &self.z
    }

    pub fn film(&self, p: Vec2) -> f32 {
        interpolate(p, WIDTH, HEIGHT, CELL, |i| self.skin[i].film)
    }

    pub fn stored_water_m3(&self) -> f64 {
        self.skin
            .iter()
            .map(|s| {
                f64::from(s.wet) * f64::from(PORE_DEPTH) + f64::from(s.film) * f64::from(FILM_DEPTH)
            })
            .sum::<f64>()
            * f64::from(AREA)
    }

    pub fn film_at(&self, i: usize) -> f32 {
        self.skin[i].film
    }

    /// Interleaved shading attributes. Kept out of the triangle mesh.
    pub fn finish_at(&self, i: usize) -> [f32; 2] {
        let s = self.skin[i];
        [s.wet, s.churn]
    }

    /// Error in equivalent loose volume, m³. Count collapsed pore space as
    /// material in the densified bed. Compaction never produces spare grains.
    pub fn volume_error(&self) -> f64 {
        let delta: f64 = self
            .z
            .iter()
            .zip(&self.initial)
            .zip(&self.skin)
            .map(|((&z, &z0), s)| z as f64 - z0 as f64 + s.packed as f64)
            .sum();
        (delta + self.hanging_height()) * AREA as f64 + self.removed - self.deposited
    }

    pub fn net_transfer_m3(&self) -> f64 {
        self.removed - self.deposited
    }

    // Four sand samples per water column. Return the changes of bulk
    // material and pore fluid as equivalent depths over the water cell.
    pub(super) fn exchange_layer(&mut self, j: usize, amount: f32, depth: f32) -> (f32, f32) {
        let mut delta = 0.;
        let mut pores = 0.;
        for i in [j, j + 1, j + WIDTH, j + WIDTH + 1] {
            let before = self.z[i];
            let dz = amount.clamp(
                (self.initial[i] - before - 1.25).min(0.),
                (self.initial[i] - before + 2.).max(0.),
            );
            self.z[i] += dz.min(self.room(i));
            let moved = self.z[i] - before;
            if moved.abs() > 0. {
                if let Some(core) = self.strata.cores.get_mut(i) {
                    pores += core.exchange_sediment(moved, depth);
                }
                let t = (i / WIDTH / TILE) * COLS + i % WIDTH / TILE;
                self.dirty[t] = true;
                self.active[t] = self.active[t].max(2);
                delta += moved;
            }
        }
        if delta != 0. {
            self.epoch += 1;
            let v = delta as f64 * AREA as f64;
            if v < 0. {
                self.removed -= v;
            } else {
                self.deposited += v;
            }
        }
        (delta * 0.25, pores * 0.25)
    }

    pub(crate) fn take_changes(&mut self, mut visit: impl FnMut(usize, usize, usize)) {
        for (i, d) in self.dirty.iter_mut().enumerate() {
            if std::mem::take(d) {
                visit(i % COLS * TILE, i / COLS * TILE, TILE);
            }
        }
    }

    #[inline]
    fn touch(&mut self, i: usize, amount: f32) {
        let t = (i / WIDTH / TILE) * COLS + (i % WIDTH / TILE);
        self.dirty[t] = true;
        self.active[t] = 15;
        self.skin[i].churn = (self.skin[i].churn + amount.abs() * 55.).min(1.);
    }

    /// Interior nodes only. The apron and its joining row stay fixed.
    fn region(p: Vec2, r: f32) -> impl Iterator<Item = usize> {
        let g = (p + EXTENT) / CELL;
        let lo = (g - Vec2::splat(r / CELL)).max(Vec2::ONE).as_uvec2();
        let hi = (g + Vec2::splat(r / CELL))
            .min(Vec2::new((WIDTH - 2) as f32, (HEIGHT - 2) as f32))
            .as_uvec2();
        (lo.y as usize..=hi.y as usize)
            .flat_map(move |y| (lo.x as usize..=hi.x as usize).map(move |x| y * WIDTH + x))
    }

    /// Exchange loose grains with the hand, a rock coating, or a suspended load.
    /// The caller debits only the volume actually transferred.
    pub fn transfer(&mut self, p: Vec2, radius: f32, volume: f32) -> f32 {
        self.transfer_load(p, radius, volume, None).0
    }

    /// Returns signed (loose sand, pore water), both in cubic metres.
    /// A deep scoop is limited to the liquid actually present in the skin.
    pub(crate) fn transfer_load(
        &mut self,
        p: Vec2,
        radius: f32,
        volume: f32,
        wet: Option<f32>,
    ) -> (f32, f32) {
        if !Self::contains(p) || !volume.is_finite() || !radius.is_finite() || volume == 0. {
            return (0., 0.);
        }
        let r = radius.clamp(CELL * 1.5, 1.5);
        let kernel = |i| {
            (1. - Self::point(i).distance_squared(p) / (r * r))
                .max(0.)
                .powi(2)
        };
        let total: f32 = Self::region(p, r).map(kernel).sum();
        if total < 0.00001 {
            return (0., 0.);
        }
        let scale = volume.clamp(-0.2, 0.2) / (total * AREA);
        let mut moved = 0_f64;
        let mut liquid = 0_f64;
        for i in Self::region(p, r) {
            let dh = (scale * kernel(i)).clamp(-0.12, 0.12).clamp(
                (self.initial[i] - 1.25 - self.z[i]).min(0.),
                (self.initial[i] + 2. - self.z[i]).max(0.),
            );
            if dh.abs() < 1e-7 {
                continue;
            }
            let prev = self.z[i];
            self.z[i] += dh.min(self.room(i));
            let amount = self.z[i] - prev;
            self.shift_layer(i, amount, self.surface_kind(i));
            moved += amount as f64;
            if let Some(incoming) = wet {
                let s = &mut self.skin[i];
                let before = s.wet;
                let moisture = if amount < 0. { s.wet } else { incoming };
                s.wet = (s.wet + amount * LOAD_WATER * moisture / PORE_DEPTH).clamp(0., 1.);
                liquid += f64::from(s.wet - before) * f64::from(PORE_DEPTH);
            }
            self.touch(i, dh);
        }
        let v = moved * AREA as f64;
        if v < 0. {
            self.removed -= v;
        } else {
            self.deposited += v;
        }
        if v != 0. {
            self.epoch += 1;
        }
        (v as f32, (liquid * AREA as f64) as f32)
    }

    /// Pressure-limited sinkage. Use an elliptical paraboloid for the underside
    /// of the contact patch. The static bearing curve bounds repeated stamping.
    pub fn compress(&mut self, contact: Footprint, dt: f32) -> f32 {
        self.press(contact, dt, None)
    }

    pub(crate) fn press(
        &mut self,
        contact: Footprint,
        dt: f32,
        imprint: Option<&super::Imprint>,
    ) -> f32 {
        let Footprint {
            center,
            axis,
            radii,
            impulse,
            slip,
        } = contact;
        if !Self::contains(center)
            || !radii.is_finite()
            || !impulse.is_finite()
            || impulse <= 0.
            || !dt.is_finite()
            || dt <= 0.
            || !slip.is_finite()
        {
            return 0.;
        }
        let size = radii.clamp(Vec2::splat(CELL * 1.2), Vec2::splat(1.7));
        let major = size.max_element();
        let moving = (slip.length() * 1.4).min(1.);
        // A body rolling over its own berm must not shovel the same mass
        // into a progressively narrower ring on every new contact patch.
        let spread = if imprint.is_some() {
            1.58 - moving * 0.54
        } else {
            1.18 - moving * 0.68
        };
        let reach = major * (1. + spread);
        let axis = axis.try_normalize().unwrap_or(Vec2::X);
        let pressure = impulse / (dt * std::f32::consts::PI * size.x * size.y);
        let wet = self.wetness(center);
        // Capillary cohesion peaks in damp sand and falls at full saturation.
        let bearing = self.response(center).bearing_pa;
        let scale = (size.x * size.y).sqrt();
        let yield_depth = if imprint.is_some() { 0.58 } else { 0.70 };
        let depth = (scale * yield_depth).min(0.80) * pressure / (bearing + pressure);
        if depth < 0.00025 {
            return 0.;
        }
        let relax = (1. - (-dt * (9. + pressure * 0.00032)).exp()).min(0.7);
        let speed = slip.length();
        let side = slip.normalize_or_zero().perp();
        let kernel = |i| {
            let u = Self::point(i) - center;
            Vec2::new(axis.dot(u), axis.perp_dot(u)) / size
        };
        let rim = |i| {
            let d = kernel(i).length();
            let flank = side
                .dot((Self::point(i) - center).normalize_or_zero())
                .abs();
            // Slow loading spreads material further than a moving cutting edge.
            let f = (1. - ((d - 1. - 0.41 * spread) / (0.59 * spread)).powi(2)).max(0.);
            f * f * (1. + speed.min(4.) * flank * flank)
        };
        let mut removed = 0.;
        let mut rim_area = 0.;
        let mut edges = Vec::new();
        for i in Self::region(center, reach) {
            let r2 = kernel(i).length_squared();
            let target = match imprint {
                Some(profile) => profile.level(i) - depth,
                None if r2 < 1. => self.initial[i] - depth * (1. - r2),
                None => f32::INFINITY,
            };
            if !target.is_finite() || target > self.initial[i] + 0.012 {
                if r2 < (1. + spread).powi(2) {
                    let mut w = rim(i);
                    if imprint.is_some() {
                        // Favour loose space above undisturbed ground. Once a shoulder
                        // forms the displaced grains spread along it and downslope.
                        let excess = (self.z[i] - self.initial[i]).max(0.);
                        let thickness = (0.117 * scale).clamp(0.022, 0.111);
                        w /= 1. + (excess / thickness).powi(2);
                    }
                    if w > 0. && self.room(i).is_infinite() {
                        edges.push((i, w));
                        rim_area += w;
                    }
                }
                continue;
            }
            let dz = ((self.z[i] - target) * relax)
                .min(0.075)
                .min(self.z[i] - self.initial[i] + 1.75);
            if dz < 0.00008 {
                continue;
            }
            let densify = (dz * (0.14 - 0.07 * wet)).min((0.045 - self.skin[i].packed).max(0.));
            self.skin[i].packed += densify;
            self.z[i] -= dz;
            self.shift_layer(i, -dz, self.surface_kind(i));
            removed += dz - densify;
            self.touch(i, -dz);
        }
        if removed > 0. {
            if rim_area > 0.0001 {
                for (i, w) in edges {
                    let dh = removed / rim_area * w;
                    if dh > 0. {
                        self.z[i] += dh;
                        self.shift_layer(i, dh, self.surface_kind(i));
                        self.touch(i, dh);
                    }
                }
            } else {
                // Very narrow stamps at the boundary can miss the whole rim.
                self.removed += removed as f64 * AREA as f64;
            }
            self.epoch += 1;
        }
        removed * AREA
    }

    pub(crate) fn unstable(&self) -> bool {
        !self.strata.open.is_empty() || self.active.iter().any(|&a| a > 0)
    }

    /// Local mass-preserving avalanches. Alternate sweep direction to avoid
    /// a preferred side. Neighbours are activated by material crossing a tile.
    pub fn settle(&mut self) {
        self.settle_below(&[]);
    }

    /// Grains can slide down a bank into free space but cannot avalanche
    /// back through the solid body that made a depression. Clip each
    /// pair flux to the open vertical space before applying either side.
    pub(crate) fn settle_below(&mut self, roofs: &[super::Imprint]) {
        self.settle_bridges();
        let mut changed = false;
        for pass in 0..2 {
            for j in 0..self.active.len() {
                let t = if pass == 0 {
                    j
                } else {
                    self.active.len() - 1 - j
                };
                if self.active[t] == 0 {
                    continue;
                }
                self.active[t] -= 1;
                let x0 = t % COLS * TILE;
                let y0 = t / COLS * TILE;
                for k in 0..TILE * TILE {
                    let k = if pass == 0 { k } else { TILE * TILE - 1 - k };
                    let x = x0 + k % TILE;
                    let y = y0 + k / TILE;
                    if x == 0 || y == 0 {
                        continue;
                    }
                    let i = y * WIDTH + x;
                    let wet = self.skin[i].wet;
                    let slope = CELL * self.soil_response(i, wet).repose;
                    let step = if pass == 0 { 1 } else { -1 };
                    let dirs = [
                        step,
                        step * WIDTH as isize,
                        step * (WIDTH as isize + 1),
                        step * (WIDTH as isize - 1),
                    ];
                    let count = if self.strata.cores.is_empty() { 2 } else { 4 };
                    for (edge, &d) in dirs[..count].iter().enumerate() {
                        let nb = i.wrapping_add_signed(d);
                        let diff = self.z[i] - self.z[nb];
                        let slope = if edge >= 2 {
                            slope * std::f32::consts::SQRT_2
                        } else {
                            slope
                        };
                        if diff.abs() <= slope + 0.0001
                            || nb % WIDTH == 0
                            || nb % WIDTH == WIDTH - 1
                            || !(WIDTH..WIDTH * (HEIGHT - 1)).contains(&nb)
                        {
                            continue;
                        }
                        let mut flow = (diff - diff.signum() * slope) * 0.32;
                        let down = if flow > 0. { nb } else { i };
                        let up = if flow > 0. { i } else { nb };
                        let clearance = self.room(down);
                        // A cut does not expose a path *through* a supported roof.
                        if clearance.is_finite() && diff.abs() > clearance {
                            continue;
                        }
                        let available = (self.z[up] - self.initial[up] + 1.75)
                            .max(0.)
                            .min(clearance);
                        flow = flow.clamp(-available, available);
                        for solid in roofs {
                            let space = (solid.bottom_at(down) - self.z[down]).max(0.);
                            flow = flow.clamp(-space, space);
                        }
                        if flow == 0. {
                            continue;
                        }
                        flow = self.slide(up, down, flow.abs()).copysign(flow);
                        if flow == 0. {
                            continue;
                        }
                        self.z[i] -= flow;
                        self.z[nb] += flow;
                        self.touch(i, flow);
                        self.touch(nb, flow);
                        changed = true;
                    }
                }
            }
        }
        if changed {
            self.epoch += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn intermediate_wetness_supports_a_heavier_load_and_steeper_pile() {
        let point = Vec2::new(0., -3.1);
        let trial = |wet: f32| {
            let mut g = Ground::default();
            for s in &mut g.skin {
                s.wet = wet;
            }
            let response = g.response(point);
            for _ in 0..16 {
                g.compress(
                    Footprint {
                        center: point,
                        axis: Vec2::X,
                        radii: Vec2::splat(0.3),
                        impulse: 32.,
                        slip: Vec2::ZERO,
                    },
                    1. / 60.,
                );
                g.settle();
            }
            let depth = beach_height(point) - g.elevation(point);
            let top = point + Vec2::X * 1.5;
            g.transfer(top, 0.11, 0.0024);
            for _ in 0..30 {
                g.settle();
            }
            let mound = g.elevation(top) - beach_height(top);
            eprintln!(
                "moisture={wet} indentation_mm={:.2} pile_mm={:.2} slope={:.3} friction={:.3}",
                depth * 1e3,
                mound * 1e3,
                response.repose,
                response.friction
            );
            (response, depth, mound)
        };
        let (dry, a, d) = trial(0.);
        let (damp, b, e) = trial(0.33);
        let (flooded, c, f) = trial(1.);
        assert!(b < a && a < c, "penetration {a} {b} {c}");
        assert!(e > d && d > f, "height {d} {e} {f}");
        assert!(damp.friction > dry.friction && dry.friction > flooded.friction);
        assert!(
            damp.erosion_speed_mps > dry.erosion_speed_mps
                && dry.erosion_speed_mps > flooded.erosion_speed_mps
        );
    }

    #[test]
    fn carrying_and_avalanches_conserve_material() {
        let mut g = Ground::default();
        let a = Vec2::new(-1., -2.);
        let b = Vec2::new(0.5, -1.);
        let (before, old) = (g.elevation(a), g.elevation(b));
        let v = -g.transfer(a, 0.19, -0.003);
        assert!(v > 0.002, "{v}");
        let mut stash = v;
        for _ in 0..20 {
            stash -= g.transfer(b, 0.12, stash.min(0.00025));
            g.settle();
        }
        assert!(stash.abs() < 1e-6);
        assert!(g.elevation(a) < before - 0.03);
        assert!(g.elevation(b) > old + 0.04);
        assert!(g.volume_error().abs() < 1e-6);
    }

    #[test]
    fn moving_load_leaves_a_bounded_groove_and_lateral_berms() {
        let mut g = Ground::default();
        let p = Vec2::new(0., -2.);
        let f = Footprint {
            center: p,
            axis: Vec2::X,
            radii: Vec2::splat(0.56),
            impulse: 285.,
            slip: Vec2::X * 2.,
        };
        let dt = 1. / 60.;
        for i in 0..230 {
            g.compress(
                Footprint {
                    center: p + Vec2::X * (i as f32 / 60. - 2.).min(0.),
                    ..f
                },
                dt,
            );
            g.settle();
        }
        assert!(g.elevation(p) < beach_height(p) - 0.21);
        assert!(g.elevation(p - Vec2::X) < beach_height(p - Vec2::X) - 0.1);
        let flank = p + Vec2::Y * 0.73;
        assert!(g.elevation(flank) > beach_height(flank) + 0.04);
        assert!(g.compaction(p) > 0.);
        let z = g.elevation(p);
        for _ in 0..60 {
            g.compress(f, dt);
            g.settle();
        }
        assert!((g.elevation(p) - z).abs() < 0.002);
        assert!(g.volume_error().abs() < 0.00005, "{}", g.volume_error());
    }
}
