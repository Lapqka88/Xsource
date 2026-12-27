//! Runtime coupling of the wet textile, fire and buoyancy experiments.
use super::Coast;
use crate::{
    Quat, Vec2, Vec3,
    coast::{Ground, Sea},
    lab::{Basin, FabricContact, GrabPoint, Impact, Mixture, Patch, Selection},
    sim::{FIXED_STEP, PlayerInput, PropBody, rigid::RigidWorld},
};

fn wick(water: &mut Sea, tanks: &mut [Basin], pos: Vec3, patch: &mut Patch, dt: f32) -> Mixture {
    let amount = patch.free_kg() * (dt * 14.).min(1.);
    if amount < 1e-8 {
        return Mixture::default();
    }
    if let Some(tank) = tanks
        .iter_mut()
        .find(|t| t.contains(pos.truncate()) && pos.z >= t.bottom.z)
    {
        // Use the densest possible fraction to keep the request within capacity.
        let mut liquid = tank.withdraw(f64::from(amount) / 1200., Some(pos));
        let held = patch.retain(liquid, 18.);
        liquid.remove(held);
        if liquid.mass_kg() > 0. {
            tank.receive(liquid);
        }
        return held;
    }
    let mut liquid = water.withdraw(pos, amount);
    let held = patch.retain(liquid, 17.);
    liquid.remove(held);
    if liquid.mass_kg() > 0. {
        water.add_mixture(pos.truncate(), liquid);
    }
    held
}

/// Exchange through the open rim only. The overflowing top phase falls
/// back onto the shore on the downhill side, including displaced oil.
fn exchange_rim(water: &mut Sea, tank: &mut Basin, dt: f32) -> (f64, f64) {
    let rim = tank.bottom.z + tank.size.z;
    let center = tank.bottom.truncate();
    let mut lowest = f32::MAX;
    let mut out = center;
    let mut entered = 0.;
    let mut jet = Vec2::Y;
    for dir in [Vec2::Y, Vec2::NEG_Y, Vec2::X, Vec2::NEG_X] {
        let p = center + dir * (tank.size.truncate() * 0.5 + Vec2::splat(0.085));
        if !Ground::contains(p) {
            continue;
        }
        let s = water.sample(p);
        let pressure = s.surface - 0.037 * s.velocity.dot(dir);
        if pressure < lowest {
            lowest = pressure;
            out = p;
            jet = dir;
        }
        let head = (s.surface - rim).min(s.depth);
        if head <= 0.001 {
            continue;
        }
        let width = (tank.size.truncate() * dir.perp()).length();
        // A drowned rim is not a one-way source. Fill the actual free
        // volume, then admit only the cross-flow that can leave this step.
        let free = (tank.size.element_product() - tank.displaced_m3 - tank.volume() as f32).max(0.);
        let approach = (-s.velocity.dot(dir)).max(0.);
        let flush = (width * head.min(0.061) * approach * dt * 130.).min(0.19);
        let pending = Mixture::from_volumes(tank.spill).mass_kg();
        let limit = (free * 880. + flush - pending).max(0.);
        let kg = (1660. * width * head.powf(1.5) * dt).min(0.64).min(limit);
        if kg < 1e-6 {
            continue;
        }
        let incoming = water.withdraw_surface(p, kg);
        tank.receive(incoming);
        tank.excite(
            center + dir * tank.size.truncate() * 0.42,
            s.velocity.extend(-0.25) * incoming.mass_kg(),
        );
        entered += f64::from(incoming.mass_kg());
    }
    let mut excess = Mixture::from_volumes(tank.spill);
    if excess.mass_kg() <= 0. || !Ground::contains(out) {
        return (entered, 0.);
    }
    // Limit a large displacement to a train of parcels to avoid a tall
    // artificial water spike above one surface cell.
    let packet = excess.take(0.84);
    let accepted = water.add_mixture(out, packet);
    let ratio = (f64::from(accepted.mass_kg())
        / f64::from(Mixture::from_volumes(tank.spill).mass_kg()))
    .min(1.);
    for amount in &mut tank.spill {
        *amount *= 1. - ratio;
    }
    water.disturb(out, 0.17, jet * (accepted.mass_kg() * 0.81), 0.29);
    (entered, f64::from(accepted.mass_kg()))
}

