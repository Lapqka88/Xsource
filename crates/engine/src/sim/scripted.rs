//! Staging for scripted_sequence. Timelines use a fixed simulation step.
//! A group can start its main actions only when every active actor is ready.
use super::*;
use crate::io::PendingEvent;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Stage {
    #[default]
    Approach,
    Waiting,
    Entry,
    Ready,
    Action,
    Post,
}

impl Simulation {
    pub(super) fn prepare_sequences(&mut self, scene: &mut Scene) {
        for index in 0..self.scripted_seqs.len() {
            let id = self.scripted_seqs[index].entity;
            if self.killed.contains(&id) {
                continue;
            }
            let e = &scene.entities[id];
            if prop_flags(e) & 16 != 0 || entity_targetname(e).is_empty() {
                let start =
                    entity_targetname(e).is_empty() || clean_opt(e.property("m_iszIdle")).is_none();
                self.request_script(scene, index, start, None);
            }
        }
    }

    fn actor_for_script(
        &self,
        scene: &Scene,
        index: usize,
        activator: Option<usize>,
    ) -> Option<usize> {
        let seq = &self.scripted_seqs[index];
        let name = seq.actor_name.trim();
        if name.is_empty() {
            return None;
        }
        let e = scene.entities.get(seq.entity)?;
        let radius = prop_f32(e, "m_flRadius", 0.);
        let named = match resolve_targets(scene, name, Some(seq.entity), activator) {
            TargetResolution::Entities(ids) => ids,
            TargetResolution::Player => return None,
        };
        let nearest = |id: usize| scene.entities[id].pos.distance_squared(e.pos);
        let live = |&id: &usize| {
            id != seq.entity && id < scene.entities.len() && !self.killed.contains(&id)
        };
        if let Some(id) = named
            .into_iter()
            .filter(live)
            .min_by(|&a, &b| nearest(a).total_cmp(&nearest(b)))
        {
            return Some(id);
        }
        scene
            .entities
            .iter()
            .enumerate()
            .filter(|(id, actor)| {
                live(id)
                    && actor
                        .property("classname")
                        .is_some_and(|s| s.eq_ignore_ascii_case(name))
                    && (radius <= 0. || nearest(*id) <= radius * radius)
                    && !self
                        .scripted_seqs
                        .iter()
                        .any(|s| s.active && s.actor == Some(*id))
            })
            .map(|(id, _)| id)
            .min_by(|&a, &b| nearest(a).total_cmp(&nearest(b)))
    }

    pub(super) fn request_script(
        &mut self,
        scene: &mut Scene,
        index: usize,
        begin: bool,
        activator: Option<usize>,
    ) {
        let seq = &mut self.scripted_seqs[index];
        if seq.active {
            seq.begin |= begin;
            return;
        }
        let entity = seq.entity;
        let mode = seq.move_to;
        let Some(actor) = self.actor_for_script(scene, index, activator) else {
            self.io
                .fire_output(entity, "OnCancelFailedSequence", activator, self.time, None);
            return;
        };
        if let Some(old) = self
            .scripted_seqs
            .iter()
            .position(|s| s.active && s.actor == Some(actor))
        {
            self.cancel_script(old);
        }
        let seq = &mut self.scripted_seqs[index];
        seq.actor = Some(actor);
        seq.active = true;
        seq.begin = begin;
        seq.stage = Stage::Approach;
        seq.remaining = 0.;
        if (1..=3).contains(&mode) {
            let motion = match mode {
                1 => "ACT_WALK",
                2 => "ACT_RUN",
                _ => scene.entities[entity]
                    .property("m_iszCustomMove")
                    .unwrap_or("ACT_WALK"),
            };
            self.stage_clip(scene, actor, motion, true);
        } else {
            self.at_marker(scene, index, actor);
        }
    }

