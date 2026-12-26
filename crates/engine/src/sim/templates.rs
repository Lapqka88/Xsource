//! Bounded, declarative point_template support for pickups, models and actors.
use super::{Entity, Scene, Simulation, Vec3, entity_targetname, gear, prop_flags};

#[derive(Clone, Debug)]
pub(super) struct Template {
    id: usize,
    origin: Vec3,
    items: Vec<(usize, Entity)>,
    keep: bool,
    emitted: bool,
}
impl Simulation {
    pub(super) fn dormant_actor(&self, id: usize) -> bool {
        self.templates
            .iter()
            .any(|t| !t.keep && !t.emitted && t.items.iter().any(|(source, _)| *source == id))
    }

    pub(super) fn prepare_templates(&mut self, scene: &mut Scene) {
        let mut total = 0;
        for (id, e) in scene.entities.iter().enumerate() {
            if !e
                .property("classname")
                .is_some_and(|v| v.eq_ignore_ascii_case("point_template"))
            {
                continue;
            }
            let mut items = Vec::new();
            for (k, name) in &e.properties {
                if k.len() != 10
                    || !k
                        .get(..8)
                        .is_some_and(|v| v.eq_ignore_ascii_case("template"))
                    || !k.as_bytes()[8..].iter().all(u8::is_ascii_digit)
                    || name.is_empty()
                {
                    continue;
                }
                for (i, source) in scene.entities.iter().enumerate() {
                    if items.len() >= 64 || total >= 4096 {
                        break;
                    }
                    if !entity_targetname(source).eq_ignore_ascii_case(name)
                        || items.iter().any(|(n, _)| *n == i)
                    {
                        continue;
                    }
                    let class = source.property("classname").unwrap_or("");
                    if gear::can_collect(source)
                        || class.starts_with("prop_")
                        || crate::npc::is_npc_class(class)
                    {
                        items.push((i, source.clone()));
                        total += 1;
                    }
                }
            }
            if !items.is_empty() {
                self.templates.push(Template {
                    id,
                    origin: e.pos,
                    items,
                    keep: prop_flags(e) & 1 != 0,
                    emitted: false,
                });
            }
        }
        for template in &self.templates {
            if template.keep {
                continue;
            }
            for &(id, _) in &template.items {
                scene.entities[id].hidden = true;
                scene.entities[id].solid = false;
                self.killed.insert(id);
            }
        }
    }

    pub(super) fn emit_template(
        &mut self,
        scene: &mut Scene,
        id: usize,
        origin: Option<Vec3>,
        activator: Option<usize>,
    ) -> bool {
        let Some(t) = self.templates.iter_mut().find(|t| t.id == id) else {
            return false;
        };
        let offset = origin.map_or(Vec3::ZERO, |p| p - t.origin);
        let reuse = !t.keep && !t.emitted;
        t.emitted = true;
        let mut count = 0;
        for (source_id, source) in &t.items {
            let mut item = source.clone();
            item.pos += offset;
            let index = if reuse {
                let old = &mut scene.entities[*source_id];
                // Animation initialization may have created an instance-local mesh.
                item.mesh = old.mesh;
                *old = item;
                if let Some(p) = self.props.iter_mut().find(|p| p.entity == *source_id) {
                    p.previous_pos = old.pos;
                }
                self.killed.remove(source_id);
                *source_id
            } else {
                if self.spawned_count >= 1024 {
                    break;
                }
                self.spawned_count += 1;
                let index = scene.entities.len();
                self.io.push_entity_outputs(&item);
                if gear::can_collect(&item) {
                    self.pickups.push(index);
                }
                if let Some(mut body) = self.props.iter().find(|p| p.entity == *source_id).cloned()
                {
                    body.entity = index;
                    body.previous_pos = item.pos;
                    body.velocity_mps = Vec3::ZERO;
                    body.support = None;
                    self.props.push(body);
                }
                scene.entities.push(item);
                index
            };
            if crate::npc::is_npc_class(source.property("classname").unwrap_or("")) {
                self.npcs.register_spawned_npc(scene, index);
            }
            count += 1;
        }
        if count != 0 {
            self.io
                .fire_output(id, "OnEntitySpawned", activator, self.time, None);
        }
        count != 0
    }
}