impl Coast {
    pub(super) fn material_controls(&mut self, eye: Vec3, dir: Vec3, input: PlayerInput) -> bool {
        let Some(camp) = &mut self.camp else {
            return false;
        };
        let hand = &mut self.hand;
        let key = input.coast;
        camp.select(
            eye,
            dir,
            hand.focus.map(|h| Selection {
                entity: h.entity,
                pos: h.point,
                node: 0,
                distance: h.distance,
            }),
        );
        if key.refill {
            camp.use_flask = false;
            camp.stock_kg = 8.;
            hand.note("Запас воды пополнен   ·   8 л");
        }
        if key.sample {
            if camp.focus.is_some_and(|h| camp.fill_flask(h)) {
                hand.note("Колба выбрана   ·   Z распылить");
            } else if camp.flask.mass_kg() > 0. {
                camp.use_flask = true;
                hand.note("Снова выбрана колба");
            } else {
                hand.note("Наведите на жидкость в чаше");
            }
        }
        if key.wind {
            camp.gust = !camp.gust;
            hand.note(if camp.gust {
                "Сильный ветер"
            } else {
                "Лёгкий бриз"
            });
        }
        camp.infrared ^= key.thermal;
        camp.heating = key.heat && !key.hose;
        camp.flowing = key.hose && camp.nozzle_litres() > 0.;
        if key.hose {
            if camp.flowing {
                camp.spray(eye, dir, FIXED_STEP);
            } else {
                hand.note("Пусто   ·   I взять пробу   ·   N чистая вода");
            }
        } else if key.heat
            && let Some(hit) = camp.focus
        {
            camp.heat_at(hit);
        }
        if hand.grip.is_some() || self.grains.hand_m3 > 0. {
            return false;
        }
        if let Some((id, pick)) = &mut camp.pull {
            camp.reach = (camp.reach - input.cycle as f32 * 0.154).clamp(0.35, 4.3);
            pick.goal = eye + dir * camp.reach;
            let lost = !camp.panels.iter().any(|p| {
                p.entity == *id && p.cloth.nodes.get(pick.node).is_some_and(|n| n.present)
            });
            if input.interact || (key.release && !camp.latched) || key.throw || lost {
                camp.pull = None;
            }
            return true;
        }
        if let Some(t) = camp.focus
            && let Some(p) = camp.panels.iter_mut().find(|f| f.entity == t.entity)
        {
            if key.unpin && p.cloth.unpin(t.pos) {
                hand.note("Крепление снято");
            }
            if input.interact || key.grab && !key.release {
                camp.pull = Some((
                    t.entity,
                    GrabPoint {
                        node: t.node,
                        goal: t.pos,
                    },
                ));
                camp.reach = t.distance;
                camp.latched = input.interact;
            }
            return true;
        }
        key.hose || key.heat
    }

