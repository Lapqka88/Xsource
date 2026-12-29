//! Collider ownership follows the originating tile until the object starts
//! moving. A moving tree pins terrain at both ends even if the player leaves.
use super::*;
use crate::wild::TILE;
use rapier3d::parry::{shape::HeightFieldFlags, utils::Array2};
use std::f32::consts::FRAC_PI_2;

#[derive(Clone, Debug)]
pub(super) struct Chunk {
    pub(super) ground: ColliderHandle,
    objects: Vec<u32>,
}
#[derive(Clone, Debug)]
pub(super) struct Active {
    pub object: Object,
    pub rest: (Vec3, Quat),
    pub handle: ColliderHandle,
}
pub(super) fn ground(w: &Landscape, i: usize) -> ColliderBuilder {
    let cells = TILE / w.step as usize;
    let x0 = (i % w.tile_count()) * cells;
    let y1 = (i / w.tile_count() + 1) * cells;
    let heights = Array2::from_fn(cells + 1, cells + 1, |row, col| {
        w.grid[(y1 - row) * w.side + x0 + col].h
    });
    let shape = SharedShape::heightfield_with_flags(
        heights,
        Vec3::new(TILE as f32, 1., TILE as f32),
        HeightFieldFlags::FIX_INTERNAL_EDGES,
    );
    ColliderBuilder::new(shape)
        .position(Pose::from_parts(
            w.tiles[i].center.extend(0.),
            Quat::from_rotation_x(FRAC_PI_2),
        ))
        .friction(0.76)
}
impl Object {
    /// Load-bearing limbs in local metres. Each pair of endpoints and its
    /// radius specifies a capsule. The smaller shoots flex past one another.
    pub fn timber_beams(self, cut: bool) -> Vec<(Vec3, Vec3, f32)> {
        let o = self;
        let Some(index) = o.architecture() else {
            return vec![];
        };
        let plan = &crate::wild::growth::stock()[index];
        let scale = Vec3::new(o.width, o.width, o.height);
        let at = |n: usize| plan.leader[n].at * scale;
        let r = o.radius;
        // At ground level the player contacts the full trunk including the root flare.
        let lower = if cut { r * 0.94 } else { r };
        let z0 = if cut { 0.39 + lower } else { lower };
        let mut beams = vec![
            (Vec3::Z * z0, at(5), lower),
            (at(5), at(8), r * 0.94),
            (at(8), at(11), r * 0.79),
            (at(11), at(14), r * 0.53),
            (at(14), at(17), r * 0.275),
        ];
        let stride = if matches!(o.kind, Species::Pine | Species::Fir) {
            6
        } else {
            1
        };
        for limb in plan
            .limbs
            .iter()
            .step_by(stride)
            .filter(|l| l[0].radius > 0.125)
            .take(7)
        {
            let thick = r * limb[0].radius;
            beams.push((limb[0].at * scale, limb[2].at * scale, thick * 0.81));
            if thick > 0.042 {
                beams.push((limb[2].at * scale, limb[3].at * scale, thick * 0.47));
            }
        }
        beams
    }
}

