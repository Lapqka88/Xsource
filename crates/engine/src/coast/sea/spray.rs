//! Water parcels leaving a breaking shallow-water front. The volume and
//! horizontal momentum of every parcel come from an actual source column.
//! The parent surface remains a single-valued depth field.
use super::*;
const CAPACITY: usize = 4096;

#[derive(Clone, Copy, Debug)]
pub struct Droplet {
    pub position: Vec3,
    pub velocity: Vec3,
    pub volume_m3: f32,
    pub seed: f32,
}
impl Droplet {
    pub fn radius(&self) -> f32 {
        (self.volume_m3 * 0.23873241).cbrt()
    }
}

impl Sea {
    pub fn droplets(&self) -> &[Droplet] {
        &self.spray
    }
    pub fn airborne_m3(&self) -> f64 {
        self.spray.iter().map(|p| f64::from(p.volume_m3)).sum()
    }
    pub(super) fn splash(&mut self, dt: f32) {
        let mut air = std::mem::take(&mut self.spray);
        air.retain_mut(|p| {
            let x = p.position.truncate();
            let relative = p.velocity - self.wind.extend(0.);
            let drag = 0.00021 / p.radius().max(0.001);
            p.velocity -= Vec3::Z * (dt * GRAVITY);
            p.velocity -= relative * (dt * drag * relative.length()).min(0.36);
            p.position += p.velocity * dt;
            let mut here = p.position.truncate();
            if !Ground::contains(here) {
                if self.edges.is_some() {
                    self.exchange -= f64::from(p.volume_m3);
                    return false;
                }
                here = x.clamp(-EXTENT, EXTENT);
            } else if p.position.z > self.sample(here).surface + 0.001 {
                return true;
            }
            let ij = ((here + EXTENT) / DX).round().as_uvec2();
            let k = (ij.y as usize).min(H - 1) * W + (ij.x as usize).min(W - 1);
            let dz = p.volume_m3 / AREA;
            let water = &mut self.cells[k];
            water.depth += dz;
            self.q[k] += p.velocity.truncate() * dz;
            water.foam = (water.foam
                + dz * 0.031 * (-p.velocity.z).max(0.) / water.depth.max(0.006))
            .clamp(0., 1.);
            false
        });
        // Four staggered passes inspect the entire free surface in 67 ms.
        // Energy must come from a moving bore or an impact, never a dry bank.
        let stride = 4usize;
        let phase = self.tick as usize % stride;
        for i in (W + 1 + phase..N - W - 1).step_by(stride) {
            if air.len() >= CAPACITY {
                break;
            }
            let c = self.cells[i];
            if c.depth < 0.008
                || c.foam < 0.065
                || self.cover[i] > 0.05
                || i.is_multiple_of(W)
                || (i + 1).is_multiple_of(W)
            {
                continue;
            }
            let u = self.q[i] / c.depth;
            let speed = u.length();
            if speed < 0.43 {
                continue;
            }
            let slope = Vec2::new(
                self.cells[i - 1].level() - self.cells[i + 1].level(),
                self.cells[i - W].level() - self.cells[i + W].level(),
            ) / (2. * DX);
            let breaking = (slope.dot(u) / speed).max(0.);
            let froude = speed / (GRAVITY * c.depth).sqrt();
            let energy =
                ((breaking - 0.09) * 1.58 + (froude - 1.42).max(0.) * 0.17).clamp(0., 1.7) * c.foam;
            if energy <= 0.01 {
                continue;
            }
            let seed = crate::wild::hash(self.tick as u32, i as i32, 3791);
            let f = |k| crate::wild::unit(crate::wild::hash(seed, k, 80));
            if f(0) > energy * 0.83 {
                continue;
            }
            let radius = 0.0021 + 0.0077 * f(1).powi(2);
            let amount = 4.18879 * radius.powi(3) / AREA;
            let col = &mut self.cells[i];
            let h = col.depth;
            col.depth -= (h * 0.023).min(amount);
            let actual = h - col.depth;
            if actual <= 0. {
                continue;
            }
            let dir = u / speed;
            let kick = speed.min(5.2) * energy.min(0.91).sqrt();
            let horizontal = u * (0.66 + 0.51 * f(3)) + dir.perp() * (f(4) - 0.5) * kick;
            let velocity = horizontal.extend((0.2 + 0.66 * f(5)) * kick);
            self.q[i] -= velocity.truncate() * actual;
            let origin = Self::point(i) + (Vec2::new(f(6), f(7)) - Vec2::splat(0.5)) * DX;
            air.push(Droplet {
                position: origin.extend(c.level() + 0.008),
                velocity,
                volume_m3: actual * AREA,
                seed: f(8),
            });
        }
        self.spray = air;
    }
}
