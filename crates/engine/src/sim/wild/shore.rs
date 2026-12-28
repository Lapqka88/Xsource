//! Reuse Beach's finite-volume water, grains and yielding bed at a river,
//! sandbar or coast. All conversions here are translations in SI metres.
use super::*;
use crate::{
    coast::{
        EXTENT, FLOW_STEP, FLOW_WIDTH, Footprint, Ground, LOAD_WATER, Sea, SoilMemory, WaterSample,
    },
    sim::coast::SandTarget,
    wild::Sample,
};

#[derive(Clone, Debug)]
pub struct Shore {
    pub origin: Vec3,
    pub ground: Ground,
    pub water: Sea,
    pub(super) tracked: bool,
    stride: f32,
    left: bool,
}
impl Shore {
    pub fn local(&self, xy: Vec2) -> Vec2 {
        xy - self.origin.truncate()
    }
    pub fn contains(&self, xy: Vec2) -> bool {
        Ground::contains(self.local(xy))
    }
    pub fn elevation(&self, xy: Vec2) -> f32 {
        self.ground.elevation(self.local(xy)) + self.origin.z
    }
    pub fn water_at(&self, xy: Vec2) -> WaterSample {
        let mut a = self.water.sample(self.local(xy));
        a.surface += self.origin.z;
        a
    }
    pub(super) fn load_bed(world: &Landscape, memory: &SoilMemory, center: Vec2) -> (Vec3, Ground) {
        let site = world.at(center);
        let base = (site.water.max(site.h - 4.) / 8.).round() * 8.;
        let origin = center.extend(base);
        let ground = memory.load(center, |p| {
            let a = world.at(center + p);
            let d = a.h - a.water;
            let film = ((0.04 - d) * 14.).clamp(0., 1.);
            let wet = ((0.36 - d) * 2.65).clamp(0., 1.).max(a.wet * 0.17);
            (a.h - base, wet, film, crate::coast::Soil::habitat(a))
        });
        (origin, ground)
    }
    pub(super) fn create(
        world: &Landscape,
        memory: &SoilMemory,
        center: Vec2,
        old: Option<&Self>,
        waves: &Waves,
    ) -> Self {
        let (origin, ground) = Self::load_bed(world, memory, center);
        // Precompute the grade and tangent once per grid column.
        let mut discharge = [Vec2::ZERO; FLOW_WIDTH];
        for (i, velocity) in discharge.iter_mut().enumerate() {
            let x = (center + Sea::point(i)).x;
            let lo = world.config.channel(x - 1.);
            let hi = world.config.channel(x + 1.);
            let s = (hi.level - lo.level) * 0.5;
            *velocity = Vec3::new(-2., lo.y - hi.y, -2. * s)
                .normalize_or_zero()
                .truncate()
                * ((9.81 * s.max(0.)).sqrt() * 3.24);
        }
        let water = Sea::reach(
            &ground,
            origin,
            old.map(|r| (&r.water, r.origin)),
            |p| {
                let a = world.at(center + p);
                let col = ((p.x + EXTENT.x) / FLOW_STEP).round() as usize;
                let ocean = a.water < 0.015;
                let u = if ocean {
                    Vec2::ZERO
                } else {
                    (discharge[col.min(FLOW_WIDTH - 1)] * a.depth().min(1.7).sqrt())
                        .clamp_length_max(2.3)
                };
                (a.water - origin.z, u, ocean)
            },
            |p| waves.sample(p),
        );
        Self {
            origin,
            ground,
            water,
            tracked: false,
            stride: old.map_or(0., |s| s.stride),
            left: old.is_some_and(|s| s.left),
        }
    }
    fn displace(
        &mut self,
        world: &Landscape,
        active: &BTreeMap<u32, Active>,
        moved: &BTreeMap<u32, FieldBody>,
        rigids: &RigidWorld,
    ) {
        self.water.clear_obstacles();
        for a in active.values() {
            let o = a.object;
            if !o.kind.tree() && (o.pos.truncate() - self.origin.truncate()).length_squared() < 250.
            {
                let (p, r) = o.rest_pose(world);
                self.obstacle(o, p, r, rigids.world.colliders.get(a.handle));
            }
        }
        for f in moved.values() {
            if let Some(h) = f.handle {
                let col = rigids.world.bodies[h]
                    .colliders()
                    .first()
                    .and_then(|&id| rigids.world.colliders.get(id));
                self.obstacle(f.source, f.pos, f.rotation, col);
            }
        }
    }

