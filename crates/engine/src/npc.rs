//! Navigation graph (info_node / path_corner + A*) and NPC runtime for Source maps.
use crate::{
    Bounds, Entity, Kind, Scene, Vec3,
    io::{TargetResolution, entity_targetname, prop_bool, prop_f32, prop_i32, resolve_targets},
};
use std::{
    cmp::Ordering,
    collections::{BinaryHeap, HashMap, HashSet},
};

const GROUND_LINK_RADIUS: f32 = 384.0;
const GROUND_MAX_DZ: f32 = 160.0;
const AIR_LINK_RADIUS: f32 = 640.0;
const MAX_NODE_DEGREE: usize = 10;
const MAX_ASTAR_EXPANSIONS: usize = 2048;
const NPC_HALF: f32 = 14.0;
const NPC_HEIGHT: f32 = 68.0;
const NPC_STEP_HEIGHT: f32 = 18.0;

#[derive(Clone, Debug)]
pub struct NavNode {
    pub id: usize,
    pub entity: usize,
    pub node_id: Option<i32>,
    pub name: String,
    pub pos: Vec3,
    pub is_air: bool,
    pub is_hint: bool,
    pub hint_type: i32,
    pub hint_group: String,
    pub next_corner: Option<String>,
    pub disabled: bool,
}

#[derive(Clone, Debug)]
struct NavLinkOverride {
    entity: usize,
    start_node_id: i32,
    end_node_id: i32,
    enabled: bool,
}

#[derive(Clone, Debug, Default)]
pub struct NavGraph {
    pub nodes: Vec<NavNode>,
    pub edges: Vec<Vec<(usize, f32)>>,
    links: Vec<NavLinkOverride>,
}

#[derive(Clone, Copy, Debug)]
struct AStarEntry {
    f: f32,
    g: f32,
    node: usize,
}

impl PartialEq for AStarEntry {
    fn eq(&self, other: &Self) -> bool {
        self.node == other.node && self.f.to_bits() == other.f.to_bits()
    }
}
impl Eq for AStarEntry {}
impl Ord for AStarEntry {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .f
            .total_cmp(&self.f)
            .then_with(|| other.g.total_cmp(&self.g))
            .then_with(|| other.node.cmp(&self.node))
    }
}
impl PartialOrd for AStarEntry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl NavGraph {
    pub fn from_scene(scene: &Scene) -> Self {
        let mut nodes = Vec::new();
        let mut links = Vec::new();
        let mut node_id_map = HashMap::new();

        for (entity, e) in scene.entities.iter().enumerate() {
            let class = e.property("classname").unwrap_or("").to_ascii_lowercase();
            match class.as_str() {
                "info_node" | "info_node_hint" | "info_node_air" | "info_node_air_hint"
                | "path_corner" => {
                    let id = nodes.len();
                    let node_id = e
                        .property("nodeid")
                        .and_then(|s| s.trim().parse::<i32>().ok());
                    if let Some(nid) = node_id {
                        node_id_map.insert(nid, id);
                    }
                    let is_air = matches!(class.as_str(), "info_node_air" | "info_node_air_hint");
                    let is_hint = matches!(class.as_str(), "info_node_hint" | "info_node_air_hint");
                    nodes.push(NavNode {
                        id,
                        entity,
                        node_id,
                        name: entity_targetname(e).to_owned(),
                        pos: e.pos,
                        is_air,
                        is_hint,
                        hint_type: prop_i32(e, "hinttype", 0),
                        hint_group: e
                            .property("hintgroup")
                            .map(str::trim)
                            .unwrap_or("")
                            .to_owned(),
                        next_corner: (class == "path_corner")
                            .then(|| clean_opt(e.property("target")))
                            .flatten(),
                        disabled: prop_bool(e, "StartHintDisabled", false),
                    });
                }
                "info_node_link" => {
                    if let (Some(a), Some(b)) = (
                        e.property("StartNode")
                            .and_then(|s| s.trim().parse::<i32>().ok()),
                        e.property("EndNode")
                            .and_then(|s| s.trim().parse::<i32>().ok()),
                    ) {
                        links.push(NavLinkOverride {
                            entity,
                            start_node_id: a,
                            end_node_id: b,
                            enabled: prop_i32(e, "initialstate", 1) != 0,
                        });
                    }
                }
                _ => {}
            }
        }

        let count = nodes.len();
        let mut edges = vec![Vec::<(usize, f32)>::new(); count];

        // Spatial hash connect ground and air nodes separately in O(N) average time.
        Self::connect_layer(&nodes, &mut edges, false, GROUND_LINK_RADIUS, GROUND_MAX_DZ);
        Self::connect_layer(&nodes, &mut edges, true, AIR_LINK_RADIUS, AIR_LINK_RADIUS);

        // Connect explicit path_corner -> target edges.
        let mut by_name: HashMap<String, usize> = HashMap::new();
        for n in &nodes {
            if !n.name.is_empty() {
                by_name.entry(n.name.to_ascii_lowercase()).or_insert(n.id);
            }
        }
        for i in 0..count {
            if let Some(next_name) = &nodes[i].next_corner
                && let Some(&j) = by_name.get(&next_name.to_ascii_lowercase())
                && i != j
            {
                let dist = nodes[i].pos.distance(nodes[j].pos).max(1.0);
                Self::push_edge(&mut edges[i], j, dist);
                Self::push_edge(&mut edges[j], i, dist);
            }
        }

        // Ensure explicit info_node_link pairs have edges when both nodes exist.
        for lk in &links {
            if let (Some(&a), Some(&b)) = (
                node_id_map.get(&lk.start_node_id),
                node_id_map.get(&lk.end_node_id),
            ) && a != b
            {
                let dist = nodes[a].pos.distance(nodes[b].pos).max(1.0);
                Self::push_edge(&mut edges[a], b, dist);
                Self::push_edge(&mut edges[b], a, dist);
            }
        }

        Self {
            nodes,
            edges,
            links,
        }
    }

    fn push_edge(list: &mut Vec<(usize, f32)>, to: usize, cost: f32) {
        if !list.iter().any(|&(n, _)| n == to) {
            list.push((to, cost));
        }
    }

