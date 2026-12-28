//! View models are resolved in each level. Save and transfer only the inventory.
use super::{Inventory, Scene, Simulation};
use crate::{
    Camera, Mat4, Vec3,
    anim::{AnimPlayer, skin_mesh},
    rotation,
};
use std::{collections::HashMap, sync::Arc};

#[derive(Clone, Copy, Debug)]
pub struct HeldView {
    pub entity: usize,
    pub transform: Mat4,
}

#[derive(Clone, Debug, Default)]
pub(super) struct ViewState {
    models: HashMap<String, usize>,
    entity: Option<usize>,
    shot: u32,
    reloading: bool,
    player: Option<AnimPlayer>,
    idle: usize,
    time_left: f32,
    raise: f32,
    recoil: f32,
    kick: crate::Vec2,
    kick_velocity: crate::Vec2,
    walk_phase: f32,
    gait: f32,
    fists: bool,
    irons: Option<Vec3>,
    muzzle: Option<Vec3>,
}

impl ViewState {
    pub(super) fn motion(&mut self, shot: u32, strength: f32, speed: f32, dt: f32) {
        if shot != self.shot && strength > 0. {
            let horizontal = (shot as f32 * 2.39).sin();
            self.kick_velocity += crate::Vec2::new(-1., horizontal * 0.44) * strength * 14.;
        }
        self.kick_velocity -= self.kick * 175. * dt;
        self.kick_velocity *= (-17. * dt).exp();
        self.kick = (self.kick + self.kick_velocity * dt).clamp_length_max(8.);
        self.gait += (speed.clamp(0., 1.) - self.gait) * (1. - (-12. * dt).exp());
        self.walk_phase =
            (self.walk_phase + dt * (6. + speed.min(1.6) * 4.)).rem_euclid(std::f32::consts::TAU);
    }
    pub(super) fn move_camera(&self, cam: &mut Camera, aim: f32, amount: f32) {
        let gait = self.gait * amount * (1. - aim * 0.95);
        let side = self.walk_phase.sin() * gait;
        let rise = (2. * self.walk_phase).cos() * gait;
        cam.pos += cam.right() * (side * 0.68) + Vec3::Z * (rise * 0.76);
        cam.pitch = (cam.pitch + self.kick.x + rise * 0.13).clamp(-89.5, 89.5);
        cam.yaw += self.kick.y + side * 0.15;
    }
    pub(super) fn register(&mut self, scene: &mut Scene, id: usize) -> bool {
        let e = &scene.entities[id];
        let Some(class) = e
            .property("xsource_first_person")
            .filter(|s| s.starts_with("weapon_"))
        else {
            return false;
        };
        let Some(mesh) = e.mesh.filter(|&i| i >= 2 && i < scene.meshes.len()) else {
            return false;
        };
        if !e.hidden || e.solid || self.models.len() >= 48 {
            return false;
        }
        self.models.insert(class.to_lowercase(), id);
        if scene.meshes[mesh].skeleton.is_some()
            && scene
                .entities
                .iter()
                .any(|other| other.mesh == Some(mesh) && !other.hidden)
        {
            let new = scene.meshes.len();
            scene.meshes.push(Arc::clone(&scene.meshes[mesh]));
            scene.entities[id].mesh = Some(new);
        }
        true
    }
    pub(super) fn advance(
        &mut self,
        scene: &mut Scene,
        inventory: &Inventory,
        dt: f32,
        aimed: bool,
    ) {
        let active = inventory
            .active()
            .and_then(|w| self.models.get(&w.class).copied());
        let switched = active != self.entity;
        self.entity = active;
        let fired = self.shot != inventory.shot;
        self.shot = inventory.shot;
        let reload = inventory.reloading() && !self.reloading;
        self.reloading = inventory.reloading();
        let Some(id) = active else { return };
        let Some(mesh_id) = scene.entities.get(id).and_then(|e| e.mesh) else {
            return;
        };
        let iwp = scene.entities[id].property("xsource_iwp");
        if switched {
            self.irons = scene.entities[id]
                .property("xsource_irons")
                .and_then(super::parse_vec3)
                .filter(|v| v.abs().max_element() <= 24.);
            self.muzzle = (scene.entities[id].property("xsource_first_person")
                == Some("weapon_trainer"))
            .then(|| super::units::to_hammer(Vec3::new(0.682, -0.137, -0.086)));
            self.player = None;
            self.fists = scene.entities[id].property("xsource_fists").is_some();
            self.raise = if dt == 0. { 0. } else { 1. };
            self.recoil = 0.;
        }
        self.raise = (self.raise - dt * 4.5).max(0.);
        self.recoil = if fired && !matches!(iwp, Some("heal" | "use" | "pda")) {
            1.
        } else {
            (self.recoil - dt * 7.).max(0.)
        };
        let Some(mesh) = scene.meshes.get_mut(mesh_id) else {
            return;
        };
        let Some(rig) = mesh.skeleton.clone() else {
            return;
        };
        let find = |candidates: &[&str]| candidates.iter().find_map(|n| rig.find_sequence(n));
        let empty = inventory
            .active()
            .is_some_and(|w| w.clip == 0 && w.capacity > 0);
        let idle = || {
            find(&[
                if empty {
                    "base_idle_empty"
                } else {
                    "base_idle"
                },
                "idle",
            ])
        };
        if switched || self.player.is_none() {
            self.idle = find(&[
                "ACT_VM_IDLE",
                "idle",
                "idle01",
                "idle1",
                "ACT_VM_DRAW",
                "draw",
            ])
            .unwrap_or(0);
            if iwp.is_some() {
                self.idle = idle().unwrap_or(self.idle);
            }
            self.player = Some(AnimPlayer::new(self.idle, true));
            self.time_left = 0.;
        }
        let p = self.player.as_mut().unwrap();
        self.time_left = (self.time_left - dt).max(0.);
        if iwp.is_some() && (fired || reload || !self.reloading && self.time_left <= dt) {
            self.idle = idle().unwrap_or(self.idle);
            if !aimed && self.gait > 0.88 && !fired && !reload {
                self.idle = find(&["base_sprint", "sprint"]).unwrap_or(self.idle);
            }
        }
        let action = if iwp.is_some() && fired {
            let shot = match (aimed, empty) {
                (true, true) => "iron_fire_last",
                (true, false) => "iron_fire_1",
                (false, true) => "base_fire_last",
                _ => "base_fire_1",
            };
            find(&[shot, "base_fire_1", "light", "use", "aim_click"])
                .map(|seq| (seq, AnimPlayer::sequence_duration(&rig, seq).clamp(0.1, 5.)))
        } else if iwp.is_some() && reload {
            find(&[
                if empty {
                    "base_reloadempty"
                } else {
                    "base_reload"
                },
                "base_reload",
                "base_insert",
                "reload",
            ])
            .map(|seq| (seq, 1.05))
        } else if iwp.is_some() && switched {
            find(&["base_draw", "draw"])
                .map(|seq| (seq, AnimPlayer::sequence_duration(&rig, seq).clamp(0.1, 2.)))
        } else if fired {
            find(&[
                "ACT_VM_PRIMARYATTACK",
                "fire",
                "fire01",
                "fire1",
                "shoot1",
                "shoot01",
                "fire_1",
                "primary",
                "ACT_VM_HITCENTER",
                "shoot",
                "attack",
                "swing",
                "ACT_VM_SWINGMISS",
                "inject",
                "ACT_VM_THROW",
            ])
            .map(|seq| (seq, 0.38))
        } else if reload {
            find(&["ACT_VM_RELOAD", "reload"]).map(|seq| (seq, 1.05))
        } else {
            None
        };
        if let Some((seq, length)) = action {
            // A repeated shot restarts even if its predecessor has not ended.
            p.finished = true;
            p.set_sequence(seq, false, 0.035);
            let duration = AnimPlayer::sequence_duration(&rig, seq);
            p.rate = if duration > 0. && reload {
                (duration / length).clamp(0.1, 5.)
            } else {
                1.
            };
            p.time = 0.;
            p.finished = false;
            self.time_left = length;
        } else if p.finished || (self.time_left == 0. && p.sequence != self.idle) {
            p.set_sequence(self.idle, true, 0.09);
            p.rate = 1.;
        }
        p.advance(dt, &rig);
        if p.sequence == self.idle
            && p.looping
            && let Some(seq) = rig.sequences.get(self.idle)
            && matches!(
                seq.activity.as_str(),
                "ACT_VM_DRAW" | "ACT_VM_PRIMARYATTACK"
            )
        {
            p.time = if seq.activity == "ACT_VM_DRAW" {
                (AnimPlayer::sequence_duration(&rig, self.idle) - 0.02).max(0.)
            } else {
                0.
            };
        }
        let mut pose = p.sample_bone_matrices(&rig);
        if self.fists {
            let jab = (self.recoil * std::f32::consts::PI).sin();
            for (bone, mat) in rig.bones.iter().zip(&mut pose) {
                let side = if bone.name.contains("_L_") { 1. } else { -1. };
                let shift = if side < 0. { jab } else { 0. };
                let dir = Vec3::new(1., -side * 0.4, 0.22).normalize();
                let axis = Vec3::new(0., side * 0.65, -0.76).normalize();
                let turn = crate::Quat::from_rotation_arc(axis, dir);
                let wrist = Vec3::new(0.98, side * 22.68, -17.55);
                let dest = Vec3::new(
                    14. + shift * 8.,
                    side * (6. - shift * 4.),
                    -5.3 + shift * 3.,
                );
                *mat = Mat4::from_rotation_translation(turn, dest - turn * wrist) * *mat;
            }
        }
        self.muzzle = rig
            .attachments
            .iter()
            .find(|a| a.name.to_ascii_lowercase().contains("muzzle"))
            .and_then(|a| {
                pose.get(a.bone as usize)
                    .map(|m| (*m * a.bind_transform).transform_point3(Vec3::ZERO))
            })
            .filter(|p| p.is_finite() && p.x > 3.);
        let m = Arc::make_mut(mesh);
        m.bounds = skin_mesh(&rig, &pose, &mut m.vertices);
        m.version = m.version.wrapping_add(1);
    }
}
impl Simulation {
    /// A reassembled kit must not replay the last shot or refill the magazine.
    pub fn restore_equipped_inventory(&mut self, inventory: Inventory) {
        self.equipment.shot = inventory.shot;
        self.inventory = inventory;
    }
    pub fn optic_zoom(&self) -> Option<f32> {
        let t = self.trial.as_ref()?;
        (self.can_aim() && !self.third_person && t.magnification > 1.).then_some(t.magnification)
    }
    pub fn scope_active(&self) -> bool {
        self.aim_fraction > 0.81 && self.optic_zoom().is_some()
    }
    pub fn cycle_optic(&mut self) {
        if !self.can_aim() {
            return;
        }
        if let Some(t) = self.trial.as_mut() {
            let max = if t.optic > 1. { t.optic } else { 4. };
            t.magnification = if t.magnification < 1.1 {
                max.min(2.)
            } else if t.magnification >= max - 0.01 {
                0.
            } else {
                (2. * t.magnification).min(max)
            };
        }
    }
    pub fn can_aim(&self) -> bool {
        !self.field_tools
            && self.ordnance.selected.is_none()
            && self
                .trial
                .as_ref()
                .is_some_and(|t| t.kind == "gun" || t.kind == "bow")
    }
    pub fn muzzle(&self, camera: &Camera) -> Option<Vec3> {
        let view = self.held_view(camera)?;
        Some(
            view.transform
                .transform_point3(self.equipment.muzzle.unwrap_or(Vec3::new(31., -5.7, -4.2))),
        )
    }
    pub fn held_view(&self, camera: &Camera) -> Option<HeldView> {
        if self.field_tools
            || self.ordnance.selected.is_some()
            || self.third_person
            || self.in_cutscene_camera()
            || self.held_prop.is_some() && self.trial.as_ref().is_none_or(|t| t.kind != "gravity")
            || self.health <= 0.
            || self.noclip
        {
            return None;
        }
        let v = &self.equipment;
        let entity = v.entity?;
        let speed = v.gait * self.camera_motion;
        let aim = self.aim_fraction * self.aim_fraction * (3. - 2. * self.aim_fraction);
        let sway = if self.grounded {
            speed * (1. - 0.85 * aim)
        } else {
            0.
        };
        let offset = Vec3::new(
            -v.recoil * 1.4,
            v.walk_phase.sin() * 0.29 * sway,
            (v.walk_phase * 2.).cos() * 0.21 * sway - v.raise * 6.,
        );
        let rot = rotation(Vec3::new(camera.pitch - v.recoil * 1.75, camera.yaw, 0.));
        // Use the authored local axes. Compensation keeps the item legible
        // across camera zoom settings without changing the player's aim.
        let scale = (camera.fov.to_radians() * 0.5).tan()
            / if v.irons.is_some() {
                0.55 - 0.08 * aim
            } else {
                0.47
            };
        // Align the barrel in view space even with a non-default vertical FOV.
        let barrel = v.muzzle.unwrap_or(Vec3::new(25., -5., -4.));
        let sight = Vec3::new(
            -1.3,
            -barrel.y.clamp(-14., 14.),
            (-barrel.z
                - if self.trial.as_ref().is_some_and(|t| t.tool == "smg1") {
                    2.40
                } else {
                    2.25
                })
            .clamp(-9., 10.),
        );
        let offset = offset + aim * v.irons.unwrap_or(sight) * Vec3::new(1., scale, scale);
        let transform = Mat4::from_scale_rotation_translation(
            Vec3::new(1., scale, scale),
            rot,
            camera.pos + rot * offset,
        );
        Some(HeldView { entity, transform })
    }
}
