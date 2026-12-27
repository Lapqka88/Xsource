//! Rasterise only the underside of the actual collision proxy into the bed.
//! A wide, tilted slab and a narrow upright one must not leave the same bowl.
use super::{CELL, EXTENT, Ground, HEIGHT, WIDTH};
use crate::{Vec2, Vec3};
use rapier3d::parry::{math::Pose, shape::ConvexPolyhedron};

#[derive(Clone, Debug)]
pub(crate) struct Imprint {
    offset: [usize; 2],
    width: usize,
    bottom: Vec<f32>,
    support: f32,
}

impl Imprint {
    pub fn from_hull(ground: &Ground, hull: &ConvexPolyhedron, pose: Pose) -> Option<Self> {
        let grid = |p: &Vec3| {
            let v = pose * *p;
            ((v.truncate() + EXTENT) / CELL).extend(v.z)
        };
        let points: Vec<_> = hull.points().iter().map(grid).collect();
        let lower = points
            .iter()
            .copied()
            .reduce(Vec3::min)?
            .truncate()
            .ceil()
            .max(Vec2::ONE);
        let upper = points
            .iter()
            .copied()
            .reduce(Vec3::max)?
            .truncate()
            .floor()
            .min(Vec2::new((WIDTH - 2) as f32, (HEIGHT - 2) as f32));
        if !lower.cmple(upper).all() || (upper - lower).max_element() > 100. {
            return None;
        }
        let x0 = lower.x as usize;
        let y0 = lower.y as usize;
        let width = (upper.x as usize + 1) - x0;
        let height = (upper.y as usize + 1) - y0;
        let mut bottom = vec![f32::INFINITY; width * height];
        let mut support = f32::NEG_INFINITY;
        for face in hull.faces() {
            if (pose.rotation * face.normal).z >= -0.0001 {
                continue;
            }
            let start = face.first_vertex_or_edge as usize;
            let ids =
                &hull.vertices_adj_to_face()[start..start + face.num_vertices_or_edges as usize];
            let a = points[ids[0] as usize];
            for pair in ids[1..].windows(2) {
                let b = points[pair[0] as usize];
                let c = points[pair[1] as usize];
                let lo = a.min(b).min(c).truncate().ceil().max(lower);
                let hi = a.max(b).max(c).truncate().floor().min(upper);
                let ab = b - a;
                let ac = c - a;
                let det = ab.truncate().perp_dot(ac.truncate());
                if det.abs() < 1e-7 {
                    continue;
                }
                for y in lo.y as usize..=hi.y as usize {
                    for x in lo.x as usize..=hi.x as usize {
                        let ap = Vec2::new(x as f32, y as f32) - a.truncate();
                        let u = ap.perp_dot(ac.truncate()) / det;
                        let v = ab.truncate().perp_dot(ap) / det;
                        if u.min(v) < -0.0001 || u + v > 1.0001 {
                            continue;
                        }
                        let z = a.z + u * ab.z + v * ac.z;
                        let slot = &mut bottom[(y - y0) * width + x - x0];
                        *slot = slot.min(z);
                        support = support.max(ground.initial[y * WIDTH + x] - z);
                    }
                }
            }
        }
        support.is_finite().then_some(Self {
            offset: [x0, y0],
            width,
            bottom,
            support,
        })
    }

    pub fn level(&self, i: usize) -> f32 {
        self.bottom_at(i) + self.support
    }

    /// Absolute, posed underside in the local patch, independent of the
    /// bearing profile used to measure indentation from the undeformed bed.
    pub(super) fn bottom_at(&self, i: usize) -> f32 {
        let x = (i % WIDTH).wrapping_sub(self.offset[0]);
        let y = (i / WIDTH).wrapping_sub(self.offset[1]);
        if x >= self.width || y >= self.bottom.len() / self.width {
            return f32::INFINITY;
        }
        self.bottom[y * self.width + x]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Quat, coast::Footprint};

    #[test]
    fn tilted_slab_loads_only_its_low_side() {
        let points: Vec<_> = (0..8)
            .map(|i| {
                Vec3::new(
                    if i & 1 == 0 { -0.62 } else { 0.62 },
                    if i & 2 == 0 { -0.37 } else { 0.37 },
                    if i & 4 == 0 { -0.13 } else { 0.13 },
                )
            })
            .collect();
        let poly = ConvexPolyhedron::from_convex_hull(&points).unwrap();
        let p = Vec2::new(0., -3.1);
        for sign in [-1., 1.] {
            let mut ground = Ground::default();
            let shape = Imprint::from_hull(
                &ground,
                &poly,
                Pose::from_parts(p.extend(0.7), Quat::from_rotation_y(0.61 * sign)),
            )
            .unwrap();
            let low = p + Vec2::X * (0.39 * sign);
            let high = p - Vec2::X * (0.39 * sign);
            let z0 = ground.elevation(low);
            let z1 = ground.elevation(high);
            for _ in 0..15 {
                ground.press(
                    Footprint {
                        center: p,
                        axis: Vec2::X,
                        radii: Vec2::new(0.62, 0.37),
                        impulse: 300.,
                        slip: Vec2::ZERO,
                    },
                    1. / 60.,
                    Some(&shape),
                );
                ground.settle();
            }
            assert!(ground.elevation(low) < z0 - 0.045);
            assert!((ground.elevation(high) - z1).abs() < 0.005);
            assert!(ground.volume_error().abs() < 1e-5);
        }
    }
}
