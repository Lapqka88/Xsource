//! Bounded decoder for Source MDL local animation descriptors and ANI blocks.
//! RLE values are signed offsets from the bone's parent-local defaults.
//! Constant compressed samples are absolute except on additive tracks.
use super::{
    AnimationClip, BoneTrack, Mdl, Quat, Vec3, read_f32_le, read_i32_le, read_rel_cstr,
    sanitize_quat, sanitize_vec3,
};
use std::collections::BTreeMap;
use vformats::mdl::MdlBone;

const RAW_POS: u8 = 1;
const RAW_ROT: u8 = 2;
const ANIM_POS: u8 = 4;
const ANIM_ROT: u8 = 8;
const DELTA: u8 = 16;
const ROT64: u8 = 32;
const MAX_SAMPLES: usize = 2_000_000;

fn number(raw: &[u8], at: usize) -> Option<usize> {
    usize::try_from(read_i32_le(raw, at)?).ok()
}
fn word(raw: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        raw.get(at..at.checked_add(2)?)?.try_into().ok()?,
    ))
}
fn packed_rotation(bytes: &[u8], wide: bool) -> Option<Quat> {
    let (x, y, z, negative) = if wide {
        let bits = u64::from_le_bytes(bytes.get(..8)?.try_into().ok()?);
        let component = |shift: u32| (((bits >> shift) & 0x1fffff) as f32 - 1048576.) / 1048576.;
        (component(0), component(21), component(42), bits >> 63 != 0)
    } else {
        let x = (f32::from(word(bytes, 0)?) - 32768.) / 32768.;
        let y = (f32::from(word(bytes, 2)?) - 32768.) / 32768.;
        let zv = word(bytes, 4)?;
        let z = (f32::from(zv & 0x7fff) - 16384.) / 16384.;
        (x, y, z, zv & 0x8000 != 0)
    };
    let w = (1. - x * x - y * y - z * z).max(0.).sqrt();
    Some(sanitize_quat([x, y, z, if negative { -w } else { w }]))
}

fn vectors(raw: &[u8], frames: usize, base: Vec3, scale: Vec3) -> Option<Vec<Vec3>> {
    let mut values = vec![base; frames];
    for axis in 0..3 {
        let mut cursor = usize::from(word(raw, axis * 2)?);
        if cursor == 0 {
            continue;
        }
        if cursor < 6 {
            return None;
        }
        let mut n = 0;
        while n < frames {
            let valid = usize::from(*raw.get(cursor)?);
            let total = usize::from(*raw.get(cursor + 1)?);
            if valid == 0 || valid > total {
                return None;
            }
            cursor += 2;
            let end = cursor + valid * 2;
            let run = raw.get(cursor..end)?;
            for i in 0..total.min(frames - n) {
                let sample = word(run, i.min(valid - 1) * 2)? as i16;
                values[n + i][axis] += f32::from(sample) * scale[axis];
            }
            cursor = end;
            n += total;
        }
    }
    values.iter().all(|v| v.is_finite()).then_some(values)
}

fn decode_channel(raw: &[u8], bone: &MdlBone, frames: usize) -> Option<(Vec<Vec3>, Vec<Quat>)> {
    let flags = *raw.get(1)?;
    let delta = flags & DELTA != 0;
    let mut data = raw.get(4..)?;
    let bind = sanitize_quat(bone.quaternion);
    let pos = sanitize_vec3(bone.position);
    let mut rot = Vec::new();
    if flags & (RAW_ROT | ROT64) != 0 {
        let wide = flags & ROT64 != 0;
        let q = packed_rotation(data, wide)?;
        rot.push(if delta { bind * q } else { q });
        data = data.get(if wide { 8.. } else { 6.. })?;
    } else if flags & ANIM_ROT != 0 {
        let base = if delta {
            Vec3::ZERO
        } else {
            sanitize_vec3(bone.rotation)
        };
        let angles = vectors(data, frames, base, sanitize_vec3(bone.rotation_scale))?;
        rot = angles
            .into_iter()
            .map(|r| {
                let q = Quat::from_euler(glam::EulerRot::ZYX, r.z, r.y, r.x);
                if delta { bind * q } else { q }
            })
            .collect();
        data = data.get(6..)?;
    }
    let mut translations = Vec::new();
    if flags & RAW_POS != 0 {
        let half = |at| word(data, at).map(|v| half::f16::from_bits(v).to_f32());
        let p = sanitize_vec3([half(0)?, half(2)?, half(4)?]);
        translations.push(if delta { pos + p } else { p });
    } else if flags & ANIM_POS != 0 {
        translations = vectors(data, frames, pos, sanitize_vec3(bone.position_scale))?;
    }
    Some((translations, rot))
}

fn block<'a>(
    header: &'a [u8],
    external: Option<&'a [u8]>,
    base: usize,
    record: usize,
) -> Option<&'a [u8]> {
    let index = number(header, record)?;
    let relative = number(header, record + 4)?;
    if index == 0 {
        if relative == 0 {
            return None;
        }
        return header.get(base.checked_add(relative)?..);
    }
    if index >= number(header, 352)?.min(4096) {
        return None;
    }
    let entry = number(header, 356)?.checked_add(index * 8)?;
    let bytes = external?.get(number(header, entry)?..number(header, entry + 4)?)?;
    bytes.get(relative..)
}

