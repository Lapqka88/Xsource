//! Adapter between navigation intent, solver bodies and the existing skin palette.
use super::{
    CHEST, Controller, FEET, Phase, SEGMENTS, actor, gait::Gait, link, retarget::Rig,
    segment_shape, visual,
};
use crate::{
    Entity, Kind, Mat4, Quat, Scene, Vec3,
    anim::SkeletonData,
    io::prop_bool,
    npc::{NpcState, NpcWorld},
    sim::{
        STAND_EYE, Simulation,
        units::{to_hammer, to_meters},
    },
};
use rapier3d::prelude::*;
use std::collections::BTreeMap;

#[derive(Clone, Debug)]
pub(super) struct Walker {
    rig: Rig,
    pub(super) gait: Gait,
    saved: Vec3,
    suspended: bool,
    clips: bool,
    has_clips: bool,
    route: Option<usize>,
    pub(super) paused: bool,
    pub(super) run: bool,
    pub(super) attention: f32,
    home: Vec3,
    pub(super) aim: f32,
    pitch: f32,
    pub(super) down: bool,
}

fn grip_target(pitch: f32) -> Vec3 {
    Vec3::new(0., -0.113, 1.46) + Quat::from_rotation_y(pitch) * Vec3::new(0.31, 0., -0.08)
}

// Solve the hand contacts after the physical shoulder pose. The two
// segments keep their lengths, even at the edge of the reachable volume.
pub(super) fn grip_pose(parts: &mut [Mat4; SEGMENTS], blend: f32, pitch: f32) {
    grip_with_offset(parts, blend, pitch, Vec3::ZERO, 0.185);
}
pub(super) fn grip_with_offset(
    parts: &mut [Mat4; SEGMENTS],
    blend: f32,
    pitch: f32,
    offset: Vec3,
    reach: f32,
) {
    if blend < 0.001 {
        return;
    }
    let aim = Quat::from_rotation_y(pitch);
    for (upper, side) in [(3, 1.), (9, -1.)] {
        let start = to_meters(
            parts[CHEST].transform_point3(to_hammer(link(upper).pivot - link(CHEST).center)),
        );
        let hand = grip_target(pitch)
            + offset
            + if upper == 3 {
                aim * Vec3::new(reach, 0.063, 0.015)
            } else {
                Vec3::ZERO
            };
        let wrist = hand - aim * Vec3::X * 0.075;
        let delta = wrist - start;
        let length = delta.length().clamp(0.055, 0.549);
        let dir = delta.try_normalize().unwrap_or(Vec3::X);
        let pole = Vec3::new(0., side * 0.58, -1.);
        let bend = (pole - dir * dir.dot(pole))
            .try_normalize()
            .unwrap_or_else(|| dir.any_orthonormal_vector());
        let x = (0.30 * 0.30 - 0.25 * 0.25 + length * length) / (2. * length);
        let elbow = start + dir * x + bend * (0.30 * 0.30 - x * x).max(0.).sqrt();
        let mut joint = start;
        for (i, d) in [
            (upper, elbow - start),
            (upper + 1, start + dir * length - elbow),
            (upper + 2, aim * Vec3::X),
        ] {
            let orig = Quat::from_mat4(&parts[i]);
            let rot = orig.slerp(Quat::from_rotation_arc(Vec3::NEG_Z, d.normalize()), blend);
            let l = link(i);
            let pos = joint + rot * (l.center - l.pivot);
            parts[i] = Mat4::from_rotation_translation(rot, to_hammer(pos));
            joint += rot * Vec3::NEG_Z * l.size.z;
        }
    }
}

const ROUTE: [Vec3; 4] = [
    Vec3::new(2.15, -0.5, 0.),
    Vec3::new(2.15, 1.3, 0.),
    Vec3::new(-2.15, 1.3, 0.),
    Vec3::new(-2.15, -0.5, 0.),
];

/// One skinned NPC and a repeating navigation route. No walk cycle on disk.
pub fn walk_scene() -> Scene {
    let mut scene = visual::stage(true);
    scene.name = "Испытательный зал 02 • Походка".into();
    let id = actor::spawn(&mut scene, ROUTE[3], 0.);
    scene.entities[id]
        .properties
        .push(("xsource_walk_route".into(), "1".into()));
    let spawn = scene
        .entities
        .iter_mut()
        .find(|e| e.kind == Kind::Spawn)
        .unwrap();
    spawn
        .properties
        .push(("xsource_motion_lab".into(), "1".into()));
    spawn.pos = to_hammer(Vec3::new(0.35, -4.65, 0.03));
    let mut cam = scene.camera;
    cam.pos = spawn.pos + Vec3::Z * STAND_EYE;
    cam.look_at(to_hammer(Vec3::new(-0.28, -0.5, 1.26)));
    spawn.angles = Vec3::new(cam.pitch, cam.yaw, 0.);
    scene.camera.pos = to_hammer(Vec3::new(0.75, -5.75, 1.28));
    scene.camera.look_at(to_hammer(Vec3::new(0., 0., 0.93)));
    scene.camera.fov = 33.;
    scene
}