fn shape(o: Object, w: &Landscape, lib: Option<&crate::wild::Collection>) -> ColliderBuilder {
    let r = o.radius;
    let h = o.height;
    let scanned = lib
        .filter(|_| o.kind == Species::Driftwood)
        .and_then(|lib| {
            let model = o.scan_model(w)?;
            let mesh = &lib.forms[lib.variant(model, o.random(333))];
            let scale = o.model_scale(model);
            let pts = mesh.support.iter().map(|&v| v * scale).collect::<Vec<_>>();
            if pts.len() < 4 {
                return None;
            }
            ColliderBuilder::convex_hull(&pts)
        });
    let builder = if let Some(col) = scanned {
        col
    } else {
        match o.kind {
            Species::Rock | Species::Pebble => {
                let stone = &crate::wild::boulder::stock()[o.stone_id().unwrap()];
                let scale = o.stone_scale();
                let pts = stone.support.iter().map(|&v| v * scale).collect::<Vec<_>>();
                ColliderBuilder::convex_hull(&pts).unwrap_or_else(|| {
                    // Only degenerate input or a rejected hull uses this fallback.
                    let z = h * 0.5;
                    let fillet = r.min(o.width).min(z) * 0.82;
                    ColliderBuilder::round_cuboid(r - fillet, o.width - fillet, z - fillet, fillet)
                        .translation(Vec3::Z * z)
                })
            }
            Species::Driftwood => {
                ColliderBuilder::capsule_x((0.5 * h - r).max(0.), r).translation(Vec3::Z * r)
            }
            Species::Shrub => ColliderBuilder::capsule_z(h * 0.28, r * 0.85)
                .translation(Vec3::Z * h * 0.38)
                .sensor(true),
            Species::Stump => ColliderBuilder::cylinder(h * 0.5, r).position(Pose::from_parts(
                Vec3::Z * h * 0.5,
                Quat::from_rotation_x(FRAC_PI_2),
            )),
            _ => ColliderBuilder::new(SharedShape::compound(
                o.timber_beams(false)
                    .into_iter()
                    .map(|(a, b, r)| (Pose::IDENTITY, SharedShape::capsule(a, b, r)))
                    .collect(),
            )),
        }
    };
    builder
        .mass(o.mass_kg())
        .friction(if matches!(o.kind, Species::Rock | Species::Pebble) {
            0.69
        } else {
            0.56
        })
        .restitution(0.043)
}
fn insert_static(
    r: &mut RigidWorld,
    o: Object,
    w: &Landscape,
    lib: Option<&crate::wild::Collection>,
) -> Active {
    let mut col = shape(o, w, lib).build();
    let (p, rot) = o.rest_pose(w);
    let base = Pose::from_parts(p, rot);
    col.set_position(base * *col.position());
    Active {
        object: o,
        rest: (p, rot),
        handle: r.world.insert_collider(col, None),
    }
}
fn insert_loose(
    r: &mut RigidWorld,
    f: &FieldBody,
    w: &Landscape,
    lib: Option<&crate::wild::Collection>,
) -> RigidBodyHandle {
    let o = f.source;
    let mut builder = RigidBodyBuilder::dynamic()
        .pose(Pose::from_parts(f.pos, f.rotation))
        .linvel(f.linvel)
        .angvel(f.angvel)
        .sleeping(f.sleeping)
        .ccd_enabled(true)
        .linear_damping(0.035)
        .angular_damping(0.16);
    if o.kind.tree() {
        builder = builder.angular_damping(0.25);
    }
    let h = r.world.insert_body(builder);
    if o.kind.tree() {
        let beams = o.timber_beams(true);
        // Distribute the measured total mass by wood volume. Intersections
        // inside a fork do not create extra mass.
        let volume: f32 = beams.iter().map(|(a, b, r)| a.distance(*b) * r * r).sum();
        for (a, b, radius) in beams {
            let mass = o.mass_kg() * a.distance(b) * radius * radius / volume;
            r.world.insert_collider(
                ColliderBuilder::capsule_from_endpoints(a, b, radius)
                    .mass(mass)
                    .friction(0.63)
                    .restitution(0.011),
                Some(h),
            );
        }
    } else {
        r.world.insert_collider(shape(o, w, lib), Some(h));
    }
    h
}
fn stump(o: Object) -> Object {
    Object {
        kind: Species::Stump,
        height: 0.37,
        width: o.radius * 1.52,
        ..o
    }
}
impl Wilderness {
    pub(super) fn stream(&mut self, r: &mut RigidWorld, p: Vec3) {
        let w = &self.world;
        let mut wanted: BTreeSet<_> = w.tile_ids(p.truncate(), 24.).collect();
        for &p in &self.action_sites {
            wanted.extend(w.tile_ids(p, 8.));
        }
        for reach in &self.reaches {
            wanted.extend(w.tile_ids(reach.origin.truncate(), 16.));
        }
        for f in self.moved.values() {
            // Loose bed stones stream with their underlying sediment. Their
            // pose and velocities persist in FieldBody across a teleport.
            if !f.sleeping
                && (f.source.stone_id().is_none()
                    || self.held == Some(f.source.id)
                    || f.linvel.length_squared() > 2.25
                    || f.angvel.length() * f.source.radius > 1.3)
            {
                wanted.extend(w.tile_ids(f.pos.truncate(), f.source.height + 3.));
            }
        }
        self.chunks.retain(|i, chunk| {
            if wanted.contains(i) {
                return true;
            }
            r.world.remove_collider(chunk.ground);
            for id in &chunk.objects {
                if let Some(a) = self.active.remove(id) {
                    r.world.remove_collider(a.handle);
                }
            }
            false
        });
        for f in self.moved.values_mut() {
            let near = wanted.contains(&w.address(f.pos.truncate()));
            if let Some(h) = f.handle {
                if !near && (f.sleeping || f.source.stone_id().is_some()) {
                    r.world.remove_body(h);
                    f.handle = None;
                }
            } else if near {
                f.handle = Some(insert_loose(r, f, w, self.shapes.as_deref()));
            }
        }
        for i in wanted {
            if self.chunks.contains_key(&i) {
                continue;
            }
            let mut chunk = Chunk {
                ground: r.world.insert_collider(ground(w, i), None),
                objects: Vec::new(),
            };
            let mut add = |o: Object| {
                let mut local = o;
                if self.moved.contains_key(&o.id) {
                    if !o.kind.tree() {
                        return;
                    }
                    local = stump(o);
                }
                chunk.objects.push(o.id);
                self.active
                    .insert(o.id, insert_static(r, local, w, self.shapes.as_deref()));
            };
            for &o in w.trees_in(i) {
                add(o)
            }
            w.scatter(i, add);
            self.chunks.insert(i, chunk);
        }
    }
    // The erodible shore must be able to remove the support even from
    // stones the player has never picked up. Promote bodies once, while
    // there is enough high resolution terrain under the entire base.
    pub(super) fn settle_stones(&mut self, r: &mut RigidWorld, feet: Vec3) {
        let Some(s) = self.shore.as_ref() else { return };
        let mut newly_loose = Vec::new();
        for a in self.active.values() {
            let o = a.object;
            if o.kind != Species::Rock && !(o.kind == Species::Pebble && o.radius > 0.065) {
                continue;
            }
            let delta = o.pos.truncate() - feet.truncate();
            let margin = o.radius.max(o.width) + 0.4;
            if delta.length_squared() > (6.2 + margin).powi(2)
                || (s.local(o.pos.truncate()).abs() - crate::coast::EXTENT).max_element() > -margin
            {
                continue;
            }
            newly_loose.push(o);
        }
        for o in newly_loose {
            self.release_object(r, o);
        }
    }

