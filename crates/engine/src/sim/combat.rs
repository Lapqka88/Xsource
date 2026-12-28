//! Native combat for explicitly armed physical walkers. Positions in Hammer units.
use super::{
    FIXED_STEP, Simulation,
    motion::Phase,
    units::{to_hammer, to_meters},
    workshop,
};
use crate::{Scene, Vec3, rotation};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Intent {
    Patrol,
    Search,
    Aim,
    Burst,
    Recover,
    Reposition,
    Down,
}

#[derive(Clone, Debug)]
pub struct Guard {
    pub intent: Intent,
    pub hp: f32,
    pub shots: u32,
    pub goal: Option<Vec3>,
    pub focus: Option<Vec3>,
    visible: bool,
    memory: f32,
    next: f32,
    rest: f32,
    burst: u8,
    reposition: Option<Vec3>,
    report: Option<(Vec3, f32)>,
    pub(super) weapon: Option<usize>,
}
impl Guard {
    pub(super) fn wounded(&mut self, amount: f32) {
        self.hp = (self.hp - amount).max(0.);
        self.rest = 0.68;
        self.reposition = None;
        self.burst = 0;
        self.visible = false;
        self.intent = if self.hp == 0. {
            Intent::Down
        } else {
            Intent::Recover
        };
    }
    pub(super) fn aiming(&self) -> bool {
        matches!(self.intent, Intent::Aim | Intent::Burst)
            || self.visible && self.shots > 0 && self.intent == Intent::Recover && self.hp > 0.
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Flash {
    pub source: Option<usize>,
    pub origin: Vec3,
    pub end: Vec3,
    pub age: f32,
    pub seed: u32,
    pub impact: bool,
}

#[derive(Default, Clone, Debug)]
pub struct Combat {
    pub guards: BTreeMap<usize, Guard>,
    pub flashes: Vec<Flash>,
    pub blast: Option<(Vec3, f32)>,
    pub(super) bait: Option<(Vec3, f32)>,
}
impl Combat {
    pub(super) fn new(scene: &Scene) -> Self {
        let mut state = Self::default();
        for (id, e) in scene
            .entities
            .iter()
            .enumerate()
            .filter(|(_, e)| e.property("xsource_raider") == Some("1"))
            .take(32)
        {
            let weapon = e
                .property("xsource_rifle")
                .and_then(|v| v.parse::<usize>().ok())
                .filter(|&i| {
                    scene
                        .entities
                        .get(i)
                        .is_some_and(|e| e.property("xsource_attachment") == Some("1"))
                });
            state.guards.insert(
                id,
                Guard {
                    intent: Intent::Patrol,
                    hp: e
                        .property("xsource_remaining_hp")
                        .and_then(|s| s.parse::<f32>().ok())
                        .filter(|hp| hp.is_finite())
                        .unwrap_or(100.)
                        .clamp(0., 100.),
                    shots: 0,
                    goal: None,
                    focus: None,
                    visible: false,
                    memory: 0.,
                    next: 0.,
                    rest: 0.,
                    burst: 0,
                    reposition: None,
                    report: None,
                    weapon,
                },
            );
        }
        state
    }
    pub(super) fn flash(
        &mut self,
        source: Option<usize>,
        origin: Vec3,
        end: Vec3,
        seed: u32,
        impact: bool,
    ) {
        if self.flashes.len() >= 32 {
            self.flashes.remove(0);
        }
        self.flashes.push(Flash {
            source,
            origin,
            end,
            age: 0.,
            seed,
            impact,
        });
    }
}
impl Simulation {
    pub(super) fn advance_guards(&mut self, s: &Scene) {
        if self
            .combat
            .blast
            .is_some_and(|(_, time)| self.time - time > 0.72)
        {
            self.combat.blast = None;
        }
        self.combat.flashes.retain_mut(|f| {
            f.age += FIXED_STEP;
            f.age < 0.44
        });
        if self.combat.guards.is_empty() {
            return;
        }
        let tick = self.tick_count();
        let target = self.player_pos + Vec3::Z * self.eye_height * 0.78;
        let heard = self
            .combat
            .flashes
            .iter()
            .any(|f| f.source.is_none() && f.age <= 0.13);
        let agents: Vec<_> = self
            .motion_states()
            .filter_map(|m| Some((m.npc?, m.phase, m.paused)))
            .chain(
                self.motions
                    .iter()
                    .filter_map(|a| a.clip_state())
                    .map(|(id, paused)| (id, Phase::Walking, paused)),
            )
            .collect();
        // Read a common snapshot so allies never relay a report indefinitely
        // or learn about the player's movement behind an obstacle.
        let reports: Vec<_> = self
            .combat
            .guards
            .iter()
            .filter_map(|(&id, g)| {
                let (last, t) = g.report?;
                (g.hp > 0. && self.time - t < 1.6).then_some((id, s.entities[id].pos, last))
            })
            .collect();
        for (id, phase, paused) in agents {
            let Some(g) = self.combat.guards.get(&id) else {
                continue;
            };
            let e = &s.entities[id];
            if g.hp <= 0.
                || e.hidden
                || paused
                || !matches!(phase, Phase::Walking | Phase::Balancing)
            {
                let g = self.combat.guards.get_mut(&id).unwrap();
                g.wounded(0.);
                g.goal = None;
                continue;
            }
            let eye = e.pos + Vec3::Z * to_hammer(1.48);
            let d = target - eye;
            let range = to_meters(d.length());
            let forward = rotation(e.angles) * Vec3::X;
            let bearing = forward.dot(d.normalize_or_zero());
            let probe = (tick + id as u64).is_multiple_of(6);
            let clear = |from: Vec3, to: Vec3| {
                let ray = to - from;
                workshop::trace_except(
                    self,
                    s,
                    from,
                    ray.normalize_or_zero(),
                    ray.length(),
                    Some(id),
                )
                .is_none()
            };
            let sight = probe
                && range < if g.visible { 43. } else { 36. }
                && (range < 2.8 || bearing > 0.22)
                && clear(eye, target);
            // After a burst, check both possible sidesteps. Prefer an actual
            // occluder when hurt, or a clear firing lane otherwise.
            let mut flank = None;
            if probe
                && sight
                && g.rest > 0.4
                && g.shots > 0
                && g.reposition.is_none()
                && self.wilderness.is_some()
            {
                let left = Vec3::Z.cross(d).normalize_or_zero();
                let side = if (id + g.shots as usize).is_multiple_of(2) {
                    1.
                } else {
                    -1.
                };
                let mut best = -1.;
                for lateral in [side, -side] {
                    let shift = left * lateral * to_hammer(1.65)
                        - forward * to_hammer(if range < 5. { 0.88 } else { 0. });
                    let mut goal = e.pos + shift;
                    if let Some(w) = &self.wilderness {
                        let ground = w.surface(to_meters(goal.truncate()));
                        if (ground.h - to_meters(e.pos.z)).abs() > 0.6
                            || ground.water > ground.h + 0.12
                        {
                            continue;
                        }
                        goal.z = to_hammer(ground.h);
                    }
                    if !clear(eye, eye + shift)
                        || !clear(eye - Vec3::Z * 28., eye - Vec3::Z * 28. + shift)
                    {
                        continue;
                    }
                    let lane = clear(eye + shift, target);
                    let rating = if lane == (g.hp >= 45.) { 2. } else { 0. };
                    if rating > best {
                        best = rating;
                        flank = Some(goal);
                    }
                }
            }
            let g = self.combat.guards.get_mut(&id).unwrap();
            g.next = (g.next - FIXED_STEP).max(0.);
            g.rest = (g.rest - FIXED_STEP).max(0.);
            g.memory = (g.memory - FIXED_STEP).max(0.);
            if probe {
                if sight && !g.visible {
                    g.next = g.next.max(0.58);
                }
                g.visible = sight;
                if sight {
                    g.report = Some((target, self.time));
                }
                if sight || heard && range < 28. {
                    g.focus = Some(target);
                    g.memory = 3.6;
                } else if let Some((p, until)) = self.combat.bait
                    && self.time < until
                    && p.distance(eye) < to_hammer(24.)
                {
                    g.focus = Some(p);
                    g.memory = 1.6;
                } else if g.memory < 0.7
                    && let Some((_, _, position)) = reports
                        .iter()
                        .find(|(other, p, _)| *other != id && p.distance(eye) < to_hammer(19.))
                {
                    g.focus = Some(*position);
                    g.memory = 1.8;
                }
            }
            if g.rest > 0. {
                g.reposition = g.reposition.or(flank);
                g.goal = g
                    .reposition
                    .filter(|p| e.pos.distance(*p) > to_hammer(0.35));
                g.intent = if g.goal.is_some() {
                    Intent::Reposition
                } else {
                    Intent::Recover
                };
                continue;
            }
            g.reposition = None;
            if !g.visible {
                g.burst = 0;
                if g.memory > 0. {
                    g.intent = Intent::Search;
                    g.goal = g
                        .focus
                        .filter(|p| p.distance(eye) > to_hammer(1.4))
                        .map(|p| p.with_z(e.pos.z));
                } else {
                    g.intent = Intent::Patrol;
                    g.focus = None;
                    g.goal = None;
                }
                continue;
            }
            g.goal = if range > 14. {
                g.focus.map(|p| p.with_z(e.pos.z))
            } else {
                None
            };
            g.intent = if g.burst == 0 {
                Intent::Aim
            } else {
                Intent::Burst
            };
            if g.next > 0. || bearing < 0.87 || range > 23. {
                continue;
            }
            let origin = g
                .weapon
                .map(|i| s.entities[i].pos + forward * 14.)
                .unwrap_or(eye + forward * 16.);
            let seed = g
                .shots
                .wrapping_mul(2654435761)
                .wrapping_add((id as u32).wrapping_mul(37));
            let drift = (seed as f32 * 0.00000001).sin();
            let offset = Vec3::Z.cross(forward)
                * (drift * range * 0.032 + if g.shots.is_multiple_of(5) { 0.42 } else { 0. })
                + Vec3::Z * ((seed as f32 * 0.00000006).cos() * 0.017 * range);
            let aim = g.focus.unwrap_or(target) + to_hammer(offset);
            // Revalidate at the actual muzzle on the firing tick, independently of perception.
            let ray = aim - origin;
            if workshop::trace_except(
                self,
                s,
                origin,
                ray.normalize_or_zero(),
                ray.length(),
                Some(id),
            )
            .is_some()
                || workshop::trace_except(self, s, eye, d.normalize_or_zero(), d.length(), Some(id))
                    .is_some()
            {
                continue;
            }
            let g = self.combat.guards.get_mut(&id).unwrap();
            g.shots += 1;
            g.burst += 1;
            g.intent = Intent::Burst;
            g.next = 0.135;
            if g.burst >= 3 {
                let loading = g.shots.is_multiple_of(18);
                g.rest = if loading { 2.55 } else { 1.15 };
                g.burst = 0;
                g.next = g.rest + 0.4;
            }
            if to_meters(aim - target).length() < 0.34 {
                self.inventory.damage(&mut self.health, 6.);
                self.inventory.attacker = Some(origin);
            } else {
                self.field_sound(
                    s,
                    if seed & 1 == 0 {
                        "weapons/fx/nearmiss/bulletltor03"
                    } else {
                        "weapons/fx/nearmiss/bulletltor04"
                    },
                    Some(aim),
                    0.24,
                    1.,
                );
            }
            if self.combat.guards[&id].shots.is_multiple_of(18) {
                self.field_sound(s, "weapons/smg1/smg1_reload", Some(origin), 0.45, 1.);
            }
            self.combat.flash(Some(id), origin, aim, seed, false);
            self.field_sound(
                s,
                "weapons/smg1/npc_smg1_fire1",
                Some(origin),
                0.66,
                1. + drift * 0.035,
            );
        }
    }
}
