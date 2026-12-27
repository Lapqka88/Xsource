//! Water exposure in body-local metres. A short-lived specular film and
//! slower dampening travel with the solid, even when it turns upside down.
use super::Immersion;
use crate::{Vec2, Vec3};
use rapier3d::prelude::Pose;

pub const MAX_SAMPLES: usize = 262_144;

#[derive(Clone, Debug, Default)]
pub struct WetMap {
    pub half: Vec3,
    pub size: usize,
    /// Dampness, then film coverage. Both channels are unitless [0,1].
    pub samples: Vec<Vec2>,
    pub peak: f32,
}

impl WetMap {
    pub(super) fn allocate(&mut self, extent: Vec3, available: &mut usize) {
        let half = extent.max(Vec3::splat(0.005)) * 1.07;
        let size: usize = match half.max_element() {
            x if x > 0.53 => 21,
            x if x > 0.205 => 15,
            x if x > 0.074 => 9,
            _ => 5,
        };
        let count = size.pow(3);
        if count <= *available && half.is_finite() {
            *available -= count;
            self.size = size;
            self.half = half;
            self.samples.resize(count, Vec2::ZERO);
        }
    }

    pub fn at(&self, local_m: Vec3) -> Vec2 {
        let n = self.size;
        if n < 2 || !local_m.is_finite() {
            return Vec2::ZERO;
        }
        let v = ((local_m / self.half) * 0.5 + Vec3::splat(0.5)).clamp(Vec3::ZERO, Vec3::ONE)
            * (n - 1) as f32;
        let l = v.as_uvec3().min(glam::UVec3::splat((n - 2) as u32));
        let f = v - l.as_vec3();
        let start = (l.x as usize) + n * (l.y as usize + n * l.z as usize);
        let edge = |i: usize| self.samples[i].lerp(self.samples[i + 1], f.x);
        let plane = |i: usize| edge(i).lerp(edge(i + n), f.y);
        plane(start).lerp(plane(start + n * n), f.z)
    }

    /// A finite parcel contacts the local surface. The two samples encode
    /// wet area, not stored mass. Unabsorbed liquid continues as runoff.
    pub(super) fn splash(&mut self, local: Vec3, kg: f32) {
        let n = self.size;
        if n < 2 || !local.is_finite() || !(kg.is_finite() && kg > 0.) {
            return;
        }
        let delta = 2. * self.half / (n - 1) as f32;
        let size = delta.max(Vec3::splat(0.039)) * 1.81;
        let dose = (kg * 92.).min(1.);
        let mid = ((local + self.half) / delta).clamp(Vec3::ZERO, Vec3::splat((n - 1) as f32));
        let lo = (mid - size / delta).max(Vec3::ZERO).as_uvec3();
        let hi = (mid + size / delta)
            .min(Vec3::splat((n - 1) as f32))
            .as_uvec3();
        for z in lo.z..=hi.z {
            for y in lo.y..=hi.y {
                for x in lo.x..=hi.x {
                    let at = Vec3::new(x as f32, y as f32, z as f32) * delta - self.half;
                    let f = (1. - ((at - local) / size).length_squared()).max(0.);
                    let s = &mut self.samples[x as usize + n * (y as usize + n * z as usize)];
                    *s = (*s + Vec2::new(0.73, 1.28) * (dose * f)).min(Vec2::ONE);
                    self.peak = self.peak.max(s.x);
                }
            }
        }
    }

    /// Approximate the outside free surface by a plane fitted at the rim.
    /// This also works above dry cells occupied by the stone itself.
    pub(super) fn expose(
        &mut self,
        pose: Pose,
        water: &Immersion,
        slope: Vec2,
        bed: Vec2,
        dt: f32,
    ) {
        let n = self.size;
        if n < 2 {
            return;
        }
        let wet = water.fraction > 0.;
        let damp_bed = bed.y > 0.01;
        if self.peak <= 0. && !wet && !damp_bed {
            return;
        }
        let spacing = 2. * self.half / (n - 1) as f32;
        let corner = pose * (-self.half);
        let dx = pose.rotation * (Vec3::X * spacing.x);
        let dy = pose.rotation * (Vec3::Y * spacing.y);
        let dz = pose.rotation * (Vec3::Z * spacing.z);
        let surface = |p: Vec3| {
            water.waterline_m - p.z + slope.dot(p.truncate() - pose.translation.truncate())
        };
        let delta = |d: Vec3| slope.dot(d.truncate()) - d.z;
        let margin =
            0.005 + 0.013 * water.velocity.length().min(2.) + 0.027 * water.impact_mps.min(3.);
        let rate = dt * (0.092 + water.velocity.length() * 0.008);
        let mut peak = 0_f32;
        for (row, data) in self.samples.chunks_exact_mut(n).enumerate() {
            let from = corner + dy * (row % n) as f32 + dz * (row / n) as f32;
            let top = surface(from);
            for (x, a) in data.iter_mut().enumerate() {
                let d = top + delta(dx) * x as f32;
                let coverage = if wet {
                    ((d + margin) * 75.).clamp(0., 1.)
                } else {
                    0.
                };
                let soil = if damp_bed {
                    let z = from.z + dx.z * x as f32;
                    ((bed.x + 0.016 - z) * 41.).clamp(0., 1.) * bed.y * 0.68
                } else {
                    0.
                };
                a.x = (a.x - dt * 0.015).max(coverage).max(soil);
                a.y = (a.y - rate).max(coverage);
                peak = peak.max(a.x);
            }
        }
        self.peak = peak;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Quat;

    #[test]
    fn wet_band_turns_with_the_rock_and_loses_gloss_before_drying() {
        let mut map = WetMap::default();
        let mut budget = MAX_SAMPLES;
        map.allocate(Vec3::splat(0.43), &mut budget);
        assert!(budget < MAX_SAMPLES);
        let wet = Immersion {
            waterline_m: 0.,
            fraction: 0.5,
            ..Default::default()
        };
        let low = Vec3::new(0.2, 0., -0.21);
        let high = -low;
        map.expose(
            Pose::IDENTITY,
            &wet,
            Vec2::new(0.16, 0.),
            Vec2::ZERO,
            1. / 60.,
        );
        assert!(map.at(low).min_element() > 0.99);
        assert!(map.at(high).max_element() < 0.001);
        let pose = Pose::from_parts(Vec3::Z * 2., Quat::from_rotation_x(std::f32::consts::PI));
        assert!((pose * low).z > (pose * high).z);
        for _ in 0..660 {
            map.expose(
                pose,
                &Immersion::default(),
                Vec2::ZERO,
                Vec2::ZERO,
                1. / 60.,
            );
        }
        assert!(map.at(low).x > 0.76 && map.at(low).y < 0.03);
        assert_eq!(map.at(high), Vec2::ZERO);
        for _ in 0..160 {
            map.expose(pose, &Immersion::default(), Vec2::ZERO, Vec2::ZERO, 0.5);
        }
        assert_eq!(map.peak, 0.);
    }
}