    fn solve(&mut self, world: &Landscape, air: &Atmosphere, wind: Vec2, dt: f32) {
        self.water.set_wind(wind);
        self.water.rain(air.rainfall_m_per_s() * dt);
        if self.water.peak_depth() > 0.00001
            || air.rain() > 0.
            || self.water.surge_time().is_some()
            || world.at(self.origin.truncate()).h < 0.48
        {
            self.water.step(&mut self.ground, dt);
        } else {
            self.ground.seepage(&mut self.water, dt);
        }
    }

    fn obstacle(&mut self, o: Object, pos: Vec3, rotation: Quat, collider: Option<&Collider>) {
        let p = pos - self.origin;
        let r = o.radius;
        let tree = o.kind.tree();
        let log = o.kind == Species::Driftwood;
        if o.kind == Species::Shrub
            || (p.truncate().abs() - EXTENT).max_element() > o.height + o.width
        {
            return;
        }
        if o.stone_id().is_some()
            && let Some(hull) = collider.and_then(|c| c.shape().as_convex_polyhedron())
        {
            self.water
                .obstacle_hull(&self.ground, hull, Pose::from_parts(p, rotation));
            return;
        }
        if tree || log {
            let axis = rotation * if tree { Vec3::Z } else { Vec3::X };
            let near = if tree { 0.38 } else { 0. };
            let step = (o.height - near) / ((o.height - near) / r.max(0.13)).ceil().max(1.);
            let mut s = near + step * 0.5;
            while s < o.height {
                let t = if tree { s } else { s - o.height * 0.5 };
                let q = p
                    + axis * t
                    + if log {
                        rotation * Vec3::Z * r
                    } else {
                        Vec3::ZERO
                    };
                let a = if tree {
                    r * (1. - 0.65 * s / o.height)
                } else {
                    r
                };
                if Ground::contains(q.truncate())
                    && q.z - a < self.water.sample(q.truncate()).surface + 0.12
                {
                    self.water.obstacle(
                        &self.ground,
                        q,
                        Vec3::new(a.max(step * 0.72), a, a),
                        axis.truncate(),
                    );
                }
                s += step;
            }
        } else {
            let z = o.height * 0.52;
            let q = p + rotation * Vec3::Z * z;
            if (q.truncate().abs() - EXTENT).max_element() > o.width.max(r) {
                return;
            }
            self.water.obstacle(
                &self.ground,
                q,
                Vec3::new(r, o.width, z),
                (rotation * Vec3::X).truncate(),
            );
        }
    }

    fn step_foot(&mut self, p: Vec3, v: Vec3, dt: f32, waves: &mut Waves, w: &Landscape) {
        let xy = self.local(p.truncate());
        if !Ground::contains(xy) {
            return;
        }
        let a = self.water.sample(xy);
        let depth = a.surface - (p.z - self.origin.z);
        let vel = v.truncate();
        self.stride += vel.length() * dt;
        let mut impact = (-v.z - 0.8).max(0.);
        if self.stride >= 0.58
            && p.z - self.origin.z < self.ground.elevation(xy) + 0.04
            && v.z <= 0.1
        {
            self.stride %= 0.58;
            self.left = !self.left;
            let axis = vel.try_normalize().unwrap_or(Vec2::Y);
            let pos = xy + axis.perp() * if self.left { 0.11 } else { -0.11 };
            for (shift, r, weight) in [
                (-0.079, Vec2::new(0.063, 0.051), 0.38),
                (0.059, Vec2::new(0.102, 0.058), 0.62),
            ] {
                self.ground.compress(
                    Footprint {
                        center: pos + axis * shift,
                        axis,
                        radii: r,
                        impulse: 78. * 9.81 * dt * weight,
                        slip: vel,
                    },
                    dt,
                );
            }
            impact += 1.55;
        }
        if depth > 0. && a.depth > 0.001 {
            let relative = vel - a.velocity;
            let momentum = relative * (38. * relative.length() * depth.min(0.74) * dt);
            self.water.disturb(xy, 0.31, momentum, impact.min(4.));
            waves.impact(w, p.truncate(), 0.31, momentum, impact.min(4.) * 0.021);
            // Two lower limbs displace water even when the swimmer is still.
            let across = vel.try_normalize().unwrap_or(Vec2::X).perp();
            for side in [-0.105, 0.105] {
                self.water.obstacle(
                    &self.ground,
                    (xy + across * side).extend(p.z - self.origin.z + 0.46),
                    Vec3::new(0.092, 0.09, 0.49),
                    across,
                );
            }
        }
    }
}

