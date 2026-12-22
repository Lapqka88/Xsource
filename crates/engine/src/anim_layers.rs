//! MDL auto layers. Store just the child clips and their influence curves,
//! never pointers into the mounted archive. All indices are local to a rig.
use super::*;
pub type SequenceLayers = BTreeMap<u32, Vec<SequenceLayer>>;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SequenceLayer {
    pub clip: u32,
    pub curve: [f32; 4],
    pub flags: u32,
    pub additive: bool,
    pub weights: Vec<f32>,
}
impl SequenceLayer {
    fn influence(&self, phase: f32) -> Option<(f32, f32)> {
        let [start, peak, tail, end] = self.curve;
        if start == end {
            return Some((phase, 1.));
        }
        if phase < start || phase >= end {
            return None;
        }
        let mut weight = if phase < peak {
            (phase - start) / (peak - start)
        } else if phase > tail {
            (end - phase) / (end - tail)
        } else {
            1.
        };
        if self.flags & 0x40 != 0 {
            weight = weight * weight * (3. - 2. * weight);
        }
        Some((
            ((phase - start) / (end - start)).clamp(0., 1.),
            weight.clamp(0., 1.),
        ))
    }
    fn curve_valid(&self) -> bool {
        self.curve.iter().all(|n| n.is_finite() && n.abs() <= 32.)
            && self.curve.windows(2).all(|p| p[0] <= p[1])
    }
}

pub(crate) fn read(
    data: &[u8],
    seqs: &[SequenceInfo],
    bones: usize,
    needed: impl Fn(usize) -> bool,
) -> SequenceLayers {
    let mut result = SequenceLayers::new();
    let num = |at| usize::try_from(read_i32_le(data, at)?).ok();
    let Some(table) = num(192) else {
        return result;
    };
    if bones > 256 {
        return result;
    }
    let mut budget = 8192;
    for (i, _) in seqs.iter().enumerate() {
        if !needed(i) || budget == 0 {
            continue;
        }
        let desc = table + i * MSTUDIOSEQDESC_BYTES;
        let Some(count) = num(desc + 148).filter(|n| *n > 0 && *n <= 32) else {
            continue;
        };
        let Some(start) = num(desc + 152).and_then(|rel| desc.checked_add(rel)) else {
            continue;
        };
        if data.len().saturating_sub(start) < count * 24 {
            continue;
        }
        for j in 0..count {
            if budget == 0 {
                break;
            }
            let at = start + j * 24;
            let Some(child) = read_i16_le(data, at)
                .and_then(|v| usize::try_from(v).ok())
                .filter(|&k| k != i && k < seqs.len())
            else {
                continue;
            };
            let child_desc = table + child * MSTUDIOSEQDESC_BYTES;
            let flags = num(at + 4).unwrap_or(0) as u32;
            // Pose-controlled cycles require a live pose driver.
            if flags & 0x4000 != 0 {
                continue;
            }
            let curve =
                std::array::from_fn(|c| read_f32_le(data, at + 8 + c * 4).unwrap_or(f32::NAN));
            let relative = num(child_desc + 156).unwrap_or(0);
            let mut weights = vec![1.; bones];
            if relative > 0 {
                let Some(first) = child_desc.checked_add(relative) else {
                    continue;
                };
                if data.len().saturating_sub(first) < bones * 4 {
                    continue;
                }
                for (k, w) in weights.iter_mut().enumerate() {
                    *w = read_f32_le(data, first + k * 4)
                        .filter(|x| x.is_finite())
                        .unwrap_or(0.)
                        .clamp(0., 1.);
                }
            }
            let layer = SequenceLayer {
                clip: seqs[child].clip_index,
                curve,
                flags,
                weights,
                additive: num(child_desc + 12).is_some_and(|f| f & 4 != 0),
            };
            if layer.curve_valid() {
                result.entry(i as u32).or_default().push(layer);
                budget -= 1;
            }
        }
    }
    result
}