    pub(super) fn release_object(&mut self, r: &mut RigidWorld, o: Object) {
        if self.moved.contains_key(&o.id) {
            return;
        }
        if let Some(a) = self.active.remove(&o.id) {
            r.world.remove_collider(a.handle);
        }
        if o.kind.tree() {
            self.active.insert(
                o.id,
                insert_static(r, stump(o), &self.world, self.shapes.as_deref()),
            );
        }
        let (pos, rot) = o.rest_pose(&self.world);
        let mut f = FieldBody {
            source: o,
            pos,
            prev_pos: pos,
            rotation: rot,
            prev_rot: rot,
            linvel: Vec3::ZERO,
            angvel: Vec3::ZERO,
            sleeping: false,
            submerged: 0.,
            wet: self.wet,
            handle: None,
        };
        f.handle = Some(insert_loose(r, &f, &self.world, self.shapes.as_deref()));
        self.moved.insert(o.id, f);
    }
    pub(super) fn trace(&self, r: &RigidWorld, eye: Vec3, dir: Vec3) -> Option<(Object, f32)> {
        let ray = Ray::new(eye, dir);
        let mut best = 6.;
        let mut result = None;
        let mut check = |o: Object, c: ColliderHandle| {
            let col = &r.world.colliders[c];
            if let Some(t) = col.shape().cast_ray(col.position(), &ray, best, true)
                && t < best
            {
                result = Some((o, t));
                best = t;
            }
        };
        for a in self.active.values() {
            let o = a.object;
            if o.pos.truncate().distance_squared(eye.truncate())
                < (6. + o.width.max(o.height.min(3.))).powi(2)
            {
                check(o, a.handle)
            }
        }
        for f in self.moved.values() {
            if let Some(h) = f.handle {
                for &c in r.world.bodies[h].colliders() {
                    check(f.source, c)
                }
            }
        }
        let (_, t) = result?;
        if let Some(h) = self.bed.ledge {
            let c = &r.world.colliders[h];
            if c.shape().cast_ray(c.position(), &ray, t, true).is_some() {
                return None;
            }
        }
        // Never allow a grip or an axe strike through a ridge.
        let n = (t / 0.18).ceil() as i32;
        for i in 1..n {
            let p = eye + dir * (t * i as f32 / n as f32);
            if p.z + 0.006 < self.surface(p.truncate()).h {
                return None;
            }
        }
        result
    }

