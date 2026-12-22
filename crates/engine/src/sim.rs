//! Headless first-person play simulation and collision in Hammer units.
use crate::{Bounds, Camera, Kind, Scene, Vec3, project::GameSettings, rotation};

pub const PLAYER_HALF: f32 = 16.0;
pub const STAND_HEIGHT: f32 = 72.0;
pub const CROUCH_HEIGHT: f32 = 40.0;
pub const STAND_EYE: f32 = 64.0;
pub const CROUCH_EYE: f32 = 36.0;
pub const STEP_HEIGHT: f32 = 18.0;
pub const GRAVITY: f32 = 800.0;
pub const JUMP_SPEED: f32 = 270.0;
pub const WALK_SPEED: f32 = 220.0;
pub const SPRINT_SPEED: f32 = 340.0;
pub const CROUCH_SPEED: f32 = 110.0;
pub const NOCLIP_SPEED: f32 = 520.0;

const MAX_DT: f32 = 0.05;
const FIXED_STEP: f32 = 1.0 / 60.0;
const INTERACT_RANGE: f32 = 220.0;
const INTERACT_RAY: f32 = 240.0;

#[derive(Default, Clone, Copy, Debug)]
pub struct PlayerInput {
    pub forward: f32,
    pub right: f32,
    pub jump: bool,
    pub sprint: bool,
    pub crouch: bool,
    pub interact: bool,
    pub toggle_noclip: bool,
    pub yaw: f32,
    pub pitch: f32,
}

#[derive(Clone, Debug)]
pub struct DoorState {
    pub entity: usize,
    pub closed_pos: Vec3,
    pub progress: f32,
    pub target: f32,
}

#[derive(Clone, Debug)]
pub struct Simulation {
    pub player_pos: Vec3,
    pub player_vel: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub grounded: bool,
    pub crouching: bool,
    pub noclip: bool,
    pub eye_height: f32,
    pub doors: Vec<DoorState>,
    pub active_triggers: Vec<usize>,
    pub prompt: Option<String>,
    pub next_level: Option<String>,
    pub time: f32,
    gravity: f32,
    walk_speed: f32,
    sprint_speed: f32,
    jump_speed: f32,
}

impl Simulation {
    pub fn start(scene: &Scene) -> Self {
        Self::start_with_settings(scene, &GameSettings::default())
    }

    pub fn start_with_settings(scene: &Scene, settings: &GameSettings) -> Self {
        let (player_pos, yaw, pitch) =
            if let Some(e) = scene.entities.iter().find(|e| e.kind == Kind::Spawn) {
                (e.pos, e.angles.y, e.angles.x.clamp(-89.0, 89.0))
            } else {
                (
                    scene.camera.pos - Vec3::Z * STAND_EYE,
                    scene.camera.yaw,
                    scene.camera.pitch.clamp(-89.0, 89.0),
                )
            };
        let doors = scene
            .entities
            .iter()
            .enumerate()
            .filter(|(_, e)| e.kind == Kind::Door)
            .map(|(entity, e)| DoorState {
                entity,
                closed_pos: e.pos,
                progress: 0.0,
                target: 0.0,
            })
            .collect();
        let mut sim = Self {
            player_pos,
            player_vel: Vec3::ZERO,
            yaw,
            pitch,
            grounded: false,
            crouching: false,
            noclip: false,
            eye_height: STAND_EYE,
            doors,
            active_triggers: Vec::new(),
            prompt: None,
            next_level: None,
            time: 0.0,
            gravity: settings.gravity,
            walk_speed: settings.walk_speed,
            sprint_speed: settings.sprint_speed,
            jump_speed: settings.jump_speed,
        };
        sim.update_prompt(scene);
        sim
    }

    pub fn camera(&self, fov: f32) -> Camera {
        Camera {
            pos: self.player_pos + Vec3::Z * self.eye_height,
            yaw: self.yaw,
            pitch: self.pitch,
            fov,
        }
    }

    pub fn height(&self) -> f32 {
        if self.crouching {
            CROUCH_HEIGHT
        } else {
            STAND_HEIGHT
        }
    }

