//! Headless first-person play simulation, Source 1 Entity I/O runtime and prop physics.
mod cinematic;
pub(crate) mod collision;
pub use cinematic::SecondaryView;
mod direction;
pub use direction::ChoreographyCoverage;
use direction::{Focus, MotionCue, SceneTarget};
mod equipment;
mod facial;
mod gear;
pub use equipment::HeldView;
mod locomotion;
mod templates;
use crate::{
    Bounds, Camera, Entity, Kind, Scene, Vec3,
    anim::{AnimPlayer, MotionLayer, skin_face},
    audio::AudioMixer,
    choreo::{ChoreoEventKind, ChoreoScene, parse_vcd},
    io::{
        IoQueue, LogicEntity, PendingEvent, TargetResolution, entity_targetname, prop_bool,
        prop_f32, prop_flags, prop_i32, resolve_targets,
    },
    npc::{NpcAnimIntent, NpcWorld},
    project::GameSettings,
    rotation,
};
pub use gear::{Inventory, Weapon};
use std::{collections::HashSet, sync::Arc};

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
const INTERACT_RANGE: f32 = 118.0;
const INTERACT_RAY: f32 = 154.0;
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
    pub reload: bool,
    pub slot: u8,
    pub cycle: i8,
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
pub struct SubtitleEntry {
    pub speaker: Option<String>,
    pub text: String,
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
    angles: Vec3,
    facing: i32,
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
    orientation: i32,
    no_pitch: bool,
    initial_target: Option<String>,
}

impl TrainState {
    fn angles_at(&self, tracks: &[PathTrackState], pos: Vec3, previous: Vec3) -> Vec3 {
        if self.orientation == 0 {
            return previous;
        }
        let (Some(start), Some(end)) = (self.current_track, self.next_track) else {
            return previous;
        };
        let (a, b) = (&tracks[start], &tracks[end]);
        let delta = b.pos - a.pos;
        let Some(dir) = delta.try_normalize() else {
            return previous;
        };
        let heading = Vec3::new(
            -dir.z.clamp(-1., 1.).asin().to_degrees(),
            dir.y.atan2(dir.x).to_degrees(),
            0.,
        );
        let face = |track: &PathTrackState, fallback| match track.facing {
            0 => fallback,
            2 => track.angles,
            _ => heading,
        };
        let mut angles = face(a, previous);
        if self.orientation >= 2 {
            let mut t = ((pos - Vec3::Z * self.height - a.pos).dot(delta) / delta.length_squared())
                .clamp(0., 1.);
            if self.orientation == 3 {
                t = t * t * (3. - 2. * t);
            }
            // Interpolate the short arc across 360 degrees.
            let turn = (face(b, angles) - angles).map(|deg| (deg + 180.).rem_euclid(360.) - 180.);
            angles += turn * t;
        }
        if self.no_pitch {
            angles.x = previous.x;
        }
        angles
    }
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
    door: Option<usize>,
    local_travel: Vec3,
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
    accepts_player: bool,
    accepts_npcs: bool,
    npcs_inside: Vec<usize>,
    filter: Option<String>,
}

#[derive(Clone, Debug)]
struct ActiveCameraState {
    entity: usize,
    until: Option<f32>,
    freeze_player: bool,
    target: Option<String>,
    target_attachment: Option<String>,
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

#[derive(Clone, Debug)]
struct AnimEntityState {
    entity: usize,
    face: facial::FaceState,
    mesh_id: usize,
    player: AnimPlayer,
    default_anim: String,
    hold_at_end: bool,
    begun_fired: bool,
    intent: Option<NpcAnimIntent>,
    layers: Vec<MotionLayer>,
    pose: Vec<glam::Mat4>,
}

#[derive(Clone, Debug)]
struct ChoreoRuntime {
    entity: usize,
    scene_file: String,
    scene_data: Option<ChoreoScene>,
    targets: [Option<String>; 8],
    activator: Option<usize>,
    playing: bool,
    paused: bool,
    time: f32,
    next_event: usize,
    active_moves: Vec<(usize, Vec3, f32)>,
    active_looks: Vec<Focus>,
    facial: Vec<facial::FaceCue>,
    motions: Vec<MotionCue>,
}

#[derive(Clone, Debug)]
struct ScriptedSeqRuntime {
    entity: usize,
    actor_name: String,
    play_anim: String,
    post_idle: String,
    move_to: i32,
    active: bool,
    actor: Option<usize>,
    moving: bool,
    anim_timer: f32,
}

#[derive(Clone, Debug)]
struct AmbientState {
    entity: usize,
    message: String,
    volume: f32,
    pitch: f32,
    radius: f32,
    global: bool,
    looping: bool,
    start_silent: bool,
    source_name: Option<String>,
    active: bool,
}

#[derive(Clone, Debug)]
struct SoundscapeState {
    entity: usize,
    name: String,
    radius: f32,
    disabled: bool,
}

#[derive(Clone, Copy, Debug)]
enum InteractTarget {
    Button(usize),
    Door(usize),
    Prop(usize),
    Actor(usize),
}

/// Runtime state that can be transferred between independent Source maps.
/// Entity and asset indices are local to a map and never travel with it.
#[derive(Clone, Debug)]
pub struct Transition {
    pub destination: String,
    pub landmark: Option<(String, Vec3)>,
    health: f32,
    inventory: Inventory,
    yaw: f32,
    pitch: f32,
    velocity: Vec3,
    crouching: bool,
    volume: f32,
}
impl Transition {
    pub fn inventory(&self) -> &Inventory {
        &self.inventory
    }
}

fn landmark(scene: &Scene, name: &str) -> Option<Vec3> {
    scene
        .entities
        .iter()
        .find(|e| {
            e.property("classname")
                .is_some_and(|c| c.eq_ignore_ascii_case("info_landmark"))
                && entity_targetname(e).eq_ignore_ascii_case(name)
        })
        .map(|e| e.pos)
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
    pub inventory: Inventory,
    equipment: equipment::ViewState,
    collision: Arc<collision::CollisionIndex>,
    traversal: locomotion::Traversal,
    pickups: Vec<usize>,
    templates: Vec<templates::Template>,
    spawned_count: usize,
    durability: std::collections::HashMap<usize, f32>,
    pub doors: Vec<DoorState>,
    pub active_triggers: Vec<usize>,
    pub prompt: Option<String>,
    pub next_level: Option<String>,
    change_landmark: Option<String>,
    arrival: bool,
    pub npcs: NpcWorld,
    pub active_goal: Option<String>,
    pub allow_cameras: bool,
    pub io: IoQueue,
    pub audio: AudioMixer,
    pub active_soundscape: Option<String>,
    pub subtitles: Vec<SubtitleEntry>,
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
    anims: Vec<AnimEntityState>,
    choreos: Vec<ChoreoRuntime>,
    directed: HashSet<usize>,
    scripted_seqs: Vec<ScriptedSeqRuntime>,
    ambients: Vec<AmbientState>,
    soundscapes: Vec<SoundscapeState>,
    active_camera: Option<ActiveCameraState>,
    cinematic: cinematic::Cinematic,
    view_cam: Option<Camera>,
    fade: Option<FadeState>,
    shake: Option<ShakeState>,
}

impl Simulation {
    pub fn start(scene: &Scene) -> Self {
        Self::start_with_settings(scene, &GameSettings::default())
    }

