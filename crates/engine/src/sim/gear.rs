//! Portable, data-driven inventory. Inventory entries carry no scene indices.
use super::{Entity, PlayerInput, Scene, Simulation, Vec3, prop_f32, prop_i32, rotation};
use crate::{Kind, npc::Disposition};
use std::collections::BTreeMap;

#[derive(Clone, Debug)]
pub struct Weapon {
    pub class: String,
    pub slot: u8,
    pub clip: u16,
    pub capacity: u16,
    pub ammo: String,
    damage: f32,
    interval: f32,
    sound: String,
}
impl Weapon {
    fn from_entity(e: &Entity) -> Self {
        let class = e.property("classname").unwrap_or("").to_ascii_lowercase();
        let short = class.trim_start_matches("weapon_");
        let melee = matches!(
            short,
            "crowbar"
                | "stunstick"
                | "knife"
                | "melee"
                | "physcannon"
                | "superphyscannon"
                | "bugbait"
        );
        let ammo = match e
            .property("xsource_primary_ammo")
            .unwrap_or(short)
            .to_ascii_lowercase()
            .as_str()
        {
            "none" | "" => short.into(),
            s => s.into(),
        };
        let capacity = if melee {
            0
        } else {
            prop_i32(e, "xsource_clip_size", 12).clamp(1, 500) as u16
        };
        let slot = prop_i32(e, "xsource_bucket", if melee { 0 } else { 1 }).clamp(0, 8) as u8 + 1;
        let clip = prop_i32(e, "xsource_default_clip", i32::from(capacity))
            .clamp(1, 500)
            .min(i32::from(capacity)) as u16;
        let interval = prop_f32(
            e,
            "xsource_fire_rate",
            if melee {
                0.42
            } else if capacity >= 24 {
                0.12
            } else {
                0.24
            },
        )
        .clamp(0.06, 4.);
        let damage = prop_f32(
            e,
            "xsource_damage",
            if melee {
                35.
            } else if capacity <= 6 {
                55.
            } else {
                18.
            },
        )
        .clamp(1., 1000.);
        Self {
            class,
            slot,
            clip,
            capacity,
            ammo,
            interval,
            damage,
            sound: e.property("xsource_fire_sound").unwrap_or("").to_owned(),
        }
    }
    pub fn label(&self) -> String {
        self.class
            .trim_start_matches("weapon_")
            .replace('_', " ")
            .to_uppercase()
    }
}

#[derive(Clone, Debug, Default)]
pub struct Inventory {
    pub suit: bool,
    pub armor: f32,
    pub weapons: Vec<Weapon>,
    pub selected: usize,
    reserve: BTreeMap<String, u16>,
    cooldown: f32,
    reload: f32,
    pub flash: f32,
    pub(super) shot: u32,
    pub hit_feedback: f32,
    pub hurt_feedback: f32,
    pub attacker: Option<Vec3>,
}

