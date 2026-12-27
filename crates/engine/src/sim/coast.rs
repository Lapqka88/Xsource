//! Sand is shared by the player controller, Rapier, the water solver and the GPU.
mod bed_contact;
pub(super) use bed_contact::BedQueries;
mod grains;
pub(super) use grains::SandTarget;
pub use grains::{Coating, Grains, Packet};
mod hand;
mod lab;
pub use hand::{CoastInput, Hand, Touch};
mod moisture;
pub use moisture::{MAX_SAMPLES as MAX_WET_SAMPLES, WetMap};
mod trials;
pub use trials::{BeachGame, BeachTrials};
mod walk;
mod water;
use super::{
    Simulation, materials,
    rigid::RigidWorld,
    units::{to_hammer, to_meters},
};
use crate::{
    Quat, Vec2, Vec3,
    coast::{CELL, EXTENT, Footprint, Ground, HEIGHT, WIDTH},
};
use rapier3d::{
    parry::{shape::HeightFieldFlags, utils::Array2},
    prelude::*,
};
use std::time::Instant;
pub use water::Immersion;

const TILE: usize = 64;
pub(super) const COLS: usize = (WIDTH - 1) / TILE;
pub(super) const ROWS: usize = (HEIGHT - 1) / TILE;
pub(super) const SIZE: f32 = TILE as f32 * CELL;

