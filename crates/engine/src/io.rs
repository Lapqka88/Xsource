//! Source 1 Entity I/O event queue, target resolution and logic entities.
use crate::{Entity, Scene};

pub const MAX_PENDING_EVENTS: usize = 4096;
pub const MAX_EVENT_LOG: usize = 128;

#[derive(Clone, Debug, PartialEq)]
pub struct IoOutput {
    pub event: String,
    pub target: String,
    pub input: String,
    pub param: String,
    pub delay: f32,
    pub times_left: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PendingEvent {
    pub fire_at: f32,
    pub seq: u64,
    pub activator: Option<usize>,
    pub caller: Option<usize>,
    pub target: String,
    pub input: String,
    pub param: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TargetResolution {
    Player,
    Entities(Vec<usize>),
}

#[derive(Clone, Debug, Default)]
pub struct IoQueue {
    pub outputs: Vec<Vec<IoOutput>>,
    pub pending: Vec<PendingEvent>,
    next_seq: u64,
    pub fired_count: u64,
    pub event_log: Vec<String>,
}

impl IoQueue {
    pub fn from_scene(scene: &Scene) -> Self {
        let outputs = scene.entities.iter().map(collect_entity_outputs).collect();
        Self {
            outputs,
            pending: Vec::new(),
            next_seq: 0,
            fired_count: 0,
            event_log: Vec::new(),
        }
    }

    pub fn push_entity_outputs(&mut self, entity: &Entity) {
        self.outputs.push(collect_entity_outputs(entity));
    }

    pub fn push_log(&mut self, msg: String) {
        if self.event_log.len() >= MAX_EVENT_LOG {
            self.event_log.remove(0);
        }
        self.event_log.push(msg);
    }

    pub fn schedule(&mut self, mut event: PendingEvent) {
        if self.pending.len() >= MAX_PENDING_EVENTS {
            return;
        }
        event.seq = self.next_seq;
        self.next_seq = self.next_seq.wrapping_add(1);
        self.pending.push(event);
    }

    pub fn fire_output(
        &mut self,
        source: usize,
        event: &str,
        activator: Option<usize>,
        now: f32,
        override_param: Option<&str>,
    ) {
        let Some(list) = self.outputs.get_mut(source) else {
            return;
        };
        let mut to_queue = Vec::new();
        for out in list.iter_mut() {
            if !out.event.eq_ignore_ascii_case(event) || out.times_left == 0 {
                continue;
            }
            if out.times_left > 0 {
                out.times_left -= 1;
            }
            let param = if out.param.is_empty() {
                override_param.unwrap_or("").to_owned()
            } else {
                out.param.clone()
            };
            to_queue.push(PendingEvent {
                fire_at: now + out.delay.max(0.0),
                seq: 0,
                activator,
                caller: Some(source),
                target: out.target.clone(),
                input: out.input.clone(),
                param,
            });
        }
        for ev in to_queue {
            self.schedule(ev);
        }
    }

    pub fn cancel_pending_from(&mut self, caller: usize) {
        self.pending.retain(|ev| ev.caller != Some(caller));
    }

    pub fn pop_ready(&mut self, now: f32) -> Vec<PendingEvent> {
        let mut ready = Vec::new();
        let mut i = 0;
        while i < self.pending.len() {
            if self.pending[i].fire_at <= now + 1e-6 {
                ready.push(self.pending.swap_remove(i));
            } else {
                i += 1;
            }
        }
        ready.sort_by(|a, b| a.fire_at.total_cmp(&b.fire_at).then(a.seq.cmp(&b.seq)));
        ready
    }
}

pub fn parse_output_value(event: &str, raw: &str) -> Option<IoOutput> {
    let sep = if raw.contains('\u{1b}') {
        '\u{1b}'
    } else {
        ','
    };
    let mut parts = raw.split(sep);
    let target = parts.next()?.trim();
    let input = parts.next()?.trim();
    if target.is_empty() || input.is_empty() {
        return None;
    }
    let param = parts.next().map(str::trim).unwrap_or("").to_owned();
    let delay = parts
        .next()
        .and_then(|s| s.trim().parse::<f32>().ok())
        .filter(|v| v.is_finite() && *v >= 0.0)
        .unwrap_or(0.0);
    let times_left = parts
        .next()
        .and_then(|s| s.trim().parse::<i32>().ok())
        .map_or(-1, |n| if n < -1 { -1 } else { n });
    Some(IoOutput {
        event: event.to_owned(),
        target: target.to_owned(),
        input: input.to_owned(),
        param,
        delay,
        times_left,
    })
}

pub fn collect_entity_outputs(entity: &Entity) -> Vec<IoOutput> {
    let mut out = Vec::new();
    for (k, v) in &entity.properties {
        let lower = k.to_ascii_lowercase();
        let is_output = lower.starts_with("on") || lower == "outvalue";
        if !is_output || (!v.contains('\u{1b}') && !v.contains(',')) {
            continue;
        }
        if let Some(parsed) = parse_output_value(k, v) {
            out.push(parsed);
        }
    }
    out
}

pub fn entity_targetname(entity: &Entity) -> &str {
    entity
        .property("targetname")
        .filter(|s| !s.is_empty())
        .unwrap_or(entity.name.as_str())
}

pub fn resolve_targets(
    scene: &Scene,
    target: &str,
    caller: Option<usize>,
    activator: Option<usize>,
) -> TargetResolution {
    let t = target.trim();
    if t.is_empty() {
        return TargetResolution::Entities(Vec::new());
    }
    if t.eq_ignore_ascii_case("!player") {
        return TargetResolution::Player;
    }
    if t.eq_ignore_ascii_case("!self") || t.eq_ignore_ascii_case("!caller") {
        return TargetResolution::Entities(caller.into_iter().collect());
    }
    if t.eq_ignore_ascii_case("!activator") {
        return match activator {
            Some(id) if id < scene.entities.len() => TargetResolution::Entities(vec![id]),
            _ => TargetResolution::Player,
        };
    }
    if let Some(prefix) = t.strip_suffix('*') {
        let prefix_lower = prefix.to_ascii_lowercase();
        let hits = scene
            .entities
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                let tn = e.property("targetname").unwrap_or("");
                tn.to_ascii_lowercase().starts_with(&prefix_lower)
                    || e.name.to_ascii_lowercase().starts_with(&prefix_lower)
            })
            .map(|(i, _)| i)
            .collect();
        return TargetResolution::Entities(hits);
    }
    let exact: Vec<usize> = scene
        .entities
        .iter()
        .enumerate()
        .filter(|(_, e)| {
            e.property("targetname")
                .is_some_and(|tn| tn.eq_ignore_ascii_case(t))
                || e.name.eq_ignore_ascii_case(t)
        })
        .map(|(i, _)| i)
        .collect();
    if !exact.is_empty() {
        return TargetResolution::Entities(exact);
    }
    let by_class = scene
        .entities
        .iter()
        .enumerate()
        .filter(|(_, e)| {
            e.property("classname")
                .is_some_and(|c| c.eq_ignore_ascii_case(t))
        })
        .map(|(i, _)| i)
        .collect();
    TargetResolution::Entities(by_class)
}