/// Put only the selected MDL mesh and its materials in the lab. Map entities,
/// scripts, sounds and game logic never follow the model into this room.
/// Without a suitable humanoid skeleton this is a fitted inspection view.
pub fn model_room(mut source: Scene, inspect: bool) -> anyhow::Result<Scene> {
    use anyhow::{Context, ensure};
    let slot = source
        .entities
        .first()
        .and_then(|e| e.mesh)
        .context("Не найдена модель")?;
    ensure!(slot < source.meshes.len(), "Неверный индекс модели");
    let mut model = source.meshes.swap_remove(slot);
    ensure!(
        !model.vertices.is_empty() && !model.indices.is_empty(),
        "В этой модели нет видимой геометрии"
    );
    let active = !inspect
        && model
            .skeleton
            .as_ref()
            .is_some_and(|s| s.vertices.len() == model.vertices.len() && Rig::bind(s).is_some());
    let mut room = walk_scene();
    let id = room
        .entities
        .iter()
        .position(|e| e.property("xsource_walk_route").is_some())
        .unwrap();
    let mesh = room.entities[id].mesh.unwrap();
    let base = u32::try_from(room.materials.len())?;
    for v in &mut std::sync::Arc::make_mut(&mut model).vertices {
        ensure!(
            (v.material as usize) < source.materials.len(),
            "Неверный материал модели"
        );
        v.material = v
            .material
            .checked_add(base)
            .context("Слишком много материалов")?;
    }
    room.materials.append(&mut source.materials);
    let bounds = model.bounds;
    room.meshes[mesh] = model;
    let actor = &mut room.entities[id];
    actor.name = source.name.clone();
    room.name = format!("Зал 02 • {}", source.name);
    if active {
        actor.properties.retain(|(k, _)| k != "displayname");
    } else {
        actor.properties = vec![("DefaultAnim".into(), "idle".into())];
        actor.angles.y = -90.;
        let size = bounds.size().max_element();
        ensure!(size.is_finite() && size > 0.001, "Пустые габариты модели");
        let scale = to_hammer(2.15) / size;
        actor.scale = Vec3::splat(scale);
        actor.pos = -(Quat::from_rotation_z(-std::f32::consts::FRAC_PI_2)
            * bounds.center().with_z(bounds.min.z))
            * scale;
        let spawn = room
            .entities
            .iter_mut()
            .find(|e| e.kind == Kind::Spawn)
            .unwrap();
        spawn.pos = to_hammer(Vec3::new(0., -3.55, 0.03));
        let mut cam = room.camera;
        cam.pos = spawn.pos + Vec3::Z * STAND_EYE;
        cam.look_at(Vec3::Z * (bounds.size().z * 0.5 * scale).max(to_hammer(0.25)));
        spawn.angles = Vec3::new(cam.pitch, cam.yaw, 0.);
    }
    room.validate()?;
    Ok(room)
}

pub(in crate::sim) fn candidates(scene: &Scene, npcs: &NpcWorld) -> BTreeMap<usize, Rig> {
    npcs.agents
        .iter()
        .filter_map(|a| {
            let e = scene.entities.get(a.entity)?;
            if a.stationary
                || a.flying
                || !prop_bool(e, "xsource_active_ragdoll", true)
                || e.scale != Vec3::ONE
                || e.angles.x.abs() > 1.
                || e.angles.z.abs() > 1.
                || !e.pos.is_finite()
                || !e.angles.is_finite()
                || e.pos.abs().max_element() > to_hammer(9000.)
                || super::super::materials::is_body(e)
            {
                return None;
            }
            let mesh = scene.meshes.get(e.mesh?)?;
            let skeleton = mesh.skeleton.as_ref()?;
            if skeleton.vertices.len() != mesh.vertices.len() {
                return None;
            }
            Some((a.entity, Rig::bind(skeleton)?))
        })
        .collect()
}

