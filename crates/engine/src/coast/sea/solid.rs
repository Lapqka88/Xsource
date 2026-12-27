//! Intersect the actual moving collision hull with the water columns.
//! In particular the narrow end of a tipped boulder displaces less water
//! than a vertical cylinder enclosing the whole body.
use super::*;
use rapier3d::parry::{math::Pose, shape::ConvexPolyhedron};

impl Sea {
    pub(super) fn occupy(&mut self, ground: &Ground, i: usize, bot: f32, top: f32) {
        let bed = ground.z[Self::bed_index(i)];
        let occupied = if bot < bed + 0.052 {
            top - bed
        } else {
            // A suspended object only displaces its immersed fraction.
            (top.min(self.cells[i].level()) - bot).min(self.cells[i].depth + 0.5)
        };
        self.cover[i] = self.cover[i].max(occupied.min(3.));
    }

    pub(crate) fn obstacle_hull(&mut self, ground: &Ground, hull: &ConvexPolyhedron, pose: Pose) {
        let max = Vec2::new((W - 1) as f32, (H - 1) as f32);
        let mut lo = max;
        let mut hi = Vec2::ZERO;
        let points: Vec<_> = hull
            .points()
            .iter()
            .map(|&v| {
                let p = pose * v;
                let grid = (p.truncate() + EXTENT) / DX;
                lo = lo.min(grid);
                hi = hi.max(grid);
                grid.extend(p.z)
            })
            .collect();
        lo = lo.ceil().max(Vec2::ZERO);
        hi = hi.floor().min(max);
        if !lo.cmple(hi).all() || (hi - lo).max_element() > 64. {
            return;
        }
        let width = (hi.x - lo.x) as usize + 1;
        let rows = (hi.y - lo.y) as usize + 1;
        let mut columns = vec![(f32::INFINITY, f32::NEG_INFINITY); width * rows];
        for face in hull.faces() {
            let start = face.first_vertex_or_edge as usize;
            let ids =
                &hull.vertices_adj_to_face()[start..start + face.num_vertices_or_edges as usize];
            let a = points[ids[0] as usize];
            for pair in ids[1..].windows(2) {
                let b = points[pair[0] as usize];
                let c = points[pair[1] as usize];
                let ab = b - a;
                let ac = c - a;
                let det = ab.truncate().perp_dot(ac.truncate());
                if det.abs() < 1e-8 {
                    continue;
                }
                let lower = a.min(b).min(c).truncate().ceil().max(lo);
                let upper = a.max(b).max(c).truncate().floor().min(hi);
                if !lower.cmple(upper).all() {
                    continue;
                }
                for y in lower.y as usize..=upper.y as usize {
                    for x in lower.x as usize..=upper.x as usize {
                        let ap = Vec2::new(x as f32, y as f32) - a.truncate();
                        let u = ap.perp_dot(ac.truncate()) / det;
                        let v = ab.truncate().perp_dot(ap) / det;
                        if u.min(v) < -0.0001 || u + v > 1.0001 {
                            continue;
                        }
                        let z = a.z + u * ab.z + v * ac.z;
                        let (bottom, top) =
                            &mut columns[(y - lo.y as usize) * width + x - lo.x as usize];
                        *bottom = bottom.min(z);
                        *top = top.max(z);
                    }
                }
            }
        }
        let base = lo.y as usize * W + lo.x as usize;
        for (k, (bottom, top)) in columns.into_iter().enumerate() {
            if top > bottom {
                self.occupy(ground, base + (k / width) * W + k % width, bottom, top);
            }
        }
    }
}
