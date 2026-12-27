//! Closed boulders are carved here, independently of any habitat scan.
//! All three surfaces, the support points, displaced volume and inertia
//! use the same local box. Its origin lies at the bottom, not the centre.
use super::{LEVELS, Object, Species, hash};
use crate::{Vec2, Vec3, coast::geology, sim::units::to_meters};
use rayon::prelude::*;
use std::{collections::BTreeMap, sync::OnceLock};

pub const FORMS: usize = 32;
const CENTRE: Vec3 = Vec3::new(0., 0., 0.5);

#[derive(Clone, Copy, Debug)]
pub struct Site {
    pub p: Vec3,
    pub n: Vec3,
    /// Exposed seam and mineral variation.
    pub patina: Vec2,
}
#[derive(Clone, Debug)]
pub struct Surface {
    pub sites: Vec<Site>,
    pub indices: Vec<u32>,
}
#[derive(Debug)]
pub struct Stone {
    pub surfaces: [Surface; LEVELS],
    pub support: Vec<Vec3>,
    /// Volume in the local [-1,1] x [-1,1] x [0,1] box.
    pub volume: f32,
    /// Local centroids and fractions of the displaced volume.
    pub parcels: Vec<(Vec3, f32)>,
}
impl Object {
    pub fn stone_id(self) -> Option<usize> {
        matches!(self.kind, Species::Rock | Species::Pebble)
            .then(|| (hash(self.id, 421, 7) as usize) % FORMS)
    }
    pub fn stone_scale(self) -> Vec3 {
        Vec3::new(self.radius, self.width, self.height)
    }
}

pub fn stock() -> &'static [Stone] {
    static STONES: OnceLock<Vec<Stone>> = OnceLock::new();
    STONES.get_or_init(|| {
        (0..FORMS)
            .into_par_iter()
            .map(|i| carve(hash(371718, i as i32, 13)))
            .collect()
    })
}

fn surface(seed: u32, steps: usize) -> Surface {
    // A dyadic lattice makes the two copies of every seam sample bit
    // identical. Weld them so every directed edge has exactly one reverse.
    let m = geology::stone(Vec3::new(2., 2., 1.), seed, steps, 0);
    let extent = to_meters(m.bounds.max - m.bounds.min);
    let scale = Vec3::new(2., 2., 1.) / extent;
    let mut ids = BTreeMap::new();
    let mut sites = Vec::new();
    let mut remap = Vec::with_capacity(m.vertices.len());
    for v in m.vertices {
        let p = to_meters(v.pos) * scale + CENTRE;
        let key = p.to_array().map(|x| if x == 0. { 0 } else { x.to_bits() });
        let id = ids.entry(key).or_insert_with(|| {
            let id = sites.len() as u32;
            sites.push(Site {
                p,
                n: (v.normal / scale).normalize_or_zero(),
                patina: v.uv,
            });
            id
        });
        remap.push(*id);
    }
    let indices = m.indices.into_iter().map(|i| remap[i as usize]).collect();
    Surface { sites, indices }
}

fn carve(seed: u32) -> Stone {
    let surfaces = [32, 8, 4].map(|steps| surface(seed, steps));
    let fine = &surfaces[0];
    let mut support = Vec::new();
    let mut include = |axis: Vec3| {
        let mut depth = f32::NEG_INFINITY;
        let mut best = Vec3::ZERO;
        for v in &fine.sites {
            let d = axis.dot(v.p);
            if d > depth {
                best = v.p;
                depth = d;
            }
        }
        if !support.contains(&best) {
            support.push(best);
        }
    };
    for d in [Vec3::X, Vec3::Y, Vec3::Z] {
        include(d);
        include(-d);
    }
    for i in 0..96 {
        let t = i as f32 + 0.5;
        let z = 1. - t / 48.;
        let u = Vec2::from_angle(t * 2.3999631) * (1. - z * z).sqrt();
        include(u.extend(2. * z));
    }
    // Tetrahedral quadrature relative to an interior point. Combine
    // neighbouring sectors before using them as buoyancy application sites.
    let mut bins = [(glam::DVec3::ZERO, 0f64); 18];
    for tri in fine.indices.as_chunks::<3>().0 {
        let vertex = |i: usize| (fine.sites[tri[i] as usize].p - CENTRE).as_dvec3();
        let (a, b, c) = (vertex(0), vertex(1), vertex(2));
        let v = a.dot(b.cross(c)) / 6.;
        let q = (a + b + c) * 0.25;
        let bin = |s: f64| {
            if s < -0.29 {
                0
            } else if s > 0.29 {
                2
            } else {
                1
            }
        };
        let j = bin(q.x) + 3 * bin(q.y) + if q.z > 0. { 9 } else { 0 };
        bins[j].0 += (q + CENTRE.as_dvec3()) * v;
        bins[j].1 += v;
    }
    let volume = bins.iter().map(|x| x.1).sum::<f64>();
    let parcels = bins
        .into_iter()
        .filter(|(_, v)| *v > 1e-8)
        .map(|(p, v)| ((p / v).as_vec3(), (v / volume) as f32))
        .collect();
    Stone {
        surfaces,
        support,
        volume: volume as f32,
        parcels,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn closed_outward_stones_preserve_volume_support_and_silhouette() {
        let mut min = 4.0f32;
        let mut max = 0.0f32;
        for stone in stock() {
            min = min.min(stone.volume);
            max = max.max(stone.volume);
            assert!((1.0..3.7).contains(&stone.volume));
            assert!(stone.support.len() > 24);
            assert!((stone.parcels.iter().map(|p| p.1).sum::<f32>() - 1.).abs() < 1e-5);
            for &v in &stone.support {
                assert!(stone.surfaces[0].sites.iter().any(|u| u.p == v));
            }
            for shell in &stone.surfaces {
                let mut edges = BTreeMap::new();
                for tri in shell.indices.as_chunks::<3>().0 {
                    for j in 0..3 {
                        *edges.entry((tri[j], tri[(j + 1) % 3])).or_insert(0u32) += 1;
                    }
                }
                for (&(a, b), &n) in &edges {
                    assert!(a != b && n == 1);
                    assert_eq!(edges.get(&(b, a)), Some(&1));
                }
                assert_eq!(
                    shell.sites.len() + shell.indices.len() / 3,
                    edges.len() / 2 + 2
                );
                for v in &shell.sites {
                    assert!(v.p.is_finite() && v.n.is_normalized());
                    assert!(v.p.z >= -0.00001 && v.p.z <= 1.00001);
                    assert!(v.p.truncate().abs().max_element() <= 1.00001);
                }
            }
        }
        println!(
            "{} closed stone forms, unit volumes {min:.3}..{max:.3}",
            stock().len()
        );
        assert!(max - min > 0.4);
    }
}
