use super::{SEGMENTS, link, retarget};
use crate::{
    Quat, Scene, Vec3,
    sim::{
        Simulation,
        units::{to_hammer, to_meters},
    },
};

// W-models may be authored along either horizontal axis. Use the same
// animation as mesh import to locate the muzzle in rendered model space.
#[derive(Clone, Debug)]
struct Carry {
    grip: Vec3,
    yaw: f32,
    reach: f32,
}
impl Carry {
    fn for_mesh(mesh: Option<&crate::Mesh>) -> Self {
        let fallback = Self {
            grip: Vec3::ZERO,
            yaw: 0.,
            reach: 0.185,
        };
        let Some(m) = mesh else { return fallback };
        let Some(rig) = &m.skeleton else {
            return fallback;
        };
        let Some(a) = rig
            .attachments
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case("muzzle"))
        else {
            return fallback;
        };
        let pose = crate::anim::AnimPlayer::new(0, false).sample_bone_matrices(rig);
        let Some(bone) = pose.get(a.bone as usize) else {
            return fallback;
        };
        let muzzle = (*bone * a.bind_transform).w_axis.truncate();
        let span = m.bounds.max - m.bounds.min;
        let axis = usize::from(span.y > span.x);
        let length = span[axis];
        if !muzzle.is_finite() || !(6.0..=105.).contains(&length) {
            return fallback;
        }
        let center = (m.bounds.min + m.bounds.max) * 0.5;
        let mut forward = Vec3::ZERO;
        forward[axis] = (muzzle[axis] - center[axis]).signum();
        let yaw = -forward.y.atan2(forward.x).to_degrees();
        let grip = center - forward * (length * 0.19) - Vec3::Z * (span.z * 0.21);
        Self {
            grip,
            yaw,
            reach: to_meters(length * 0.30).clamp(0.078, 0.205),
        }
    }
}
// A local player drives a separate visible suit. Never create a second collider for it.
#[derive(Clone, Debug)]
pub(in crate::sim) struct Avatar {
    pub id: usize,
    rig: retarget::Rig,
    cycle: f32,
    weapon: Option<usize>,
    carry: Carry,
    crouch: f32,
}
impl Avatar {
    pub(in crate::sim) fn new(scene: &Scene) -> Option<Self> {
        let id = scene
            .entities
            .iter()
            .position(|e| e.property("xsource_avatar") == Some("1") && !e.solid)?;
        let mesh = scene.meshes.get(scene.entities[id].mesh?)?;
        let rig = retarget::Rig::bind(mesh.skeleton.as_ref()?)?;
        let weapon = scene
            .entities
            .iter()
            .position(|e| e.property("xsource_carried") == Some("1"));
        let carry = Carry::for_mesh(
            weapon
                .and_then(|i| scene.entities[i].mesh)
                .and_then(|i| scene.meshes.get(i))
                .map(AsRef::as_ref),
        );
        Some(Self {
            id,
            carry,
            crouch: 0.,
            rig,
            cycle: 0.,
            weapon,
        })
    }
}
impl Simulation {
    pub fn set_third_person(&mut self, scene: &mut Scene, enabled: bool) {
        self.third_person = enabled && self.avatar.is_some() && !self.piloting();
        self.update_avatar(scene, 0.);
    }
    pub(in crate::sim) fn update_avatar(&mut self, scene: &mut Scene, dt: f32) {
        let Some(a) = self.avatar.as_mut() else {
            return;
        };
        if let Some(i) = a.weapon {
            scene.entities[i].hidden = !self.third_person;
        }
        let Some(e) = scene.entities.get_mut(a.id) else {
            return;
        };
        e.hidden = !self.third_person;
        if e.hidden {
            return;
        }
        e.pos = self.player_pos;
        e.angles.y = self.yaw;
        let Some(mesh) = e.mesh.and_then(|m| scene.meshes.get_mut(m)) else {
            return;
        };
        let Some(sk) = mesh.skeleton.clone() else {
            return;
        };
        let speed = to_meters(self.player_vel.truncate().length());
        let amount = (speed / 1.6).clamp(0., 1.);
        let target = if self.crouching { 0.8 } else { 0. };
        a.crouch += (target - a.crouch) * (1. - (-16. * dt).exp());
        let squat = a.crouch;
        a.cycle = (a.cycle + dt * (4.8 + speed * 1.35) * amount) % std::f32::consts::TAU;
        let sway = a.cycle.sin() * amount;
        let mut parts = [crate::Mat4::IDENTITY; SEGMENTS];
        for i in 0..SEGMENTS {
            let l = link(i);
            let side = if i < 9 { 1. } else { -1. };
            let knee = 0.11 + 0.74 * amount * (a.cycle.cos() * side).max(0.) + squat;
            let hip = -0.08 - side * sway * 0.46 - 0.52 * squat;
            let armed = a.weapon.is_some();
            let pitch = self.pitch.to_radians().clamp(-0.74, 0.82) - self.inventory.flash * 1.35;
            let angle = match i {
                3 if armed => -1.08 + pitch * 0.56,
                9 if armed => -0.64 + pitch * 0.48,
                4 | 10 if armed => -1.97 + pitch,
                5 | 11 if armed => -1.64 + pitch,
                1 => 0.05 + amount * 0.08 + 0.25 * squat,
                2 => self.pitch.to_radians().clamp(-0.55, 0.65),
                3 | 9 => -0.55 + side * 0.24 + 0.15 * sway * side,
                4 | 10 => -1.6 + side * 0.26,
                5 | 11 => -1.42,
                6 | 12 => hip,
                7 | 13 => hip + knee,
                8 | 14 => hip * 0.32,
                _ => 0.,
            };
            let rot = Quat::from_rotation_y(angle);
            let center = if i == 0 {
                l.center - Vec3::Z * (0.012 * sway.abs() + squat * 0.17)
            } else {
                parts[l.parent].transform_point3(to_hammer(l.pivot - link(l.parent).center))
                    * crate::sim::units::METERS_PER_HU
                    + rot * (l.center - l.pivot)
            };
            parts[i] = crate::Mat4::from_rotation_translation(rot, to_hammer(center));
        }
        let pitch = self.pitch.to_radians().clamp(-0.74, 0.82) - self.inventory.flash * 1.35;
        if a.weapon.is_some() {
            super::walker::grip_with_offset(
                &mut parts,
                1.,
                pitch,
                -Vec3::Z * squat * 0.17,
                a.carry.reach,
            );
        }
        let mut pose = vec![crate::Mat4::IDENTITY; sk.bones.len()];
        a.rig.apply(&sk, &mut pose, &parts);
        if let Some(i) = a.weapon {
            let gun = &mut scene.entities[i];
            let wrist = self.player_pos
                + Quat::from_rotation_z(self.yaw.to_radians()) * a.rig.palm(&pose, 11);
            let rotation = crate::rotation(Vec3::new(pitch.to_degrees(), self.yaw, 0.))
                * Quat::from_rotation_z(a.carry.yaw.to_radians());
            let (yaw, pitch, roll) = rotation.to_euler(glam::EulerRot::ZYX);
            gun.angles = Vec3::new(pitch.to_degrees(), yaw.to_degrees(), roll.to_degrees());
            gun.pos = wrist - rotation * a.carry.grip;
        }
        let mesh = std::sync::Arc::make_mut(mesh);
        mesh.bounds = crate::anim::skin_mesh(&sk, &pose, &mut mesh.vertices);
        mesh.version = mesh.version.wrapping_add(1);
    }
}