pub(in crate::sim) fn spawn_walkers(
    scene: &Scene,
    rigs: BTreeMap<usize, Rig>,
    controllers: &mut Vec<Controller>,
    world: &mut PhysicsWorld,
) {
    for (id, rig) in rigs {
        let e = &scene.entities[id];
        let facing = Quat::from_rotation_z(e.angles.y.to_radians());
        let origin = to_meters(e.pos);
        let tag = id as u128 + 1;
        let handles = std::array::from_fn(|i| {
            let l = link(i);
            let body = RigidBodyBuilder::dynamic()
                .pose(Pose::from_parts(origin + facing * l.center, facing))
                .ccd_enabled(true)
                .angular_damping(0.08)
                .user_data(tag);
            let shape = ColliderBuilder::new(segment_shape(i).0)
                .mass(l.mass)
                .friction(if FEET.contains(&i) { 1.1 } else { 0.56 })
                .restitution(0.01)
                .user_data(tag);
            world.insert(body, shape).0
        });
        let mut actor = Controller::assemble(world, handles, [id; SEGMENTS], facing, origin);
        actor.walker = Some(Box::new(Walker {
            rig,
            gait: Gait::default(),
            saved: e.pos,
            suspended: false,
            clips: false,
            has_clips: e
                .mesh
                .and_then(|m| scene.meshes[m].skeleton.as_ref())
                .is_some_and(|sk| {
                    sk.sequences.iter().any(|seq| {
                        !seq.name.eq_ignore_ascii_case("ragdoll")
                            && sk
                                .clips
                                .get(seq.clip_index as usize)
                                .is_some_and(|c| !c.tracks.is_empty() && c.frame_count > 1)
                    })
                }),
            route: prop_bool(e, "xsource_walk_route", false).then_some(0),
            paused: false,
            run: false,
            attention: 0.,
            home: origin,
            aim: 0.,
            pitch: 0.,
            down: false,
        }));
        controllers.push(actor);
    }
}

impl Controller {
    pub(in crate::sim) fn npc_id(&self) -> Option<usize> {
        self.walker.as_ref().map(|_| self.entities[0])
    }
    pub(in crate::sim) fn clip_state(&self) -> Option<(usize, bool)> {
        let w = self.walker.as_ref()?;
        w.clips.then_some((self.entities[0], w.paused))
    }
    pub(in crate::sim) fn skin(
        &self,
        world: &PhysicsWorld,
        e: &Entity,
        skeleton: &SkeletonData,
        pose: &mut [Mat4],
    ) {
        let Some(w) = &self.walker else { return };
        if w.suspended {
            if w.clips && e.property("xsource_rifle").is_some() {
                w.rig.grip(skeleton, pose, w.pitch);
            }
            return;
        }
        let inv = e.transform().inverse();
        let mut segments = self.handles.map(|h| {
            let b = &world.bodies[h];
            inv * Mat4::from_rotation_translation(*b.rotation(), to_hammer(b.translation()))
        });
        grip_pose(&mut segments, w.aim, w.pitch);
        w.rig.apply(skeleton, pose, &segments);
    }
    pub(in crate::sim) fn strike(
        &mut self,
        world: &mut PhysicsWorld,
        impulse: Vec3,
        point: Option<Vec3>,
        part: Option<usize>,
    ) -> bool {
        if !impulse.is_finite()
            || impulse.length() > 1100.
            || point.is_some_and(|p| !p.is_finite())
            || !world.bodies[self.handles[0]].is_enabled()
        {
            return false;
        }
        let i = part
            .or_else(|| {
                point.map(|p| {
                    self.handles
                        .iter()
                        .enumerate()
                        .min_by(|(_, a), (_, b)| {
                            let d = |h: RigidBodyHandle| {
                                world.bodies[h].center_of_mass().distance_squared(p)
                            };
                            d(**a).total_cmp(&d(**b))
                        })
                        .unwrap()
                        .0
                })
            })
            .unwrap_or(CHEST);
        let trunk = if matches!(i,0|6..=8|12..=14) {
            0
        } else {
            CHEST
        };
        let weight = if i == trunk { 0. } else { 0.36 };
        let hit = &world.bodies[self.handles[i]];
        let local = (impulse * weight).clamp_length_max(hit.mass() * 22.);
        let rest = impulse - local;
        let body = &world.bodies[self.handles[trunk]];
        if (body.linvel() + rest / body.mass()).length() > 60.
            || (hit.linvel() + local / hit.mass()).length() > 60.
        {
            return false;
        }
        world.bodies[self.handles[i]].apply_impulse(local, true);
        world.bodies[self.handles[trunk]].apply_impulse(rest, true);
        self.impact += impulse;
        true
    }