    // The broad phase can sleep when the forest contains no dynamic props.
    // Test streamed shapes directly so the first shot still hits the terrain.
    pub(in crate::sim) fn shot(
        &self,
        r: &RigidWorld,
        origin: Vec3,
        dir: Vec3,
        distance: f32,
    ) -> Option<(f32, Vec3, Option<Object>)> {
        let ray = Ray::new(origin, dir);
        let mut best = distance;
        let mut normal = None;
        let mut check = |h: ColliderHandle, object| {
            let c = &r.world.colliders[h];
            if let Some(hit) = c
                .shape()
                .cast_ray_and_get_normal(c.position(), &ray, best, true)
                && hit.time_of_impact < best
            {
                best = hit.time_of_impact;
                normal = Some((hit.normal, object));
            }
        };
        if let Some(h) = self.bed.ledge {
            check(h, None);
        }
        // Ground is handled below, including deformable sand outside the
        // player's current collision tiles.
        for a in self.active.values() {
            check(a.handle, Some(a.object));
        }
        for f in self.moved.values() {
            if let Some(h) = f.handle {
                for &c in r.world.bodies[h].colliders() {
                    check(c, Some(f.source));
                }
            }
        }
        // Projectiles can travel past the physics stream radius. Intersect
        // the same height samples as the player, then refine the first crossing.
        let height = |p: Vec3| self.surface(p.truncate()).h;
        let mut t = 0.;
        let mut above = origin.z - height(origin);
        while t < best {
            let next = (t + (above * 0.35).clamp(0.08, 0.6)).min(best);
            let point = origin + dir * next;
            above = point.z - height(point);
            if above <= 0. {
                let mut end = next;
                for _ in 0..9 {
                    let mid = (t + end) * 0.5;
                    let p = origin + dir * mid;
                    if p.z > height(p) {
                        t = mid;
                    } else {
                        end = mid;
                    }
                }
                let p = origin + dir * end;
                let slope = |v| height(p - v) - height(p + v);
                return Some((
                    end,
                    Vec3::new(slope(Vec3::X * 0.08), slope(Vec3::Y * 0.08), 0.16).normalize(),
                    None,
                ));
            }
            t = next;
        }
        normal.map(|(n, object)| (best, n, object))
    }

    pub(in crate::sim) fn impact(
        &mut self,
        r: &mut RigidWorld,
        pos: Vec3,
        dir: Vec3,
        damage: f32,
    ) -> bool {
        self.pressure(r, pos, dir, damage, 0.12, &mut BTreeSet::new())
    }