    pub(super) fn cancel_script(&mut self, index: usize) {
        let seq = &mut self.scripted_seqs[index];
        if !seq.active {
            return;
        }
        let failed = !matches!(seq.stage, Stage::Action | Stage::Post);
        seq.active = false;
        self.io
            .fire_output(seq.entity, "OnCancelSequence", seq.actor, self.time, None);
        if failed {
            self.io.fire_output(
                seq.entity,
                "OnCancelFailedSequence",
                seq.actor,
                self.time,
                None,
            );
        }
    }

    fn stage_clip(&mut self, scene: &Scene, actor: usize, name: &str, looping: bool) -> f32 {
        if name.is_empty() {
            return 0.;
        }
        let Some(a) = self.anims.iter_mut().find(|a| a.entity == actor) else {
            return 0.;
        };
        let Some(rig) = scene
            .meshes
            .get(a.mesh_id)
            .and_then(|m| m.skeleton.as_ref())
        else {
            return 0.;
        };
        let Some(seq) = rig.find_sequence(name).or_else(|| {
            name.eq_ignore_ascii_case("ACT_IDLE")
                .then(|| rig.idle_sequence())
                .flatten()
        }) else {
            return 0.;
        };
        let duration = AnimPlayer::sequence_duration(rig, seq);
        if a.player.sequence == seq {
            a.player.time = 0.;
            a.player.looping = looping;
            a.player.finished = false;
        } else {
            a.player.set_sequence(seq, looping, 0.15);
        }
        a.intent = None;
        a.begun_fired = true;
        self.io
            .fire_output(actor, "OnAnimationBegun", None, self.time, None);
        duration / a.player.rate.max(0.01)
    }

    fn at_marker(&mut self, scene: &mut Scene, index: usize, actor: usize) {
        let seq = &self.scripted_seqs[index];
        let id = seq.entity;
        let goal = scene.entities[id].pos;
        let yaw = scene.entities[id].angles.y;
        let mode = seq.move_to;
        if mode != 0 {
            let ent = &mut scene.entities[actor];
            if mode == 4 {
                ent.pos = goal;
            } else if mode != 5 {
                ent.pos.x = goal.x;
                ent.pos.y = goal.y;
            }
            ent.angles.y = yaw;
            if let Some(parent) = self
                .parents
                .iter()
                .find(|l| l.child == actor)
                .map(|l| l.parent)
            {
                self.attach_parent(scene, actor, parent);
            }
        }
        let idle = scene.entities[id]
            .property("m_iszIdle")
            .filter(|s| !s.is_empty())
            .unwrap_or("ACT_IDLE");
        self.stage_clip(scene, actor, idle, true);
        self.scripted_seqs[index].stage = Stage::Waiting;
    }

    fn post_action(&mut self, scene: &Scene, index: usize, actor: usize) {
        let e = &scene.entities[self.scripted_seqs[index].entity];
        let looping = prop_flags(e) & 256 != 0;
        let post = e
            .property("m_iszPostIdle")
            .filter(|s| !s.is_empty())
            .unwrap_or(if looping { "ACT_IDLE" } else { "" });
        let seconds = self.stage_clip(scene, actor, post, looping);
        let seq = &mut self.scripted_seqs[index];
        seq.stage = Stage::Post;
        seq.remaining = if looping { f32::INFINITY } else { seconds };
    }

    fn end_action(&mut self, scene: &Scene, index: usize, actor: usize) {
        let seq = &mut self.scripted_seqs[index];
        seq.active = false;
        let id = seq.entity;
        self.io
            .fire_output(id, "OnEndSequence", Some(actor), self.time, None);
        self.io
            .fire_output(id, "OnPostIdleEnd", Some(actor), self.time, None);
        if let Some(next) = clean_opt(scene.entities[id].property("m_iszNextScript"))
            && !next.eq_ignore_ascii_case(entity_targetname(&scene.entities[id]))
        {
            self.io.schedule(PendingEvent {
                target: next,
                input: "BeginSequence".into(),
                param: String::new(),
                caller: Some(id),
                activator: Some(actor),
                fire_at: self.time + FIXED_STEP,
                seq: 0,
            });
        }
    }