    pub fn start_with_settings(scene: &Scene, settings: &GameSettings) -> Self {
        let (player_pos, yaw, pitch) = if let Some(e) = scene.spawn() {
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
        let mut choreos = Vec::new();
        let mut scripted_seqs = Vec::new();
        let mut ambients = Vec::new();
        let mut soundscapes = Vec::new();

        for (entity, e) in scene.entities.iter().enumerate() {
            let class = e.property("classname").unwrap_or("").to_ascii_lowercase();
            let flags = prop_flags(e);

            if let Some(l) = LogicEntity::from_entity(entity, e) {
                logic.push((entity, l));
            }

            if e.kind == Kind::Door {
                let is_rotating =
                    matches!(class.as_str(), "func_door_rotating" | "prop_door_rotating");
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
                let toggle =
                    flags & 32 != 0 && matches!(class.as_str(), "func_door" | "func_door_rotating");
                let wait = if toggle {
                    -1.
                } else {
                    prop_f32(e, "wait", -1.0)
                };
                let locked = flags & 2048 != 0 || prop_bool(e, "locked", false);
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
                    accepts_player: flags & (1 | 2 | 4 | 8 | 32 | 64 | 512) == 0
                        || flags & (1 | 64) != 0,
                    accepts_npcs: flags & (2 | 64) != 0,
                    npcs_inside: Vec::new(),
                    filter: clean_opt(e.property("filtername")),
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
                        angles: e.angles,
                        facing: prop_i32(e, "orientationtype", 1),
                        next: clean_opt(e.property("target")),
                        alt: clean_opt(e.property("altpath")),
                        use_alt: false,
                        disabled: flags & 1 != 0,
                        new_speed: (speed_override > 0.0).then_some(speed_override),
                        teleport: flags & 16 != 0,
                    });
                }
                "func_tracktrain" => {
                    // Hammer's startspeed is the cap, speed is the initial motion.
                    let max_speed = prop_f32(e, "startspeed", 100.0).clamp(1., 8192.);
                    let start_speed = prop_f32(e, "speed", 0.0).clamp(0., max_speed);
                    trains.push(TrainState {
                        entity,
                        current_track: None,
                        next_track: None,
                        speed: start_speed,
                        max_speed,
                        dir: 1.0,
                        height: prop_f32(e, "height", 0.0),
                        orientation: if flags & 16 != 0 {
                            0
                        } else {
                            prop_i32(e, "orientationtype", 1).clamp(0, 3)
                        },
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
                "logic_choreographed_scene" => {
                    let targets =
                        std::array::from_fn(|i| clean_opt(e.property(&format!("target{}", i + 1))));
                    choreos.push(ChoreoRuntime {
                        entity,
                        scene_file: clean_opt(e.property("SceneFile"))
                            .map(|s| {
                                s.replace('\\', "/")
                                    .trim_start_matches('/')
                                    .to_ascii_lowercase()
                            })
                            .unwrap_or_default(),
                        scene_data: None,
                        targets,
                        activator: None,
                        playing: false,
                        paused: false,
                        time: 0.0,
                        next_event: 0,
                        active_moves: Vec::new(),
                        active_looks: Vec::new(),
                        motions: Vec::new(),
                        facial: Vec::new(),
                    });
                }
                "scripted_sequence" => {
                    scripted_seqs.push(ScriptedSeqRuntime {
                        entity,
                        actor_name: clean_opt(e.property("m_iszEntity")).unwrap_or_default(),
                        play_anim: clean_opt(e.property("m_iszPlay")).unwrap_or_default(),
                        post_idle: clean_opt(e.property("m_iszPostIdle")).unwrap_or_default(),
                        move_to: prop_i32(e, "m_fMoveTo", 0),
                        active: false,
                        actor: None,
                        moving: false,
                        anim_timer: 0.0,
                    });
                }
                "ambient_generic" => {
                    let message = clean_opt(e.property("message")).unwrap_or_default();
                    let volume = (prop_f32(e, "health", 10.0) / 10.0).clamp(0.0, 1.0);
                    let pitch = (prop_f32(e, "pitch", 100.0) / 100.0).clamp(0.2, 4.0);
                    let radius = prop_f32(e, "radius", 1250.0).max(64.0);
                    ambients.push(AmbientState {
                        entity,
                        message,
                        volume,
                        pitch,
                        radius,
                        global: flags & 1 != 0,
                        looping: flags & 32 == 0,
                        start_silent: flags & 16 != 0,
                        source_name: clean_opt(e.property("SourceEntityName")),
                        active: false,
                    });
                }
                "env_soundscape" | "env_soundscape_triggerable" => {
                    if let Some(name) = clean_opt(e.property("soundscape")) {
                        soundscapes.push(SoundscapeState {
                            entity,
                            name,
                            radius: prop_f32(e, "radius", -1.0),
                            disabled: prop_bool(e, "StartDisabled", false),
                        });
                    }
                }
                _ => {}
            }
        }

        let collision = Arc::new(collision::CollisionIndex::new(scene));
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
            inventory: Inventory::default(),
            equipment: equipment::ViewState::default(),
            collision: Arc::clone(&collision),
            traversal: locomotion::Traversal::new(scene),
            templates: Vec::new(),
            spawned_count: 0,
            pickups: scene
                .entities
                .iter()
                .enumerate()
                .filter(|(_, e)| gear::can_collect(e))
                .map(|(i, _)| i)
                .collect(),
            durability: Default::default(),
            doors,
            active_triggers: Vec::new(),
            prompt: None,
            next_level: None,
            change_landmark: None,
            arrival: false,
            npcs: NpcWorld::with_collision(scene, collision),
            active_goal: None,
            allow_cameras: !scene.has_staged_intro() || !scene.vcd_scenes.is_empty(),
            io: IoQueue::from_scene(scene),
            audio: AudioMixer::default(),
            active_soundscape: None,
            subtitles: Vec::new(),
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
            anims: Vec::new(),
            choreos,
            directed: HashSet::new(),
            scripted_seqs,
            ambients,
            soundscapes,
            active_camera: None,
            cinematic: Default::default(),
            view_cam: None,
            fade: None,
            shake: None,
        };
        sim.update_prompt(scene);
        sim
    }

    pub fn in_cutscene_camera(&self) -> bool {
        self.active_camera.is_some() || self.intro_active()
    }

    pub fn take_transition(&mut self, scene: &Scene) -> Option<Transition> {
        let destination = self.next_level.take()?;
        let landmark = self
            .change_landmark
            .take()
            .and_then(|name| Some((name.clone(), self.player_pos - landmark(scene, &name)?)));
        Some(Transition {
            destination,
            landmark,
            health: self.health,
            inventory: self.inventory.clone(),
            yaw: self.yaw,
            pitch: self.pitch,
            velocity: self.player_vel,
            crouching: self.crouching,
            volume: self.audio.master_volume,
        })
    }

    /// Check the whole player hull, including map clips and dynamic bodies.
    pub fn can_place_player(&self, scene: &Scene, feet: Vec3, crouching: bool) -> bool {
        let height = if crouching {
            CROUCH_HEIGHT
        } else {
            STAND_HEIGHT
        };
        feet.is_finite()
            && !self
                .collision
                .player(scene, player_bounds(feet, height), None, None)
    }

    /// Apply only to a freshly created simulation. A broken landmark pair
    /// falls back to the new spawn. Don't bounce off a reverse transition
    /// until the player has exited its volume.
    pub fn arrive(&mut self, scene: &Scene, transfer: &Transition) -> bool {
        self.arrival = true;
        self.health = transfer.health;
        self.inventory = transfer.inventory.clone();
        self.audio.master_volume = transfer.volume;
        let mut placed = false;
        if let Some((name, offset)) = &transfer.landmark
            && let Some(anchor) = landmark(scene, name)
        {
            for lift in [0., 0.25, 2., STEP_HEIGHT] {
                let pos = anchor + *offset + Vec3::Z * lift;
                if self.can_place_player(scene, pos, transfer.crouching) {
                    self.player_pos = pos;
                    self.player_vel = transfer.velocity;
                    self.crouching = transfer.crouching;
                    self.eye_height = if transfer.crouching {
                        CROUCH_EYE
                    } else {
                        STAND_EYE
                    };
                    self.yaw = transfer.yaw;
                    self.pitch = transfer.pitch;
                    placed = true;
                    break;
                }
            }
        }
        let bounds = player_bounds(self.player_pos, self.height());
        for t in &mut self.triggers {
            if t.class == "trigger_changelevel"
                && aabb_intersects(bounds, scene.bounds(&scene.entities[t.entity]))
            {
                t.player_inside = true;
            }
        }
        placed
    }

    pub fn release_camera(&mut self) {
        self.end_view_control();
        self.end_intro();
        self.fade = None;
    }

    fn end_view_control(&mut self) {
        if let Some(c) = self.active_camera.take() {
            self.io
                .fire_output(c.entity, "OnEndFollow", None, self.time, None);
        }
        self.view_cam = None;
    }

