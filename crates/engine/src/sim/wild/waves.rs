//! Travelling disturbances on the generated watershed. Eta is the change
//! in column height above the stationary river/ocean profile. The two
//! components of q live on the east/north faces (m²/s), one owner per face,
//! including across page boundaries. 1 m cells, SI units throughout.
use super::{BTreeMap, BTreeSet, Landscape, Vec2, Vec3, Wilderness};

pub const SIDE: usize = 32;
pub const MAX_PAGES: usize = 256;
const LEN: usize = SIDE * SIDE;
const DT: f32 = 1. / 30.;
const G: f32 = 9.81;
// Linear long waves in deep water are dispersive. Cap effective depth
// so sqrt(2*g*h)*dt/dx < 0.79, also on the deep side of a shelf break.
const LIMIT: f32 = 28.;
type Key = (i32, i32);

#[derive(Clone, Copy, Debug, Default)]
struct Cell {
    depth: f32,
    eta: f32,
    q: Vec2,
    foam: f32,
}

impl Cell {
    fn signal(self) -> f32 {
        self.eta.abs().max(self.q.abs().max_element() * 0.21)
    }

    fn flux(self, other: Self, q: f32) -> f32 {
        if self.depth == 0. || other.depth == 0. {
            return 0.;
        }
        let h = 2. * self.depth * other.depth / (self.depth + other.depth);
        let drag = 0.026 + 0.119 / (h + 0.12);
        let discharge = (q + DT * G * h * (self.eta - other.eta)) / (1. + DT * drag);
        // No face can drain more than 1/4 of its donor column per step.
        let available = 0.2499 / DT;
        discharge.clamp(
            -available * (other.depth + other.eta).max(0.),
            available * (self.depth + self.eta).max(0.),
        )
    }
}

#[derive(Clone, Debug)]
struct Page {
    cells: Box<[Cell]>,
    quiet: u16,
}

impl Page {
    fn new(key: Key, depth: &impl Fn(Vec2) -> f32) -> Self {
        let origin = Vec2::new(key.0 as f32, key.1 as f32) * SIDE as f32;
        let cells = (0..LEN)
            .map(|i| {
                let at =
                    origin + Vec2::new((i % SIDE) as f32, (i / SIDE) as f32) + Vec2::splat(0.5);
                let d = depth(at);
                Cell {
                    depth: if d > 0.008 { d.min(LIMIT) } else { 0. },
                    ..Cell::default()
                }
            })
            .collect();
        Self { cells, quiet: 0 }
    }

    fn pressure(&mut self, right: &[Cell; SIDE], above: &[Cell; SIDE]) {
        for (y, &east) in right.iter().enumerate() {
            for (x, &north) in above.iter().enumerate() {
                let i = y * SIDE + x;
                let c = self.cells[i];
                let r = if x + 1 == SIDE {
                    east
                } else {
                    self.cells[i + 1]
                };
                let u = if y + 1 == SIDE {
                    north
                } else {
                    self.cells[i + SIDE]
                };
                self.cells[i].q = Vec2::new(c.flux(r, c.q.x), c.flux(u, c.q.y));
            }
        }
    }

    fn transport(&mut self, left: &[f32; SIDE], below: &[f32; SIDE]) {
        let mut peak = 0f32;
        for (y, &west) in left.iter().enumerate() {
            for (x, &south) in below.iter().enumerate() {
                let i = y * SIDE + x;
                let incoming_x = if x == 0 { west } else { self.cells[i - 1].q.x };
                let incoming_y = if y == 0 {
                    south
                } else {
                    self.cells[i - SIDE].q.y
                };
                let c = &mut self.cells[i];
                let rise = (incoming_x - c.q.x) + (incoming_y - c.q.y);
                c.eta += DT * rise;
                let compression = (rise - 0.074).max(0.);
                c.foam = (c.foam * 0.978 + DT * compression * 0.62 / (0.32 + c.depth)).min(1.);
                peak = peak.max(c.signal()).max(c.foam * 0.02);
            }
        }
        self.quiet = if peak < 0.000024 {
            self.quiet.saturating_add(1)
        } else {
            0
        };
    }
}

#[derive(Clone, Debug, Default)]
pub struct Waves {
    pages: BTreeMap<Key, Page>,
    remainder: f32,
    cooldown: f32,
    retired_m3: f64,
}

fn index(x: i32, y: i32) -> (Key, usize) {
    let n = SIDE as i32;
    (
        (x.div_euclid(n), y.div_euclid(n)),
        y.rem_euclid(n) as usize * SIDE + x.rem_euclid(n) as usize,
    )
}

impl Waves {
    pub const MAX_PAGES: usize = MAX_PAGES;
    pub const SIDE: usize = SIDE;

    pub fn active_pages(&self) -> usize {
        self.pages.len()
    }

