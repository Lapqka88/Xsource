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
struct Stress {
    load: Vec3,
    history: coast::Loading,
    missing: u8,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Bed {
    stress: BTreeMap<(u32, u32), Stress>,
    origin: Option<Vec3>,
    pub(super) ledge: Option<ColliderHandle>,
    revision: u64,
    tiles: Vec<ColliderHandle>,
    masked: BTreeMap<usize, ColliderHandle>,
}
impl Wilderness {
    pub(in crate::sim) fn sync_shore(&mut self, r: &mut RigidWorld) {
        let bed = &mut self.bed;
        let next = self.shore.as_ref().map(|s| s.origin);
        if next != bed.origin {
            bed.stress.clear();
            if let Some(h) = bed.ledge.take() {
                r.world.remove_collider(h);
            }
            bed.revision = u64::MAX;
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
        if s.ground.section_version() != bed.revision {
            bed.revision = s.ground.section_version();
            let half = crate::coast::CELL * 0.5;
            let spans: Vec<_> = s
                .ground
                .ledges()
                .map(|(p, band)| {
                    let middle = (band.top + band.bottom) * 0.5;
                    (
                        Pose::from_translation(p.extend(middle)),
                        SharedShape::cuboid(
                            half,
                            half,
                            ((band.top - band.bottom) * 0.5).max(0.00001),
                        ),
                    )
                })
                .collect();
            if spans.is_empty() {
                if let Some(h) = bed.ledge.take() {
                    r.world.remove_collider(h);
                }
            } else {
                let shape = SharedShape::compound(spans);
                if let Some(h) = bed.ledge {
                    r.world.colliders[h].set_shape(shape);
                } else {
                    let col = ColliderBuilder::new(shape)
                        .translation(s.origin)
                        .friction(0.81);
                    bed.ledge = Some(r.world.insert_collider(col, None));
                }
            }
        }
    }

    // Each Rapier substep can emit many manifolds for a single hull resting
    // across two or more heightfield tiles. Keep the vertical resultant and
    // its first moment. Apply the soil law once per collider per full step.
    pub(in crate::sim) fn collect_shore(&mut self, r: &RigidWorld) {
        let Some(s) = &self.shore else { return };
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
            let Some(h) = world.colliders[handle].parent() else {
                continue;
            };
            let b = &world.bodies[h];
            if !b.is_dynamic() || b.is_sleeping() {
                continue;
            }
            let mut load = Vec3::ZERO;
            for m in pair.solver_manifolds() {
                let vertical = if first {
                    m.data.normal.z
                } else {
                    -m.data.normal.z
                };
                if vertical <= 0. {
                    continue;
                }
                for hit in &m.data.solver_contacts {
                    let j = m.points[hit.contact_indices()[0] as usize].data.impulse * vertical;
                    if j <= 0. {
                        continue;
                    }
                    let (p, q) = m.data.solver_contact_world_points(hit, &world.bodies);
                    let xy = s.local(if first { p } else { q }.truncate());
                    load += xy.extend(1.) * j;
                }
            }
            if load.z > 0.00001 {
                self.bed
                    .stress
                    .entry(handle.into_raw_parts())
                    .or_default()
                    .load += load;
            }
        }
    }

