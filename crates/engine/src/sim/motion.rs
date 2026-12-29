//! Active articulated bodies. The scene stores ordinary physics props with group
//! and segment IDs. Joints and feedback state belong to each Simulation.
mod actor;
mod avatar;
pub(super) use avatar::Avatar;
mod control;
mod gait;
mod retarget;
pub(super) use retarget::part as bone_part;
mod walker;
pub(super) use walker::{candidates, spawn_walkers};
pub use walker::{model_room, walk_scene};
mod interaction;
mod muscles;
mod visual;

use super::{ColliderKind, PropBody, Simulation, units::to_hammer};
use crate::{Entity, Kind, Quat, Scene, Vec3};
use rapier3d::prelude::*;
use std::collections::BTreeMap;

pub const SEGMENTS: usize = 15;
pub const PELVIS: usize = 0;
pub const CHEST: usize = 1;
pub const HEAD: usize = 2;
pub const FEET: [usize; 2] = [8, 14];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    Balancing,
    Walking,
    Staggering,
    Bracing,
    Fallen,
    Recovering,
}

#[derive(Clone, Copy, Debug)]
pub struct MotionState {
    /// Pelvis, chest, head, then left and right upper arm, forearm, hand, thigh, shin, foot.
    /// For a skinned character all slots identify the same scene entity.
    pub entities: [usize; SEGMENTS],
    pub npc: Option<usize>,
    /// Confirmed footfalls, excluding the initial stance.
    pub steps: u32,
    pub feet_m: [Vec3; 2],
    pub running: bool,
    pub paused: bool,
    pub phase: Phase,
    pub phase_seconds: f32,
    pub center_m: Vec3,
    pub velocity_mps: Vec3,
    pub supported_feet: [bool; 2],
}

#[derive(Clone, Debug)]
pub(super) struct Controller {
    entities: [usize; SEGMENTS],
    handles: [RigidBodyHandle; SEGMENTS],
    joints: [ImpulseJointHandle; SEGMENTS - 1],
    facing: Quat,
    phase: Phase,
    elapsed: f32,
    settled: f32,
    unsupported: f32,
    impact: Vec3,
    direction: Vec3,
    step: Vec3,
    lead: usize,
    origin: Vec3,
    walker: Option<Box<walker::Walker>>,
}

impl Simulation {
    pub fn motion_states(&self) -> impl Iterator<Item = MotionState> + '_ {
        self.motions
            .iter()
            .filter_map(|actor| actor.state(&self.rigids.world))
    }
}

/// Playable firefight without external models or scripts.
pub fn duel_scene() -> Scene {
    let mut s = walk_scene();
    s.name = "Вектор 02 • Дуэль".into();
    let gun = actor::trainer(&mut s, false);
    actor::trainer(&mut s, true);
    let start = s.spawn().unwrap().pos;
    let npc = s
        .entities
        .iter_mut()
        .find(|e| e.property("xsource_walk_route").is_some())
        .unwrap();
    npc.angles.y = (start - npc.pos).truncate().to_angle().to_degrees();
    npc.properties.extend([
        ("xsource_raider".into(), "1".into()),
        ("xsource_rifle".into(), gun.to_string()),
    ]);
    let target = npc.pos + Vec3::Z * to_hammer(1.34);
    let spawn = s
        .entities
        .iter_mut()
        .find(|e| e.kind == Kind::Spawn)
        .unwrap();
    spawn.properties.extend([
        ("xsource_trial".into(), "gun".into()),
        ("automatic".into(), "true".into()),
    ]);
    let mut cam = s.camera;
    cam.pos = start + Vec3::Z * super::STAND_EYE;
    cam.look_at(target);
    spawn.angles = Vec3::new(cam.pitch, cam.yaw, 0.);
    let mut weapon = Entity::new("ТК-4", Kind::Point, Vec3::ZERO);
    weapon.hidden = true;
    weapon.properties = vec![
        ("classname".into(), "weapon_trainer".into()),
        ("xsource_equipped".into(), "1".into()),
        ("xsource_clip_size".into(), "24".into()),
        ("xsource_fire_rate".into(), "0.12".into()),
        ("ammo".into(), "120".into()),
    ];
    s.entities.push(weapon);
    s
}

pub fn test_scene() -> Scene {
    let mut scene = visual::stage(false);
    if let Some(spawn) = scene.entities.iter_mut().find(|e| e.kind == Kind::Spawn) {
        spawn
            .properties
            .push(("xsource_motion_lab".into(), "1".into()));
    }
    add_humanoid(&mut scene, Vec3::ZERO, 0.).expect("fixed test rig");
    scene
}

pub fn is_lab(scene: &Scene) -> bool {
    scene
        .entities
        .iter()
        .any(|e| e.kind == Kind::Spawn && e.property("xsource_motion_lab") == Some("1"))
}

