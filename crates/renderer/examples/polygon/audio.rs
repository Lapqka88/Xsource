//! Offline foley for the standalone scene. All clips are embedded in XSC.
use super::*;
use xsource::audio::AudioClip;

const HZ: u32 = 24000;
fn clip(scene: &mut Scene, name: &str, samples: Vec<f32>, repeat: bool) {
    let duration = samples.len() as f32 / HZ as f32;
    scene.audio_clips.insert(
        format!("sound/{name}.wav"),
        Arc::new(AudioClip {
            sample_rate: HZ,
            channels: 1,
            samples,
            duration,
            loop_start: repeat.then_some(0),
        }),
    );
}

fn emitter(scene: &mut Scene, name: &str, pos: Vec3, global: bool) {
    let mut e = Entity::new(name, Kind::Point, to_hammer(pos));
    for (key, value) in [
        ("classname", "ambient_generic"),
        ("spawnflags", if global { "1" } else { "0" }),
        ("health", "3.8"),
        ("radius", "1070"),
    ] {
        e.properties.push((key.into(), value.into()));
    }
    e.properties.push(("message".into(), format!("{name}.wav")));
    scene.entities.push(e);
}
pub fn ambience(s: &mut Scene) {
    let mut rng = Rand(43526);
    let mut slow = 0.;
    let mut fast = 0.;
    let mut samples = vec![];
    for i in 0..(HZ * 31) {
        let t = i as f32 / HZ as f32;
        let noise = rng.between(-1., 1.);
        slow += (noise - slow) * 0.024;
        fast += (noise - fast) * 0.164;
        let gust = 0.41 + 0.14 * (t * 1.36).sin() + 0.28 * (t * 0.52).cos();
        let fade = t.min(31. - t).min(1.);
        samples.push((slow * 1.4 + (fast - slow) * gust * 0.32) * gust * fade);
    }
    clip(s, "post/wind", samples, true);
    emitter(s, "post/wind", Vec3::ZERO, true);
    // A loose hinge strikes the gate twice as the wind rises.
    let mut gate = vec![0.; (HZ * 19) as usize];
    for start in [3.7, 3.83, 11.8, 14.2, 14.39] {
        let gain = rng.between(0.06, 0.12);
        for i in 0..HZ {
            let t = i as f32 / HZ as f32;
            let ring = (t * TAU * 362.).sin()
                + 0.29 * (t * TAU * 937.).sin()
                + 0.17 * (t * TAU * 1945.).sin();
            gate[(start * HZ as f32) as usize + i as usize] +=
                gain * (ring * (-12. * t).exp() + rng.between(-2., 2.) * (-97. * t).exp());
        }
    }
    clip(s, "post/gate", gate, true);
    emitter(s, "post/gate", vec3(2.86, 0.74, 1.), false);
    for j in 1..=4 {
        let mut step = vec![0.; (HZ / 2) as usize];
        let rate = rng.between(0.93, 1.07);
        let mut low = 0.;
        for (i, p) in step.iter_mut().enumerate() {
            let t = rate * i as f32 / HZ as f32;
            let toe = (t - 0.085).max(0.);
            let env = (t * 403.).min(1.) * (-29. * t).exp()
                + 0.41 * (toe * 129.).min(1.) * (-23. * toe).exp();
            low += 0.066 * (rng.between(-1., 1.) - low);
            *p = env * (1.9 * low + 0.25 * (TAU * t * (114. - t * 84.)).sin());
        }
        for _ in 0..56 {
            let start = (rng.unit().powi(2) * 0.21 * HZ as f32) as usize;
            let level = rng.between(0.01, 0.088);
            for k in 0..350 {
                step[start + k] += rng.between(-level, level) * (-0.02 * k as f32).exp();
            }
        }
        clip(s, &format!("player/footsteps/walk{j}"), step, false);
    }
}