    pub(in crate::sim) fn pressure(
        &mut self,
        r: &mut RigidWorld,
        pos: Vec3,
        dir: Vec3,
        damage: f32,
        radius: f32,
        seen: &mut BTreeSet<u32>,
    ) -> bool {
        let blast = radius > 0.12;
        let mut objects = Vec::new();
        for (o, h) in self.active.values().map(|a| (a.object, a.handle)).chain(
            self.moved
                .values()
                .filter_map(|f| Some((f.source, *r.world.bodies[f.handle?].colliders().first()?))),
        ) {
            if seen.contains(&o.id) || matches!(o.kind, Species::Stump | Species::Shrub) {
                continue;
            }
            let c = &r.world.colliders[h];
            let point = c.shape().project_point(c.position(), pos, true).point;
            let d = pos.distance(point);
            if d > radius {
                continue;
            }
            seen.insert(o.id);
            let factor = if blast {
                let occluded =
                    d > 0.27 && self.shot(r, pos, (point - pos) / d, d - 0.085).is_some();
                (1. - d / 6.5).clamp(0., 1.).powf(1.37) * if occluded { 0.12 } else { 1. }
            } else {
                1.
            };
            objects.push((o, point, factor));
            if objects.len() >= 64 {
                break;
            }
        }
        let mut hit = false;
        for (o, point, factor) in objects {
            let damage = damage * factor;
            if matches!(o.kind, Species::Stump | Species::Shrub) {
                continue;
            }
            if o.kind.tree() && !self.moved.contains_key(&o.id) {
                let cut = self.cuts.entry(o.id).or_default();
                let area = std::f32::consts::PI * o.radius.powi(2);
                *cut =
                    (*cut + damage * if blast { 0.0007 } else { 0.00009 } / area.max(0.01)).min(1.);
                hit = true;
                if *cut < 1. {
                    continue;
                }
            }
            self.release_object(r, o);
            if let Some(h) = self.moved[&o.id].handle {
                let b = &mut r.world.bodies[h];
                let axis = if blast {
                    (b.translation() - pos + Vec3::Z * 0.25).normalize_or_zero()
                } else {
                    dir
                };
                let impulse = (damage * if blast { 2.8 } else { 0.42 }).min(b.mass() * 15.);
                b.apply_impulse_at_point(axis * impulse, point, true);
                hit = true;
            }
        }
        hit
    }

    pub(in crate::sim) fn burn_roots(&mut self, r: &mut RigidWorld, p: Vec3, heat: f32) {
        let candidates = self
            .active
            .values()
            .map(|a| a.object)
            .filter(|o| o.kind.tree() && o.pos.distance_squared(p) < 2.56)
            .collect::<Vec<_>>();
        for o in candidates {
            let loss = self.cuts.entry(o.id).or_default();
            *loss = (*loss + heat / (0.18 + o.radius)).min(1.);
            if *loss >= 1. {
                self.release_object(r, o);
            }
        }
    }