/// Adds a standing 1.82 m human. Positions are metres, yaw is in Hammer degrees.
/// The returned IDs index the same entities used by Simulation::apply_impulse.
pub fn add_humanoid(
    scene: &mut Scene,
    feet_m: Vec3,
    yaw_deg: f32,
) -> Result<[usize; SEGMENTS], &'static str> {
    if !feet_m.is_finite() || feet_m.abs().max_element() > 9000. || !yaw_deg.is_finite() {
        return Err("Недопустимое положение манекена");
    }
    let facing = Quat::from_rotation_z(yaw_deg.to_radians());
    let id = scene
        .entities
        .iter()
        .filter_map(group)
        .max()
        .unwrap_or(0)
        .checked_add(1)
        .ok_or("Исчерпаны номера манекенов")?
        .to_string();
    Ok(std::array::from_fn(|i| {
        let link = link(i);
        let mut entity = visual::segment(scene, i, link.size);
        entity.kind = Kind::Prop;
        entity.solid = true;
        entity.pos = to_hammer(feet_m + facing * link.center);
        entity.angles.y = yaw_deg;
        entity.properties.extend([
            ("classname".into(), "prop_physics".into()),
            ("xsource_motion".into(), id.clone()),
            ("xsource_segment".into(), i.to_string()),
            ("xsource_collider".into(), "active_segment".into()),
            (
                "xsource_material".into(),
                if FEET.contains(&i) {
                    "leather"
                } else {
                    "cotton"
                }
                .into(),
            ),
            ("xsource_grab_kg".into(), "0".into()),
            ("massoverride".into(), link.mass.to_string()),
        ]);
        scene.entities.push(entity);
        scene.entities.len() - 1
    }))
}

struct Link {
    center: Vec3,
    size: Vec3,
    mass: f32,
    parent: usize,
    pivot: Vec3,
    /// Relative joint angle bounds (radians). Zero extent locks the axis.
    limits: [[f32; 2]; 3],
    torque: f32,
}

fn link(i: usize) -> Link {
    let side = if i < 9 { 1. } else { -1. };
    let arm = side * 0.265;
    let leg = side * 0.116;
    let pair = |a: f32| [-a, a];
    let (center, size, mass, parent, pivot, limits, torque) = match i {
        0 => (
            [0., 0., 0.945],
            [0.25, 0.33, 0.22],
            11.,
            0,
            [0.; 3],
            [[0.; 2]; 3],
            0.,
        ),
        1 => (
            [0., 0., 1.285],
            [0.25, 0.405, 0.49],
            25.,
            0,
            [0., 0., 1.058],
            [pair(0.52), [-0.48, 0.86], pair(0.65)],
            180.,
        ),
        2 => (
            [0., 0., 1.683],
            [0.22, 0.194, 0.265],
            5.,
            1,
            [0., 0., 1.542],
            [pair(0.52), [-0.62, 0.85], pair(1.15)],
            32.,
        ),
        3 | 9 => (
            [0., arm, 1.32],
            [0.103, 0.105, 0.30],
            2.2,
            1,
            [0., arm, 1.47],
            [
                if side > 0. {
                    [-0.32, 2.2]
                } else {
                    [-2.2, 0.32]
                },
                [-2.55, 0.98],
                pair(1.3),
            ],
            67.,
        ),
        4 | 10 => (
            [0., arm, 1.045],
            [0.09, 0.086, 0.25],
            1.35,
            i - 1,
            [0., arm, 1.17],
            [pair(0.), [-2.45, 0.025], pair(0.)],
            38.,
        ),
        5 | 11 => (
            [0., arm, 0.84],
            [0.095, 0.066, 0.16],
            0.52,
            i - 1,
            [0., arm, 0.92],
            [pair(0.46), pair(0.78), pair(0.38)],
            9.,
        ),
        6 | 12 => (
            [0., leg, 0.709],
            [0.154, 0.146, 0.41],
            7.7,
            0,
            [0., leg, 0.914],
            [pair(0.83), [-2.05, 0.64], pair(0.75)],
            175.,
        ),
        7 | 13 => (
            [0., leg, 0.304],
            [0.118, 0.112, 0.40],
            3.8,
            i - 1,
            [0., leg, 0.504],
            [pair(0.), [-0.025, 2.53], pair(0.)],
            145.,
        ),
        8 | 14 => (
            [0.052, leg, 0.052],
            [0.27, 0.123, 0.104],
            1.2,
            i - 1,
            [0., leg, 0.104],
            [pair(0.36), [-0.78, 0.55], pair(0.32)],
            102.,
        ),
        _ => unreachable!(),
    };
    Link {
        center: center.into(),
        size: size.into(),
        parent,
        pivot: pivot.into(),
        mass,
        limits,
        torque,
    }
}

