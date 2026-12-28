//! Polygonise only triangles that touch a hollow column. The base mesh and
//! this mesh have identical XY diagonals. A plain column uses z - height,
//! so every intersection along the join lies on the original linear edge.
use super::Item;
use glam::Vec3;
use std::collections::{BTreeSet, HashMap};
use xsource::coast::{Ground, HEIGHT, Stratum, WIDTH};
use xsource::sim::Shore;

const STEP: f32 = 0.024;

struct Profile {
    p: Vec3,
    runs: Vec<Stratum>,
}
impl Profile {
    fn at(&self, z: f32) -> Sample {
        let mut d = z - self.p.z;
        for band in &self.runs {
            d = d.min((band.bottom - z).max(z - band.top));
        }
        Sample {
            p: self.p.truncate().extend(z),
            d,
        }
    }
}
#[derive(Clone, Copy)]
struct Sample {
    p: Vec3,
    d: f32,
}
impl Sample {
    fn crossing(self, b: Self) -> Vec3 {
        self.p.lerp(b.p, (self.d / (self.d - b.d)).clamp(0., 1.))
    }
}
fn tetra(corners: [Sample; 4], mut triangle: impl FnMut([Vec3; 3])) {
    let mut inside = [0; 4];
    let mut outside = [0; 4];
    let mut n = 0;
    for (i, p) in corners.iter().enumerate() {
        if p.d < 0. {
            inside[n] = i;
            n += 1;
        } else {
            outside[i - n] = i;
        }
    }
    if n == 0 || n == 4 {
        return;
    }
    let edge = |a: usize, b: usize| corners[inside[a]].crossing(corners[outside[b]]);
    let out = corners[outside[0]].p - corners[inside[0]].p;
    let mut emit = |mut pts: [Vec3; 3]| {
        let normal = (pts[1] - pts[0]).cross(pts[2] - pts[0]);
        if normal.length_squared() < 1e-18 {
            return;
        }
        if normal.dot(out) < 0. {
            pts.swap(1, 2);
        }
        triangle(pts)
    };
    match n {
        1 => emit([edge(0, 0), edge(0, 1), edge(0, 2)]),
        2 => {
            let a = edge(0, 0);
            let d = edge(1, 1);
            emit([a, edge(1, 0), d]);
            emit([a, edge(0, 1), d]);
        }
        _ => emit([edge(0, 0), edge(1, 0), edge(2, 0)]),
    }
}
fn key(p: Vec3) -> [i32; 3] {
    (p * 10000.).round().as_ivec3().to_array()
}

#[derive(Default)]
pub(super) struct Cache {
    signature: Vec<i32>,
    mesh: Vec<Item>,
}
impl Cache {
    pub fn append(&mut self, s: &Shore, items: &mut Vec<Item>) {
        let g = &s.ground;
        if g.overhang_nodes().next().is_none() {
            return;
        }
        let mut signature = Vec::from(s.origin.to_array().map(|x| x.to_bits() as i32));
        for i in g.overhang_nodes() {
            signature.push(i as i32);
            let x = i % WIDTH;
            let y = i / WIDTH;
            for row in y.saturating_sub(1)..=(y + 1).min(HEIGHT - 1) {
                for col in x.saturating_sub(1)..=(x + 1).min(WIDTH - 1) {
                    let j = row * WIDTH + col;
                    signature.push(g.heights()[j].to_bits() as i32);
                    signature.push((g.finish_at(j)[0] * 64.).round() as i32);
                }
            }
        }
        for (_, l) in g.ledges() {
            signature.extend([
                l.bottom.to_bits() as i32,
                l.top.to_bits() as i32,
                l.kind as i32,
                (l.saturation * 64.) as i32,
            ]);
        }
        if self.signature != signature {
            self.signature = signature;
            self.mesh.clear();
            build(s, &mut self.mesh);
        }
        items.extend_from_slice(&self.mesh);
    }
}

