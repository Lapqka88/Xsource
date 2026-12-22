//! Declarative camera controls. No map-specific timing or executable scripts.
use super::*;

#[derive(Clone, Copy, Debug, Default)]
struct Curve {
    from: f32,
    to: f32,
    start: f32,
    duration: f32,
}
impl Curve {
    fn sample(self, now: f32) -> f32 {
        let t = if self.duration > 0. {
            ((now - self.start) / self.duration).clamp(0., 1.)
        } else {
            1.
        };
        self.from + (self.to - self.from) * t
    }
    fn set(&mut self, now: f32, to: f32, duration: f32) {
        *self = Self {
            from: self.sample(now),
            to,
            start: now,
            duration: duration.clamp(0., 120.),
        };
    }
}

// A zoom can begin or end at the user's FOV, supplied only when rendering.
#[derive(Clone, Copy, Debug, Default)]
struct Zoom {
    base: Curve, // coefficient of the player's preferred field of view
    angle: Curve,
}
impl Zoom {
    fn neutral() -> Self {
        Self {
            base: Curve {
                from: 1.,
                to: 1.,
                ..Default::default()
            },
            angle: Curve::default(),
        }
    }
    fn set(&mut self, now: f32, horizontal: f32, duration: f32) {
        let (base, fov) = if horizontal <= 0. {
            (1., 0.)
        } else {
            // Source's authored horizontal FOV uses a 4:3 reference. The
            // projection in Camera takes a vertical angle for any aspect.
            (
                0.,
                2. * ((horizontal.clamp(1., 175.).to_radians() * 0.5).tan() * 0.75)
                    .atan()
                    .to_degrees(),
            )
        };
        self.base.set(now, base, duration);
        self.angle.set(now, fov, duration);
    }
    fn value(self, now: f32, default: f32) -> f32 {
        (self.base.sample(now) * default + self.angle.sample(now)).clamp(0.5, 175.)
    }
}

/// A map may blend a second view with the main camera, with timed transitions.
#[derive(Clone, Copy, Debug)]
pub struct SecondaryView {
    pub camera: Camera,
    pub from: u8,
    pub to: u8,
    pub blend: f32,
}

#[derive(Clone, Debug)]
pub(super) struct Cinematic {
    active: Option<(usize, f32)>,
    zoom: Zoom,
    second_zoom: Zoom,
    next_fov: f32,
    second: Option<usize>,
    from: u8,
    to: u8,
    next_mode: u8,
    blend: Curve,
    color: [f32; 3],
    opacity: Curve,
    pub seeking: bool,
}

impl Default for Cinematic {
    fn default() -> Self {
        Self {
            active: None,
            zoom: Zoom::neutral(),
            second_zoom: Zoom::neutral(),
            next_fov: 0.,
            second: None,
            from: 0,
            to: 0,
            next_mode: 0,
            blend: Curve::default(),
            color: [0.; 3],
            opacity: Curve::default(),
            seeking: false,
        }
    }
}

fn numeric(s: &str) -> Option<f32> {
    s.trim().parse::<f32>().ok().filter(|n| n.is_finite())
}

impl Simulation {
    pub(super) fn intro_active(&self) -> bool {
        self.cinematic.active.is_some()
    }

    pub(super) fn end_intro(&mut self) {
        self.cinematic = Cinematic {
            seeking: self.cinematic.seeking,
            ..Default::default()
        };
        self.screen_fade = [0.; 4];
    }

    pub(super) fn cinematic_input(&mut self, scene: &Scene, id: usize, cmd: &str, param: &str) {
        if !self.allow_cameras {
            return;
        }
        if cmd == "activate" {
            self.cinematic.active = Some((id, self.time));
            return;
        }
        if cmd == "deactivate" && self.cinematic.active.is_some_and(|(e, _)| e == id) {
            self.end_intro();
            return;
        }
        let t = self.time;
        let state = &mut self.cinematic;
        if state.active.is_some_and(|(e, _)| e != id) {
            return;
        }
        match cmd {
            "setcameraviewentity" => {
                state.second = match resolve_targets(scene, param, Some(id), None) {
                    TargetResolution::Entities(found) => {
                        found.into_iter().find(|i| !self.killed.contains(i))
                    }
                    TargetResolution::Player => None,
                };
            }
            "setfov" => {
                if let Some(v) = numeric(param) {
                    state.second_zoom.set(t, v, 0.);
                }
            }
            "setnextfov" => {
                if let Some(v) = numeric(param) {
                    state.next_fov = v;
                }
            }
            "setfovblendtime" => {
                if let Some(d) = numeric(param) {
                    state.second_zoom.set(t, state.next_fov, d);
                }
            }
            "setblendmode" => {
                if let Ok(mode) = param.trim().parse::<u8>() {
                    state.from = mode.min(6);
                    state.to = state.from;
                    state.blend = Curve::default();
                }
            }
            "setnextblendmode" => {
                if let Ok(mode) = param.trim().parse::<u8>() {
                    state.next_mode = mode.min(6);
                }
            }
            "setnextblendtime" => {
                if let Some(duration) = numeric(param) {
                    state.from = state.to;
                    state.to = state.next_mode;
                    state.blend = Curve {
                        from: 0.,
                        to: 1.,
                        start: t,
                        duration: duration.clamp(0., 120.),
                    };
                }
            }
            "setfadecolor" => state.color = parse_color_u8(param).map(|c| c as f32 / 255.),
            "fadeto" => {
                let mut parts = param.split_whitespace();
                if let Some(alpha) = parts.next().and_then(numeric) {
                    let duration = parts.next().and_then(numeric).unwrap_or(0.);
                    state.opacity.set(t, (alpha / 255.).clamp(0., 1.), duration);
                }
            }
            _ => {}
        }
    }