    /// Signed volume relative to the generated water table, including
    /// residuals below the sleeping tolerance.
    pub fn balance_m3(&self) -> f64 {
        self.retired_m3
            + self
                .pages
                .values()
                .flat_map(|p| p.cells.iter())
                .map(|c| f64::from(c.eta))
                .sum::<f64>()
    }

    fn cell(&self, x: i32, y: i32) -> Cell {
        let (key, i) = index(x, y);
        self.pages.get(&key).map_or(Cell::default(), |p| p.cells[i])
    }

    /// Cell-centred discharge, never an outgoing face masquerading as
    /// centre velocity. The renderer and buoyancy use the same samples.
    fn centered(&self, x: i32, y: i32) -> [f32; 4] {
        let c = self.cell(x, y);
        if c.depth == 0. {
            return [0.; 4];
        }
        let scale = 0.5 / c.depth;
        [
            c.eta,
            (c.q.x + self.cell(x - 1, y).q.x) * scale,
            (c.q.y + self.cell(x, y - 1).q.y) * scale,
            c.foam,
        ]
    }

    pub fn sample(&self, p: Vec2) -> [f32; 4] {
        if self.pages.is_empty() || !p.is_finite() || p.abs().max_element() > 4097. {
            return [0.; 4];
        }
        let g = p - Vec2::splat(0.5);
        let cell = g.floor();
        let f = g - cell;
        let (x, y) = (cell.x as i32, cell.y as i32);
        let a = self.centered(x, y);
        let b = self.centered(x + 1, y);
        let c = self.centered(x, y + 1);
        let d = self.centered(x + 1, y + 1);
        std::array::from_fn(|i| {
            let lo = a[i] + (b[i] - a[i]) * f.x;
            let hi = c[i] + (d[i] - c[i]) * f.x;
            lo + (hi - lo) * f.y
        })
    }

    /// Emit occupied 32 m squares without scanning the dry landscape.
    pub fn visit(&self, mut write: impl FnMut((i32, i32), &[[f32; 4]])) {
        let mut values = [[0.; 4]; LEN];
        for (&(x, y), page) in &self.pages {
            for (i, c) in page.cells.iter().enumerate() {
                let dx = i % SIDE;
                let dy = i / SIDE;
                let scale = 0.5 / c.depth.max(0.008);
                let u = if dx > 0 {
                    page.cells[i - 1].q.x
                } else {
                    self.cell(x * SIDE as i32 - 1, y * SIDE as i32 + dy as i32)
                        .q
                        .x
                };
                let v = if dy > 0 {
                    page.cells[i - SIDE].q.y
                } else {
                    self.cell(x * SIDE as i32 + dx as i32, y * SIDE as i32 - 1)
                        .q
                        .y
                };
                values[i] = [c.eta, (c.q.x + u) * scale, (c.q.y + v) * scale, c.foam];
            }
            write((x, y), &values);
        }
    }

    fn ensure(&mut self, k: Key, depth: &impl Fn(Vec2) -> f32) -> Option<&mut Page> {
        if !(-128..128).contains(&k.0) || !(-128..128).contains(&k.1) {
            return None;
        }
        let room = self.pages.len() < MAX_PAGES;
        if !room {
            return self.pages.get_mut(&k);
        }
        Some(self.pages.entry(k).or_insert_with(|| Page::new(k, depth)))
    }

