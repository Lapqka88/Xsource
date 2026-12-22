//! Data-driven scene targets and time-based motion layers.
use super::*;

#[derive(Clone, Copy, Debug, Default)]
pub struct ChoreographyCoverage {
    pub scenes: usize,
    pub roles: usize,
    pub bound: usize,
    pub dormant: usize,
    pub motions: usize,
    pub unnamed: usize,
    pub animated: usize,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum SceneTarget {
    Player,
    Entity(usize),
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Focus {
    pub actor: usize,
    pub target: SceneTarget,
    pub until: f32,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct MotionCue {
    pub actor: usize,
    pub sequence: usize,
    pub gesture: bool,
    pub start: f32,
    pub end: f32,
    pub duration: f32,
    pub looping: bool,
}

impl MotionCue {
    fn sample(self, clock: f32) -> MotionLayer {
        let elapsed = (clock - self.start).max(0.);
        let span = (self.end - self.start).max(1.0e-4);
        let ramp = (span * 0.2).min(0.14);
        let time = if self.looping && self.duration > 0. {
            elapsed.rem_euclid(self.duration)
        } else {
            self.duration * (elapsed / span).clamp(0., 1.)
        };
        MotionLayer {
            sequence: self.sequence,
            time,
            weight: (elapsed.min(self.end - clock) / ramp).clamp(0., 1.),
            gesture: self.gesture,
        }
    }
}

impl Simulation {
    fn scene_target(
        &self,
        scene: &Scene,
        name: &str,
        ch: Option<&ChoreoRuntime>,
    ) -> Option<SceneTarget> {
        self.find_role(scene, name, ch, false)
    }

    fn find_role(
        &self,
        scene: &Scene,
        name: &str,
        ch: Option<&ChoreoRuntime>,
        include_dormant: bool,
    ) -> Option<SceneTarget> {
        let mut needle = name.trim();
        if needle.is_empty() {
            return None;
        }
        let lower = needle.to_ascii_lowercase();
        let mut slot = false;
        if let Some(index) = lower.strip_prefix("!target") {
            let index = index.parse::<usize>().ok()?.checked_sub(1)?;
            needle = ch?.targets.get(index)?.as_deref()?.trim();
            slot = true;
        }
        let caller = ch.map(|c| c.entity);
        let activator = ch.and_then(|c| c.activator);
        let live = |id: &usize| {
            *id < scene.entities.len()
                && (!self.killed.contains(id) || (include_dormant && self.dormant_actor(*id)))
        };
        // Named roles may be class aliases. Prefer an explicitly assigned
        // member of the cast over a similarly named NPC anywhere in the map.
        if !slot
            && !needle.starts_with('!')
            && let Some(ch) = ch
        {
            for target in ch.targets.iter().flatten() {
                if let TargetResolution::Entities(ids) =
                    resolve_targets(scene, target, caller, activator)
                {
                    for id in ids.into_iter().filter(live) {
                        let e = &scene.entities[id];
                        let class = e.property("classname").unwrap_or("");
                        if entity_targetname(e).eq_ignore_ascii_case(needle)
                            || e.name.eq_ignore_ascii_case(needle)
                            || class.eq_ignore_ascii_case(needle)
                            || class
                                .strip_prefix("npc_")
                                .is_some_and(|c| c.eq_ignore_ascii_case(needle))
                        {
                            return Some(SceneTarget::Entity(id));
                        }
                    }
                }
            }
        }
        match resolve_targets(scene, needle, caller, activator) {
            TargetResolution::Player => return Some(SceneTarget::Player),
            TargetResolution::Entities(found) => {
                if let Some(id) = found.into_iter().find(live) {
                    return Some(SceneTarget::Entity(id));
                }
            }
        }
        if slot || needle.starts_with('!') {
            return None;
        }
        let class = format!("npc_{needle}");
        scene
            .entities
            .iter()
            .enumerate()
            .find(|(id, e)| {
                live(id)
                    && e.property("classname")
                        .is_some_and(|c| c.eq_ignore_ascii_case(&class))
            })
            .map(|(id, _)| SceneTarget::Entity(id))
    }

    pub(super) fn resolve_actor(
        &self,
        scene: &Scene,
        name: &str,
        ch: Option<&ChoreoRuntime>,
    ) -> Option<usize> {
        match self.scene_target(scene, name, ch)? {
            SceneTarget::Player => None,
            SceneTarget::Entity(id) => Some(id),
        }
    }

    pub(super) fn focus_target(
        &self,
        scene: &Scene,
        name: &str,
        idx: usize,
    ) -> Option<SceneTarget> {
        if name.trim().is_empty() {
            Some(SceneTarget::Player)
        } else {
            self.scene_target(scene, name, self.choreos.get(idx))
        }
    }

    pub(super) fn motion_cue(
        scene: &Scene,
        actor: usize,
        event: &crate::choreo::ChoreoEvent,
    ) -> Option<MotionCue> {
        let skel = scene
            .meshes
            .get(scene.entities.get(actor)?.mesh?)?
            .skeleton
            .as_ref()?;
        let sequence = skel.find_sequence(&event.param)?;
        let seq = skel.sequences.get(sequence)?;
        if !skel.has_motion(sequence) {
            return None;
        }
        let duration = AnimPlayer::sequence_duration(skel, sequence);
        let end = if event.end > event.start {
            event.end
        } else {
            event.start + duration.max(0.1)
        };
        Some(MotionCue {
            actor,
            sequence,
            start: event.start,
            end,
            duration,
            looping: seq.looping,
            gesture: event.kind == ChoreoEventKind::Gesture,
        })
    }

    /// Count authored actor events, including repeated roles and each instance
    /// of a scene. This diagnostic deliberately runs outside the frame loop.
    pub fn choreography_coverage(&self, scene: &Scene) -> ChoreographyCoverage {
        self.inspect_cast(scene, |_, _, _, _| {})
    }

    pub fn inspect_cast(
        &self,
        scene: &Scene,
        mut visit: impl FnMut(usize, &crate::choreo::ChoreoEvent, Option<usize>, bool),
    ) -> ChoreographyCoverage {
        let mut stats = ChoreographyCoverage::default();
        for ch in &self.choreos {
            let Some(data) = &ch.scene_data else { continue };
            stats.scenes += 1;
            for event in &data.events {
                if event.actor.trim().is_empty() {
                    continue;
                }
                stats.roles += 1;
                let target = self.find_role(scene, &event.actor, Some(ch), true);
                if let Some(SceneTarget::Entity(id)) = target
                    && self.killed.contains(&id)
                {
                    stats.dormant += 1;
                } else {
                    stats.bound += usize::from(target.is_some());
                }
                let actor = match target {
                    Some(SceneTarget::Entity(id)) => Some(id),
                    _ => None,
                };
                let mut animated = false;
                if matches!(
                    event.kind,
                    ChoreoEventKind::Sequence | ChoreoEventKind::Gesture
                ) {
                    if event.param.trim().is_empty() {
                        stats.unnamed += 1;
                    }
                    stats.motions += 1;
                    if let Some(SceneTarget::Entity(id)) = target
                        && Self::motion_cue(scene, id, event).is_some()
                    {
                        stats.animated += 1;
                        animated = true;
                    }
                }
                visit(ch.entity, event, actor, animated);
            }
        }
        stats
    }

    pub(super) fn direct_actors(&mut self) {
        for a in &mut self.anims {
            a.layers.clear();
            a.face.layers.clear();
        }
        let mut current = HashSet::new();
        for ch in &self.choreos {
            if !ch.playing || self.killed.contains(&ch.entity) {
                continue;
            }
            current.extend(ch.active_looks.iter().map(|l| l.actor));
            current.extend(ch.active_moves.iter().map(|m| m.0));
            for cue in &ch.facial {
                if let Some(a) = self.anims.iter_mut().find(|a| a.entity == cue.actor)
                    && a.face.layers.len() < 16
                {
                    a.face
                        .layers
                        .push(((ch.time - cue.start).max(0.), cue.tracks.clone()));
                }
            }
            for cue in &ch.motions {
                if !cue.gesture {
                    current.insert(cue.actor);
                }
                if let Some(a) = self.anims.iter_mut().find(|a| a.entity == cue.actor) {
                    a.layers.push(cue.sample(ch.time));
                }
            }
        }
        for a in &mut self.anims {
            if a.layers.len() > 1 {
                a.layers.sort_by_key(|l| l.gesture);
            }
        }
        current.extend(
            self.scripted_seqs
                .iter()
                .filter(|s| s.active)
                .filter_map(|s| s.actor),
        );
        for &id in self.directed.difference(&current) {
            self.npcs.set_scripted(id, false);
            if let Some(a) = self.anims.iter_mut().find(|a| a.entity == id) {
                a.intent = None;
            }
        }
        for &id in &current {
            self.npcs.set_scripted(id, true);
        }
        self.directed = current;
    }
}
