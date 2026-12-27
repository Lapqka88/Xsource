//! Finite jets shared by cloth, logs, other solids, vessels and the ground.
use super::{Camp, Drop, Mixture, Selection};
use crate::{Vec2, Vec3};
use glam::DVec3;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct LiquidBudget {
    /// Water, salt and oil crossing the boundary of the jet + porous solids.
    /// The sea and each vessel have their own external-flow ledgers.
    pub entered_kg: DVec3,
    pub runoff_kg: DVec3,
    pub to_tanks_kg: DVec3,
    pub oil_gas_kg: f64,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Impact {
    pub entity: usize,
    pub distance: f32,
    pub normal: Vec3,
}

pub(crate) struct Splash {
    pub entity: usize,
    pub p: Vec3,
    pub impulse: Vec3,
    pub dose: Mixture,
}

impl Camp {
    pub fn liquid_error_kg(&self) -> DVec3 {
        let contents = self
            .panels
            .iter()
            .flat_map(|p| &p.cloth.nodes)
            .map(|n| n.patch.contents())
            .chain(self.logs.iter().flat_map(|l| &l.skin).map(|p| p.contents()))
            .chain(self.drops.iter().map(|d| d.liquid))
            .map(|m| m.components().as_dvec3())
            .sum::<DVec3>();
        let vapor = self
            .panels
            .iter()
            .map(|p| p.cloth.water_lost_kg)
            .sum::<f64>()
            + self.logs.iter().map(|p| p.vapor_kg).sum::<f64>();
        contents
            + DVec3::new(vapor, 0., self.budget.oil_gas_kg)
            + self.budget.runoff_kg
            + self.budget.to_tanks_kg
            - self.budget.entered_kg
    }

    pub fn water_error_kg(&self) -> f64 {
        self.liquid_error_kg().x
    }

    pub fn nozzle_litres(&self) -> f32 {
        if self.use_flask {
            self.flask.volume_m3() * 1000.
        } else {
            self.stock_kg
        }
    }

    pub fn nozzle_name(&self) -> &'static str {
        if self.use_flask && self.flask.mass_kg() < 1e-8 {
            "Пусто"
        } else if self.use_flask {
            self.flask.name()
        } else {
            "Вода"
        }
    }

    /// The clean reservoir and the sampler are independent. Changing modes
    /// does not turn a sample back into fresh water or erase the contents.
    pub fn fill_flask(&mut self, focus: Selection) -> bool {
        let Some(tank) = self.tanks.iter_mut().find(|t| {
            t.entity == focus.entity
                || t.contains(focus.pos.truncate()) && (focus.pos.z - t.level()).abs() < 0.17
        }) else {
            return false;
        };
        let room = (0.0015 - f64::from(self.flask.volume_m3())).max(0.);
        let load = tank.withdraw(room, None);
        self.flask.add(load);
        self.use_flask = true;
        if load.mass_kg() > 0. {
            tank.excite(focus.pos.truncate(), Vec3::Z * load.mass_kg() * 0.16);
        }
        true
    }

    pub fn spray(&mut self, eye: Vec3, dir: Vec3, dt: f32) {
        if !eye.is_finite() || !dir.is_finite() || !(dt.is_finite() && dt > 0.) {
            return;
        }
        let dist = self.focus.map_or(3., |s| s.distance).max(0.28);
        let target = eye + dir * dist;
        let right = dir.cross(Vec3::Z).normalize_or_zero();
        let up = right.cross(dir).normalize_or_zero();
        let muzzle = eye + dir * 0.154 + right * 0.126 - up * 0.218;
        let delta = target - muzzle;
        let time = (delta.length() / 7.8).max(0.036);
        for i in 0..4 {
            if self.drops.len() >= 512 {
                break;
            }
            let liquid = if self.use_flask {
                let v = self.flask.volume_m3();
                if v <= 0. {
                    break;
                }
                let ratio = (0.000136 * dt / v).min(1.);
                self.flask.take(self.flask.mass_kg() * ratio)
            } else {
                let amount = (dt * 0.136).min(self.stock_kg);
                self.stock_kg -= amount;
                Mixture::fresh(amount)
            };
            if liquid.mass_kg() <= 0. {
                break;
            }
            let a = (self.tick * 4 + i) as f32 * 2.399963;
            let u = Vec2::from_angle(a) * (0.045 + 0.22 * (a * 0.157).cos().abs());
            let v = delta / time + Vec3::Z * (4.905 * time + u.y) + right * u.x;
            self.budget.entered_kg += liquid.components().as_dvec3();
            self.drops.push(Drop {
                p: muzzle,
                v,
                liquid,
                // Stagger the four emissions within this tick.
                age: -(i as f32 + 0.5) * dt * 0.25,
                last: None,
            });
        }
    }

    /// Use the nearest actual contact along each parcel's ballistic chord.
    /// Misses and excess from saturated material keep moving under gravity.
    pub(crate) fn process_drops(
        &mut self,
        dt: f32,
        surface: impl Fn(Vec2) -> f32,
        trace: impl Fn(Vec3, Vec3, f32) -> Option<Impact>,
        mut splash: impl FnMut(Splash),
        mut drain: impl FnMut(Vec2, Mixture, Vec3),
    ) {
        if self.drops.is_empty() {
            return;
        }
        let bounds: Vec<_> = self.panels.iter().map(|p| p.cloth.bounds()).collect();
        self.drops.retain_mut(|jet| {
            let previous = jet.p;
            jet.age += dt;
            let dt = jet.age.clamp(0., dt);
            let step = jet.v * dt - Vec3::Z * (4.905 * dt * dt);
            jet.v.z -= 9.81 * dt;
            jet.p += step;
            let dir = step.normalize_or_zero();
            let mut range = step.length();
            let mut hit = trace(previous, dir, range);
            if let Some(h) = hit {
                range = h.distance;
            }
            for (i, panel) in self.panels.iter().enumerate() {
                if jet.last == Some(panel.entity) {
                    continue;
                }
                let (lo, hi) = bounds[i];
                if jet.p.max(previous).cmplt(lo).any() || jet.p.min(previous).cmpgt(hi).any() {
                    continue;
                }
                if let Some((t, node)) = panel.cloth.ray(previous, dir, range) {
                    range = t;
                    hit = Some(Impact {
                        entity: panel.entity,
                        distance: t,
                        normal: panel.cloth.normal(node),
                    });
                }
            }
            // Intersect the actual sloshing plane before the bottom collider.
            for tank in &mut self.tanks {
                if step.z >= 0. {
                    continue;
                }
                let mut t = (tank.level() - previous.z) / step.z;
                for _ in 0..2 {
                    let p = (previous + step * t.clamp(0., 1.)).truncate();
                    t = (tank.surface(p) - previous.z) / step.z;
                }
                let p = (previous + step * t).truncate();
                if (0.0..=1.0).contains(&t)
                    && t * step.length() <= range + 0.0001
                    && tank.contains(p)
                {
                    tank.receive(jet.liquid);
                    tank.excite(p, jet.v * jet.liquid.mass_kg());
                    self.budget.to_tanks_kg += jet.liquid.components().as_dvec3();
                    return false;
                }
            }
            let end = previous + dir * range;
            if end.z < surface(end.truncate()) || jet.age > 3. {
                let mut a = previous;
                let mut b = end;
                if jet.age <= 3. {
                    for _ in 0..5 {
                        let p = (a + b) * 0.5;
                        if p.z < surface(p.truncate()) {
                            b = p;
                        } else {
                            a = p;
                        }
                    }
                }
                self.budget.runoff_kg += jet.liquid.components().as_dvec3();
                drain(b.truncate(), jet.liquid, jet.v);
                return false;
            }
            if let Some(h) = hit {
                let mut n = h.normal.try_normalize().unwrap_or(-dir);
                if n.dot(dir) > 0. {
                    n = -n;
                }
                let point = previous + dir * h.distance;
                let initial = jet.liquid;
                let incoming = jet.v * initial.mass_kg();
                let mut soft = false;
                if let Some(panel) = self.panels.iter_mut().find(|p| p.entity == h.entity) {
                    // The particle momentum absorbed by yarns is assigned once
                    // in Fabric::wet, never to the inactive authoring quad.
                    let used = panel.cloth.wet(point, 0.136, jet.liquid, 18., jet.v * 0.39);
                    jet.liquid.remove(used);
                    soft = true;
                } else if let Some(log) = self.logs.iter_mut().find(|l| l.entity == h.entity) {
                    jet.liquid.remove(log.wet(point, 0.133, jet.liquid, 18.));
                }
                jet.last = Some(h.entity);
                let tangent = jet.v.reject_from_normalized(n);
                let bounce = if soft { 0.037 } else { 0.153 };
                jet.v = tangent * if soft { 0.105 } else { 0.58 } + n * (-jet.v.dot(n) * bounce);
                jet.p = point + n * 0.0026;
                if !soft {
                    splash(Splash {
                        entity: h.entity,
                        p: point,
                        impulse: incoming - jet.v * jet.liquid.mass_kg(),
                        dose: initial,
                    });
                }
                return jet.liquid.mass_kg() > 0.;
            }
            jet.last = None;
            true
        });
    }
}