pub fn prop_f32(e: &Entity, key: &str, default: f32) -> f32 {
    e.property(key)
        .and_then(|s| s.trim().parse::<f32>().ok())
        .filter(|v| v.is_finite())
        .unwrap_or(default)
}

pub fn prop_i32(e: &Entity, key: &str, default: i32) -> i32 {
    e.property(key)
        .and_then(|s| s.trim().parse::<i32>().ok())
        .unwrap_or(default)
}

pub fn prop_bool(e: &Entity, key: &str, default: bool) -> bool {
    e.property(key).map(parse_bool_str).unwrap_or(default)
}

pub fn prop_flags(e: &Entity) -> u32 {
    e.property("spawnflags")
        .and_then(|s| s.trim().parse::<u32>().ok())
        .unwrap_or(0)
}

pub fn parse_bool_str(s: &str) -> bool {
    let t = s.trim();
    if let Ok(n) = t.parse::<f32>() {
        n != 0.0
    } else {
        t.eq_ignore_ascii_case("true") || t.eq_ignore_ascii_case("yes")
    }
}

fn filter_negated(e: &Entity) -> bool {
    let Some(raw) = e.property("Negated") else {
        return false;
    };
    let lower = raw.trim().to_ascii_lowercase();
    if lower.starts_with("disallow") {
        return true;
    }
    if lower.starts_with("allow") {
        return false;
    }
    parse_bool_str(&lower)
}