    pub fn step(&mut self, scene: &mut Scene, input: PlayerInput, dt: f32) {
        self.yaw = input.yaw;
        self.pitch = input.pitch.clamp(-89.0, 89.0);
        if input.toggle_noclip {
            self.noclip = !self.noclip;
            self.player_vel = Vec3::ZERO;
            self.grounded = false;
        }
        if input.interact
            && let Some(door_idx) = self.find_interact_door(scene)
        {
            let door = &mut self.doors[door_idx];
            door.target = if door.target < 0.5 { 1.0 } else { 0.0 };
        }

        let total = dt.clamp(0.0, MAX_DT);
        if total > 0.0 {
            let steps = (total / FIXED_STEP).ceil() as usize;
            let h = total / steps as f32;
            for _ in 0..steps {
                self.substep(scene, input, h);
            }
        }

        let target_eye = if self.crouching {
            CROUCH_EYE
        } else {
            STAND_EYE
        };
        let blend = (total * 14.0).clamp(0.0, 1.0);
        self.eye_height += (target_eye - self.eye_height) * blend;
        if (target_eye - self.eye_height).abs() < 0.05 {
            self.eye_height = target_eye;
        }
        self.update_prompt(scene);
    }

    fn substep(&mut self, scene: &mut Scene, input: PlayerInput, dt: f32) {
        self.time += dt;
        self.update_doors(scene, dt);

        let yaw_rot = rotation(Vec3::new(0.0, self.yaw, 0.0));
        let flat_forward = yaw_rot * Vec3::X;
        let flat_right = flat_forward.cross(Vec3::Z).normalize_or_zero();

        if self.noclip {
            let view_forward = rotation(Vec3::new(self.pitch, self.yaw, 0.0)) * Vec3::X;
            let mut wish = view_forward * input.forward + flat_right * input.right;
            if input.jump {
                wish += Vec3::Z;
            }
            if input.crouch {
                wish -= Vec3::Z;
            }
            if wish.length_squared() > 1.0 {
                wish = wish.normalize();
            }
            let speed = if input.sprint {
                NOCLIP_SPEED * 2.2
            } else {
                NOCLIP_SPEED
            };
            self.player_vel = wish * speed;
            self.player_pos += self.player_vel * dt;
            self.grounded = false;
            return;
        }

        if input.crouch {
            self.crouching = true;
        } else if self.crouching && !collides(scene, player_bounds(self.player_pos, STAND_HEIGHT)) {
            self.crouching = false;
        }

        let height = self.height();
        let mut wish = flat_forward * input.forward + flat_right * input.right;
        if wish.length_squared() > 1.0 {
            wish = wish.normalize();
        }
        let max_speed = if self.crouching {
            CROUCH_SPEED
        } else if input.sprint {
            self.sprint_speed
        } else {
            self.walk_speed
        };
        let target_xy = wish.truncate() * max_speed;
        let accel = if self.grounded { 16.0 } else { 4.5 };
        let blend = (accel * dt).clamp(0.0, 1.0);
        self.player_vel.x += (target_xy.x - self.player_vel.x) * blend;
        self.player_vel.y += (target_xy.y - self.player_vel.y) * blend;

        if self.grounded && input.jump {
            self.player_vel.z = self.jump_speed;
            self.grounded = false;
        }
        self.player_vel.z -= self.gravity * dt;

        self.move_horizontal(scene, Vec3::X * (self.player_vel.x * dt), height);
        self.move_horizontal(scene, Vec3::Y * (self.player_vel.y * dt), height);
        self.move_vertical(scene, self.player_vel.z * dt, height);
        self.update_triggers(scene, height);
    }

