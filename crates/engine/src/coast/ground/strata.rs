//! Sparse cut cells in SI units. A core stores occupied vertical intervals
//! relative to its generated surface. Adjacent runs can touch or have air
//! between them. The 2D water bed follows the first open interval.
mod pages;
mod seepage;
use super::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum Soil {
    #[default]
    BeachSand,
    RiverSand,
    Chernozem,
    Clay,
    Loam,
    Gravel,
    Scree,
    Stony,
    Forest,
    Peat,
    Silt,
    Mud,
    Topsoil,
    Parent,
}

#[derive(Clone, Copy, Debug)]
pub struct SoilLaw {
    /// Grain density in kg/m³, void fraction and dry friction angle.
    pub density: f32,
    pub porosity: f32,
    pub friction_deg: f32,
    pub cohesion_pa: f32,
    pub permeability_mps: f32,
    pub bearing_pa: f32,
}

impl Soil {
    pub fn label(self) -> &'static str {
        [
            "Пляжный песок",
            "Речной песок",
            "Чернозём",
            "Глина",
            "Суглинок",
            "Гравий",
            "Щебень",
            "Каменистый грунт",
            "Лесная почва",
            "Торф",
            "Ил",
            "Грязь",
            "Плодородный слой",
            "Материнская порода",
        ][self as usize]
    }
    /// Game parameters. Saturation and compaction modify this reference state.
    pub fn law(self) -> SoilLaw {
        let (density, porosity, friction_deg, cohesion_pa, permeability_mps, bearing_pa) =
            match self {
                Self::BeachSand => (2650., 0.411, 31.4, 0., 0.0015, 4400.),
                Self::RiverSand => (2660., 0.39, 33., 35., 0.0011, 4900.),
                Self::Chernozem => (2350., 0.53, 30., 1650., 0.00015, 8200.),
                Self::Clay => (2710., 0.44, 23., 6200., 0.000002, 21000.),
                Self::Loam => (2630., 0.46, 29., 2900., 0.000052, 13800.),
                Self::Gravel => (2670., 0.35, 37., 0., 0.019, 18600.),
                Self::Scree => (2700., 0.38, 42., 110., 0.013, 24500.),
                Self::Stony => (2690., 0.32, 39., 3400., 0.00076, 32400.),
                Self::Forest => (2110., 0.58, 35., 2150., 0.00044, 7600.),
                Self::Peat => (1640., 0.78, 31., 1200., 0.00038, 3500.),
                Self::Silt => (2640., 0.49, 26., 850., 0.000021, 6300.),
                Self::Mud => (2490., 0.60, 17., 440., 0.000042, 2200.),
                Self::Topsoil => (2340., 0.56, 32., 1400., 0.00023, 7200.),
                Self::Parent => (2730., 0.16, 49., 50000., 0.0000006, 166000.),
            };
        SoilLaw {
            density,
            porosity,
            friction_deg,
            cohesion_pa,
            permeability_mps,
            bearing_pa,
        }
    }
    pub fn bulk_density(self) -> f32 {
        let l = self.law();
        l.density * (1. - l.porosity)
    }
    fn strength(self, wet: f32) -> f32 {
        let l = self.law();
        let bond = 6.75 * wet * (1. - wet).powi(2);
        l.cohesion_pa * (1. - 0.89 * wet.powi(3)) + bond * 1280.
    }
    pub(super) fn response(self, wet: f32, packed: f32) -> SandResponse {
        let mut a = SandResponse::from_moisture(wet, packed);
        if self == Self::BeachSand {
            return a;
        }
        let l = self.law();
        let mu = l.friction_deg.to_radians().tan();
        a.repose =
            mu * (1. - 0.32 * a.saturated) + 0.26 * a.bond + self.strength(wet) / 3700. + packed;
        a.friction *= mu / 0.61;
        a.bearing_pa =
            (l.bearing_pa + 4800. * a.bond + packed * 29000.) * (1. - 0.68 * a.saturated);
        a.erosion_speed_mps *= (l.bearing_pa / 4400.).sqrt() * (1. - 0.37 * a.saturated);
        a
    }
    pub(crate) fn habitat(a: crate::wild::Sample) -> Self {
        if a.rock > 0.74 {
            Self::Scree
        } else if a.rock > 0.51 {
            Self::Stony
        } else if a.water < 0.015 && a.h < 2.8 {
            Self::BeachSand
        } else if a.h < a.water - 0.8 {
            Self::Silt
        } else if a.h < a.water + 0.38 {
            if a.rock > 0.32 {
                Self::Gravel
            } else {
                Self::RiverSand
            }
        } else if a.wet > 0.89 {
            Self::Peat
        } else if a.wet > 0.76 && a.h - a.water < 1.6 {
            Self::Mud
        } else if a.canopy > 0.42 {
            Self::Forest
        } else if a.wet > 0.48 {
            Self::Chernozem
        } else {
            Self::Topsoil
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub(super) struct Band {
    pub lo: f32,
    pub hi: f32,
    pub kind: Soil,
    pub wet: f32,
    pub speed: f32,
}
impl Band {
    fn height(self) -> f32 {
        self.hi - self.lo
    }
    fn capacity(self) -> f32 {
        self.height() * self.kind.law().porosity
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Core(pub Vec<Band>);
const EPS: f32 = 0.000001;
const BASE: f32 = -1.85;
const LIMIT: usize = 64;

impl Core {
    fn new(surface: Soil, wet: f32, p: Vec2, top: f32) -> Self {
        use Soil::*;
        let s = 0.045 * (p.x * 1.7 + p.y * 0.68).sin() + 0.031 * (p.y * 2.7).cos();
        let (a, b, lower, sub) = match surface {
            BeachSand | RiverSand => (-0.40 + s, -0.79 + s, Gravel, Clay),
            Stony | Scree | Gravel => (-0.24 + s, -0.65 + s, Stony, Scree),
            Peat | Silt | Mud => (-0.22 + s, -0.63 + s, Silt, Clay),
            _ => (-0.15 + s, -0.58 + s, Loam, Clay),
        };
        let mut lo = BASE;
        let mut layers = Vec::with_capacity(5);
        for (z, kind) in [
            (-1.51 + s, Parent),
            (b, sub),
            (a, lower),
            (0., surface),
            (top.max(0.), surface),
        ] {
            let hi = z.min(top);
            if hi > lo {
                layers.push(Band {
                    lo,
                    hi,
                    kind,
                    wet: (wet - lo * 0.085).min(1.),
                    speed: 0.,
                });
                lo = hi;
            }
        }
        Self(layers)
    }
    pub(super) fn valid(&self) -> bool {
        if self.0.is_empty() || self.0.len() > LIMIT || self.0[0].lo != BASE {
            return false;
        }
        let mut prev = BASE;
        for l in &self.0 {
            if !(l.lo >= prev
                && l.lo < l.hi
                && l.hi <= 8.
                && (0.0..=1.).contains(&l.wet)
                && (0.0..=32.).contains(&l.speed))
            {
                return false;
            }
            prev = l.hi;
        }
        true
    }
    fn floor_count(&self) -> usize {
        self.0
            .windows(2)
            .position(|w| w[1].lo > w[0].hi + EPS)
            .map_or(self.0.len(), |i| i + 1)
    }
    pub(super) fn suspended(&self) -> &[Band] {
        &self.0[self.floor_count()..]
    }
    pub(super) fn floor(&self) -> f32 {
        self.0[self.floor_count() - 1].hi
    }
    fn top_kind(&self) -> Soil {
        self.0[self.floor_count() - 1].kind
    }
    fn push(&mut self, mut layer: Band) -> bool {
        let n = self.floor_count();
        let space = self.0.len() < LIMIT;
        let last = &mut self.0[n - 1];
        let h = layer.height();
        if last.hi + h == last.hi {
            return false;
        }
        if last.kind == layer.kind && !(last.lo < 0. && last.hi == 0.) {
            last.wet =
                ((last.wet * last.height() + layer.wet * h) / (last.height() + h)).clamp(0., 1.);
            last.hi += h;
        } else if space {
            layer.lo = last.hi;
            layer.hi = layer.lo + h;
            self.0.insert(n, layer);
        } else {
            return false;
        }
        true
    }
    // A pressure stamp, shallow sediment exchange or a surface avalanche
    // touches only the supported runs. Empty space never counts as grains.
    pub(super) fn surface_shift(&mut self, delta: f32, kind: Soil, wet: f32) {
        if delta > 0. {
            if !self.push(Band {
                lo: 0.,
                hi: delta,
                kind,
                wet,
                speed: 0.,
            }) {
                let n = self.floor_count();
                self.0[n - 1].hi += delta;
            }
        } else {
            let mut n = self.floor_count();
            let desired = self.floor() + delta;
            while n > 1 && self.0[n - 1].lo >= desired {
                self.0.remove(n - 1);
                n -= 1;
            }
            self.0[n - 1].hi = desired;
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
struct Parcel {
    kind: Soil,
    volume: f64,
    water: f64,
}
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct EarthLoad {
    stock: Vec<Parcel>,
}
impl EarthLoad {
    pub fn volume_m3(&self) -> f64 {
        self.stock.iter().map(|p| p.volume).sum::<f64>().max(0.)
    }
    pub fn water_m3(&self) -> f64 {
        self.stock.iter().map(|p| p.water).sum()
    }
    pub fn dry_kg(&self) -> f64 {
        self.stock
            .iter()
            .map(|p| p.volume * f64::from(p.kind.bulk_density()))
            .sum()
    }
    pub fn mass_kg(&self) -> f64 {
        if self.stock.is_empty() {
            return 0.;
        }
        self.dry_kg() + self.water_m3() * 1000.
    }
    pub fn material(&self) -> Option<Soil> {
        self.stock.last().map(|s| s.kind)
    }
    pub(super) fn valid(&self) -> bool {
        self.stock.len() <= 14
            && self.stock.iter().all(|s| {
                s.volume > 0.
                    && s.volume < 100.
                    && s.water >= 0.
                    && s.water <= s.volume * f64::from(s.kind.law().porosity) + 1e-8
            })
    }
    fn add(&mut self, b: Band) {
        let at = if let Some(i) = self.stock.iter().position(|p| p.kind == b.kind) {
            i
        } else {
            self.stock.push(Parcel {
                kind: b.kind,
                ..Default::default()
            });
            self.stock.len() - 1
        };
        let part = &mut self.stock[at];
        part.volume += f64::from(b.height()) * f64::from(AREA);
        part.water += f64::from(b.capacity()) * f64::from(b.wet) * f64::from(AREA);
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Stratum {
    pub bottom: f32,
    pub top: f32,
    pub kind: Soil,
    pub saturation: f32,
}

#[derive(Debug, Clone, Default)]
pub(super) struct Strata {
    pub cores: pages::Sections,
    pub open: BTreeSet<usize>,
    pub host: Vec<Soil>,
    pub revision: u64,
    pub tick: u64,
    pub initial_pores: f64,
}

impl Ground {
    fn nearest(p: Vec2) -> usize {
        let v = ((p + EXTENT) / CELL).round().as_uvec2();
        v.y.min((HEIGHT - 1) as u32) as usize * WIDTH + v.x.min((WIDTH - 1) as u32) as usize
    }
    pub(super) fn generate(&self, i: usize) -> Core {
        let p = Self::point(i) + self.datum;
        Core::new(
            self.host(i),
            self.skin[i].wet,
            p,
            self.z[i] - self.initial[i],
        )
    }
    fn host(&self, i: usize) -> Soil {
        self.strata.host.get(i).copied().unwrap_or_default()
    }
    pub(super) fn surface_kind(&self, i: usize) -> Soil {
        self.strata
            .cores
            .get(i)
            .map_or_else(|| self.host(i), Core::top_kind)
    }
    pub fn material(&self, p: Vec2) -> Soil {
        self.surface_kind(Self::nearest(p))
    }

    /// Extra entrainment from saturated, uncompressed fill. The mobile
    /// layer ends at the original bed. Cohesive fines and coarse aggregate
    /// resist pickup even after surface scuff marks have washed away.
    pub(in crate::coast) fn mobile_fill(&self, i: usize) -> f32 {
        let thickness = self.z[i] - self.initial[i];
        if thickness <= 0. {
            return 0.;
        }
        let Some(core) = self.strata.cores.get(i) else {
            return 0.;
        };
        let b = core.0[core.floor_count() - 1];
        let loose = (1. - self.skin[i].packed / 0.045).clamp(0., 1.);
        let law = b.kind.law();
        let mobility = 1. / (1. + law.cohesion_pa / 640. + law.permeability_mps / 0.006);
        let wet = b.wet.min(self.skin[i].wet);
        (thickness / CELL).min(1.) * loose * loose * wet * wet * mobility
    }
    pub fn layers(&self, p: Vec2) -> Vec<Stratum> {
        let i = Self::nearest(p);
        let core = self
            .strata
            .cores
            .get(i)
            .cloned()
            .unwrap_or_else(|| self.generate(i));
        core.0
            .iter()
            .map(|b| Stratum {
                bottom: self.initial[i] + b.lo,
                top: self.initial[i] + b.hi,
                kind: b.kind,
                saturation: b.wet,
            })
            .collect()
    }
    pub fn ledges(&self) -> impl Iterator<Item = (Vec2, Stratum)> + '_ {
        self.strata.open.iter().flat_map(move |&i| {
            self.strata.cores[i].suspended().iter().map(move |b| {
                (
                    Self::point(i),
                    Stratum {
                        bottom: self.initial[i] + b.lo,
                        top: self.initial[i] + b.hi,
                        kind: b.kind,
                        saturation: b.wet,
                    },
                )
            })
        })
    }
    pub fn overhang_nodes(&self) -> impl Iterator<Item = usize> + '_ {
        self.strata.open.iter().copied()
    }
    pub fn exposed(&self) -> impl Iterator<Item = (usize, Soil)> + '_ {
        self.strata.cores.iter().map(|(i, c)| (i, c.top_kind()))
    }
    pub fn disturbed(&self, p: Vec2) -> bool {
        if self.strata.cores.is_empty() {
            return false;
        }
        let i = Self::nearest(p);
        self.strata.cores.get(i).is_some() && (self.z[i] - self.initial[i]).abs() > 0.032
    }
    pub fn section_version(&self) -> u64 {
        self.strata.revision
    }
    pub fn solid_at(&self, p: Vec3) -> bool {
        if !Self::contains(p.truncate()) {
            return false;
        }
        let i = Self::nearest(p.truncate());
        if let Some(c) = self.strata.cores.get(i) {
            let h = p.z - self.initial[i];
            h <= BASE || c.0.iter().any(|b| h >= b.lo && h <= b.hi)
        } else {
            p.z <= self.elevation(p.truncate())
        }
    }
    pub(super) fn room(&self, i: usize) -> f32 {
        if self.strata.open.is_empty() {
            return f32::INFINITY;
        }
        self.strata
            .cores
            .get(i)
            .and_then(|c| c.suspended().first())
            .map_or(f32::INFINITY, |b| {
                (self.initial[i] + b.lo - self.z[i] - 2. * EPS).max(0.)
            })
    }
    /// One conservative shear flux, limited to a single exposed stratum.
    /// The next pass may mobilise a different material underneath it.
    pub(super) fn slide(&mut self, up: usize, down: usize, wanted: f32) -> f32 {
        if self.strata.cores.is_empty()
            || !(self.strata.cores.get(up).is_some() || self.strata.cores.get(down).is_some())
        {
            return wanted;
        }
        for i in [up, down] {
            if self.strata.cores.get(i).is_none() {
                self.init_core(i);
            }
        }
        let source = &self.strata.cores[up];
        let top = source.0[source.floor_count() - 1];
        let actual = wanted.min(top.height());
        if actual <= 0. {
            return 0.;
        }
        let parcel = Band {
            lo: 0.,
            hi: actual,
            ..top
        };
        if !self.strata.cores.get_mut(down).unwrap().push(parcel) {
            return 0.;
        }
        self.shift_layer(up, -actual, top.kind);
        actual
    }
    pub(super) fn shift_layer(&mut self, i: usize, dh: f32, kind: Soil) {
        if let Some(core) = self.strata.cores.get_mut(i) {
            core.surface_shift(dh, kind, self.skin[i].wet);
        }
    }
    pub(super) fn hanging_height(&self) -> f64 {
        self.strata
            .open
            .iter()
            .map(|i| {
                self.strata.cores[*i]
                    .suspended()
                    .iter()
                    .map(|b| f64::from(b.height()))
                    .sum::<f64>()
            })
            .sum()
    }
    fn update_section(&mut self, i: usize, c: Core) {
        if c.suspended().is_empty() {
            self.strata.open.remove(&i);
        } else {
            self.strata.open.insert(i);
        }
        self.z[i] = self.initial[i] + c.floor();
        self.strata.cores.insert(i, c);
        self.touch(i, 0.02);
        self.epoch = self.epoch.wrapping_add(1);
        self.strata.revision = self.strata.revision.wrapping_add(1);
    }

    /// Compact only the exposed layer, using the local surface as the
    /// datum. The packed equivalent depth remains in the bulk ledger.
    /// Entrained water cannot be compressed. Wait for drainage at saturation.
    pub fn tamp(&mut self, p: Vec2, radius: f32, dt: f32) {
        if !p.is_finite()
            || !Self::contains(p)
            || !(0.02..=1.).contains(&radius)
            || !(0.0..=0.25).contains(&dt)
            || dt == 0.
        {
            return;
        }
        for i in Self::region(p, radius) {
            let weight = 1. - Self::point(i).distance_squared(p) / radius.powi(2);
            if weight <= 0. || self.strata.open.contains(&i) {
                continue;
            }
            self.init_core(i);
            let mut c = self.strata.cores[i].clone();
            let top = c.0.last_mut().unwrap();
            let law = top.kind.law();
            let limit = (0.045 - self.skin[i].packed).max(0.);
            let air = top.capacity() * (1. - top.wet);
            let yielding = 18000. / (law.bearing_pa + 18000.);
            let dz = (weight * yielding * dt * 0.095)
                .min(limit)
                .min(air * 0.5)
                .min(top.hi - (BASE + 0.10));
            if dz < EPS {
                continue;
            }
            let water = top.capacity() * top.wet;
            let before = top.hi;
            top.hi -= dz;
            top.wet = (water / top.capacity()).min(1.);
            self.skin[i].packed += before - top.hi;
            self.update_section(i, c);
        }
    }

    /// Intersect a sphere with *each* solid interval. A cut through the
    /// side does not remove any material above it. Measure the actual
    /// result after rounding the two newly exposed boundaries.
    pub fn excavate(&mut self, center: Vec3, radius: f32, load: &mut EarthLoad) -> f64 {
        if !center.is_finite()
            || !radius.is_finite()
            || !(0.01..=1.5).contains(&radius)
            || !Self::contains(center.truncate())
        {
            return 0.;
        }
        let start = load.volume_m3();
        for i in Self::region(center.truncate(), radius) {
            let d2 = Self::point(i).distance_squared(center.truncate());
            if d2 >= radius * radius {
                continue;
            }
            let r = (radius * radius - d2).sqrt();
            let z = center.z - self.initial[i];
            let low = (z - r).max(BASE + 0.10);
            let high = z + r;
            if high <= low || (self.z[i] <= self.initial[i] + low && !self.strata.open.contains(&i))
            {
                continue;
            }
            self.init_core(i);
            let mut c = self.strata.cores[i].clone();
            if c.0.len() >= LIMIT {
                continue;
            }
            let mut result = Vec::with_capacity(c.0.len() + 1);
            let mut changed = false;
            for b in c.0.drain(..) {
                let a = low.max(b.lo);
                let end = high.min(b.hi);
                if end <= a + EPS {
                    result.push(b);
                    continue;
                }
                changed = true;
                load.add(Band {
                    lo: a,
                    hi: end,
                    ..b
                });
                if a > b.lo {
                    result.push(Band { hi: a, ..b })
                }
                if b.hi > end {
                    result.push(Band { lo: end, ..b })
                }
            }
            if changed {
                c.0 = result;
                self.update_section(i, c);
            }
        }
        let taken = load.volume_m3() - start;
        self.removed += taken;
        taken
    }

    /// Distribute actual excavated parcels, preserving their mineral species
    /// and pore water. Excess stays in the shovel at a blocked destination.
    pub fn pour_earth(
        &mut self,
        p: Vec2,
        radius: f32,
        load: &mut EarthLoad,
        requested: f64,
    ) -> f64 {
        if !Self::contains(p)
            || !(CELL..=1.5).contains(&radius)
            || !requested.is_finite()
            || requested <= 0.
        {
            return 0.;
        }
        let amount = requested.min(load.volume_m3());
        let kernel = |i| (1. - Self::point(i).distance_squared(p) / (radius * radius)).max(0.);
        let total: f64 = Self::region(p, radius).map(|i| f64::from(kernel(i))).sum();
        if total <= 0. {
            return 0.;
        }
        let mut moved = 0.;
        for i in Self::region(p, radius) {
            let h = (amount * f64::from(kernel(i)) / (total * f64::from(AREA))) as f32;
            let mut room = h
                .min(self.room(i))
                .min(0.135)
                .min(self.initial[i] + 2. - self.z[i]);
            if room < EPS {
                continue;
            }
            self.init_core(i);
            let mut c = self.strata.cores[i].clone();
            let mut changed = false;
            while let Some(part) = load.stock.last_mut() {
                if room <= EPS {
                    break;
                }
                let space = f64::from(room) * f64::from(AREA);
                let v = if part.volume - space < 1e-10 {
                    part.volume
                } else {
                    space
                };
                let depth = (v / f64::from(AREA)) as f32;
                let wet = (part.water / part.volume) as f32 / part.kind.law().porosity;
                if !c.push(Band {
                    lo: 0.,
                    hi: depth,
                    kind: part.kind,
                    wet: wet.clamp(0., 1.),
                    speed: 0.,
                }) {
                    break;
                }
                changed = true;
                moved += v;
                part.water *= 1. - v / part.volume;
                part.volume -= v;
                if part.volume == 0. {
                    load.stock.pop();
                }
                room -= depth;
            }
            if changed {
                self.update_section(i, c);
            }
        }
        self.deposited += moved;
        moved
    }
}

#[derive(Clone, Copy)]
struct Bridge {
    start: usize,
    end: usize,
    base: f32,
    top: f32,
    span: f32,
    remaining: f32,
}
fn neighbours(i: usize) -> impl Iterator<Item = usize> {
    [i.wrapping_sub(WIDTH), i + WIDTH, i.wrapping_sub(1), i + 1]
        .into_iter()
        .filter(move |&j| j < WIDTH * HEIGHT && (i % WIDTH).abs_diff(j % WIDTH) <= 1)
}
impl Ground {
    /// Propagate finite shear support from *grounded* neighbours through
    /// adjacent runs. A disconnected island cannot hold itself up in a cycle.
    pub(super) fn settle_bridges(&mut self) {
        if self.strata.open.is_empty() {
            return;
        }
        let mut spans = BTreeMap::<usize, Vec<Bridge>>::new();
        let mut fronts = VecDeque::new();
        for &i in &self.strata.open {
            if i % WIDTH == WIDTH - 1 || i / WIDTH == HEIGHT - 1 {
                continue;
            }
            let core = &self.strata.cores[i];
            let mut start = core.floor_count();
            while start < core.0.len() {
                let mut end = start + 1;
                while end < core.0.len() && core.0[end].lo <= core.0[end - 1].hi + EPS {
                    end += 1
                }
                let base = self.initial[i] + core.0[start].lo;
                let top = self.initial[i] + core.0[end - 1].hi;
                let mut force = 0.;
                let mut load = 0.;
                for b in &core.0[start..end] {
                    force += b.kind.strength(b.wet) * b.height();
                    load +=
                        9.81 * (b.kind.bulk_density() * b.height() + 1000. * b.capacity() * b.wet);
                }
                // Thin lips fail in bending before they exhaust shear capacity.
                let thickness = ((top - base) / 0.08).clamp(0., 1.);
                let span = (force / load.max(0.001) * 2.1 * thickness).min(1.35);
                let mut remaining: f32 = -1.;
                for n in neighbours(i) {
                    let contact = ((self.z[n] - base) / (top - base).max(EPS)).clamp(0., 1.);
                    remaining = remaining.max(span * contact - CELL);
                }
                let runs = spans.entry(i).or_default();
                if remaining >= 0. {
                    fronts.push_back((i, runs.len()));
                }
                runs.push(Bridge {
                    start,
                    end,
                    base,
                    top,
                    span,
                    remaining,
                });
                start = end;
            }
        }
        while let Some((i, k)) = fronts.pop_front() {
            let here = spans[&i][k];
            for j in neighbours(i) {
                let Some(other) = spans.get_mut(&j) else {
                    continue;
                };
                for (idx, b) in other.iter_mut().enumerate() {
                    let overlap = here.top.min(b.top) - here.base.max(b.base);
                    if overlap <= 0. {
                        continue;
                    }
                    let strength = (overlap / (b.top - b.base).max(EPS)).min(1.);
                    let reach = here.remaining.min(b.span * strength) - CELL;
                    if reach >= 0. && reach > b.remaining {
                        b.remaining = reach;
                        fronts.push_back((j, idx));
                    }
                }
            }
        }
        for (i, runs) in spans {
            if runs.iter().all(|b| b.remaining >= 0.) {
                continue;
            }
            let mut c = Core(std::mem::take(&mut self.strata.cores.get_mut(i).unwrap().0));
            let mut moved = false;
            for r in runs {
                if r.remaining >= 0. {
                    continue;
                }
                let gap = c.0[r.start].lo - c.0[r.start - 1].hi;
                let speed = c.0[r.start].speed + 9.81 / 60.;
                let dz = (speed / 60.).min(gap);
                for b in &mut c.0[r.start..r.end] {
                    b.speed = if dz >= gap { 0. } else { speed };
                    b.lo -= dz;
                    b.hi -= dz;
                }
                if dz >= gap {
                    c.0[r.start].lo = c.0[r.start - 1].hi;
                }
                moved = true;
            }
            if moved {
                self.update_section(i, c)
            } else {
                self.strata.cores.insert(i, c);
            }
        }
    }

    /// Water exchanged between skin and connected layers. Saturated
    /// material drains downward and a dry upper layer pulls up pore water.
    pub(crate) fn permeate(&mut self, dt: f32) {
        if self.strata.cores.is_empty() {
            return;
        }
        self.strata.tick = self.strata.tick.wrapping_add(1);
        for page in self.strata.cores.pages() {
            for i in self.strata.cores.phase(page, self.strata.tick) {
                let c = self.strata.cores.get_mut(i).unwrap();
                let count = c.floor_count();
                let mut above = self.skin[i].wet;
                let mut volume = PORE_DEPTH;
                for j in (0..count).rev() {
                    let b = c.0[j];
                    let cap = b.capacity().max(1e-8);
                    let mut rate = b.kind.law().permeability_mps;
                    if j + 1 < count {
                        rate = rate.min(c.0[j + 1].kind.law().permeability_mps);
                    }
                    let flux = rate * dt * 8. * (1.8 * (above - b.wet) + above * above);
                    let max_down = (above * volume).min((1. - b.wet) * cap).max(0.);
                    let max_up = (b.wet * cap).min((1. - above) * volume).max(0.);
                    let flow = flux.clamp(-max_up, max_down);
                    let out = (above - flow / volume).clamp(0., 1.);
                    if j == count - 1 {
                        self.skin[i].wet = out
                    } else {
                        c.0[j + 1].wet = out
                    }
                    above = (b.wet + flow / cap).clamp(0., 1.);
                    c.0[j].wet = above;
                    volume = cap;
                }
            }
        }
    }
}
