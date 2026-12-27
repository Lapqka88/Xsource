//! Runtime coupling of the wet textile, fire and buoyancy experiments.
use super::Coast;
use crate::{
    Quat, Vec2, Vec3,
    coast::{Ground, Sea},
    lab::{FabricContact, GrabPoint, Patch, Selection},
    sim::{FIXED_STEP, PlayerInput, PropBody, rigid::RigidWorld},
};

fn wick_sea(water: &mut Sea, pos: Vec3, patch: &mut Patch, dt: f32) -> f32 {
    let p = pos.truncate();
    let sample = water.sample(p);
    if sample.depth < 0.0001 || pos.z > sample.surface || !Ground::contains(p) {
        return 0.;
    }
    let amount = (patch.holding_kg() - patch.water_kg).max(0.) * (dt * 14.).min(1.);
    let taken = -water.add_water(p, -0.001 * amount) * 1000.;
    let held = patch.absorb(taken, 17.);
    if taken > held {
        water.add_water(p, (taken - held) * 0.001);
    }
    held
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
            camp.stock_kg = 8.;
            hand.note("Запас воды пополнен   ·   8 л");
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
        camp.flowing = key.hose && camp.stock_kg > 0.;
        if key.hose {
            if camp.flowing {
                camp.spray(eye, dir, FIXED_STEP);
            } else {
                hand.note("Вода закончилась   ·   N пополнить запас");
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
                let kg = (log.mass_at_start + (log.water_kg() - log.gas_kg) as f32).max(0.05);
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
        camp.process_drops(dt, surface, |p, k| draining.push((p, k)));
        for (p, kg) in draining {
            if Ground::contains(p) {
                water.add_water(p, kg * 0.001);
                water.disturb(p, 0.12, Vec2::ZERO, 0.16);
            }
        }
        for f in &mut camp.panels {
            for n in &mut f.cloth.nodes {
                if !n.present {
                    continue;
                }
                let at = water.sample(n.pos.truncate());
                if at.depth > 0.0001 && n.pos.z < at.surface {
                    camp.extracted_kg += f64::from(wick_sea(water, n.pos, &mut n.patch, dt));
                    n.velocity +=
                        (at.velocity.extend(0.) - n.velocity) * 0.23 + Vec3::Z * (dt * 7.7);
                }
            }
        }
        for log in &mut camp.logs {
            for i in 0..log.skin.len() {
                let p = log.point(i);
                camp.extracted_kg += f64::from(wick_sea(water, p, &mut log.skin[i], dt));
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