fn wildcard_eq_ignore_ascii(pattern: &str, candidate: &str) -> bool {
    let pat = pattern.trim();
    if pat.is_empty() {
        return false;
    }
    if let Some(prefix) = pat.strip_suffix('*') {
        candidate
            .to_ascii_lowercase()
            .starts_with(&prefix.to_ascii_lowercase())
    } else {
        candidate.eq_ignore_ascii_case(pat)
    }
}

pub fn eval_filter_entity(
    scene: &Scene,
    filter_id: usize,
    activator: Option<usize>,
    depth: u32,
) -> bool {
    if depth > 8 {
        return true;
    }
    let Some(fe) = scene.entities.get(filter_id) else {
        return true;
    };
    let class = fe.property("classname").unwrap_or("").to_ascii_lowercase();
    let negated = filter_negated(fe);
    let matched = match class.as_str() {
        "filter_activator_name" => {
            let needle = fe.property("filtername").unwrap_or("").trim();
            if needle.is_empty() {
                true
            } else if let Some(aid) = activator.and_then(|id| scene.entities.get(id)) {
                let tn = aid.property("targetname").unwrap_or("");
                wildcard_eq_ignore_ascii(needle, tn) || wildcard_eq_ignore_ascii(needle, &aid.name)
            } else {
                needle.eq_ignore_ascii_case("!player") || needle.eq_ignore_ascii_case("player")
            }
        }
        "filter_activator_class" => {
            let needle = fe.property("filterclass").unwrap_or("").trim();
            if needle.is_empty() {
                true
            } else if let Some(aid) = activator.and_then(|id| scene.entities.get(id)) {
                let ac = aid.property("classname").unwrap_or("");
                wildcard_eq_ignore_ascii(needle, ac)
            } else {
                needle.eq_ignore_ascii_case("player")
            }
        }
        "filter_multi" => {
            let or_mode = prop_i32(fe, "filtertype", 0) == 1;
            let mut results = Vec::new();
            for i in 1..=5 {
                let key = format!("Filter{:02}", i);
                if let Some(sub_name) = fe.property(&key).map(str::trim).filter(|s| !s.is_empty())
                    && let TargetResolution::Entities(found) =
                        resolve_targets(scene, sub_name, Some(filter_id), activator)
                    && let Some(&sub_id) = found.first()
                {
                    results.push(eval_filter_entity(scene, sub_id, activator, depth + 1));
                }
            }
            if results.is_empty() {
                true
            } else if or_mode {
                results.into_iter().any(|b| b)
            } else {
                results.into_iter().all(|b| b)
            }
        }
        _ => true,
    };
    if negated { !matched } else { matched }
}

pub fn passes_filter(scene: &Scene, filter_name: &str, activator: Option<usize>) -> bool {
    let trimmed = filter_name.trim();
    if trimmed.is_empty() {
        return true;
    }
    let TargetResolution::Entities(found) = resolve_targets(scene, trimmed, None, activator) else {
        return true;
    };
    let Some(&fid) = found.first() else {
        return true;
    };
    eval_filter_entity(scene, fid, activator, 0)
}

pub fn handle_filter_test(
    scene: &Scene,
    filter_id: usize,
    activator: Option<usize>,
    now: f32,
    io: &mut IoQueue,
) {
    let ok = eval_filter_entity(scene, filter_id, activator, 0);
    let ev = if ok { "OnPass" } else { "OnFail" };
    io.fire_output(filter_id, ev, activator, now, None);
}

fn next_rand_unit(state: &mut u64) -> f32 {
    let mut x = *state;
    if x == 0 {
        x = 0x9e37_79b9_7f4a_7c15;
    }
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    *state = x;
    ((x >> 40) as f32) / ((1u32 << 24) as f32)
}

