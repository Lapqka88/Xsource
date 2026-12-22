//! Query nearby ambient cubes once per instance. The shader uses the
//! surface normal to evaluate each cube, including on moving actors.
use glam::{IVec3, Vec3};
use std::collections::HashMap;
use wgpu::{Buffer, BufferUsages, Device};
use xsource::Scene;

const CELL: f32 = 224.;
const WEIGHT_MAX: f32 = 16383.;

pub fn storage(device: &Device, s: &Scene) -> Buffer {
    let mut cubes: Vec<_> = s
        .space
        .probes
        .iter()
        .map(|p| p.irradiance.map(|rgb| rgb.extend(0.).to_array()))
        .collect();
    if cubes.is_empty() {
        cubes.push([[0.; 4]; 6]);
    }
    super::geometry::buffer(device, "BSP ambient cubes", BufferUsages::STORAGE, &cubes)
}
#[derive(Default)]
pub struct Grid {
    map: HashMap<IVec3, Vec<usize>>,
    cache: HashMap<usize, (Vec3, [u32; 4])>,
}
fn cell(p: Vec3) -> IVec3 {
    (p / CELL).floor().as_ivec3()
}
impl Grid {
    pub fn new(s: &Scene) -> Self {
        let mut grid = Grid::default();
        for (index, p) in s.space.probes.iter().enumerate() {
            grid.map.entry(cell(p.position)).or_default().push(index);
        }
        grid
    }
    pub fn nearest(&mut self, s: &Scene, id: usize, center: Vec3) -> [u32; 4] {
        if self.map.is_empty() {
            return [0; 4];
        }
        if let Some((p, cached)) = self.cache.get(&id)
            && p.distance_squared(center) < 16.
        {
            return *cached;
        }
        let mut best = [(f32::INFINITY, 0usize); 4];
        let key = cell(center);
        for z in -1..=1 {
            for y in -1..=1 {
                for x in -1..=1 {
                    let Some(indices) = self.map.get(&key.saturating_add(IVec3::new(x, y, z)))
                    else {
                        continue;
                    };
                    for &i in indices {
                        let Some(probe) = s.space.probes.get(i) else {
                            continue;
                        };
                        let d = probe.position.distance_squared(center);
                        if d >= best[3].0 || d > CELL * CELL {
                            continue;
                        }
                        let mut item = (d, i);
                        for curr in &mut best {
                            if item.0 < curr.0 {
                                std::mem::swap(curr, &mut item);
                            }
                        }
                    }
                }
            }
        }
        let weights = best.map(|(d, _)| 1. / (d + 64.));
        let total = weights.iter().sum::<f32>().max(1e-12);
        // 18 bits for the cube index, 14 bits for a normalized weight.
        let packed = std::array::from_fn(|i| {
            ((weights[i] / total * WEIGHT_MAX).round() as u32) << 18 | best[i].1 as u32
        });
        self.cache.insert(id, (center, packed));
        packed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    #[test]
    fn cube_weights_are_normalized_and_follow_moving_props() {
        let mut s = Scene::new("test");
        for i in 0..6 {
            Arc::make_mut(&mut s.space)
                .probes
                .push(xsource::AmbientProbe {
                    position: Vec3::X * i as f32 * 100.,
                    irradiance: [Vec3::ONE; 6],
                });
        }
        let mut g = Grid::new(&s);
        let sample = g.nearest(&s, 11, Vec3::X * 200.);
        assert_eq!(sample[0] & 0x3ffff, 2);
        let sum: u32 = sample.iter().map(|w| w >> 18).sum();
        assert!(sum.abs_diff(16383) <= 2);
        assert_eq!(g.nearest(&s, 11, Vec3::X * 400.)[0] & 0x3ffff, 4);
        assert_eq!(g.nearest(&s, 11, Vec3::X * 4000.), [0; 4]);
    }
}