impl Simulation {
    pub fn save_soil(&self) -> anyhow::Result<Vec<u8>> {
        let w = self
            .wilderness
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Нет активного ландшафта"))?;
        w.save_reaches()
    }
    pub fn load_soil(&mut self, bytes: &[u8]) -> anyhow::Result<()> {
        let w = self
            .wilderness
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("Нет активного ландшафта"))?;
        let saved = w.read_reaches(bytes)?;
        w.shore = None;
        w.sync_shore(&mut self.rigids);
        w.memory = saved.pages;
        w.earth = saved.load;
        w.shore = saved.near;
        w.reaches = saved.far;
        w.grains = Default::default();
        w.sand_focus = None;
        w.shift_shore(to_meters(self.player_pos), false);
        w.sync_shore(&mut self.rigids);
        Ok(())
    }
    /// When changing equipment, keep the live fluid window as well as
    /// unloaded pages. Physics handles belong to the new Rapier world.
    pub fn inherit_bed(&mut self, old: &mut Simulation) {
        let (Some(w), Some(prior)) = (&mut self.wilderness, &mut old.wilderness) else {
            return;
        };
        if w.world.config != prior.world.config {
            return;
        }
        w.shore = None;
        w.sync_shore(&mut self.rigids);
        w.shore = prior.shore.take();
        w.reaches = std::mem::take(&mut prior.reaches);
        // Static objects and their handles belong to this new world.
        // Rebuild the active tiles once, omitting previously felled trees.
        for (_, chunk) in std::mem::take(&mut w.chunks) {
            self.rigids.world.remove_collider(chunk.ground);
        }
        for (_, object) in std::mem::take(&mut w.active) {
            self.rigids.world.remove_collider(object.handle);
        }
        for (_, object) in std::mem::take(&mut w.moved) {
            if let Some(handle) = object.handle {
                self.rigids.world.remove_body(handle);
            }
        }
        w.moved = std::mem::take(&mut prior.moved);
        for object in w.moved.values_mut() {
            object.handle = None;
        }
        w.cuts = std::mem::take(&mut prior.cuts);
        w.brush = std::mem::take(&mut prior.brush);
        w.weather = prior.weather;
        w.air = prior.air.clone();
        w.wet = prior.wet;
        w.wind = prior.wind;
        w.gusts = prior.gusts;
        w.time = prior.time;
        w.action_sites = std::mem::take(&mut prior.action_sites);
        w.stream(&mut self.rigids, to_meters(self.player_pos));
        w.waves = std::mem::take(&mut prior.waves);
        w.burns = std::mem::take(&mut prior.burns);
        self.ordnance = std::mem::take(&mut old.ordnance);
        // The optional Workshop kit can reuse entity slots for different models.
        self.ordnance
            .decals
            .retain(|m| m.entity.is_none_or(|id| self.structures.is_member(id)));
        w.memory = std::mem::take(&mut prior.memory);
        w.earth = std::mem::take(&mut prior.earth);
        w.grains = std::mem::take(&mut prior.grains);
        w.shift_shore(to_meters(self.player_pos), false);
        w.sync_shore(&mut self.rigids);
        self.inherit_structures(old);
    }
}

