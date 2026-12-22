//! Headless first-person play simulation, Source 1 Entity I/O runtime and prop physics.
use crate::{
    Bounds, Camera, Entity, Kind, Scene, Vec3,
    io::{
        IoQueue, LogicEntity, PendingEvent, TargetResolution, entity_targetname, prop_bool,
        prop_f32, prop_flags, prop_i32, resolve_targets,
    },
    project::GameSettings,
    rotation,
};
use std::collections::HashSet;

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
const PROP_PICKUP_RANGE: f32 = 140.0;
const PROP_HOLD_DIST: f32 = 62.0;
const PROP_MAX_PICKUP_MASS: f32 = 55.0;
const MAX_IO_PASSES: usize = 16;

#[derive(Default, Clone, Copy, Debug)]
pub struct PlayerInput {
    pub forward: f32,
    pub right: f32,
    pub jump: bool,
    pub sprint: bool,
    pub crouch: bool,
    pub interact: bool,
    pub primary_action: bool,
    pub toggle_noclip: bool,
    pub yaw: f32,
    pub pitch: f32,
}

#[derive(Clone, Debug)]
pub struct HudMessage {
    pub text: String,
    pub color: [u8; 3],
    pub x: f32,
    pub y: f32,
    pub remaining: f32,
}

#[derive(Clone, Debug)]
pub struct DoorState {
    pub entity: usize,
    pub closed_pos: Vec3,
    pub progress: f32,
    pub target: f32,
    pub closed_angles: Vec3,
    pub rotate_delta: Vec3,
    pub is_rotating: bool,
    pub locked: bool,
    pub wait: f32,
    open_timer: f32,
    speed: f32,
    was_fully_open: bool,
    was_fully_closed: bool,
}

#[derive(Clone, Debug)]
struct ButtonState {
    entity: usize,
    locked: bool,
    wait: f32,
    cooldown: f32,
    pressed: bool,
}

#[derive(Clone, Debug)]
struct PathTrackState {
    entity: usize,
    name: String,
    pos: Vec3,
    next: Option<String>,
    alt: Option<String>,
    use_alt: bool,
    disabled: bool,
    new_speed: Option<f32>,
    teleport: bool,
}

#[derive(Clone, Debug)]
struct TrainState {
    entity: usize,
    current_track: Option<usize>,
    next_track: Option<usize>,
    speed: f32,
    max_speed: f32,
    dir: f32,
    height: f32,
    fixed_orientation: bool,
    no_pitch: bool,
    initial_target: Option<String>,
}

#[derive(Clone, Debug)]
struct BrushState {
    entity: usize,
    solidity: u8,
    start_disabled: bool,
    broken: bool,
    is_breakable: bool,
}

#[derive(Clone, Debug)]
struct ParentLink {
    child: usize,
    parent: usize,
    local_pos: Vec3,
    local_angles: Vec3,
}

#[derive(Clone, Debug)]
struct TriggerState {
    entity: usize,
    class: String,
    disabled: bool,
    fired_once: bool,
    wait: f32,
    cooldown: f32,
    player_inside: bool,
    look_elapsed: f32,
    props_inside: Vec<usize>,
    accepts_props: bool,
}

#[derive(Clone, Debug)]
struct ActiveCameraState {
    entity: usize,
    freeze_player: bool,
    target: Option<String>,
}

#[derive(Clone, Debug)]
struct FadeState {
    color: [f32; 3],
    max_alpha: f32,
    duration: f32,
    hold: f32,
    fade_from: bool,
    stay_out: bool,
    elapsed: f32,
}

#[derive(Clone, Debug)]
struct ShakeState {
    origin: Vec3,
    amplitude: f32,
    frequency: f32,
    duration: f32,
    radius: f32,
    global: bool,
    elapsed: f32,
}

#[derive(Clone, Debug)]
struct SparkState {
    entity: usize,
    active: bool,
    delay: f32,
    next_spark: f32,
}

#[derive(Clone, Debug)]
struct PropBody {
    entity: usize,
    vel: Vec3,
    mass: f32,
    asleep: bool,
    motion_disabled: bool,
    half_extents: Vec3,
    center_offset: Vec3,
}

#[derive(Clone, Copy, Debug)]
enum InteractTarget {
    Button(usize),
    Door(usize),
    Prop(usize),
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
    pub health: f32,
    pub doors: Vec<DoorState>,
    pub active_triggers: Vec<usize>,
    pub prompt: Option<String>,
    pub next_level: Option<String>,
    pub io: IoQueue,
    pub screen_fade: [f32; 4],
    pub hud_message: Option<HudMessage>,
    pub held_prop: Option<usize>,
    pub time: f32,

    gravity: f32,
    walk_speed: f32,
    sprint_speed: f32,
    jump_speed: f32,

    started: bool,
    killed: HashSet<usize>,
    logic: Vec<(usize, LogicEntity)>,
    buttons: Vec<ButtonState>,
    path_tracks: Vec<PathTrackState>,
    trains: Vec<TrainState>,
    brushes: Vec<BrushState>,
    parents: Vec<ParentLink>,
    triggers: Vec<TriggerState>,
    props: Vec<PropBody>,
    sparks: Vec<SparkState>,
    active_camera: Option<ActiveCameraState>,
    view_cam: Option<Camera>,
    fade: Option<FadeState>,
    shake: Option<ShakeState>,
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

        let mut doors = Vec::new();
        let mut logic = Vec::new();
        let mut buttons = Vec::new();
        let mut path_tracks = Vec::new();
        let mut trains = Vec::new();
        let mut brushes = Vec::new();
        let mut triggers = Vec::new();
        let mut props = Vec::new();
        let mut sparks = Vec::new();

        for (entity, e) in scene.entities.iter().enumerate() {
            let class = e.property("classname").unwrap_or("").to_ascii_lowercase();
            let flags = prop_flags(e);

            if let Some(l) = LogicEntity::from_entity(entity, e) {
                logic.push((entity, l));
            }

            if e.kind == Kind::Door {
                let is_rotating = class == "func_door_rotating";
                let rotate_delta = if is_rotating {
                    let dist = prop_f32(e, "distance", 90.0);
                    let sign = if flags & 2 != 0 { -1.0 } else { 1.0 };
                    let delta = dist * sign;
                    if flags & 64 != 0 {
                        Vec3::new(0.0, 0.0, delta)
                    } else if flags & 128 != 0 {
                        Vec3::new(delta, 0.0, 0.0)
                    } else {
                        Vec3::new(0.0, delta, 0.0)
                    }
                } else {
                    Vec3::ZERO
                };
                let speed = prop_f32(e, "speed", e.power).max(1.0);
                let wait = prop_f32(e, "wait", -1.0);
                let locked = (is_rotating && flags & 2048 != 0) || prop_bool(e, "locked", false);
                doors.push(DoorState {
                    entity,
                    closed_pos: e.pos,
                    progress: 0.0,
                    target: 0.0,
                    closed_angles: e.angles,
                    rotate_delta,
                    is_rotating,
                    locked,
                    wait,
                    open_timer: 0.0,
                    speed,
                    was_fully_open: false,
                    was_fully_closed: true,
                });
            }

            if e.kind == Kind::Trigger {
                let wait = prop_f32(e, "wait", 1.0);
                let disabled = prop_bool(e, "StartDisabled", false);
                let accepts_props = flags & 8 != 0;
                triggers.push(TriggerState {
                    entity,
                    class: class.clone(),
                    disabled,
                    fired_once: false,
                    wait,
                    cooldown: 0.0,
                    player_inside: false,
                    look_elapsed: 0.0,
                    props_inside: Vec::new(),
                    accepts_props,
                });
            }

            match class.as_str() {
                "func_button" => {
                    buttons.push(ButtonState {
                        entity,
                        locked: flags & 2048 != 0 || prop_bool(e, "locked", false),
                        wait: prop_f32(e, "wait", 3.0),
                        cooldown: 0.0,
                        pressed: false,
                    });
                }
                "path_track" => {
                    let speed_override = prop_f32(e, "speed", 0.0);
                    path_tracks.push(PathTrackState {
                        entity,
                        name: entity_targetname(e).to_owned(),
                        pos: e.pos,
                        next: clean_opt(e.property("target")),
                        alt: clean_opt(e.property("altpath")),
                        use_alt: false,
                        disabled: flags & 1 != 0,
                        new_speed: (speed_override > 0.0).then_some(speed_override),
                        teleport: flags & 16 != 0,
                    });
                }
                "func_tracktrain" => {
                    let max_speed = prop_f32(e, "speed", 100.0).max(1.0);
                    let start_speed = prop_f32(e, "startspeed", 0.0).clamp(0.0, max_speed);
                    trains.push(TrainState {
                        entity,
                        current_track: None,
                        next_track: None,
                        speed: start_speed,
                        max_speed,
                        dir: 1.0,
                        height: prop_f32(e, "height", 0.0),
                        fixed_orientation: flags & 16 != 0,
                        no_pitch: flags & 1 != 0,
                        initial_target: clean_opt(e.property("target")),
                    });
                }
                "func_brush" | "func_wall_toggle" => {
                    brushes.push(BrushState {
                        entity,
                        solidity: prop_i32(e, "Solidity", 0).clamp(0, 2) as u8,
                        start_disabled: prop_bool(e, "StartDisabled", false),
                        broken: false,
                        is_breakable: false,
                    });
                }
                "func_breakable" => {
                    brushes.push(BrushState {
                        entity,
                        solidity: 0,
                        start_disabled: false,
                        broken: false,
                        is_breakable: true,
                    });
                }
                "prop_physics" | "prop_physics_multiplayer" | "prop_physics_override" => {
                    if e.mesh.is_some() {
                        let b = scene.bounds(e);
                        let raw_half = b.size() * 0.5;
                        let half_extents = raw_half.max(Vec3::splat(2.0));
                        let center_offset = b.center() - e.pos;
                        let vol_est =
                            ((raw_half.x * 2.0) * (raw_half.y * 2.0) * (raw_half.z * 2.0) / 4096.0)
                                .clamp(0.5, 250.0);
                        let base_mass = e
                            .property("massoverride")
                            .or_else(|| e.property("xsource_phy_mass"))
                            .and_then(|s| s.trim().parse::<f32>().ok())
                            .filter(|v| v.is_finite() && *v > 0.0)
                            .unwrap_or(vol_est);
                        let scale = prop_f32(e, "massScale", 1.0).clamp(0.05, 100.0);
                        props.push(PropBody {
                            entity,
                            vel: Vec3::ZERO,
                            mass: (base_mass * scale).clamp(0.05, 50_000.0),
                            asleep: flags & 1 != 0,
                            motion_disabled: flags & 8 != 0,
                            half_extents,
                            center_offset,
                        });
                    }
                }
                "env_spark" => {
                    let max_delay = prop_f32(e, "MaxDelay", 1.0).max(0.05);
                    sparks.push(SparkState {
                        entity,
                        active: flags & 64 != 0,
                        delay: max_delay,
                        next_spark: max_delay,
                    });
                }
                _ => {}
            }
        }

