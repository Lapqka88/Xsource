//! Facial animation follows the actor's local choreography time and voice.
//! Speech uses a short PCM envelope when phoneme timings are unavailable.
use super::*;
use crate::{anim::flex::FaceRig, audio::AudioClip, choreo::FlexTrack};

#[derive(Clone, Debug)]
pub(super) struct FaceCue {
    pub actor: usize,
    pub start: f32,
    pub end: f32,
    pub tracks: Arc<[FlexTrack]>,
}

#[derive(Clone, Debug, Default)]
pub(super) struct FaceState {
    pub voice: Option<u64>,
    pub layers: Vec<(f32, Arc<[FlexTrack]>)>,
    pub controls: Vec<f32>,
}

#[derive(Default, Clone, Copy)]
struct Mouth {
    opening: f32,
    fricative: f32,
}

fn envelope(clip: &AudioClip, cursor: f64) -> Mouth {
    let rate = clip.sample_rate as usize;
    let i = cursor as usize;
    if rate == 0 || i >= clip.samples.len() {
        return Mouth::default();
    }
    let a = i.saturating_sub((rate * 22 / 1000).min(4096));
    let b = (i + (rate * 42 / 1000).clamp(1, 8192)).min(clip.samples.len());
    let samples = &clip.samples[a..b];
    let mut energy = 0.;
    let mut high = 0.;
    let mut previous = samples[0];
    // Roughly 750 samples per voice per frame at 22 kHz. Smooth over a
    // syllable onset with a short look-ahead, keeping short pauses intact.
    for &x in samples {
        let d = x - previous;
        energy += x * x;
        high += d * d;
        previous = x;
    }
    if !energy.is_finite() || energy < 1e-6 {
        return Mouth::default();
    }
    let rms = (energy / samples.len() as f32).sqrt();
    let volume = ((rms - 0.005) * 7.2).clamp(0., 1.).sqrt();
    let hiss = ((high / energy).sqrt() * rate as f32 / 22050. - 0.24).clamp(0., 1.);
    Mouth {
        opening: volume * (1. - hiss * 0.70),
        fricative: volume * hiss,
    }
}

fn blink(time: f32, actor: usize) -> f32 {
    let seed = actor.wrapping_mul(2654435761) as u32;
    let period = 3.4 + (seed & 255) as f32 / 116.;
    let t = (time + period * ((seed >> 16) as f32 / 65536.)).rem_euclid(period);
    let phase = if t < 0.065 {
        t / 0.065
    } else {
        1. - (t - 0.065) / 0.115
    };
    let u = phase.clamp(0., 1.);
    u * u * (3. - 2. * u)
}

impl FaceState {
    pub fn sample(
        &mut self,
        rig: &FaceRig,
        actor: usize,
        time: f32,
        audio: &AudioMixer,
        clips: &std::collections::BTreeMap<String, Arc<AudioClip>>,
    ) -> Vec<f32> {
        let mouth = self
            .voice
            .and_then(|id| {
                audio
                    .voices
                    .iter()
                    .find(|v| v.id == id && v.entity == Some(actor))
            })
            .and_then(|v| Some(envelope(clips.get(&v.clip_key)?, v.cursor)))
            .unwrap_or_default();
        let lids = blink(time, actor);
        self.controls.clear();
        for channel in &rig.controllers {
            let name = channel.name.as_str();
            let mut value = match name {
                "blink" => lids,
                "jaw_drop" => mouth.opening * 0.56,
                "left_mouth_drop" | "right_mouth_drop" => mouth.opening * 0.08,
                "right_part" | "left_part" => mouth.opening * 0.66 + mouth.fricative * 0.31,
                "right_stretcher" | "left_stretcher" => mouth.fricative * 0.35,
                "right_funneler" | "left_funneler" => mouth.opening * 0.10,
                "lower_lip" => mouth.fricative * 0.12,
                _ => 0.,
            };
            for (at, tracks) in &self.layers {
                for track in tracks.iter() {
                    if let Some(v) = track.value(*at, name) {
                        // Authored expressions take precedence. A neutral
                        // jaw track may still accompany a voiced sentence.
                        value = if matches!(name, "jaw_drop" | "left_part" | "right_part") {
                            value.max(v)
                        } else {
                            v
                        };
                    }
                }
            }
            self.controls.push(value.clamp(channel.min, channel.max));
        }
        rig.weights(&self.controls)
    }
}

impl Simulation {
    /// The most recently evaluated value in the model's own controller range.
    pub fn facial_control(&self, scene: &Scene, entity: usize, name: &str) -> Option<f32> {
        let actor = self.anims.iter().find(|a| a.entity == entity)?;
        let face = scene
            .meshes
            .get(actor.mesh_id)?
            .skeleton
            .as_ref()?
            .face
            .as_ref()?;
        let id = face
            .controllers
            .iter()
            .position(|c| c.name.eq_ignore_ascii_case(name))?;
        actor.face.controls.get(id).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn silence_consonants_and_vowels_produce_different_mouth_shapes() {
        let mut clip = AudioClip {
            sample_rate: 22050,
            channels: 1,
            samples: vec![0.; 22050],
            duration: 1.,
            loop_start: None,
        };
        assert_eq!(envelope(&clip, 1000.).opening, 0.);
        for (i, x) in clip.samples.iter_mut().enumerate().take(9000) {
            *x = 0.12 * (i as f32 * 0.072).sin();
        }
        let vowel = envelope(&clip, 2800.);
        assert!(vowel.opening > 0.5 && vowel.fricative < 0.1);
        for (i, x) in clip.samples.iter_mut().enumerate().take(9000) {
            *x = if i % 2 == 0 { 0.08 } else { -0.08 };
        }
        let s = envelope(&clip, 2800.);
        assert!(s.opening < vowel.opening && s.fricative > 0.5);
        assert_eq!(envelope(&clip, 21500.).opening, 0.);
        assert_eq!(envelope(&clip, f64::INFINITY).opening, 0.);
    }
}
