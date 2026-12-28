//! Short, original procedural effects for unmounted maps. Delay is measured
//! from the event to the listener. Existing mounted Workshop clips take priority.
use super::*;
use crate::audio::AudioClip;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Cue {
    Launch,
    Tap,
    Boom,
    Water,
}
#[derive(Clone, Debug)]
pub(super) struct Arrival {
    key: String,
    pos: Vec3,
    gain: f32,
    delay: f32,
    pitch: f32,
}
fn synth(c: Cue) -> AudioClip {
    let rate = 24000;
    let length = match c {
        Cue::Launch => 0.38,
        Cue::Tap => 0.19,
        Cue::Boom => 2.45,
        Cue::Water => 1.73,
    };
    let mut x = 0x5b4f_c901u32;
    let mut bass = 0.;
    let mut mid = 0.;
    let samples = (0..(rate as f32 * length) as usize)
        .map(|i| {
            x = x.wrapping_mul(1664525).wrapping_add(1013904223);
            let t = i as f32 / rate as f32;
            let noise = (x >> 8) as f32 / 8388608. - 1.;
            bass += 0.019 * (noise - bass);
            mid += 0.20 * (noise - mid);
            let attack = (t * 480.).min(1.);
            let crack = noise * (-t * 94.).exp();
            let body = (std::f32::consts::TAU * (47. * t + 2.7 * (1. - (-t * 27.).exp()))).sin();
            let y = match c {
                Cue::Tap => mid * (-t * 31.).exp() + crack * 0.52,
                Cue::Launch => crack + (body * 0.41 + mid) * (-t * 16.).exp(),
                Cue::Water => {
                    (bass * 3. + body * 0.35) * (-t * 5.).exp()
                        + mid * (1. - (-t * 7.).exp()) * (-t * 2.88).exp()
                }
                Cue::Boom => {
                    crack * 0.93
                        + (body * 0.61 + mid * 1.35) * (-t * 8.).exp()
                        + bass * 3.2 * (-t * 2.47).exp()
                }
            };
            (attack * y).tanh() * 0.84
        })
        .collect();
    AudioClip {
        sample_rate: rate,
        channels: 1,
        samples,
        duration: length,
        loop_start: None,
    }
}
impl Ordnance {
    pub(super) fn report(&mut self, s: &mut Scene, pos: Vec3, c: Cue, delay: f32, gain: f32) {
        if self.sounds.len() >= 64 {
            return;
        }
        let mut key = format!("sound/xsource/field_{}.wav", c as u8);
        if c == Cue::Boom && s.audio_clips.contains_key("sound/weapons/explode3.wav") {
            key = "sound/weapons/explode3.wav".into();
        } else {
            s.audio_clips
                .entry(key.clone())
                .or_insert_with(|| Arc::new(synth(c)));
        }
        let pitch = 0.93 + self.rand() * 0.11;
        self.sounds.push(Arrival {
            key,
            pos,
            delay,
            gain,
            pitch,
        });
    }
    pub(super) fn boom(&mut self, sim: &Simulation, s: &mut Scene, p: Vec3, wet: bool) {
        let ear = to_meters(sim.player_pos + Vec3::Z * sim.eye_height);
        let gain = 0.88 * shelter(sim, s, p, ear, None).sqrt();
        let cue = if wet { Cue::Water } else { Cue::Boom };
        self.report(s, p, cue, p.distance(ear) / 340., gain);
        // One reflected path from the closest sampled wall or slope.
        let mut best = None;
        for i in 0..6 {
            let d = Vec2::from_angle(i as f32 * std::f32::consts::TAU / 6.)
                .extend(0.055)
                .normalize();
            if let Some(h) = trace_except(sim, s, to_hammer(p), d, to_hammer(48.), None) {
                let q = p + d * to_meters(h.distance);
                let path = p.distance(q) + q.distance(ear);
                if path > p.distance(ear) + 8. && best.is_none_or(|(l, _)| l > path) {
                    best = Some((path, q));
                }
            }
        }
        if let Some((path, q)) = best {
            self.report(s, q, cue, path / 340., gain * 0.19);
            self.echoes += 1;
        }
    }
    pub(super) fn play_arrivals(&mut self, sim: &mut Simulation, s: &Scene) {
        self.sounds.retain_mut(|a| {
            a.delay -= FIXED_STEP;
            if a.delay > 0. {
                return true;
            }
            sim.play_sound_ref(
                s,
                &a.key,
                Some(to_hammer(a.pos)),
                None,
                a.gain,
                a.pitch,
                6800.,
                false,
                None,
            );
            false
        });
    }
}