    fn connect_layer(
        nodes: &[NavNode],
        edges: &mut [Vec<(usize, f32)>],
        air: bool,
        radius: f32,
        max_dz: f32,
    ) {
        let cell_size = radius.max(64.0);
        let r2 = radius * radius;
        let mut grid: HashMap<[i32; 3], Vec<usize>> = HashMap::new();
        for n in nodes.iter().filter(|n| n.is_air == air) {
            let key = (n.pos / cell_size).floor().as_ivec3().to_array();
            grid.entry(key).or_default().push(n.id);
        }
        let mut cands: Vec<(usize, f32)> = Vec::new();
        for n in nodes.iter().filter(|n| n.is_air == air) {
            cands.clear();
            let base = (n.pos / cell_size).floor().as_ivec3();
            for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        let key = [base.x + dx, base.y + dy, base.z + dz];
                        let Some(bucket) = grid.get(&key) else {
                            continue;
                        };
                        for &other in bucket {
                            if other == n.id {
                                continue;
                            }
                            let delta = nodes[other].pos - n.pos;
                            if delta.z.abs() > max_dz {
                                continue;
                            }
                            let d2 = delta.length_squared();
                            if d2 <= r2 {
                                cands.push((other, d2.sqrt().max(1.0)));
                            }
                        }
                    }
                }
            }
            cands.sort_by(|a, b| a.1.total_cmp(&b.1));
            for &(other, cost) in cands.iter().take(MAX_NODE_DEGREE) {
                Self::push_edge(&mut edges[n.id], other, cost);
                Self::push_edge(&mut edges[other], n.id, cost);
            }
        }
    }

    pub fn set_link_enabled(&mut self, link_entity: usize, enabled: bool) {
        for lk in &mut self.links {
            if lk.entity == link_entity {
                lk.enabled = enabled;
            }
        }
    }

    pub fn set_hint_disabled(&mut self, node_entity: usize, disabled: bool) {
        for n in &mut self.nodes {
            if n.entity == node_entity {
                n.disabled = disabled;
            }
        }
    }

    fn is_edge_blocked(&self, a: usize, b: usize) -> bool {
        let Some(na) = self.nodes[a].node_id else {
            return false;
        };
        let Some(nb) = self.nodes[b].node_id else {
            return false;
        };
        self.links.iter().any(|lk| {
            !lk.enabled
                && ((lk.start_node_id == na && lk.end_node_id == nb)
                    || (lk.start_node_id == nb && lk.end_node_id == na))
        })
    }

    pub fn nearest_node(&self, pos: Vec3, air: bool) -> Option<usize> {
        let mut best: Option<(f32, usize)> = None;
        for n in &self.nodes {
            if n.disabled || n.is_air != air {
                continue;
            }
            let d2 = n.pos.distance_squared(pos);
            if best.is_none_or(|(bd, _)| d2 < bd) {
                best = Some((d2, n.id));
            }
        }
        best.map(|(_, id)| id).or_else(|| {
            self.nodes
                .iter()
                .filter(|n| !n.disabled)
                .min_by(|a, b| {
                    a.pos
                        .distance_squared(pos)
                        .total_cmp(&b.pos.distance_squared(pos))
                })
                .map(|n| n.id)
        })
    }

    pub fn find_node_by_name(&self, name: &str) -> Option<usize> {
        let needle = name.trim();
        if needle.is_empty() {
            return None;
        }
        self.nodes
            .iter()
            .position(|n| n.name.eq_ignore_ascii_case(needle))
    }

    pub fn find_hint_in_range(
        &self,
        origin: Vec3,
        range: f32,
        hint_group: Option<&str>,
    ) -> Option<usize> {
        let r2 = if range > 0.0 { range * range } else { f32::MAX };
        self.nodes
            .iter()
            .filter(|n| {
                n.is_hint
                    && !n.disabled
                    && n.pos.distance_squared(origin) <= r2
                    && hint_group
                        .is_none_or(|g| g.is_empty() || n.hint_group.eq_ignore_ascii_case(g))
            })
            .min_by(|a, b| {
                a.pos
                    .distance_squared(origin)
                    .total_cmp(&b.pos.distance_squared(origin))
            })
            .map(|n| n.id)
    }

    /// Admissible Euclidean A* shortest path over navigation node indices.
    pub fn find_path_nodes(&self, start: usize, goal: usize) -> Option<Vec<usize>> {
        if start >= self.nodes.len() || goal >= self.nodes.len() {
            return None;
        }
        if start == goal {
            return Some(vec![start]);
        }
        if self.nodes[goal].disabled {
            return None;
        }
        let goal_pos = self.nodes[goal].pos;
        let mut g_score: HashMap<usize, f32> = HashMap::new();
        let mut came_from: HashMap<usize, usize> = HashMap::new();
        let mut closed: HashSet<usize> = HashSet::new();
        let mut open = BinaryHeap::new();

        g_score.insert(start, 0.0);
        open.push(AStarEntry {
            f: self.nodes[start].pos.distance(goal_pos),
            g: 0.0,
            node: start,
        });

        let mut expansions = 0usize;
        while let Some(cur) = open.pop() {
            if cur.node == goal {
                let mut rev = vec![goal];
                let mut u = goal;
                while let Some(&prev) = came_from.get(&u) {
                    rev.push(prev);
                    u = prev;
                    if u == start {
                        break;
                    }
                }
                rev.reverse();
                return Some(rev);
            }
            if !closed.insert(cur.node) {
                continue;
            }
            expansions += 1;
            if expansions > MAX_ASTAR_EXPANSIONS {
                break;
            }
            for &(next, weight) in &self.edges[cur.node] {
                if closed.contains(&next) || self.nodes[next].disabled {
                    continue;
                }
                if self.is_edge_blocked(cur.node, next) {
                    continue;
                }
                let tentative_g = cur.g + weight;
                if g_score.get(&next).is_none_or(|&best| tentative_g < best) {
                    came_from.insert(next, cur.node);
                    g_score.insert(next, tentative_g);
                    let h = self.nodes[next].pos.distance(goal_pos);
                    open.push(AStarEntry {
                        f: tentative_g + h,
                        g: tentative_g,
                        node: next,
                    });
                }
            }
        }
        None
    }

    /// Compute a world-space waypoint path from `from` to `to` using A* on the nav graph.
    pub fn find_path(&self, from: Vec3, to: Vec3, air: bool) -> Vec<Vec3> {
        if self.nodes.is_empty() || from.distance_squared(to) <= 96.0 * 96.0 {
            return vec![to];
        }
        let Some(start) = self.nearest_node(from, air) else {
            return vec![to];
        };
        let Some(goal) = self.nearest_node(to, air) else {
            return vec![to];
        };
        let Some(node_path) = self.find_path_nodes(start, goal) else {
            return vec![to];
        };
        let mut pts: Vec<Vec3> = node_path.into_iter().map(|id| self.nodes[id].pos).collect();
        // Skip first node if moving directly toward the second node avoids backtracking.
        if pts.len() >= 2 && from.distance_squared(pts[1]) < pts[0].distance_squared(pts[1]) {
            pts.remove(0);
        }
        if pts.last().is_none_or(|p| p.distance_squared(to) > 16.0) {
            pts.push(to);
        }
        pts
    }
}