    pub(in crate::sim) fn press_shore(&mut self, r: &mut RigidWorld, dt: f32) {
        let Some(s) = &mut self.shore else { return };
        let world = &mut r.world;
        self.bed.stress.retain(|&(index, generation), stamp| {
            let load = std::mem::take(&mut stamp.load);
            if load.z <= 0.0001 {
                stamp.missing += 1;
                return stamp.missing <= 4;
            }
            stamp.missing = 0;
            let col = &world.colliders[ColliderHandle::from_raw_parts(index, generation)];
            let Some(h) = col.parent() else { return false };
            let b = &mut world.bodies[h];
            let support = load.truncate() / load.z;
            if !crate::coast::Ground::contains(support) {
                return false;
            }
            let point = s.origin + support.extend(s.ground.elevation(support));
            let slip = b.velocity_at_point(point).truncate();
            let response = s.ground.response(support);
            let half = col.compute_aabb().half_extents();
            let radius = half.min_element().max(0.012);
            // Hysteresis of the berm resists rolling most on yielding
            // ground. Limit both impulses by the actual momentum available.
            let sink = (0.12 + 0.04 * response.saturated - 0.068 * response.bond)
                * (1. - 0.42 * (s.ground.compaction(support) / 0.05).clamp(0., 1.));
            let rot = *b.rotation();
            let l = rot
                * (b.mass_properties()
                    .local_mprops
                    .reconstruct_inertia_matrix()
                    * (rot.inverse() * b.angvel()));
            let torque = -l.clamp_length_max(load.z * radius * sink);
            b.apply_torque_impulse(torque, false);
            let lateral = b.linvel().truncate();
            if let Some(dir) = slip.try_normalize() {
                let limit = lateral.dot(dir).max(0.) * b.mass();
                let j = -dir * (sink * load.z * 0.68).min(limit);
                b.apply_impulse(j.extend(0.), false);
            }

            let mut pose = *col.position();
            pose.translation -= s.origin;
            let hull = col.shape().as_convex_polyhedron();
            let (center, radii, axis) = if let Some(hull) = hull {
                // A tipped standing slab has very different projected
                // dimensions. Fit the actual projected support in the bed.
                let axis = (pose.rotation * Vec3::X)
                    .truncate()
                    .try_normalize()
                    .unwrap_or(Vec2::X);
                let mut low = Vec2::splat(f32::INFINITY);
                let mut high = -low;
                for &p in hull.points() {
                    let d = (pose * p).truncate();
                    let local = Vec2::new(axis.dot(d), axis.perp_dot(d));
                    low = low.min(local);
                    high = high.max(local);
                }
                let mid = (high + low) * 0.5;
                (axis * mid.x + axis.perp() * mid.y, (high - low) * 0.5, axis)
            } else {
                (
                    support,
                    Vec2::new(1.24, 1.) * radius.min(0.31),
                    slip.try_normalize().unwrap_or(Vec2::X),
                )
            };
            let Some(impulse) = stamp
                .history
                .advance(center, axis, load.z, b.mass() * dt * 9.81)
            else {
                return true;
            };
            let imprint = hull.and_then(|h| crate::coast::Imprint::from_hull(&s.ground, h, pose));
            s.ground.press(
                Footprint {
                    center,
                    axis,
                    radii,
                    impulse,
                    slip,
                },
                dt,
                imprint.as_ref(),
            );
            true
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{coast::SoilMemory, sim::rigid::SUBSTEPS};

    // Identical dynamic body across four Rapier tiles, with no wave or
    // external edits. Isolate the material response from the slope.
    fn trial(wet: f32, shift: f32, lift: f32) -> (f32, f32, f32) {
        let c = Config {
            span: 1024,
            ..Default::default()
        };
        let scene = c.scene(Landmark::Surf).unwrap();
        let mut sim = Simulation::start(&scene);
        let w = sim.wilderness.as_mut().unwrap();
        let r = &mut sim.rigids;
        let s = w.shore.as_mut().unwrap();
        let origin = s.origin;
        s.ground = SoilMemory::default().load(origin.truncate(), |_| {
            (0., wet, 0., crate::coast::Soil::BeachSand)
        });
        // Replace the field colliders to match the artificial level bed.
        w.bed.origin = None;
        w.sync_shore(r);
        for (_, a) in std::mem::take(&mut w.active) {
            r.world.remove_collider(a.handle);
        }
        let o = Object {
            id: 0xffe00009,
            kind: Species::Rock,
            pos: origin + Vec3::new(shift, shift, lift),
            yaw: 0.23,
            radius: 0.342,
            width: 0.239,
            height: 0.375,
        };
        let expected = o.rest_pose(&w.world);
        w.release_object(r, o);
        let f = &w.moved[&o.id];
        assert_eq!(f.pos, expected.0);
        assert!(f.rotation.dot(expected.1) > 0.99999);
        let h = f.handle.unwrap();
        r.world.bodies[h].set_position(Pose::from_parts(o.pos, Quat::from_rotation_z(o.yaw)), true);
        let mut lost = 0.;
        let mut cutoff = 0.;
        for frame in 0..165 {
            w.settle_bed(r);
            w.sync_shore(r);
            for k in 0..SUBSTEPS {
                r.substep(k, None);
                w.collect_shore(r);
            }
            w.press_shore(r, FIXED_STEP);
            let b = &r.world.bodies[h];
            let lowest = crate::wild::boulder::stock()[o.stone_id().unwrap()]
                .support
                .iter()
                .map(|&v| (*b.position() * (v * o.stone_scale())).z - origin.z)
                .fold(f32::INFINITY, f32::min);
            lost = -lowest;
            if frame == 110 {
                cutoff = lost;
            }
        }
        let g = &w.shore.as_ref().unwrap().ground;
        let rim = g.heights().iter().copied().fold(0., f32::max);
        let displaced = g
            .heights()
            .iter()
            .copied()
            .filter(|z| *z < 0.)
            .sum::<f32>()
            .abs()
            * crate::coast::CELL.powi(2);
        println!(
            "wet {wet} x {shift} height {lift}, sink {lost:.4} m, berm {rim:.4} m, displ {displaced:.6} m3, mass error {:.8}",
            g.volume_error()
        );
        assert!(rim > 0.0001 && displaced > 0.00001);
        assert!(g.volume_error().abs() < 1e-5);
        assert!((cutoff - lost).abs() < 0.005, "bed kept sinking");
        assert!(r.world.bodies[h].linvel().length() < 0.045);
        (lost, displaced, rim)
    }

    #[test]
    fn boulder_load_follows_hull_bearing_and_survives_tile_boundaries() {
        let dry = trial(0., 0., 0.);
        let damp = trial(0.34, 0., 0.);
        let saturated = trial(1., 0., 0.);
        let offset = trial(0., 0.8, 0.);
        let impact = trial(0., 0.8, 0.62);
        assert!(damp.0 + 0.001 < dry.0 && damp.1 < dry.1);
        // A fully saturated bed has a lower angle of repose. The
        // resulting depression is wider, so compare volume and berm
        // rather than the height of a single extremal hull point.
        assert!(saturated.0 > damp.0 && saturated.1 > dry.1 && saturated.2 > dry.2);
        assert!((offset.0 - dry.0).abs() < 0.01);
        assert!(impact.1 > offset.1);
    }
}