impl Inventory {
    pub fn active(&self) -> Option<&Weapon> {
        self.weapons.get(self.selected)
    }
    pub fn reserve(&self) -> u16 {
        self.active()
            .and_then(|w| self.reserve.get(&w.ammo))
            .copied()
            .unwrap_or_default()
    }
    // The inventory starts a reload even if a level has no view model. When
    // an authored reload starts, let its final key govern the magazine too.
    pub(super) fn sync_reload(&mut self, seconds: f32) {
        if self.reloading() && (0.05..=60.).contains(&seconds) {
            self.reload = seconds;
        }
    }
    pub fn reloading(&self) -> bool {
        self.reload > 0.
    }
    pub(super) fn add_ammo(&mut self, kind: &str, count: u16) -> bool {
        let n = self.reserve.entry(kind.into()).or_default();
        let before = *n;
        *n = n.saturating_add(count).min(500);
        before != *n
    }
    pub(super) fn give(&mut self, e: &Entity, health: &mut f32) -> bool {
        let class = e.property("classname").unwrap_or("").to_ascii_lowercase();
        match class.as_str() {
            "item_suit" => {
                self.suit = true;
                true
            }
            "item_healthkit" | "item_healthvial" if *health < 100. => {
                let amount = if class == "item_healthkit" { 25. } else { 10. };
                *health = (*health + amount).min(100.);
                true
            }
            "item_battery" if self.armor < 100. => {
                self.armor = (self.armor + 15.).min(100.);
                true
            }
            "item_box_buckshot" => self.add_ammo("buckshot", 12),
            "item_rpg_round" => self.add_ammo("rpg_round", 1),
            "item_box_srounds" => self.add_ammo("pistol", 18),
            "item_box_mrounds" => self.add_ammo("smg1", 24),
            "item_box_lrounds" => self.add_ammo("ar2", 24),
            _ if class.starts_with("item_ammo_") && class != "item_ammo_crate" => {
                let short = class
                    .trim_start_matches("item_ammo_")
                    .trim_end_matches("_large");
                self.add_ammo(short, if class.ends_with("_large") { 40 } else { 16 })
            }
            _ if class.starts_with("weapon_") => {
                let w = Weapon::from_entity(e);
                if self.weapons.iter().any(|owned| owned.class == w.class) {
                    if w.capacity == 0 {
                        return true;
                    }
                    return self.add_ammo(&w.ammo, w.clip);
                }
                if self.weapons.len() >= 48 {
                    return false;
                }
                if w.capacity > 0 {
                    let extra = prop_i32(e, "ammo", i32::from(w.capacity)).clamp(0, 500) as u16;
                    self.add_ammo(&w.ammo, extra);
                }
                if self
                    .active()
                    .is_none_or(|a| a.capacity == 0 && w.capacity > 0)
                {
                    self.selected = self.weapons.len();
                    self.reload = 0.;
                }
                self.weapons.push(w);
                true
            }
            _ => false,
        }
    }
    pub(super) fn damage(&mut self, health: &mut f32, damage: f32) {
        if damage <= 0. || *health <= 0. {
            return;
        }
        self.attacker = None;
        let absorb = self.armor.min(damage * 0.65);
        self.armor -= absorb;
        *health = (*health - damage + absorb).max(0.);
        self.hurt_feedback = 0.24;
    }
    fn switch(&mut self, slot: u8, cycle: i8) {
        let len = self.weapons.len();
        if len == 0 {
            return;
        }
        let next = if slot > 0 {
            (1..=len)
                .map(|i| (i + self.selected) % len)
                .find(|&i| self.weapons[i].slot == slot)
                .unwrap_or(self.selected)
        } else {
            (self.selected as isize + cycle.signum() as isize).rem_euclid(len as isize) as usize
        };
        if next != self.selected {
            self.reload = 0.;
            self.selected = next;
        }
    }
    pub(super) fn fire_auxiliary(&mut self) -> bool {
        if self.cooldown > 0. || self.reloading() {
            return false;
        }
        self.cooldown = 0.82;
        self.shot = self.shot.wrapping_add(1);
        self.flash = 0.06;
        true
    }
    pub(super) fn advance(&mut self, input: PlayerInput, dt: f32) -> Option<(f32, f32, String)> {
        self.cooldown = (self.cooldown - dt).max(0.);
        self.flash = (self.flash - dt).max(0.);
        self.hit_feedback = (self.hit_feedback - dt).max(0.);
        self.hurt_feedback = (self.hurt_feedback - dt).max(0.);
        self.switch(input.slot, input.cycle);
        let w = self.weapons.get_mut(self.selected)?;
        let stock = self.reserve.entry(w.ammo.clone()).or_default();
        if self.reload > 0. {
            self.reload = (self.reload - dt).max(0.);
            if self.reload == 0. {
                let count = (w.capacity - w.clip).min(*stock);
                w.clip += count;
                *stock -= count;
            }
            return None;
        }
        if (input.reload || (w.clip == 0 && input.primary_action))
            && *stock > 0
            && w.clip < w.capacity
        {
            self.reload = 1.05;
            return None;
        }
        if !input.primary_action || self.cooldown > 0. {
            return None;
        }
        let reach = if w.capacity == 0 {
            94.
        } else {
            if w.clip == 0 {
                return None;
            }
            w.clip -= 1;
            self.flash = 0.06;
            8192.
        };
        self.cooldown = w.interval;
        self.shot = self.shot.wrapping_add(1);
        Some((w.damage, reach, w.sound.clone()))
    }
}

pub(super) fn can_collect(e: &Entity) -> bool {
    let class = e.property("classname").unwrap_or("");
    class.starts_with("weapon_")
        || class.starts_with("item_ammo_")
        || class.starts_with("item_box_")
        || matches!(
            class,
            "item_suit" | "item_battery" | "item_healthkit" | "item_healthvial" | "item_rpg_round"
        )
}

