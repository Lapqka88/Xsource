//! Skeletal animation data, MDL sequence parsing, playback blending and CPU skinning.
use crate::{Bounds, Mesh, Vertex};
use anyhow::{Result, ensure};
use glam::{Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};
use vformats::mdl::{Mdl, Vtx, Vvd};
#[path = "anim_attachment.rs"]
mod attachment;
#[path = "anim_eye.rs"]
mod eye;
#[path = "anim_flex.rs"]
pub mod flex;
pub use attachment::Attachment;
#[path = "anim_layers.rs"]
pub(crate) mod layers;
#[path = "anim_tracks.rs"]
pub(crate) mod tracks;
pub use layers::{SequenceLayer, SequenceLayers};

const MSTUDIOSEQDESC_BYTES: usize = 212;
const MSTUDIOPOSEPARAM_BYTES: usize = 20;
const SEQ_LOOPING_FLAG: i32 = 0x0001;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Bone {
    pub name: String,
    pub parent: i32,
    pub bind_pos: Vec3,
    pub bind_rot: Quat,
    pub inverse_bind: Mat4,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BoneTrack {
    pub bone: u16,
    pub positions: Vec<Vec3>,
    pub rotations: Vec<Quat>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AnimationClip {
    pub name: String,
    pub fps: f32,
    pub frame_count: u32,
    pub looping: bool,
    pub tracks: Vec<BoneTrack>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SequenceInfo {
    pub name: String,
    pub activity: String,
    pub clip_index: u32,
    pub looping: bool,
    pub pose_param_x: Option<String>,
    pub pose_range_x: [f32; 2],
    pub blend_clips: Vec<u32>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct SkinVertex {
    pub bind_pos: Vec3,
    pub bind_normal: Vec3,
    pub bones: [u8; 3],
    pub weights: [f32; 3],
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SkeletonData {
    pub bones: Vec<Bone>,
    #[serde(skip)]
    pub face: Option<flex::FaceRig>,
    #[serde(skip)]
    pub attachments: Vec<Attachment>,
    #[serde(skip)]
    pub layers: SequenceLayers,
    pub clips: Vec<AnimationClip>,
    pub sequences: Vec<SequenceInfo>,
    pub vertices: Vec<SkinVertex>,
}

impl SkeletonData {
    pub fn idle_sequence(&self) -> Option<usize> {
        [
            "idle_all_01",
            "ACT_IDLE",
            "idle",
            "idle01",
            "idle_subtle",
            "idle_normal",
        ]
        .iter()
        .find_map(|name| {
            self.sequences.iter().position(|s| {
                (s.name.eq_ignore_ascii_case(name) || s.activity.eq_ignore_ascii_case(name))
                    && self
                        .clips
                        .get(s.clip_index as usize)
                        .is_some_and(|c| c.frame_count > 1 && !c.tracks.is_empty())
            })
        })
    }
    pub fn find_sequence(&self, name: &str) -> Option<usize> {
        let needle = name.trim();
        if needle.is_empty() {
            return None;
        }
        let lower = needle.to_ascii_lowercase();
        if let Some(idx) = self
            .sequences
            .iter()
            .position(|s| s.name.eq_ignore_ascii_case(needle))
        {
            return Some(idx);
        }
        let stripped = lower.trim_start_matches('@');
        if let Some(idx) = self.sequences.iter().position(|s| {
            s.name
                .trim_start_matches('@')
                .eq_ignore_ascii_case(stripped)
        }) {
            return Some(idx);
        }
        if let Some(idx) = self
            .sequences
            .iter()
            .position(|s| !s.activity.is_empty() && s.activity.eq_ignore_ascii_case(needle))
        {
            return Some(idx);
        }
        let mut hits = self.sequences.iter().enumerate().filter(|(_, s)| {
            s.name.to_ascii_lowercase().contains(&lower)
                || (!s.activity.is_empty() && s.activity.to_ascii_lowercase().contains(&lower))
        });
        let first = hits.next()?;
        if hits.next().is_none() {
            Some(first.0)
        } else {
            None
        }
    }
}

fn read_i32_le(bytes: &[u8], offset: usize) -> Option<i32> {
    let slice = bytes.get(offset..offset.checked_add(4)?)?;
    Some(i32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_i16_le(bytes: &[u8], offset: usize) -> Option<i16> {
    let slice = bytes.get(offset..offset.checked_add(2)?)?;
    Some(i16::from_le_bytes([slice[0], slice[1]]))
}

fn read_f32_le(bytes: &[u8], offset: usize) -> Option<f32> {
    let slice = bytes.get(offset..offset.checked_add(4)?)?;
    let val = f32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]);
    val.is_finite().then_some(val)
}

fn read_rel_cstr(bytes: &[u8], base: usize, rel: i32) -> Option<String> {
    if rel <= 0 {
        return None;
    }
    let start = base.checked_add(usize::try_from(rel).ok()?)?;
    let tail = bytes.get(start..)?;
    let len = tail.iter().position(|&b| b == 0)?;
    if len > 256 {
        return None;
    }
    let s = String::from_utf8_lossy(&tail[..len]).trim().to_owned();
    (!s.is_empty()).then_some(s)
}

/// Bounds-checked MDL v44–49 sequence and pose-parameter parser.
pub fn parse_mdl_sequences(mdl_bytes: &[u8], anim_count: usize) -> Vec<SequenceInfo> {
    if mdl_bytes.len() < 300 || &mdl_bytes[..4] != b"IDST" || anim_count == 0 {
        return Vec::new();
    }
    let Some(version) = read_i32_le(mdl_bytes, 4) else {
        return Vec::new();
    };
    if !(44..=49).contains(&version) {
        return Vec::new();
    }

    // The local pose table follows the mouth descriptors.
    let mut pose_params: Vec<(String, f32, f32)> = Vec::new();
    if let (Some(pp_count), Some(pp_offset)) = (
        read_i32_le(mdl_bytes, 300).and_then(|v| usize::try_from(v).ok()),
        read_i32_le(mdl_bytes, 304).and_then(|v| usize::try_from(v).ok()),
    ) && pp_count <= 256
    {
        for i in 0..pp_count {
            let Some(base) = pp_offset.checked_add(i * MSTUDIOPOSEPARAM_BYTES) else {
                break;
            };
            if base + MSTUDIOPOSEPARAM_BYTES > mdl_bytes.len() {
                break;
            }
            let name = read_i32_le(mdl_bytes, base)
                .and_then(|rel| read_rel_cstr(mdl_bytes, base, rel))
                .unwrap_or_else(|| format!("pose_{i}"));
            let start = read_f32_le(mdl_bytes, base + 8).unwrap_or(0.0);
            let end = read_f32_le(mdl_bytes, base + 12).unwrap_or(1.0);
            pose_params.push((name, start, end));
        }
    }

    // Parse local sequences (offset 188: count, offset 192: index).
    let (Some(seq_count), Some(seq_offset)) = (
        read_i32_le(mdl_bytes, 188).and_then(|v| usize::try_from(v).ok()),
        read_i32_le(mdl_bytes, 192).and_then(|v| usize::try_from(v).ok()),
    ) else {
        return Vec::new();
    };
    if seq_count == 0 || seq_count > 4096 {
        return Vec::new();
    }

    let mut sequences = Vec::new();
    for i in 0..seq_count {
        let Some(base) = seq_offset.checked_add(i * MSTUDIOSEQDESC_BYTES) else {
            break;
        };
        if base + MSTUDIOSEQDESC_BYTES > mdl_bytes.len() {
            break;
        }
        let name = read_i32_le(mdl_bytes, base + 4)
            .and_then(|rel| read_rel_cstr(mdl_bytes, base, rel))
            .unwrap_or_else(|| format!("seq_{i}"));
        let activity = read_i32_le(mdl_bytes, base + 8)
            .and_then(|rel| read_rel_cstr(mdl_bytes, base, rel))
            .unwrap_or_default();
        let flags = read_i32_le(mdl_bytes, base + 12).unwrap_or(0);
        let looping = flags & SEQ_LOOPING_FLAG != 0;

        let anim_index_offset = read_i32_le(mdl_bytes, base + 60).unwrap_or(0);
        let group_x = read_i32_le(mdl_bytes, base + 68).unwrap_or(1).clamp(1, 32) as usize;
        let param_x_idx = read_i32_le(mdl_bytes, base + 76).unwrap_or(-1);
        let param_start_x = read_f32_le(mdl_bytes, base + 84).unwrap_or(0.0);
        let param_end_x = read_f32_le(mdl_bytes, base + 92).unwrap_or(1.0);

        let mut blend_clips = Vec::new();
        if anim_index_offset > 0
            && let Ok(rel) = usize::try_from(anim_index_offset)
            && let Some(tbl) = base.checked_add(rel)
        {
            for g in 0..group_x {
                if let Some(anim_idx) = read_i16_le(mdl_bytes, tbl + g * 2)
                    && let Ok(ai) = usize::try_from(anim_idx)
                    && ai < anim_count
                {
                    blend_clips.push(ai as u32);
                }
            }
        }
        if blend_clips.is_empty() {
            blend_clips.push((i % anim_count) as u32);
        }
        let clip_index = blend_clips[0];

        let (pose_param_x, pose_range_x) = if let Ok(pi) = usize::try_from(param_x_idx)
            && let Some((pname, pstart, pend)) = pose_params.get(pi)
        {
            let lo = if param_start_x != param_end_x {
                param_start_x
            } else {
                *pstart
            };
            let hi = if param_start_x != param_end_x {
                param_end_x
            } else {
                *pend
            };
            (Some(pname.clone()), [lo, hi])
        } else {
            (None, [0.0, 1.0])
        };

        sequences.push(SequenceInfo {
            name,
            activity,
            clip_index,
            looping,
            pose_param_x,
            pose_range_x,
            blend_clips,
        });
    }
    sequences
}

fn mat4_from_pose_to_bone(rows: [[f32; 4]; 3]) -> Mat4 {
    if rows.iter().flatten().any(|c| !c.is_finite()) {
        return Mat4::IDENTITY;
    }
    Mat4::from_cols_array_2d(&[
        [rows[0][0], rows[1][0], rows[2][0], 0.0],
        [rows[0][1], rows[1][1], rows[2][1], 0.0],
        [rows[0][2], rows[1][2], rows[2][2], 0.0],
        [rows[0][3], rows[1][3], rows[2][3], 1.0],
    ])
}

fn sanitize_quat(q: [f32; 4]) -> Quat {
    let raw = Quat::from_xyzw(q[0], q[1], q[2], q[3]);
    if raw.is_finite() && raw.length_squared() > 1e-6 {
        raw.normalize()
    } else {
        Quat::IDENTITY
    }
}

fn sanitize_vec3(v: [f32; 3]) -> Vec3 {
    let raw = Vec3::from_array(v);
    if raw.is_finite() { raw } else { Vec3::ZERO }
}

/// Assemble a skinned `Mesh` from `.mdl`, `.vvd`, `.vtx` and raw MDL bytes.
pub fn assemble_skinned_mdl(
    mdl: &Mdl,
    vvd: &Vvd,
    vtx: &Vtx,
    raw_mdl: &[u8],
    skin: usize,
    body: usize,
    resolve_mat: impl FnMut(&str) -> u32,
) -> Result<Mesh> {
    assemble_model(mdl, vvd, vtx, raw_mdl, None, skin, body, resolve_mat)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn assemble_model(
    mdl: &Mdl,
    vvd: &Vvd,
    vtx: &Vtx,
    raw_mdl: &[u8],
    external: Option<&[u8]>,
    skin: usize,
    body: usize,
    mut resolve_mat: impl FnMut(&str) -> u32,
) -> Result<Mesh> {
    let bones: Vec<Bone> = mdl
        .bones
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let parent = if b.parent >= 0 && (b.parent as usize) < i {
                b.parent
            } else {
                -1
            };
            Bone {
                name: b.name.clone(),
                parent,
                bind_pos: sanitize_vec3(b.position),
                bind_rot: sanitize_quat(b.quaternion),
                inverse_bind: mat4_from_pose_to_bone(b.pose_to_bone),
            }
        })
        .collect();
    ensure!(!bones.is_empty(), "MDL has no bones");

    let clips = tracks::read(raw_mdl, external, mdl);
    let mut sequences = parse_mdl_sequences(raw_mdl, clips.len());
    if sequences.is_empty() {
        for (i, clip) in clips.iter().enumerate() {
            let clean = clip.name.trim_start_matches('@');
            let name = if clean.is_empty() {
                format!("anim_{i}")
            } else {
                clean.to_owned()
            };
            sequences.push(SequenceInfo {
                name,
                activity: String::new(),
                clip_index: i as u32,
                looping: clip.looping,
                pose_param_x: None,
                pose_range_x: [0.0, 1.0],
                blend_clips: vec![i as u32],
            });
        }
    }

    let mut choices = Vec::new();
    let mut b = body;
    for part in &mdl.body_parts {
        let n = part.models.len().max(1);
        choices.push(b % n);
        b /= n;
    }

    let skin_ref = mdl.skin_reference_count;
    let mdl_meshes: Vec<_> = mdl
        .body_parts
        .iter()
        .enumerate()
        .flat_map(|(group, part)| {
            part.models
                .iter()
                .enumerate()
                .flat_map(move |(choice, model)| {
                    model
                        .meshes
                        .iter()
                        .enumerate()
                        .map(move |(index, m)| (group, choice, index, model.vertex_offset, m))
                })
        })
        .collect();
    let vtx_meshes: Vec<_> = vtx
        .body_parts
        .iter()
        .flat_map(|p| p.models.iter())
        .flat_map(|m| m.lods.first())
        .flat_map(|lod| lod.meshes.iter())
        .collect();

    let mut mesh = Mesh::default();
    let mut face = flex::Reader::new(raw_mdl);
    let mut skin_verts = Vec::new();

    for ((group, choice, mesh_index, model_offset, mdl_mesh), vtx_mesh) in
        mdl_meshes.into_iter().zip(vtx_meshes)
    {
        if choice != choices.get(group).copied().unwrap_or(0) {
            continue;
        }
        let Ok(slot) = usize::try_from(mdl_mesh.material) else {
            continue;
        };
        let mapped_slot = if skin_ref > 0 {
            let row_start = skin
                .checked_mul(skin_ref)
                .filter(|s| s + skin_ref <= mdl.skin_table.len())
                .unwrap_or(0);
            mdl.skin_table
                .get(row_start + slot)
                .map_or(slot, |&v| usize::from(v))
        } else {
            slot
        };
        let Some(label) = mdl.textures.get(mapped_slot) else {
            continue;
        };
        let mat = resolve_mat(label);
        let projection = eye::Eye::read(raw_mdl, &bones, group, choice, mesh_index);

        let Ok(base_offset) =
            usize::try_from(i64::from(model_offset) + i64::from(mdl_mesh.vertex_offset))
        else {
            continue;
        };
        let mut local_map: BTreeMap<usize, u32> = BTreeMap::new();
        let mut part_indices: Vec<u32> = Vec::new();

        for sg in &vtx_mesh.strip_groups {
            for strip in &sg.strips {
                for pos in strip.triangle_index_positions() {
                    let Some(&pool_idx) = sg.indices.get(pos) else {
                        continue;
                    };
                    let Some(vtx_v) = sg.vertices.get(usize::from(pool_idx)) else {
                        continue;
                    };
                    let Some(src_idx) =
                        base_offset.checked_add(usize::from(vtx_v.original_mesh_vertex_id))
                    else {
                        continue;
                    };
                    let idx = if let Some(&existing) = local_map.get(&src_idx) {
                        existing
                    } else {
                        let Some(vv) = vvd.vertices.get(src_idx) else {
                            continue;
                        };
                        let bind_pos = sanitize_vec3(vv.position);
                        let bind_normal = sanitize_vec3(vv.normal).normalize_or_zero();
                        let count = usize::from(vv.bone_count).min(3);
                        let mut b_idx = [0u8; 3];
                        let mut b_wt = [0.0f32; 3];
                        let mut sum = 0.0f32;
                        for s in 0..count {
                            let w = vv.weights[s];
                            if w.is_finite() && w > 0.0 {
                                let bi = usize::from(vv.bones[s]);
                                b_idx[s] = if bi < bones.len() { bi as u8 } else { 0 };
                                b_wt[s] = w;
                                sum += w;
                            }
                        }
                        if sum > 1e-6 {
                            for w in &mut b_wt {
                                *w /= sum;
                            }
                        } else {
                            b_idx = [0, 0, 0];
                            b_wt = [1.0, 0.0, 0.0];
                        }
                        let new_idx = mesh.vertices.len() as u32;
                        let uv = projection
                            .as_ref()
                            .map_or_else(|| vv.uv.into(), |eye| eye.uv(bind_pos));
                        mesh.vertices
                            .push(Vertex::new(bind_pos, bind_normal, uv, mat));
                        skin_verts.push(SkinVertex {
                            bind_pos,
                            bind_normal,
                            bones: b_idx,
                            weights: b_wt,
                        });
                        local_map.insert(src_idx, new_idx);
                        new_idx
                    };
                    part_indices.push(idx);
                }
            }
        }
        if let Some(reader) = &mut face {
            reader.mesh([group, choice, mesh_index], base_offset, &local_map);
        }
        // Flip winding to match vformats::mdl::assemble (Cw-front convention).
        for tri in part_indices.as_chunks_mut::<3>().0 {
            tri.swap(1, 2);
        }
        mesh.indices.extend(part_indices);
    }

    ensure!(!mesh.indices.is_empty(), "Empty skinned MDL");
    let skel = SkeletonData {
        face: face.and_then(|reader| reader.finish(skin_verts.len())),
        attachments: attachment::read(raw_mdl, &bones),
        bones,
        layers: layers::read(raw_mdl, &sequences, mdl.bones.len(), |_| true),
        clips,
        sequences,
        vertices: skin_verts,
    };
    let player = AnimPlayer::new(0, skel.sequences.first().is_some_and(|s| s.looping));
    let mats = player.sample_bone_matrices(&skel);
    mesh.bounds = skin_mesh(&skel, &mats, &mut mesh.vertices);
    mesh.skeleton = Some(Arc::new(skel));
    Ok(mesh)
}

#[derive(Clone, Debug)]
pub struct AnimPlayer {
    pub sequence: usize,
    pub time: f32,
    pub rate: f32,
    pub looping: bool,
    pub hold_at_end: bool,
    pub finished: bool,
    pub prev_sequence: Option<usize>,
    pub prev_time: f32,
    pub blend_weight: f32,
    pub blend_duration: f32,
    pub pose_params: Vec<(String, f32)>,
}

/// A time sample owned by the scene timeline. Gestures only affect bones
/// present in the clip, leaving unkeyed joints in the underlying pose.
#[derive(Clone, Copy, Debug)]
pub(crate) struct MotionLayer {
    pub sequence: usize,
    pub time: f32,
    pub weight: f32,
    pub gesture: bool,
}

impl AnimPlayer {
    pub fn new(sequence: usize, looping: bool) -> Self {
        Self {
            sequence,
            time: 0.0,
            rate: 1.0,
            looping,
            hold_at_end: false,
            finished: false,
            prev_sequence: None,
            prev_time: 0.0,
            blend_weight: 1.0,
            blend_duration: 0.0,
            pose_params: Vec::new(),
        }
    }

    pub fn set_sequence(&mut self, seq: usize, looping: bool, blend_time: f32) {
        if self.sequence == seq && !self.finished {
            return;
        }
        if blend_time > 1e-4 {
            self.prev_sequence = Some(self.sequence);
            self.prev_time = self.time;
            self.blend_weight = 0.0;
            self.blend_duration = blend_time;
        } else {
            self.prev_sequence = None;
            self.blend_weight = 1.0;
            self.blend_duration = 0.0;
        }
        self.sequence = seq;
        self.time = 0.0;
        self.looping = looping;
        self.finished = false;
    }

    pub fn set_pose_param(&mut self, name: &str, value: f32) {
        if !value.is_finite() {
            return;
        }
        if let Some((_, v)) = self
            .pose_params
            .iter_mut()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
        {
            *v = value;
        } else {
            self.pose_params.push((name.to_owned(), value));
        }
    }

    pub fn pose_param(&self, name: &str) -> Option<f32> {
        self.pose_params
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| *v)
    }

    pub(crate) fn sequence_duration(skel: &SkeletonData, seq_idx: usize) -> f32 {
        let Some(seq) = skel.sequences.get(seq_idx) else {
            return 0.0;
        };
        let Some(clip) = skel.clips.get(seq.clip_index as usize) else {
            return 0.0;
        };
        if clip.frame_count <= 1 || !clip.fps.is_finite() || clip.fps <= 0.01 {
            return 0.0;
        }
        (clip.frame_count - 1) as f32 / clip.fps
    }

    /// Advance animation clock; returns `true` on the frame a non-looping sequence finishes.
    pub fn advance(&mut self, dt: f32, skel: &SkeletonData) -> bool {
        if !dt.is_finite() || dt < 0. || !self.rate.is_finite() {
            return false;
        }
        if self.prev_sequence.is_some() {
            self.prev_time += dt * self.rate;
            if self.blend_duration > 1e-4 {
                self.blend_weight = (self.blend_weight + dt / self.blend_duration).clamp(0.0, 1.0);
                if self.blend_weight >= 1.0 {
                    self.prev_sequence = None;
                }
            } else {
                self.prev_sequence = None;
                self.blend_weight = 1.0;
            }
        }
        if self.finished {
            return false;
        }
        let duration = Self::sequence_duration(skel, self.sequence);
        if duration <= 1e-5 {
            self.time = 0.0;
            return false;
        }
        self.time += dt * self.rate;
        if self.looping {
            self.time = self.time.rem_euclid(duration);
            false
        } else if self.time >= duration {
            self.time = duration;
            self.finished = true;
            true
        } else {
            false
        }
    }

    fn sample_clip_locals(
        clip: &AnimationClip,
        time: f32,
        bones: &[Bone],
        out: &mut Vec<(Vec3, Quat)>,
    ) {
        out.clear();
        out.extend(bones.iter().map(|b| (b.bind_pos, b.bind_rot)));
        if clip.frame_count == 0 {
            return;
        }
        let max_frame = clip.frame_count.saturating_sub(1);
        let f_pos = if max_frame == 0 {
            0.0
        } else {
            (time * clip.fps).clamp(0.0, max_frame as f32)
        };
        let f0 = f_pos.floor() as usize;
        let f1 = (f0 + 1).min(max_frame as usize);
        let frac = f_pos - f0 as f32;

        for tr in &clip.tracks {
            let bi = usize::from(tr.bone);
            if bi >= out.len() {
                continue;
            }
            if !tr.positions.is_empty() {
                let p0 = tr
                    .positions
                    .get(f0)
                    .or_else(|| tr.positions.last())
                    .copied()
                    .unwrap();
                let p1 = tr
                    .positions
                    .get(f1)
                    .or_else(|| tr.positions.last())
                    .copied()
                    .unwrap();
                out[bi].0 = p0.lerp(p1, frac);
            }
            if !tr.rotations.is_empty() {
                let r0 = tr
                    .rotations
                    .get(f0)
                    .or_else(|| tr.rotations.last())
                    .copied()
                    .unwrap();
                let r1 = tr
                    .rotations
                    .get(f1)
                    .or_else(|| tr.rotations.last())
                    .copied()
                    .unwrap();
                out[bi].1 = r0.slerp(r1, frac);
            }
        }
    }

    fn sample_sequence_locals(
        &self,
        skel: &SkeletonData,
        seq_idx: usize,
        time: f32,
        out: &mut Vec<(Vec3, Quat)>,
    ) {
        out.clear();
        let Some(seq) = skel.sequences.get(seq_idx) else {
            out.extend(skel.bones.iter().map(|b| (b.bind_pos, b.bind_rot)));
            return;
        };
        if seq.blend_clips.len() >= 2
            && let Some(pname) = &seq.pose_param_x
            && let Some(pval) = self.pose_param(pname)
        {
            let span = (seq.pose_range_x[1] - seq.pose_range_x[0]).max(1e-5);
            let t = ((pval - seq.pose_range_x[0]) / span).clamp(0.0, 1.0);
            let max_i = seq.blend_clips.len() - 1;
            let scaled = t * max_i as f32;
            let i0 = scaled.floor() as usize;
            let i1 = (i0 + 1).min(max_i);
            let alpha = scaled - i0 as f32;
            if let (Some(c0), Some(c1)) = (
                skel.clips.get(seq.blend_clips[i0] as usize),
                skel.clips.get(seq.blend_clips[i1] as usize),
            ) {
                let mut b0 = Vec::with_capacity(skel.bones.len());
                let mut b1 = Vec::with_capacity(skel.bones.len());
                // Match phases, not absolute frame numbers, across a blend grid.
                let period = Self::sequence_duration(skel, seq_idx);
                let phase = if period > 0. {
                    (time / period).clamp(0., 1.)
                } else {
                    0.
                };
                let at = |c: &AnimationClip| {
                    phase * c.frame_count.saturating_sub(1) as f32 / c.fps.max(0.01)
                };
                Self::sample_clip_locals(c0, at(c0), &skel.bones, &mut b0);
                Self::sample_clip_locals(c1, at(c1), &skel.bones, &mut b1);
                for (p0, p1) in b0.into_iter().zip(b1) {
                    out.push((p0.0.lerp(p1.0, alpha), p0.1.slerp(p1.1, alpha)));
                }
                return;
            }
        }
        if let Some(clip) = skel.clips.get(seq.clip_index as usize) {
            Self::sample_clip_locals(clip, time, &skel.bones, out);
        } else {
            out.extend(skel.bones.iter().map(|b| (b.bind_pos, b.bind_rot)));
        }
    }

    pub fn sample_bone_matrices(&self, skel: &SkeletonData) -> Vec<Mat4> {
        self.sample_layers(skel, &[])
    }

    pub(crate) fn sample_layers(&self, skel: &SkeletonData, layers: &[MotionLayer]) -> Vec<Mat4> {
        let count = skel.bones.len();
        if count == 0 {
            return Vec::new();
        }
        let mut cur = Vec::with_capacity(count);
        self.sample_sequence_locals(skel, self.sequence, self.time, &mut cur);

        if let Some(prev_seq) = self.prev_sequence
            && self.blend_weight < 1.0
        {
            let mut prev = Vec::with_capacity(count);
            self.sample_sequence_locals(skel, prev_seq, self.prev_time, &mut prev);
            let t = self.blend_weight.clamp(0.0, 1.0);
            let a = t * t * (3. - 2. * t);
            for (c, p) in cur.iter_mut().zip(prev) {
                c.0 = p.0.lerp(c.0, a);
                c.1 = p.1.slerp(c.1, a);
            }
        }

        skel.apply_layers(self.sequence, self.time, 1., &mut cur);
        // Blend in local space before constructing the hierarchy. Skinning the
        // mesh once avoids both double transforms and vertex-space distortion.
        let mut overlay = Vec::new();
        for layer in layers {
            let Some(clip) = skel
                .sequences
                .get(layer.sequence)
                .and_then(|seq| skel.clips.get(seq.clip_index as usize))
            else {
                continue;
            };
            let weight = layer.weight.clamp(0., 1.);
            if weight <= 0. {
                continue;
            }
            if clip.tracks.is_empty() {
                skel.apply_layers(layer.sequence, layer.time, weight, &mut cur);
                continue;
            }
            self.sample_sequence_locals(skel, layer.sequence, layer.time, &mut overlay);
            let mut mix_joint = |i: usize| {
                let (Some(current), Some(pose)) = (cur.get_mut(i), overlay.get(i)) else {
                    return;
                };
                current.0 = current.0.lerp(pose.0, weight);
                current.1 = current.1.slerp(pose.1, weight);
            };
            if layer.gesture {
                for track in &clip.tracks {
                    mix_joint(usize::from(track.bone));
                }
            } else {
                for i in 0..count {
                    mix_joint(i);
                }
            }
            skel.apply_layers(layer.sequence, layer.time, weight, &mut cur);
        }
        let mut world = Vec::with_capacity(count);
        let mut skin = Vec::with_capacity(count);
        for (i, bone) in skel.bones.iter().enumerate() {
            let local = Mat4::from_rotation_translation(cur[i].1, cur[i].0);
            let parent_m = if bone.parent >= 0 && (bone.parent as usize) < world.len() {
                world[bone.parent as usize]
            } else {
                Mat4::IDENTITY
            };
            let wm = parent_m * local;
            world.push(wm);
            let sm = wm * bone.inverse_bind;
            skin.push(if sm.is_finite() { sm } else { Mat4::IDENTITY });
        }
        skin
    }
}

/// CPU linear-blend skinning updating vertex positions/normals and returning tight `Bounds`.
pub fn skin_mesh(skel: &SkeletonData, skin_matrices: &[Mat4], vertices: &mut [Vertex]) -> Bounds {
    skin_face(skel, skin_matrices, vertices, &[])
}

/// Flex deltas live in model space. Start from the unmodified bind pose
/// every time, then transform both positions and normals by the bones.
pub fn skin_face(
    skel: &SkeletonData,
    skin_matrices: &[Mat4],
    vertices: &mut [Vertex],
    weights: &[f32],
) -> Bounds {
    let mut bounds = Bounds::default();
    let count = vertices.len().min(skel.vertices.len());
    let face = skel.face.as_ref().filter(|_| !weights.is_empty());
    if let Some(rig) = face {
        for (sv, vertex) in skel.vertices.iter().zip(vertices.iter_mut()) {
            vertex.pos = sv.bind_pos;
            vertex.normal = sv.bind_normal;
        }
        rig.apply(weights, vertices);
    }
    for (sv, vert) in skel.vertices.iter().zip(vertices.iter_mut()).take(count) {
        let (base_pos, base_norm) = if face.is_some() {
            (vert.pos, vert.normal)
        } else {
            (sv.bind_pos, sv.bind_normal)
        };
        let mut pos = Vec3::ZERO;
        let mut norm = Vec3::ZERO;
        let mut weight_sum = 0.0f32;
        for slot in 0..3 {
            let w = sv.weights[slot];
            if w <= 1e-6 {
                continue;
            }
            let bi = usize::from(sv.bones[slot]);
            let Some(&m) = skin_matrices.get(bi) else {
                continue;
            };
            pos += m.transform_point3(base_pos) * w;
            norm += m.transform_vector3(base_norm) * w;
            weight_sum += w;
        }
        if weight_sum > 1e-6 {
            vert.pos = pos;
            vert.normal = norm.normalize_or_zero();
        } else {
            vert.pos = base_pos;
            vert.normal = base_norm.normalize_or_zero();
        }
        bounds.include(vert.pos);
    }
    if bounds.min.x > bounds.max.x {
        bounds = Bounds {
            min: Vec3::ZERO,
            max: Vec3::ZERO,
        };
    }
    bounds
}