    pub(in crate::sim) fn simulating(&self) -> bool {
        self.moved.values().any(|f| f.handle.is_some())
    }
    pub(in crate::sim) fn couple(&mut self, r: &mut RigidWorld, dt: f32) {
        let w = &self.world;
        for (&id, f) in &mut self.moved {
            let Some(h) = f.handle else { continue };
            let b = &mut r.world.bodies[h];
            f.prev_pos = f.pos;
            f.prev_rot = f.rotation;
            let mass = b.mass().max(0.001);
            if self.held == Some(id) {
                let anchor = *b.position() * self.grip;
                let delta = self.hand_target - anchor;
                if delta.length() > 3.5 {
                    self.held = None;
                } else {
                    // Force-limited, damped point spring. Account for the torque
                    // arm so a grip near an end cannot accelerate without bound.
                    let pull = delta * 115. - b.velocity_at_point(anchor) * 14. + Vec3::Z * 9.81;
                    let arm = (anchor - b.center_of_mass()).length();
                    let atten = (1. + arm / f.source.radius.max(0.05)).sqrt().recip();
                    let limit = if self.strong { mass * 88. } else { 650. };
                    let j = (pull * mass * atten).clamp_length_max(limit) * dt;
                    b.apply_impulse_at_point(j, anchor, true);
                    b.set_angvel(b.angvel() * 0.9, true);
                }
            }
            let o = f.source;
            let tree = o.kind.tree();
            let log = o.kind == Species::Driftwood;
            let stone = o.stone_id().map(|j| &crate::wild::boulder::stock()[j]);
            let count = stone.map_or(if tree || log { 7 } else { 1 }, |s| s.parcels.len());
            let volume = o.mass_kg() / o.kind.density();
            let dims = o.stone_scale();
            let orientation = *b.rotation();
            let limits = stone.map(|s| {
                let uz = orientation.inverse() * Vec3::Z * dims;
                s.support
                    .iter()
                    .map(|q| uz.dot(*q))
                    .fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), z| {
                        (a.min(z), b.max(z))
                    })
            });
            let mut submerged = 0.;
            for i in 0..count {
                let t = (i as f32 + 0.5) / count as f32;
                let share = stone.map_or(1. / count as f32, |s| s.parcels[i].1);
                let local = if let Some(s) = stone {
                    s.parcels[i].0 * dims
                } else if tree {
                    Vec3::Z * (0.38 + t * (o.height - 0.38))
                } else if log {
                    Vec3::new((t - 0.5) * o.height, 0., o.radius)
                } else {
                    Vec3::Z * o.height * 0.5
                };
                let p = *b.position() * local;
                let region = self.shore.as_mut().filter(|s| s.contains(p.truncate()));
                let mut a = w.at(p.truncate());
                let current = if let Some(s) = region.as_ref() {
                    let water = s.water_at(p.truncate());
                    a.h = s.elevation(p.truncate());
                    a.water = if water.depth > 0.0001 {
                        water.surface
                    } else {
                        a.h
                    };
                    water.velocity.extend(0.)
                } else {
                    let [eta, u, v, _] = self.waves.sample(p.truncate());
                    if a.depth() > 0. {
                        a.water = (a.water + eta).max(a.h);
                    }
                    w.current(p.truncate()) + Vec3::new(u, v, 0.)
                };
                if a.depth() <= 0. {
                    continue;
                }
                let width = if let Some((lo, hi)) = limits {
                    // Clip each centroid's slab to the posed hull.
                    let h = p.z - b.translation().z;
                    (volume * share).cbrt().min(2. * (hi - h).min(h - lo))
                } else if tree || log {
                    2. * o.radius
                } else {
                    o.height
                };
                let fraction = (0.5 + (a.water - p.z) / width.max(0.01)).clamp(0., 1.);
                if fraction == 0. {
                    continue;
                }
                let scale = fraction * share;
                submerged += scale;
                // No slip at the bed. The logarithmic profile is normalized
                // to one at mid-depth, where the depth-averaged speed is sampled.
                let roughness = 0.012;
                let height = (p.z - a.h).max(0.).min(a.depth());
                let profile =
                    (height / roughness).ln_1p() / (0.5 * a.depth() / roughness).ln_1p().max(0.01);
                let velocity = current * profile - b.velocity_at_point(p);
                let axis = f.rotation * if tree { Vec3::Z } else { Vec3::X };
                let lengthwise = axis * velocity.dot(axis);
                let cross = velocity - lengthwise;
                let area = if tree || log {
                    width * o.height
                } else if stone.is_some() {
                    // Project the enclosing ellipsoid perpendicular to flow.
                    let radii = dims * Vec3::new(1., 1., 0.5);
                    let dir = orientation.inverse() * velocity.normalize_or_zero();
                    std::f32::consts::PI
                        * radii.x
                        * radii.y
                        * radii.z
                        * (dir / radii.max(Vec3::splat(1e-4))).length()
                } else {
                    o.height * 2. * o.width
                };
                let axial = std::f32::consts::PI * o.radius * o.radius;
                let drag =
                    |v: Vec3, cd_area: f32| v * (500. * cd_area * v.length() / mass).min(0.42 / dt);
                let drag = if tree || log {
                    drag(lengthwise, axial * 0.85 + area * 0.036) + drag(cross, area * 1.08)
                } else {
                    drag(velocity, area * 0.66)
                };
                let up = Vec3::Z * (9.81 * 1000. / o.kind.density());
                let entrained = stone.is_some() && drag.length() > 0.48 * (9.81 - up.z);
                if !b.is_sleeping() || o.kind.density() < 1000. || entrained {
                    b.apply_impulse_at_point(
                        (up + drag) * scale * mass * dt,
                        p,
                        entrained || stone.is_none(),
                    );
                    let j = -drag.truncate() * scale * mass * dt;
                    let down = (-b.velocity_at_point(p).z).max(0.);
                    // Transfer the same drag and the volume swept through
                    // the waterline to the regional mode. Weight each hull
                    // parcel by displaced volume, not their number.
                    let kick = down * volume * share * 4. * fraction * (1. - fraction) * dt
                        / width.max(0.08);
                    self.waves.impact(w, p.truncate(), width, j, kick);
                    if let Some(s) = region {
                        let entry = (-b.velocity_at_point(p).z).max(0.)
                            * (1. - fraction)
                            * fraction
                            * 2.7
                            * if stone.is_some() { share.sqrt() } else { 1. };
                        s.water.disturb(
                            s.local(p.truncate()),
                            (width * 1.35).clamp(0.13, 0.9),
                            j,
                            entry,
                        );
                    }
                }
            }
            f.submerged = submerged;
            f.wet = (f.wet + dt * (submerged * 2.7 + self.air.rain() * 0.15 - 0.013)).clamp(0., 1.);
            if submerged > 0. && !b.is_sleeping() {
                b.set_angvel(b.angvel() * (1. - 1.8 * dt * submerged), stone.is_none());
            }
        }
    }
    pub(in crate::sim) fn sync(&mut self, r: &mut RigidWorld) {
        let x = self.world.extent() - 0.15;
        for f in self.moved.values_mut() {
            let Some(h) = f.handle else { continue };
            let b = &mut r.world.bodies[h];
            let p = b.translation();
            if p.x.abs() > x || p.y.abs() > x || p.z < -64. {
                let xy = p.truncate().clamp(Vec2::splat(-x), Vec2::splat(x));
                let z = p.z.max(self.world.at(xy).h + 0.02);
                b.set_translation(xy.extend(z), true);
                b.set_linvel(Vec3::ZERO, true);
            }
            f.pos = b.translation();
            f.rotation = *b.rotation();
            f.linvel = b.linvel();
            f.angvel = b.angvel();
            f.sleeping = b.is_sleeping();
        }
    }
    pub(in crate::sim) fn count_bodies(&self, stats: &mut crate::sim::StepStats) {
        for f in self.moved.values().filter(|f| f.handle.is_some()) {
            if f.sleeping {
                stats.sleeping_bodies += 1;
            } else {
                stats.active_bodies += 1;
            }
        }
    }
}
impl Landscape {
    /// Tangent and grade of the river, and depth-limited velocity. The
    /// downstream direction follows decreasing X. No permanent ocean current.
    pub fn current(&self, p: Vec2) -> Vec3 {
        let a = self.at(p);
        if a.depth() < 0.001 || a.water < 0.015 {
            return Vec3::ZERO;
        }
        let u = self.config.channel(p.x - 1.);
        let v = self.config.channel(p.x + 1.);
        let slope = (v.level - u.level) * 0.5;
        let dir = Vec3::new(-2., u.y - v.y, -2. * slope).normalize_or_zero();
        let speed = (9.81 * slope.max(0.) * a.depth().min(1.7)).sqrt() * 3.24;
        dir * speed.min(2.3)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn generated_stone_keeps_its_chip_when_it_moves() {
        use crate::sim::ballistics::{DecalKind, Payload};
        let mut scene = Config {
            span: 1024,
            ..Default::default()
        }
        .scene(Landmark::Meadow)
        .unwrap();
        let mut sim = Simulation::start(&scene);
        let o = Object {
            id: 0xffe00001,
            kind: Species::Rock,
            // Rock coordinates refer to its base, so put the centre on the ray.
            pos: to_meters(sim.player_pos + Vec3::Z * sim.eye_height) + Vec3::new(1.9, 0., -0.21),
            yaw: 0.,
            height: 0.42,
            radius: 0.41,
            width: 0.39,
        };
        let w = sim.wilderness.as_mut().unwrap();
        w.release_object(&mut sim.rigids, o);
        sim.pitch = 0.;
        sim.yaw = 0.;
        assert!(sim.launch(&mut scene, Payload::Tracer));
        sim.advance_ordnance(&mut scene);
        let mark = sim.ordnance.decals.first().unwrap();
        assert_eq!(mark.kind, DecalKind::Chip);
        assert_eq!(mark.object, Some(o));
        let before = mark.pose(&scene, &sim).unwrap().0;
        let body = sim
            .wilderness
            .as_mut()
            .unwrap()
            .moved
            .get_mut(&o.id)
            .unwrap();
        body.pos += Vec3::Y;
        body.prev_pos = body.pos;
        let after = mark.pose(&scene, &sim).unwrap().0;
        assert!(after.distance(before + Vec3::Y) < 0.001);
    }

    #[test]
    fn workshop_strike_accelerates_a_loose_stone() {
        let c = Config {
            span: 1024,
            ..Default::default()
        };
        let s = c.scene(Landmark::Meadow).unwrap();
        let mut sim = Simulation::start(&s);
        let w = sim.wilderness.as_mut().unwrap();
        let o = Object {
            id: 0xffe00000,
            kind: Species::Pebble,
            pos: to_meters(sim.player_pos) + Vec3::Z,
            yaw: 0.,
            height: 0.1,
            radius: 0.05,
            width: 0.05,
        };
        w.release_object(&mut sim.rigids, o);
        let h = w.moved[&o.id].handle.unwrap();
        let p = sim.rigids.world.bodies[h].translation();
        assert!(w.impact(&mut sim.rigids, p, Vec3::X, 44.));
        assert!(sim.rigids.world.bodies[h].linvel().x > 0.);
    }

    #[test]
    fn wood_drifts_while_the_stone_sinks_to_the_same_streambed() {
        let c = Config {
            span: 1024,
            ..Default::default()
        };
        let mut scene = c.scene(Landmark::River).unwrap();
        let mut m = Simulation::start(&scene);
        let w = m.wilderness.as_mut().unwrap();
        let p = Vec2::new(0., c.channel(0.).y);
        let z = w.world.at(p).water;
        for (i, kind) in [Species::Driftwood, Species::Pebble]
            .into_iter()
            .enumerate()
        {
            let o = Object {
                id: 0xffe00000 + i as u32,
                kind,
                pos: p.extend(z + 0.07) + Vec3::Y * i as f32 * 0.46,
                yaw: 0.,
                height: if i == 0 { 0.51 } else { 0.082 },
                radius: 0.045,
                width: 0.045,
            };
            w.release_object(&mut m.rigids, o);
        }
        for _ in 0..180 {
            m.step(&mut scene, PlayerInput::default(), FIXED_STEP);
        }
        let w = m.wilderness.as_ref().unwrap();
        let log = &w.moved[&0xffe00000];
        let rock = &w.moved[&0xffe00001];
        // The origin sits below the cylinder axis and rolls with the log.
        // Query the live reach at its centre, not the pre-simulation river.
        let center = log.pos + log.rotation * Vec3::Z * log.source.radius;
        let a = w.surface(center.truncate());
        let b = w.surface(rock.pos.truncate());
        println!(
            "log x={:.3}m wet={:.3} submerged={:.3} axis above surface={:.3}m stone x={:.3}m underwater={:.3}m ground_offset={:.3}",
            log.pos.x,
            log.wet,
            log.submerged,
            center.z - a.water,
            rock.pos.x,
            b.water - rock.pos.z,
            rock.pos.z - b.h
        );
        assert!(log.pos.x < p.x - 0.65 && log.pos.x < rock.pos.x - 0.35);
        assert!((center.z - a.water).abs() < log.source.radius + 0.01 && log.wet > 0.85);
        assert!(a.depth() > 0.15 && log.submerged > 0. && log.submerged < 1.);
        assert!(rock.pos.z + 0.15 < b.water && (rock.pos.z - b.h).abs() < 0.05);
    }
}
