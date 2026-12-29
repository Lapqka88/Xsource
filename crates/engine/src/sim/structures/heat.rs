use super::*;
use crate::sim::ballistics::Effect;

impl Simulation {
    pub(in crate::sim) fn update_structures(&mut self, scene: &mut Scene, dt: f32) {
        if self.structures.members.is_empty() {
            return;
        }
        let mut sites = BTreeSet::new();
        let mut failed = Vec::new();
        let mut seeds = Vec::new();
        let mut spread = Vec::new();
        let mut wind = Vec3::ZERO;
        let mut rain = 0.;
        let mut out = std::mem::take(&mut self.ordnance);
        for (&id, n) in &mut self.structures.members {
            let prop = &self.props[n.prop];
            let b = &mut self.rigids.world.bodies[prop.handle];
            let p = b.translation();
            n.pos = p;
            let mut covered = 0.;
            if let Some(w) = &mut self.wilderness {
                rain = w.air.rain();
                wind = w.wind.extend(0.);
                let xy = p.truncate();
                if n.free
                    && !b.is_sleeping()
                    && sites.len() < 16
                    && sites.insert(w.world.address(xy))
                {
                    w.action_sites.push(xy);
                }
                let a = w.surface(xy);
                let mut submerged = 0.;
                let v = b.linvel();
                // Use the rotated body, so an immersed end generates torque.
                // Each sample represents one eighth of the displaced volume.
                if a.water.max(a.h) > p.z - n.size.length() * 0.5 {
                    let volume = n.size.element_product();
                    let displaced = if prop.material.is_some_and(|m| m.key == "wood") {
                        prop.mass_kg / 660.
                    } else {
                        volume
                    };
                    for i in 0..8 {
                        let corner =
                            Vec3::new((i & 1) as f32, ((i >> 1) & 1) as f32, ((i >> 2) & 1) as f32)
                                - Vec3::splat(0.5);
                        let offset = b.rotation() * (corner * n.size * 0.68);
                        let q = p + offset;
                        let s = w.surface(q.truncate());
                        if s.depth() < 0.004 {
                            continue;
                        }
                        let f = ((s.water - q.z) * 12. + 0.5).clamp(0., 1.) / 8.;
                        submerged += f;
                        if f > 0. && n.free {
                            let slip = w.flow(q.truncate()) - b.velocity_at_point(q);
                            let drag = slip * (1.9 + slip.length().min(9.)) * prop.mass_kg;
                            let lift = Vec3::Z * (9810. * displaced).min(prop.mass_kg * 32.);
                            b.apply_impulse_at_point((lift + drag) * (f * dt), q, true);
                        }
                    }
                }
                if submerged > 0. && !n.immersed && n.free {
                    self.structures.water_entries += 1;
                    let hit = (v.length() * 0.08).min(0.48);
                    if hit > 0.045 {
                        let kick = v.truncate() * prop.mass_kg.min(18.) * 0.28;
                        w.strike_water(xy, 0.44, kick, 3.8 * hit);
                        if let Some(s) = w.shore.as_mut().filter(|s| s.contains(xy)) {
                            s.water.disturb(s.local(xy), 0.23, kick * 0.009, hit * 0.7);
                        }
                        out.splash(xy.extend(a.water), hit);
                    }
                }
                n.immersed = submerged > 0.;
                covered = submerged;
                if n.heat > 0.56 && n.fuel > 0. && !n.immersed && (p.z - a.h).abs() < 0.33 {
                    seeds.push(p);
                }
            }
            n.wet =
                (n.wet + dt * (covered * 7. + rain * 0.29 - 0.037 - n.heat * 0.06)).clamp(0., 1.);
            if n.fuel > 0. {
                let ground = out
                    .fires
                    .iter()
                    .filter(|f| f.pos.distance_squared(p) < 0.74)
                    .map(|f| f.heat)
                    .fold(0., f32::max);
                let burning = n.heat > 0.5;
                let rate = if burning { 0.64 } else { -0.069 };
                n.heat = (n.heat
                    + dt * (rate + ground * 0.76 - n.wet * 1.35 - rain * 0.89 - covered * 17.))
                    .clamp(0., 1.);
                if burning && n.heat <= 0.5 && covered > 0. {
                    out.emit(Effect::Steam, p, Vec3::Z, 0.24, 1.);
                }
                if n.heat > 0.5 {
                    let fire = n.heat * (1. - n.wet);
                    n.fuel = (n.fuel - fire * dt * 0.077).max(0.);
                    if !n.free {
                        failed.push((id, fire * dt * 10.));
                    }
                    for &other in &n.links {
                        spread.push((id, other, fire));
                    }
                    let phase = id as f32 * 2.39;
                    let wave = (self.time * 5.8 + p.y * 2.7 + p.x * 1.9).sin();
                    let cycle = self.time * (17.9 + phase.sin() * 5.4) + phase;
                    let gust = 0.84 + 0.29 * wave + 0.19 * (cycle * 0.47).sin();
                    let loc = p + b.rotation()
                        * Vec3::new(
                            -n.size.x * 0.55,
                            n.size.y * (0.31 * (cycle * 0.48).sin() + 0.15 * wave),
                            n.size.z * 0.28 * (cycle * 0.61).sin(),
                        );
                    let drift = b.linvel() * 0.19
                        + wind * 0.18
                        + Vec3::Z * (1.46 * gust + cycle.sin() * 0.52);
                    let tick = (self.time * 60.).round() as usize + id;
                    if tick.is_multiple_of(2) {
                        let pulse = 0.5 + 0.5 * (cycle * 2.37 + id as f32).sin();
                        let edge = Vec3::new(cycle.cos(), cycle.sin(), 0.) * 0.056;
                        out.emit(
                            Effect::Flame,
                            loc + edge,
                            drift + edge * 3.,
                            (0.118 + 0.097 * pulse) * fire * gust,
                            0.24 + 0.18 * pulse + 0.09 * gust,
                        );
                    }
                    if tick.is_multiple_of(8) {
                        out.emit(
                            Effect::Smoke,
                            loc + Vec3::Z * 0.21,
                            drift * 1.42,
                            0.18 * fire,
                            2.1,
                        );
                    }
                    if tick.is_multiple_of(23) {
                        out.emit(
                            Effect::Ember,
                            loc,
                            drift * 0.47 + Vec3::new(-0.7, cycle.cos() * 0.51, 0.21),
                            0.013 + 0.009 * fire,
                            2. + gust,
                        );
                    }
                    if tick.is_multiple_of(17) {
                        out.emit(Effect::Spark, loc, drift * 2.74, 0.017, 0.8);
                    }
                }
            } else {
                n.heat = 0.;
            }
            let char = if prop.material.is_some_and(|m| m.key == "wood") {
                1. - n.fuel
            } else {
                0.
            };
            scene.entities[id].tint = n.tint * (1. - 0.80 * char) * (1. - n.wet * 0.31);
        }
        // Apply conduction simultaneously. Two pieces no longer in physical
        // contact cannot exchange heat through a broken joint.
        for (src, dst, fire) in spread {
            let a = &self.structures.members[&src];
            let b = &self.structures.members[&dst];
            if a.free
                || b.free
                || b.wet >= 0.45
                || b.fuel <= 0.
                || a.pos.distance(b.pos) > (a.size.length() + b.size.length()) * 0.53
            {
                continue;
            }
            let transfer = dt * fire * (1. - b.wet) * 0.34;
            let b = self.structures.members.get_mut(&dst).unwrap();
            b.heat = (b.heat + transfer).min(1.);
        }
        for p in seeds {
            out.ignite(self, p, 0.95);
        }
        self.ordnance = out;
        for (id, loss) in failed {
            self.stress(id, loss);
        }
    }
}