impl Wilderness {
    pub fn surface(&self, p: Vec2) -> Sample {
        let mut a = self.world.at(p);
        if let Some(s) = self.reach_at(p) {
            let water = s.water_at(p);
            a.h = s.elevation(p);
            a.water = if water.depth > 0.0001 {
                water.surface
            } else {
                a.h.min(a.water)
            };
            a.wet = s.ground.wetness(s.local(p));
        } else if a.depth() > 0. && self.waves.active_pages() > 0 {
            a.water = (a.water + self.waves.sample(p)[0]).max(a.h);
        }
        a
    }
    pub fn flow(&self, p: Vec2) -> Vec3 {
        if let Some(s) = self.reach_at(p) {
            return s.water_at(p).velocity.extend(0.);
        }
        self.outer_water(p).1
    }
    // A hit outside the camera patch edits the same persistent soil pages.
    // Publish before loading an overlapping patch and refresh the intersection
    // afterwards, without resetting the running water solver.
    pub(in crate::sim) fn crater(&mut self, hit: Vec3, power: f32, seed: f32) -> (f64, f64) {
        let p = hit.truncate();
        let cut = |origin: Vec3, g: &mut Ground| {
            let at = p - origin.truncate();
            let wet = g.wetness(at);
            let law = g.material(at).law();
            let radius = (power.sqrt() * (10200. / law.bearing_pa).powf(0.31) * (1. - 0.22 * wet))
                .clamp(0.10, 1.28);
            let offset = hit.z - origin.z - g.elevation(at);
            if offset > radius || offset < -radius {
                return (0., 0.);
            }
            let mut spoil = crate::coast::EarthLoad::default();
            let center = at.extend(g.elevation(at) + offset.max(0.) + radius * 0.28);
            let removed = g.excavate(center, radius, &mut spoil);
            // The fan carries the original strata and pore water. Keep any
            // material that cannot fit under a roof in the return value.
            for k in 0..96 {
                let left = spoil.volume_m3();
                if left < 1e-8 {
                    break;
                }
                let u = Vec2::from_angle(seed + k as f32 * 2.399963);
                let d = 1.16 + 0.36 * (k as f32 * 1.517 + seed).sin().abs() + 0.014 * k as f32;
                g.pour_earth(
                    at + u * (radius * d),
                    (radius * 0.51).max(0.16),
                    &mut spoil,
                    left / (25 - k.min(24)) as f64,
                );
            }
            (removed, spoil.volume_m3())
        };
        if let Some(s) = self.shore.as_mut()
            && (s.local(p).abs() + Vec2::splat(4.)).cmplt(EXTENT).all()
        {
            let report = cut(s.origin, &mut s.ground);
            s.tracked |= report.0 > 0.;
            return report;
        }
        for s in &mut self.reaches {
            if (s.local(p).abs() + Vec2::splat(4.)).cmplt(EXTENT).all()
                && !self
                    .shore
                    .as_ref()
                    .is_some_and(|near| near.intersects(s.origin.truncate()))
            {
                return cut(s.origin, &mut s.ground);
            }
            self.memory.store(s.origin.truncate(), &s.ground);
        }
        if let Some(s) = &self.shore {
            self.memory.store(s.origin.truncate(), &s.ground);
        }
        let center = SoilMemory::snap(p);
        let mut site = Shore::create(&self.world, &self.memory, center, None, &self.waves);
        let report = cut(site.origin, &mut site.ground);
        if report.0 > 0. {
            self.memory.store(center, &site.ground);
            for other in &mut self.reaches {
                if other.intersects(center) {
                    other.ground =
                        Shore::load_bed(&self.world, &self.memory, other.origin.truncate()).1;
                }
            }
            if let Some(s) = self.shore.as_mut()
                && s.local(p).abs().cmplt(EXTENT + Vec2::splat(4.)).all()
            {
                s.ground = Shore::load_bed(&self.world, &self.memory, s.origin.truncate()).1;
                s.tracked = true;
            } else {
                self.retain_reach(site);
            }
        }
        report
    }

    pub fn soil_pages(&self) -> usize {
        self.memory.len()
    }
    pub fn surge(&mut self) -> bool {
        self.shore.as_mut().is_some_and(|s| s.water.trigger_surge())
    }