    pub(super) fn zoom_input(&mut self, e: &Entity, cmd: &str) {
        if !self.allow_cameras {
            return;
        }
        let target = match cmd {
            "zoom" => prop_f32(e, "FOV", 75.),
            "unzoom" => 0.,
            _ => return,
        };
        self.cinematic
            .zoom
            .set(self.time, target, prop_f32(e, "Rate", 1.));
    }

    pub(super) fn view_fov(&self, default: f32) -> f32 {
        self.cinematic.zoom.value(self.time, default)
    }

    pub(super) fn update_cinematic(&mut self) {
        if let Some((entity, start)) = self.cinematic.active {
            if self.killed.contains(&entity) || self.time - start > 180. || !self.allow_cameras {
                self.release_camera();
                return;
            }
            let [r, g, b] = self.cinematic.color;
            self.screen_fade = [r, g, b, self.cinematic.opacity.sample(self.time)];
        }
    }

    pub fn secondary_view(&self, scene: &Scene, fov: f32) -> Option<SecondaryView> {
        let state = &self.cinematic;
        let id = state.second?;
        if !self.intro_active() || self.killed.contains(&id) {
            return None;
        }
        // Keep the complete player view once the foreground camera releases
        // control. Using the actor mask here would remove the world around
        // NPCs for the last frames of a transition.
        let needs_second = |mode| matches!(mode, 2..=5) || (mode == 6 && self.view_cam.is_some());
        let blend = state.blend.sample(self.time);
        if !(blend < 1. && needs_second(state.from) || blend > 0. && needs_second(state.to)) {
            return None;
        }
        let e = scene.entities.get(id)?;
        let mut camera = Camera {
            pos: e.pos,
            yaw: e.angles.y,
            pitch: normalized_pitch(e.angles.x),
            fov: state.second_zoom.value(self.time, fov),
        };
        if let Some(target) = e.property("target")
            && let Some(actor) = self.resolve_actor(scene, target, None)
            && !matches!(
                e.property("classname"),
                Some("func_tracktrain" | "func_train")
            )
        {
            camera.look_at(scene.entities[actor].pos);
        }
        Some(SecondaryView {
            camera,
            from: state.from,
            to: state.to,
            blend,
        })
    }

    /// Skip by processing the map's own event queue. Later I/O must not pull
    /// the player back into the sequence, or replay the skipped voices.
    pub fn skip_cinematic(&mut self, scene: &mut Scene) {
        if !self.intro_active() {
            self.release_camera();
            return;
        }
        self.fast_forward(scene, 180. * 60., true);
        if self.intro_active() {
            self.release_camera();
        }
    }

    /// Advance a diagnostic capture using the same fixed-rate events as play.
    pub fn seek_preview(&mut self, scene: &mut Scene, seconds: f32) {
        self.fast_forward(scene, seconds.clamp(0., 600.) * 60., false);
    }

    fn fast_forward(&mut self, scene: &mut Scene, ticks: f32, until_exit: bool) {
        self.cinematic.seeking = true;
        let output = self.audio.external_pull;
        self.audio.external_pull = false;
        for _ in 0..ticks.round() as u32 {
            if self.health <= 0.
                || self.next_level.is_some()
                || (until_exit && !self.intro_active())
            {
                break;
            }
            self.step(
                scene,
                PlayerInput {
                    yaw: self.yaw,
                    pitch: self.pitch,
                    ..Default::default()
                },
                FIXED_STEP,
            );
        }
        self.audio.external_pull = output;
        self.cinematic.seeking = false;
        self.update_anims(scene, 0.);
        self.update_view_camera(scene);
        if until_exit {
            self.audio.voices.retain(|v| v.looping);
            self.subtitles.clear();
            self.shake = None;
        }
    }

    pub fn attachment(&self, scene: &Scene, actor: usize, name: &str) -> Option<glam::Mat4> {
        let e = scene.entities.get(actor)?;
        let skel = scene.meshes.get(e.mesh?)?.skeleton.as_ref()?;
        let point = skel
            .attachments
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case(name))?;
        let pose = self
            .anims
            .iter()
            .find(|a| a.entity == actor)
            .and_then(|a| a.pose.get(usize::from(point.bone)))
            .copied()
            .unwrap_or(glam::Mat4::IDENTITY);
        let world = e.transform() * pose * point.bind_transform;
        world.is_finite().then_some(world)
    }
}

pub(super) fn normalized_pitch(angle: f32) -> f32 {
    ((angle + 180.).rem_euclid(360.) - 180.).clamp(-89.5, 89.5)
}