impl Simulation {
    pub(super) fn collect_items(&mut self, scene: &mut Scene) {
        if self.noclip || self.health <= 0. {
            return;
        }
        let mid = self.player_pos + Vec3::Z * (self.height() * 0.5);
        for &id in &self.pickups {
            let Some(e) = scene.entities.get(id) else {
                continue;
            };
            if e.hidden || self.killed.contains(&id) || e.pos.distance_squared(mid) > 144. * 144. {
                continue;
            }
            let b = scene.bounds(e);
            let closest = mid.clamp(b.min, b.max);
            let delta = mid - closest;
            if delta.truncate().length_squared() > 30. * 30.
                || delta.z.abs() > self.height() * 0.5 + 12.
            {
                continue;
            }
            if !self.collision.clear_path(scene, mid, closest, Some(id)) {
                continue;
            }
            if !self.inventory.give(e, &mut self.health) {
                continue;
            }
            self.io
                .fire_output(id, "OnPlayerTouch", None, self.time, None);
            self.io
                .fire_output(id, "OnPlayerPickup", None, self.time, None);
            self.io.fire_output(id, "OnPickedUp", None, self.time, None);
            self.killed.insert(id);
            scene.entities[id].hidden = true;
            scene.entities[id].solid = false;
        }
    }
    pub(super) fn update_weapon(&mut self, scene: &mut Scene, input: PlayerInput, dt: f32) {
        let Some((damage, reach, sound)) = self.inventory.advance(input, dt) else {
            return;
        };
        if !sound.is_empty() {
            self.play_sound_ref(scene, &sound, None, None, 0.65, 1., 600., false, None);
        }
        let eye = self.player_pos + Vec3::Z * self.eye_height;
        let dir = rotation(Vec3::new(self.pitch, self.yaw, 0.)) * Vec3::X;
        let Some(hit) = scene.trace(eye, dir, reach, |id, e| {
            !e.hidden
                && e.mesh.is_some()
                && e.kind != Kind::Trigger
                && (e.solid || (e.kind == Kind::Prop && self.npcs.agent(id).is_some()))
        }) else {
            return;
        };
        let id = hit.entity;
        if !self
            .collision
            .clear_path(scene, eye, eye + dir * hit.distance, Some(id))
        {
            return;
        }
        if let Some(agent) = self.npcs.agent_mut(id) {
            if agent.player_disposition == Disposition::Like || agent.scripting {
                return;
            }
            agent.player_disposition = Disposition::Hate;
            agent.health = (agent.health - damage).max(0.);
            self.inventory.hit_feedback = 0.14;
            self.io.fire_output(id, "OnDamaged", None, self.time, None);
            self.io
                .fire_output(id, "OnDamagedByPlayer", None, self.time, None);
            if agent.health <= 0. {
                self.io.fire_output(id, "OnDeath", None, self.time, None);
                self.killed.insert(id);
                scene.entities[id].hidden = true;
                scene.entities[id].solid = false;
            } else {
                self.apply_impulse_at(
                    id,
                    dir * (damage * 1.35).min(160.),
                    eye + dir * hit.distance,
                );
            }
            return;
        }
        self.damage_scenery(scene, id, damage);
        if let Some(body) = self.body_state(id) {
            let impulse =
                super::units::to_meters(dir * (damage * 90. / body.mass_kg.max(1.)).min(480.))
                    * body.mass_kg;
            self.apply_impulse_at(id, impulse, eye + dir * hit.distance);
        }
    }

    pub(super) fn damage_scenery(&mut self, scene: &mut Scene, id: usize, damage: f32) {
        if !damage.is_finite() || damage <= 0. || self.killed.contains(&id) {
            return;
        }
        if self.structures.is_member(id) {
            self.stress(id, damage);
            self.inventory.hit_feedback = 0.13;
            return;
        }
        let Some(e) = scene.entities.get(id) else {
            return;
        };
        let class = e.property("classname").unwrap_or("");
        let breakable = self
            .brushes
            .iter()
            .any(|b| b.entity == id && b.is_breakable && !b.broken);
        if breakable || (class.starts_with("prop_physics") && prop_f32(e, "health", 0.) > 0.) {
            let remaining = self
                .durability
                .entry(id)
                .or_insert_with(|| prop_f32(e, "health", 25.).max(1.));
            *remaining -= damage;
            self.inventory.hit_feedback = 0.13;
            self.io.fire_output(id, "OnDamaged", None, self.time, None);
            if *remaining <= 0. {
                self.apply_input_to_entity(scene, id, "Break", "", None);
            }
        } else if class == "func_button" && prop_f32(e, "health", 0.) > 0. {
            self.apply_input_to_entity(scene, id, "Press", "", None);
        }
    }
}
