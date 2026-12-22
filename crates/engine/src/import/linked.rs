//! Link declarative MDL animation libraries. Only requested clips are decoded.
//! Animation-only models don't need accompanying VVD/VTX geometry.
use super::{Builder, Content, clean};
use crate::{
    anim::{self, AnimationClip, SequenceInfo, SkeletonData},
    choreo::{ChoreoEventKind, parse_vcd},
};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
};
use vformats::{Limits, mdl};

const ACTIVITIES: &[&str] = &[
    "act_idle",
    "act_idle_angry",
    "act_walk",
    "act_run",
    "act_range_attack1",
    "act_melee_attack1",
];
const STATES: &[&str] = &[
    "idle",
    "idle01",
    "idle_all_01",
    "idle_subtle",
    "walk",
    "walk_all",
    "run",
    "run_all",
    "idle_alert",
    "idle_normal",
];

fn u32_at(data: &[u8], at: usize) -> Option<usize> {
    usize::try_from(i32::from_le_bytes(
        data.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
    .ok()
}
fn include_paths(data: &[u8]) -> Vec<String> {
    let Some(count) = u32_at(data, 336).filter(|n| *n <= 128) else {
        return vec![];
    };
    let Some(table) = u32_at(data, 340) else {
        return vec![];
    };
    let mut names = vec![];
    for index in 0..count {
        let at = table + index * 8 + 4;
        let Some(offset) = u32_at(data, at) else {
            break;
        };
        if let Some(start) = (at - 4).checked_add(offset)
            && let Some(tail) = data.get(start..)
            && let Some(len) = tail.iter().take(256).position(|b| *b == 0)
            && let Some(k) = clean(&String::from_utf8_lossy(&tail[..len]))
            && k.starts_with("models/")
            && k.ends_with(".mdl")
        {
            names.push(k);
        }
    }
    names
}

struct Library {
    names: Vec<String>,
    clips: Vec<AnimationClip>,
    sequences: Vec<(usize, SequenceInfo)>,
    layers: anim::SequenceLayers,
    includes: Vec<String>,
}
impl Library {
    fn load(fs: &Content, path: &str, names: &HashSet<String>) -> Option<Self> {
        let mut raw = fs.read(path).ok()?;
        let anim_count = u32_at(&raw, 180).filter(|n| *n <= 4096)?;
        let includes = include_paths(&raw);
        let slice: [u8; 8] = raw.get(180..188)?.try_into().ok()?;
        raw[180..188].fill(0);
        let model = mdl::parse_mdl(&raw, &Limits::default()).ok()?;
        raw[180..188].copy_from_slice(&slice);
        let all = anim::parse_mdl_sequences(&raw, anim_count);
        let mut activities = HashSet::new();
        let wanted: Vec<bool> = all
            .iter()
            .map(|s| {
                let name = s.name.trim_start_matches('@').to_ascii_lowercase();
                let activity = s.activity.to_ascii_lowercase();
                names.contains(&name)
                    || STATES.contains(&name.as_str())
                    || (ACTIVITIES.contains(&activity.as_str()) && activities.insert(activity))
            })
            .collect();
        let layers = anim::layers::read(&raw, &all, model.bones.len(), |i| wanted[i]);
        let sequences: Vec<_> = all
            .into_iter()
            .enumerate()
            .filter(|(i, _)| wanted[*i])
            .collect();
        let requested: HashSet<_> = sequences
            .iter()
            .map(|(_, s)| s.clip_index as usize)
            .chain(layers.values().flatten().map(|l| l.clip as usize))
            .collect();
        let external = if !requested.is_empty() && u32_at(&raw, 352).unwrap_or(0) > 0 {
            fs.read(&format!("{}.ani", path.trim_end_matches(".mdl")))
                .ok()
        } else {
            None
        };
        let clips = anim::tracks::selected(&raw, external.as_deref(), &model, |i| {
            requested.contains(&i)
        });
        let names = model
            .bones
            .iter()
            .map(|bone| bone.name.to_ascii_lowercase())
            .collect();
        Some(Self {
            names,
            clips,
            sequences,
            layers,
            includes,
        })
    }

    fn apply(&self, rig: &mut SkeletonData, budget: &mut usize) -> usize {
        let mut added = 0;
        let mapping = self
            .names
            .iter()
            .map(|name| {
                rig.bones
                    .iter()
                    .position(|b| b.name.eq_ignore_ascii_case(name))
                    .and_then(|i| u16::try_from(i).ok())
            })
            .collect::<Vec<_>>();
        let mut existing: HashSet<_> = rig
            .sequences
            .iter()
            .map(|s| s.name.to_ascii_lowercase())
            .collect();
        let mut remapped = HashMap::new();
        for (source_id, source) in &self.sequences {
            if rig.sequences.len() >= 4096 || *budget == 0 {
                break;
            }
            let Some(clip) = self.clips.get(source.clip_index as usize) else {
                continue;
            };
            let child_layers = self.layers.get(&(*source_id as u32));
            if (clip.tracks.is_empty() && child_layers.is_none())
                || existing.contains(&source.name.to_ascii_lowercase())
            {
                continue;
            }
            let cost = clip
                .tracks
                .iter()
                .map(|t| t.positions.len().max(t.rotations.len()))
                .sum::<usize>();
            if cost > *budget {
                continue;
            }
            let mut local = clip.clone();
            local.tracks.retain_mut(|t| {
                let Some(&Some(id)) = mapping.get(t.bone as usize) else {
                    return false;
                };
                t.bone = id;
                true
            });
            let mut layers = Vec::new();
            for layer in child_layers.into_iter().flatten() {
                let Some(child) = self.clips.get(layer.clip as usize) else {
                    continue;
                };
                if child.tracks.is_empty() {
                    continue;
                }
                let mut linked = layer.clone();
                linked.weights = vec![0.; rig.bones.len()];
                for (index, &to) in mapping.iter().enumerate() {
                    if let Some(to) = to {
                        linked.weights[to as usize] = layer.weights[index];
                    }
                }
                if let Some(&id) = remapped.get(&layer.clip) {
                    linked.clip = id;
                } else {
                    let mut converted = child.clone();
                    converted.tracks.retain_mut(|tr| {
                        let Some(&Some(bone)) = mapping.get(tr.bone as usize) else {
                            return false;
                        };
                        tr.bone = bone;
                        true
                    });
                    let weight = converted
                        .tracks
                        .iter()
                        .map(|tr| tr.positions.len().max(tr.rotations.len()))
                        .sum::<usize>();
                    if weight == 0 || weight > *budget - cost || rig.clips.len() >= 8192 {
                        continue;
                    }
                    *budget -= weight;
                    linked.clip = rig.clips.len() as u32;
                    remapped.insert(layer.clip, linked.clip);
                    rig.clips.push(converted);
                }
                layers.push(linked);
            }
            if local.tracks.is_empty() && layers.is_empty() {
                continue;
            }
            let mut seq = source.clone();
            if !layers.is_empty() {
                rig.layers.insert(rig.sequences.len() as u32, layers);
            }
            seq.clip_index = rig.clips.len() as u32;
            seq.blend_clips = vec![seq.clip_index];
            existing.insert(seq.name.to_ascii_lowercase());
            rig.clips.push(local);
            rig.sequences.push(seq);
            *budget -= cost;
            added += 1;
        }
        added
    }
}
impl Builder {
    pub(super) fn link_animations(&mut self) {
        let mut names = HashSet::new();
        let mut sources = BTreeMap::new();
        for e in &self.scene.entities {
            if let Some(id) = e.mesh
                && self
                    .scene
                    .meshes
                    .get(id)
                    .is_some_and(|m| m.skeleton.is_some())
                && let Some(path) = e.property("model").and_then(clean)
                && !e.hidden
                && path.ends_with(".mdl")
            {
                sources.insert(id, path);
            }
            for (k, v) in &e.properties {
                if names.len() > 4096 {
                    break;
                }
                if [
                    "DefaultAnim",
                    "StartingAnimation",
                    "m_iszPlay",
                    "m_iszPostIdle",
                    "m_iszIdle",
                    "m_iszEntry",
                    "m_iszCustomMove",
                ]
                .iter()
                .any(|s| k.eq_ignore_ascii_case(s))
                {
                    names.insert(v.to_ascii_lowercase());
                }
            }
            for out in crate::io::collect_entity_outputs(e) {
                if out.input.eq_ignore_ascii_case("SetAnimation") && names.len() < 4096 {
                    names.insert(out.param.to_ascii_lowercase());
                }
            }
        }
        for text in self.scene.vcd_scenes.values() {
            if let Ok(scene) = parse_vcd(text) {
                for ev in scene.events {
                    if matches!(
                        ev.kind,
                        ChoreoEventKind::Sequence | ChoreoEventKind::Gesture
                    ) && names.len() < 4096
                    {
                        names.insert(ev.param.to_ascii_lowercase());
                    }
                }
            }
        }
        let mut cache = HashMap::new();
        let mut budget = 5_000_000;
        let mut motions = 0;
        let mut models = 0;
        for (id, key) in sources {
            if budget == 0 {
                break;
            }
            let Ok(header) = self.fs.read(&key) else {
                continue;
            };
            let mut includes = include_paths(&header);
            if includes.is_empty() {
                continue;
            }
            let m = Arc::make_mut(&mut self.scene.meshes[id]);
            let Some(skel) = &mut m.skeleton else {
                continue;
            };
            let rig = Arc::make_mut(skel);
            let mut visited = HashSet::from([key]);
            let mut added = 0;
            let mut index = 0;
            while index < includes.len() && index < 64 && cache.len() < 128 {
                let path = includes[index].clone();
                index += 1;
                if !visited.insert(path.clone()) {
                    continue;
                }
                let lib = cache
                    .entry(path.clone())
                    .or_insert_with(|| Library::load(&self.fs, &path, &names));
                let Some(lib) = lib else {
                    continue;
                };
                added += lib.apply(rig, &mut budget);
                includes.extend_from_slice(&lib.includes);
            }
            if added > 0 {
                models += 1;
                motions += added;
                if let Some(idle) = rig.idle_sequence() {
                    let poses = anim::AnimPlayer::new(idle, true).sample_bone_matrices(rig);
                    m.bounds = anim::skin_mesh(rig, &poses, &mut m.vertices);
                }
            }
        }
        if !cache.is_empty() {
            let ok = cache.values().filter(|l| l.is_some()).count();
            self.scene.notes.push(format!(
                "Анимации: {ok} / {} библиотек, {models} моделей, {motions} последовательностей",
                cache.len()
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dependencies_are_bounded_and_local() {
        let mut bytes = vec![0; 400];
        bytes[336] = 1;
        bytes[340..344].copy_from_slice(&360u32.to_le_bytes());
        bytes[364] = 8;
        let name = b"models/shared.mdl\0";
        bytes[368..368 + name.len()].copy_from_slice(name);
        assert_eq!(include_paths(&bytes), ["models/shared.mdl"]);
        bytes[368..371].copy_from_slice(b"../");
        assert!(include_paths(&bytes).is_empty());
        assert!(include_paths(&bytes[..366]).is_empty());
    }
}
