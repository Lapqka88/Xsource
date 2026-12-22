//! Generic perception and attack policy for actors marked hostile by a map.
use super::{
    Disposition, Entity, NpcAnimIntent, NpcState, NpcStepEffects, NpcWorld, Scene, Vec3, prop_f32,
    turn_toward_yaw,
};
use crate::rotation;

#[derive(Clone, Debug)]
pub(super) struct Combat {
    range: f32,
    damage: f32,
    interval: f32,
    sense_in: f32,
    visible: bool,
    alert: bool,
    memory: f32,
    aim_time: f32,
    last_known: Vec3,
}

impl Combat {
    pub(super) fn new(e: &Entity, class: &str, idx: usize) -> Self {
        let armed = e
            .property("additionalequipment")
            .is_some_and(|s| s.starts_with("weapon_") && !s.ends_with("stunstick"))
            || matches!(
                class,
                "npc_combine_s"
                    | "npc_turret_floor"
                    | "npc_turret_ceiling"
                    | "npc_combinegunship"
                    | "npc_strider"
                    | "npc_sniper"
            );
        let range =
            prop_f32(e, "xsource_attack_range", if armed { 900. } else { 66. }).clamp(16., 4096.);
        let ranged = range > 100.;
        Self {
            range,
            damage: prop_f32(e, "xsource_attack_damage", if ranged { 4. } else { 9. })
                .clamp(0., 1000.),
            interval: prop_f32(e, "xsource_attack_interval", if ranged { 1.1 } else { 1.4 })
                .clamp(0.2, 30.),
            sense_in: (idx % 13) as f32 / 130.,
            visible: false,
            alert: false,
            memory: 0.,
            aim_time: 0.,
            last_known: Vec3::ZERO,
        }
    }
    pub(super) fn reset(&mut self) {
        self.aim_time = 0.;
        self.visible = false;
        self.alert = false;
        self.memory = 0.;
    }
}

impl NpcWorld {
    /// Sight tests are staggered. A strike gets a fresh test even if a
    /// moving door closed during the wind-up or the player left the room.
    pub(super) fn tick_threat(
        &mut self,
        idx: usize,
        scene: &mut Scene,
        feet: Vec3,
        eye: Vec3,
        dt: f32,
        fx: &mut NpcStepEffects,
    ) -> bool {
        let a = &mut self.agents[idx];
        let id = a.entity;
        let e = &scene.entities[id];
        if a.player_disposition != Disposition::Hate
            || e.mesh.is_none()
            || a.health <= 0.
            || a.police_goal.is_some()
        {
            a.combat.reset();
            if a.chasing_player {
                a.chasing_player = false;
                a.set_state(NpcState::Idle);
            }
            return false;
        }
        let pos = e.pos;
        let origin = if a.flying || a.stationary {
            scene.bounds(e).center()
        } else {
            let height = (scene.bounds(e).max.z - pos.z).clamp(16., 88.);
            pos + Vec3::Z * (height * 0.76)
        };
        let target = feet.lerp(eye, 0.78);
        let dist = target.distance(origin);
        let c = &mut a.combat;
        let detection = (c.range * 1.4).clamp(600., 4096.);
        c.sense_in -= dt;
        if c.sense_in <= 0. {
            c.sense_in = 0.14;
            let facing = (rotation(e.angles) * Vec3::X).dot((target - origin).normalize_or_zero());
            let in_view = c.alert || dist <= 160. || facing > 0.15;
            c.visible = dist <= detection
                && in_view
                && self.collision.clear_path(scene, origin, target, Some(id));
            if c.visible {
                if !c.alert {
                    fx.io_events.push((id, "OnFoundEnemy".into(), None));
                }
                c.alert = true;
                c.last_known = feet;
                c.memory = 2.0;
            }
        }
        if !c.alert {
            return false;
        }
        c.memory -= dt;
        if c.memory <= 0. {
            fx.io_events.push((id, "OnLostEnemy".into(), None));
            c.reset();
            if a.chasing_player {
                a.set_state(NpcState::Idle);
            }
            a.chasing_player = false;
            return false;
        }
        if !c.visible || dist > c.range {
            c.aim_time = 0.;
            if !a.stationary && a.repath_timer <= 0. {
                let last = c.last_known;
                a.repath_timer = 0.5;
                a.chasing_player = true;
                self.command_move_to(scene, id, last, true);
            }
            return false;
        }
        if a.chasing_player {
            a.state = NpcState::Idle;
        }
        a.chasing_player = false;
        let body = &mut scene.entities[id];
        turn_toward_yaw(body, feet, 270. * dt);
        let direction = (feet - pos).truncate().normalize_or_zero();
        let forward = (rotation(body.angles) * Vec3::X)
            .truncate()
            .normalize_or_zero();
        let aimed = direction == glam::Vec2::ZERO || forward.dot(direction) > 0.8;
        if aimed && a.chase_attack_cooldown <= 0. {
            c.aim_time += dt;
        } else {
            c.aim_time = 0.;
        }
        let ranged = c.range > 100.;
        let delay = if ranged { 0.38 } else { 0.28 };
        if c.aim_time >= delay {
            c.aim_time = 0.;
            if self.collision.clear_path(scene, origin, target, Some(id)) {
                a.chase_attack_cooldown = c.interval;
                fx.player_damage += c.damage;
                fx.attack_origin = Some(origin);
                if !ranged {
                    fx.player_push += direction.extend(0.) * 90.;
                }
                fx.io_events.push((id, "OnAttack".into(), None));
            } else {
                c.visible = false;
            }
        }
        let striking = c.aim_time > delay * 0.5 || a.chase_attack_cooldown > c.interval - 0.18;
        a.desired_anim = if !striking {
            NpcAnimIntent::Alert
        } else if ranged {
            NpcAnimIntent::Shoot
        } else {
            NpcAnimIntent::Strike
        };
        fx.anim_requests.push((id, a.desired_anim));
        true
    }
}