pub(super) fn field(tile: usize, sand: &Ground) -> SharedShape {
    let n = TILE + 1;
    let x0 = tile % COLS * TILE;
    let y1 = (tile / COLS + 1) * TILE;
    // Rapier's terrain is in XZ with +Y up. The collider rotation maps its
    // columns to +X and its rows to -Y. Adjacent tiles share one sample.
    let heights = Array2::from_fn(n, n, |row, col| {
        sand.heights()[(y1 - row) * WIDTH + x0 + col]
    });
    SharedShape::heightfield_with_flags(
        heights,
        Vec3::new(SIZE, 1., SIZE),
        HeightFieldFlags::FIX_INTERNAL_EDGES,
    )
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Loading {
    anchor: Vec2,
    bearing: f32,
    angle: Vec2,
    remaining: u8,
    separation: u8,
}

impl Loading {
    pub(super) fn advance(
        &mut self,
        p: Vec2,
        axis: Vec2,
        impulse: f32,
        weight: f32,
    ) -> Option<f32> {
        let travel = self.anchor.distance_squared(p);
        if self.bearing == 0.
            || self.separation > 4
            || travel > 0.019_f32.powi(2)
            || self.angle.dot(axis) < 0.985
            || impulse > weight * 4. && impulse > self.bearing * 1.25
        {
            self.remaining = 16;
            self.anchor = p;
            self.angle = axis;
            self.bearing = impulse;
        }
        self.separation = 0;
        if self.remaining == 0 {
            return None;
        }
        self.bearing += (impulse - self.bearing) * 0.18;
        self.remaining -= 1;
        Some(self.bearing)
    }
}

#[derive(Clone, Debug)]
pub struct Coast {
    pub ground: Ground,
    pub camp: Option<crate::lab::Camp>,
    pub hand: Hand,
    pub trials: BeachTrials,
    pub grains: Grains,
    pub take: Option<crate::coast::Take>,
    pub water: crate::coast::Sea,
    pub immersion: Vec<Immersion>,
    pub moisture: Vec<WetMap>,
    wet_budget: usize,
    pub ground_id: usize,
    tiles: Vec<ColliderHandle>,
    stride_m: f32,
    left: bool,
    loads: Vec<Vec3>,
    pressure: Vec<Loading>,
}

impl Coast {
    pub(super) fn new(ground_id: usize, scene: &crate::Scene, rigids: &mut RigidWorld) -> Self {
        let ground = crate::coast::ground_from_scene(scene);
        rigids.world.integration_parameters.max_ccd_substeps = 2;
        rigids
            .world
            .narrow_phase
            .set_query_dispatcher(bed_contact::BedQueries);
        rigids.set_material(ground_id, materials::lookup("sand"));
        let tiles = (0..COLS * ROWS)
            .map(|t| {
                let p = (Vec2::new((t % COLS) as f32, (t / COLS) as f32) + Vec2::splat(0.5)) * SIZE
                    - EXTENT;
                let col = ColliderBuilder::new(field(t, &ground))
                    .position(Pose::from_parts(
                        p.extend(0.),
                        Quat::from_rotation_x(std::f32::consts::FRAC_PI_2),
                    ))
                    .friction(0.8)
                    .restitution(0.01)
                    .user_data((ground_id + 1) as u128);
                rigids.world.insert_collider(col, None)
            })
            .collect();
        for n in [Vec2::X, Vec2::NEG_X, Vec2::Y, Vec2::NEG_Y] {
            rigids.world.insert_collider(
                ColliderBuilder::halfspace(rapier3d::na::Unit::new_unchecked(-n.extend(0.)))
                    .translation((n * EXTENT).extend(0.)),
                None,
            );
        }
        Self {
            water: crate::coast::Sea::new(&ground, 0., true),
            immersion: Vec::new(),
            moisture: Vec::new(),
            wet_budget: MAX_WET_SAMPLES,
            ground,
            ground_id,
            camp: crate::lab::Camp::from_scene(scene),
            hand: Hand::default(),
            trials: BeachTrials::default(),
            grains: Grains::default(),
            take: None,
            tiles,
            stride_m: 0.,
            left: false,
            loads: Vec::new(),
            pressure: Vec::new(),
        }
    }

    pub(super) fn sync_bed(&mut self, rigids: &mut RigidWorld) {
        sync_field(&mut self.ground, &self.tiles, rigids);
    }
}
pub(super) fn sync_field(ground: &mut Ground, tiles: &[ColliderHandle], rigids: &mut RigidWorld) {
    let mut dirty = [false; COLS * ROWS];
    ground.take_changes(|x, y, n| {
        let x0 = x.saturating_sub(1) / TILE;
        let y0 = y.saturating_sub(1) / TILE;
        for ty in y0..=((y + n - 1) / TILE).min(ROWS - 1) {
            for tx in x0..=((x + n - 1) / TILE).min(COLS - 1) {
                dirty[ty * COLS + tx] = true;
            }
        }
    });
    for (t, &changed) in dirty.iter().enumerate() {
        if changed {
            let tile = &mut rigids.world.colliders[tiles[t]];
            let x0 = t % COLS * TILE;
            let y1 = (t / COLS + 1) * TILE;
            // Sediment is exchanged in micrometres. Accumulate sub-mm
            // changes against the last collider to avoid waking an island
            // or rebuilding its manifolds for roundoff alone.
            if let Some(old) = tile.shape().as_heightfield() {
                let z = old.heights();
                let mut diff = 0_f32;
                for y in 0..=TILE {
                    let start = (y1 - y) * WIDTH + x0;
                    for x in 0..=TILE {
                        diff = diff.max((z[(y, x)] - ground.heights()[start + x]).abs());
                    }
                    if diff >= 0.0007 {
                        break;
                    }
                }
                if diff < 0.0007 {
                    continue;
                }
            }
            tile.set_shape(field(t, ground));
        }
    }
}

impl Simulation {
    pub(super) fn stand_on_beach(&mut self, dt: f32) {
        let Some(coast) = &mut self.coast else {
            return;
        };
        let limit = to_hammer(EXTENT - Vec2::splat(0.2));
        self.player_pos.x = self.player_pos.x.clamp(-limit.x, limit.x);
        self.player_pos.y = self.player_pos.y.clamp(-limit.y, limit.y);
        let feet = to_meters(self.player_pos.truncate());
        let bed = to_hammer(coast.ground.elevation(feet));
        if self.player_pos.z > bed + 0.4 || self.player_vel.z > 0. {
            return;
        }
        self.player_pos.z = bed;
        self.player_vel.z = 0.;
        self.grounded = true;
        let v = to_meters(self.player_vel.truncate());
        coast.stride_m += v.length() * dt;
        if coast.stride_m >= 0.58 {
            let axis = v.normalize_or_zero();
            coast.stride_m -= 0.58;
            coast.left = !coast.left;
            let pos = feet + axis.perp() * if coast.left { 0.11 } else { -0.11 };
            for (shift, r, w) in [
                (-0.079, Vec2::new(0.063, 0.051), 0.38),
                (0.059, Vec2::new(0.102, 0.058), 0.62),
            ] {
                coast.ground.compress(
                    Footprint {
                        center: pos + axis * shift,
                        axis,
                        radii: r,
                        impulse: 78. * 9.81 * dt * w,
                        slip: v,
                    },
                    dt,
                );
            }
        }
    }

    pub(super) fn update_beach(&mut self, dt: f32) {
        let Some(coast) = &mut self.coast else {
            return;
        };
        let start = Instant::now();
        coast.loads.resize(self.props.len(), Vec3::ZERO);
        coast.loads.fill(Vec3::ZERO);
        // Sum the substeps and all contacting triangles before applying pressure
        // once per body. A finer collision mesh must not sink the body faster.
        for contact in &self.contacts {
            if contact.other != Some(coast.ground_id) || contact.impulse_ns.z <= 0. {
                continue;
            }
            if let Ok(i) = self
                .props
                .binary_search_by_key(&contact.entity, |b| b.entity)
            {
                coast.loads[i] +=
                    to_meters(contact.point_hu.truncate()).extend(1.) * contact.impulse_ns.z;
            }
        }
        coast.pressure.resize(self.props.len(), Loading::default());
        for ((p, &load), stamp) in self.props.iter().zip(&coast.loads).zip(&mut coast.pressure) {
            let world = &mut self.rigids.world;
            let b = &mut world.bodies[p.handle];
            if load.z <= 0.0001 {
                if b.is_enabled() && !b.is_sleeping() && b.linvel().length_squared() > 0.04 {
                    stamp.separation = stamp.separation.saturating_add(1);
                }
                continue;
            }
            let collider = &world.colliders[b.colliders()[0]];
            let half = collider.shape().compute_local_aabb().half_extents();
            let axis = (*b.rotation() * Vec3::X)
                .truncate()
                .try_normalize()
                .unwrap_or(Vec2::X);
            // Rolling resistance consumes angular momentum in proportion to
            // normal load. Clamp to rest to avoid reversing the angular velocity.
            let omega = b.angvel();
            if omega.length_squared() > 1e-8 {
                let r = *b.rotation();
                let l = r
                    * (b.mass_properties()
                        .local_mprops
                        .reconstruct_inertia_matrix()
                        * (r.inverse() * omega));
                let torque_impulse = 0.12 * load.z * half.min_element();
                b.apply_torque_impulse(-l.clamp_length_max(torque_impulse), false);
            }
            let support = load.truncate() / load.z;
            let centroid = b.center_of_mass().truncate();
            let radii = half.truncate() * 0.98;
            if radii.max_element() < 0.042 || p.mass_kg < 0.24 {
                continue;
            }
            let Some(pressure) = stamp.advance(centroid, axis, load.z, p.mass_kg * 9.81 * dt)
            else {
                continue;
            };
            let center = centroid.lerp(support, 0.08);
            let shape = collider.shape().as_convex_polyhedron().and_then(|hull| {
                crate::coast::Imprint::from_hull(&coast.ground, hull, *collider.position())
            });
            coast.ground.press(
                Footprint {
                    center,
                    axis,
                    radii,
                    impulse: pressure,
                    slip: b.linvel().truncate(),
                },
                dt,
                shape.as_ref(),
            );
        }
        coast.ground.settle();
        self.clock.stats.ground_ms += start.elapsed().as_secs_f64() * 1000.;
        let start = Instant::now();
        coast.water.step(&mut coast.ground, dt);
        self.clock.stats.water_ms += start.elapsed().as_secs_f64() * 1000.;
    }
}