    fn move_horizontal(&mut self, scene: &Scene, delta: Vec3, height: f32) {
        if delta.length_squared() < 1e-10 {
            return;
        }
        let next = self.player_pos + delta;
        if !collides(scene, player_bounds(next, height)) {
            self.player_pos = next;
            return;
        }
        if self.grounded {
            let raised_origin = self.player_pos + Vec3::Z * STEP_HEIGHT;
            let raised_next = next + Vec3::Z * STEP_HEIGHT;
            if !collides(scene, player_bounds(raised_origin, height))
                && !collides(scene, player_bounds(raised_next, height))
            {
                let mut lo = 0.0_f32;
                let mut hi = STEP_HEIGHT;
                for _ in 0..7 {
                    let mid = (lo + hi) * 0.5;
                    if collides(scene, player_bounds(next + Vec3::Z * mid, height)) {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                self.player_pos = next + Vec3::Z * hi;
                return;
            }
        }
        if collides(scene, player_bounds(self.player_pos, height)) {
            return;
        }
        let mut lo = 0.0_f32;
        let mut hi = 1.0_f32;
        for _ in 0..6 {
            let mid = (lo + hi) * 0.5;
            if collides(scene, player_bounds(self.player_pos + delta * mid, height)) {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        self.player_pos += delta * lo;
        if delta.x.abs() > 0.0 {
            self.player_vel.x = 0.0;
        }
        if delta.y.abs() > 0.0 {
            self.player_vel.y = 0.0;
        }
    }

    fn move_vertical(&mut self, scene: &Scene, dz: f32, height: f32) {
        let next = self.player_pos + Vec3::Z * dz;
        if !collides(scene, player_bounds(next, height)) {
            self.player_pos = next;
            self.grounded = false;
            return;
        }
        if dz <= 0.0 {
            self.grounded = true;
            self.player_vel.z = 0.0;
        } else {
            self.player_vel.z = 0.0;
        }
        if collides(scene, player_bounds(self.player_pos, height)) {
            return;
        }
        let mut lo = 0.0_f32;
        let mut hi = 1.0_f32;
        for _ in 0..7 {
            let mid = (lo + hi) * 0.5;
            if collides(
                scene,
                player_bounds(self.player_pos + Vec3::Z * (dz * mid), height),
            ) {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        self.player_pos.z += dz * lo;
    }

    fn update_doors(&mut self, scene: &mut Scene, dt: f32) {
        for door in &mut self.doors {
            let Some(entity) = scene.entities.get_mut(door.entity) else {
                continue;
            };
            let dist = entity.travel.length();
            if dist < 1e-4 {
                continue;
            }
            let rate = entity.power.max(1.0) / dist;
            let diff = door.target - door.progress;
            let step = rate * dt;
            if diff.abs() <= step {
                door.progress = door.target;
            } else {
                door.progress += diff.signum() * step;
            }
            entity.pos = door.closed_pos + entity.travel * door.progress;
        }
    }

    fn update_triggers(&mut self, scene: &Scene, height: f32) {
        let pbox = player_bounds(self.player_pos, height);
        let mut now_inside = Vec::new();
        for (id, e) in scene.entities.iter().enumerate() {
            if e.kind != Kind::Trigger {
                continue;
            }
            if aabb_intersects(pbox, scene.bounds(e)) {
                now_inside.push(id);
                if !self.active_triggers.contains(&id) {
                    self.fire_trigger(scene, e);
                }
            }
        }
        self.active_triggers = now_inside;
    }

    fn fire_trigger(&mut self, scene: &Scene, trigger: &crate::Entity) {
        if trigger
            .property("classname")
            .is_some_and(|c| c.eq_ignore_ascii_case("trigger_changelevel"))
            && let Some(map) = trigger
                .property("map")
                .map(str::trim)
                .filter(|s| !s.is_empty())
        {
            self.next_level = Some(map.to_owned());
        }
        for (k, v) in &trigger.properties {
            if !k.eq_ignore_ascii_case("OnStartTouch") && !k.eq_ignore_ascii_case("OnTrigger") {
                continue;
            }
            let sep = if v.contains('\u{1b}') { '\u{1b}' } else { ',' };
            let mut parts = v.split(sep);
            let Some(target) = parts.next().map(str::trim).filter(|s| !s.is_empty()) else {
                continue;
            };
            let action = parts.next().map(str::trim).unwrap_or("");
            for door in &mut self.doors {
                let Some(e) = scene.entities.get(door.entity) else {
                    continue;
                };
                let matches = e.name.eq_ignore_ascii_case(target)
                    || e.property("targetname")
                        .is_some_and(|t| t.eq_ignore_ascii_case(target));
                if !matches {
                    continue;
                }
                if action.eq_ignore_ascii_case("open") || action.eq_ignore_ascii_case("unlock") {
                    door.target = 1.0;
                } else if action.eq_ignore_ascii_case("close") {
                    door.target = 0.0;
                } else if action.eq_ignore_ascii_case("toggle") {
                    door.target = if door.target < 0.5 { 1.0 } else { 0.0 };
                }
            }
        }
    }

    fn find_interact_door(&self, scene: &Scene) -> Option<usize> {
        let eye = self.player_pos + Vec3::Z * self.eye_height;
        let dir = rotation(Vec3::new(self.pitch, self.yaw, 0.0)) * Vec3::X;
        let mut best_ray: Option<(f32, usize)> = None;
        let mut best_near: Option<(f32, usize)> = None;
        for (idx, door) in self.doors.iter().enumerate() {
            let Some(e) = scene.entities.get(door.entity) else {
                continue;
            };
            if e.hidden {
                continue;
            }
            let b = scene.bounds(e);
            if let Some(t) = b.ray(eye, dir)
                && t <= INTERACT_RAY
                && best_ray.is_none_or(|(bt, _)| t < bt)
            {
                best_ray = Some((t, idx));
            }
            let closest = eye.clamp(b.min, b.max);
            let dist = closest.distance(eye);
            if dist <= INTERACT_RANGE && best_near.is_none_or(|(bd, _)| dist < bd) {
                best_near = Some((dist, idx));
            }
        }
        best_ray.or(best_near).map(|(_, idx)| idx)
    }

    fn update_prompt(&mut self, scene: &Scene) {
        self.prompt = self.find_interact_door(scene).and_then(|idx| {
            let door = &self.doors[idx];
            let entity = scene.entities.get(door.entity)?;
            let verb = if door.target < 0.5 {
                "открыть"
            } else {
                "закрыть"
            };
            Some(format!("E — {verb} «{}»", entity.name))
        });
    }
}

pub fn player_bounds(pos: Vec3, height: f32) -> Bounds {
    Bounds {
        min: Vec3::new(pos.x - PLAYER_HALF, pos.y - PLAYER_HALF, pos.z),
        max: Vec3::new(pos.x + PLAYER_HALF, pos.y + PLAYER_HALF, pos.z + height),
    }
}

fn aabb_intersects(a: Bounds, b: Bounds) -> bool {
    a.min.x < b.max.x
        && a.max.x > b.min.x
        && a.min.y < b.max.y
        && a.max.y > b.min.y
        && a.min.z < b.max.z
        && a.max.z > b.min.z
}

fn collides(scene: &Scene, pbox: Bounds) -> bool {
    for e in &scene.entities {
        if !e.solid || e.hidden || e.kind == Kind::Trigger {
            continue;
        }
        let Some(mesh_id) = e.mesh else {
            continue;
        };
        let Some(mesh) = scene.meshes.get(mesh_id) else {
            continue;
        };
        let b = scene.bounds(e);
        if !aabb_intersects(pbox, b) {
            continue;
        }
        if mesh_id == 0 && e.angles.length_squared() < 1e-6 {
            return true;
        }
        let world = e.transform();
        for tri in mesh.indices.as_chunks::<3>().0 {
            let a = world.transform_point3(mesh.vertices[tri[0] as usize].pos);
            let b = world.transform_point3(mesh.vertices[tri[1] as usize].pos);
            let c = world.transform_point3(mesh.vertices[tri[2] as usize].pos);
            if aabb_triangle_intersects(pbox, a, b, c) {
                return true;
            }
        }
    }
    false
}

fn aabb_triangle_intersects(box_bounds: Bounds, a: Vec3, b: Vec3, c: Vec3) -> bool {
    let center = box_bounds.center();
    let e = box_bounds.size() * 0.5;
    let v0 = a - center;
    let v1 = b - center;
    let v2 = c - center;

    // Box face normals (X, Y, Z)
    for axis in 0..3 {
        let lo = v0[axis].min(v1[axis]).min(v2[axis]);
        let hi = v0[axis].max(v1[axis]).max(v2[axis]);
        if lo >= e[axis] || hi <= -e[axis] {
            return false;
        }
    }

    let f0 = v1 - v0;
    let f1 = v2 - v1;
    let f2 = v0 - v2;

    // Triangle normal
    let n = f0.cross(f1);
    if n.length_squared() < 1e-10 {
        return false;
    }
    let r = e.dot(n.abs());
    let d = n.dot(v0);
    if d.abs() >= r {
        return false;
    }

    // 9 cross-product separating axes
    for edge in [f0, f1, f2] {
        for box_axis in [Vec3::X, Vec3::Y, Vec3::Z] {
            let a = box_axis.cross(edge);
            if a.length_squared() < 1e-10 {
                continue;
            }
            let p0 = v0.dot(a);
            let p1 = v1.dot(a);
            let p2 = v2.dot(a);
            let lo = p0.min(p1).min(p2);
            let hi = p0.max(p1).max(p2);
            let r = e.dot(a.abs());
            if lo >= r || hi <= -r {
                return false;
            }
        }
    }
    true
}