pub fn is_npc_class(class: &str) -> bool {
    let class = class.to_ascii_lowercase();
    (class.starts_with("npc_")
        && !matches!(
            class.as_str(),
            "npc_furniture"
                | "npc_maker"
                | "npc_template_maker"
                | "npc_enemyfinder"
                | "npc_bullseye"
                | "npc_target"
                | "npc_grenade_frag"
                | "npc_launcher"
        ))
        || matches!(
            class.as_str(),
            "generic_actor" | "cycler_actor" | "monster_generic"
        )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Disposition {
    Hate,
    Fear,
    Like,
    Neutral,
}

impl Disposition {
    pub fn from_i32(v: i32) -> Self {
        match v {
            1 => Self::Hate,
            2 => Self::Fear,
            3 => Self::Like,
            _ => Self::Neutral,
        }
    }
    pub fn from_token(s: &str) -> Option<Self> {
        match s.trim().to_ascii_uppercase().as_str() {
            "D_HT" | "1" | "HATE" => Some(Self::Hate),
            "D_FR" | "2" | "FEAR" => Some(Self::Fear),
            "D_LI" | "3" | "LIKE" => Some(Self::Like),
            "D_NU" | "4" | "NEUTRAL" => Some(Self::Neutral),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NpcAnimIntent {
    Idle,
    Walk,
    Run,
    Alert,
    Scripted,
}

#[derive(Clone, Debug)]
pub enum NpcState {
    Idle,
    WalkTo {
        dest: Vec3,
        path: Vec<Vec3>,
        wp: usize,
    },
    RunTo {
        dest: Vec3,
        path: Vec<Vec3>,
        wp: usize,
    },
    LookAt {
        target: Vec3,
        duration: f32,
    },
    Follow {
        target: Option<usize>,
        stop_dist: f32,
    },
    Lead {
        goal_pos: Vec3,
        path: Vec<Vec3>,
        wp: usize,
        wait_dist: f32,
        arrived: bool,
        goal_source: Option<usize>,
    },
    Patrol {
        corner_entity: Option<usize>,
        path: Vec<Vec3>,
        wp: usize,
        running: bool,
    },
    Scripted,
}

impl NpcState {
    pub fn tag(&self) -> &'static str {
        match self {
            Self::Idle => "Idle",
            Self::WalkTo { .. } => "WalkTo",
            Self::RunTo { .. } => "RunTo",
            Self::LookAt { .. } => "LookAt",
            Self::Follow { .. } => "Follow",
            Self::Lead { .. } => "Lead",
            Self::Patrol { .. } => "Patrol",
            Self::Scripted => "Scripted",
        }
    }
}

#[derive(Clone, Debug)]
pub struct NpcAgent {
    pub entity: usize,
    pub class: String,
    pub display_name: String,
    pub state: NpcState,
    pub state_timer: f32,
    pub repath_timer: f32,
    pub stuck_timer: f32,
    pub last_progress_pos: Vec3,
    pub walk_speed: f32,
    pub run_speed: f32,
    pub flying: bool,
    pub stationary: bool,
    pub health: f32,
    pub player_disposition: Disposition,
    pub police_goal: Option<usize>,
    pub police_warn_cooldown: f32,
    pub chase_attack_cooldown: f32,
    pub scripting: bool,
    pub target_entity: Option<usize>,
    pub contexts: Vec<(String, String)>,
    pub desired_anim: NpcAnimIntent,
    pub use_cooldown: f32,
    pub actbusy_source: Option<usize>,
    pub chasing_player: bool,
}

impl NpcAgent {
    pub fn from_entity(entity: usize, e: &Entity) -> Self {
        let class = e.property("classname").unwrap_or("").to_ascii_lowercase();
        let flying = matches!(
            class.as_str(),
            "npc_cscanner" | "npc_pigeon" | "npc_crow" | "npc_seagull" | "npc_combinegunship"
        );
        let stationary = matches!(
            class.as_str(),
            "npc_combine_camera" | "npc_turret_floor" | "npc_breen" | "npc_ichthyosaur"
        );
        let (walk_speed, run_speed) = match class.as_str() {
            "npc_cscanner" => (120.0, 210.0),
            "npc_pigeon" | "npc_crow" | "npc_seagull" => (90.0, 220.0),
            "npc_strider" | "npc_combinegunship" => (150.0, 260.0),
            "npc_metropolice" => (76.0, 175.0),
            "npc_alyx" | "npc_barney" => (82.0, 185.0),
            _ => (72.0, 165.0),
        };
        let player_disposition = match class.as_str() {
            "npc_alyx" | "npc_barney" | "npc_kleiner" | "npc_eli" | "npc_mossman"
            | "npc_citizen" | "npc_vortigaunt" | "npc_monk" => Disposition::Like,
            "npc_turret_floor" | "npc_combinegunship" | "npc_strider" => Disposition::Hate,
            _ => Disposition::Neutral,
        };
        let display_name = npc_display_name(&class, e);
        Self {
            entity,
            class,
            display_name,
            state: NpcState::Idle,
            state_timer: 0.0,
            repath_timer: 0.0,
            stuck_timer: 0.0,
            last_progress_pos: e.pos,
            walk_speed,
            run_speed,
            flying,
            stationary,
            health: prop_f32(e, "health", 100.0).max(1.0),
            player_disposition,
            police_goal: None,
            police_warn_cooldown: 0.0,
            chase_attack_cooldown: 0.0,
            scripting: false,
            target_entity: None,
            contexts: Vec::new(),
            desired_anim: NpcAnimIntent::Idle,
            use_cooldown: 0.0,
            actbusy_source: None,
            chasing_player: false,
        }
    }

    pub fn set_state(&mut self, next: NpcState) {
        self.state = next;
        self.state_timer = 0.0;
        self.stuck_timer = 0.0;
    }
}

#[derive(Clone, Debug)]
struct FollowGoal {
    entity: usize,
    actor_pattern: String,
    goal_name: String,
    active: bool,
}

#[derive(Clone, Debug)]
struct LeadGoal {
    entity: usize,
    actor_pattern: String,
    goal_name: String,
    wait_dist: f32,
    active: bool,
    arrived: bool,
}

#[derive(Clone, Debug)]
struct StandoffGoal {
    entity: usize,
    actor_pattern: String,
    active: bool,
}

#[derive(Clone, Debug)]
struct ActBusyGoal {
    entity: usize,
    actor_pattern: String,
    search_range: f32,
    active: bool,
    queue_nodes: Vec<String>,
    exit_node: Option<String>,
}

#[derive(Clone, Debug)]
struct PoliceGoal {
    entity: usize,
    pos: Vec3,
    yaw: f32,
    radius: f32,
    knockout_enabled: bool,
    warn_count: u8,
}

#[derive(Clone, Debug)]
struct ScriptedSchedule {
    entity: usize,
    actor_pattern: String,
    goal_name: String,
    schedule: i32,
}

#[derive(Clone, Debug)]
struct ScriptCondition {
    entity: usize,
    actor_name: String,
    target_name: String,
    disabled: bool,
    satisfied: bool,
    elapsed: f32,
    hold_elapsed: f32,
    player_actor_prox: f32,
    player_target_prox: f32,
    player_actor_fov: f32,
    player_target_fov: f32,
    required_time: f32,
    min_timeout: f32,
    max_timeout: f32,
}

#[derive(Clone, Debug)]
struct RelationshipRule {
    entity: usize,
    subject: String,
    target: String,
    disposition: Disposition,
    reciprocal: bool,
    active: bool,
}

#[derive(Default, Debug)]
pub struct NpcStepEffects {
    pub io_events: Vec<(usize, String, Option<usize>)>,
    pub anim_requests: Vec<(usize, NpcAnimIntent)>,
    pub player_push: Vec3,
    pub player_damage: f32,
    pub subtitles: Vec<(Option<String>, String, f32)>,
    pub active_goal: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct NpcWorld {
    pub nav: NavGraph,
    pub agents: Vec<NpcAgent>,
    follow_goals: Vec<FollowGoal>,
    lead_goals: Vec<LeadGoal>,
    standoff_goals: Vec<StandoffGoal>,
    actbusy_goals: Vec<ActBusyGoal>,
    police_goals: Vec<PoliceGoal>,
    schedules: Vec<ScriptedSchedule>,
    conditions: Vec<ScriptCondition>,
    relationships: Vec<RelationshipRule>,
    active_goal_text: Option<String>,
}

impl NpcWorld {
    pub fn from_scene(scene: &Scene) -> Self {
        let nav = NavGraph::from_scene(scene);
        let mut world = Self {
            nav,
            ..Default::default()
        };

        for (entity, e) in scene.entities.iter().enumerate() {
            let class = e.property("classname").unwrap_or("").to_ascii_lowercase();
            if is_npc_class(&class) {
                world.agents.push(NpcAgent::from_entity(entity, e));
                continue;
            }
            match class.as_str() {
                "ai_goal_follow" => {
                    world.follow_goals.push(FollowGoal {
                        entity,
                        actor_pattern: clean_opt(e.property("actor")).unwrap_or_default(),
                        goal_name: clean_opt(e.property("goal"))
                            .unwrap_or_else(|| "!player".into()),
                        active: prop_bool(e, "StartActive", false),
                    });
                }
                "ai_goal_lead" => {
                    world.lead_goals.push(LeadGoal {
                        entity,
                        actor_pattern: clean_opt(e.property("actor")).unwrap_or_default(),
                        goal_name: clean_opt(e.property("goal")).unwrap_or_default(),
                        wait_dist: prop_f32(e, "WaitDistance", 256.0).max(64.0),
                        active: prop_bool(e, "StartActive", false),
                        arrived: false,
                    });
                }
                "ai_goal_standoff" => {
                    world.standoff_goals.push(StandoffGoal {
                        entity,
                        actor_pattern: clean_opt(e.property("actor")).unwrap_or_default(),
                        active: prop_bool(e, "StartActive", false),
                    });
                }
                "ai_goal_actbusy" | "ai_goal_actbusy_queue" => {
                    let mut queue_nodes = Vec::new();
                    for i in 1..=20 {
                        let key = format!("node{i:02}");
                        if let Some(n) = clean_opt(e.property(&key)) {
                            queue_nodes.push(n);
                        }
                    }
                    world.actbusy_goals.push(ActBusyGoal {
                        entity,
                        actor_pattern: clean_opt(e.property("actor")).unwrap_or_default(),
                        search_range: prop_f32(e, "busysearchrange", 2048.0),
                        active: prop_bool(e, "StartActive", false),
                        queue_nodes,
                        exit_node: clean_opt(e.property("node_exit")),
                    });
                }
                "ai_goal_police" => {
                    world.police_goals.push(PoliceGoal {
                        entity,
                        pos: e.pos,
                        yaw: e.angles.y,
                        radius: prop_f32(e, "policeradius", 48.0).max(24.0),
                        knockout_enabled: false,
                        warn_count: 0,
                    });
                }
                "aiscripted_schedule" => {
                    world.schedules.push(ScriptedSchedule {
                        entity,
                        actor_pattern: clean_opt(e.property("m_iszEntity")).unwrap_or_default(),
                        goal_name: clean_opt(e.property("goalent")).unwrap_or_default(),
                        schedule: prop_i32(e, "schedule", 4),
                    });
                }
                "ai_script_conditions" => {
                    world.conditions.push(ScriptCondition {
                        entity,
                        actor_name: clean_opt(e.property("Actor")).unwrap_or_default(),
                        target_name: clean_opt(e.property("target")).unwrap_or_default(),
                        disabled: prop_bool(e, "StartDisabled", false),
                        satisfied: false,
                        elapsed: 0.0,
                        hold_elapsed: 0.0,
                        player_actor_prox: prop_f32(e, "PlayerActorProximity", 0.0),
                        player_target_prox: prop_f32(e, "PlayerTargetProximity", 0.0),
                        player_actor_fov: prop_f32(e, "PlayerActorFOV", 360.0),
                        player_target_fov: prop_f32(e, "PlayerTargetFOV", 360.0),
                        required_time: prop_f32(e, "RequiredTime", 0.0).max(0.0),
                        min_timeout: prop_f32(e, "MinTimeout", 0.0).max(0.0),
                        max_timeout: prop_f32(e, "MaxTimeout", 0.0).max(0.0),
                    });
                }
                "ai_relationship" => {
                    world.relationships.push(RelationshipRule {
                        entity,
                        subject: clean_opt(e.property("subject")).unwrap_or_default(),
                        target: clean_opt(e.property("target")).unwrap_or_default(),
                        disposition: Disposition::from_i32(prop_i32(e, "disposition", 4)),
                        reciprocal: prop_bool(e, "Reciprocal", false),
                        active: prop_bool(e, "StartActive", false),
                    });
                }
                _ => {}
            }
        }
        world
    }

    pub fn init_runtime(&mut self, scene: &mut Scene, killed: &HashSet<usize>) {
        // Make humanoid/creature NPCs non-solid so narrow doorways & elevators never softlock,
        // and gently snap floating ground NPCs onto the floor below them.
        for agent in &mut self.agents {
            if killed.contains(&agent.entity) {
                continue;
            }
            if let Some(e) = scene.entities.get_mut(agent.entity) {
                e.solid = false;
            }
            if !agent.flying
                && !agent.stationary
                && let Some(e) = scene.entities.get(agent.entity)
                && e.property("parentname").is_none()
            {
                let pos = e.pos;
                if let Some(gz) = ground_z_below(scene, pos, 64.0, Some(agent.entity))
                    && (pos.z - gz).abs() > 2.0
                    && pos.z >= gz - 8.0
                {
                    scene.entities[agent.entity].pos.z = gz;
                    agent.last_progress_pos.z = gz;
                }
            }
        }

        // Apply active ai_relationship rules at map spawn.
        let active_rels: Vec<usize> = self
            .relationships
            .iter()
            .enumerate()
            .filter(|(_, r)| r.active && !killed.contains(&r.entity))
            .map(|(i, _)| i)
            .collect();
        for idx in active_rels {
            self.apply_relationship_rule(scene, idx, true);
        }

        // Activate any StartActive follow/lead/standoff goals.
        let active_follows: Vec<usize> = self
            .follow_goals
            .iter()
            .enumerate()
            .filter(|(_, g)| g.active && !killed.contains(&g.entity))
            .map(|(i, _)| i)
            .collect();
        for idx in active_follows {
            self.activate_follow_goal(scene, idx);
        }
        let active_leads: Vec<usize> = self
            .lead_goals
            .iter()
            .enumerate()
            .filter(|(_, g)| g.active && !killed.contains(&g.entity))
            .map(|(i, _)| i)
            .collect();
        for idx in active_leads {
            self.activate_lead_goal(scene, idx);
        }
        let active_standoffs: Vec<usize> = self
            .standoff_goals
            .iter()
            .enumerate()
            .filter(|(_, g)| g.active && !killed.contains(&g.entity))
            .map(|(i, _)| i)
            .collect();
        for idx in active_standoffs {
            self.activate_standoff_goal(scene, idx);
        }
    }

    pub fn register_spawned_npc(&mut self, scene: &mut Scene, entity: usize) {
        if self.agents.iter().any(|a| a.entity == entity) {
            if let Some(e) = scene.entities.get_mut(entity) {
                e.solid = false;
            }
            return;
        }
        if let Some(e) = scene.entities.get(entity) {
            let class = e.property("classname").unwrap_or("");
            if is_npc_class(class) {
                let mut agent = NpcAgent::from_entity(entity, e);
                if !agent.flying
                    && !agent.stationary
                    && let Some(gz) = ground_z_below(scene, e.pos, 96.0, Some(entity))
                {
                    scene.entities[entity].pos.z = gz;
                    agent.last_progress_pos.z = gz;
                }
                scene.entities[entity].solid = false;
                self.agents.push(agent);
            }
        }
    }

    pub fn active_count(&self, killed: &HashSet<usize>) -> usize {
        self.agents
            .iter()
            .filter(|a| !killed.contains(&a.entity))
            .count()
    }

    pub fn agent(&self, entity: usize) -> Option<&NpcAgent> {
        self.agents.iter().find(|a| a.entity == entity)
    }

    pub fn agent_mut(&mut self, entity: usize) -> Option<&mut NpcAgent> {
        self.agents.iter_mut().find(|a| a.entity == entity)
    }

    pub fn set_scripted(&mut self, entity: usize, scripted: bool) {
        if let Some(a) = self.agent_mut(entity) {
            a.scripting = scripted;
            if scripted {
                a.set_state(NpcState::Scripted);
                a.desired_anim = NpcAnimIntent::Scripted;
            } else if matches!(a.state, NpcState::Scripted) {
                a.set_state(NpcState::Idle);
                a.desired_anim = NpcAnimIntent::Idle;
            }
        }
    }

    pub fn command_move_to(&mut self, scene: &Scene, entity: usize, dest: Vec3, run: bool) {
        let Some(idx) = self.agents.iter().position(|a| a.entity == entity) else {
            return;
        };
        let Some(e) = scene.entities.get(entity) else {
            return;
        };
        let flying = self.agents[idx].flying;
        let path = self.nav.find_path(e.pos, dest, flying);
        let state = if run {
            NpcState::RunTo { dest, path, wp: 0 }
        } else {
            NpcState::WalkTo { dest, path, wp: 0 }
        };
        self.agents[idx].set_state(state);
    }

    pub fn command_look_at(&mut self, entity: usize, target: Vec3, duration: f32) {
        if let Some(a) = self.agent_mut(entity)
            && !a.scripting
        {
            a.set_state(NpcState::LookAt { target, duration });
        }
    }

    pub fn interact_npc(
        &mut self,
        scene: &Scene,
        npc_idx: usize,
        player_pos: Vec3,
    ) -> Option<(usize, String, String)> {
        let agent = self.agents.get_mut(npc_idx)?;
        if agent.use_cooldown > 0.0 {
            return None;
        }
        agent.use_cooldown = 2.0;
        if !agent.scripting && !agent.stationary {
            agent.set_state(NpcState::LookAt {
                target: player_pos,
                duration: 3.5,
            });
        }
        let entity = agent.entity;
        let speaker = agent.display_name.clone();
        let line = scene
            .entities
            .get(entity)?
            .property("use_message")
            .unwrap_or("");
        Some((entity, speaker, line.to_owned()))
    }

    /// Handle Entity I/O input targeted at an NPC, nav node/link, or AI goal/condition entity.
    /// Returns `true` if handled.
    pub fn handle_input(
        &mut self,
        scene: &Scene,
        id: usize,
        class: &str,
        input: &str,
        param: &str,
        killed: &HashSet<usize>,
    ) -> bool {
        let cmd = input.to_ascii_lowercase();
        match class {
            "info_node_link" => match cmd.as_str() {
                "turnon" => {
                    self.nav.set_link_enabled(id, true);
                    return true;
                }
                "turnoff" => {
                    self.nav.set_link_enabled(id, false);
                    return true;
                }
                _ => return false,
            },
            "info_node_hint" | "info_node_air_hint" => match cmd.as_str() {
                "disablehint" => {
                    self.nav.set_hint_disabled(id, true);
                    return true;
                }
                "enablehint" => {
                    self.nav.set_hint_disabled(id, false);
                    return true;
                }
                _ => return false,
            },
            "ai_goal_follow" => {
                if let Some(g_idx) = self.follow_goals.iter().position(|g| g.entity == id) {
                    match cmd.as_str() {
                        "activate" | "updateactors" => {
                            self.follow_goals[g_idx].active = true;
                            self.activate_follow_goal(scene, g_idx);
                        }
                        "deactivate" => {
                            self.follow_goals[g_idx].active = false;
                            let pat = self.follow_goals[g_idx].actor_pattern.clone();
                            for aid in self.resolve_npc_targets(scene, &pat, killed) {
                                if let Some(a) = self.agent_mut(aid)
                                    && matches!(a.state, NpcState::Follow { .. })
                                {
                                    a.set_state(NpcState::Idle);
                                }
                            }
                            self.active_goal_text = None;
                        }
                        _ => {}
                    }
                    return true;
                }
            }
            "ai_goal_lead" => {
                if let Some(g_idx) = self.lead_goals.iter().position(|g| g.entity == id) {
                    match cmd.as_str() {
                        "activate" => {
                            self.lead_goals[g_idx].active = true;
                            self.lead_goals[g_idx].arrived = false;
                            self.activate_lead_goal(scene, g_idx);
                        }
                        "deactivate" => {
                            self.lead_goals[g_idx].active = false;
                            let pat = self.lead_goals[g_idx].actor_pattern.clone();
                            for aid in self.resolve_npc_targets(scene, &pat, killed) {
                                if let Some(a) = self.agent_mut(aid)
                                    && matches!(a.state, NpcState::Lead { .. })
                                {
                                    a.set_state(NpcState::Idle);
                                }
                            }
                            self.active_goal_text = None;
                        }
                        _ => {}
                    }
                    return true;
                }
            }
            "ai_goal_standoff" => {
                if let Some(g_idx) = self.standoff_goals.iter().position(|g| g.entity == id) {
                    match cmd.as_str() {
                        "activate" => {
                            self.standoff_goals[g_idx].active = true;
                            self.activate_standoff_goal(scene, g_idx);
                        }
                        "deactivate" => {
                            self.standoff_goals[g_idx].active = false;
                        }
                        _ => {}
                    }
                    return true;
                }
            }
            "ai_goal_actbusy" | "ai_goal_actbusy_queue" => {
                if let Some(g_idx) = self.actbusy_goals.iter().position(|g| g.entity == id) {
                    match cmd.as_str() {
                        "activate" => {
                            self.actbusy_goals[g_idx].active = true;
                            let pat = self.actbusy_goals[g_idx].actor_pattern.clone();
                            let range = self.actbusy_goals[g_idx].search_range;
                            let qnodes = self.actbusy_goals[g_idx].queue_nodes.clone();
                            let goal_ent = self.actbusy_goals[g_idx].entity;
                            for (slot, aid) in self
                                .resolve_npc_targets(scene, &pat, killed)
                                .into_iter()
                                .enumerate()
                            {
                                let dest = qnodes
                                    .get(slot)
                                    .and_then(|qn| self.nav.find_node_by_name(qn))
                                    .or_else(|| {
                                        scene.entities.get(aid).and_then(|e| {
                                            self.nav.find_hint_in_range(e.pos, range, None)
                                        })
                                    })
                                    .map(|nid| self.nav.nodes[nid].pos);
                                if let Some(pos) = dest {
                                    self.command_move_to(scene, aid, pos, false);
                                    if let Some(a) = self.agent_mut(aid) {
                                        a.actbusy_source = Some(goal_ent);
                                    }
                                }
                            }
                        }
                        "deactivate" => {
                            self.actbusy_goals[g_idx].active = false;
                        }
                        "forcenpctoactbusy" | "forcethisnpctoactbusy" => {
                            let mut parts = param.split_whitespace();
                            let npc_pat = parts.next().unwrap_or("");
                            let hint_name = parts.next().unwrap_or("");
                            let goal_ent = self.actbusy_goals[g_idx].entity;
                            let range = self.actbusy_goals[g_idx].search_range;
                            let targets = if npc_pat.is_empty() {
                                let pat = self.actbusy_goals[g_idx].actor_pattern.clone();
                                self.resolve_npc_targets(scene, &pat, killed)
                            } else {
                                self.resolve_npc_targets(scene, npc_pat, killed)
                            };
                            for aid in targets {
                                let dest = if !hint_name.is_empty() {
                                    self.nav
                                        .find_node_by_name(hint_name)
                                        .map(|nid| self.nav.nodes[nid].pos)
                                        .or_else(|| resolve_first_pos(scene, hint_name))
                                } else {
                                    scene
                                        .entities
                                        .get(aid)
                                        .and_then(|e| {
                                            self.nav.find_hint_in_range(e.pos, range, None)
                                        })
                                        .map(|nid| self.nav.nodes[nid].pos)
                                };
                                if let Some(pos) = dest {
                                    self.command_move_to(scene, aid, pos, false);
                                    if let Some(a) = self.agent_mut(aid) {
                                        a.actbusy_source = Some(goal_ent);
                                    }
                                }
                            }
                        }
                        "forcethisnpctoleave" | "movequeueup" => {
                            let pat = self.actbusy_goals[g_idx].actor_pattern.clone();
                            let exit_pos = self.actbusy_goals[g_idx]
                                .exit_node
                                .as_deref()
                                .and_then(|n| resolve_first_pos(scene, n));
                            for aid in self.resolve_npc_targets(scene, &pat, killed) {
                                if let Some(ep) = exit_pos {
                                    self.command_move_to(scene, aid, ep, false);
                                }
                            }
                        }
                        _ => {}
                    }
                    return true;
                }
            }
            "ai_goal_police" => {
                if let Some(pg) = self.police_goals.iter_mut().find(|g| g.entity == id) {
                    match cmd.as_str() {
                        "enableknockout" => pg.knockout_enabled = true,
                        "disableknockout" => pg.knockout_enabled = false,
                        _ => {}
                    }
                    return true;
                }
            }
            "aiscripted_schedule" => {
                if cmd == "startschedule"
                    && let Some(s_idx) = self.schedules.iter().position(|s| s.entity == id)
                {
                    let pat = self.schedules[s_idx].actor_pattern.clone();
                    let goal_name = self.schedules[s_idx].goal_name.clone();
                    let sched = self.schedules[s_idx].schedule;
                    let running = matches!(sched, 3 | 5 | 6);
                    let actors = self.resolve_npc_targets(scene, &pat, killed);
                    for aid in actors {
                        if let Some(goal_id) = resolve_first_entity(scene, &goal_name) {
                            let gclass = scene.entities[goal_id]
                                .property("classname")
                                .unwrap_or("")
                                .to_ascii_lowercase();
                            let dest = scene.entities[goal_id].pos;
                            if gclass == "path_corner" {
                                let flying = self.agent(aid).is_some_and(|a| a.flying);
                                let from = scene.entities[aid].pos;
                                let path = self.nav.find_path(from, dest, flying);
                                if let Some(a) = self.agent_mut(aid) {
                                    a.set_state(NpcState::Patrol {
                                        corner_entity: Some(goal_id),
                                        path,
                                        wp: 0,
                                        running,
                                    });
                                }
                            } else {
                                self.command_move_to(scene, aid, dest, running);
                            }
                        } else if sched == 1
                            && let Some(a) = self.agent_mut(aid)
                        {
                            a.set_state(NpcState::Idle);
                        }
                    }
                    return true;
                }
            }
            "ai_script_conditions" => {
                if let Some(cond) = self.conditions.iter_mut().find(|c| c.entity == id) {
                    match cmd.as_str() {
                        "enable" => {
                            cond.disabled = false;
                            cond.satisfied = false;
                            cond.elapsed = 0.0;
                            cond.hold_elapsed = 0.0;
                        }
                        "disable" => {
                            cond.disabled = true;
                        }
                        _ => {}
                    }
                    return true;
                }
            }
            "ai_relationship" => {
                if let Some(r_idx) = self.relationships.iter().position(|r| r.entity == id) {
                    match cmd.as_str() {
                        "applyrelationship" => {
                            self.relationships[r_idx].active = true;
                            self.apply_relationship_rule(scene, r_idx, true);
                        }
                        "revertrelationship" => {
                            self.relationships[r_idx].active = false;
                            self.apply_relationship_rule(scene, r_idx, false);
                        }
                        _ => {}
                    }
                    return true;
                }
            }
            _ => {}
        }

        // Direct inputs on NPC entities.
        if let Some(a_idx) = self.agents.iter().position(|a| a.entity == id) {
            match cmd.as_str() {
                "startscripting" => {
                    self.agents[a_idx].scripting = true;
                    self.agents[a_idx].set_state(NpcState::Scripted);
                    self.agents[a_idx].desired_anim = NpcAnimIntent::Scripted;
                    return true;
                }
                "stopscripting" => {
                    self.agents[a_idx].scripting = false;
                    if matches!(self.agents[a_idx].state, NpcState::Scripted) {
                        self.agents[a_idx].set_state(NpcState::Idle);
                    }
                    return true;
                }
                "setrelationship" => {
                    // Format: "<target> <D_HT|D_FR|D_LI|D_NU> [priority]"
                    let mut parts = param.split_whitespace();
                    let tgt = parts.next().unwrap_or("");
                    let disp_tok = parts.next().unwrap_or("");
                    if (tgt.eq_ignore_ascii_case("!player") || tgt.eq_ignore_ascii_case("player"))
                        && let Some(disp) = Disposition::from_token(disp_tok)
                    {
                        self.agents[a_idx].player_disposition = disp;
                    }
                    return true;
                }
                "setpolicegoal" => {
                    let target_name = param.trim();
                    if target_name.is_empty() {
                        self.agents[a_idx].police_goal = None;
                    } else if let Some(pg_ent) = resolve_first_entity(scene, target_name) {
                        self.agents[a_idx].police_goal = Some(pg_ent);
                        if let Some(pg_pos) = scene.entities.get(pg_ent).map(|e| e.pos) {
                            self.command_move_to(scene, id, pg_pos, false);
                        }
                    }
                    return true;
                }
                "setfollowtarget" | "settargetentity" => {
                    if param.eq_ignore_ascii_case("!player") {
                        self.agents[a_idx].set_state(NpcState::Follow {
                            target: None,
                            stop_dist: 120.0,
                        });
                    } else if let Some(tid) = resolve_first_entity(scene, param) {
                        self.agents[a_idx].target_entity = Some(tid);
                        if cmd == "setfollowtarget" {
                            self.agents[a_idx].set_state(NpcState::Follow {
                                target: Some(tid),
                                stop_dist: 110.0,
                            });
                        }
                    }
                    return true;
                }
                "addcontext" => {
                    if let Some((k, v)) = param.split_once(':') {
                        let k = k.trim().to_owned();
                        let v = v.trim().to_owned();
                        self.agents[a_idx]
                            .contexts
                            .retain(|(ek, _)| !ek.eq_ignore_ascii_case(&k));
                        self.agents[a_idx].contexts.push((k, v));
                    }
                    return true;
                }
                "clearcontext" => {
                    self.agents[a_idx].contexts.clear();
                    return true;
                }
                "sethealth" => {
                    if let Ok(hp) = param.trim().parse::<f32>()
                        && hp.is_finite()
                    {
                        self.agents[a_idx].health = hp.max(1.0);
                    }
                    return true;
                }
                "flyaway" => {
                    if let Some(cur) = scene.entities.get(id).map(|e| e.pos) {
                        let dest = cur + Vec3::new(320.0, 180.0, 260.0);
                        self.command_move_to(scene, id, dest, true);
                    }
                    return true;
                }
                "inspecttargetphoto" | "inspecttargetspotlight" => {
                    if let Some(tid) = resolve_first_entity(scene, param) {
                        let dest = scene.entities[tid].pos + Vec3::Z * 64.0;
                        self.command_move_to(scene, id, dest, false);
                    }
                    return true;
                }
                "giveweapon" | "beginrappel" => {
                    return true;
                }
                _ => {}
            }
        }
        false
    }

    fn resolve_npc_targets(
        &self,
        scene: &Scene,
        pattern: &str,
        killed: &HashSet<usize>,
    ) -> Vec<usize> {
        let pat = pattern.trim();
        if pat.is_empty() {
            return Vec::new();
        }
        let TargetResolution::Entities(found) = resolve_targets(scene, pat, None, None) else {
            return Vec::new();
        };
        found
            .into_iter()
            .filter(|id| !killed.contains(id) && self.agents.iter().any(|a| a.entity == *id))
            .collect()
    }

    fn apply_relationship_rule(&mut self, scene: &Scene, idx: usize, apply: bool) {
        let rule = self.relationships[idx].clone();
        let affects_player = rule.target.eq_ignore_ascii_case("!player")
            || rule.target.eq_ignore_ascii_case("player")
            || (rule.reciprocal
                && (rule.subject.eq_ignore_ascii_case("!player")
                    || rule.subject.eq_ignore_ascii_case("player")));
        if !affects_player {
            return;
        }
        let subject_pat = if rule.subject.eq_ignore_ascii_case("!player") {
            &rule.target
        } else {
            &rule.subject
        };
        let empty = HashSet::new();
        let targets = self.resolve_npc_targets(scene, subject_pat, &empty);
        for aid in targets {
            if let Some(a) = self.agent_mut(aid) {
                a.player_disposition = if apply {
                    rule.disposition
                } else {
                    Disposition::Neutral
                };
            }
        }
    }

    fn activate_follow_goal(&mut self, scene: &Scene, idx: usize) {
        let g = self.follow_goals[idx].clone();
        let target = if g.goal_name.eq_ignore_ascii_case("!player") || g.goal_name.is_empty() {
            None
        } else {
            resolve_first_entity(scene, &g.goal_name)
        };
        let empty = HashSet::new();
        let actors = self.resolve_npc_targets(scene, &g.actor_pattern, &empty);
        if !actors.is_empty() {
            self.active_goal_text = Some("Союзник следует за вами".into());
        }
        for aid in actors {
            if let Some(a) = self.agent_mut(aid) {
                a.set_state(NpcState::Follow {
                    target,
                    stop_dist: 108.0,
                });
            }
        }
    }

    fn activate_lead_goal(&mut self, scene: &Scene, idx: usize) {
        let g = self.lead_goals[idx].clone();
        let Some(goal_pos) = resolve_first_pos(scene, &g.goal_name) else {
            return;
        };
        let empty = HashSet::new();
        let actors = self.resolve_npc_targets(scene, &g.actor_pattern, &empty);
        if !actors.is_empty() {
            let leader_name = self
                .agent(actors[0])
                .map(|a| a.display_name.clone())
                .unwrap_or_else(|| "проводником".into());
            self.active_goal_text = Some(format!("Следуйте за {leader_name}"));
        }
        for aid in actors {
            let Some(from) = scene.entities.get(aid).map(|e| e.pos) else {
                continue;
            };
            let flying = self.agent(aid).is_some_and(|a| a.flying);
            let path = self.nav.find_path(from, goal_pos, flying);
            if let Some(a) = self.agent_mut(aid) {
                a.set_state(NpcState::Lead {
                    goal_pos,
                    path,
                    wp: 0,
                    wait_dist: g.wait_dist,
                    arrived: false,
                    goal_source: Some(g.entity),
                });
            }
        }
    }

    fn activate_standoff_goal(&mut self, scene: &Scene, idx: usize) {
        let g = self.standoff_goals[idx].clone();
        let empty = HashSet::new();
        for aid in self.resolve_npc_targets(scene, &g.actor_pattern, &empty) {
            if let Some(a) = self.agent_mut(aid) {
                a.desired_anim = NpcAnimIntent::Alert;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn step(
        &mut self,
        scene: &mut Scene,
        killed: &HashSet<usize>,
        player_pos: Vec3,
        player_eye: Vec3,
        player_fwd: Vec3,
        dt: f32,
    ) -> NpcStepEffects {
        let mut fx = NpcStepEffects::default();

        // 1. Evaluate ai_script_conditions.
        self.tick_script_conditions(
            scene, killed, player_pos, player_eye, player_fwd, dt, &mut fx,
        );

        // 2. Update every active NPC agent.
        let count = self.agents.len();
        for idx in 0..count {
            let entity = self.agents[idx].entity;
            if killed.contains(&entity) {
                continue;
            }
            let Some(cur_ent) = scene.entities.get(entity) else {
                continue;
            };
            if cur_ent.hidden {
                continue;
            }
            self.agents[idx].state_timer += dt;
            self.agents[idx].repath_timer = (self.agents[idx].repath_timer - dt).max(0.0);
            self.agents[idx].use_cooldown = (self.agents[idx].use_cooldown - dt).max(0.0);
            self.agents[idx].police_warn_cooldown =
                (self.agents[idx].police_warn_cooldown - dt).max(0.0);
            self.agents[idx].chase_attack_cooldown =
                (self.agents[idx].chase_attack_cooldown - dt).max(0.0);

            // Stationary sensor/camera NPCs simply track target or player.
            if self.agents[idx].stationary {
                let target_pos = self.agents[idx]
                    .target_entity
                    .and_then(|tid| scene.entities.get(tid).map(|e| e.pos))
                    .unwrap_or(player_eye);
                let dist = cur_ent.pos.distance(target_pos);
                if dist < 900.0
                    && let Some(e_mut) = scene.entities.get_mut(entity)
                {
                    turn_toward_yaw(e_mut, target_pos, 90.0 * dt);
                }
                self.agents[idx].desired_anim = NpcAnimIntent::Idle;
                fx.anim_requests.push((entity, NpcAnimIntent::Idle));
                continue;
            }

            if self.agents[idx].scripting || matches!(self.agents[idx].state, NpcState::Scripted) {
                self.agents[idx].desired_anim = NpcAnimIntent::Scripted;
                continue;
            }

            // Metropolice guard / police goal / hostile chase behavior with hysteresis.
            if self.agents[idx].class == "npc_metropolice" {
                self.tick_metropolice(idx, scene, killed, player_pos, dt, &mut fx);
            }

            let cur_pos = scene.entities[entity].pos;
            let flying = self.agents[idx].flying;
            let walk_speed = self.agents[idx].walk_speed;
            let run_speed = self.agents[idx].run_speed;

            let state_snapshot = self.agents[idx].state.clone();
            match state_snapshot {
                NpcState::Idle => {
                    // Gently face player when friendly/neutral and close by.
                    let dist_p = cur_pos.distance(player_pos);
                    if dist_p < 180.0
                        && let Some(e_mut) = scene.entities.get_mut(entity)
                    {
                        turn_toward_yaw(e_mut, player_pos, 140.0 * dt);
                    }
                    self.agents[idx].desired_anim = NpcAnimIntent::Idle;
                }
                NpcState::LookAt { target, duration } => {
                    if let Some(e_mut) = scene.entities.get_mut(entity) {
                        turn_toward_yaw(e_mut, target, 180.0 * dt);
                    }
                    self.agents[idx].desired_anim = NpcAnimIntent::Idle;
                    let remaining = duration - dt;
                    if remaining <= 0.0 {
                        self.agents[idx].set_state(NpcState::Idle);
                    } else {
                        self.agents[idx].state = NpcState::LookAt {
                            target,
                            duration: remaining,
                        };
                    }
                }
                NpcState::WalkTo { dest, path, mut wp } => {
                    let arrived =
                        self.step_along_path(idx, scene, &path, &mut wp, walk_speed, flying, dt);
                    self.agents[idx].desired_anim = NpcAnimIntent::Walk;
                    if arrived {
                        if let Some(src) = self.agents[idx].actbusy_source.take() {
                            fx.io_events
                                .push((src, "OnNPCStartedBusy".into(), Some(entity)));
                        }
                        self.agents[idx].set_state(NpcState::Idle);
                    } else {
                        self.agents[idx].state = NpcState::WalkTo { dest, path, wp };
                    }
                }
                NpcState::RunTo { dest, path, mut wp } => {
                    let arrived =
                        self.step_along_path(idx, scene, &path, &mut wp, run_speed, flying, dt);
                    self.agents[idx].desired_anim = NpcAnimIntent::Run;
                    if arrived {
                        self.agents[idx].set_state(NpcState::Idle);
                    } else {
                        self.agents[idx].state = NpcState::RunTo { dest, path, wp };
                    }
                }
                NpcState::Follow { target, stop_dist } => {
                    let goal_pos = target
                        .and_then(|tid| scene.entities.get(tid).map(|e| e.pos))
                        .unwrap_or(player_pos);
                    let dist = flat_dist(cur_pos, goal_pos);
                    if dist > stop_dist + 24.0 {
                        let speed = if dist > stop_dist + 220.0 {
                            self.agents[idx].desired_anim = NpcAnimIntent::Run;
                            run_speed
                        } else {
                            self.agents[idx].desired_anim = NpcAnimIntent::Walk;
                            walk_speed
                        };
                        let path = self.nav.find_path(cur_pos, goal_pos, flying);
                        let mut wp = 0usize;
                        let _ = self.step_along_path(idx, scene, &path, &mut wp, speed, flying, dt);
                    } else {
                        if let Some(e_mut) = scene.entities.get_mut(entity) {
                            turn_toward_yaw(e_mut, goal_pos, 180.0 * dt);
                        }
                        self.agents[idx].desired_anim = NpcAnimIntent::Idle;
                    }
                }
                NpcState::Lead {
                    goal_pos,
                    path,
                    mut wp,
                    wait_dist,
                    mut arrived,
                    goal_source,
                } => {
                    let dist_player = flat_dist(cur_pos, player_pos);
                    if arrived {
                        if let Some(e_mut) = scene.entities.get_mut(entity) {
                            turn_toward_yaw(e_mut, player_pos, 160.0 * dt);
                        }
                        self.agents[idx].desired_anim = NpcAnimIntent::Idle;
                    } else if dist_player > wait_dist {
                        // Pause and look back for the player.
                        if let Some(e_mut) = scene.entities.get_mut(entity) {
                            turn_toward_yaw(e_mut, player_pos, 160.0 * dt);
                        }
                        self.agents[idx].desired_anim = NpcAnimIntent::Idle;
                    } else {
                        let done = self
                            .step_along_path(idx, scene, &path, &mut wp, walk_speed, flying, dt);
                        self.agents[idx].desired_anim = NpcAnimIntent::Walk;
                        if done {
                            arrived = true;
                            if let Some(src) = goal_source {
                                fx.io_events.push((src, "OnArrival".into(), Some(entity)));
                                fx.io_events.push((src, "OnSuccess".into(), Some(entity)));
                                if let Some(lg) =
                                    self.lead_goals.iter_mut().find(|g| g.entity == src)
                                {
                                    lg.arrived = true;
                                }
                            }
                            self.active_goal_text = None;
                        }
                    }
                    self.agents[idx].state = NpcState::Lead {
                        goal_pos,
                        path,
                        wp,
                        wait_dist,
                        arrived,
                        goal_source,
                    };
                }
                NpcState::Patrol {
                    corner_entity,
                    path,
                    mut wp,
                    running,
                } => {
                    let speed = if running { run_speed } else { walk_speed };
                    let arrived =
                        self.step_along_path(idx, scene, &path, &mut wp, speed, flying, dt);
                    self.agents[idx].desired_anim = if running {
                        NpcAnimIntent::Run
                    } else {
                        NpcAnimIntent::Walk
                    };
                    if arrived {
                        if let Some(cid) = corner_entity {
                            fx.io_events.push((cid, "OnPass".into(), Some(entity)));
                            let next_name = scene
                                .entities
                                .get(cid)
                                .and_then(|e| clean_opt(e.property("target")));
                            if let Some(nn) = next_name
                                && let Some(next_cid) = resolve_first_entity(scene, &nn)
                                && next_cid != cid
                            {
                                let next_pos = scene.entities[next_cid].pos;
                                let from = scene.entities[entity].pos;
                                let next_path = self.nav.find_path(from, next_pos, flying);
                                self.agents[idx].state = NpcState::Patrol {
                                    corner_entity: Some(next_cid),
                                    path: next_path,
                                    wp: 0,
                                    running,
                                };
                                fx.anim_requests
                                    .push((entity, self.agents[idx].desired_anim));
                                continue;
                            }
                        }
                        self.agents[idx].set_state(NpcState::Idle);
                    } else {
                        self.agents[idx].state = NpcState::Patrol {
                            corner_entity,
                            path,
                            wp,
                            running,
                        };
                    }
                }
                NpcState::Scripted => {
                    self.agents[idx].desired_anim = NpcAnimIntent::Scripted;
                }
            }

            fx.anim_requests
                .push((entity, self.agents[idx].desired_anim));
        }

        fx.active_goal = self.active_goal_text.clone();
        fx
    }

    fn tick_metropolice(
        &mut self,
        idx: usize,
        scene: &mut Scene,
        killed: &HashSet<usize>,
        player_pos: Vec3,
        dt: f32,
        fx: &mut NpcStepEffects,
    ) {
        let entity = self.agents[idx].entity;
        let cop_pos = scene.entities[entity].pos;

        // 1. Active ai_goal_police: guard post & warn/push player gently without softlocking.
        if let Some(pg_ent) = self.agents[idx].police_goal {
            if killed.contains(&pg_ent) {
                self.agents[idx].police_goal = None;
            } else if let Some(pg_idx) = self.police_goals.iter().position(|g| g.entity == pg_ent) {
                let pg_pos = self.police_goals[pg_idx].pos;
                let pg_yaw = self.police_goals[pg_idx].yaw;
                let pg_radius = self.police_goals[pg_idx].radius;
                let dist_to_post = flat_dist(cop_pos, pg_pos);
                let dist_player = flat_dist(player_pos, pg_pos);

                if dist_player < pg_radius + 44.0 && (player_pos.z - pg_pos.z).abs() < 96.0 {
                    if let Some(e_mut) = scene.entities.get_mut(entity) {
                        turn_toward_yaw(e_mut, player_pos, 220.0 * dt);
                    }
                    let push_dir = Vec3::new(player_pos.x - pg_pos.x, player_pos.y - pg_pos.y, 0.0)
                        .normalize_or_zero();
                    if dist_player < pg_radius + 16.0 {
                        fx.player_push += push_dir * (180.0 * dt);
                    }
                    if self.agents[idx].police_warn_cooldown <= 0.0 {
                        self.agents[idx].police_warn_cooldown = 3.0;
                        let pg = &mut self.police_goals[pg_idx];
                        pg.warn_count = pg.warn_count.saturating_add(1);
                        let ev = if pg.warn_count == 1 {
                            "OnFirstWarning"
                        } else {
                            "OnSecondWarning"
                        };
                        fx.io_events.push((pg_ent, ev.into(), Some(entity)));
                    }
                } else if dist_to_post < 24.0
                    && matches!(self.agents[idx].state, NpcState::Idle)
                    && let Some(e_mut) = scene.entities.get_mut(entity)
                {
                    let diff = ((pg_yaw - e_mut.angles.y + 540.0) % 360.0) - 180.0;
                    e_mut.angles.y += diff.clamp(-140.0 * dt, 140.0 * dt);
                }
                return;
            }
        }

        // 2. Hostile metropolice chase with hysteresis so it doesn't flicker.
        if self.agents[idx].player_disposition == Disposition::Hate {
            let dist = cop_pos.distance(player_pos);
            let chase_enter = 480.0;
            let chase_exit = 720.0;
            if !self.agents[idx].chasing_player
                && dist <= chase_enter
                && self.agents[idx].state_timer >= 0.4
            {
                self.agents[idx].chasing_player = true;
                self.command_move_to(scene, entity, player_pos, true);
            } else if self.agents[idx].chasing_player {
                if dist > chase_exit && self.agents[idx].state_timer >= 0.5 {
                    self.agents[idx].chasing_player = false;
                    self.agents[idx].set_state(NpcState::Idle);
                } else if dist < 64.0 {
                    if let Some(e_mut) = scene.entities.get_mut(entity) {
                        turn_toward_yaw(e_mut, player_pos, 260.0 * dt);
                    }
                    if self.agents[idx].chase_attack_cooldown <= 0.0 {
                        self.agents[idx].chase_attack_cooldown = 1.6;
                        fx.player_damage += 6.0;
                        let push =
                            Vec3::new(player_pos.x - cop_pos.x, player_pos.y - cop_pos.y, 0.0)
                                .normalize_or_zero();
                        fx.player_push += push * 140.0;
                    }
                } else if self.agents[idx].repath_timer <= 0.0 {
                    self.agents[idx].repath_timer = 0.45;
                    self.command_move_to(scene, entity, player_pos, true);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn tick_script_conditions(
        &mut self,
        scene: &Scene,
        killed: &HashSet<usize>,
        player_pos: Vec3,
        player_eye: Vec3,
        player_fwd: Vec3,
        dt: f32,
        fx: &mut NpcStepEffects,
    ) {
        for cond in &mut self.conditions {
            if cond.disabled || cond.satisfied || killed.contains(&cond.entity) {
                continue;
            }
            cond.elapsed += dt;
            if cond.max_timeout > 0.0 && cond.elapsed >= cond.max_timeout {
                cond.satisfied = true;
                cond.disabled = true;
                fx.io_events
                    .push((cond.entity, "OnConditionsTimeout".into(), None));
                fx.io_events
                    .push((cond.entity, "OnConditionsSatisfied".into(), None));
                continue;
            }
            if cond.min_timeout > 0.0 && cond.elapsed < cond.min_timeout {
                continue;
            }

            let actor_pos = if !cond.actor_name.is_empty() {
                resolve_first_pos(scene, &cond.actor_name)
            } else {
                None
            };
            let target_pos = if !cond.target_name.is_empty() {
                resolve_first_pos(scene, &cond.target_name)
            } else {
                scene.entities.get(cond.entity).map(|e| e.pos)
            };

            let mut ok = true;
            if cond.player_actor_prox.abs() > 1e-3
                && let Some(ap) = actor_pos
            {
                let d = player_pos.distance(ap);
                if cond.player_actor_prox > 0.0 {
                    ok &= d <= cond.player_actor_prox;
                } else {
                    ok &= d >= -cond.player_actor_prox;
                }
            }
            if cond.player_target_prox.abs() > 1e-3
                && let Some(tp) = target_pos
            {
                let d = player_pos.distance(tp);
                if cond.player_target_prox > 0.0 {
                    ok &= d <= cond.player_target_prox;
                } else {
                    ok &= d >= -cond.player_target_prox;
                }
            }
            if cond.player_actor_fov > 0.0
                && cond.player_actor_fov < 359.0
                && let Some(ap) = actor_pos
            {
                let dir = (ap + Vec3::Z * 48.0 - player_eye).normalize_or_zero();
                let cos_half = (cond.player_actor_fov * 0.5).to_radians().cos();
                ok &= player_fwd.dot(dir) >= cos_half;
            }
            if cond.player_target_fov > 0.0
                && cond.player_target_fov < 359.0
                && let Some(tp) = target_pos
            {
                let dir = (tp - player_eye).normalize_or_zero();
                let cos_half = (cond.player_target_fov * 0.5).to_radians().cos();
                ok &= player_fwd.dot(dir) >= cos_half;
            }

            if ok {
                cond.hold_elapsed += dt;
                if cond.hold_elapsed >= cond.required_time {
                    cond.satisfied = true;
                    cond.disabled = true;
                    fx.io_events
                        .push((cond.entity, "OnConditionsSatisfied".into(), None));
                }
            } else {
                cond.hold_elapsed = 0.0;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn step_along_path(
        &mut self,
        idx: usize,
        scene: &mut Scene,
        path: &[Vec3],
        wp: &mut usize,
        speed: f32,
        flying: bool,
        dt: f32,
    ) -> bool {
        let entity = self.agents[idx].entity;
        let Some(start_pos) = scene.entities.get(entity).map(|e| e.pos) else {
            return true;
        };
        if *wp >= path.len() {
            return true;
        }
        let target = path[*wp];
        let delta = if flying {
            target - start_pos
        } else {
            Vec3::new(target.x - start_pos.x, target.y - start_pos.y, 0.0)
        };
        let dist = delta.length();
        let arrive_rad = (speed * dt).max(10.0);
        if dist <= arrive_rad {
            if let Some(e_mut) = scene.entities.get_mut(entity) {
                e_mut.pos.x = target.x;
                e_mut.pos.y = target.y;
                if flying {
                    e_mut.pos.z = target.z;
                }
            }
            *wp += 1;
            self.agents[idx].stuck_timer = 0.0;
            return *wp >= path.len();
        }

        let dir = delta / dist;
        let step_len = (speed * dt).min(dist);
        let mut next = start_pos + dir * step_len;

        if !flying {
            // Collision-safe horizontal step with X/Y slide and step-up.
            let candidate_ok = |p: Vec3| !npc_collides(scene, p, entity);
            if !candidate_ok(next) {
                let raised = next + Vec3::Z * NPC_STEP_HEIGHT;
                if candidate_ok(raised) {
                    next = raised;
                } else {
                    let try_x = Vec3::new(next.x, start_pos.y, start_pos.z);
                    let try_y = Vec3::new(start_pos.x, next.y, start_pos.z);
                    if candidate_ok(try_x) {
                        next = try_x;
                    } else if candidate_ok(try_y) {
                        next = try_y;
                    } else {
                        next = start_pos;
                    }
                }
            }
            // Snap gently to floor underneath.
            if let Some(gz) = ground_z_below(scene, next, 72.0, Some(entity)) {
                next.z = gz;
            }
        }

        if let Some(e_mut) = scene.entities.get_mut(entity) {
            e_mut.pos = next;
            turn_toward_yaw(e_mut, target, 220.0 * dt);
        }

        // Stuck detection & graceful recovery so scripted scenes never softlock.
        let moved = next.distance(self.agents[idx].last_progress_pos);
        if moved > 1.5 {
            self.agents[idx].last_progress_pos = next;
            self.agents[idx].stuck_timer = 0.0;
        } else {
            self.agents[idx].stuck_timer += dt;
            if self.agents[idx].stuck_timer > 1.8 {
                *wp += 1;
                self.agents[idx].stuck_timer = 0.0;
                return *wp >= path.len();
            }
        }
        false
    }
}

/// Raycast straight down from `pos.z + 24.0` to find the highest solid floor within `max_drop`.
pub fn ground_z_below(
    scene: &Scene,
    pos: Vec3,
    max_drop: f32,
    exclude_entity: Option<usize>,
) -> Option<f32> {
    let origin = Vec3::new(pos.x, pos.y, pos.z + 24.0);
    let dir = Vec3::NEG_Z;
    let max_t = 24.0 + max_drop.max(1.0);
    let mut best_t = max_t;
    let mut hit_z = None;

    for (idx, e) in scene.entities.iter().enumerate() {
        if Some(idx) == exclude_entity || !e.solid || e.hidden || e.kind == Kind::Trigger {
            continue;
        }
        let Some(mesh_id) = e.mesh else {
            continue;
        };
        let Some(mesh) = scene.meshes.get(mesh_id) else {
            continue;
        };
        let b = scene.bounds(e);
        if pos.x < b.min.x || pos.x > b.max.x || pos.y < b.min.y || pos.y > b.max.y {
            continue;
        }
        if b.max.z < origin.z - best_t || b.min.z > origin.z {
            continue;
        }
        if mesh_id == 0 && e.angles.length_squared() < 1e-6 {
            let t = origin.z - b.max.z;
            if t >= 0.0 && t < best_t {
                best_t = t;
                hit_z = Some(b.max.z);
            }
            continue;
        }
        let inv = e.transform().inverse();
        let ro = inv.transform_point3(origin);
        let rd = inv.transform_vector3(dir);
        let world = e.transform();
        for tri in mesh.indices.as_chunks::<3>().0 {
            let a = mesh.vertices[tri[0] as usize].pos;
            let ab = mesh.vertices[tri[1] as usize].pos - a;
            let ac = mesh.vertices[tri[2] as usize].pos - a;
            let pvec = rd.cross(ac);
            let det = ab.dot(pvec);
            if det.abs() < 1e-8 {
                continue;
            }
            let inv_det = 1.0 / det;
            let tvec = ro - a;
            let u = tvec.dot(pvec) * inv_det;
            if !(0.0..=1.0).contains(&u) {
                continue;
            }
            let qvec = tvec.cross(ab);
            let v = rd.dot(qvec) * inv_det;
            if v < 0.0 || u + v > 1.0 {
                continue;
            }
            let t = ac.dot(qvec) * inv_det;
            if t >= 0.0 {
                let world_hit = world.transform_point3(ro + rd * t);
                let dz = origin.z - world_hit.z;
                if dz >= 0.0 && dz < best_t {
                    best_t = dz;
                    hit_z = Some(world_hit.z);
                }
            }
        }
    }
    hit_z
}

fn npc_collides(scene: &Scene, pos: Vec3, exclude: usize) -> bool {
    let nbox = Bounds {
        min: Vec3::new(pos.x - NPC_HALF, pos.y - NPC_HALF, pos.z + 4.0),
        max: Vec3::new(pos.x + NPC_HALF, pos.y + NPC_HALF, pos.z + NPC_HEIGHT),
    };
    for (idx, e) in scene.entities.iter().enumerate() {
        if idx == exclude || !e.solid || e.hidden || e.kind == Kind::Trigger {
            continue;
        }
        let Some(mesh_id) = e.mesh else {
            continue;
        };
        let b = scene.bounds(e);
        if !(nbox.min.x < b.max.x
            && nbox.max.x > b.min.x
            && nbox.min.y < b.max.y
            && nbox.max.y > b.min.y
            && nbox.min.z < b.max.z
            && nbox.max.z > b.min.z)
        {
            continue;
        }
        if mesh_id == 0 && e.angles.length_squared() < 1e-6 {
            return true;
        }
        let Some(mesh) = scene.meshes.get(mesh_id) else {
            continue;
        };
        let world = e.transform();
        for tri in mesh.indices.as_chunks::<3>().0 {
            let a = world.transform_point3(mesh.vertices[tri[0] as usize].pos);
            let b = world.transform_point3(mesh.vertices[tri[1] as usize].pos);
            let c = world.transform_point3(mesh.vertices[tri[2] as usize].pos);
            let tmin = a.min(b).min(c);
            let tmax = a.max(b).max(c);
            if nbox.min.x < tmax.x
                && nbox.max.x > tmin.x
                && nbox.min.y < tmax.y
                && nbox.max.y > tmin.y
                && nbox.min.z < tmax.z
                && nbox.max.z > tmin.z
            {
                let n = (b - a).cross(c - a);
                // Ignore near-horizontal floor triangles during horizontal clearance test.
                if n.length_squared() > 1e-6 && n.z.abs() / n.length() < 0.72 {
                    return true;
                }
            }
        }
    }
    false
}

fn turn_toward_yaw(ent: &mut Entity, target: Vec3, max_delta: f32) {
    let d = target - ent.pos;
    if d.x.abs() > 1e-3 || d.y.abs() > 1e-3 {
        let target_yaw = d.y.atan2(d.x).to_degrees();
        let diff = ((target_yaw - ent.angles.y + 540.0) % 360.0) - 180.0;
        ent.angles.y += diff.clamp(-max_delta, max_delta);
    }
}

fn flat_dist(a: Vec3, b: Vec3) -> f32 {
    Vec3::new(a.x - b.x, a.y - b.y, 0.0).length()
}

fn clean_opt(s: Option<&str>) -> Option<String> {
    s.map(str::trim)
        .filter(|v| !v.is_empty())
        .map(ToOwned::to_owned)
}

fn resolve_first_entity(scene: &Scene, name: &str) -> Option<usize> {
    if let TargetResolution::Entities(found) = resolve_targets(scene, name, None, None) {
        found.first().copied()
    } else {
        None
    }
}

fn resolve_first_pos(scene: &Scene, name: &str) -> Option<Vec3> {
    resolve_first_entity(scene, name).map(|id| scene.entities[id].pos)
}

fn npc_display_name(class: &str, e: &Entity) -> String {
    e.property("displayname")
        .or_else(|| e.property("targetname"))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| class.strip_prefix("npc_").unwrap_or(&e.name))
        .replace('_', " ")
}