fn format_number(v: f32) -> String {
    if (v - v.round()).abs() < 1e-4 {
        format!("{}", v.round() as i64)
    } else {
        format!("{v:.4}")
    }
}

#[derive(Clone, Debug)]
pub enum LogicEntity {
    Auto {
        fired: bool,
    },
    Relay {
        disabled: bool,
        only_once: bool,
        fired: bool,
    },
    Timer {
        disabled: bool,
        refire_time: f32,
        use_random: bool,
        lower: f32,
        upper: f32,
        next_fire: f32,
        rng: u64,
    },
    Branch {
        value: bool,
    },
    Case {
        cases: Box<[Option<String>; 16]>,
        shuffle_bag: Vec<usize>,
        rng: u64,
    },
    Counter {
        disabled: bool,
        value: f32,
        min: f32,
        max: f32,
        hit_min: bool,
        hit_max: bool,
    },
    Compare {
        value: f32,
        compare_value: f32,
    },
    Remap {
        disabled: bool,
        in1: f32,
        in2: f32,
        out1: f32,
        out2: f32,
        ignore_oob: bool,
        clamp: bool,
    },
}

impl LogicEntity {
    pub fn from_entity(idx: usize, e: &Entity) -> Option<Self> {
        let class = e.property("classname")?.to_ascii_lowercase();
        let seed = ((idx as u64).wrapping_add(1)).wrapping_mul(0x517c_c1b7_2722_0a95);
        match class.as_str() {
            "logic_auto" => Some(Self::Auto { fired: false }),
            "logic_relay" => {
                let flags = prop_flags(e);
                Some(Self::Relay {
                    disabled: prop_bool(e, "StartDisabled", false),
                    only_once: flags & 1 != 0,
                    fired: false,
                })
            }
            "logic_timer" => {
                let disabled = prop_bool(e, "StartDisabled", false);
                let refire_time = prop_f32(e, "RefireTime", 1.0).max(0.01);
                let use_random = prop_bool(e, "UseRandomTime", false);
                let lower = prop_f32(e, "LowerRandomBound", refire_time).max(0.01);
                let upper = prop_f32(e, "UpperRandomBound", lower).max(lower);
                let mut rng = seed;
                let interval = if use_random {
                    lower + (upper - lower) * next_rand_unit(&mut rng)
                } else {
                    refire_time
                };
                Some(Self::Timer {
                    disabled,
                    refire_time,
                    use_random,
                    lower,
                    upper,
                    next_fire: interval,
                    rng,
                })
            }
            "logic_branch" => Some(Self::Branch {
                value: prop_bool(e, "InitialValue", false),
            }),
            "logic_case" => {
                let mut cases: Box<[Option<String>; 16]> = Box::new(std::array::from_fn(|_| None));
                for (i, slot) in cases.iter_mut().enumerate() {
                    let key = format!("Case{:02}", i + 1);
                    if let Some(val) = e.property(&key) {
                        *slot = Some(val.to_owned());
                    }
                }
                Some(Self::Case {
                    cases,
                    shuffle_bag: Vec::new(),
                    rng: seed,
                })
            }
            "math_counter" => {
                let min = prop_f32(e, "min", 0.0);
                let max = prop_f32(e, "max", 0.0);
                let start = prop_f32(e, "startvalue", 0.0);
                let value = if min < max {
                    start.clamp(min, max)
                } else {
                    start
                };
                Some(Self::Counter {
                    disabled: prop_bool(e, "StartDisabled", false),
                    value,
                    min,
                    max,
                    hit_min: min < max && value <= min + 1e-5,
                    hit_max: min < max && value >= max - 1e-5,
                })
            }
            "logic_compare" => Some(Self::Compare {
                value: prop_f32(e, "InitialValue", 0.0),
                compare_value: prop_f32(e, "CompareValue", 0.0),
            }),
            "math_remap" => {
                let flags = prop_flags(e);
                Some(Self::Remap {
                    disabled: prop_bool(e, "StartDisabled", false),
                    in1: prop_f32(e, "in1", 0.0),
                    in2: prop_f32(e, "in2", 1.0),
                    out1: prop_f32(e, "out1", 0.0),
                    out2: prop_f32(e, "out2", 1.0),
                    ignore_oob: flags & 1 != 0,
                    clamp: flags & 2 != 0,
                })
            }
            _ => None,
        }
    }