    pub(in crate::sim) fn prepare_crater(&mut self, feet: Vec3, p: Vec3) {
        if self.shore.is_none() && feet.distance(p) < 11. {
            self.shift_shore(feet, true);
        }
    }
    pub(super) fn shift_shore(&mut self, feet: Vec3, force: bool) {
        let p = feet.truncate();
        let active = self
            .shore
            .as_ref()
            .is_some_and(|s| s.local(p).abs().max_element() <= 3.35);
        if active && feet.z < self.world.at(p).h + 8. {
            return;
        }
        let center = SoilMemory::snap(p);
        let a = self.world.at(p);
        // Publish the old patch before querying nearby pages, including
        // the first recenter after an inland excavation.
        if self.shore.is_none() && (feet.z > a.h.max(a.water) + 7. || a.depth() >= 3.8) {
            return;
        }
        self.publish_beds(center);
        let wanted = feet.z <= a.h.max(a.water) + 7.
            && a.depth() < 3.8
            && (force
                || self.memory.nearby(p)
                || a.h - a.water < 2.4
                || a.h < 3.
                || [-8., 0., 8.].iter().any(|&x| {
                    [-7., 0., 7.].iter().any(|&y| {
                        let b = self.world.at(center + Vec2::new(x, y));
                        b.h <= b.water + 0.15
                    })
                }));
        if !wanted && self.shore.is_none() {
            return;
        }
        let overlapping = self.shore.as_deref().filter(|s| s.contains(center));
        if overlapping.is_none() && !self.grains.falling.is_empty() {
            // A teleport must not transport airborne sand to a different
            // continent. Resolve it on the departure bed before unloading.
            if let Some(s) = &mut self.shore {
                for mut packet in self.grains.falling.drain(..) {
                    let xy = s
                        .local(packet.position.truncate())
                        .clamp(-EXTENT + Vec2::splat(0.2), EXTENT - Vec2::splat(0.2));
                    let (v, water) =
                        s.ground
                            .transfer_load(xy, 0.16, packet.volume_m3, Some(packet.wet));
                    self.grains.returned_m3 += f64::from(v);
                    s.water
                        .release_pores(xy, v * LOAD_WATER * packet.wet - water);
                    packet.volume_m3 -= v;
                    self.grains.hand_m3 += packet.volume_m3.max(0.);
                }
                self.memory.store_wet(s.origin.truncate(), &s.ground);
            }
        }
        self.handoff(wanted.then_some(center));
    }

    pub(super) fn earth_tool(
        &mut self,
        key: super::super::CoastInput,
        eye: Vec3,
        dir: Vec3,
        max: f32,
    ) {
        if self.held.is_some() {
            self.note("Сначала отпусти предмет");
            return;
        }
        let Some(s) = &mut self.shore else {
            self.note("Подойди к земле");
            return;
        };
        let eye = eye - s.origin;
        let hit = (1..=(max / 0.018) as usize)
            .map(|k| eye + dir * (k as f32 * 0.018))
            .find(|&p| s.ground.solid_at(p));
        let Some(p) = hit else {
            self.note("Направь взгляд на грунт");
            return;
        };
        self.sand_focus = Some(p + s.origin);
        let xy = p.truncate();
        let kind = s.ground.material(xy);
        s.tracked = true;
        let message = if key.tamp {
            s.ground.tamp(xy, 0.175, FIXED_STEP);
            format!(
                "{}   •   Уплотнение {:.1} мм",
                kind.label(),
                s.ground.compaction(xy) * 1000.
            )
        } else if key.dig {
            let rest = (0.065 - self.earth.volume_m3()).max(0.);
            let radius = (rest * 0.225).cbrt().min(0.166) as f32;
            let v = s
                .ground
                .excavate(p + dir * (radius * 0.42), radius, &mut self.earth);
            if v > 0. {
                format!("{}   •   Выкопано {:.1} л", kind.label(), v * 1000.)
            } else if rest < 0.0001 {
                "Нет места    O  Высыпать".to_string()
            } else {
                "Плотная порода".to_string()
            }
        } else {
            let v = s.ground.pour_earth(xy, 0.248, &mut self.earth, 0.012);
            if v > 0. {
                format!("Добавлено {:.1} л", v * 1000.)
            } else if self.earth.volume_m3() > 1e-8 {
                "Нет места для насыпи".to_owned()
            } else {
                "Сначала набери грунт    U".to_owned()
            }
        };
        self.swing = 1.;
        self.note(&message);
    }

