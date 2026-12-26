use super::{EXTENT, interpolate};
use crate::{Vec2, Vec3};

pub const WIDTH: usize = 513;
pub const HEIGHT: usize = 449;
pub const CELL: f32 = 0.04;
const AREA: f32 = CELL * CELL;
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
    let ridge = (x * 8. + y * 34. + 2.4 * (x * 1.6 + y).sin() + (x * 3. - y * 6.).cos()).sin();
    let exposure = (-y * 0.53 - 0.82 + 0.38 * (0.6 * x + 1.42 * y).sin()).clamp(0., 1.);
    slope + bars + 0.0016 * ridge * exposure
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

#[derive(Default, Debug, Clone, Copy)]
pub(super) struct Surface {
    pub wet: f32,
    pub churn: f32,
    pub packed: f32,
}

#[derive(Debug, Clone)]
pub struct Ground {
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
            skin: z
                .iter()
                .map(|&h| Surface {
                    wet: ((0.29 - h) * 3.3).clamp(0., 1.),
                    ..Default::default()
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

    pub fn version(&self) -> u64 {
        self.epoch
    }

    pub fn heights(&self) -> &[f32] {
        &self.z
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
        delta * AREA as f64 + self.removed - self.deposited
    }

    pub fn net_transfer_m3(&self) -> f64 {
        self.removed - self.deposited
    }

    // Four sand samples per water column. Return the actual mean thickness
    // exchanged; local and ledger updates use the same rounded height change.
    pub(super) fn exchange_layer(&mut self, j: usize, amount: f32) -> f32 {
        let mut delta = 0.;
        for i in [j, j + 1, j + WIDTH, j + WIDTH + 1] {
            let before = self.z[i];
            let dz = amount.clamp(
                (self.initial[i] - before - 1.25).min(0.),
                (self.initial[i] - before + 2.).max(0.),
            );
            self.z[i] += dz;
            let moved = self.z[i] - before;
            if moved.abs() > 0. {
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
        delta * 0.25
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
        if !Self::contains(p) || !volume.is_finite() || !radius.is_finite() || volume == 0. {
            return 0.;
        }
        let r = radius.clamp(CELL * 1.5, 1.5);
        let kernel = |i| {
            (1. - Self::point(i).distance_squared(p) / (r * r))
                .max(0.)
                .powi(2)
        };
        let total: f32 = Self::region(p, r).map(kernel).sum();
        if total < 0.00001 {
            return 0.;
        }
        let scale = volume.clamp(-0.2, 0.2) / (total * AREA);
        let mut moved = 0_f64;
        for i in Self::region(p, r) {
            let dh = (scale * kernel(i)).clamp(-0.12, 0.12).clamp(
                (self.initial[i] - 1.25 - self.z[i]).min(0.),
                (self.initial[i] + 2. - self.z[i]).max(0.),
            );
            if dh.abs() < 1e-7 {
                continue;
            }
            let prev = self.z[i];
            self.z[i] += dh;
            moved += (self.z[i] - prev) as f64;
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
        v as f32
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
        let spread = 1.18 - moving * 0.68;
        let reach = major * (1. + spread);
        let axis = axis.try_normalize().unwrap_or(Vec2::X);
        let pressure = impulse / (dt * std::f32::consts::PI * size.x * size.y);
        let wet = self.wetness(center);
        // Capillary cohesion peaks in damp sand and falls at full saturation.
        let bearing = 4400. + 6500. * (4. * wet * (1. - wet));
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
                    let w = rim(i);
                    if w > 0. {
                        edges.push((i, w));
                        rim_area += w;
                    }
                }
                continue;
            }
            let dz = ((self.z[i] - target) * relax).min(0.075);
            if dz < 0.00008 {
                continue;
            }
            let densify = (dz * (0.14 - 0.07 * wet)).min((0.045 - self.skin[i].packed).max(0.));
            self.skin[i].packed += densify;
            self.z[i] -= dz;
            removed += dz - densify;
            self.touch(i, -dz);
        }
        if removed > 0. {
            if rim_area > 0.0001 {
                for (i, w) in edges {
                    let dh = removed / rim_area * w;
                    if dh > 0. {
                        self.z[i] += dh;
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

    /// Local mass-preserving avalanches. Alternate sweep direction to avoid
    /// a preferred side. Neighbours are activated by material crossing a tile.
    pub fn settle(&mut self) {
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
                    let slope = CELL * (0.61 + 1.12 * wet * (1. - wet));
                    let step = if pass == 0 { 1 } else { -1 };
                    for d in [step, step * WIDTH as isize] {
                        let nb = i.wrapping_add_signed(d);
                        let diff = self.z[i] - self.z[nb];
                        if diff.abs() <= slope + 0.0001
                            || nb % WIDTH == 0
                            || nb % WIDTH == WIDTH - 1
                            || !(WIDTH..WIDTH * (HEIGHT - 1)).contains(&nb)
                        {
                            continue;
                        }
                        let flow = (diff - diff.signum() * slope) * 0.32;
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