fn group(e: &Entity) -> Option<u32> {
    e.property("xsource_motion")?.parse().ok()
}
fn segment(e: &Entity) -> Option<usize> {
    e.property("xsource_segment")?
        .parse()
        .ok()
        .filter(|&i| i < SEGMENTS)
}

pub(super) fn shape(e: &Entity) -> Option<(SharedShape, ColliderKind)> {
    group(e)?;
    Some(segment_shape(segment(e)?))
}

fn segment_shape(i: usize) -> (SharedShape, ColliderKind) {
    let half = link(i).size * 0.5;
    if matches!(i, 0 | 1 | 8 | 14) {
        let radius = if FEET.contains(&i) { 0.012 } else { 0.047 };
        let h = half - Vec3::splat(radius);
        (
            SharedShape::round_cuboid(h.x, h.y, h.z, radius),
            ColliderKind::Convex,
        )
    } else {
        let r = half.x.min(half.y);
        (SharedShape::capsule_z(half.z - r, r), ColliderKind::Capsule)
    }
}

const AXES: [JointAxis; 3] = [JointAxis::AngX, JointAxis::AngY, JointAxis::AngZ];

pub(super) fn bind(scene: &Scene, props: &[PropBody], world: &mut PhysicsWorld) -> Vec<Controller> {
    let mut groups = BTreeMap::new();
    for p in props {
        let e = &scene.entities[p.entity];
        let Some(id) = group(e) else { continue };
        let Some(slots) = groups.entry(id).or_insert(Some([None; SEGMENTS])) else {
            continue;
        };
        let Some(i) = segment(e) else {
            groups.insert(id, None);
            continue;
        };
        if slots[i].is_some()
            || !world.bodies[p.handle].is_dynamic()
            || e.scale != Vec3::ONE
            || e.property("xsource_collider") != Some("active_segment")
            || (p.mass_kg - link(i).mass).abs() > 0.01
        {
            groups.insert(id, None);
            continue;
        }
        slots[i] = Some(p);
    }
    groups
        .into_values()
        .flatten()
        .filter_map(|slots| {
            if slots.iter().any(Option::is_none) {
                return None;
            }
            let parts = slots.map(Option::unwrap);
            let handles = parts.map(|p| p.handle);
            let entities = parts.map(|p| p.entity);
            let facing = Quat::from_rotation_z(scene.entities[entities[0]].angles.y.to_radians());
            let origin = world.bodies[handles[0]].translation() - facing * link(0).center;
            // Never pull unrelated props together when a scene was edited or partially loaded.
            for (i, h) in handles.iter().enumerate().skip(1) {
                let spec = link(i);
                let a = world.bodies[handles[spec.parent]].position()
                    * (spec.pivot - link(spec.parent).center);
                let b = world.bodies[*h].position() * (spec.pivot - spec.center);
                if !a.is_finite() || !b.is_finite() || a.distance(b) > 0.035 {
                    return None;
                }
            }
            Some(Controller::assemble(
                world, handles, entities, facing, origin,
            ))
        })
        .collect()
}

impl Controller {
    fn assemble(
        world: &mut PhysicsWorld,
        handles: [RigidBodyHandle; SEGMENTS],
        entities: [usize; SEGMENTS],
        facing: Quat,
        origin: Vec3,
    ) -> Self {
        for h in handles {
            world.bodies[h].set_additional_solver_iterations(6);
        }
        let joints = std::array::from_fn(|j| {
            let i = j + 1;
            let spec = link(i);
            let mut mask = JointAxesMask::LOCKED_SPHERICAL_AXES;
            for (bounds, axis) in spec.limits.iter().zip([
                JointAxesMask::ANG_X,
                JointAxesMask::ANG_Y,
                JointAxesMask::ANG_Z,
            ]) {
                if bounds[0] == bounds[1] {
                    mask |= axis;
                }
            }
            let mut joint = GenericJointBuilder::new(mask)
                .local_anchor1(spec.pivot - link(spec.parent).center)
                .local_anchor2(spec.pivot - spec.center)
                .contacts_enabled(false);
            for (bounds, axis) in spec.limits.into_iter().zip(AXES) {
                if bounds[0] != bounds[1] {
                    joint = joint.limits(axis, bounds);
                }
            }
            world
                .impulse_joints
                .insert(handles[spec.parent], handles[i], joint, true)
        });
        Self {
            walker: None,
            entities,
            handles,
            joints,
            facing,
            origin,
            phase: Phase::Balancing,
            elapsed: 0.,
            settled: 0.,
            unsupported: 0.,
            direction: Vec3::ZERO,
            impact: Vec3::ZERO,
            lead: 0,
            step: Vec3::ZERO,
        }
    }
}
