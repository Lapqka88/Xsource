//! Local velocity perturbations (m/s) and relative heat around gas sources.
//! Coarse semi-Lagrangian transport at 30 Hz. No air grid in an idle world.
//! The pressure front and the ballistic solver remain independent of this LOD.
use super::{FIXED_STEP, Simulation, Vec2, Vec3};
use crate::Vec4;

const SIDE: usize = 13;
const SLICE: usize = SIDE * SIDE;
const CELLS: usize = SLICE * SIDE;
const STEP: f32 = 0.5;
const DT: f32 = FIXED_STEP * 2.;
const MAX_FIELDS: usize = 4;
const MID: f32 = (SIDE - 1) as f32 * 0.5;

#[derive(Clone, Debug, Default)]
pub(super) struct Air {
    fields: Vec<Field>,
}

#[derive(Clone, Debug)]
struct Field {
    origin: Vec3,
    gas: Vec<Vec4>,
    next: Vec<Vec4>,
    bed: [f32; SLICE],
    ttl: u8,
    refresh: u8,
}

fn index(x: usize, y: usize, z: usize) -> usize {
    x + SIDE * y + SLICE * z
}

fn sample(data: &[Vec4], p: Vec3) -> Vec4 {
    // Open boundaries. NaNs and out-of-range points never reach the indices.
    if !(p.cmpge(Vec3::ZERO) & p.cmplt(Vec3::splat(2. * MID))).all() {
        return Vec4::ZERO;
    }
    let i = index(p.x as usize, p.y as usize, p.z as usize);
    let t = p - p.floor();
    let row = |j: usize| data[j].lerp(data[j + 1], t.x);
    row(i)
        .lerp(row(i + SIDE), t.y)
        .lerp(row(i + SLICE).lerp(row(i + SLICE + SIDE), t.y), t.z)
}

impl Field {
    fn new(p: Vec3) -> Self {
        Self {
            origin: p - Vec3::splat(STEP * MID) + Vec3::Z,
            gas: vec![Vec4::ZERO; CELLS],
            next: vec![Vec4::ZERO; CELLS],
            bed: [f32::NEG_INFINITY; SLICE],
            ttl: 0,
            refresh: 0,
        }
    }

    fn inject(&mut self, p: Vec3, radius: f32, jet: Vec3, expansion: f32, heat: f32) {
        let c = (p - self.origin) / STEP;
        let r = radius / STEP;
        let lo = (c - Vec3::splat(r)).ceil().max(Vec3::ZERO).as_uvec3();
        let hi = (c + Vec3::splat(r)).min(Vec3::splat(2. * MID)).as_uvec3();
        for z in lo.z..=hi.z {
            for y in lo.y..=hi.y {
                for x in lo.x..=hi.x {
                    let offset = Vec3::new(x as f32, y as f32, z as f32) - c;
                    let w = 1. - offset.length_squared() / (r * r);
                    if w > 0. {
                        let j = index(x as usize, y as usize, z as usize);
                        let v = self.gas[j]
                            + (jet + offset.normalize_or_zero() * expansion).extend(heat) * (w * w);
                        self.gas[j] = v.truncate().clamp_length_max(12.).extend(v.w.min(1.));
                    }
                }
            }
        }
    }

    fn advance(&mut self, wind: Vec3, rain: f32, ground: &impl Fn(Vec2) -> f32) {
        if self.refresh == 0 {
            for (i, floor) in self.bed.iter_mut().enumerate() {
                let xy = Vec2::new((i % SIDE) as f32, (i / SIDE) as f32);
                *floor = (ground(self.origin.truncate() + xy * STEP) - self.origin.z) / STEP;
            }
            self.refresh = 6;
        }
        self.refresh -= 1;
        let cooling = (-DT * (0.95 + 3.2 * rain)).exp();
        let drag = (-DT * 1.45).exp();
        for z in 0..SIDE {
            for y in 0..SIDE {
                for x in 0..SIDE {
                    let i = index(x, y, z);
                    let height = z as f32 - self.bed[i % SLICE];
                    if height < 0. {
                        self.next[i] = Vec4::ZERO;
                        continue;
                    }
                    let grid = Vec3::new(x as f32, y as f32, z as f32);
                    let drift = self.gas[i].truncate() + wind * 0.55;
                    let parcel = sample(&self.gas, grid - drift * (DT / STEP));
                    let mut velocity = parcel.truncate() * drag;
                    velocity.z += parcel.w * DT * 7.5;
                    if height < 1. {
                        velocity.z = velocity.z.max(0.);
                    }
                    self.next[i] = velocity.extend(parcel.w * cooling);
                }
            }
        }
        std::mem::swap(&mut self.next, &mut self.gas);
        self.ttl -= 1;
    }
}

impl Air {
    pub(super) fn at(&self, p: Vec3) -> Vec4 {
        let mut gas = Vec4::ZERO;
        for f in &self.fields {
            let g = (p - f.origin) / STEP;
            let edge = MID - (g - Vec3::splat(MID)).abs().max_element();
            if edge > 0. {
                gas += sample(&f.gas, g) * edge.min(1.);
            }
        }
        gas.truncate().clamp_length_max(12.).extend(gas.w.min(1.))
    }

