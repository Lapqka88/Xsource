//! Material systems for authored objects at the shore.
use super::{
    Basin, Environment, Fabric, GrabPoint, Hotspot, Liquid, LiquidBudget, Mixture, Plume, Sheet,
    Timber,
};
use crate::{Scene, Vec2, Vec3, io::prop_f32, rotation, sim::units::to_meters};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Panel {
    pub entity: usize,
    pub cloth: Fabric,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Drop {
    pub p: Vec3,
    pub v: Vec3,
    pub liquid: Mixture,
    pub age: f32,
    pub last: Option<usize>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Selection {
    pub entity: usize,
    pub pos: Vec3,
    pub node: usize,
    pub distance: f32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Camp {
    pub panels: Vec<Panel>,
    pub logs: Vec<Timber>,
    pub tanks: Vec<Basin>,
    pub air: Plume,
    pub drops: Vec<Drop>,
    pub focus: Option<Selection>,
    pub pull: Option<(usize, GrabPoint)>,
    pub reach: f32,
    pub latched: bool,
    pub infrared: bool,
    pub gust: bool,
    pub wind: Vec3,
    pub flowing: bool,
    pub heating: bool,
    pub budget: LiquidBudget,
    pub flask: Mixture,
    pub use_flask: bool,
    pub overflow_kg: f64,
    pub flood_kg: f64,
    pub stock_kg: f32,
    pub tick: u64,
}

impl Camp {
    pub fn from_scene(scene: &Scene) -> Option<Self> {
        let mut camp = Self {
            stock_kg: 8.,
            ..Self::default()
        };
        for (id, e) in scene.entities.iter().enumerate().take(8192) {
            let Some(m) = e.mesh.and_then(|m| scene.meshes.get(m)) else {
                continue;
            };
            let at = to_meters(e.pos);
            let rot = rotation(e.angles);
            let size = to_meters(m.bounds.size() * e.scale.abs());
            if !size.is_finite() || !at.is_finite() || !rot.is_normalized() {
                continue;
            }
            if e.property("xsource_fabric") == Some("cotton") && camp.panels.len() < 6 {
                let w = rot * Vec3::X * size.x;
                let down = rot * Vec3::NEG_Z * size.z;
                let spec = Sheet {
                    corner: at - (w + down) * 0.5,
                    across: w,
                    down,
                    columns: 25,
                    rows: 23,
                    slack: prop_f32(e, "xsource_slack", 0.05),
                };
                if let Some(mut f) = Fabric::new(spec) {
                    for _ in 0..65 {
                        f.step(
                            1. / 60.,
                            Vec3::new(0.18, -0.6, 0.),
                            None,
                            &[],
                            |_| -99.,
                            |_| {},
                        );
                    }
                    camp.panels.push(Panel {
                        entity: id,
                        cloth: f,
                    });
                }
            } else if e.property("xsource_timber") == Some("1") && camp.logs.len() < 28 {
                if let Some(log) = Timber::new(id, size * 0.5, at, rot) {
                    camp.logs.push(log);
                }
            } else if let Some(phase) = e
                .property("xsource_liquid")
                .and_then(|v| v.parse::<Liquid>().ok())
                && camp.tanks.len() < 8
            {
                let border = prop_f32(e, "xsource_wall", 0.02);
                let interior = (size.truncate() - Vec2::splat(2. * border)).extend(prop_f32(
                    e,
                    "xsource_depth",
                    0.3,
                ));
                if let Some(tank) = Basin::new(
                    id,
                    at + Vec3::Z * size.z * 0.5,
                    interior,
                    phase,
                    prop_f32(e, "xsource_fill", 0.7),
                ) {
                    camp.tanks.push(tank);
                }
            }
        }
        (!camp.panels.is_empty() || !camp.logs.is_empty() || !camp.tanks.is_empty()).then_some(camp)
    }

    pub fn select(&mut self, eye: Vec3, dir: Vec3, visible: Option<Selection>) {
        let mut hit = visible;
        let mut range = visible.map_or(4.3, |h| h.distance);
        for panel in &self.panels {
            if let Some((t, node)) = panel.cloth.ray(eye, dir, range) {
                hit = Some(Selection {
                    entity: panel.entity,
                    pos: eye + dir * t,
                    node,
                    distance: t,
                });
                range = t;
            }
        }
        for tank in &self.tanks {
            if dir.z >= -0.0001 {
                continue;
            }
            let t = (tank.level() - eye.z) / dir.z;
            if t > 0. && t < range && tank.contains((eye + dir * t).truncate()) {
                hit = Some(Selection {
                    entity: tank.entity,
                    pos: eye + dir * t,
                    node: 0,
                    distance: t,
                });
                range = t;
            }
        }
        self.focus = hit;
    }

    pub fn heat_at(&mut self, hit: Selection) {
        if let Some(panel) = self.panels.iter_mut().find(|f| f.entity == hit.entity) {
            for (p, w) in panel.cloth.nodes.iter().zip(&mut panel.cloth.heat) {
                if p.present {
                    let f = (1. - p.pos.distance_squared(hit.pos) / 0.122_f32.powi(2)).max(0.);
                    *w += p.patch.area_m2 * f * 390_000.;
                }
            }
        } else if let Some(log) = self.logs.iter_mut().find(|f| f.entity == hit.entity) {
            for i in 0..log.skin.len() {
                let f = (1. - log.point(i).distance_squared(hit.pos) / 0.145_f32.powi(2)).max(0.);
                log.heat[i] += log.skin[i].area_m2 * f * 953_000.;
            }
        }
    }

    pub fn thermal_step(
        &mut self,
        dt: f32,
        surface: impl Fn(Vec2) -> f32,
        under_water: impl Fn(Vec3) -> bool,
    ) {
        let t = self.tick as f32 * dt;
        let wind = Vec3::new(
            0.42 + 0.49 * (t * 1.41).sin(),
            -0.92 + 0.33 * (t * 2.7).sin(),
            0.096 * (t * 3.1).cos(),
        ) * if self.gust { 3.8 } else { 1. };
        self.wind = wind;
        let env = Environment {
            wind_mps: wind.length(),
            ..Default::default()
        };
        // Previous-tick sources preheat nearby objects. Within a panel
        // or a log, propagation is already handled by its material graph.
        let rise = (Vec3::Z + wind * 0.22).normalize();
        let flux = |id: usize, p: Vec3| {
            self.air
                .sources
                .iter()
                .filter(|s| s.owner != id)
                .map(|s: &Hotspot| s.irradiance(p, rise))
                .sum::<f32>()
                .min(1.1e6)
        };
        if !self.air.sources.is_empty() {
            for panel in &mut self.panels {
                for (p, w) in panel.cloth.nodes.iter().zip(&mut panel.cloth.heat) {
                    if p.present {
                        *w += p.patch.area_m2 * flux(panel.entity, p.pos);
                    }
                }
            }
            for log in &mut self.logs {
                for i in 0..log.skin.len() {
                    let incident = log.skin[i].area_m2 * flux(log.entity, log.point(i));
                    log.heat[i] += incident;
                }
            }
        }
        self.air.advance(dt, wind, surface);
        for panel in &mut self.panels {
            let out = panel.cloth.exchange(env, wind, dt);
            self.budget.oil_gas_kg += f64::from(out.oil_gas_kg);
            for (i, n) in panel.cloth.nodes.iter().enumerate() {
                if n.patch.temp_c > 87. {
                    self.air.release(
                        panel.entity,
                        n.pos,
                        panel.cloth.normal(i),
                        n.patch.output,
                        dt,
                    );
                }
            }
        }
        for log in &mut self.logs {
            let out = log.exchange(env, wind, dt, &under_water);
            self.budget.oil_gas_kg += f64::from(out.oil_gas_kg);
            for (i, node) in log.skin.iter().enumerate() {
                if node.temp_c > 87. {
                    let p = log.point(i);
                    let axis = log.rotation * Vec3::X;
                    let side = (p - log.center)
                        .reject_from_normalized(axis)
                        .normalize_or_zero();
                    self.air.release(log.entity, p, side, node.output, dt);
                }
            }
        }
        self.tick += 1;
    }
}