    // Store momentum on faces. Never add, teleport or remove water.
    fn kick(
        &mut self,
        p: Vec2,
        span: Vec2,
        depth: &impl Fn(Vec2) -> f32,
        force: impl Fn(Vec2, f32) -> Vec2,
    ) -> bool {
        let lo = (p - span).floor().as_ivec2();
        let hi = (p + span).ceil().as_ivec2();
        let mut applied = false;
        for y in lo.y..hi.y {
            for x in lo.x..hi.x {
                let (k, i) = index(x, y);
                let Some(page) = self.ensure(k, depth) else {
                    continue;
                };
                let c = &mut page.cells[i];
                if c.depth == 0. {
                    continue;
                }
                let r = Vec2::new(x as f32 + 0.5, y as f32 + 0.5) - p;
                let j = force(r, c.depth);
                if j.length_squared() > 0. {
                    c.q = (c.q + j).clamp_length_max(6.5 * c.depth);
                    page.quiet = 0;
                    applied = true;
                }
            }
        }
        applied
    }
    fn advance(&mut self, extent: f32, depth: &impl Fn(Vec2) -> f32) {
        let n = (extent / SIDE as f32) as i32;
        let mut frontier = BTreeSet::new();
        for (&(x, y), page) in &self.pages {
            let mut extend = |k: Key, start: usize, stride: usize| {
                if k.0 < -n || k.1 < -n || k.0 >= n || k.1 >= n || self.pages.contains_key(&k) {
                    return;
                }
                if (0..SIDE).any(|i| page.cells[start + stride * i].signal() > 0.0001) {
                    frontier.insert(k);
                }
            };
            extend((x - 1, y), 0, SIDE);
            extend((x + 1, y), SIDE - 1, SIDE);
            extend((x, y - 1), 0, 1);
            extend((x, y + 1), LEN - SIDE, 1);
        }
        for key in frontier {
            self.ensure(key, depth);
        }
        // Snapshot the shared faces before each phase so the iteration order
        // cannot bias wave speed. Dry faces reflect, wet faces transmit.
        let mut edges = Vec::with_capacity(self.pages.len());
        for &(x, y) in self.pages.keys() {
            let mut right = [Cell::default(); SIDE];
            let mut above = [Cell::default(); SIDE];
            if let Some(p) = self.pages.get(&(x + 1, y)) {
                for (i, c) in right.iter_mut().enumerate() {
                    *c = p.cells[i * SIDE];
                }
            }
            if let Some(p) = self.pages.get(&(x, y + 1)) {
                above.copy_from_slice(&p.cells[..SIDE]);
            }
            edges.push((right, above));
        }
        for (page, (right, above)) in self.pages.values_mut().zip(&edges) {
            page.pressure(right, above);
        }
        let mut incoming = Vec::with_capacity(self.pages.len());
        for &(x, y) in self.pages.keys() {
            let mut left = [0.; SIDE];
            let mut below = [0.; SIDE];
            if let Some(p) = self.pages.get(&(x - 1, y)) {
                for (i, l) in left.iter_mut().enumerate() {
                    *l = p.cells[(i + 1) * SIDE - 1].q.x;
                }
            }
            if let Some(p) = self.pages.get(&(x, y - 1)) {
                for (i, b) in below.iter_mut().enumerate() {
                    *b = p.cells[LEN - SIDE + i].q.y;
                }
            }
            incoming.push((left, below));
        }
        for (page, (left, below)) in self.pages.values_mut().zip(&incoming) {
            page.transport(left, below);
        }
        self.pages.retain(|_, page| {
            if page.quiet < 90 {
                return true;
            }
            self.retired_m3 += page.cells.iter().map(|c| f64::from(c.eta)).sum::<f64>();
            false
        });
    }

    pub(super) fn step(&mut self, w: &Landscape, dt: f32) {
        self.cooldown = (self.cooldown - dt).max(0.);
        self.remainder += dt;
        while self.remainder >= DT {
            self.remainder -= DT;
            if !self.pages.is_empty() {
                self.advance(w.extent(), &|p| w.at(p).depth());
            }
        }
    }

    /// The depth-averaged long-wave component of an impact. Spread the
    /// horizontal impulse (N s) across a compact kernel. Vertical entry
    /// drives an outward ring of discharge with no added water.
    pub(super) fn impact(
        &mut self,
        w: &Landscape,
        p: Vec2,
        r: f32,
        j: Vec2,
        vertical: f32,
    ) -> bool {
        if !p.is_finite()
            || !r.is_finite()
            || !j.is_finite()
            || !vertical.is_finite()
            || p.abs().max_element() >= w.extent()
            || w.at(p).depth() < 0.008
            || j.length_squared() < 0.04 && vertical.abs() < 0.002
        {
            return false;
        }
        let width = (r * 1.8).clamp(1.75, 9.);
        let norm = 3. / (std::f32::consts::PI * width * width);
        let kernel = |d: Vec2| {
            let u = d / width;
            let weight = (1. - u.length_squared()).max(0.).powi(2) * norm;
            (j * 0.001 + u * vertical) * weight
        };
        self.kick(
            p,
            Vec2::splat(width + 0.5),
            &|xy| depth_at(w, xy),
            |d, _| Vec2::new(kernel(d + Vec2::X * 0.5).x, kernel(d + Vec2::Y * 0.5).y),
        )
    }
}

fn depth_at(w: &Landscape, p: Vec2) -> f32 {
    if p.abs().max_element() >= w.extent() {
        0.
    } else {
        w.at(p).depth()
    }
}

impl Wilderness {
    /// Deposit momentum at a world-space point, even when the small
    /// beach solver is absent. Units: m, N s and m³/s respectively.
    pub fn strike_water(&mut self, p: Vec2, r: f32, impulse: Vec2, radial: f32) -> bool {
        self.waves.impact(&self.world, p, r, impulse, radial)
    }

