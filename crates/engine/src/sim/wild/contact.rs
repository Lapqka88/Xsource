//! Replace coarse tiles under the high-resolution patch. Cutting out covered
//! cells is essential: a second, immutable collider would fill every hole.
use super::*;
use crate::{
    coast::{EXTENT, Footprint},
    sim::coast,
    wild::TILE,
};
use rapier3d::parry::shape::HeightFieldCellStatus;

#[derive(Clone, Debug, Default)]
pub(super) struct Bed {
    origin: Option<Vec3>,
    tiles: Vec<ColliderHandle>,
    masked: BTreeMap<usize, ColliderHandle>,
}
impl Wilderness {
    pub(in crate::sim) fn sync_shore(&mut self, r: &mut RigidWorld) {
        let bed = &mut self.bed;
        let next = self.shore.as_ref().map(|s| s.origin);
        if next != bed.origin {
            for h in bed.tiles.drain(..) {
                r.world.remove_collider(h);
            }
            for (id, h) in std::mem::take(&mut bed.masked) {
                if self.chunks.get(&id).is_some_and(|c| c.ground == h) {
                    let col = bodies::ground(&self.world, id).build();
                    r.world.colliders[h].set_shape(col.shared_shape().clone());
                }
            }
            bed.origin = next;
        }
        let Some(s) = &mut self.shore else { return };
        if bed.tiles.is_empty() {
            for t in 0..coast::COLS * coast::ROWS {
                let p = (Vec2::new((t % coast::COLS) as f32, (t / coast::COLS) as f32)
                    + Vec2::splat(0.5))
                    * coast::SIZE
                    - EXTENT;
                let col = ColliderBuilder::new(coast::field(t, &s.ground))
                    .position(Pose::from_parts(
                        s.origin + p.extend(0.),
                        Quat::from_rotation_x(std::f32::consts::FRAC_PI_2),
                    ))
                    .friction(s.ground.response(p).friction)
                    .restitution(0.01);
                bed.tiles.push(r.world.insert_collider(col, None));
            }
        }
        let step = self.world.step;
        for (&i, c) in &self.chunks {
            if bed.masked.get(&i) == Some(&c.ground) {
                continue;
            }
            let center = self.world.tiles[i].center - s.origin.truncate();
            if (center.abs() - EXTENT).max_element() > TILE as f32 * 0.5 {
                continue;
            }
            let col = &mut r.world.colliders[c.ground];
            if let Some(hf) = col.shape_mut().as_heightfield_mut() {
                for row in 0..hf.nrows() {
                    for col in 0..hf.ncols() {
                        let p = center
                            + Vec2::new(
                                (col as f32 + 0.5) * step - TILE as f32 * 0.5,
                                TILE as f32 * 0.5 - (row as f32 + 0.5) * step,
                            );
                        if (p.abs() + Vec2::splat(step * 0.5))
                            .cmple(EXTENT + Vec2::splat(0.001))
                            .all()
                        {
                            hf.set_cell_status(row, col, HeightFieldCellStatus::CELL_REMOVED);
                        }
                    }
                }
            }
            bed.masked.insert(i, c.ground);
        }
        coast::sync_field(&mut s.ground, &bed.tiles, r);
    }

    pub(in crate::sim) fn press_shore(&mut self, r: &RigidWorld, dt: f32) {
        let Some(s) = &mut self.shore else { return };
        let world = &r.world;
        for pair in world.contact_pairs() {
            if !pair.has_any_active_contact() {
                continue;
            }
            let (handle, first) = if self.bed.tiles.contains(&pair.collider1) {
                (pair.collider2, true)
            } else if self.bed.tiles.contains(&pair.collider2) {
                (pair.collider1, false)
            } else {
                continue;
            };
            let col = &world.colliders[handle];
            let Some(h) = col.parent() else { continue };
            let b = &world.bodies[h];
            if !b.is_dynamic() || b.is_sleeping() {
                continue;
            }
            let aabb = col.compute_aabb();
            let radius = aabb.half_extents().min_element().clamp(0.042, 0.31);
            for m in pair.solver_manifolds() {
                let mut total = 0.;
                let mut point = Vec3::ZERO;
                for hit in &m.data.solver_contacts {
                    let impulse = m.points[hit.contact_indices()[0] as usize].data.impulse;
                    if impulse <= 0. {
                        continue;
                    }
                    let (p, q) = m.data.solver_contact_world_points(hit, &world.bodies);
                    total += impulse;
                    point += if first { p } else { q } * impulse;
                }
                if total < 0.005 {
                    continue;
                }
                let point = point / total;
                let xy = s.local(point.truncate());
                if !crate::coast::Ground::contains(xy) {
                    continue;
                }
                let slip = b.velocity_at_point(point).truncate();
                let axis = slip.try_normalize().unwrap_or(Vec2::X);
                if slip.length_squared() > 0.00006 || total > b.mass() * dt * 9.81 * 1.16 {
                    s.ground.compress(
                        Footprint {
                            center: xy,
                            axis,
                            radii: Vec2::new(radius * 1.24, radius),
                            impulse: total,
                            slip,
                        },
                        dt,
                    );
                }
            }
        }
    }
}
