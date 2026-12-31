//! Local non-musical WAV effects, spatialized by the normal scene mixer.
use super::{
    FIXED_STEP, Simulation,
    units::{to_hammer, to_meters},
};
use crate::{Scene, Vec3, import::Content};
use std::sync::Arc;

#[derive(Clone, Debug, Default)]
pub(super) struct Soundscape {
    step: f32,
    count: u32,
    last_storm: Option<u32>,
    thunder: Option<(f32, Vec3)>,
    wind: bool,
    next_bird: u64,
    reload: bool,
}
fn load(s: &mut Scene, fs: &Content, stem: &str) {
    let path = format!("sound/{stem}.wav");
    if !s.audio_clips.contains_key(&path)
        && let Ok(data) = fs.read(&path)
        && data.len() <= 8 << 20
        && let Ok(clip) = crate::audio::decode_audio(&path, &data)
        && clip.duration < 90.
    {
        s.audio_clips.insert(path, Arc::new(clip));
    }
}
pub(super) fn prepare(s: &mut Scene, fs: &Content, field: bool) {
    for name in [
        "weapons/grenade_launcher1",
        "weapons/ar2/ar2_altfire",
        "weapons/shotgun/shotgun_dbl_fire",
        "weapons/smg1/npc_smg1_fire1",
        "weapons/smg1/smg1_fire1",
        "weapons/smg1/smg1_reload",
        "weapons/ar2/ar2_reload",
        "weapons/shotgun/shotgun_cock",
        "weapons/pistol/pistol_reload1",
        "weapons/357/357_reload1",
        "weapons/crossbow/reload1",
        "weapons/physcannon/physcannon_pickup",
        "weapons/physcannon/physcannon_drop",
        "weapons/explode3",
        "weapons/explode4",
        "weapons/fx/nearmiss/bulletltor03",
        "weapons/fx/nearmiss/bulletltor04",
    ] {
        load(s, fs, name);
    }
    for i in 1..=5 {
        for stem in ["weapons/fx/rics/ric", "physics/flesh/flesh_impact_bullet"] {
            load(s, fs, &format!("{stem}{i}"));
        }
    }
    if !field {
        return;
    }
    load(s, fs, "ambient/wind/wind1");
    for (stem, n) in [
        ("ambient/wind/wind_snippet", 3),
        ("ambient/atmosphere/thunder", 4),
        ("ambient/water/rain_drip", 4),
        ("ambient/water/distant_wave", 3),
        ("ambient/levels/coast/coastbird", 7),
        ("ambient/levels/canals/swamp_bird", 6),
        ("npc/crow/idle", 4),
        ("player/footsteps/dirt", 4),
        ("player/footsteps/gravel", 4),
        ("player/footsteps/grass", 4),
        ("player/footsteps/sand", 4),
        ("player/footsteps/wade", 4),
    ] {
        for i in 1..=n {
            load(s, fs, &format!("{stem}{i}"));
        }
    }
}

impl Simulation {
    // Standalone scenes can supply their own set without loading a trial,
    // a generated world or a Source sound script.
    pub(super) fn walk_footsteps(&mut self, scene: &Scene) {
        if self.noclip || !self.grounded || self.health <= 0. {
            return;
        }
        let speed = to_meters(self.player_vel.truncate().length());
        let stride = if self.crouching {
            0.51
        } else {
            (0.54 + speed * 0.132).min(1.34)
        };
        let state = &mut self.field_audio;
        state.step += speed * FIXED_STEP;
        if state.step < stride || speed < 0.1 {
            return;
        }
        state.step -= stride;
        let clip = 1 + state.count % 4;
        state.count = state.count.wrapping_add(1);
        let volume = if self.crouching {
            0.11
        } else {
            0.18 + 0.045 * speed.min(5.)
        };
        self.field_sound(
            scene,
            &format!("player/footsteps/walk{clip}"),
            None,
            volume,
            0.93 + speed.min(5.) * 0.028,
        );
    }