    pub(super) fn sand_hand(
        &mut self,
        input: PlayerInput,
        eye: Vec3,
        dir: Vec3,
        velocity: Vec3,
        distance: f32,
    ) -> bool {
        self.sand_focus = None;
        let Some(s) = &mut self.shore else {
            return false;
        };
        let axis = dir.cross(Vec3::Z).try_normalize().unwrap_or(Vec3::NEG_Y);
        let palm = eye + dir * 0.55 + axis * 0.116 - axis.cross(dir) * 0.132;
        for i in 1..=92 {
            let t = i as f32 * 0.04;
            if t >= distance {
                break;
            }
            let p = eye + dir * t;
            if !s.contains(p.truncate()) {
                break;
            }
            if p.z <= s.elevation(p.truncate()) {
                let a = self.world.at(p.truncate());
                if a.rock < 0.53 && a.snow < 0.4 && (a.h < 2.85 || a.h - a.water < 1.32) {
                    self.sand_focus = Some(p);
                }
                break;
            }
        }
        self.grains.work(
            &mut s.ground,
            input,
            velocity,
            SandTarget {
                palm,
                f: dir,
                origin: s.origin.truncate(),
                occupied: self.held.is_some(),
                focus: self.sand_focus,
                sand: self.sand_focus,
            },
        )
    }

    pub(super) fn settle_bed(&mut self, r: &RigidWorld) {
        let Some(s) = self.shore.as_mut() else { return };
        if !s.ground.unstable() {
            return;
        }
        let roofs = self
            .moved
            .values()
            .filter_map(|f| {
                let b = r.world.bodies.get(f.handle?)?;
                let col = r.world.colliders.get(*b.colliders().first()?)?;
                let hull = col.shape().as_convex_polyhedron()?;
                let mut pose = *col.position();
                pose.translation -= s.origin;
                if (pose.translation.truncate().abs() - EXTENT).max_element()
                    > f.source.height.max(f.source.radius)
                {
                    return None;
                }
                crate::coast::Imprint::from_hull(&s.ground, hull, pose)
            })
            .collect::<Vec<_>>();
        s.ground.settle_below(&roofs);
    }

    pub(in crate::sim) fn step_shore(
        &mut self,
        rigids: &RigidWorld,
        feet: Vec3,
        velocity: Vec3,
        no_clip: bool,
        dt: f32,
    ) {
        self.waves.step(&self.world, dt);
        // Disjoint reaches keep the full water/soil step even when the player
        // has no local water. A shared strip only ever has one active owner.
        for far in &mut self.reaches {
            if self
                .shore
                .as_ref()
                .is_some_and(|s| s.intersects(far.origin.truncate()))
            {
                continue;
            }
            far.water
                .receive(self.waves.active_pages() > 0, |p| self.waves.sample(p));
            far.displace(&self.world, &self.active, &self.moved, rigids);
            if far.ground.unstable() {
                far.ground.settle();
            }
            far.solve(&self.world, &self.air, self.wind, dt);
        }
        let Some(s) = &mut self.shore else { return };
        s.water
            .receive(self.waves.active_pages() > 0, |p| self.waves.sample(p));
        let grains = &mut self.grains;
        grains.falling.retain_mut(|p| {
            let limit = EXTENT - Vec2::splat(0.15);
            let xy = s.local(p.position.truncate()).clamp(-limit, limit);
            let a = s.water.sample(xy);
            let submerged = a.depth > 0.001 && p.position.z <= a.surface + s.origin.z;
            if submerged {
                p.velocity = p.velocity.lerp(a.velocity.extend(-0.49), dt * 8.6);
                let mass = s.water.suspend(xy, p.volume_m3);
                s.water.release_pores(xy, mass * LOAD_WATER * p.wet);
                grains.suspended_m3 += f64::from(mass);
                p.volume_m3 -= mass;
                if p.volume_m3 <= 1e-10 {
                    return false;
                }
            }
            p.velocity.z -= if submerged { 1.3 } else { 9.81 } * dt;
            p.position += p.velocity * dt;
            let xy = s.local(p.position.truncate()).clamp(-limit, limit);
            if p.position.z <= s.origin.z + s.ground.elevation(xy) {
                let (v, water) = s.ground.transfer_load(xy, 0.091, p.volume_m3, Some(p.wet));
                s.water.release_pores(xy, v * LOAD_WATER * p.wet - water);
                grains.returned_m3 += f64::from(v);
                p.volume_m3 -= v;
            }
            p.volume_m3 > 1e-10
        });

        s.displace(&self.world, &self.active, &self.moved, rigids);
        if !no_clip {
            s.step_foot(feet, velocity, dt, &mut self.waves, &self.world)
        }
        self.settle_bed(rigids);
        let s = self.shore.as_mut().unwrap();
        s.solve(&self.world, &self.air, self.wind, dt);
    }
}