    pub(super) fn update_scripted_seqs(&mut self, scene: &mut Scene, dt: f32) {
        // Movement and entry are independent. Ready actors wait for the
        // slowest approach; no ordering dependency on BSP entity indices.
        for index in 0..self.scripted_seqs.len() {
            let seq = &mut self.scripted_seqs[index];
            if !seq.active {
                continue;
            }
            let Some(actor) = seq.actor else {
                seq.active = false;
                continue;
            };
            if self.killed.contains(&seq.entity) || self.killed.contains(&actor) {
                seq.active = false;
                continue;
            }
            let id = seq.entity;
            seq.remaining -= dt;
            match seq.stage {
                Stage::Approach => {
                    let goal = scene.entities[id].pos;
                    let ent = &mut scene.entities[actor];
                    let delta = (goal - ent.pos) * Vec3::new(1., 1., 0.);
                    let distance = delta.length();
                    let speed = if seq.move_to == 2 { 160. } else { 75. };
                    if distance > 4. {
                        let dir = delta / distance;
                        ent.pos += dir * (speed * dt).min(distance);
                        ent.angles.y = dir.y.atan2(dir.x).to_degrees();
                        if let Some(parent) = self
                            .parents
                            .iter()
                            .find(|l| l.child == actor)
                            .map(|l| l.parent)
                        {
                            self.attach_parent(scene, actor, parent);
                        }
                        continue;
                    }
                    self.at_marker(scene, index, actor);
                }
                Stage::Entry if seq.remaining <= 0. => seq.stage = Stage::Ready,
                Stage::Action if seq.remaining <= 0. => self.post_action(scene, index, actor),
                Stage::Post if seq.remaining <= 0. => self.end_action(scene, index, actor),
                _ => {}
            }
        }
        let waiting: HashSet<_> = self
            .scripted_seqs
            .iter()
            .filter(|s| s.active && !s.group.is_empty() && (s.stage == Stage::Approach || !s.begin))
            .map(|s| s.group.clone())
            .collect();
        for index in 0..self.scripted_seqs.len() {
            let seq = &self.scripted_seqs[index];
            if !seq.active
                || seq.stage != Stage::Waiting
                || !seq.begin
                || waiting.contains(&seq.group)
            {
                continue;
            }
            let Some(actor) = seq.actor else {
                continue;
            };
            let name = scene.entities[seq.entity]
                .property("m_iszEntry")
                .unwrap_or("");
            let duration = self.stage_clip(scene, actor, name, false);
            let seq = &mut self.scripted_seqs[index];
            seq.remaining = duration;
            seq.stage = if duration > 0. {
                Stage::Entry
            } else {
                Stage::Ready
            };
        }
        let entering: HashSet<_> = self
            .scripted_seqs
            .iter()
            .filter(|s| s.active && !s.group.is_empty() && s.stage == Stage::Entry)
            .map(|s| s.group.clone())
            .collect();
        for index in 0..self.scripted_seqs.len() {
            let seq = &self.scripted_seqs[index];
            if !seq.active
                || seq.stage != Stage::Ready
                || waiting.contains(&seq.group)
                || entering.contains(&seq.group)
            {
                continue;
            }
            let Some(actor) = seq.actor else {
                continue;
            };
            let id = seq.entity;
            let e = &scene.entities[id];
            let clip = e.property("m_iszPlay").unwrap_or("");
            let looping = prop_bool(e, "m_bLoopActionSequence", false) && !clip.is_empty();
            let duration = self.stage_clip(scene, actor, clip, looping);
            self.io
                .fire_output(id, "OnBeginSequence", Some(actor), self.time, None);
            let seq = &mut self.scripted_seqs[index];
            seq.remaining = if looping { f32::INFINITY } else { duration };
            seq.stage = Stage::Action;
        }
    }
}