    // Only re-seat on a map teleport or when returning control from a scripted scene.
    fn rebind(&mut self, world: &mut PhysicsWorld, e: &Entity) {
        self.origin = to_meters(e.pos);
        self.facing = Quat::from_rotation_z(e.angles.y.to_radians());
        self.impact = Vec3::ZERO;
        self.unsupported = 0.;
        self.enter(Phase::Balancing);
        for (i, &h) in self.handles.iter().enumerate() {
            let b = &mut world.bodies[h];
            b.set_position(
                Pose::from_parts(self.origin + self.facing * link(i).center, self.facing),
                true,
            );
            b.set_linvel(Vec3::ZERO, true);
            b.set_angvel(Vec3::ZERO, true);
        }
        self.walker.as_mut().unwrap().gait.stop();
    }
}

impl Simulation {
    pub fn clip_count(&self) -> usize {
        self.motions
            .iter()
            .filter(|a| a.clip_state().is_some())
            .count()
    }
    pub(in crate::sim) fn has_walkers(&self) -> bool {
        self.motions.iter().any(|a| a.walker.is_some())
    }

    /// Pause or resume automatic waypoints in the walking lab.
    pub fn toggle_walk(&mut self) {
        for w in self.motions.iter_mut().filter_map(|a| a.walker.as_mut()) {
            if w.route.is_some() {
                w.paused = !w.paused;
            }
        }
    }
    pub fn toggle_run(&mut self) {
        for w in self.motions.iter_mut().filter_map(|a| a.walker.as_mut()) {
            if w.route.is_some() {
                w.run = !w.run;
            }
        }
    }

    pub(in crate::sim) fn walker_intents(&mut self, scene: &Scene) {
        for actor in &mut self.motions {
            let Some(id) = actor.npc_id() else { continue };
            let Some(agent) = self.npcs.agent_mut(id) else {
                continue;
            };
            let e = &scene.entities[id];
            let external = self.killed.contains(&id)
                || e.hidden
                || agent.scripting
                || matches!(agent.state, NpcState::Scripted);
            // The navigation controller owns the root while imported clips play.
            // Re-seat joints only on leaving a scripted pose or on a fatal hit.
            let clips = !external
                && !self.physical_animation
                && actor.walker.as_ref().unwrap().has_clips
                && self.combat.guards.get(&id).is_none_or(|g| g.hp > 0.);
            let suspended = external || clips;
            let world = &mut self.rigids.world;
            let returning = actor.walker.as_ref().unwrap().suspended;
            if suspended != returning {
                for h in actor.handles {
                    world.bodies[h].set_enabled(!suspended);
                }
            }
            if !suspended
                && (returning
                    || e.pos.distance(actor.walker.as_ref().unwrap().saved) > to_hammer(0.5))
            {
                actor.rebind(world, e);
            }
            let w = actor.walker.as_mut().unwrap();
            w.suspended = suspended;
            w.clips = clips;
            let guard = self.combat.guards.get(&id);
            w.down = guard.is_some_and(|g| g.hp <= 0.);
            let desired = if !w.paused && guard.is_some_and(|g| g.aiming()) {
                1.
            } else {
                0.
            };
            w.aim += (desired - w.aim) * 0.15;
            agent.recovering =
                !suspended && !matches!(actor.phase, Phase::Balancing | Phase::Walking);
            if external || agent.recovering {
                continue;
            }
            w.saved = e.pos;
            if let Some(n) = &mut w.route {
                if w.paused {
                    agent.set_state(NpcState::Idle);
                    continue;
                }
                if self.wilderness.is_none()
                    && to_meters(e.pos).truncate().distance(ROUTE[*n].truncate()) < 0.29
                {
                    *n = (*n + 1) % ROUTE.len();
                }
                let goal = if let Some(g) =
                    guard.filter(|g| g.intent != crate::sim::combat::Intent::Patrol)
                {
                    let Some(dest) = g.goal else {
                        agent.set_state(NpcState::Idle);
                        continue;
                    };
                    dest
                } else if self.wilderness.is_some() {
                    let offset = ROUTE[*n] - ROUTE[3];
                    if to_meters(e.pos)
                        .truncate()
                        .distance(w.home.truncate() + offset.truncate())
                        < 0.29
                    {
                        *n = (*n + 1) % ROUTE.len();
                    }
                    to_hammer(w.home + ROUTE[*n] - ROUTE[3])
                } else {
                    to_hammer(ROUTE[*n])
                };
                let current = match &agent.state {
                    NpcState::WalkTo { dest, .. } if !w.run => Some(*dest),
                    NpcState::RunTo { dest, .. } if w.run => Some(*dest),
                    _ => None,
                };
                if current.is_none_or(|dest| dest.distance_squared(goal) > 1.) {
                    self.npcs.command_move_to(scene, id, goal, w.run);
                }
            }
        }
    }