    fn source(&mut self, p: Vec3, ticks: u8, priority: bool) -> Option<&mut Field> {
        if !p.is_finite() {
            return None;
        }
        let center = p + Vec3::Z;
        let slot = if let Some(i) = self.fields.iter().position(|f| {
            (center - (f.origin + Vec3::splat(MID * STEP)))
                .abs()
                .max_element()
                < 1.45
        }) {
            i
        } else if self.fields.len() < MAX_FIELDS {
            self.fields.push(Field::new(p));
            self.fields.len() - 1
        } else if priority {
            let i = self.fields.iter().enumerate().min_by_key(|(_, f)| f.ttl)?.0;
            let f = &mut self.fields[i];
            f.origin = center - Vec3::splat(MID * STEP);
            f.gas.fill(Vec4::ZERO);
            f.ttl = 0;
            f.refresh = 0;
            i
        } else {
            return None;
        };
        let f = &mut self.fields[slot];
        f.ttl = f.ttl.max(ticks);
        Some(f)
    }

    pub(super) fn blast(&mut self, p: Vec3, size: f32, rise: f32) {
        if let Some(f) = self.source(p, 105, true) {
            f.refresh = 0;
            f.inject(p, 2.2 * size, Vec3::Z * rise, 9. * size, 1.4);
        }
    }

    pub(super) fn muzzle(&mut self, p: Vec3, jet: Vec3, scale: f32) {
        if let Some(f) = self.source(p, 28, true) {
            f.inject(p, 0.54 + 4. * scale, jet, scale * 9., scale * 4.);
        }
    }

    // Only disturb existing parcels along the travelled (clipped) segment.
    pub(super) fn wake(&mut self, a: Vec3, b: Vec3, axis: Vec3, power: f32) {
        if self.fields.is_empty() {
            return;
        }
        let count = ((b - a).length() / STEP).ceil().clamp(1., 24.) as usize;
        for i in 0..count {
            let p = a.lerp(b, (i as f32 + 0.5) / count as f32);
            for f in &mut self.fields {
                if (p - f.origin - Vec3::splat(MID * STEP)).abs().max_element() < MID * STEP {
                    f.inject(p, 0.64, axis * power, power * 0.77, 0.);
                }
            }
        }
    }

    pub(super) fn step(&mut self, sim: &Simulation, wind: Vec3, fires: &[super::Fire]) {
        let sources = fires
            .iter()
            .map(|f| (f.pos, f.heat))
            .chain(sim.structures.burning());
        for (p, heat) in sources {
            if heat > 0.01
                && let Some(f) = self.source(p, 42, false)
            {
                f.inject(
                    p + Vec3::Z * 0.25,
                    0.94,
                    Vec3::ZERO,
                    0.,
                    heat.min(1.) * 4. * DT,
                );
            }
        }
        let rain = sim.wilderness.as_ref().map_or(0., |w| w.air.rain());
        let ground = |xy| {
            sim.wilderness.as_ref().map_or(f32::NEG_INFINITY, |w| {
                let bed = w.surface(xy);
                bed.h.max(bed.water)
            })
        };
        self.fields.retain_mut(|f| {
            f.advance(wind, rain, &ground);
            f.ttl > 0
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hot_air_rises_cools_in_rain_and_stops_at_the_surface() {
        let mut dry = Field::new(Vec3::ZERO);
        dry.inject(Vec3::ZERO, 1.8, Vec3::ZERO, 0., 1.);
        let mut wet = dry.clone();
        for _ in 0..8 {
            dry.advance(Vec3::ZERO, 0., &|_| 0.);
            wet.advance(Vec3::ZERO, 1., &|_| 0.);
        }
        let center = index(6, 6, 4);
        assert!(dry.gas[center].z > 0.);
        assert!(dry.gas[center].w > wet.gas[center].w);
        assert_eq!(dry.gas[center - SLICE], Vec4::ZERO);
        assert!(dry.gas[center + SLICE].w > 0.);
    }

    #[test]
    fn wake_moves_air_only_along_the_clipped_path() {
        let mut air = Air::default();
        air.source(Vec3::ZERO, 30, true).unwrap();
        air.wake(-Vec3::X, Vec3::X, Vec3::X, 1.);
        assert!(air.at(Vec3::ZERO).x > 0.4);
        assert_eq!(air.at(Vec3::X * 2.), Vec4::ZERO);
        assert_eq!(air.at(Vec3::Y * 2.), Vec4::ZERO);
        assert_eq!(air.at(Vec3::NAN), Vec4::ZERO);
    }

    #[test]
    fn volleys_share_a_fixed_budget_then_release_the_grids() {
        let sim = Simulation::start(&crate::Scene::empty_level());
        let mut air = Air::default();
        for i in 0..16 {
            air.blast(Vec3::X * i as f32 * 8., 1., 1.);
        }
        assert_eq!(air.fields.len(), MAX_FIELDS);
        assert_eq!(air.at(Vec3::ZERO), Vec4::ZERO);
        let end = Vec3::X * 120.;
        for _ in 0..40 {
            air.muzzle(end, Vec3::X * 4., 0.1);
        }
        assert!(air.at(end).truncate().length() <= 12.);
        assert_eq!(air.at(end).w, 1.);
        for _ in 0..105 {
            air.step(&sim, Vec3::X, &[]);
        }
        assert!(air.fields.is_empty());
    }
}