fn tracks(
    header: &[u8],
    external: Option<&[u8]>,
    base: usize,
    bones: &[MdlBone],
    frames: usize,
    budget: &mut usize,
) -> Option<Vec<BoneTrack>> {
    let section = number(header, base + 84)?;
    let sections = number(header, base + 80)?;
    let split = section > 0 && sections > 0 && frames > section;
    let mut out = BTreeMap::<u16, BoneTrack>::new();
    let mut first = 0;
    while first < frames {
        let (record, count) = if split {
            // The last frame is stored in a separate section to allow looping.
            let last = first == frames - 1;
            let page = if last {
                frames / section + 1
            } else {
                first / section
            };
            let count = if last {
                1
            } else {
                section.min(frames - 1 - first)
            };
            (base.checked_add(sections)?.checked_add(page * 8)?, count)
        } else {
            (base + 52, frames)
        };
        let mut raw = block(header, external, base, record)?;
        for _ in 0..=bones.len().min(256) {
            let bi = usize::from(*raw.first()?);
            if bi == 255 {
                break;
            }
            let bone = bones.get(bi)?;
            let next = usize::from(word(raw, 2)?);
            let id = bi as u16;
            if !out.contains_key(&id) {
                *budget = budget.checked_sub(frames)?;
            }
            let track = out.entry(id).or_insert_with(|| BoneTrack {
                bone: id,
                positions: vec![],
                rotations: vec![],
            });
            let (p, q) = decode_channel(raw, bone, count)?;
            if !p.is_empty() {
                track.positions.resize(first, sanitize_vec3(bone.position));
                track.positions.extend_from_slice(&p);
                track.positions.resize(first + count, *p.last()?);
            }
            if !q.is_empty() {
                track
                    .rotations
                    .resize(first, sanitize_quat(bone.quaternion));
                track.rotations.extend_from_slice(&q);
                track.rotations.resize(first + count, *q.last()?);
            }
            if next == 0 {
                break;
            }
            if next < 4 {
                return None;
            }
            raw = raw.get(next..)?;
        }
        first += count;
    }
    Some(out.into_values().collect())
}

pub(super) fn read(header: &[u8], external: Option<&[u8]>, mdl: &Mdl) -> Vec<AnimationClip> {
    selected(header, external, mdl, |_| true)
}
pub(crate) fn selected(
    header: &[u8],
    external: Option<&[u8]>,
    mdl: &Mdl,
    wanted: impl Fn(usize) -> bool,
) -> Vec<AnimationClip> {
    let Some(start) = number(header, 184) else {
        return vec![];
    };
    let count = number(header, 180).unwrap_or(0);
    if count > 4096 || header.len().saturating_sub(start) < count * 100 {
        return vec![];
    }
    let mut budget = MAX_SAMPLES;
    let mut clips = Vec::with_capacity(count);
    for i in 0..count {
        let base = start + i * 100;
        let frames = number(header, base + 16).unwrap_or(0).clamp(1, 2048);
        let name = read_i32_le(header, base + 4)
            .and_then(|s| read_rel_cstr(header, base, s))
            .unwrap_or_default();
        let fps = read_f32_le(header, base + 8)
            .filter(|f| (0.1..=1000.).contains(f))
            .unwrap_or(30.);
        let keys = if wanted(i) {
            tracks(header, external, base, &mdl.bones, frames, &mut budget).unwrap_or_default()
        } else {
            vec![]
        };
        clips.push(AnimationClip {
            name,
            frame_count: frames as u32,
            fps,
            looping: frames > 1,
            tracks: keys,
        });
    }
    clips
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn signed_values_are_added_to_bind_position_and_last_sample_is_held() {
        let bytes = [6, 0, 0, 0, 0, 0, 2, 4, 0xff, 0xff, 4, 0];
        let v = vectors(&bytes, 4, Vec3::splat(10.), Vec3::splat(0.25)).unwrap();
        assert_eq!(v[0], Vec3::new(9.75, 10., 10.));
        assert_eq!(v[3], Vec3::new(11., 10., 10.));
        for n in 0..bytes.len() {
            assert!(vectors(&bytes[..n], 4, Vec3::ZERO, Vec3::ONE).is_none());
        }
        assert!(vectors(&[6, 0, 0, 0, 0, 0, 0, 0], 1, Vec3::ZERO, Vec3::ONE).is_none());
    }
    #[test]
    fn quaternion48_defaults_to_identity_and_preserves_sign() {
        assert_eq!(
            packed_rotation(&[0, 128, 0, 128, 0, 64], false).unwrap(),
            Quat::IDENTITY
        );
        assert_eq!(
            packed_rotation(&[0, 128, 0, 128, 0, 192], false).unwrap(),
            -Quat::IDENTITY
        );
    }
    #[test]
    fn external_offsets_stay_inside_the_declared_block() {
        let mut h = [0; 416];
        h[352] = 2;
        h[356..360].copy_from_slice(&380i32.to_le_bytes());
        h[388] = 2;
        h[392] = 6;
        h[52] = 1;
        h[56] = 1;
        let data = [0, 0, 1, 2, 3, 4, 5];
        assert_eq!(block(&h, Some(&data), 0, 52), Some(&data[3..6]));
        h[56] = 5;
        assert!(block(&h, Some(&data), 0, 52).is_none());
    }
}
