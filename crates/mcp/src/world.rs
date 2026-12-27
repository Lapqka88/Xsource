//! Query the exact data used by the streaming simulation. Sampled water
//! outside the small active solver is explicitly marked as landscape data.
use crate::{input::Sample, session::Session};
use anyhow::{Context, Result, ensure};
use rmcp::model::CallToolResult;
use serde_json::{Value, json};
use xsource::{
    Vec2, Vec3,
    coast::{EXTENT, WaterSample},
    sim::{Wilderness, units::to_meters},
    wild::{Config, Landscape, Object},
};

fn water_info(a: WaterSample) -> Value {
    json!({"surface_m":a.surface,"depth_m":a.depth,"flow_m_s":a.velocity.extend(0.),
        "foam":a.foam,"sediment":a.sediment})
}

fn objects(
    w: &Landscape,
    state: Option<&Wilderness>,
    p: Vec2,
    radius: f32,
    o: &Sample,
    limit: usize,
) -> Value {
    let mut found = Vec::new();
    let mut insert = |item: Object, pos: Vec3| {
        if (o.trees_only && !item.kind.tree()) || o.object_id.is_some_and(|id| id != item.id) {
            return;
        }
        let d2 = pos.truncate().distance_squared(p);
        if d2 <= radius * radius {
            found.push((d2, item, pos));
        }
    };
    for tile in w.tile_ids(p, radius) {
        let mut standing = |item: Object| {
            if state.is_none_or(|s| !s.moved.contains_key(&item.id)) {
                insert(item, item.pos);
            }
        };
        for &t in w.trees_in(tile) {
            standing(t);
        }
        if !o.trees_only {
            w.scatter(tile, standing);
        }
    }
    // A fallen tree may now be far from its generating tile.
    if let Some(s) = state {
        for b in s.moved.values() {
            insert(b.source, b.pos);
        }
    }
    found.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.id.cmp(&b.1.id)));
    let matches = found.len();
    let nearest:Vec<Value>=found.into_iter().take(limit).map(|(d2,item,position)|{
        let body=state.and_then(|s|s.moved.get(&item.id));
        let cut=state.and_then(|s|s.cuts.get(&item.id)).copied().unwrap_or_default();
        json!({"id":item.id,"species":item.kind.name(),"tree":item.kind.tree(),"distance_m":d2.sqrt(),
            "position_m":position,"original_m":item.pos,"height_m":item.height,"radius_m":item.radius,
            "width_m":item.width,"mass_kg":item.mass_kg(),"cut":cut,"moved":body.is_some(),
            "active_collider":state.is_some_and(|s|s.has_collider(item.id)),
            "velocity_m_s":body.map(|b|b.linvel),"rotation_xyzw":body.map(|b|b.rotation.to_array()),
            "wetness":body.map(|b|b.wet)})
    }).collect();
    json!({"matched":matches,"nearest":nearest})
}

impl Session {
    pub fn sample(&mut self, o: Sample) -> Result<CallToolResult> {
        let limit = o.limit.unwrap_or(12);
        let radius = o.radius_m.unwrap_or(8.);
        ensure!(
            limit <= 64 && (0.0..=64.).contains(&radius),
            "Лимит объектов и радиус поиска должны быть от 0 до 64"
        );
        let s = &self.edit;
        let sim = self.play.as_ref().map(|g| &g.sim);
        let eye = sim.map_or(s.camera.pos, |a| a.camera(s.camera.fov).pos);
        let p = o
            .xy_m
            .map_or_else(|| to_meters(eye).truncate(), Vec2::from_array);
        ensure!(p.is_finite(), "Недопустимые координаты");
        if let Some(coast) = sim.and_then(|g| g.coast.as_ref()) {
            ensure!(
                p.abs().cmple(EXTENT).all(),
                "Точка за пределами песчаного участка"
            );
            ensure!(
                !o.trees_only && o.object_id.is_none(),
                "Предметы пляжа доступны через object_list"
            );
            return Ok(CallToolResult::structured(json!({
                "xy_m":p, "ground_m":coast.ground.elevation(p),"wetness":coast.ground.wetness(p),
                "water":water_info(coast.water.sample(p)), "local_solver":true
            })));
        }
        let config =
            Config::from_scene(s).context("Откройте долину или запустите пробную игру на пляже")?;
        ensure!(
            p.abs().max_element() <= config.span as f32 * 0.5,
            "Точка за пределами карты"
        );
        let state = sim.and_then(|s| s.wilderness.as_deref());
        if self.landscape.is_none() {
            self.landscape = Some(Landscape::shared(config).map_err(anyhow::Error::msg)?);
        }
        let w = self.landscape.as_deref().context("Нет карты рельефа")?;
        let ground = state.map_or_else(|| w.at(p), |s| s.surface(p));
        let shore = state
            .and_then(|s| s.shore.as_ref())
            .filter(|z| z.contains(p));
        let water = shore.map_or_else(
            || {
                json!({"surface_m":ground.water,"depth_m":ground.depth(),
            "flow_m_s":w.current(p)})
            },
            |z| water_info(z.water_at(p)),
        );
        Ok(CallToolResult::structured(json!({
            "xy_m":p,"ground_m":ground.h, "biome":ground.biome(),"wetness":ground.wet,
            "canopy":ground.canopy,"rock":ground.rock,"snow":ground.snow,
            "water":water, "local_solver":shore.is_some(),"trees_total":w.trees.len(),
            "objects":objects(w,state,p,radius,&o,limit)
        })))
    }
}
