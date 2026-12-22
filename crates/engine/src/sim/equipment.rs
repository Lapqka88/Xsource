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
}

impl ViewState {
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
    pub(super) fn advance(&mut self, scene: &mut Scene, inventory: &Inventory, dt: f32) {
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
        if switched {
            self.raise = if dt == 0. { 0. } else { 1. };
            self.recoil = 0.;
        }
        self.raise = (self.raise - dt * 4.5).max(0.);
        self.recoil = if fired {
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
        if switched || self.player.is_none() {
            self.idle = find(&["ACT_VM_IDLE", "idle", "idle01", "idle1"]).unwrap_or(0);
            self.player = Some(AnimPlayer::new(self.idle, true));
            self.time_left = 0.;
        }
        let p = self.player.as_mut().unwrap();
        self.time_left = (self.time_left - dt).max(0.);
        let action = if fired {
            find(&["ACT_VM_PRIMARYATTACK", "fire", "shoot", "attack", "swing"])
                .map(|seq| (seq, 0.38))
        } else if reload {
            find(&["ACT_VM_RELOAD", "reload"]).map(|seq| (seq, 1.05))
        } else {
            None
        };
        if let Some((seq, length)) = action {
            p.set_sequence(seq, false, 0.035);
            p.time = 0.;
            p.finished = false;
            self.time_left = length;
        } else if p.finished || (self.time_left == 0. && p.sequence != self.idle) {
            p.set_sequence(self.idle, true, 0.09);
        }
        p.advance(dt, &rig);
        let pose = p.sample_bone_matrices(&rig);
        let m = Arc::make_mut(mesh);
        m.bounds = skin_mesh(&rig, &pose, &mut m.vertices);
        m.version = m.version.wrapping_add(1);
    }
}
impl Simulation {
    pub fn held_view(&self, camera: &Camera) -> Option<HeldView> {
        if self.in_cutscene_camera() || self.held_prop.is_some() || self.health <= 0. || self.noclip
        {
            return None;
        }
        let v = &self.equipment;
        let entity = v.entity?;
        let speed = (self.player_vel.truncate().length() / 240.).clamp(0., 1.);
        let sway = if self.grounded { speed } else { 0. };
        let offset = Vec3::new(
            -v.recoil * 1.4,
            (self.time * 8.).sin() * 0.20 * sway,
            (self.time * 16.).sin() * 0.13 * sway - v.raise * 6.,
        );
        let rot = rotation(Vec3::new(camera.pitch - v.recoil * 1.75, camera.yaw, 0.));
        // Use the authored local axes. Compensation keeps the item legible
        // across camera zoom settings without changing the player's aim.
        let scale = (camera.fov.to_radians() * 0.5).tan() / 0.47;
        let transform = Mat4::from_scale_rotation_translation(
            Vec3::new(1., scale, scale),
            rot,
            camera.pos + rot * offset,
        );
        Some(HeldView { entity, transform })
    }
}
