//! Orthotropic XPBD membrane. The same particles carry momentum, liquid
//! and fuel. A missing yarn can no longer support a face or conduct heat.
use super::{Environment, Exhaust, Mixture, Patch, Substrate};
use crate::{Quat, Vec2, Vec3};
use serde::{Deserialize, Serialize};

const GRAVITY: f32 = 9.81;
const STEPS: usize = 4;
const PASSES: usize = 2;
const EMPTY: usize = usize::MAX;
const HASH_SIZE: usize = 2048;

/// Top left, top right and lower left are in metres. The top hem has a
/// reinforced pair of seams. Slack is excess rest length across the span.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Sheet {
    pub corner: Vec3,
    pub across: Vec3,
    pub down: Vec3,
    pub columns: usize,
    pub rows: usize,
    pub slack: f32,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Particle {
    pub pos: Vec3,
    pub previous: Vec3,
    pub velocity: Vec3,
    pub anchor: Option<Vec3>,
    pub patch: Patch,
    pub present: bool,
    pub strain: f32,
    start: Vec3,
    inv_mass: f32,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
struct Yarn {
    a: usize,
    b: usize,
    via: usize,
    rest: f32,
    compliance: f32,
    lambda: f32,
    fatigue: f32,
    intact: bool,
    kind: u8,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
struct Face {
    corners: [usize; 3],
    links: [usize; 3],
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Fabric {
    pub sheet: Sheet,
    pub nodes: Vec<Particle>,
    links: Vec<Yarn>,
    faces: Vec<Face>,
    pub torn: usize,
    pub water_lost_kg: f64,
    pub gas_lost_kg: f64,
    pub step_count: u64,
    /// Accumulated power from sources for the upcoming tick.
    pub heat: Vec<f32>,
    // Scratch data, overwritten before use.
    #[serde(skip)]
    lookup: Vec<usize>,
    #[serde(skip)]
    chain: Vec<usize>,
}

#[derive(Debug, Clone, Copy)]
pub struct FabricContact {
    pub id: usize,
    pub center: Vec3,
    pub rotation: Quat,
    pub half: Vec3,
    pub velocity: Vec3,
    pub spin: Vec3,
    pub rounded: bool,
    pub dynamic: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct FabricImpulse {
    pub id: usize,
    pub point: Vec3,
    pub impulse: Vec3,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct GrabPoint {
    pub node: usize,
    pub goal: Vec3,
}

impl FabricContact {
    fn project(&self, x: Vec3, margin: f32) -> Option<Vec3> {
        let v = x - self.center;
        if v.length_squared() > (self.half + Vec3::splat(margin)).length_squared() {
            return None;
        }
        let local = self.rotation.inverse() * v;
        let h = self.half + Vec3::splat(margin);
        let overlap = h - local.abs();
        if overlap.min_element() <= 0. {
            return None;
        }
        let offset = if self.rounded {
            let r = local / h;
            let d = r.length_squared();
            if d >= 1. {
                return None;
            }
            if d > 1e-8 {
                local * (1. / d.sqrt() - 1.)
            } else {
                Vec3::Z * h.z
            }
        } else {
            let axis = if overlap.x.min(overlap.y) < overlap.z {
                if overlap.x < overlap.y { 0 } else { 1 }
            } else {
                2
            };
            let mut delta = Vec3::ZERO;
            delta[axis] = overlap[axis] * local[axis].signum();
            delta
        };
        Some(self.rotation * offset)
    }
}

impl Fabric {
    pub fn new(mut sheet: Sheet) -> Option<Self> {
        if !sheet.corner.is_finite()
            || !sheet.across.is_finite()
            || !sheet.down.is_finite()
            || !sheet.slack.is_finite()
            || !(0.14..=5.).contains(&sheet.across.length())
            || !(0.14..=5.).contains(&sheet.down.length())
            || sheet.across.normalize().dot(sheet.down.normalize()).abs() > 0.91
        {
            return None;
        }
        let w = sheet.columns.clamp(4, 49);
        let h = sheet.rows.clamp(4, 49);
        sheet.columns = w;
        sheet.rows = h;
        sheet.slack = sheet.slack.clamp(0., 0.22);
        let dx = sheet.across / (w - 1) as f32;
        let dy = sheet.down / (h - 1) as f32;
        let cross = dx.cross(dy);
        let area = cross.length() * (1. + sheet.slack);
        let normal = cross.normalize();
        let mut nodes = Vec::with_capacity(w * h);
        let mut links = Vec::with_capacity(w * h * 6);
        let mut faces = Vec::with_capacity((w - 1) * (h - 1) * 2);
        // Link indices at each top-left corner: horizontal, vertical, diagonal.
        let mut edges = vec![[EMPTY; 3]; w * h];
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                let uv = Vec2::new(x as f32 / (w - 1) as f32, y as f32 / (h - 1) as f32);
                let hem = x == 0 || x + 1 == w;
                let top = y == 0 || y + 1 == h;
                let anchor = y == 0 && hem;
                let curve = (uv.x * std::f32::consts::PI).sin();
                let fold = curve * (uv.x * 25.13 + uv.y * 0.71).sin() * sheet.slack.sqrt() * 0.13;
                let p = sheet.corner + dx * x as f32 + dy * y as f32 + normal * fold;
                let patch = Patch::new(
                    Substrate::Cotton,
                    area * if hem { 0.5 } else { 1. } * if top { 0.5 } else { 1. },
                );
                nodes.push(Particle {
                    pos: p,
                    previous: p,
                    velocity: Vec3::ZERO,
                    anchor: anchor.then_some(p),
                    patch,
                    present: true,
                    strain: 0.,
                    start: p,
                    inv_mass: 0.,
                });
                let mut add = |j: usize, d: Vec3, kind: u8, k: f32, via: usize| {
                    let index = links.len();
                    links.push(Yarn {
                        a: i,
                        b: j,
                        via,
                        rest: d.length(),
                        compliance: 1. / k,
                        lambda: 0.,
                        fatigue: 0.,
                        intact: true,
                        kind,
                    });
                    index
                };
                let warp = dx * (1. + sheet.slack);
                if x + 1 < w {
                    edges[i][0] = add(i + 1, warp, 0, if top { 2400. } else { 1250. }, EMPTY);
                }
                if y + 1 < h {
                    edges[i][1] = add(i + w, dy, 1, if hem { 3300. } else { 2210. }, EMPTY);
                }
                if x + 1 < w && y + 1 < h {
                    edges[i][2] = add(i + w + 1, warp + dy, 2, 248., EMPTY);
                }
                if x > 0 && y + 1 < h {
                    add(i + w - 1, dy - warp, 2, 248., EMPTY);
                }
                if x + 2 < w {
                    add(i + 2, warp * 2., 3, 8., i + 1);
                }
                if y + 2 < h {
                    add(i + w * 2, dy * 2., 3, 11., i + w);
                }
            }
        }
        // Face winding is stable, including after a tear. The renderer
        // regenerates only the surviving triangles, including shadow casters.
        for y in 0..h - 1 {
            for x in 0..w - 1 {
                let i = y * w + x;
                faces.push(Face {
                    corners: [i, i + 1, i + 1 + w],
                    links: [edges[i][0], edges[i + 1][1], edges[i][2]],
                });
                faces.push(Face {
                    corners: [i, i + 1 + w, i + w],
                    links: [edges[i][2], edges[i + w][0], edges[i][1]],
                });
            }
        }
        Some(Self {
            sheet,
            nodes,
            links,
            faces,
            torn: 0,
            water_lost_kg: 0.,
            gas_lost_kg: 0.,
            step_count: 0,
            heat: vec![0.; w * h],
            lookup: vec![],
            chain: vec![],
        })
    }

    pub fn triangles(&self) -> impl Iterator<Item = [usize; 3]> + '_ {
        self.faces
            .iter()
            .filter(|f| {
                f.corners.iter().all(|&i| self.nodes[i].present)
                    && f.links.iter().all(|&i| self.links[i].intact)
            })
            .map(|f| f.corners)
    }
    pub fn water_kg(&self) -> f64 {
        self.nodes.iter().map(|n| n.patch.water_kg as f64).sum()
    }
    pub fn mass_kg(&self) -> f64 {
        self.nodes.iter().map(|n| n.patch.mass_kg() as f64).sum()
    }
    pub fn bounds(&self) -> (Vec3, Vec3) {
        self.nodes.iter().filter(|n| n.present).fold(
            (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
            |(lo, hi), n| (lo.min(n.pos), hi.max(n.pos)),
        )
    }

    pub fn normal(&self, i: usize) -> Vec3 {
        let n = &self.nodes;
        let w = self.sheet.columns;
        let p = n[i].pos;
        let at = |j: usize| if n[j].present { n[j].pos } else { p };
        let ax = at(if i % w + 1 < w { i + 1 } else { i })
            - at(if i.is_multiple_of(w) { i } else { i - 1 });
        let ay = at(if i + w < n.len() { i + w } else { i }) - at(if i >= w { i - w } else { i });
        ax.cross(ay)
            .try_normalize()
            .unwrap_or_else(|| self.sheet.across.cross(self.sheet.down).normalize())
    }

    /// Nearest visible face along a ray in world metres. The barycentric
    /// weights also identify the closest active handle for the hand.
    pub fn ray(&self, eye: Vec3, dir: Vec3, limit: f32) -> Option<(f32, usize)> {
        let mut best = limit;
        let mut hit = None;
        for face in self.triangles() {
            let [a, b, c] = face.map(|i| self.nodes[i].pos);
            let e = b - a;
            let f = c - a;
            let q = dir.cross(f);
            let det = e.dot(q);
            if det.abs() < 1e-9 {
                continue;
            }
            let delta = eye - a;
            let u = q.dot(delta) / det;
            let v = dir.dot(delta.cross(e)) / det;
            if u < 0. || v < 0. || u + v > 1. {
                continue;
            }
            let t = f.dot(delta.cross(e)) / det;
            if t > 0. && t < best {
                let j = if (1. - u - v) > u.max(v) {
                    0
                } else if u > v {
                    1
                } else {
                    2
                };
                hit = Some((t, face[j]));
                best = t;
            }
        }
        hit
    }

    /// Wet a finite patch. Capacity, not a cursor mask, limits the uptake.
    pub fn soak(&mut self, p: Vec3, r: f32, kg: f32, temp_c: f32) -> f32 {
        self.wet(p, r, Mixture::fresh(kg), temp_c, Vec3::ZERO)
            .water_kg
    }
    pub fn wet(
        &mut self,
        p: Vec3,
        r: f32,
        liquid: Mixture,
        temp_c: f32,
        velocity: Vec3,
    ) -> Mixture {
        if !p.is_finite() || !r.is_finite() || !velocity.is_finite() || r <= 0. {
            return Mixture::default();
        }
        let weight = |n: &Particle| {
            if n.present {
                (1. - n.pos.distance_squared(p) / (r * r)).max(0.) * n.patch.area_m2
            } else {
                0.
            }
        };
        let sum: f32 = self.nodes.iter().map(weight).sum();
        let mut total = Mixture::default();
        if sum <= 0. {
            return total;
        }
        for n in &mut self.nodes {
            let w = weight(n);
            if w <= 0. {
                continue;
            }
            let amount = n.patch.retain(liquid.portion(w / sum), temp_c);
            total.add(amount);
            n.velocity +=
                (velocity - n.velocity) * (amount.mass_kg() / n.patch.mass_kg().max(1e-9));
        }
        total
    }

    pub fn unpin(&mut self, near: Vec3) -> bool {
        if let Some(node) = self
            .nodes
            .iter_mut()
            .filter(|v| v.present && v.anchor.is_some())
            .min_by(|a, b| {
                a.pos
                    .distance_squared(near)
                    .total_cmp(&b.pos.distance_squared(near))
            })
        {
            node.anchor = None;
            true
        } else {
            false
        }
    }
}

fn pair(nodes: &mut [Particle], i: usize, j: usize) -> (&mut Particle, &mut Particle) {
    debug_assert!(i < j);
    let (a, b) = nodes.split_at_mut(j);
    (&mut a[i], &mut b[0])
}

impl Fabric {
    fn capillary(a: &mut Particle, b: &mut Particle, dt: f32) {
        let sa = a.patch.saturation();
        let sb = b.patch.saturation();
        let gravity = (a.pos.z - b.pos.z).clamp(-0.15, 0.15) * 6.8 * sa.max(sb).powi(2);
        let capacity = a.patch.holding_kg().min(b.patch.holding_kg());
        let aqueous = (sa - sb + gravity) * dt * 2.15 * capacity;
        let oil = (a.patch.oil_fraction() - b.patch.oil_fraction()) * dt * 0.49 * capacity;
        let wick = |source: &mut Particle, dest: &mut Particle, water: f32, oil: f32| {
            if water <= 1e-12 && oil <= 1e-12 {
                return;
            }
            let mass = dest.patch.mass_kg();
            let kg = source.patch.wick_into(&mut dest.patch, water, oil);
            dest.velocity += (source.velocity - dest.velocity) * (kg / (mass + kg));
        };
        wick(a, b, aqueous, oil);
        wick(b, a, -aqueous, -oil);
    }

    /// The graph transports bound liquid, enthalpy and heat even when the
    /// panel is crumpled. Radiative transfer between folded layers is
    /// supplied from world space in the same power accumulator.
    pub fn exchange(&mut self, air: Environment, wind: Vec3, dt: f32) -> Exhaust {
        if !dt.is_finite() || dt <= 0. || !wind.is_finite() {
            return Exhaust::default();
        }
        let dt = dt.min(0.05);
        let toward = (Vec3::Z + wind * 0.19).normalize_or_zero();
        let reverse = self.step_count % 2 == 1;
        for i in 0..self.links.len() {
            let idx = if reverse { self.links.len() - i - 1 } else { i };
            let link = &self.links[idx];
            if link.kind > 1 || !link.intact {
                continue;
            }
            let (a, b) = pair(&mut self.nodes, link.a, link.b);
            if !a.present || !b.present {
                continue;
            }
            if a.patch.water_kg + b.patch.water_kg + a.patch.oil_kg + b.patch.oil_kg > 0. {
                Self::capillary(a, b, dt);
            }
            let conductance = 0.024 + 0.052 * (a.patch.saturation() + b.patch.saturation());
            let flux = a.patch.exchange_w(&b.patch, conductance, dt);
            self.heat[link.a] += flux;
            self.heat[link.b] -= flux;
            let flame = |p: &Patch| p.output.flame_w + 0.25 * p.output.ember_w;
            let dir = toward.dot((b.pos - a.pos).normalize_or_zero());
            self.heat[link.a] += flame(&b.patch) * (0.058 - 0.037 * dir);
            self.heat[link.b] += flame(&a.patch) * (0.058 + 0.037 * dir);
        }
        let mut total = Exhaust::default();
        for (n, heat) in self.nodes.iter_mut().zip(&mut self.heat) {
            let mut env = air;
            env.wind_mps = (wind - n.velocity).length();
            let gas = n.patch.step(std::mem::take(heat), env, dt);
            total.vapor_kg += gas.vapor_kg;
            total.gas_kg += gas.gas_kg;
            total.oil_gas_kg += gas.oil_gas_kg;
            total.flame_w += gas.flame_w;
            total.ember_w += gas.ember_w;
            // Keep the remaining hot char in the mass balance. Its patch
            // can still smoulder, but it no longer spans a gap in the weave.
            if n.patch.integrity() < 0.072 {
                n.present = false;
                n.anchor = None;
            }
        }
        self.water_lost_kg += f64::from(total.vapor_kg);
        self.gas_lost_kg += f64::from(total.gas_kg);
        total
    }

    fn constraints(&mut self, dt: f32, reverse: bool, last: bool) {
        for j in 0..self.links.len() {
            let index = if reverse { self.links.len() - 1 - j } else { j };
            let yarn = &mut self.links[index];
            if !yarn.intact {
                continue;
            }
            if yarn.via != EMPTY && !self.nodes[yarn.via].present {
                yarn.intact = false;
                continue;
            }
            let (a, b) = pair(&mut self.nodes, yarn.a, yarn.b);
            if !a.present || !b.present {
                yarn.intact = false;
                self.torn += 1;
                continue;
            }
            let dir = a.pos - b.pos;
            let l = dir.length();
            if l < 1e-7 {
                continue;
            }
            let c = l - yarn.rest;
            let integrity = a.patch.integrity().min(b.patch.integrity());
            let wet = 0.5 * (a.patch.saturation() + b.patch.saturation());
            let alpha = yarn.compliance * (1. + wet * if yarn.kind == 3 { 2.1 } else { 0.17 })
                / (dt * dt * integrity.max(0.08));
            let correction = (-c - alpha * yarn.lambda) / (a.inv_mass + b.inv_mass + alpha);
            yarn.lambda += correction;
            // Predictors can be far from the manifold, especially next to a
            // pin. Only accumulated tensile load after the last iteration is
            // damage. A compressed fold or an early projection cannot tear it.
            if last && yarn.kind != 3 {
                let strain = (-yarn.lambda * alpha / yarn.rest).max(0.);
                let limit = if yarn.kind < 2 { 0.245 } else { 0.43 } * (0.24 + 0.76 * integrity);
                if strain > limit {
                    yarn.fatigue += (strain - limit) * dt * 13.;
                    if yarn.fatigue > 0.14 || strain > limit * 2.7 {
                        yarn.intact = false;
                        self.torn += 1;
                        continue;
                    }
                }
                if yarn.kind < 2 {
                    a.strain = a.strain.max(strain);
                    b.strain = b.strain.max(strain);
                }
            }
            let dp = dir * (correction / l);
            a.pos += dp * a.inv_mass;
            b.pos -= dp * b.inv_mass;
        }
    }

    fn self_contacts(&mut self) {
        let w = self.sheet.columns;
        let r = (self.sheet.across.length() / (w - 1) as f32)
            .min(self.sheet.down.length() / (self.sheet.rows - 1) as f32)
            * 0.46;
        // A cell twice the thickness needs only eight neighbour lookups.
        // Test actual distance after the hash to discard unrelated buckets.
        let hash = |x: usize, y: usize, z: usize| {
            (x.wrapping_mul(73856093) ^ y.wrapping_mul(19349663) ^ z.wrapping_mul(83492791))
                & (HASH_SIZE - 1)
        };
        self.lookup.resize(HASH_SIZE, EMPTY);
        self.lookup.fill(EMPTY);
        self.chain.resize(self.nodes.len(), EMPTY);
        for i in 0..self.nodes.len() {
            if !self.nodes[i].present {
                continue;
            }
            let p = self.nodes[i].pos * (0.5 / r);
            let low = (p - 0.5).floor().as_ivec3();
            let [x, y, z] = low.to_array().map(|n| n as usize);
            for dz in [z, z.wrapping_add(1)] {
                for dy in [y, y.wrapping_add(1)] {
                    for dx in [x, x.wrapping_add(1)] {
                        let mut j = self.lookup[hash(dx, dy, dz)];
                        while j != EMPTY {
                            let (a, b) = pair(&mut self.nodes, j, i);
                            let delta = a.pos - b.pos;
                            let d2 = delta.length_squared();
                            if d2 < r * r
                                && d2 > 1e-12
                                && (i % w).abs_diff(j % w).max((i / w).abs_diff(j / w)) > 1
                            {
                                let m = a.inv_mass + b.inv_mass;
                                let push = delta * ((r / d2.sqrt() - 1.) * 0.87 / m.max(1.));
                                a.pos += push * a.inv_mass;
                                b.pos -= push * b.inv_mass;
                            }
                            j = self.chain[j];
                        }
                    }
                }
            }
            let [x, y, z] = p.floor().as_ivec3().to_array().map(|q| q as usize);
            let slot = &mut self.lookup[hash(x, y, z)];
            self.chain[i] = *slot;
            *slot = i;
        }
    }

    /// Four small substeps with fresh multipliers per substep. Pins use
    /// zero inverse mass. Contact reactions can be applied to rigid bodies
    /// at their actual contact points by the embedding simulation.
    pub fn step(
        &mut self,
        dt: f32,
        wind: Vec3,
        grab: Option<GrabPoint>,
        contacts: &[FabricContact],
        support: impl Fn(Vec2) -> f32,
        mut react: impl FnMut(FabricImpulse),
    ) {
        if dt <= 0. || !dt.is_finite() || !wind.is_finite() {
            return;
        }
        let h = dt.min(0.03334) / STEPS as f32;
        for i in 0..self.nodes.len() {
            let n = &mut self.nodes[i];
            n.previous = n.pos;
            n.strain = 0.;
            n.inv_mass = if n.anchor.is_some() || !n.present {
                0.
            } else {
                1. / n.patch.mass_kg().max(n.patch.initial_kg * 0.1)
            };
            if !n.present {
                continue;
            }
            let free = wind - n.velocity;
            let density = n.patch.area_m2 * n.inv_mass;
            let normal = self.normal(i);
            let n = &mut self.nodes[i];
            let across = normal.dot(free);
            let pressure = (normal * (across * across.abs()) + free * free.length() * 0.035) * 0.67;
            n.velocity += (pressure * density * dt).clamp_length_max(0.63 * free.length());
        }
        for sub in 0..STEPS {
            for (i, n) in self.nodes.iter_mut().enumerate() {
                n.start = n.pos;
                if !n.present {
                    continue;
                }
                if let Some(target) = n.anchor {
                    n.pos = target;
                    n.velocity = Vec3::ZERO;
                } else {
                    n.velocity.z -= GRAVITY * h;
                    n.pos += n.velocity * h;
                    if let Some(pick) = grab
                        && i == pick.node
                        && pick.goal.is_finite()
                    {
                        let force = (pick.goal - n.pos) * 180. - n.velocity * 0.69;
                        n.pos += (force.clamp_length_max(12.) * (h * h * n.inv_mass))
                            .clamp_length_max(0.022);
                    }
                }
            }
            for l in &mut self.links {
                l.lambda = 0.;
            }
            for pass in 0..PASSES {
                self.constraints(h, (sub + pass) % 2 == 1, pass + 1 == PASSES);
            }
            if sub % 2 == 1 {
                self.self_contacts();
            }
            for n in &mut self.nodes {
                if n.inv_mass == 0. {
                    continue;
                }
                let ground = support(n.pos.truncate()) + 0.006;
                if n.pos.z < ground {
                    let rel = n.pos - n.start;
                    let friction = (ground - n.pos.z)
                        * (0.59 + 0.21 * n.patch.saturation() - 0.36 * n.patch.oil_fraction());
                    n.pos -= rel.truncate().clamp_length_max(friction).extend(0.);
                    n.pos.z = ground;
                }
                for body in contacts {
                    let Some(correction) = body.project(n.pos, 0.009) else {
                        continue;
                    };
                    let velocity = body.velocity + body.spin.cross(n.pos - body.center);
                    let relative = n.pos - n.start - velocity * h;
                    let normal = correction.normalize_or_zero();
                    let slip = relative - normal * normal.dot(relative);
                    let friction = (0.44 + 0.21 * n.patch.saturation()
                        - 0.31 * n.patch.oil_fraction())
                        * correction.length();
                    let dp = correction - slip.clamp_length_max(friction);
                    n.pos += dp;
                    if body.dynamic {
                        react(FabricImpulse {
                            id: body.id,
                            point: n.pos,
                            impulse: -dp.clamp_length_max(0.05) / (h * n.inv_mass),
                        });
                    }
                }
                let damping = 1. / (1. + h * (0.34 + 0.44 * n.patch.saturation()));
                n.velocity = ((n.pos - n.start) * (damping / h)).clamp_length_max(14.);
            }
        }
        self.step_count += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const DT: f32 = 1. / 60.;
    fn panel() -> Fabric {
        Fabric::new(Sheet {
            corner: Vec3::new(0., -0.53, 1.76),
            across: Vec3::Y * 1.06,
            down: -Vec3::Z,
            columns: 23,
            rows: 21,
            slack: 0.049,
        })
        .unwrap()
    }
    fn settle(f: &mut Fabric, n: usize, wind: Vec3) {
        for _ in 0..n {
            f.step(DT, wind, None, &[], |_| 0., |_| {});
        }
    }

    #[test]
    fn wet_mass_changes_sag_and_wind_response_without_moving_the_pins() {
        let mut dry = panel();
        let initial = dry.mass_kg();
        settle(&mut dry, 90, Vec3::ZERO);
        let mut soaked = dry.clone();
        let caught = soaked.soak(Vec3::Z, 4., 1.4, 22.);
        assert!((soaked.mass_kg() - initial - caught as f64).abs() < 2e-6);
        for f in [&mut dry, &mut soaked] {
            settle(f, 180, Vec3::ZERO);
        }
        let mid = |f: &Fabric| f.nodes[11].pos.z;
        eprintln!(
            "cotton {:.4} kg, held {:.4} kg, top dry {:.4} m wet {:.4} m, tears {} {}",
            initial,
            caught,
            mid(&dry),
            mid(&soaked),
            dry.torn,
            soaked.torn
        );
        assert!(mid(&soaked) < mid(&dry) - 0.0007);
        let drift =
            |f: &Fabric| f.nodes.iter().map(|n| n.pos.x).sum::<f32>() / (f.nodes.len() as f32);
        for f in [&mut dry, &mut soaked] {
            settle(f, 90, Vec3::X * 2.35);
            assert_eq!(f.torn, 0);
            assert_eq!(f.nodes[0].pos, f.sheet.corner);
            assert!(
                f.nodes
                    .iter()
                    .all(|n| n.pos.is_finite() && n.velocity.length() < 7.)
            );
        }
        eprintln!("deflection dry={} wet={}", drift(&dry), drift(&soaked));
        assert!(drift(&dry) > drift(&soaked) + 0.04);
    }

    #[test]
    fn wicking_spreads_a_finite_load_and_gravity_favours_the_lower_hem() {
        let mut f = panel();
        let index = f.nodes.len() / 2;
        let kg = f.soak(f.nodes[index].pos, 0.036, 0.002, 18.);
        for _ in 0..46 {
            f.exchange(
                Environment {
                    humidity: 1.,
                    ..Default::default()
                },
                Vec3::ZERO,
                DT,
            );
        }
        let below = f.nodes[index + f.sheet.columns].patch.water_kg;
        let above = f.nodes[index - f.sheet.columns].patch.water_kg;
        assert!(above > 0. && below > above);
        assert!((kg as f64 - f.water_lost_kg - f.water_kg()).abs() < 1e-8);
        let saved = bincode::serialize(&f).unwrap();
        let mut copy: Fabric = bincode::deserialize(&saved).unwrap();
        settle(&mut f, 20, Vec3::X);
        settle(&mut copy, 20, Vec3::X);
        assert_eq!(f.nodes[index].pos, copy.nodes[index].pos);
    }

    #[test]
    fn burned_fibres_remove_constraints_and_open_a_hole_in_the_actual_mesh() {
        let mut f = panel();
        let index = f.nodes.len() / 2;
        let initial = f.mass_kg();
        let triangles = f.triangles().count();
        let w = f.sheet.columns;
        for tick in 0..252 {
            if tick < 41 {
                for j in [index, index - w, index + 1, index - w + 1] {
                    f.heat[j] += f.nodes[j].patch.area_m2 * 230_000.;
                }
            }
            f.exchange(Environment::default(), Vec3::ZERO, DT);
            f.step(DT, Vec3::ZERO, None, &[], |_| 0., |_| {});
        }
        eprintln!(
            "faces retained {}/{} broken={}",
            f.triangles().count(),
            triangles,
            f.torn
        );
        assert!(!f.nodes[index].present && f.torn > 0);
        assert!(f.triangles().count() + 8 < triangles);
        assert!(f.nodes[index - w * 2].patch.integrity() < 0.5);
        assert!((initial - f.gas_lost_kg - f.mass_kg()).abs() < 2e-6);
    }

    #[test]
    fn excessive_tension_breaks_a_pinned_seam_but_compression_does_not() {
        let mut f = panel();
        let top = f.nodes[0].pos;
        let edge = |f: &Fabric| {
            f.triangles()
                .any(|ids| ids.contains(&0) && ids.contains(&1))
        };
        f.nodes[1].anchor = Some(top + Vec3::Y * 0.024);
        settle(&mut f, 12, Vec3::ZERO);
        assert!(edge(&f));
        f.nodes[1].anchor = Some(top + Vec3::Y * 0.099);
        settle(&mut f, 12, Vec3::ZERO);
        assert!(!edge(&f));
    }

    #[test]
    fn a_released_panel_drapes_over_a_body_and_returns_load_to_it() {
        let mut f = panel();
        f.unpin(f.sheet.corner);
        f.unpin(f.sheet.corner + f.sheet.across);
        let b = FabricContact {
            id: 11,
            center: Vec3::new(0., 0., 0.42),
            rotation: Quat::IDENTITY,
            half: Vec3::splat(0.31),
            velocity: Vec3::ZERO,
            spin: Vec3::ZERO,
            rounded: true,
            dynamic: true,
        };
        let mut transferred = Vec3::ZERO;
        for _ in 0..112 {
            f.step(
                DT,
                Vec3::X * 0.21,
                None,
                &[b],
                |_| 0.,
                |hit| transferred += hit.impulse,
            );
        }
        assert!(transferred.z < -0.02);
        assert!(
            f.nodes
                .iter()
                .all(|n| n.pos.z >= 0.005 && n.pos.distance(b.center) >= 0.309)
        );
    }
}