    pub fn camera(&self, fov: f32) -> Camera {
        let fov = self.view_fov(fov);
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
            self.collect_items(scene);
        }
        if self.health <= 0. {
            return;
        }

        let frozen = self.active_camera.as_ref().is_some_and(|c| c.freeze_player);
        if !frozen {
            self.yaw = input.yaw;
            self.pitch = input.pitch.clamp(-89.0, 89.0);
        }
        if input.toggle_noclip {
            self.noclip = !self.noclip;
            self.traversal.detach();
            self.player_vel = Vec3::ZERO;
            self.grounded = false;
        }
        if input.interact {
            self.handle_interact(scene);
        }
        let mut fire = input;
        if frozen || self.held_prop.is_some() {
            fire.primary_action = false;
        }
        if input.primary_action && self.held_prop.is_some() {
            self.throw_held_prop(scene);
        }

        let total = dt.clamp(0.0, MAX_DT);
        self.update_weapon(scene, fire, total);
        if total > 0.0 {
            let steps = (total / FIXED_STEP).ceil() as usize;
            let h = total / steps as f32;
            for _ in 0..steps {
                self.substep(scene, input, h);
                if self.health <= 0. {
                    break;
                }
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
        self.equipment.advance(scene, &self.inventory, total);
        self.update_prompt(scene);
    }

    fn init_runtime(&mut self, scene: &mut Scene) {
        self.started = true;
        self.prepare_templates(scene);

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

        // Compute offsets in the authored coordinate system before moving
        // platforms to path_track. Otherwise children stay at editor positions.
        for child_id in 0..scene.entities.len() {
            if let Some(pname) = clean_opt(scene.entities[child_id].property("parentname"))
                && let TargetResolution::Entities(found) = resolve_targets(
                    scene,
                    pname.split(',').next().unwrap_or(""),
                    Some(child_id),
                    None,
                )
                && let Some(&parent_id) = found.iter().find(|&&id| id != child_id)
            {
                self.attach_parent(scene, child_id, parent_id);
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
                if let Some(e) = scene.entities.get_mut(entity_id) {
                    e.angles = self.trains[idx].angles_at(&self.path_tracks, pos, e.angles);
                }
                // Spawning at a path node counts as the first passage. In
                // particular, consume single-use outputs before the next car.
                self.io.fire_output(
                    self.path_tracks[cur].entity,
                    "OnPass",
                    Some(entity_id),
                    self.time,
                    None,
                );
            }
        }

        self.update_parents(scene);

        self.npcs.init_runtime(scene, &self.killed);
        // Initialize skeletal animations with per-entity mesh slots when shared.
        let mut used_anim_meshes = HashSet::new();
        for entity_id in 0..scene.entities.len() {
            if self.equipment.register(scene, entity_id) {
                continue;
            }
            let Some(orig_mesh_id) = scene.entities[entity_id].mesh else {
                continue;
            };
            let Some(orig_mesh) = scene.meshes.get(orig_mesh_id) else {
                continue;
            };
            let Some(skel) = orig_mesh.skeleton.clone() else {
                continue;
            };
            let mesh_id = if used_anim_meshes.insert(orig_mesh_id) {
                orig_mesh_id
            } else {
                let cloned = (*orig_mesh.as_ref()).clone();
                let new_id = scene.meshes.len();
                scene.meshes.push(Arc::new(cloned));
                scene.entities[entity_id].mesh = Some(new_id);
                new_id
            };
            let e = &scene.entities[entity_id];
            let default_anim = clean_opt(e.property("DefaultAnim"))
                .or_else(|| clean_opt(e.property("StartingAnimation")))
                .unwrap_or_default();
            let seq = skel
                .find_sequence(&default_anim)
                .or_else(|| skel.idle_sequence())
                .unwrap_or(0);
            let looping = skel.sequences.get(seq).is_some_and(|s| s.looping);
            let hold_at_end = prop_bool(e, "HoldAnimation", false);
            let mut player = AnimPlayer::new(seq, looping && !hold_at_end);
            player.hold_at_end = hold_at_end;
            if prop_bool(e, "RandomAnimation", false)
                && let Some(clip) = skel
                    .sequences
                    .get(seq)
                    .and_then(|s| skel.clips.get(s.clip_index as usize))
                && clip.frame_count > 1
                && clip.fps > 0.1
            {
                let dur = (clip.frame_count - 1) as f32 / clip.fps;
                player.time = ((entity_id as f32 * 0.371).fract()) * dur;
            }
            self.anims.push(AnimEntityState {
                entity: entity_id,
                face: facial::FaceState::default(),
                mesh_id,
                player,
                default_anim,
                hold_at_end,
                begun_fired: false,
                intent: None,
                layers: Vec::new(),
                pose: Vec::new(),
            });
        }

        // Parse .vcd choreography scripts referenced by logic_choreographed_scene.
        for ch in &mut self.choreos {
            if !ch.scene_file.is_empty()
                && let Some(text) = scene.vcd_scenes.get(&ch.scene_file)
                && let Ok(parsed) = parse_vcd(text)
            {
                ch.scene_data = Some(parsed);
            }
        }

        // Start ambient_generic emitters that do not start silent.
        let ambient_starts: Vec<_> = self
            .ambients
            .iter()
            .filter(|a| !a.start_silent && !a.message.is_empty())
            .map(|a| {
                let pos = if a.global {
                    None
                } else {
                    a.source_name
                        .as_deref()
                        .and_then(|sn| {
                            if let TargetResolution::Entities(found) =
                                resolve_targets(scene, sn, Some(a.entity), None)
                            {
                                found.first().map(|&id| scene.entities[id].pos)
                            } else {
                                None
                            }
                        })
                        .or_else(|| scene.entities.get(a.entity).map(|e| e.pos))
                };
                (
                    a.entity,
                    a.message.clone(),
                    a.volume,
                    a.pitch,
                    a.radius,
                    a.looping,
                    pos,
                )
            })
            .collect();
        for (entity_id, msg, vol, pitch, radius, looping, pos) in ambient_starts {
            self.play_sound_ref(
                scene,
                &msg,
                pos,
                Some(entity_id),
                vol,
                pitch,
                radius,
                looping,
                None,
            );
            if let Some(a) = self.ambients.iter_mut().find(|a| a.entity == entity_id) {
                a.active = true;
            }
        }

        // Fire logic_auto OnMapSpawn and OnNewGame at t = 0.
        for i in 0..self.logic.len() {
            let (entity_idx, mut state) = self.logic[i].clone();
            if self.killed.contains(&entity_idx) {
                continue;
            }
            if let LogicEntity::Auto { ref mut fired } = state {
                *fired = true;
                self.io
                    .fire_output(entity_idx, "OnMapSpawn", None, 0., None);
                self.io.fire_output(
                    entity_idx,
                    if self.arrival {
                        "OnMapTransition"
                    } else {
                        "OnNewGame"
                    },
                    None,
                    0.,
                    None,
                );
                self.logic[i].1 = state;
            }
        }
        self.dispatch_ready_events(scene);
        self.update_view_camera(scene);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn play_sound_ref(
        &mut self,
        scene: &Scene,
        sound_ref: &str,
        pos: Option<Vec3>,
        entity: Option<usize>,
        volume: f32,
        pitch: f32,
        radius: f32,
        looping: bool,
        speaker: Option<&str>,
    ) {
        let trimmed = sound_ref.trim();
        if trimmed.is_empty() {
            return;
        }
        let lookup = trimmed.trim_start_matches('#').to_ascii_lowercase();
        let (clip_key, final_vol, final_pitch, db) =
            if let Some(entry) = scene.sound_scripts.get(&lookup) {
                let wave = entry
                    .waves
                    .first()
                    .cloned()
                    .unwrap_or_else(|| lookup.clone());
                (
                    wave,
                    (volume * entry.volume).clamp(0.0, 1.0),
                    (pitch * entry.pitch_min).clamp(0.2, 4.0),
                    entry.sound_level_db,
                )
            } else {
                let key = vformats::soundscript::sound_wave_archive_path(trimmed)
                    .unwrap_or_else(|| lookup.clone());
                (key, volume.clamp(0.0, 1.0), pitch.clamp(0.2, 4.0), 75.0)
            };
        let duration = scene
            .audio_clips
            .get(&clip_key)
            .map(|c| c.duration.max(2.0))
            .unwrap_or(3.5);
        let speech =
            speaker.is_some() || clip_key.starts_with("vo/") || clip_key.starts_with("sound/vo/");
        let voice = self.audio.play(
            clip_key,
            pos,
            radius,
            db,
            final_vol,
            final_pitch,
            looping,
            entity,
        );
        if speech
            && !looping
            && let Some(id) = entity
            && let Some(a) = self.anims.iter_mut().find(|a| a.entity == id)
        {
            a.face.voice = Some(voice);
        }

        if let Some(caption) = scene.captions.get(&lookup) {
            self.push_subtitle(speaker.map(ToOwned::to_owned), caption.clone(), duration);
        }
    }

    fn push_subtitle(&mut self, speaker: Option<String>, text: String, duration: f32) {
        if self.subtitles.len() >= 4 {
            self.subtitles.remove(0);
        }
        self.subtitles.push(SubtitleEntry {
            speaker,
            text,
            remaining: duration.clamp(1.0, 12.0),
        });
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
        self.update_choreos(scene, dt);
        self.update_scripted_seqs(scene, dt);
        self.direct_actors();
        self.update_npcs(scene, dt);
        self.update_anims(scene, dt);
        self.update_audio_world(scene, dt);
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
            self.audio.advance_headless(&scene.audio_clips, dt);
            return;
        }

        let move_fwd = if frozen { 0.0 } else { input.forward };
        let move_right = if frozen { 0.0 } else { input.right };
        let want_jump = !frozen && input.jump;
        let want_crouch = !frozen && input.crouch;

        if want_crouch {
            self.crouching = true;
        } else if self.crouching
            && !self.collision.player(
                scene,
                player_bounds(self.player_pos, STAND_HEIGHT),
                self.held_prop,
                None,
            )
        {
            self.crouching = false;
        }

        let height = self.height();
        if !frozen && self.special_movement(scene, input, dt) {
            self.post_movement(scene, height, dt);
            return;
        }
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
        self.player_vel.z = (self.player_vel.z - self.gravity * dt).max(-1650.);

        self.move_horizontal(scene, Vec3::X * (self.player_vel.x * dt), height);
        self.move_horizontal(scene, Vec3::Y * (self.player_vel.y * dt), height);
        let falling = -self.player_vel.z;
        self.move_vertical(scene, self.player_vel.z * dt, height);
        if self.grounded && falling > 630. {
            self.inventory
                .damage(&mut self.health, (falling - 630.) * 0.16);
        } else if self.player_pos.z < -32768. {
            self.health = 0.;
        }
        self.post_movement(scene, height, dt);
    }

    fn post_movement(&mut self, scene: &mut Scene, height: f32, dt: f32) {
        self.update_held_prop(scene);
        self.update_props(scene, dt);
        self.collect_items(scene);
        self.update_triggers(scene, height, dt);
        self.update_view_camera(scene);
        self.dispatch_ready_events(scene);
        self.audio.advance_headless(&scene.audio_clips, dt);
    }

    fn move_horizontal(&mut self, scene: &Scene, delta: Vec3, height: f32) {
        if delta.length_squared() < 1e-10 {
            return;
        }
        let next = self.player_pos + delta;
        if !self
            .collision
            .player(scene, player_bounds(next, height), self.held_prop, None)
        {
            self.player_pos = next;
            return;
        }
        if self.grounded {
            let raised_origin = self.player_pos + Vec3::Z * STEP_HEIGHT;
            let raised_next = next + Vec3::Z * STEP_HEIGHT;
            if !self.collision.player(
                scene,
                player_bounds(raised_origin, height),
                self.held_prop,
                None,
            ) && !self.collision.player(
                scene,
                player_bounds(raised_next, height),
                self.held_prop,
                None,
            ) {
                let mut lo = 0.0_f32;
                let mut hi = STEP_HEIGHT;
                for _ in 0..7 {
                    let mid = (lo + hi) * 0.5;
                    if self.collision.player(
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
        if self.collision.player(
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
            if self.collision.player(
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
        if !self
            .collision
            .player(scene, player_bounds(next, height), self.held_prop, None)
        {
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
        if self.collision.player(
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
            if self.collision.player(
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
            // A carriage can have walls and a roof above the passenger.
            // Probe the deck under the feet rather than assuming the top
            // of the entire bounding box is the only rideable surface.
            let standing = !self.noclip
                && old_entity.solid
                && old_entity.mesh.is_some()
                && scene
                    .trace_one(entity_id, self.player_pos + Vec3::Z * 4., Vec3::NEG_Z, 7.)
                    .is_some();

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
                if dist <= remaining + 1e-4 {
                    pos = target_pos;
                    new_angles = self.trains[idx].angles_at(&self.path_tracks, pos, new_angles);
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
                    new_angles = self.trains[idx].angles_at(&self.path_tracks, pos, new_angles);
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
                if standing {
                    let turn = rotation(new_angles) * rotation(old_entity.angles).inverse();
                    let candidate = pos + turn * (self.player_pos - old_pos);
                    if !self.collision.player(
                        scene,
                        player_bounds(candidate, self.height()),
                        Some(entity_id),
                        self.held_prop,
                    ) {
                        self.player_pos = candidate;
                        self.yaw +=
                            (new_angles.y - old_entity.angles.y + 180.).rem_euclid(360.) - 180.;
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
        // The list is parent-first. Walk it backwards to reject cycles
        // before editing an existing attachment.
        let mut ancestor = parent;
        for link in self.parents.iter().rev() {
            if link.child == ancestor {
                ancestor = link.parent;
                if ancestor == child {
                    return;
                }
            }
        }
        let door = self.doors.iter().position(|d| d.entity == child);
        let (base, angles) = door.map_or((child_e.pos, child_e.angles), |i| {
            (self.doors[i].closed_pos, self.doors[i].closed_angles)
        });
        let local_pos = inv * (base - parent_e.pos);
        let local_angles = angles - parent_e.angles;
        let local_travel = inv * child_e.travel;
        self.parents.retain(|l| l.child != child);
        // A child may appear earlier than its parent in the BSP. Move
        // the affected subtree after the new link, preserving its order.
        let mut descendants = Vec::new();
        if self.parents.iter().any(|l| l.parent == child) {
            let mut subtree = HashSet::from([child]);
            self.parents.retain(|l| {
                if subtree.contains(&l.parent) {
                    subtree.insert(l.child);
                    descendants.push(l.clone());
                    false
                } else {
                    true
                }
            });
        }
        self.parents.push(ParentLink {
            child,
            parent,
            local_pos,
            local_angles,
            door,
            local_travel,
        });
        self.parents.extend(descendants);
    }

    fn update_parents(&mut self, scene: &mut Scene) {
        for link in &self.parents {
            if self.killed.contains(&link.child) || self.killed.contains(&link.parent) {
                continue;
            }
            let Some((base, angles)) = scene.entities.get(link.parent).map(|e| (e.pos, e.angles))
            else {
                continue;
            };
            if let Some(c) = scene.entities.get_mut(link.child) {
                let transform = rotation(angles);
                c.pos = base + transform * link.local_pos;
                c.angles = angles + link.local_angles;
                // Keep the closed pivot in world space too, so ClearParent
                // during a slide does not snap back to the map's origin.
                if let Some(door) = link.door.and_then(|i| self.doors.get_mut(i)) {
                    door.closed_pos = c.pos;
                    door.closed_angles = c.angles;
                    c.travel = transform * link.local_travel;
                    if door.is_rotating {
                        c.angles += door.rotate_delta * door.progress;
                    } else {
                        c.pos += c.travel * door.progress;
                    }
                }
            }
        }
    }

    fn update_effects(&mut self, dt: f32) {
        self.update_cinematic();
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
        if self
            .active_camera
            .as_ref()
            .and_then(|c| c.until)
            .is_some_and(|t| self.time >= t)
        {
            self.end_view_control();
        }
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
            pitch: cinematic::normalized_pitch(e.angles.x),
            fov: 65.0,
        };
        if prop_flags(e) & 2 != 0 {
            cam.look_at(self.player_pos + Vec3::Z * self.eye_height);
        } else if let Some(target_name) = &ac.target {
            match resolve_targets(scene, target_name, Some(ac.entity), None) {
                TargetResolution::Player => {
                    cam.look_at(self.player_pos + Vec3::Z * self.eye_height)
                }
                TargetResolution::Entities(ids) => {
                    if let Some(tid) = ids.into_iter().find(|id| !self.killed.contains(id)) {
                        if let Some(name) = &ac.target_attachment {
                            if let Some(transform) = self.attachment(scene, tid, name) {
                                cam.look_at(transform.transform_point3(Vec3::ZERO));
                            }
                        } else {
                            cam.look_at(scene.entities[tid].pos);
                        }
                    }
                }
            }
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
            if !self.collision.body(scene, b, Some(held_id), None) {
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
                if !self.collision.body(scene, test, Some(entity_id), None) {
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
                if !self.collision.body(scene, test, Some(entity_id), None) {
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
                if !self.collision.body(scene, test, Some(entity_id), None) {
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
                            if self.collision.body(scene, tb, Some(entity_id), None) {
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

            let passes = |activator| {
                trig.filter
                    .as_deref()
                    .is_none_or(|name| crate::io::passes_filter(scene, name, activator))
            };
            let inside = trig.accepts_player && aabb_intersects(pbox, tbox) && passes(None);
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
                        && prop_flags(e) & 2 == 0
                        && self.next_level.is_none()
                        && let Some(map) =
                            e.property("map").map(str::trim).filter(|s| !s.is_empty())
                    {
                        self.next_level = Some(map.to_owned());
                        self.change_landmark = clean_opt(e.property("landmark"));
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
                        self.inventory.damage(&mut self.health, dmg * 0.5);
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
                    if !pe.hidden
                        && aabb_intersects(prop_world_bounds(pe, p), tbox)
                        && passes(Some(p.entity))
                    {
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
                for &old in &trig.props_inside {
                    if !cur_props.contains(&old) {
                        events.push((trig.entity, "OnEndTouch", Some(old)));
                    }
                }
                trig.props_inside = cur_props;
            }
            if trig.accepts_npcs {
                let mut current = Vec::new();
                for npc in &self.npcs.agents {
                    let id = npc.entity;
                    let Some(ent) = scene.entities.get(id) else {
                        continue;
                    };
                    if self.killed.contains(&id)
                        || ent.hidden
                        || !aabb_intersects(player_bounds(ent.pos, 68.), tbox)
                        || !passes(Some(id))
                    {
                        continue;
                    }
                    current.push(id);
                    if !trig.npcs_inside.contains(&id) && !trig.fired_once {
                        events.push((trig.entity, "OnStartTouch", Some(id)));
                        if trig.cooldown <= 0. {
                            events.push((trig.entity, "OnTrigger", Some(id)));
                            trig.cooldown = trig.wait.max(0.);
                            trig.fired_once = trig.class == "trigger_once";
                        }
                    }
                }
                for &old in &trig.npcs_inside {
                    if !current.contains(&old) {
                        events.push((trig.entity, "OnEndTouch", Some(old)));
                    }
                }
                trig.npcs_inside = current;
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
                    self.health = hp.clamp(0., 999.);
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
        if matches!(
            cmd.as_str(),
            "forcespawn" | "spawn" | "forcespawnatentityorigin"
        ) {
            if class == "point_template" {
                self.emit_template(scene, id, None, activator);
                return;
            }
            if class == "env_entity_maker" {
                let name = e.property("EntityTemplate").unwrap_or("");
                let at = if cmd == "forcespawnatentityorigin" {
                    scene
                        .entities
                        .iter()
                        .find(|ent| entity_targetname(ent).eq_ignore_ascii_case(param))
                        .map_or(e.pos, |ent| ent.pos)
                } else {
                    e.pos
                };
                let Some(template) = scene.entities.iter().position(|ent| {
                    !name.is_empty() && entity_targetname(ent).eq_ignore_ascii_case(name)
                }) else {
                    return;
                };
                if self.emit_template(scene, template, Some(at), activator) {
                    self.io
                        .fire_output(id, "OnEntitySpawned", activator, self.time, None);
                }
                return;
            }
        }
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
                if param.trim().is_empty() {
                    self.parents.retain(|l| l.child != id);
                    return;
                }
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

        if class.starts_with("filter_") && cmd == "testactivator" {
            crate::io::handle_filter_test(scene, id, activator, self.time, &mut self.io);
            return;
        }
        if self
            .npcs
            .handle_input(scene, id, &class, &cmd, param, &self.killed)
        {
            return;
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
                "changelevel" if tr.class == "trigger_changelevel" && !tr.disabled => {
                    if let Some(map) = clean_opt(e.property("map")) {
                        self.next_level = Some(map);
                        self.change_landmark = clean_opt(e.property("landmark"));
                        self.io
                            .fire_output(id, "OnChangeLevel", activator, self.time, None);
                    }
                }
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
            "script_intro" => self.cinematic_input(scene, id, &cmd, param),
            "env_zoom" => self.zoom_input(&scene.entities[id], &cmd),
            "point_viewcontrol" => match cmd.as_str() {
                "enable" if self.allow_cameras => {
                    let e = &scene.entities[id];
                    self.active_camera = Some(ActiveCameraState {
                        entity: id,
                        until: {
                            let wait = prop_f32(e, "wait", 0.);
                            (wait > 0. && prop_flags(e) & 8 == 0).then_some(self.time + wait)
                        },
                        freeze_player: prop_flags(e) & 4 != 0,
                        target: clean_opt(e.property("target")),
                        target_attachment: clean_opt(e.property("targetattachment")),
                    });
                    self.update_view_camera(scene);
                }
                "disable" if self.active_camera.as_ref().is_some_and(|c| c.entity == id) => {
                    self.end_view_control();
                }
                "settarget" | "settargetattachment"
                    if self.active_camera.as_ref().is_some_and(|c| c.entity == id) =>
                {
                    if let Some(cam) = &mut self.active_camera {
                        if cmd == "settarget" {
                            cam.target = clean_opt(Some(param));
                        } else {
                            cam.target_attachment = clean_opt(Some(param));
                        }
                    }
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
                let message = e.property("message").unwrap_or("").trim();
                let text = scene
                    .captions
                    .get(&format!(
                        "title:{}",
                        message.trim_start_matches('#').to_ascii_lowercase()
                    ))
                    .map_or(message, String::as_str);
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
            "logic_choreographed_scene" => {
                if let Some(ch) = self.choreos.iter_mut().find(|c| c.entity == id) {
                    match cmd.as_str() {
                        "start" => {
                            if ch.scene_data.is_none()
                                && !ch.scene_file.is_empty()
                                && let Some(text) = scene.vcd_scenes.get(&ch.scene_file)
                                && let Ok(parsed) = parse_vcd(text)
                            {
                                ch.scene_data = Some(parsed);
                            }
                            ch.playing = true;
                            ch.activator = activator;
                            ch.motions.clear();
                            ch.facial.clear();
                            ch.paused = false;
                            ch.time = 0.0;
                            ch.next_event = 0;
                            ch.active_moves.clear();
                            ch.active_looks.clear();
                            self.io
                                .fire_output(id, "OnStart", activator, self.time, None);
                        }
                        "pause" => ch.paused = true,
                        "resume" => ch.paused = false,
                        "cancel" | "cancelatnextinterrupt" if ch.playing => {
                            ch.playing = false;
                            ch.motions.clear();
                            ch.facial.clear();
                            ch.paused = false;
                            ch.active_moves.clear();
                            ch.active_looks.clear();
                            self.io
                                .fire_output(id, "OnCanceled", activator, self.time, None);
                        }
                        _ => {}
                    }
                }
            }
            "scripted_sequence" => {
                if let Some(ss_idx) = self.scripted_seqs.iter().position(|s| s.entity == id) {
                    match cmd.as_str() {
                        "beginsequence" | "movetoposition" => {
                            let actor_name = self.scripted_seqs[ss_idx].actor_name.clone();
                            let move_to = self.scripted_seqs[ss_idx].move_to;
                            let actor = self.resolve_actor(scene, &actor_name, None);
                            if let Some(aid) = actor {
                                self.npcs.set_scripted(aid, true);
                                if move_to == 4 {
                                    let target_pos = scene.entities[id].pos;
                                    let target_yaw = scene.entities[id].angles.y;
                                    scene.entities[aid].pos = target_pos;
                                    scene.entities[aid].angles.y = target_yaw;
                                }
                                let play_anim = self.scripted_seqs[ss_idx].play_anim.clone();
                                let ss = &mut self.scripted_seqs[ss_idx];
                                ss.active = true;
                                ss.actor = Some(aid);
                                ss.moving = matches!(move_to, 1 | 2);
                                ss.anim_timer = 0.0;
                                if !ss.moving && !play_anim.is_empty() {
                                    self.set_entity_animation(scene, aid, &play_anim);
                                }
                                self.io.fire_output(
                                    id,
                                    "OnBeginSequence",
                                    Some(aid),
                                    self.time,
                                    None,
                                );
                            }
                        }
                        "cancelsequence" => {
                            let ss = &mut self.scripted_seqs[ss_idx];
                            if ss.active {
                                let act = ss.actor;
                                if let Some(aid) = act {
                                    self.npcs.set_scripted(aid, false);
                                }
                                ss.active = false;
                                ss.moving = false;
                                self.io
                                    .fire_output(id, "OnCancelSequence", act, self.time, None);
                            }
                        }
                        _ => {}
                    }
                }
            }
            "ambient_generic" => {
                if let Some(a_idx) = self.ambients.iter().position(|a| a.entity == id) {
                    match cmd.as_str() {
                        "playsound" => {
                            let (msg, vol, pitch, radius, looping, global, src_name) = {
                                let a = &mut self.ambients[a_idx];
                                a.active = true;
                                (
                                    a.message.clone(),
                                    a.volume,
                                    a.pitch,
                                    a.radius,
                                    a.looping,
                                    a.global,
                                    a.source_name.clone(),
                                )
                            };
                            let pos = if global {
                                None
                            } else {
                                src_name
                                    .as_deref()
                                    .and_then(|sn| self.resolve_actor(scene, sn, None))
                                    .map(|aid| scene.entities[aid].pos)
                                    .or_else(|| scene.entities.get(id).map(|e| e.pos))
                            };
                            self.audio.stop_entity(id);
                            self.play_sound_ref(
                                scene,
                                &msg,
                                pos,
                                Some(id),
                                vol,
                                pitch,
                                radius,
                                looping,
                                None,
                            );
                        }
                        "stopsound" => {
                            self.ambients[a_idx].active = false;
                            self.audio.stop_entity(id);
                        }
                        "togglesound" => {
                            let is_active = self.ambients[a_idx].active;
                            if is_active {
                                self.ambients[a_idx].active = false;
                                self.audio.stop_entity(id);
                            } else {
                                self.apply_input_to_entity(scene, id, "PlaySound", "", activator);
                            }
                        }
                        "volume" => {
                            if let Ok(v) = param.trim().parse::<f32>()
                                && v.is_finite()
                            {
                                let nv = (v / 10.0).clamp(0.0, 1.0);
                                self.ambients[a_idx].volume = nv;
                                self.audio.set_entity_volume(id, nv);
                            }
                        }
                        "pitch" => {
                            if let Ok(p) = param.trim().parse::<f32>()
                                && p.is_finite()
                            {
                                let np = (p / 100.0).clamp(0.2, 4.0);
                                self.ambients[a_idx].pitch = np;
                                self.audio.set_entity_pitch(id, np);
                            }
                        }
                        "fadein" => {
                            let dur = param.trim().parse::<f32>().unwrap_or(1.0).max(0.0);
                            let tgt = self.ambients[a_idx].volume;
                            self.audio.fade_entity(id, tgt, dur);
                        }
                        "fadeout" => {
                            let dur = param.trim().parse::<f32>().unwrap_or(1.0).max(0.0);
                            self.audio.fade_entity(id, 0.0, dur);
                            self.ambients[a_idx].active = false;
                        }
                        _ => {}
                    }
                }
            }
            "env_soundscape" | "env_soundscape_triggerable" => {
                if let Some(sc) = self.soundscapes.iter_mut().find(|s| s.entity == id) {
                    match cmd.as_str() {
                        "enable" => sc.disabled = false,
                        "disable" => sc.disabled = true,
                        "toggle" => sc.disabled = !sc.disabled,
                        _ => {}
                    }
                }
            }
            _ => {}
        }

        // Skeletal animation inputs on prop_dynamic / animated entities.
        if let Some(a_idx) = self.anims.iter().position(|a| a.entity == id) {
            match cmd.as_str() {
                "setanimation" => {
                    let mesh_id = self.anims[a_idx].mesh_id;
                    if let Some(skel) = scene.meshes.get(mesh_id).and_then(|m| m.skeleton.as_ref())
                        && let Some(seq) = skel.find_sequence(param)
                    {
                        let looping = skel.sequences[seq].looping && !self.anims[a_idx].hold_at_end;
                        self.anims[a_idx].player.set_sequence(seq, looping, 0.2);
                        self.anims[a_idx].begun_fired = true;
                        self.io
                            .fire_output(id, "OnAnimationBegun", activator, self.time, None);
                    }
                }
                "setdefaultanimation" => {
                    self.anims[a_idx].default_anim = param.trim().to_owned();
                }
                "setplaybackrate" => {
                    if let Ok(r) = param.trim().parse::<f32>()
                        && r.is_finite()
                    {
                        self.anims[a_idx].player.rate = r.clamp(0.0, 10.0);
                    }
                }
                "setposeparameter" => {
                    if let Some((pname, pval)) = param.split_once(' ')
                        && let Ok(v) = pval.trim().parse::<f32>()
                    {
                        self.anims[a_idx].player.set_pose_param(pname.trim(), v);
                    }
                }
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
                _ => {}
            }
        }
    }

    fn set_entity_animation(&mut self, scene: &Scene, entity_id: usize, seq_name: &str) {
        if let Some(a_idx) = self.anims.iter().position(|a| a.entity == entity_id) {
            let mesh_id = self.anims[a_idx].mesh_id;
            if let Some(skel) = scene.meshes.get(mesh_id).and_then(|m| m.skeleton.as_ref())
                && let Some(seq) = skel.find_sequence(seq_name)
            {
                let looping = skel.sequences[seq].looping && !self.anims[a_idx].hold_at_end;
                self.anims[a_idx].player.set_sequence(seq, looping, 0.2);
                self.anims[a_idx].begun_fired = true;
                self.io
                    .fire_output(entity_id, "OnAnimationBegun", None, self.time, None);
            }
        }
    }

    fn update_npcs(&mut self, scene: &mut Scene, dt: f32) {
        let eye = self.player_pos + Vec3::Z * self.eye_height;
        let forward = rotation(Vec3::new(self.pitch, self.yaw, 0.)) * Vec3::X;
        let effects = self
            .npcs
            .step(scene, &self.killed, self.player_pos, eye, forward, dt);
        for (entity, output, actor) in effects.io_events {
            self.io.fire_output(entity, &output, actor, self.time, None);
        }
        self.active_goal = effects.active_goal;
        if !self.noclip {
            self.player_vel += effects.player_push;
            self.inventory
                .damage(&mut self.health, effects.player_damage);
            if effects.player_damage > 0. {
                self.inventory.attacker = effects.attack_origin;
            }
        }
        for (speaker, text, duration) in effects.subtitles {
            self.push_subtitle(speaker, text, duration);
        }
        for (id, intent) in effects.anim_requests {
            let Some(a) = self.anims.iter_mut().find(|a| a.entity == id) else {
                continue;
            };
            if a.intent == Some(intent) || intent == NpcAnimIntent::Scripted {
                continue;
            }
            a.intent = Some(intent);
            let Some(skel) = scene.meshes[a.mesh_id].skeleton.as_ref() else {
                continue;
            };
            let candidates: &[&str] = match intent {
                NpcAnimIntent::Idle => {
                    &[&a.default_anim, "ACT_IDLE", "idle", "idle01", "idle_all_01"]
                }
                NpcAnimIntent::Walk => &["ACT_WALK", "walk", "walk_all"],
                NpcAnimIntent::Run => &["ACT_RUN", "run", "run_all"],
                NpcAnimIntent::Alert => &["ACT_IDLE_ANGRY", "idle_alert"],
                NpcAnimIntent::Shoot => &["ACT_RANGE_ATTACK1", "shoot", "fire", "attack"],
                NpcAnimIntent::Strike => &["ACT_MELEE_ATTACK1", "swing", "attack", "melee"],
                NpcAnimIntent::Scripted => continue,
            };
            if let Some(seq) = candidates.iter().find_map(|n| skel.find_sequence(n)) {
                a.player.set_sequence(seq, true, 0.18);
            }
        }
    }
    fn update_anims(&mut self, scene: &mut Scene, dt: f32) {
        let mut done_events = Vec::new();
        let mut begun_events = Vec::new();
        let eye = self.view_cam.map_or(self.player_pos, |v| v.pos);
        for a in &mut self.anims {
            if self.killed.contains(&a.entity) {
                continue;
            }
            let Some(mesh_arc) = scene.meshes.get_mut(a.mesh_id) else {
                continue;
            };
            let Some(skel) = mesh_arc.skeleton.clone() else {
                continue;
            };
            if !a.begun_fired {
                a.begun_fired = true;
                begun_events.push(a.entity);
            }
            let finished = a.player.advance(dt, &skel);
            if !self.cinematic.seeking {
                a.pose = a.player.sample_layers(&skel, &a.layers);
                let mesh = Arc::make_mut(mesh_arc);
                let face = skel.face.as_ref().filter(|_| {
                    scene.entities.get(a.entity).is_some_and(|e| {
                        !e.hidden
                            && (e.pos.distance_squared(eye) < 1200. * 1200.
                                || !a.face.layers.is_empty())
                    })
                });
                let weights = face
                    .map(|face| {
                        a.face
                            .sample(face, a.entity, self.time, &self.audio, &scene.audio_clips)
                    })
                    .unwrap_or_default();
                mesh.bounds = skin_face(&skel, &a.pose, &mut mesh.vertices, &weights);
                mesh.version = mesh.version.wrapping_add(1);
            }
            if finished {
                done_events.push(a.entity);
                if !a.hold_at_end
                    && !a.default_anim.is_empty()
                    && let Some(seq) = skel.find_sequence(&a.default_anim)
                {
                    let looping = skel.sequences[seq].looping;
                    a.player.set_sequence(seq, looping, 0.2);
                }
            }
        }
        for id in begun_events {
            self.io
                .fire_output(id, "OnAnimationBegun", None, self.time, None);
        }
        for id in done_events {
            self.io
                .fire_output(id, "OnAnimationDone", None, self.time, None);
        }
    }

    fn update_choreos(&mut self, scene: &mut Scene, dt: f32) {
        let count = self.choreos.len();
        for idx in 0..count {
            if !self.choreos[idx].playing
                || self.choreos[idx].paused
                || self.killed.contains(&self.choreos[idx].entity)
            {
                continue;
            }
            self.choreos[idx].time += dt;
            let ch_entity = self.choreos[idx].entity;
            let ch_time = self.choreos[idx].time;
            self.choreos[idx]
                .motions
                .retain(|cue| cue.end > ch_time && !self.killed.contains(&cue.actor));
            self.choreos[idx]
                .facial
                .retain(|cue| cue.end > ch_time && !self.killed.contains(&cue.actor));
            self.choreos[idx]
                .active_looks
                .retain(|look| look.until > ch_time && !self.killed.contains(&look.actor));
            let mut to_dispatch = Vec::new();
            let mut duration = 0.0f32;

            if let Some(data) = &self.choreos[idx].scene_data {
                duration = data.duration;
                let mut next = self.choreos[idx].next_event;
                while next < data.events.len() && data.events[next].start <= ch_time + 1e-4 {
                    to_dispatch.push(data.events[next].clone());
                    next += 1;
                }
                self.choreos[idx].next_event = next;
            }

            for ev in to_dispatch {
                let actor_id = self.resolve_actor(scene, &ev.actor, Some(&self.choreos[idx]));
                if let Some(actor) = actor_id
                    && !ev.flexes.is_empty()
                    && self.choreos[idx].facial.len() < 128
                {
                    self.choreos[idx].facial.push(facial::FaceCue {
                        actor,
                        start: ev.start,
                        end: if ev.end > ev.start { ev.end } else { duration },
                        tracks: ev.flexes.clone(),
                    });
                }
                match ev.kind {
                    ChoreoEventKind::Speak => {
                        let pos = actor_id.map(|id| scene.entities[id].pos);
                        let speaker = (!ev.actor.is_empty() && !ev.actor.starts_with('!'))
                            .then_some(ev.actor.as_str());
                        self.play_sound_ref(
                            scene, &ev.param, pos, actor_id, 1.0, 1.0, 1250.0, false, speaker,
                        );
                    }
                    ChoreoEventKind::Sequence | ChoreoEventKind::Gesture => {
                        if let Some(aid) = actor_id
                            && let Some(cue) = Self::motion_cue(scene, aid, &ev)
                            && cue.end > ch_time
                        {
                            let motions = &mut self.choreos[idx].motions;
                            // Keep independent head and hand gestures together.
                            // A second full-body sequence replaces its predecessor.
                            motions.retain(|m| {
                                m.actor != aid
                                    || (m.gesture != cue.gesture)
                                    || (cue.gesture && m.sequence != cue.sequence)
                            });
                            if motions
                                .iter()
                                .filter(|m| m.actor == aid && m.gesture)
                                .count()
                                >= 8
                                && cue.gesture
                                && let Some(i) =
                                    motions.iter().position(|m| m.actor == aid && m.gesture)
                            {
                                motions.remove(i);
                            }
                            motions.push(cue);
                        }
                    }
                    ChoreoEventKind::LookAt | ChoreoEventKind::Face => {
                        if let Some(actor) = actor_id
                            && let Some(target) = self.focus_target(scene, &ev.param, idx)
                        {
                            let until = if ev.end > ev.start { ev.end } else { duration };
                            self.choreos[idx]
                                .active_looks
                                .retain(|look| look.actor != actor);
                            self.choreos[idx].active_looks.push(Focus {
                                actor,
                                target,
                                until,
                            });
                        }
                    }
                    ChoreoEventKind::MoveTo => {
                        if let Some(aid) = actor_id
                            && let Some(tid) =
                                self.resolve_actor(scene, &ev.param, Some(&self.choreos[idx]))
                        {
                            let speed = if ev.param2.eq_ignore_ascii_case("run") {
                                160.0
                            } else {
                                75.0
                            };
                            let dest = scene.entities[tid].pos;
                            self.choreos[idx]
                                .active_moves
                                .retain(|(id, _, _)| *id != aid);
                            self.choreos[idx].active_moves.push((aid, dest, speed));
                        }
                    }
                    ChoreoEventKind::FireTrigger => {
                        let num = ev.param.trim().parse::<u32>().unwrap_or(1).clamp(1, 16);
                        let out_name = format!("OnTrigger{num}");
                        self.io
                            .fire_output(ch_entity, &out_name, actor_id, self.time, None);
                    }
                    ChoreoEventKind::FlexAnimation | ChoreoEventKind::Generic => {}
                }
            }

            // Advance active MoveTo targets.
            let mut keep_moves = Vec::new();
            let moves = std::mem::take(&mut self.choreos[idx].active_moves);
            for (aid, dest, speed) in moves {
                if self.killed.contains(&aid) {
                    continue;
                }
                if let Some(ent) = scene.entities.get_mut(aid) {
                    let delta = dest - ent.pos;
                    let flat = Vec3::new(delta.x, delta.y, 0.0);
                    let dist = flat.length();
                    if dist > 2.0 {
                        let step = (speed * dt).min(dist);
                        let dir = flat / dist;
                        ent.pos += dir * step;
                        ent.angles.y = dir.y.atan2(dir.x).to_degrees();
                        keep_moves.push((aid, dest, speed));
                    } else {
                        ent.pos.x = dest.x;
                        ent.pos.y = dest.y;
                    }
                }
            }
            self.choreos[idx].active_moves = keep_moves;

            // Advance active LookAt / Face targets.
            for focus in &self.choreos[idx].active_looks {
                let target_pos = match focus.target {
                    SceneTarget::Player if self.intro_active() && self.view_cam.is_some() => {
                        self.view_cam.unwrap().pos
                    }
                    SceneTarget::Player => self.player_pos + Vec3::Z * self.eye_height,
                    SceneTarget::Entity(id) if !self.killed.contains(&id) => scene.entities[id].pos,
                    _ => continue,
                };
                if let Some(ent) = scene.entities.get_mut(focus.actor) {
                    let d = target_pos - ent.pos;
                    if d.x.abs() > 1e-3 || d.y.abs() > 1e-3 {
                        let target_yaw = d.y.atan2(d.x).to_degrees();
                        let diff = (target_yaw - ent.angles.y + 180.0).rem_euclid(360.0) - 180.0;
                        let max_turn = 180.0 * dt;
                        ent.angles.y += diff.clamp(-max_turn, max_turn);
                    }
                }
            }

            if ch_time >= duration + 1e-4
                && self.choreos[idx].active_moves.is_empty()
                && self.choreos[idx].motions.is_empty()
            {
                self.choreos[idx].playing = false;
                self.choreos[idx].active_looks.clear();
                self.io.fire_output(
                    ch_entity,
                    "OnCompletion",
                    self.choreos[idx].activator,
                    self.time,
                    None,
                );
            }
        }
    }

    fn update_scripted_seqs(&mut self, scene: &mut Scene, dt: f32) {
        let count = self.scripted_seqs.len();
        for idx in 0..count {
            if !self.scripted_seqs[idx].active
                || self.killed.contains(&self.scripted_seqs[idx].entity)
            {
                continue;
            }
            let Some(aid) = self.scripted_seqs[idx].actor else {
                self.scripted_seqs[idx].active = false;
                continue;
            };
            let ss_entity = self.scripted_seqs[idx].entity;
            let goal_pos = scene.entities[ss_entity].pos;
            let goal_yaw = scene.entities[ss_entity].angles.y;

            if self.scripted_seqs[idx].moving {
                let speed = if self.scripted_seqs[idx].move_to == 2 {
                    160.0
                } else {
                    75.0
                };
                if let Some(ent) = scene.entities.get_mut(aid) {
                    let delta = Vec3::new(goal_pos.x - ent.pos.x, goal_pos.y - ent.pos.y, 0.0);
                    let dist = delta.length();
                    if dist > 4.0 {
                        let dir = delta / dist;
                        let step = (speed * dt).min(dist);
                        ent.pos += dir * step;
                        ent.angles.y = dir.y.atan2(dir.x).to_degrees();
                        continue;
                    }
                    ent.pos.x = goal_pos.x;
                    ent.pos.y = goal_pos.y;
                    ent.angles.y = goal_yaw;
                }
                self.scripted_seqs[idx].moving = false;
                let play_anim = self.scripted_seqs[idx].play_anim.clone();
                if !play_anim.is_empty() {
                    self.set_entity_animation(scene, aid, &play_anim);
                }
            }

            // Finish once actor animation completes or timed fallback (1.2s) elapses.
            self.scripted_seqs[idx].anim_timer += dt;
            let has_anim = self.anims.iter().find(|a| a.entity == aid);
            let done = match has_anim {
                Some(a) if !a.player.looping => {
                    a.player.finished || self.scripted_seqs[idx].anim_timer >= 8.0
                }
                _ => self.scripted_seqs[idx].anim_timer >= 1.2,
            };
            if done {
                let post_idle = self.scripted_seqs[idx].post_idle.clone();
                self.scripted_seqs[idx].active = false;
                self.npcs.set_scripted(aid, false);
                if !post_idle.is_empty() {
                    self.set_entity_animation(scene, aid, &post_idle);
                }
                self.io
                    .fire_output(ss_entity, "OnEndSequence", Some(aid), self.time, None);
            }
        }
    }

    fn update_audio_world(&mut self, scene: &Scene, dt: f32) {
        // Keep ambient voice positions synced with moving SourceEntityName emitters.
        for a in &self.ambients {
            if !a.active || a.global || self.killed.contains(&a.entity) {
                continue;
            }
            let pos = a
                .source_name
                .as_deref()
                .and_then(|sn| self.resolve_actor(scene, sn, None))
                .map(|aid| scene.entities[aid].pos)
                .or_else(|| scene.entities.get(a.entity).map(|e| e.pos));
            if let Some(p) = pos {
                self.audio.set_entity_pos(a.entity, p);
            }
        }

        // Select nearest enabled env_soundscape within radius.
        let mut best: Option<(f32, &str)> = None;
        for sc in &self.soundscapes {
            if sc.disabled || self.killed.contains(&sc.entity) {
                continue;
            }
            let Some(e) = scene.entities.get(sc.entity) else {
                continue;
            };
            let dist = e.pos.distance(self.player_pos);
            if (sc.radius < 0.0 || dist <= sc.radius) && best.is_none_or(|(bd, _)| dist < bd) {
                best = Some((dist, sc.name.as_str()));
            }
        }
        self.active_soundscape = best.map(|(_, n)| n.to_owned());

        // Decay subtitles.
        for sub in &mut self.subtitles {
            sub.remaining -= dt;
        }
        self.subtitles.retain(|s| s.remaining > 0.0);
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
            InteractTarget::Actor(idx) => {
                if let Some((entity, speaker, line)) =
                    self.npcs.interact_npc(scene, idx, self.player_pos)
                {
                    self.io
                        .fire_output(entity, "OnPlayerUse", None, self.time, None);
                    self.io.fire_output(entity, "OnUse", None, self.time, None);
                    if !line.is_empty() {
                        self.push_subtitle(Some(speaker), line, 2.7);
                    }
                }
            }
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
            let id = match tgt {
                InteractTarget::Door(i) => self.doors[i].entity,
                InteractTarget::Actor(i) => self.npcs.agents[i].entity,
                InteractTarget::Button(i) => self.buttons[i].entity,
                InteractTarget::Prop(i) => self.props[i].entity,
            };
            if let Some(t) = b.ray(eye, dir)
                && t <= range_ray
                && best_ray.is_none_or(|(bt, _)| t < bt)
                && self
                    .collision
                    .clear_path(scene, eye, eye + dir * t, Some(id))
            {
                best_ray = Some((t, tgt));
            }
            let closest = eye.clamp(b.min, b.max);
            let dist = closest.distance(eye);
            let facing = (b.center() - eye).normalize_or_zero().dot(dir);
            let score = dist * (1. + 2. * (1. - facing));
            if best_ray.is_none()
                && dist <= range_near
                && facing > 0.62
                && best_near.is_none_or(|(bd, _)| score < bd)
                && self.collision.clear_path(scene, eye, closest, Some(id))
            {
                best_near = Some((score, tgt));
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

        for (idx, agent) in self.npcs.agents.iter().enumerate() {
            let Some(e) = scene.entities.get(agent.entity) else {
                continue;
            };
            if agent.stationary
                || agent.scripting
                || self.killed.contains(&agent.entity)
                || e.hidden
            {
                continue;
            }
            let bounds = if agent.flying {
                scene.bounds(e)
            } else {
                player_bounds(e.pos, 70.)
            };
            consider(bounds, 44., 116., InteractTarget::Actor(idx));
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
            InteractTarget::Actor(idx) => Some(format!(
                "E — обратиться к «{}»",
                self.npcs.agents.get(idx)?.display_name
            )),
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
                Some(if e.name.starts_with("prop_") {
                    "E — взять предмет".into()
                } else {
                    format!("E — взять «{}»", e.name)
                })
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