impl SkeletonData {
    pub(crate) fn validate_layers(&self) -> Result<()> {
        ensure!(
            self.layers
                .values()
                .map(|layers| layers.len())
                .sum::<usize>()
                <= 8192,
            "Слишком много слоёв анимации"
        );
        for (&index, layers) in &self.layers {
            ensure!(
                (index as usize) < self.sequences.len() && layers.len() <= 32,
                "Неверная последовательность со слоями"
            );
            for layer in layers {
                ensure!(
                    (layer.clip as usize) < self.clips.len()
                        && layer.curve_valid()
                        && layer.weights.len() == self.bones.len()
                        && layer.weights.iter().all(|w| (0.0..=1.0).contains(w)),
                    "Неверный слой анимации"
                );
            }
        }
        Ok(())
    }
    pub(crate) fn has_motion(&self, index: usize) -> bool {
        self.sequences.get(index).is_some_and(|seq| {
            self.clips
                .get(seq.clip_index as usize)
                .is_some_and(|c| !c.tracks.is_empty())
        }) || self.layers.get(&(index as u32)).is_some_and(|layers| {
            layers.iter().any(|layer| {
                self.clips
                    .get(layer.clip as usize)
                    .is_some_and(|c| !c.tracks.is_empty())
            })
        })
    }
    pub(super) fn apply_layers(
        &self,
        index: usize,
        time: f32,
        scale: f32,
        out: &mut [(Vec3, Quat)],
    ) {
        let Some(layers) = self.layers.get(&(index as u32)) else {
            return;
        };
        let duration = AnimPlayer::sequence_duration(self, index).max(0.0001);
        let phase = (time / duration).clamp(0., 1.);
        let mut local = Vec::new();
        for layer in layers {
            let Some((cycle, amount)) = layer.influence(phase) else {
                continue;
            };
            let Some(clip) = self.clips.get(layer.clip as usize) else {
                continue;
            };
            let length = clip.frame_count.saturating_sub(1) as f32 / clip.fps.max(0.01);
            if amount <= 0. || clip.tracks.is_empty() {
                continue;
            }
            AnimPlayer::sample_clip_locals(clip, cycle * length, &self.bones, &mut local);
            for track in &clip.tracks {
                let i = usize::from(track.bone);
                let (Some(bone), Some(current), Some(pose), Some(mask)) = (
                    self.bones.get(i),
                    out.get_mut(i),
                    local.get(i),
                    layer.weights.get(i),
                ) else {
                    continue;
                };
                let w = (amount * mask * scale).clamp(0., 1.);
                if w <= 0. {
                    continue;
                }
                if layer.additive {
                    if !track.positions.is_empty() {
                        current.0 += (pose.0 - bone.bind_pos) * w;
                    }
                    if !track.rotations.is_empty() {
                        let delta = bone.bind_rot.conjugate() * pose.1;
                        current.1 = (current.1 * Quat::IDENTITY.slerp(delta, w)).normalize();
                    }
                } else {
                    if !track.positions.is_empty() {
                        current.0 = current.0.lerp(pose.0, w);
                    }
                    if !track.rotations.is_empty() {
                        current.1 = current.1.slerp(pose.1, w);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ramps_have_bounded_local_time_and_smooth_weight() {
        let layer = SequenceLayer {
            clip: 0,
            flags: 0x40,
            curve: [0.1, 0.5, 0.6, 0.8],
            additive: true,
            weights: vec![1.],
        };
        assert_eq!(layer.influence(0.05), None);
        let (t, w) = layer.influence(0.2).unwrap();
        assert!((t - 1. / 7.).abs() < 0.0001 && (w - 0.15625).abs() < 0.0001);
        assert_eq!(layer.influence(0.58).unwrap().1, 1.);
        assert_eq!(layer.influence(0.8), None);
    }
}