    pub fn handle_input(
        &mut self,
        entity_idx: usize,
        input: &str,
        param: &str,
        activator: Option<usize>,
        now: f32,
        io: &mut IoQueue,
    ) {
        let cmd = input.to_ascii_lowercase();
        match self {
            Self::Auto { .. } => {}
            Self::Relay {
                disabled,
                only_once,
                fired,
            } => match cmd.as_str() {
                "trigger" => {
                    if !*disabled && (!*only_once || !*fired) {
                        *fired = true;
                        io.fire_output(entity_idx, "OnTrigger", activator, now, None);
                    }
                }
                "enable" => *disabled = false,
                "disable" => *disabled = true,
                "toggle" => *disabled = !*disabled,
                "cancelpending" => io.cancel_pending_from(entity_idx),
                _ => {}
            },
            Self::Timer {
                disabled,
                refire_time,
                use_random,
                lower,
                upper,
                next_fire,
                rng,
            } => {
                let pick_interval =
                    |rng: &mut u64, use_random: bool, refire: f32, lo: f32, hi: f32| {
                        if use_random {
                            lo + (hi - lo) * next_rand_unit(rng)
                        } else {
                            refire
                        }
                    };
                match cmd.as_str() {
                    "enable" => {
                        if *disabled {
                            *disabled = false;
                            *next_fire =
                                now + pick_interval(rng, *use_random, *refire_time, *lower, *upper);
                        }
                    }
                    "disable" => *disabled = true,
                    "toggle" => {
                        *disabled = !*disabled;
                        if !*disabled {
                            *next_fire =
                                now + pick_interval(rng, *use_random, *refire_time, *lower, *upper);
                        }
                    }
                    "firetimer" => {
                        io.fire_output(entity_idx, "OnTimer", activator, now, None);
                        *next_fire =
                            now + pick_interval(rng, *use_random, *refire_time, *lower, *upper);
                    }
                    "resettimer" => {
                        *next_fire =
                            now + pick_interval(rng, *use_random, *refire_time, *lower, *upper);
                    }
                    "refiretime" => {
                        if let Ok(v) = param.trim().parse::<f32>()
                            && v.is_finite()
                        {
                            *refire_time = v.max(0.01);
                        }
                    }
                    "lowerrandombound" => {
                        if let Ok(v) = param.trim().parse::<f32>()
                            && v.is_finite()
                        {
                            *lower = v.max(0.01);
                            if *upper < *lower {
                                *upper = *lower;
                            }
                        }
                    }
                    "upperrandombound" => {
                        if let Ok(v) = param.trim().parse::<f32>()
                            && v.is_finite()
                        {
                            *upper = v.max(*lower);
                        }
                    }
                    _ => {}
                }
            }
            Self::Branch { value } => match cmd.as_str() {
                "setvalue" => *value = parse_bool_str(param),
                "setvaluetest" => {
                    *value = parse_bool_str(param);
                    let ev = if *value { "OnTrue" } else { "OnFalse" };
                    io.fire_output(entity_idx, ev, activator, now, None);
                }
                "toggle" => *value = !*value,
                "toggletest" => {
                    *value = !*value;
                    let ev = if *value { "OnTrue" } else { "OnFalse" };
                    io.fire_output(entity_idx, ev, activator, now, None);
                }
                "test" => {
                    let ev = if *value { "OnTrue" } else { "OnFalse" };
                    io.fire_output(entity_idx, ev, activator, now, None);
                }
                _ => {}
            },
            Self::Case {
                cases,
                shuffle_bag,
                rng,
            } => match cmd.as_str() {
                "invalue" => {
                    let needle = param.trim();
                    let found = cases.iter().enumerate().find_map(|(i, slot)| {
                        slot.as_deref()
                            .filter(|s| s.eq_ignore_ascii_case(needle))
                            .map(|_| i)
                    });
                    if let Some(i) = found {
                        let ev = format!("OnCase{:02}", i + 1);
                        io.fire_output(entity_idx, &ev, activator, now, Some(needle));
                    } else {
                        io.fire_output(entity_idx, "OnDefault", activator, now, Some(needle));
                    }
                }
                "pickrandom" => {
                    let valid: Vec<usize> = io
                        .outputs
                        .get(entity_idx)
                        .map(|outs| {
                            (1..=16)
                                .filter(|n| {
                                    let ev = format!("OnCase{n:02}");
                                    outs.iter().any(|o| o.event.eq_ignore_ascii_case(&ev))
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    if !valid.is_empty() {
                        let pick = ((next_rand_unit(rng) * valid.len() as f32) as usize)
                            .min(valid.len() - 1);
                        let ev = format!("OnCase{:02}", valid[pick]);
                        io.fire_output(entity_idx, &ev, activator, now, None);
                    }
                }
                "pickrandomshuffle" => {
                    if shuffle_bag.is_empty() {
                        *shuffle_bag = io
                            .outputs
                            .get(entity_idx)
                            .map(|outs| {
                                (1..=16)
                                    .filter(|n| {
                                        let ev = format!("OnCase{n:02}");
                                        outs.iter().any(|o| o.event.eq_ignore_ascii_case(&ev))
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                    }
                    if !shuffle_bag.is_empty() {
                        let pick = ((next_rand_unit(rng) * shuffle_bag.len() as f32) as usize)
                            .min(shuffle_bag.len() - 1);
                        let case_num = shuffle_bag.swap_remove(pick);
                        let ev = format!("OnCase{case_num:02}");
                        io.fire_output(entity_idx, &ev, activator, now, None);
                    }
                }
                _ => {}
            },
            Self::Counter {
                disabled,
                value,
                min,
                max,
                hit_min,
                hit_max,
            } => {
                let apply = |next: f32,
                             value: &mut f32,
                             min: f32,
                             max: f32,
                             hit_min: &mut bool,
                             hit_max: &mut bool,
                             fire: bool,
                             io: &mut IoQueue| {
                    let clamped = if min < max {
                        next.clamp(min, max)
                    } else {
                        next
                    };
                    *value = clamped;
                    if fire {
                        let formatted = format_number(*value);
                        io.fire_output(entity_idx, "OutValue", activator, now, Some(&formatted));
                    }
                    if min < max {
                        if *value <= min + 1e-5 {
                            if !*hit_min {
                                *hit_min = true;
                                if fire {
                                    io.fire_output(entity_idx, "OnHitMin", activator, now, None);
                                }
                            }
                        } else {
                            *hit_min = false;
                        }
                        if *value >= max - 1e-5 {
                            if !*hit_max {
                                *hit_max = true;
                                if fire {
                                    io.fire_output(entity_idx, "OnHitMax", activator, now, None);
                                }
                            }
                        } else {
                            *hit_max = false;
                        }
                    }
                };
                match cmd.as_str() {
                    "enable" => *disabled = false,
                    "disable" => *disabled = true,
                    "add" if !*disabled => {
                        if let Ok(d) = param.trim().parse::<f32>()
                            && d.is_finite()
                        {
                            apply(*value + d, value, *min, *max, hit_min, hit_max, true, io);
                        }
                    }
                    "subtract" if !*disabled => {
                        if let Ok(d) = param.trim().parse::<f32>()
                            && d.is_finite()
                        {
                            apply(*value - d, value, *min, *max, hit_min, hit_max, true, io);
                        }
                    }
                    "multiply" if !*disabled => {
                        if let Ok(d) = param.trim().parse::<f32>()
                            && d.is_finite()
                        {
                            apply(*value * d, value, *min, *max, hit_min, hit_max, true, io);
                        }
                    }
                    "divide" if !*disabled => {
                        if let Ok(d) = param.trim().parse::<f32>()
                            && d.is_finite()
                            && d.abs() > 1e-6
                        {
                            apply(*value / d, value, *min, *max, hit_min, hit_max, true, io);
                        }
                    }
                    "setvalue" if !*disabled => {
                        if let Ok(v) = param.trim().parse::<f32>()
                            && v.is_finite()
                        {
                            apply(v, value, *min, *max, hit_min, hit_max, true, io);
                        }
                    }
                    "setvaluenofire" => {
                        if let Ok(v) = param.trim().parse::<f32>()
                            && v.is_finite()
                        {
                            apply(v, value, *min, *max, hit_min, hit_max, false, io);
                        }
                    }
                    "getvalue" if !*disabled => {
                        let formatted = format_number(*value);
                        io.fire_output(entity_idx, "OutValue", activator, now, Some(&formatted));
                    }
                    "setmin" => {
                        if let Ok(v) = param.trim().parse::<f32>()
                            && v.is_finite()
                        {
                            *min = v;
                        }
                    }
                    "setmax" => {
                        if let Ok(v) = param.trim().parse::<f32>()
                            && v.is_finite()
                        {
                            *max = v;
                        }
                    }
                    _ => {}
                }
            }
            Self::Compare {
                value,
                compare_value,
            } => {
                let run_compare = |v: f32, cmp: f32, io: &mut IoQueue| {
                    let formatted = format_number(v);
                    if (v - cmp).abs() <= 1e-4 {
                        io.fire_output(entity_idx, "OnEqualTo", activator, now, Some(&formatted));
                    } else {
                        io.fire_output(
                            entity_idx,
                            "OnNotEqualTo",
                            activator,
                            now,
                            Some(&formatted),
                        );
                        if v < cmp {
                            io.fire_output(
                                entity_idx,
                                "OnLessThan",
                                activator,
                                now,
                                Some(&formatted),
                            );
                        } else {
                            io.fire_output(
                                entity_idx,
                                "OnGreaterThan",
                                activator,
                                now,
                                Some(&formatted),
                            );
                        }
                    }
                };
                match cmd.as_str() {
                    "setvalue" => {
                        if let Ok(v) = param.trim().parse::<f32>()
                            && v.is_finite()
                        {
                            *value = v;
                        }
                    }
                    "setvaluecompare" => {
                        if let Ok(v) = param.trim().parse::<f32>()
                            && v.is_finite()
                        {
                            *value = v;
                            run_compare(*value, *compare_value, io);
                        }
                    }
                    "setcomparevalue" => {
                        if let Ok(v) = param.trim().parse::<f32>()
                            && v.is_finite()
                        {
                            *compare_value = v;
                        }
                    }
                    "compare" => run_compare(*value, *compare_value, io),
                    _ => {}
                }
            }
            Self::Remap {
                disabled,
                in1,
                in2,
                out1,
                out2,
                ignore_oob,
                clamp,
            } => match cmd.as_str() {
                "enable" => *disabled = false,
                "disable" => *disabled = true,
                "invalue" if !*disabled => {
                    if let Ok(v) = param.trim().parse::<f32>()
                        && v.is_finite()
                    {
                        let lo = in1.min(*in2);
                        let hi = in1.max(*in2);
                        if *ignore_oob && (v < lo || v > hi) {
                            return;
                        }
                        let span = *in2 - *in1;
                        let mut t = if span.abs() > 1e-6 {
                            (v - *in1) / span
                        } else {
                            0.0
                        };
                        if *clamp {
                            t = t.clamp(0.0, 1.0);
                        }
                        let mapped = *out1 + (*out2 - *out1) * t;
                        let formatted = format_number(mapped);
                        io.fire_output(entity_idx, "OutValue", activator, now, Some(&formatted));
                    }
                }
                _ => {}
            },
        }
    }

    pub fn tick(&mut self, entity_idx: usize, now: f32, io: &mut IoQueue) {
        match self {
            Self::Auto { fired } => {
                if !*fired {
                    *fired = true;
                    io.fire_output(entity_idx, "OnMapSpawn", None, now, None);
                    io.fire_output(entity_idx, "OnNewGame", None, now, None);
                }
            }
            Self::Timer {
                disabled,
                refire_time,
                use_random,
                lower,
                upper,
                next_fire,
                rng,
            } if !*disabled && now + 1e-6 >= *next_fire => {
                io.fire_output(entity_idx, "OnTimer", None, now, None);
                let interval = if *use_random {
                    *lower + (*upper - *lower) * next_rand_unit(rng)
                } else {
                    *refire_time
                };
                *next_fire = now + interval.max(0.01);
            }
            _ => {}
        }
    }
}