        let mut sim = Self {
            player_pos,
            player_vel: Vec3::ZERO,
            yaw,
            pitch,
            grounded: false,
            crouching: false,
            noclip: false,
            eye_height: STAND_EYE,
            health: 100.0,
            doors,
            active_triggers: Vec::new(),
            prompt: None,
            next_level: None,
            io: IoQueue::from_scene(scene),
            screen_fade: [0.0; 4],
            hud_message: None,
            held_prop: None,
            time: 0.0,
            gravity: settings.gravity,
            walk_speed: settings.walk_speed,
            sprint_speed: settings.sprint_speed,
            jump_speed: settings.jump_speed,
            started: false,
            killed: HashSet::new(),
            logic,
            buttons,
            path_tracks,
            trains,
            brushes,
            parents: Vec::new(),
            triggers,
            props,
            sparks,
            active_camera: None,
            view_cam: None,
            fade: None,
            shake: None,
        };
        sim.update_prompt(scene);
        sim
    }

    pub fn in_cutscene_camera(&self) -> bool {
        self.active_camera.is_some()
    }

    pub fn camera(&self, fov: f32) -> Camera {
        let mut cam = if let Some(mut view) = self.view_cam {
            view.fov = fov;
            view
        } else {
            Camera {
                pos: self.player_pos + Vec3::Z * self.eye_height,
                yaw: self.yaw,
                pitch: self.pitch,
                fov,
            }
        };
        if let Some(sh) = &self.shake {
            let dist_falloff = if sh.global || sh.radius <= 0.0 {
                1.0
            } else {
                (1.0 - sh.origin.distance(cam.pos) / sh.radius).clamp(0.0, 1.0)
            };
            let env = (1.0 - (sh.elapsed / sh.duration.max(0.01))).clamp(0.0, 1.0);
            let amp = sh.amplitude * env * dist_falloff;
            let t = sh.elapsed * sh.frequency;
            if amp > 1e-4 {
                cam.pos += Vec3::new(
                    (t * 1.13).sin() * amp * 0.45,
                    (t * 1.71 + 1.2).sin() * amp * 0.45,
                    (t * 2.17 + 0.5).cos() * amp * 0.35,
                );
                cam.pitch = (cam.pitch + (t * 1.43).sin() * amp * 0.08).clamp(-89.5, 89.5);
                cam.yaw += (t * 1.91 + 0.8).cos() * amp * 0.08;
            }
        }
        cam
    }

    pub fn height(&self) -> f32 {
        if self.crouching {
            CROUCH_HEIGHT
        } else {
            STAND_HEIGHT
        }
    }

    pub fn step(&mut self, scene: &mut Scene, input: PlayerInput, dt: f32) {
        if !self.started {
            self.init_runtime(scene);
        }

        let frozen = self.active_camera.as_ref().is_some_and(|c| c.freeze_player);
        if !frozen {
            self.yaw = input.yaw;
            self.pitch = input.pitch.clamp(-89.0, 89.0);
        }
        if input.toggle_noclip {
            self.noclip = !self.noclip;
            self.player_vel = Vec3::ZERO;
            self.grounded = false;
        }
        if input.interact {
            self.handle_interact(scene);
        }
        if input.primary_action {
            self.throw_held_prop(scene);
        }

        let total = dt.clamp(0.0, MAX_DT);
        if total > 0.0 {
            let steps = (total / FIXED_STEP).ceil() as usize;
            let h = total / steps as f32;
            for _ in 0..steps {
                self.substep(scene, input, h);
            }
        } else {
            self.dispatch_ready_events(scene);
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

    fn init_runtime(&mut self, scene: &mut Scene) {
        self.started = true;

        // Apply initial visibility/solidity for func_brush / func_wall_toggle.
        for b in &self.brushes {
            if !b.is_breakable
                && b.start_disabled
                && let Some(e) = scene.entities.get_mut(b.entity)
            {
                e.hidden = true;
                e.solid = b.solidity == 2;
            }
        }

        // Snap func_tracktrain entities to their initial path_track.
        let mut train_snaps = Vec::new();
        for (idx, tr) in self.trains.iter_mut().enumerate() {
            if let Some(target_name) = tr.initial_target.clone()
                && let Some(track_id) = self
                    .path_tracks
                    .iter()
                    .position(|pt| pt.name.eq_ignore_ascii_case(&target_name))
            {
                let pos = self.path_tracks[track_id].pos + Vec3::Z * tr.height;
                tr.current_track = Some(track_id);
                train_snaps.push((idx, tr.entity, pos));
            }
        }
        for (idx, entity_id, pos) in train_snaps {
            if let Some(e) = scene.entities.get_mut(entity_id) {
                e.pos = pos;
            }
            if let Some(cur) = self.trains[idx].current_track {
                self.trains[idx].next_track = self.resolve_next_track(cur, self.trains[idx].dir);
            }
        }

        // Initialize parentname links after snapping trains.
        for child_id in 0..scene.entities.len() {
            if let Some(pname) = clean_opt(scene.entities[child_id].property("parentname"))
                && let TargetResolution::Entities(found) =
                    resolve_targets(scene, &pname, Some(child_id), None)
                && let Some(&parent_id) = found.iter().find(|&&id| id != child_id)
            {
                self.attach_parent(scene, child_id, parent_id);
            }
        }

        // Fire logic_auto OnMapSpawn and OnNewGame at t = 0.
        for i in 0..self.logic.len() {
            let (entity_idx, mut state) = self.logic[i].clone();
            if self.killed.contains(&entity_idx) {
                continue;
            }
            if matches!(state, LogicEntity::Auto { .. }) {
                state.tick(entity_idx, 0.0, &mut self.io);
                self.logic[i].1 = state;
            }
        }
        self.dispatch_ready_events(scene);
        self.update_view_camera(scene);
    }

    fn substep(&mut self, scene: &mut Scene, input: PlayerInput, dt: f32) {
        self.time += dt;

        // Tick logic entities (logic_timer, etc.).
        for i in 0..self.logic.len() {
            let entity_idx = self.logic[i].0;
            if self.killed.contains(&entity_idx) {
                continue;
            }
            let mut state = self.logic[i].1.clone();
            state.tick(entity_idx, self.time, &mut self.io);
            self.logic[i].1 = state;
        }

        // Tick button cooldowns.
        for btn in &mut self.buttons {
            if self.killed.contains(&btn.entity) {
                continue;
            }
            if btn.cooldown > 0.0 {
                btn.cooldown = (btn.cooldown - dt).max(0.0);
                if btn.cooldown == 0.0 && btn.pressed && btn.wait > 0.0 {
                    btn.pressed = false;
                    self.io
                        .fire_output(btn.entity, "OnOut", None, self.time, None);
                }
            }
        }

        // Tick active sparks.
        for sp in &mut self.sparks {
            if sp.active && !self.killed.contains(&sp.entity) && self.time >= sp.next_spark {
                self.io
                    .fire_output(sp.entity, "OnSpark", None, self.time, None);
                sp.next_spark = self.time + sp.delay;
            }
        }

        // Dispatch ready Entity I/O events.
        self.dispatch_ready_events(scene);

        // Update moving entities.
        self.update_doors(scene, dt);
        self.update_trains(scene, dt);
        self.update_parents(scene);
        self.update_effects(dt);

        // Player movement.
        let frozen = self.active_camera.as_ref().is_some_and(|c| c.freeze_player);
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
            self.update_held_prop(scene);
            self.update_props(scene, dt);
            self.update_view_camera(scene);
            self.dispatch_ready_events(scene);
            return;
        }

        let move_fwd = if frozen { 0.0 } else { input.forward };
        let move_right = if frozen { 0.0 } else { input.right };
        let want_jump = !frozen && input.jump;
        let want_crouch = !frozen && input.crouch;

        if want_crouch {
            self.crouching = true;
        } else if self.crouching
            && !collides_excluding(
                scene,
                player_bounds(self.player_pos, STAND_HEIGHT),
                self.held_prop,
                None,
            )
        {
            self.crouching = false;
        }

        let height = self.height();
        let mut wish = flat_forward * move_fwd + flat_right * move_right;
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

        if self.grounded && want_jump {
            self.player_vel.z = self.jump_speed;
            self.grounded = false;
        }
        self.player_vel.z -= self.gravity * dt;

        self.move_horizontal(scene, Vec3::X * (self.player_vel.x * dt), height);
        self.move_horizontal(scene, Vec3::Y * (self.player_vel.y * dt), height);
        self.move_vertical(scene, self.player_vel.z * dt, height);

        self.update_held_prop(scene);
        self.update_props(scene, dt);
        self.update_triggers(scene, height, dt);
        self.update_view_camera(scene);
        self.dispatch_ready_events(scene);
    }

    fn move_horizontal(&mut self, scene: &Scene, delta: Vec3, height: f32) {
        if delta.length_squared() < 1e-10 {
            return;
        }
        let next = self.player_pos + delta;
        if !collides_excluding(scene, player_bounds(next, height), self.held_prop, None) {
            self.player_pos = next;
            return;
        }
        if self.grounded {
            let raised_origin = self.player_pos + Vec3::Z * STEP_HEIGHT;
            let raised_next = next + Vec3::Z * STEP_HEIGHT;
            if !collides_excluding(
                scene,
                player_bounds(raised_origin, height),
                self.held_prop,
                None,
            ) && !collides_excluding(
                scene,
                player_bounds(raised_next, height),
                self.held_prop,
                None,
            ) {
                let mut lo = 0.0_f32;
                let mut hi = STEP_HEIGHT;
                for _ in 0..7 {
                    let mid = (lo + hi) * 0.5;
                    if collides_excluding(
                        scene,
                        player_bounds(next + Vec3::Z * mid, height),
                        self.held_prop,
                        None,
                    ) {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                self.player_pos = next + Vec3::Z * hi;
                return;
            }
        }
        if collides_excluding(
            scene,
            player_bounds(self.player_pos, height),
            self.held_prop,
            None,
        ) {
            return;
        }
        let mut lo = 0.0_f32;
        let mut hi = 1.0_f32;
        for _ in 0..6 {
            let mid = (lo + hi) * 0.5;
            if collides_excluding(
                scene,
                player_bounds(self.player_pos + delta * mid, height),
                self.held_prop,
                None,
            ) {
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
        if !collides_excluding(scene, player_bounds(next, height), self.held_prop, None) {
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
        if collides_excluding(
            scene,
            player_bounds(self.player_pos, height),
            self.held_prop,
            None,
        ) {
            return;
        }
        let mut lo = 0.0_f32;
        let mut hi = 1.0_f32;
        for _ in 0..7 {
            let mid = (lo + hi) * 0.5;
            if collides_excluding(
                scene,
                player_bounds(self.player_pos + Vec3::Z * (dz * mid), height),
                self.held_prop,
                None,
            ) {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        self.player_pos.z += dz * lo;
    }

    fn update_doors(&mut self, scene: &mut Scene, dt: f32) {
        let mut fired = Vec::new();
        for door in &mut self.doors {
            if self.killed.contains(&door.entity) {
                continue;
            }
            let Some(entity) = scene.entities.get_mut(door.entity) else {
                continue;
            };
            let dist = if door.is_rotating {
                door.rotate_delta.length()
            } else {
                entity.travel.length()
            };
            if dist < 1e-4 {
                continue;
            }
            if door.progress >= 1.0 - 1e-5 && door.target >= 1.0 - 1e-5 && door.wait > 0.0 {
                door.open_timer += dt;
                if door.open_timer >= door.wait {
                    door.target = 0.0;
                    door.open_timer = 0.0;
                    fired.push((door.entity, "OnClose"));
                }
            }
            let rate = door.speed.max(1.0) / dist;
            let diff = door.target - door.progress;
            let step = rate * dt;
            if diff.abs() <= step {
                door.progress = door.target;
            } else {
                door.progress += diff.signum() * step;
            }
            if door.is_rotating {
                entity.angles = door.closed_angles + door.rotate_delta * door.progress;
            } else {
                entity.pos = door.closed_pos + entity.travel * door.progress;
            }
            if door.progress >= 1.0 - 1e-5 && !door.was_fully_open {
                door.was_fully_open = true;
                door.was_fully_closed = false;
                door.open_timer = 0.0;
                fired.push((door.entity, "OnFullyOpen"));
            } else if door.progress <= 1e-5 && !door.was_fully_closed {
                door.was_fully_closed = true;
                door.was_fully_open = false;
                door.open_timer = 0.0;
                fired.push((door.entity, "OnFullyClosed"));
            } else if door.progress > 1e-5 && door.progress < 1.0 - 1e-5 {
                door.was_fully_open = false;
                door.was_fully_closed = false;
            }
        }
        for (entity_idx, ev) in fired {
            self.io.fire_output(entity_idx, ev, None, self.time, None);
        }
    }

    fn resolve_next_track(&self, from_idx: usize, dir: f32) -> Option<usize> {
        let cur = self.path_tracks.get(from_idx)?;
        if dir >= 0.0 {
            let next_name = if cur.use_alt {
                cur.alt.as_deref().or(cur.next.as_deref())
            } else {
                cur.next.as_deref()
            }?;
            self.path_tracks
                .iter()
                .position(|pt| pt.name.eq_ignore_ascii_case(next_name))
        } else {
            self.path_tracks.iter().position(|pt| {
                let target = if pt.use_alt {
                    pt.alt.as_deref().or(pt.next.as_deref())
                } else {
                    pt.next.as_deref()
                };
                target.is_some_and(|n| n.eq_ignore_ascii_case(&cur.name))
            })
        }
    }

    fn update_trains(&mut self, scene: &mut Scene, dt: f32) {
        let train_count = self.trains.len();
        for idx in 0..train_count {
            let entity_id = self.trains[idx].entity;
            if self.killed.contains(&entity_id) || self.trains[idx].speed.abs() < 1e-4 {
                continue;
            }
            let Some(old_entity) = scene.entities.get(entity_id).cloned() else {
                continue;
            };
            let old_pos = old_entity.pos;
            let old_bounds = scene.bounds(&old_entity);

            let mut remaining = self.trains[idx].speed.abs() * dt;
            let mut pos = old_pos;
            let mut new_angles = old_entity.angles;
            let mut on_pass_events = Vec::new();

            for _ in 0..8 {
                let Some(next_id) = self.trains[idx].next_track else {
                    self.trains[idx].speed = 0.0;
                    break;
                };
                if self.path_tracks[next_id].disabled {
                    self.trains[idx].speed = 0.0;
                    break;
                }
                let track = self.path_tracks[next_id].clone();
                let target_pos = track.pos + Vec3::Z * self.trains[idx].height;
                let to_target = target_pos - pos;
                let dist = to_target.length();
                if dist > 1e-4 && !self.trains[idx].fixed_orientation {
                    let forward = to_target / dist;
                    new_angles.y = forward.y.atan2(forward.x).to_degrees();
                    if !self.trains[idx].no_pitch {
                        new_angles.x = (-forward.z.clamp(-1.0, 1.0)).asin().to_degrees();
                    }
                }
                if dist <= remaining + 1e-4 {
                    pos = target_pos;
                    remaining = (remaining - dist).max(0.0);
                    on_pass_events.push(track.entity);
                    if let Some(s) = track.new_speed {
                        self.trains[idx].speed = s.clamp(0.0, self.trains[idx].max_speed);
                    }
                    self.trains[idx].current_track = Some(next_id);
                    let following = self.resolve_next_track(next_id, self.trains[idx].dir);
                    self.trains[idx].next_track = following;
                    if let Some(fid) = following
                        && self.path_tracks[fid].teleport
                    {
                        let tp = self.path_tracks[fid].clone();
                        pos = tp.pos + Vec3::Z * self.trains[idx].height;
                        on_pass_events.push(tp.entity);
                        self.trains[idx].current_track = Some(fid);
                        self.trains[idx].next_track =
                            self.resolve_next_track(fid, self.trains[idx].dir);
                    }
                    if remaining <= 1e-4 {
                        break;
                    }
                } else {
                    pos += (to_target / dist) * remaining;
                    break;
                }
            }

            if let Some(e) = scene.entities.get_mut(entity_id) {
                e.pos = pos;
                e.angles = new_angles;
            }
            for track_entity in on_pass_events {
                self.io
                    .fire_output(track_entity, "OnPass", Some(entity_id), self.time, None);
            }

            let delta = pos - old_pos;
            if delta.length_squared() > 1e-8 && old_bounds.min.x < old_bounds.max.x {
                // Carry player standing on top of the train.
                if !self.noclip {
                    let over_xy = self.player_pos.x + PLAYER_HALF + 2.0 > old_bounds.min.x
                        && self.player_pos.x - PLAYER_HALF - 2.0 < old_bounds.max.x
                        && self.player_pos.y + PLAYER_HALF + 2.0 > old_bounds.min.y
                        && self.player_pos.y - PLAYER_HALF - 2.0 < old_bounds.max.y;
                    let on_top = self.player_pos.z >= old_bounds.max.z - 8.0
                        && self.player_pos.z <= old_bounds.max.z + 8.0;
                    if over_xy && on_top {
                        let candidate = self.player_pos + delta;
                        if !collides_excluding(
                            scene,
                            player_bounds(candidate, self.height()),
                            Some(entity_id),
                            self.held_prop,
                        ) {
                            self.player_pos = candidate;
                        }
                    }
                }
                // Carry resting physics props standing on top of the train.
                for p in &self.props {
                    if self.held_prop == Some(p.entity) || self.killed.contains(&p.entity) {
                        continue;
                    }
                    let Some(pe) = scene.entities.get(p.entity) else {
                        continue;
                    };
                    let pb = prop_world_bounds(pe, p);
                    let over_xy = pb.max.x > old_bounds.min.x
                        && pb.min.x < old_bounds.max.x
                        && pb.max.y > old_bounds.min.y
                        && pb.min.y < old_bounds.max.y;
                    let on_top =
                        pb.min.z >= old_bounds.max.z - 6.0 && pb.min.z <= old_bounds.max.z + 6.0;
                    if over_xy
                        && on_top
                        && let Some(pe_mut) = scene.entities.get_mut(p.entity)
                    {
                        pe_mut.pos += delta;
                    }
                }
            }
        }
    }

    fn attach_parent(&mut self, scene: &Scene, child: usize, parent: usize) {
        if child == parent || child >= scene.entities.len() || parent >= scene.entities.len() {
            return;
        }
        let child_e = &scene.entities[child];
        let parent_e = &scene.entities[parent];
        let inv = rotation(parent_e.angles).inverse();
        let local_pos = inv * (child_e.pos - parent_e.pos);
        let local_angles = child_e.angles - parent_e.angles;
        self.parents.retain(|l| l.child != child);
        self.parents.push(ParentLink {
            child,
            parent,
            local_pos,
            local_angles,
        });
    }

    fn update_parents(&mut self, scene: &mut Scene) {
        for link in &self.parents {
            if self.killed.contains(&link.child) || self.killed.contains(&link.parent) {
                continue;
            }
            let Some(p) = scene.entities.get(link.parent).cloned() else {
                continue;
            };
            if let Some(c) = scene.entities.get_mut(link.child) {
                c.pos = p.pos + rotation(p.angles) * link.local_pos;
                c.angles = p.angles + link.local_angles;
            }
        }
    }

    fn update_effects(&mut self, dt: f32) {
        if let Some(f) = &mut self.fade {
            f.elapsed += dt;
            let alpha = if f.fade_from {
                if f.duration <= 1e-4 {
                    0.0
                } else {
                    f.max_alpha * (1.0 - (f.elapsed / f.duration)).clamp(0.0, 1.0)
                }
            } else if f.elapsed < f.duration {
                if f.duration <= 1e-4 {
                    f.max_alpha
                } else {
                    f.max_alpha * (f.elapsed / f.duration).clamp(0.0, 1.0)
                }
            } else if f.elapsed < f.duration + f.hold || f.stay_out {
                f.max_alpha
            } else {
                0.0
            };
            self.screen_fade = [f.color[0], f.color[1], f.color[2], alpha];
            if !f.stay_out && alpha <= 1e-4 && f.elapsed >= f.duration + f.hold {
                self.fade = None;
                self.screen_fade = [0.0; 4];
            }
        }
        if let Some(sh) = &mut self.shake {
            sh.elapsed += dt;
            if sh.elapsed >= sh.duration {
                self.shake = None;
            }
        }
        if let Some(msg) = &mut self.hud_message {
            msg.remaining -= dt;
            if msg.remaining <= 0.0 {
                self.hud_message = None;
            }
        }
    }

    fn update_view_camera(&mut self, scene: &Scene) {
        let Some(ac) = &self.active_camera else {
            self.view_cam = None;
            return;
        };
        if self.killed.contains(&ac.entity) {
            self.active_camera = None;
            self.view_cam = None;
            return;
        }
        let Some(e) = scene.entities.get(ac.entity) else {
            self.active_camera = None;
            self.view_cam = None;
            return;
        };
        let mut cam = Camera {
            pos: e.pos,
            yaw: e.angles.y,
            pitch: e.angles.x.clamp(-89.5, 89.5),
            fov: 65.0,
        };
        if let Some(target_name) = &ac.target
            && let TargetResolution::Entities(found) =
                resolve_targets(scene, target_name, Some(ac.entity), None)
            && let Some(&tid) = found.first()
        {
            cam.look_at(scene.entities[tid].pos);
        }
        self.view_cam = Some(cam);
    }

    fn update_held_prop(&mut self, scene: &mut Scene) {
        let Some(held_id) = self.held_prop else {
            return;
        };
        let Some(p_idx) = self.props.iter().position(|p| p.entity == held_id) else {
            self.held_prop = None;
            return;
        };
        if self.killed.contains(&held_id) {
            self.held_prop = None;
            return;
        }
        let eye = self.player_pos + Vec3::Z * self.eye_height;
        let dir = rotation(Vec3::new(self.pitch, self.yaw, 0.0)) * Vec3::X;
        let half = self.props[p_idx].half_extents;
        let offset = self.props[p_idx].center_offset;

        let mut best_dist = PROP_HOLD_DIST;
        for step in (1..=8).rev() {
            let d = PROP_HOLD_DIST * (step as f32 / 8.0);
            let center = eye + dir * d;
            let b = Bounds {
                min: center - half,
                max: center + half,
            };
            if !collides_excluding(scene, b, Some(held_id), None) {
                best_dist = d;
                break;
            }
            best_dist = d;
        }
        let target_pos = eye + dir * best_dist - offset;
        if let Some(e) = scene.entities.get_mut(held_id) {
            e.pos = e.pos.lerp(target_pos, 0.55);
        }
        self.props[p_idx].vel = Vec3::ZERO;
        self.props[p_idx].asleep = false;
    }

    fn update_props(&mut self, scene: &mut Scene, dt: f32) {
        let pbox = player_bounds(self.player_pos, self.height());
        let prop_count = self.props.len();
        for idx in 0..prop_count {
            let entity_id = self.props[idx].entity;
            if self.held_prop == Some(entity_id)
                || self.props[idx].motion_disabled
                || self.killed.contains(&entity_id)
            {
                continue;
            }
            let Some(e_cur) = scene.entities.get(entity_id).cloned() else {
                continue;
            };
            let half = self.props[idx].half_extents;
            let offset = self.props[idx].center_offset;
            let b_cur = Bounds {
                min: e_cur.pos + offset - half,
                max: e_cur.pos + offset + half,
            };

            // Gentle push from moving player on light props.
            if self.props[idx].mass <= 60.0
                && self.player_vel.truncate().length_squared() > 25.0
                && aabb_intersects(pbox, b_cur)
            {
                let push = (b_cur.center() - pbox.center())
                    .truncate()
                    .normalize_or_zero();
                let speed = self.player_vel.truncate().length().min(200.0);
                let factor = (12.0 / self.props[idx].mass.sqrt().max(1.0)).clamp(0.15, 2.0);
                self.props[idx].vel.x += push.x * speed * factor * dt * 6.0;
                self.props[idx].vel.y += push.y * speed * factor * dt * 6.0;
                self.props[idx].asleep = false;
            }

            if self.props[idx].asleep {
                continue;
            }

            self.props[idx].vel.z -= self.gravity * dt;
            let mut pos = e_cur.pos;
            let mut vel = self.props[idx].vel;
            let mut on_ground = false;

            // X sweep
            let dx = vel.x * dt;
            if dx.abs() > 1e-6 {
                let test = Bounds {
                    min: pos + Vec3::X * dx + offset - half,
                    max: pos + Vec3::X * dx + offset + half,
                };
                if !collides_excluding(scene, test, Some(entity_id), None) {
                    pos.x += dx;
                } else {
                    vel.x = -vel.x * 0.28;
                }
            }
            // Y sweep
            let dy = vel.y * dt;
            if dy.abs() > 1e-6 {
                let test = Bounds {
                    min: pos + Vec3::Y * dy + offset - half,
                    max: pos + Vec3::Y * dy + offset + half,
                };
                if !collides_excluding(scene, test, Some(entity_id), None) {
                    pos.y += dy;
                } else {
                    vel.y = -vel.y * 0.28;
                }
            }
            // Z sweep
            let dz = vel.z * dt;
            if dz.abs() > 1e-6 {
                let test = Bounds {
                    min: pos + Vec3::Z * dz + offset - half,
                    max: pos + Vec3::Z * dz + offset + half,
                };
                if !collides_excluding(scene, test, Some(entity_id), None) {
                    pos.z += dz;
                } else {
                    if dz < 0.0 {
                        on_ground = true;
                        let mut lo = 0.0_f32;
                        let mut hi = 1.0_f32;
                        for _ in 0..6 {
                            let mid = (lo + hi) * 0.5;
                            let tb = Bounds {
                                min: pos + Vec3::Z * (dz * mid) + offset - half,
                                max: pos + Vec3::Z * (dz * mid) + offset + half,
                            };
                            if collides_excluding(scene, tb, Some(entity_id), None) {
                                hi = mid;
                            } else {
                                lo = mid;
                            }
                        }
                        pos.z += dz * lo;
                        vel.z = if vel.z.abs() > 60.0 {
                            -vel.z * 0.28
                        } else {
                            0.0
                        };
                        vel.x *= (1.0 - 6.0 * dt).clamp(0.0, 1.0);
                        vel.y *= (1.0 - 6.0 * dt).clamp(0.0, 1.0);
                    } else {
                        vel.z = -vel.z * 0.28;
                    }
                }
            }

            self.props[idx].vel = vel;
            if on_ground && vel.length_squared() < 16.0 {
                self.props[idx].vel = Vec3::ZERO;
                self.props[idx].asleep = true;
            }
            if let Some(e_mut) = scene.entities.get_mut(entity_id) {
                e_mut.pos = pos;
            }
        }
    }

    fn update_triggers(&mut self, scene: &mut Scene, height: f32, dt: f32) {
        let pbox = player_bounds(self.player_pos, height);
        let eye = self.player_pos + Vec3::Z * self.eye_height;
        let cam_fwd = rotation(Vec3::new(self.pitch, self.yaw, 0.0)) * Vec3::X;
        let mut now_inside = Vec::new();
        let mut events = Vec::<(usize, &'static str, Option<usize>)>::new();
        let mut teleports = Vec::<(Option<usize>, Vec3, Vec3)>::new();

        for trig in &mut self.triggers {
            if self.killed.contains(&trig.entity) {
                continue;
            }
            if trig.cooldown > 0.0 {
                trig.cooldown = (trig.cooldown - dt).max(0.0);
            }
            let Some(e) = scene.entities.get(trig.entity) else {
                continue;
            };
            let tbox = scene.bounds(e);
            if trig.disabled {
                trig.player_inside = false;
                continue;
            }

            let inside = aabb_intersects(pbox, tbox);
            if inside {
                now_inside.push(trig.entity);
            }

            match trig.class.as_str() {
                "trigger_once" => {
                    if inside && !trig.player_inside && !trig.fired_once {
                        trig.fired_once = true;
                        events.push((trig.entity, "OnStartTouch", None));
                        events.push((trig.entity, "OnTrigger", None));
                    }
                }
                "trigger_multiple" => {
                    if inside && !trig.player_inside && trig.cooldown <= 0.0 {
                        events.push((trig.entity, "OnStartTouch", None));
                        events.push((trig.entity, "OnTrigger", None));
                        if trig.wait > 0.0 {
                            trig.cooldown = trig.wait;
                        }
                    } else if !inside && trig.player_inside {
                        events.push((trig.entity, "OnEndTouch", None));
                    }
                }
                "trigger_changelevel" => {
                    if inside
                        && !trig.player_inside
                        && let Some(map) =
                            e.property("map").map(str::trim).filter(|s| !s.is_empty())
                    {
                        self.next_level = Some(map.to_owned());
                        events.push((trig.entity, "OnChangeLevel", None));
                        events.push((trig.entity, "OnStartTouch", None));
                    }
                }
                "trigger_teleport" => {
                    if inside
                        && !trig.player_inside
                        && let Some(tname) = clean_opt(e.property("target"))
                        && let TargetResolution::Entities(dests) =
                            resolve_targets(scene, &tname, Some(trig.entity), None)
                        && let Some(&dest_id) = dests.first()
                    {
                        let dest = &scene.entities[dest_id];
                        teleports.push((None, dest.pos, dest.angles));
                        events.push((trig.entity, "OnStartTouch", None));
                    }
                }
                "trigger_push" => {
                    if inside {
                        let push_dir = parse_vec3(e.property("pushdir").unwrap_or("0 0 0"))
                            .map(|a| rotation(a) * Vec3::X)
                            .unwrap_or(Vec3::X);
                        let speed = prop_f32(e, "speed", 100.0);
                        self.player_vel += push_dir * (speed * dt * 4.0);
                        if push_dir.z * speed > 10.0 {
                            self.grounded = false;
                        }
                    }
                }
                "trigger_hurt" => {
                    if inside && trig.cooldown <= 0.0 {
                        let dmg = prop_f32(e, "damage", 10.0).max(0.0);
                        self.health = (self.health - dmg * 0.5).max(1.0);
                        trig.cooldown = 0.5;
                        events.push((trig.entity, "OnHurtPlayer", None));
                    }
                }
                "trigger_look" => {
                    if inside && !trig.fired_once {
                        let fov_dot = prop_f32(e, "FieldOfView", 0.9).clamp(-1.0, 1.0);
                        let look_time = prop_f32(e, "LookTime", 0.5).max(0.0);
                        let looking = clean_opt(e.property("target"))
                            .and_then(|tname| {
                                if let TargetResolution::Entities(dests) =
                                    resolve_targets(scene, &tname, Some(trig.entity), None)
                                {
                                    dests.first().map(|&id| scene.entities[id].pos)
                                } else {
                                    None
                                }
                            })
                            .is_some_and(|tpos| {
                                let dir = (tpos - eye).normalize_or_zero();
                                cam_fwd.dot(dir) >= fov_dot
                            });
                        if looking {
                            trig.look_elapsed += dt;
                            if trig.look_elapsed >= look_time {
                                events.push((trig.entity, "OnTrigger", None));
                                if prop_flags(e) & 128 == 0 {
                                    trig.fired_once = true;
                                } else {
                                    trig.look_elapsed = 0.0;
                                }
                            }
                        } else {
                            trig.look_elapsed = 0.0;
                        }
                    } else if !inside {
                        trig.look_elapsed = 0.0;
                    }
                }
                _ => {
                    if inside && !trig.player_inside {
                        events.push((trig.entity, "OnStartTouch", None));
                        events.push((trig.entity, "OnTrigger", None));
                    } else if !inside && trig.player_inside {
                        events.push((trig.entity, "OnEndTouch", None));
                    }
                }
            }
            trig.player_inside = inside;

            // Check physics props entering/staying in triggers with spawnflags & 8.
            if trig.accepts_props {
                let mut cur_props = Vec::new();
                for p in &mut self.props {
                    if self.killed.contains(&p.entity) {
                        continue;
                    }
                    let Some(pe) = scene.entities.get(p.entity) else {
                        continue;
                    };
                    if aabb_intersects(prop_world_bounds(pe, p), tbox) {
                        cur_props.push(p.entity);
                        let was_in = trig.props_inside.contains(&p.entity);
                        if !was_in {
                            match trig.class.as_str() {
                                "trigger_once" if !trig.fired_once => {
                                    trig.fired_once = true;
                                    events.push((trig.entity, "OnStartTouch", Some(p.entity)));
                                    events.push((trig.entity, "OnTrigger", Some(p.entity)));
                                }
                                "trigger_multiple" => {
                                    events.push((trig.entity, "OnStartTouch", Some(p.entity)));
                                    events.push((trig.entity, "OnTrigger", Some(p.entity)));
                                }
                                "trigger_teleport" => {
                                    if let Some(tname) = clean_opt(e.property("target"))
                                        && let TargetResolution::Entities(dests) = resolve_targets(
                                            scene,
                                            &tname,
                                            Some(trig.entity),
                                            Some(p.entity),
                                        )
                                        && let Some(&dest_id) = dests.first()
                                    {
                                        let dest = &scene.entities[dest_id];
                                        teleports.push((Some(p.entity), dest.pos, dest.angles));
                                    }
                                }
                                _ => {}
                            }
                        }
                        if trig.class == "trigger_push" {
                            let push_dir = parse_vec3(e.property("pushdir").unwrap_or("0 0 0"))
                                .map(|a| rotation(a) * Vec3::X)
                                .unwrap_or(Vec3::X);
                            let speed = prop_f32(e, "speed", 100.0);
                            p.vel += push_dir * (speed * dt * 4.0);
                            p.asleep = false;
                        }
                    }
                }
                trig.props_inside = cur_props;
            }
        }

        self.active_triggers = now_inside;
        for (entity_idx, ev, activator) in events {
            self.io
                .fire_output(entity_idx, ev, activator, self.time, None);
        }
        for (who, pos, angles) in teleports {
            if let Some(pid) = who {
                if let Some(ent) = scene.entities.get_mut(pid) {
                    ent.pos = pos;
                    ent.angles = angles;
                }
                if let Some(p) = self.props.iter_mut().find(|p| p.entity == pid) {
                    p.vel = Vec3::ZERO;
                    p.asleep = false;
                }
            } else {
                self.player_pos = pos;
                self.player_vel = Vec3::ZERO;
                self.yaw = angles.y;
                self.pitch = angles.x.clamp(-89.0, 89.0);
            }
        }
    }

    fn dispatch_ready_events(&mut self, scene: &mut Scene) {
        for _ in 0..MAX_IO_PASSES {
            let ready = self.io.pop_ready(self.time);
            if ready.is_empty() {
                break;
            }
            for ev in ready {
                self.apply_event(scene, ev);
            }
        }
    }

    fn apply_event(&mut self, scene: &mut Scene, ev: PendingEvent) {
        self.io.fired_count = self.io.fired_count.saturating_add(1);
        self.io.push_log(format!(
            "{:.2}s -> {} :: {}({})",
            self.time, ev.target, ev.input, ev.param
        ));
        let targets = resolve_targets(scene, &ev.target, ev.caller, ev.activator);
        match targets {
            TargetResolution::Player => {
                if ev.input.eq_ignore_ascii_case("sethealth")
                    && let Ok(hp) = ev.param.trim().parse::<f32>()
                    && hp.is_finite()
                {
                    self.health = hp.max(1.0);
                }
            }
            TargetResolution::Entities(ids) => {
                for id in ids {
                    if self.killed.contains(&id) {
                        continue;
                    }
                    self.apply_input_to_entity(scene, id, &ev.input, &ev.param, ev.activator);
                }
            }
        }
    }

    fn apply_input_to_entity(
        &mut self,
        scene: &mut Scene,
        id: usize,
        input: &str,
        param: &str,
        activator: Option<usize>,
    ) {
        let cmd = input.to_ascii_lowercase();
        let Some(e) = scene.entities.get(id) else {
            return;
        };
        let class = e.property("classname").unwrap_or("").to_ascii_lowercase();

        // Universal inputs.
        match cmd.as_str() {
            "kill" | "killhierarchy" => {
                self.killed.insert(id);
                if self.held_prop == Some(id) {
                    self.held_prop = None;
                }
                if let Some(ent) = scene.entities.get_mut(id) {
                    ent.hidden = true;
                    ent.solid = false;
                }
                return;
            }
            "enabledraw" => {
                if let Some(ent) = scene.entities.get_mut(id) {
                    ent.hidden = false;
                }
                return;
            }
            "disabledraw" => {
                if let Some(ent) = scene.entities.get_mut(id) {
                    ent.hidden = true;
                }
                return;
            }
            "setparent" => {
                if !param.trim().is_empty()
                    && let TargetResolution::Entities(found) =
                        resolve_targets(scene, param, Some(id), activator)
                    && let Some(&pid) = found.iter().find(|&&p| p != id)
                {
                    self.attach_parent(scene, id, pid);
                }
                return;
            }
            "clearparent" => {
                self.parents.retain(|l| l.child != id);
                return;
            }
            _ => {}
        }

        // Logic VM entities.
        if let Some(pos) = self.logic.iter().position(|(eid, _)| *eid == id) {
            let mut state = self.logic[pos].1.clone();
            state.handle_input(id, input, param, activator, self.time, &mut self.io);
            self.logic[pos].1 = state;
            return;
        }

        // Doors.
        if let Some(door) = self.doors.iter_mut().find(|d| d.entity == id) {
            match cmd.as_str() {
                "open" => {
                    if door.target < 0.5 {
                        door.target = 1.0;
                        door.open_timer = 0.0;
                        self.io
                            .fire_output(id, "OnOpen", activator, self.time, None);
                    }
                }
                "close" => {
                    if door.target > 0.5 {
                        door.target = 0.0;
                        door.open_timer = 0.0;
                        self.io
                            .fire_output(id, "OnClose", activator, self.time, None);
                    }
                }
                "toggle" => {
                    if door.target < 0.5 {
                        door.target = 1.0;
                        self.io
                            .fire_output(id, "OnOpen", activator, self.time, None);
                    } else {
                        door.target = 0.0;
                        self.io
                            .fire_output(id, "OnClose", activator, self.time, None);
                    }
                    door.open_timer = 0.0;
                }
                "lock" => door.locked = true,
                "unlock" => door.locked = false,
                "setposition" => {
                    if let Ok(p) = param.trim().parse::<f32>()
                        && p.is_finite()
                    {
                        door.target = p.clamp(0.0, 1.0);
                    }
                }
                "setspeed" => {
                    if let Ok(s) = param.trim().parse::<f32>()
                        && s.is_finite()
                    {
                        door.speed = s.max(1.0);
                    }
                }
                _ => {}
            }
            return;
        }

        // Buttons.
        if let Some(b_idx) = self.buttons.iter().position(|b| b.entity == id) {
            match cmd.as_str() {
                "press" | "pressin" => self.press_button(b_idx, activator),
                "pressout" => {
                    let btn = &mut self.buttons[b_idx];
                    btn.pressed = false;
                    btn.cooldown = 0.0;
                    self.io.fire_output(id, "OnOut", activator, self.time, None);
                }
                "lock" => self.buttons[b_idx].locked = true,
                "unlock" => self.buttons[b_idx].locked = false,
                _ => {}
            }
            return;
        }

        // Track trains.
        if let Some(t_idx) = self.trains.iter().position(|t| t.entity == id) {
            match cmd.as_str() {
                "startforward" => {
                    let tr = &mut self.trains[t_idx];
                    tr.dir = 1.0;
                    tr.speed = tr.max_speed;
                    if let Some(cur) = tr.current_track {
                        self.trains[t_idx].next_track = self.resolve_next_track(cur, 1.0);
                    }
                }
                "startbackward" => {
                    let tr = &mut self.trains[t_idx];
                    tr.dir = -1.0;
                    tr.speed = tr.max_speed;
                    if let Some(cur) = tr.current_track {
                        self.trains[t_idx].next_track = self.resolve_next_track(cur, -1.0);
                    }
                }
                "reverse" => {
                    let new_dir = -self.trains[t_idx].dir;
                    self.trains[t_idx].dir = new_dir;
                    if let Some(cur) = self.trains[t_idx].current_track {
                        self.trains[t_idx].next_track = self.resolve_next_track(cur, new_dir);
                    }
                }
                "stop" => self.trains[t_idx].speed = 0.0,
                "resume" => self.trains[t_idx].speed = self.trains[t_idx].max_speed,
                "setspeed" => {
                    if let Ok(frac) = param.trim().parse::<f32>()
                        && frac.is_finite()
                    {
                        let max_s = self.trains[t_idx].max_speed;
                        self.trains[t_idx].speed = frac.clamp(0.0, 1.0) * max_s;
                    }
                }
                "setspeedreal" => {
                    if let Ok(s) = param.trim().parse::<f32>()
                        && s.is_finite()
                    {
                        let max_s = self.trains[t_idx].max_speed;
                        self.trains[t_idx].speed = s.clamp(0.0, max_s);
                    }
                }
                "setmaxspeed" => {
                    if let Ok(s) = param.trim().parse::<f32>()
                        && s.is_finite()
                    {
                        self.trains[t_idx].max_speed = s.max(1.0);
                    }
                }
                "teleporttopathtrack" => {
                    if let Some(pt_idx) = self
                        .path_tracks
                        .iter()
                        .position(|pt| pt.name.eq_ignore_ascii_case(param.trim()))
                    {
                        let pos =
                            self.path_tracks[pt_idx].pos + Vec3::Z * self.trains[t_idx].height;
                        if let Some(ent) = scene.entities.get_mut(id) {
                            ent.pos = pos;
                        }
                        self.trains[t_idx].current_track = Some(pt_idx);
                        let dir = self.trains[t_idx].dir;
                        self.trains[t_idx].next_track = self.resolve_next_track(pt_idx, dir);
                    }
                }
                _ => {}
            }
            return;
        }

        // Path tracks.
        if let Some(pt) = self.path_tracks.iter_mut().find(|pt| pt.entity == id) {
            match cmd.as_str() {
                "enablealternatepath" => pt.use_alt = true,
                "disablealternatepath" => pt.use_alt = false,
                "togglealternatepath" => pt.use_alt = !pt.use_alt,
                "enablepath" => pt.disabled = false,
                "disablepath" => pt.disabled = true,
                _ => {}
            }
            return;
        }

        // Brushes and breakables.
        if let Some(br) = self.brushes.iter_mut().find(|b| b.entity == id) {
            if br.is_breakable {
                if cmd == "break" && !br.broken {
                    br.broken = true;
                    if let Some(ent) = scene.entities.get_mut(id) {
                        ent.hidden = true;
                        ent.solid = false;
                    }
                    self.io
                        .fire_output(id, "OnBreak", activator, self.time, None);
                }
            } else {
                match cmd.as_str() {
                    "enable" => {
                        if let Some(ent) = scene.entities.get_mut(id) {
                            ent.hidden = false;
                            ent.solid = br.solidity != 1;
                        }
                    }
                    "disable" => {
                        if let Some(ent) = scene.entities.get_mut(id) {
                            ent.hidden = true;
                            ent.solid = br.solidity == 2;
                        }
                    }
                    "toggle" => {
                        if let Some(ent) = scene.entities.get_mut(id) {
                            ent.hidden = !ent.hidden;
                            ent.solid = if ent.hidden {
                                br.solidity == 2
                            } else {
                                br.solidity != 1
                            };
                        }
                    }
                    _ => {}
                }
            }
            return;
        }

        // Triggers.
        if let Some(tr) = self.triggers.iter_mut().find(|t| t.entity == id) {
            match cmd.as_str() {
                "enable" => tr.disabled = false,
                "disable" => tr.disabled = true,
                "toggle" => tr.disabled = !tr.disabled,
                _ => {}
            }
            return;
        }

        // Physics props.
        if let Some(p) = self.props.iter_mut().find(|p| p.entity == id) {
            match cmd.as_str() {
                "wake" => p.asleep = false,
                "sleep" => {
                    p.asleep = true;
                    p.vel = Vec3::ZERO;
                }
                "enablemotion" => p.motion_disabled = false,
                "disablemotion" => {
                    p.motion_disabled = true;
                    p.vel = Vec3::ZERO;
                }
                "break" => {
                    self.killed.insert(id);
                    if self.held_prop == Some(id) {
                        self.held_prop = None;
                    }
                    if let Some(ent) = scene.entities.get_mut(id) {
                        ent.hidden = true;
                        ent.solid = false;
                    }
                    self.io
                        .fire_output(id, "OnBreak", activator, self.time, None);
                }
                _ => {}
            }
            return;
        }

        // Sparks.
        if let Some(sp) = self.sparks.iter_mut().find(|s| s.entity == id) {
            match cmd.as_str() {
                "sparkonce" => self
                    .io
                    .fire_output(id, "OnSpark", activator, self.time, None),
                "startspark" => {
                    sp.active = true;
                    sp.next_spark = self.time;
                }
                "stopspark" => sp.active = false,
                "togglespark" => {
                    sp.active = !sp.active;
                    sp.next_spark = self.time;
                }
                _ => {}
            }
            return;
        }

        // Special point entities.
        match class.as_str() {
            "point_viewcontrol" => match cmd.as_str() {
                "enable" => {
                    let e = &scene.entities[id];
                    self.active_camera = Some(ActiveCameraState {
                        entity: id,
                        freeze_player: prop_flags(e) & 4 != 0,
                        target: clean_opt(e.property("target")),
                    });
                    self.update_view_camera(scene);
                }
                "disable" if self.active_camera.as_ref().is_some_and(|c| c.entity == id) => {
                    self.active_camera = None;
                    self.view_cam = None;
                }
                _ => {}
            },
            "env_fade" if cmd == "fade" => {
                let e = &scene.entities[id];
                let flags = prop_flags(e);
                let col = parse_color_u8(e.property("rendercolor").unwrap_or("0 0 0"));
                let max_alpha = (prop_f32(e, "renderamt", 255.0) / 255.0).clamp(0.0, 1.0);
                let duration = prop_f32(e, "duration", 2.0).max(0.0);
                let hold = prop_f32(e, "holdtime", 0.0).max(0.0);
                self.fade = Some(FadeState {
                    color: [
                        col[0] as f32 / 255.0,
                        col[1] as f32 / 255.0,
                        col[2] as f32 / 255.0,
                    ],
                    max_alpha,
                    duration,
                    hold,
                    fade_from: flags & 1 != 0,
                    stay_out: flags & 8 != 0,
                    elapsed: 0.0,
                });
                self.io
                    .fire_output(id, "OnBeginFade", activator, self.time, None);
            }
            "env_shake" => {
                let e = &scene.entities[id];
                match cmd.as_str() {
                    "startshake" => {
                        let flags = prop_flags(e);
                        self.shake = Some(ShakeState {
                            origin: e.pos,
                            amplitude: prop_f32(e, "amplitude", 4.0).clamp(0.0, 64.0),
                            frequency: prop_f32(e, "frequency", 2.5).clamp(0.1, 100.0),
                            duration: prop_f32(e, "duration", 1.0).max(0.05),
                            radius: prop_f32(e, "radius", 500.0).max(0.0),
                            global: flags & 1 != 0,
                            elapsed: 0.0,
                        });
                    }
                    "stopshake" => self.shake = None,
                    "amplitude" => {
                        if let Some(sh) = &mut self.shake
                            && let Ok(v) = param.trim().parse::<f32>()
                            && v.is_finite()
                        {
                            sh.amplitude = v.clamp(0.0, 64.0);
                        }
                    }
                    "frequency" => {
                        if let Some(sh) = &mut self.shake
                            && let Ok(v) = param.trim().parse::<f32>()
                            && v.is_finite()
                        {
                            sh.frequency = v.clamp(0.1, 100.0);
                        }
                    }
                    _ => {}
                }
            }
            "point_teleport" if cmd == "teleport" => {
                let tp = &scene.entities[id];
                let pos = tp.pos;
                let angles = tp.angles;
                let tname = clean_opt(tp.property("target")).unwrap_or_else(|| "!player".into());
                match resolve_targets(scene, &tname, Some(id), activator) {
                    TargetResolution::Player => {
                        self.player_pos = pos;
                        self.player_vel = Vec3::ZERO;
                        self.yaw = angles.y;
                        self.pitch = angles.x.clamp(-89.0, 89.0);
                    }
                    TargetResolution::Entities(dests) => {
                        for did in dests {
                            if let Some(ent) = scene.entities.get_mut(did) {
                                ent.pos = pos;
                                ent.angles = angles;
                            }
                            if let Some(p) = self.props.iter_mut().find(|p| p.entity == did) {
                                p.vel = Vec3::ZERO;
                                p.asleep = false;
                            }
                        }
                    }
                }
            }
            "game_text" | "env_message" if matches!(cmd.as_str(), "display" | "showmessage") => {
                let e = &scene.entities[id];
                let text = e.property("message").unwrap_or("").trim();
                if !text.is_empty() {
                    let color = parse_color_u8(e.property("color").unwrap_or("255 255 255"));
                    let x = prop_f32(e, "x", -1.0);
                    let default_y = if class == "env_message" { 0.82 } else { -1.0 };
                    let y = prop_f32(e, "y", default_y);
                    let total = prop_f32(e, "holdtime", 3.0)
                        + prop_f32(e, "fadein", 0.4)
                        + prop_f32(e, "fadeout", 0.6);
                    self.hud_message = Some(HudMessage {
                        text: text.to_owned(),
                        color,
                        x,
                        y,
                        remaining: if total > 0.05 { total } else { 4.0 },
                    });
                }
            }
            "light" | "light_spot" | "light_dynamic" => match cmd.as_str() {
                "turnon" => {
                    if let Some(ent) = scene.entities.get_mut(id) {
                        ent.hidden = false;
                    }
                }
                "turnoff" => {
                    if let Some(ent) = scene.entities.get_mut(id) {
                        ent.hidden = true;
                    }
                }
                "toggle" => {
                    if let Some(ent) = scene.entities.get_mut(id) {
                        ent.hidden = !ent.hidden;
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }

    fn press_button(&mut self, b_idx: usize, activator: Option<usize>) {
        let Some(btn) = self.buttons.get_mut(b_idx) else {
            return;
        };
        let entity_id = btn.entity;
        if btn.locked {
            self.io
                .fire_output(entity_id, "OnUseLocked", activator, self.time, None);
            return;
        }
        if btn.cooldown > 0.0 {
            return;
        }
        btn.pressed = true;
        if btn.wait > 0.0 {
            btn.cooldown = btn.wait;
        }
        self.io
            .fire_output(entity_id, "OnPressed", activator, self.time, None);
        self.io
            .fire_output(entity_id, "OnIn", activator, self.time, None);
    }

    fn handle_interact(&mut self, scene: &Scene) {
        if self.held_prop.take().is_some() {
            return;
        }
        let Some(target) = self.find_interact_target(scene) else {
            return;
        };
        match target {
            InteractTarget::Button(idx) => self.press_button(idx, None),
            InteractTarget::Door(idx) => {
                let Some(door) = self.doors.get_mut(idx) else {
                    return;
                };
                let id = door.entity;
                if door.locked {
                    self.io
                        .fire_output(id, "OnLockedUse", None, self.time, None);
                } else if door.target < 0.5 {
                    door.target = 1.0;
                    door.open_timer = 0.0;
                    self.io.fire_output(id, "OnOpen", None, self.time, None);
                } else {
                    door.target = 0.0;
                    door.open_timer = 0.0;
                    self.io.fire_output(id, "OnClose", None, self.time, None);
                }
            }
            InteractTarget::Prop(idx) => {
                let Some(p) = self.props.get_mut(idx) else {
                    return;
                };
                if p.mass <= PROP_MAX_PICKUP_MASS && !p.motion_disabled {
                    p.asleep = false;
                    p.vel = Vec3::ZERO;
                    let eid = p.entity;
                    self.held_prop = Some(eid);
                    self.io
                        .fire_output(eid, "OnPlayerPickup", None, self.time, None);
                }
            }
        }
    }

    fn throw_held_prop(&mut self, _scene: &Scene) {
        let Some(held_id) = self.held_prop.take() else {
            return;
        };
        let Some(p) = self.props.iter_mut().find(|p| p.entity == held_id) else {
            return;
        };
        let dir = rotation(Vec3::new(self.pitch, self.yaw, 0.0)) * Vec3::X;
        let speed = (520.0 / p.mass.sqrt().max(0.75)).clamp(180.0, 900.0);
        p.vel = dir * speed + self.player_vel * 0.5;
        p.asleep = false;
    }

    fn find_interact_target(&self, scene: &Scene) -> Option<InteractTarget> {
        let eye = self.player_pos + Vec3::Z * self.eye_height;
        let dir = rotation(Vec3::new(self.pitch, self.yaw, 0.0)) * Vec3::X;
        let mut best_ray: Option<(f32, InteractTarget)> = None;
        let mut best_near: Option<(f32, InteractTarget)> = None;

        let mut consider = |b: Bounds, range_near: f32, range_ray: f32, tgt: InteractTarget| {
            if let Some(t) = b.ray(eye, dir)
                && t <= range_ray
                && best_ray.is_none_or(|(bt, _)| t < bt)
            {
                best_ray = Some((t, tgt));
            }
            let closest = eye.clamp(b.min, b.max);
            let dist = closest.distance(eye);
            if dist <= range_near && best_near.is_none_or(|(bd, _)| dist < bd) {
                best_near = Some((dist, tgt));
            }
        };

        for (idx, btn) in self.buttons.iter().enumerate() {
            if self.killed.contains(&btn.entity) {
                continue;
            }
            let Some(e) = scene.entities.get(btn.entity) else {
                continue;
            };
            if e.hidden {
                continue;
            }
            consider(
                scene.bounds(e),
                INTERACT_RANGE,
                INTERACT_RAY,
                InteractTarget::Button(idx),
            );
        }
        for (idx, door) in self.doors.iter().enumerate() {
            if self.killed.contains(&door.entity) {
                continue;
            }
            let Some(e) = scene.entities.get(door.entity) else {
                continue;
            };
            if e.hidden {
                continue;
            }
            consider(
                scene.bounds(e),
                INTERACT_RANGE,
                INTERACT_RAY,
                InteractTarget::Door(idx),
            );
        }
        for (idx, p) in self.props.iter().enumerate() {
            if self.killed.contains(&p.entity) || p.motion_disabled || p.mass > PROP_MAX_PICKUP_MASS
            {
                continue;
            }
            let Some(e) = scene.entities.get(p.entity) else {
                continue;
            };
            if e.hidden {
                continue;
            }
            consider(
                prop_world_bounds(e, p),
                PROP_PICKUP_RANGE,
                PROP_PICKUP_RANGE + 20.0,
                InteractTarget::Prop(idx),
            );
        }

        best_ray.or(best_near).map(|(_, tgt)| tgt)
    }

    fn update_prompt(&mut self, scene: &Scene) {
        if let Some(held_id) = self.held_prop {
            let name = scene
                .entities
                .get(held_id)
                .map(|e| e.name.as_str())
                .unwrap_or("предмет");
            self.prompt = Some(format!("E — отпустить  •  ЛКМ — бросить «{name}»"));
            return;
        }
        self.prompt = self.find_interact_target(scene).and_then(|tgt| match tgt {
            InteractTarget::Button(idx) => {
                let btn = &self.buttons[idx];
                let e = scene.entities.get(btn.entity)?;
                let text = if btn.locked {
                    format!("E — проверить «{}» (заперто)", e.name)
                } else {
                    format!("E — нажать «{}»", e.name)
                };
                Some(text)
            }
            InteractTarget::Door(idx) => {
                let door = &self.doors[idx];
                let e = scene.entities.get(door.entity)?;
                let text = if door.locked {
                    format!("E — проверить «{}» (заперто)", e.name)
                } else {
                    let verb = if door.target < 0.5 {
                        "открыть"
                    } else {
                        "закрыть"
                    };
                    format!("E — {verb} «{}»", e.name)
                };
                Some(text)
            }
            InteractTarget::Prop(idx) => {
                let p = &self.props[idx];
                let e = scene.entities.get(p.entity)?;
                Some(format!("E — взять «{}»", e.name))
            }
        });
    }
}

pub fn player_bounds(pos: Vec3, height: f32) -> Bounds {
    Bounds {
        min: Vec3::new(pos.x - PLAYER_HALF, pos.y - PLAYER_HALF, pos.z),
        max: Vec3::new(pos.x + PLAYER_HALF, pos.y + PLAYER_HALF, pos.z + height),
    }
}

fn prop_world_bounds(e: &Entity, p: &PropBody) -> Bounds {
    let center = e.pos + p.center_offset;
    Bounds {
        min: center - p.half_extents,
        max: center + p.half_extents,
    }
}

fn clean_opt(s: Option<&str>) -> Option<String> {
    s.map(str::trim)
        .filter(|v| !v.is_empty())
        .map(ToOwned::to_owned)
}

fn parse_vec3(s: &str) -> Option<Vec3> {
    let mut vals = s
        .split(|c: char| c.is_ascii_whitespace() || "[](){},".contains(c))
        .filter_map(|t| t.parse::<f32>().ok().filter(|v| v.is_finite()));
    Some(Vec3::new(vals.next()?, vals.next()?, vals.next()?))
}

fn parse_color_u8(s: &str) -> [u8; 3] {
    let mut vals = s
        .split(|c: char| c.is_ascii_whitespace() || "[](){},".contains(c))
        .filter_map(|t| t.parse::<f32>().ok().filter(|v| v.is_finite()));
    let r = vals.next().unwrap_or(255.0).clamp(0.0, 255.0) as u8;
    let g = vals.next().unwrap_or(r as f32).clamp(0.0, 255.0) as u8;
    let b = vals.next().unwrap_or(g as f32).clamp(0.0, 255.0) as u8;
    [r, g, b]
}

fn aabb_intersects(a: Bounds, b: Bounds) -> bool {
    a.min.x < b.max.x
        && a.max.x > b.min.x
        && a.min.y < b.max.y
        && a.max.y > b.min.y
        && a.min.z < b.max.z
        && a.max.z > b.min.z
}

fn collides_excluding(
    scene: &Scene,
    pbox: Bounds,
    exclude_a: Option<usize>,
    exclude_b: Option<usize>,
) -> bool {
    for (idx, e) in scene.entities.iter().enumerate() {
        if Some(idx) == exclude_a || Some(idx) == exclude_b {
            continue;
        }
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

    let n = f0.cross(f1);
    if n.length_squared() < 1e-10 {
        return false;
    }
    let r = e.dot(n.abs());
    let d = n.dot(v0);
    if d.abs() >= r {
        return false;
    }

    for edge in [f0, f1, f2] {
        for axis in 0..3 {
            let sep = match axis {
                0 => Vec3::new(0.0, -edge.z, edge.y),
                1 => Vec3::new(edge.z, 0.0, -edge.x),
                _ => Vec3::new(-edge.y, edge.x, 0.0),
            };
            if sep.length_squared() < 1e-10 {
                continue;
            }
            let p0 = v0.dot(sep);
            let p1 = v1.dot(sep);
            let p2 = v2.dot(sep);
            let rad = e.dot(sep.abs());
            if p0.min(p1).min(p2) >= rad || p0.max(p1).max(p2) <= -rad {
                return false;
            }
        }
    }
    true
}