fn build(s: &Shore, items: &mut Vec<Item>) {
    let g = &s.ground;
    let mut cells = BTreeSet::new();
    let mut spans = HashMap::<usize, Vec<Stratum>>::new();
    for (p, slab) in g.ledges() {
        let xy = ((p + xsource::coast::EXTENT) / xsource::coast::CELL)
            .round()
            .as_uvec2();
        let k = xy.y as usize * WIDTH + xy.x as usize;
        let bands = spans.entry(k).or_default();
        if let Some(last) = bands.last_mut()
            && last.top + 0.00001 >= slab.bottom
        {
            last.top = slab.top;
        } else {
            bands.push(slab)
        }
    }
    if spans.is_empty() {
        return;
    }
    for &k in spans.keys() {
        let x = k % WIDTH;
        let y = k / WIDTH;
        for row in y.saturating_sub(1)..=y.min(HEIGHT - 2) {
            for col in x.saturating_sub(1)..=x.min(WIDTH - 2) {
                cells.insert(row * WIDTH + col);
            }
        }
    }
    let mut vertices = Vec::new();
    let mut normals = HashMap::<_, Vec3>::new();
    for i in cells {
        for ids in [[i, i + 1, i + WIDTH], [i + 1, i + WIDTH, i + WIDTH + 1]] {
            if !ids.iter().any(|k| spans.contains_key(k)) {
                continue;
            }
            let columns = ids.map(|j| Profile {
                p: Ground::point(j).extend(g.heights()[j]),
                runs: spans.get(&j).cloned().unwrap_or_default(),
            });
            let low = columns.iter().map(|c| c.p.z).fold(f32::INFINITY, f32::min);
            let high = columns
                .iter()
                .map(|c| c.runs.last().map_or(c.p.z, |b| b.top))
                .fold(f32::NEG_INFINITY, f32::max);
            let mut emit = |points: [Vec3; 3]| {
                let face = (points[1] - points[0]).cross(points[2] - points[0]);
                for p in points {
                    *normals.entry(key(p)).or_default() += face;
                    vertices.push(p);
                }
            };
            for level in ((low / STEP).floor() as i32 - 1)..=(high / STEP).ceil() as i32 {
                let [a, b, c] = columns.each_ref().map(|x| x.at(level as f32 * STEP));
                let [u, v, w] = columns.each_ref().map(|x| x.at((level + 1) as f32 * STEP));
                // Global node order determines each side diagonal, even at
                // the reverse-oriented second triangle of a terrain cell.
                tetra([a, b, c, w], &mut emit);
                tetra([a, b, v, w], &mut emit);
                tetra([a, u, v, w], &mut emit);
            }
        }
    }
    for points in vertices.as_chunks::<3>().0 {
        let q = (points[0] + points[1] + points[2]) / 3.;
        let mut material = g.material(q.truncate());
        let xy = ((q.truncate() + xsource::coast::EXTENT) / xsource::coast::CELL)
            .round()
            .as_uvec2();
        if let Some(b) = spans
            .get(&(xy.y as usize * WIDTH + xy.x as usize))
            .and_then(|bands| {
                bands
                    .iter()
                    .find(|b| q.z >= b.bottom - STEP && q.z <= b.top + STEP)
            })
        {
            material = b.kind;
        }
        for &p in points {
            let mut n = normals[&key(p)].try_normalize().unwrap_or(Vec3::Z);
            let q = p.truncate();
            let mut wet = g.wetness(q);
            let xy = ((q + xsource::coast::EXTENT) / xsource::coast::CELL)
                .round()
                .as_uvec2();
            let k = xy.y as usize * WIDTH + xy.x as usize;
            if let Some(b) = spans.get(&k).and_then(|bands| {
                bands
                    .iter()
                    .find(|b| p.z >= b.bottom - STEP && p.z <= b.top + STEP)
            }) {
                wet = b.saturation;
            } else if n.z > 0.6 {
                n = n.lerp(g.normal(q), 0.32).normalize_or_zero();
            }
            items.push(Item {
                pos: (p + s.origin).extend(material as u8 as f32 + 1.).to_array(),
                shape: n.extend(wet).to_array(),
            });
        }
    }
}