    /// A finite seaward gust for repeatable travel-time experiments.
    /// No timing or wave height is prescribed on the receiving coast.
    pub fn offshore_swell(&mut self, at: Vec2) -> bool {
        let w = &self.world;
        let source = at - Vec2::X * 112.;
        if self.waves.cooldown > 0.
            || !source.is_finite()
            || source.abs().max_element() + 32. >= w.extent()
            || w.at(source).depth() < 1.
            || w.at(source).water > 0.02
        {
            return false;
        }
        let width = Vec2::new(12., 31.);
        let ok = self.waves.kick(source, width, &|p| depth_at(w, p), |d, h| {
            let envelope = (1. - (d / width).length_squared()).max(0.).powi(2);
            Vec2::X * (G * h).sqrt() * 2.2 * envelope
        });
        if ok {
            self.waves.cooldown = 5.;
        }
        ok
    }

    pub(super) fn outer_water(&self, p: Vec2) -> (f32, Vec3) {
        let s = self.world.at(p);
        let [eta, u, v, _] = self.waves.sample(p);
        if s.depth() <= 0. {
            return (s.water, Vec3::ZERO);
        }
        (
            s.h.max(s.water + eta),
            self.world.current(p) + Vec3::new(u, v, 0.),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wild::{Config, Landmark};

    fn front(h: f32, barrier: bool) -> (f32, f32, f64) {
        let depth = |p: Vec2| {
            if barrier && (0.0..1.0).contains(&p.x) {
                0.
            } else {
                h
            }
        };
        let mut waves = Waves::default();
        waves.kick(Vec2::new(-63.5, 0.), Vec2::new(4., 15.), &depth, |p, _| {
            Vec2::X
                * (1. - (p / Vec2::new(4., 15.)).length_squared())
                    .max(0.)
                    .powi(2)
        });
        let mut first = 0.;
        let mut peak = 0f32;
        for t in 1..=550 {
            waves.advance(512., &depth);
            let d = waves.sample(Vec2::new(40.5, -0.5))[0];
            if first == 0. && d.abs() > 0.0004 {
                first = t as f32 * DT;
            }
            peak = peak.max(d.abs());
        }
        let balance = waves.balance_m3();
        println!(
            "h={h}, barrier={barrier}, arrival at 104m {first:.3}s, peak={peak:.5} m, net {balance:.7}m3, {} pages",
            waves.active_pages()
        );
        assert!(balance.abs() < 0.001);
        assert!(
            waves
                .pages
                .values()
                .flat_map(|p| p.cells.iter())
                .all(|c| c.depth + c.eta >= 0. && c.q.is_finite())
        );
        (first, peak, balance)
    }

    #[test]
    fn discharge_crosses_tile_edges_at_depth_dependent_speed_and_stops_at_land() {
        let deep = front(10., false);
        let shallow = front(5., false);
        let blocked = front(10., true);
        assert!((8.5..11.).contains(&deep.0) && deep.1 > 0.001);
        assert!((12.0..16.).contains(&shallow.0) && shallow.0 > deep.0 * 1.3);
        assert_eq!(blocked.1, 0.);
    }

    #[test]
    fn real_shelf_transmits_a_distant_impulse_without_a_player_or_a_fine_grid() {
        let c = Config {
            span: 1024,
            ..Config::default()
        };
        let w = Landscape::generate(c).unwrap();
        let p = c.view(Landmark::Surf).0.truncate();
        let mut waves = Waves::default();
        let at = p - Vec2::X * 112.;
        let receiver = p - Vec2::X * 9.;
        println!(
            "source {at:?} d={} receiver {receiver:?} d={}",
            w.at(at).depth(),
            w.at(receiver).depth()
        );
        assert!(waves.impact(&w, at, 4., Vec2::X * 13000., 21.));
        assert_eq!(waves.sample(receiver), [0.; 4]);
        let mut peak = 0f32;
        let mut first = 0.;
        for t in 1..=1050 {
            waves.step(&w, DT);
            let eta = waves.sample(receiver)[0].abs();
            if first == 0. && eta > 0.0001 {
                first = t as f32 * DT;
            }
            peak = peak.max(eta);
        }
        println!(
            "103m in valley: first={first} s, peak={peak}m, balance={}, pages={}",
            waves.balance_m3(),
            waves.active_pages()
        );
        assert!(first > 6. && peak > 0.0002);
        assert!(waves.balance_m3().abs() < 0.003);
    }

    #[test]
    fn negative_coordinates_and_packed_grid_match_at_seams() {
        let mut waves = Waves::default();
        waves.kick(Vec2::ZERO, Vec2::splat(1.), &|_| 2., |_, _| Vec2::X);
        for _ in 0..10 {
            waves.advance(128., &|_| 2.);
        }
        let mut count = 0;
        waves.visit(|(x, y), cells| {
            count += 1;
            for (i, c) in cells.iter().enumerate() {
                let at = Vec2::new(
                    (x * 32) as f32 + (i % 32) as f32,
                    (y * 32) as f32 + (i / 32) as f32,
                );
                assert_eq!(*c, waves.sample(at + Vec2::splat(0.5)));
            }
        });
        assert!(count >= 4);
    }
}