    pub(super) fn field_sound(
        &mut self,
        s: &Scene,
        stem: &str,
        pos: Option<Vec3>,
        volume: f32,
        pitch: f32,
    ) {
        let path = format!("sound/{stem}.wav");
        if s.audio_clips.contains_key(&path) {
            self.play_sound_ref(s, &path, pos, None, volume, pitch, 1550., false, None);
        }
    }
    pub(super) fn field_ambience(&mut self, s: &Scene) {
        let tick = self.tick_count();
        if self.inventory.reloading() && !self.field_audio.reload {
            let sound = match self.inventory.active().map(|w| w.class.as_str()) {
                Some("weapon_ar2") => "weapons/ar2/ar2_reload",
                Some("weapon_shotgun" | "weapon_annabelle") => "weapons/shotgun/shotgun_cock",
                Some("weapon_pistol" | "weapon_alyxgun") => "weapons/pistol/pistol_reload1",
                Some("weapon_357") => "weapons/357/357_reload1",
                Some("weapon_crossbow") => "weapons/crossbow/reload1",
                _ => "weapons/smg1/smg1_reload",
            };
            self.field_sound(s, sound, None, 0.42, 1.);
        }
        self.field_audio.reload = self.inventory.reloading();
        let Some(world) = &self.wilderness else {
            return;
        };
        let air = &world.air;
        let mut events = vec![];
        let p = to_meters(self.player_pos);
        let sample = world.surface(p.truncate());
        let near_water = world
            .shore
            .as_ref()
            .is_some_and(|coast| coast.contains(p.truncate()))
            || sample.depth() > 0.;
        let state = &mut self.field_audio;
        if let Some(b) = &air.lightning
            && state.last_storm != Some(b.seed)
        {
            state.last_storm = Some(b.seed);
            let d = b.foot - p;
            state.thunder = Some((
                self.time + d.length() / 343.,
                to_hammer(p + d.clamp_length_max(12.)),
            ));
        }
        if let Some((at, point)) = state.thunder
            && self.time >= at
        {
            events.push((
                format!("ambient/atmosphere/thunder{}", 1 + tick % 4),
                Some(point),
                0.7,
                1.,
            ));
            state.thunder = None;
        }
        let point =
            |phase: f32, r: f32| to_hammer(p + Vec3::new(phase.cos() * r, phase.sin() * r, 3.));
        if tick >= state.next_bird {
            let n = (tick as u32).wrapping_mul(2654435761);
            let (stem, count) = if near_water {
                ("ambient/levels/coast/coastbird", 7)
            } else if n.is_multiple_of(3) {
                ("npc/crow/idle", 4)
            } else {
                ("ambient/levels/canals/swamp_bird", 6)
            };
            if air.rain() < 0.45 {
                events.push((
                    format!("{stem}{}", 1 + n % count),
                    Some(point(n as f32 * 0.00001, 9.)),
                    0.34,
                    0.94 + (n % 13) as f32 * 0.01,
                ));
            }
            state.next_bird = tick + 175 + u64::from(n % 249);
        }
        if tick % 420 == 103 {
            events.push((
                format!("ambient/wind/wind_snippet{}", 1 + tick / 420 % 3),
                Some(point(0.01 * tick as f32, 6.)),
                0.18,
                1.,
            ));
        }
        if near_water && tick % 184 == 58 {
            events.push((
                format!("ambient/water/distant_wave{}", 1 + tick / 184 % 3),
                Some(point(2.4, 6.)),
                0.29,
                1.,
            ));
        }
        if air.rain() > 0.05 && tick % 28 == 2 {
            events.push((
                format!("ambient/water/rain_drip{}", 1 + tick / 28 % 4),
                Some(point(0.43 * tick as f32, 2.)),
                0.21 * air.rain(),
                1.,
            ));
        }
        if self.grounded && !self.noclip {
            state.step += to_meters(self.player_vel.truncate().length()) * FIXED_STEP;
            if state.step >= if self.crouching { 0.64 } else { 1.37 } {
                state.step = 0.;
                state.count = state.count.wrapping_add(1);
                let surface = if world.depth > 0.05 {
                    "wade"
                } else if near_water {
                    "sand"
                } else if sample.rock > 0.5 {
                    "gravel"
                } else if sample.canopy > 0.3 {
                    "dirt"
                } else {
                    "grass"
                };
                events.push((
                    format!("player/footsteps/{surface}{}", 1 + state.count % 4),
                    None,
                    if self.crouching { 0.12 } else { 0.32 },
                    0.95 + 0.013 * (state.count % 8) as f32,
                ));
            }
        }
        if !state.wind && s.audio_clips.contains_key("sound/ambient/wind/wind1.wav") {
            state.wind = true;
            self.play_sound_ref(
                s,
                "ambient/wind/wind1.wav",
                None,
                None,
                0.085,
                0.96,
                1000.,
                true,
                None,
            );
        }
        for (stem, pos, vol, pitch) in events {
            self.field_sound(s, &stem, pos, vol, pitch);
        }
    }
}