    pub(in crate::sim) fn material_step(
        &mut self,
        props: &mut [PropBody],
        rigids: &mut RigidWorld,
        feet: Vec3,
        dt: f32,
    ) {
        let Some(camp) = &mut self.camp else {
            return;
        };
        let world = &mut rigids.world;
        let mut contacts = Vec::with_capacity(props.len() + 1);
        let mut reactions = Vec::new();
        let mut displacements = [Vec2::ZERO; 8];
        for p in props.iter_mut() {
            let b = &mut world.bodies[p.handle];
            if !b.is_enabled() || b.colliders().is_empty() {
                continue;
            }
            let col = &mut world.colliders[b.colliders()[0]];
            let local = col.shape().compute_local_aabb();
            let half = local.half_extents();
            let center = b.center_of_mass();
            let r = *b.rotation();
            let mut cylinder = false;
            if let Some(log) = camp.logs.iter_mut().find(|l| l.entity == p.entity) {
                log.center = b.translation();
                log.rotation = r;
                cylinder = true;
                if log.mass_at_start == 0. {
                    log.mass_at_start = p.mass_kg;
                }
                let kg = (log.mass_at_start + log.added_mass_kg() as f32).max(0.05);
                if (kg - p.mass_kg).abs() > 0.002 && b.is_dynamic() {
                    p.mass_kg = kg;
                    col.set_mass(kg);
                    b.recompute_mass_properties_from_colliders(&world.colliders);
                }
            }
            contacts.push(FabricContact {
                id: p.entity,
                center,
                rotation: r,
                half,
                velocity: b.linvel(),
                spin: b.angvel(),
                rounded: !cylinder && !matches!(p.collider, crate::sim::ColliderKind::Box),
                dynamic: b.is_dynamic(),
            });
            if !b.is_dynamic() {
                continue;
            }
            for (tank, occupied) in camp.tanks.iter_mut().zip(&mut displacements) {
                if !tank.contains(center.truncate()) || center.z < tank.bottom.z - 0.01 {
                    continue;
                }
                let v = &mut self.immersion[p.entity];
                let projected = |n: Vec3| (half * (r.inverse() * n)).length();
                let radius = Vec3::new(projected(Vec3::X), projected(Vec3::Y), projected(Vec3::Z));
                let sample = tank.sample(center, radius, v.volume_m3, b.linvel());
                if sample.fraction <= 0. {
                    continue;
                }
                *occupied += Vec2::new(sample.fraction, sample.aqueous_fraction) * v.volume_m3;
                v.fraction = sample.fraction;
                v.wet = v.wet.max(0.9 * sample.fraction);
                v.waterline_m = tank.level();
                self.moisture[p.entity].expose(*b.position(), v, Vec2::ZERO, Vec2::ZERO, 0.);
                let velocity = b.linvel();
                let lift = Vec3::Z * sample.buoyancy_n.min(90. * p.mass_kg);
                let drag = sample
                    .drag_n
                    .clamp_length_max(velocity.length() * p.mass_kg * 0.8 / dt);
                if !b.is_sleeping() || lift.z > p.mass_kg * 9.85 {
                    b.add_force(lift + drag, true);
                    let angular =
                        b.angvel() / (1. + dt * sample.fraction * (2.2 + 32. * sample.viscosity));
                    b.set_angvel(angular, false);
                    if velocity.length_squared() > 0.00001 {
                        tank.excite(
                            center.truncate(),
                            (velocity * (p.mass_kg * 0.54) - drag) * dt,
                        );
                    }
                }
            }
        }
        for (t, d) in camp.tanks.iter_mut().zip(displacements) {
            t.step(d.x, d.y, dt);
        }
        let floor = &self.ground;
        let water = &mut self.water;
        let surface = |p: Vec2| {
            let at = water.sample(p);
            if at.depth > 0.0005 {
                at.surface
            } else {
                floor.elevation(p)
            }
        };
        let mut draining = Vec::new();
        let mut splashes = Vec::new();
        if !camp.drops.is_empty() {
            // Cache broad phase bounds once per tick, then intersect only the
            // real Rapier shapes reached by each droplet, including end caps.
            let mut colliders = Vec::with_capacity(props.len());
            for p in props.iter() {
                let b = &world.bodies[p.handle];
                if !b.is_enabled() {
                    continue;
                }
                for &handle in b.colliders() {
                    let c = &world.colliders[handle];
                    if !c.is_sensor() {
                        colliders.push((p.entity, c.compute_aabb(), c));
                    }
                }
            }
            let trace = |from: Vec3, dir: Vec3, limit: f32| {
                use rapier3d::parry::query::{Ray, RayCast};
                let ray = Ray::new(from, dir);
                let mut closest = limit;
                let mut target = None;
                for &(entity, ref aabb, c) in &colliders {
                    if !aabb.intersects_local_ray(&ray, closest) {
                        continue;
                    }
                    if let Some(h) =
                        c.shape()
                            .cast_ray_and_get_normal(c.position(), &ray, closest, false)
                    {
                        closest = h.time_of_impact;
                        target = Some(Impact {
                            entity,
                            distance: closest,
                            normal: h.normal,
                        });
                    }
                }
                target
            };
            camp.process_drops(
                dt,
                surface,
                trace,
                |s| splashes.push(s),
                |p, m, v| draining.push((p, m, v)),
            );
        }
        for splash in splashes {
            if let Ok(i) = props.binary_search_by_key(&splash.entity, |p| p.entity) {
                let b = &mut world.bodies[props[i].handle];
                let pos = b.position().inverse() * splash.p;
                if let Some(map) = self.moisture.get_mut(splash.entity) {
                    map.splash(pos, splash.dose.mass_kg());
                }
                if b.is_dynamic() {
                    b.apply_impulse_at_point(splash.impulse, splash.p, true);
                }
            }
        }
        for (p, m, v) in draining {
            if Ground::contains(p) {
                water.add_mixture(p, m);
                water.disturb(
                    p,
                    0.12,
                    v.truncate() * m.mass_kg(),
                    (-v.z * m.mass_kg() * 8.).clamp(0., 0.38),
                );
            }
        }
        for tank in &mut camp.tanks {
            let (incoming, spill) = exchange_rim(water, tank, dt);
            camp.flood_kg += incoming;
            camp.overflow_kg += spill;
        }
        for f in &mut camp.panels {
            for n in &mut f.cloth.nodes {
                if !n.present {
                    continue;
                }
                let at = water.sample(n.pos.truncate());
                let contact = camp.tanks.iter().any(|t| {
                    t.contains(n.pos.truncate())
                        && n.pos.z >= t.bottom.z
                        && n.pos.z < t.surface(n.pos.truncate())
                });
                if contact || (at.depth > 0.0001 && n.pos.z < at.surface) {
                    let held = wick(water, &mut camp.tanks, n.pos, &mut n.patch, dt);
                    camp.budget.entered_kg += held.components().as_dvec3();
                    n.velocity +=
                        (at.velocity.extend(0.) - n.velocity) * 0.23 + Vec3::Z * (dt * 7.7);
                }
            }
        }
        for log in &mut camp.logs {
            for i in 0..log.skin.len() {
                let p = log.point(i);
                let held = wick(water, &mut camp.tanks, p, &mut log.skin[i], dt);
                camp.budget.entered_kg += held.components().as_dvec3();
            }
        }
        let water = &*water;
        let surface = |p: Vec2| {
            let at = water.sample(p);
            if at.depth > 0.0005 {
                at.surface
            } else {
                floor.elevation(p)
            }
        };
        camp.thermal_step(dt, surface, |p| {
            let at = water.sample(p.truncate());
            at.depth > 0.0002 && p.z < at.surface
        });
        contacts.push(FabricContact {
            id: usize::MAX,
            center: feet + Vec3::Z * 0.86,
            rotation: Quat::IDENTITY,
            half: Vec3::new(0.29, 0.29, 0.91),
            velocity: Vec3::ZERO,
            spin: Vec3::ZERO,
            rounded: true,
            dynamic: false,
        });
        for panel in &mut camp.panels {
            let (lo, hi) = panel.cloth.bounds();
            let near: Vec<_> = contacts
                .iter()
                .copied()
                .filter(|c| {
                    let r = Vec3::splat(c.half.length() + 0.22);
                    c.center.cmple(hi + r).all() && c.center.cmpge(lo - r).all()
                })
                .collect();
            let pick = camp
                .pull
                .filter(|(id, _)| *id == panel.entity)
                .map(|(_, pick)| pick);
            panel.cloth.step(
                dt,
                camp.wind,
                pick,
                &near,
                |p| floor.elevation(p),
                |j| reactions.push(j),
            );
        }
        for j in reactions {
            if let Ok(index) = props.binary_search_by_key(&j.id, |p| p.entity) {
                let b = &mut world.bodies[props[index].handle];
                if j.impulse.length_squared() > 1e-14 {
                    b.apply_impulse_at_point(j.impulse, j.point, true);
                }
            }
        }
    }
}