    pub(in crate::sim) fn walker_targets(&mut self, scene: &mut Scene, dt: f32) {
        for a in &mut self.motions {
            let Some(w) = a.walker.as_mut() else { continue };
            if w.suspended {
                continue;
            }
            let e = &mut scene.entities[a.entities[0]];
            // Navigation provides a requested movement only. The actual entity
            // follows the solved pelvis, so the path cannot advance on a fall.
            let delta = to_meters(e.pos - w.saved).with_z(0.);
            let active = matches!(a.phase, Phase::Balancing | Phase::Walking);
            let run = self
                .npcs
                .agent(a.entities[0])
                .is_some_and(|x| x.desired_anim == crate::npc::NpcAnimIntent::Run);
            w.gait.request = if active && !w.paused {
                (delta / dt).clamp_length_max(if run { 1.85 } else { 1.38 })
            } else {
                Vec3::ZERO
            };
            // A stopped lab walker can follow the observer with the neck,
            // without turning the feet or twisting to look behind the back.
            let toward = (a.facing.inverse() * (self.player_pos - e.pos)).truncate();
            let attention = if w.paused && toward.length_squared() > 0.001 {
                let bearing = toward.to_angle();
                bearing.clamp(-0.74, 0.74) * ((2.3 - bearing.abs()) / 0.75).clamp(0., 1.)
            } else {
                0.
            };
            w.attention += (attention - w.attention) * (dt * 4.).min(1.);
            w.gait.look = if let Some(target) = self
                .combat
                .guards
                .get(&a.entities[0])
                .and_then(|g| g.focus)
                .filter(|_| !w.paused)
            {
                (target - w.saved).truncate().to_angle()
            } else if w.paused {
                (a.facing * Vec3::X).truncate().to_angle()
            } else {
                e.angles.y.to_radians()
            };
            e.pos = w.saved;
        }
    }
    pub(in crate::sim) fn sync_walkers(&mut self, scene: &mut Scene) {
        for a in &mut self.motions {
            let Some(w) = a.walker.as_mut() else { continue };
            if w.clips {
                let id = a.entities[0];
                let e = &mut scene.entities[id];
                if let Some(world) = &self.wilderness {
                    e.pos.z = to_hammer(world.surface(to_meters(e.pos).truncate()).h);
                }
                if let Some(target) = self.combat.guards.get(&id).and_then(|g| g.focus) {
                    let dir = (target - e.pos - Vec3::Z * to_hammer(1.38)).normalize_or_zero();
                    w.pitch = (-dir.z.clamp(-1., 1.).asin()).clamp(-0.74, 0.82);
                    let delta = (target - e.pos).truncate().to_angle() - e.angles.y.to_radians();
                    e.angles.y += delta
                        .sin()
                        .atan2(delta.cos())
                        .clamp(-0.085, 0.085)
                        .to_degrees();
                }
                continue;
            }
            if w.suspended {
                continue;
            }
            let e = &mut scene.entities[a.entities[0]];
            let pelvis = self.rigids.world.bodies[a.handles[0]].translation();
            let p = pelvis.with_z(a.origin.z.min(pelvis.z));
            e.pos = to_hammer(p);
            e.angles = Vec3::Y * (a.facing * Vec3::X).truncate().to_angle().to_degrees();
            w.saved = e.pos;
            if let Some(g) = self.combat.guards.get(&a.entities[0])
                && let Some(i) = g.weapon
            {
                let grip = self.rigids.world.bodies[a.handles[11]].translation();
                let mut angle = e.angles;
                if let Some(target) = g.focus {
                    let dir = (target - to_hammer(grip)).normalize_or_zero();
                    angle.x = -dir.z.clamp(-1., 1.).asin().to_degrees();
                }
                w.pitch = angle.x.to_radians().clamp(-0.74, 0.82);
                let world_grip = e
                    .transform()
                    .transform_point3(to_hammer(grip_target(w.pitch)));
                angle.x += 55. * (1. - w.aim);
                let gun = &mut scene.entities[i];
                gun.pos = to_hammer(grip).lerp(world_grip, w.aim);
                gun.angles = angle;
            }
        }
    }
}
