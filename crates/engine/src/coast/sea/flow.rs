//! Split finite-volume shallow water. Hydrostatic reconstruction at a
//! bed step (Audusse et al.) plus an HLL flux for both discharge and
//! momentum. A face transfers exactly the same water and sediment to its
//! two neighbours. No correction of surface heights after a sweep.
use super::{AREA, Column, DX, EPS, GRAVITY, H, Sea, W};
use crate::Vec2;
use rayon::prelude::*;

#[derive(Clone, Copy, Default)]
struct Cell {
    column: Column,
    velocity: Vec2,
}

impl Cell {
    #[inline]
    fn new(column: Column, q: Vec2) -> Self {
        Self {
            column,
            velocity: q / column.depth.max(0.003),
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Flux {
    mass: f32,
    left: f32,
    right: f32,
    tangent: f32,
    tracer: glam::Vec4,
}

#[inline]
fn interface<const X: bool>(a: Cell, b: Cell, outflow: f32) -> Flux {
    let l = a.column;
    let r = b.column;
    if l.depth < EPS && r.depth < EPS {
        return Flux::default();
    }
    let sill = l.bed.max(r.bed);
    let hl = (l.level() - sill).max(0.);
    let hr = (r.level() - sill).max(0.);
    if hl.max(hr) < EPS {
        return Flux::default();
    }
    let axis = usize::from(!X);
    let ul = a.velocity[axis];
    let ur = b.velocity[axis];
    let cl = (GRAVITY * hl).sqrt();
    let cr = (GRAVITY * hr).sqrt();
    let sl = (ul - cl).min(ur - cr).min(0.);
    let sr = (ul + cl).max(ur + cr).max(0.);
    let inv = 1. / (sr - sl);
    let ql = hl * ul;
    let qr = hr * ur;
    // At most half a cell can leave in either direction under the dry-front
    // limiter. It only acts on very shallow or supercritical jets.
    let rate = ((sr * ql - sl * qr + sl * sr * (hr - hl)) * inv)
        .clamp(-outflow * r.depth, outflow * l.depth);
    let donor = if rate >= 0. { a } else { b };
    let pl = 0.5 * GRAVITY * hl * hl;
    let pr = 0.5 * GRAVITY * hr * hr;
    // Subtract the static column pressure analytically. At rest the two
    // terms below cancel exactly even across a discontinuous bed profile.
    let adv = (sr * ql * ul - sl * qr * ur + sl * sr * (qr - ql)) * inv;
    let dp = (pl - pr) * inv;
    Flux {
        mass: rate,
        left: adv + sl * dp,
        right: adv + sr * dp,
        tangent: rate * donor.velocity[1 - axis],
        tracer: glam::Vec4::new(
            donor.column.sediment / donor.column.depth.max(EPS),
            donor.column.foam,
            // A dry salt crust redissolves up to the brine concentration.
            (donor.column.residue.x / donor.column.depth.max(EPS)).min(1000. / 3.),
            donor.column.residue.y / donor.column.depth.max(EPS),
        ) * rate,
    }
}

#[inline]
fn wall<const X: bool>(a: Cell) -> Flux {
    let u = a.velocity[usize::from(!X)];
    let stress = a.column.depth * u * (u.abs() + (GRAVITY * a.column.depth).sqrt());
    Flux {
        left: stress,
        right: -stress,
        ..Flux::default()
    }
}

impl Sea {
    fn boundary(&self, i: usize) -> Cell {
        let c = self.cells[i];
        let h0 = (self.datum - c.bed).max(0.);
        let h = (h0 + self.incident(Self::point(i).x)).max(0.);
        let v = 2. * ((GRAVITY * h0).sqrt() - (GRAVITY * h).sqrt());
        Cell {
            column: Column {
                depth: h,
                bed: c.bed,
                ..Column::default()
            },
            velocity: Vec2::new(0., v),
        }
    }

    fn sweep<const X: bool, const LAST: bool>(&mut self, dt: f32) {
        const ROWS: usize = 8;
        let axis = usize::from(!X);
        let k = dt / DX;
        let limit = 0.4999 / k;
        let mut near = [Flux::default(); W];
        let mut offshore = [Flux::default(); W];
        let regional = self.edges.is_some();
        if regional {
            let count = if X { H } else { W };
            for j in 0..count {
                let (lo, hi) = if X {
                    (j * W, j * W + W - 1)
                } else {
                    (j, j + W * (H - 1))
                };
                let exterior = |i, high| {
                    let (column, velocity) = self.exterior(i, j, X, high);
                    Cell { column, velocity }
                };
                near[j] = interface::<X>(
                    exterior(lo, false),
                    Cell::new(self.cells[lo], self.q[lo]),
                    limit,
                );
                offshore[j] = interface::<X>(
                    Cell::new(self.cells[hi], self.q[hi]),
                    exterior(hi, true),
                    limit,
                );
                let out = (offshore[j].tracer - near[j].tracer) * k;
                self.exchange += f64::from((near[j].mass - offshore[j].mass) * k) * f64::from(AREA);
                self.sand_out += f64::from(out.x) * f64::from(AREA);
                self.residue_out += Vec2::new(out.z, out.w).as_dvec2() * f64::from(AREA);
            }
        }
        let cells = &self.cells;
        let momentum = &self.q;
        let at = |i: usize| Cell::new(cells[i], momentum[i]);
        if !X && self.open && !regional {
            // Sum the external flux in a fixed order on every machine.
            for (x, face) in offshore.iter_mut().enumerate() {
                let i = (H - 1) * W + x;
                *face = interface::<X>(at(i), self.boundary(i), limit);
                self.exchange -= f64::from(face.mass * k) * f64::from(AREA);
                self.sand_out += f64::from(face.tracer.x * k) * f64::from(AREA);
                self.residue_out +=
                    (Vec2::new(face.tracer.z, face.tracer.w) * k).as_dvec2() * f64::from(AREA);
            }
        }
        let open = self.open;
        let peak = self
            .next_cells
            .par_chunks_mut(W * ROWS)
            .zip(self.next_q.par_chunks_mut(W * ROWS))
            .enumerate()
            .map(|(block, (columns, qs))| {
                let start = block * ROWS * W;
                let mut incoming = [Flux::default(); W];
                // Recompute only the shared face of adjacent blocks from
                // identical inputs. No locks, atomics or partial neighbour steps.
                if !X {
                    for (x, below) in incoming.iter_mut().enumerate() {
                        let i = start + x;
                        *below = if start == 0 && regional {
                            near[x]
                        } else if start == 0 {
                            wall::<X>(at(i))
                        } else {
                            interface::<X>(at(i - W), at(i), limit)
                        };
                    }
                }
                let mut peak = Vec2::ZERO;
                for (y, (row, q_row)) in columns
                    .as_chunks_mut::<W>()
                    .0
                    .iter_mut()
                    .zip(qs.as_chunks_mut::<W>().0.iter_mut())
                    .enumerate()
                {
                    let first = start + y * W;
                    let mut a = at(first);
                    let mut last = if X && regional {
                        near[first / W]
                    } else {
                        wall::<X>(a)
                    };
                    for (x, ((c, q), below)) in
                        row.iter_mut().zip(q_row).zip(&mut incoming).enumerate()
                    {
                        let i = first + x;
                        if !X {
                            a = at(i);
                        }
                        *c = a.column;
                        let enter = if X { last } else { *below };
                        let edge = if X { x + 1 == W } else { first == (H - 1) * W };
                        let exit = if edge {
                            if regional {
                                offshore[if X { first / W } else { x }]
                            } else if !X && open {
                                offshore[x]
                            } else {
                                wall::<X>(a)
                            }
                        } else {
                            let b = at(i + if X { 1 } else { W });
                            let f = interface::<X>(a, b, limit);
                            if X {
                                a = b;
                            }
                            f
                        };
                        if X {
                            last = exit;
                        } else {
                            *below = exit;
                        }
                        let dh = k * (enter.mass - exit.mass);
                        if c.depth < EPS && dh == 0. {
                            *q = Vec2::ZERO;
                            continue;
                        }
                        let h = (c.depth + dh).max(0.);
                        let dye = (enter.tracer - exit.tracer) * k;
                        c.sediment = (c.sediment + dye.x).max(0.);
                        c.residue = (c.residue + Vec2::new(dye.z, dye.w)).max(Vec2::ZERO);
                        *q = momentum[i];
                        q[axis] += (enter.right - exit.left) * k;
                        q[1 - axis] += (enter.tangent - exit.tangent) * k;
                        if h > EPS {
                            let bubbles = (c.foam * c.depth + dye.y).max(0.) / h;
                            // Compressive bores entrain air as they sweep over
                            // shallows. Existing foam travels with the donor flux.
                            let breaking = (dh - 0.017 * dt).max(0.) / h.max(0.037);
                            c.foam = (bubbles + breaking * (0.27 + 0.51 * (1. - h * 1.49).max(0.)))
                                .clamp(0., 1.);
                            let cap = 7.6 * h;
                            if q.length_squared() > cap * cap {
                                *q *= cap / q.length();
                            }
                            if LAST {
                                let d = h.max(0.005);
                                let v = q.length() / d;
                                let drag = 0.020 + 0.0083 * v / d;
                                *q /= 1. + dt * drag;
                                peak = peak.max(Vec2::new(h, v + (GRAVITY * d).sqrt()));
                            }
                        } else {
                            *q = Vec2::ZERO;
                        }
                        c.depth = h;
                    }
                }
                peak
            })
            .reduce(|| Vec2::ZERO, Vec2::max);
        std::mem::swap(&mut self.cells, &mut self.next_cells);
        std::mem::swap(&mut self.q, &mut self.next_q);
        if LAST {
            self.max_depth = peak.x;
            self.max_signal = peak.y;
        }
    }

    pub(super) fn flow(&mut self, dt: f32, reverse: bool) {
        if reverse {
            self.sweep::<true, false>(dt);
            self.sweep::<false, true>(dt);
        } else {
            self.sweep::<false, false>(dt);
            self.sweep::<true, true>(dt);
        }
    }
}
