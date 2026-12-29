//! One clock for I/O, actors, movement, props and equipment.
use super::{PlayerInput, Simulation};
use crate::{Camera, Scene, Vec3};
use std::time::Instant;

pub const TICK_HZ: u32 = 60;
pub const FIXED_STEP: f32 = 1. / TICK_HZ as f32;
pub const MAX_CATCH_UP: u32 = 6;

#[derive(Default, Debug, Clone, Copy)]
pub struct StepStats {
    pub ticks: u32,
    pub dropped_seconds: f64,
    pub simulation_ms: f64,
    pub bodies_ms: f64,
    pub ground_ms: f64,
    pub water_ms: f64,
    pub materials_ms: f64,
    pub broad_phase_ms: f64,
    pub narrow_phase_ms: f64,
    pub solver_ms: f64,
    pub ccd_ms: f64,
    pub active_bodies: usize,
    pub sleeping_bodies: usize,
    pub contacts: usize,
}

#[derive(Default, Debug, Clone)]
pub(super) struct Clock {
    ticks: u64,
    fraction: f64,
    pending: PlayerInput,
    pub(super) previous_eye: Option<Vec3>,
    pub(super) stats: StepStats,
}

impl Clock {
    fn accumulate(&mut self, dt: f32) -> u32 {
        let elapsed = f64::from(dt);
        let accepted = elapsed.min(f64::from(MAX_CATCH_UP) / f64::from(TICK_HZ));
        self.stats.dropped_seconds = elapsed - accepted;
        self.fraction += accepted * f64::from(TICK_HZ);
        // The frame duration is f32. Snap rounding noise at tick boundaries.
        let steps = ((self.fraction + 1e-7).floor() as u32).min(MAX_CATCH_UP);
        self.fraction = (self.fraction - f64::from(steps)).max(0.);
        steps
    }

    fn latch(&mut self, input: PlayerInput) {
        let p = &mut self.pending;
        p.toggle_noclip ^= input.toggle_noclip;
        p.interact |= input.interact;
        p.coast.latch(input.coast);
        p.jump |= input.jump;
        p.primary_action |= input.primary_action;
        p.secondary_action |= input.secondary_action;
        p.reload |= input.reload;
        if input.slot != 0 {
            p.slot = input.slot;
        }
        if input.cycle != 0 {
            p.cycle = input.cycle;
        }
    }

    fn consume(&mut self, held: PlayerInput) -> PlayerInput {
        PlayerInput {
            forward: held.forward,
            right: held.right,
            crouch: held.crouch,
            sprint: held.sprint,
            aim: held.aim,
            yaw: held.yaw,
            pitch: held.pitch,
            ..std::mem::take(&mut self.pending)
        }
    }
}

impl Simulation {
    pub fn tick_count(&self) -> u64 {
        self.clock.ticks
    }

    pub fn frame_stats(&self) -> StepStats {
        self.clock.stats
    }

    pub fn interpolation_alpha(&self) -> f32 {
        self.clock.fraction as f32
    }

    /// The listener and gameplay rays still use the authoritative camera.
    pub fn render_camera(&self, fov: f32) -> Camera {
        let mut cam = self.camera(fov);
        if self.view_cam.is_none()
            && let Some(previous) = self.clock.previous_eye
        {
            let eye = self.player_pos + Vec3::Z * self.eye_height;
            cam.pos += previous.lerp(eye, self.interpolation_alpha()) - eye;
        }
        cam
    }

    pub fn render_position(&self, entity: usize, current: Vec3) -> Vec3 {
        // Props are registered in entity order, including appended templates.
        let Ok(i) = self.props.binary_search_by_key(&entity, |body| body.entity) else {
            return current;
        };
        self.props[i]
            .previous_pos
            .lerp(current, self.interpolation_alpha())
    }

    pub fn render_transform(&self, entity: usize, current: &crate::Entity) -> crate::Mat4 {
        let Ok(i) = self.props.binary_search_by_key(&entity, |body| body.entity) else {
            return current.transform();
        };
        let p = &self.props[i];
        let t = self.interpolation_alpha();
        crate::Mat4::from_scale_rotation_translation(
            current.scale,
            p.previous_rotation
                .slerp(crate::rotation(current.angles), t),
            p.previous_pos.lerp(current.pos, t),
        )
    }

    pub fn step(&mut self, scene: &mut Scene, input: PlayerInput, dt: f32) {
        self.step_with_observer(scene, input, dt, |_| {});
    }

    /// Record the actual tick inputs, including one-shot actions after latching.
    /// Replay from a matching Scene + Simulation checkpoint at FIXED_STEP.
    pub fn step_with_observer(
        &mut self,
        scene: &mut Scene,
        mut input: PlayerInput,
        dt: f32,
        mut on_tick: impl FnMut(PlayerInput),
    ) {
        self.clock.stats = StepStats::default();
        if !dt.is_finite() || dt < 0. {
            return;
        }
        let start = Instant::now();
        if !self.started {
            self.init_runtime(scene);
            self.collect_items(scene);
            self.equipment
                .advance(scene, &mut self.inventory, 0., false);
        }
        if self.health <= 0. {
            return;
        }
        // Keep relative mouse input responsive on frames without a tick.
        if !self.active_camera.as_ref().is_some_and(|c| c.freeze_player) {
            if input.yaw.is_finite() {
                self.yaw = input.yaw;
            }
            if input.pitch.is_finite() {
                self.pitch = input.pitch.clamp(-89., 89.);
            }
        }
        input.yaw = self.yaw;
        input.pitch = self.pitch;
        input.forward = finite_axis(input.forward);
        input.right = finite_axis(input.right);
        let steps = self.clock.accumulate(dt);
        if dt > 0. {
            self.clock.latch(input);
        }
        if steps == 0 {
            self.dispatch_ready_events(scene);
        }
        for i in 0..steps {
            let tick = if i == 0 {
                self.clock.consume(input)
            } else {
                PlayerInput {
                    interact: false,
                    coast: input.coast.held(),
                    toggle_noclip: false,
                    reload: false,
                    slot: 0,
                    cycle: 0,
                    yaw: self.yaw,
                    pitch: self.pitch,
                    ..input
                }
            };
            let tick = if let Some(take) = self.coast.as_ref().and_then(|c| c.take)
                && self.clock.ticks < take.ticks()
            {
                let cmd = take.input(self.clock.ticks);
                self.yaw = cmd.yaw;
                self.pitch = cmd.pitch;
                cmd
            } else {
                tick
            };
            on_tick(tick);
            self.clock.previous_eye = Some(self.player_pos + Vec3::Z * self.eye_height);
            for p in &mut self.props {
                p.previous_pos = scene.entities[p.entity].pos;
                p.previous_rotation = crate::rotation(scene.entities[p.entity].angles);
            }
            self.clock.ticks += 1;
            self.clock.stats.ticks += 1;
            self.fixed_tick(scene, tick);
            if self.health <= 0. || self.next_level.is_some() {
                break;
            }
        }
        self.update_prompt(scene);
        if let Some(w) = &self.wilderness {
            w.count_bodies(&mut self.clock.stats);
        }
        for p in &self.props {
            let body = &self.rigids.world.bodies[p.handle];
            if body.is_enabled() && body.is_dynamic() && !self.killed.contains(&p.entity) {
                if body.is_sleeping() {
                    self.clock.stats.sleeping_bodies += 1;
                } else {
                    self.clock.stats.active_bodies += 1;
                }
            }
        }
        self.clock.stats.simulation_ms = start.elapsed().as_secs_f64() * 1000.;
    }
}

fn finite_axis(v: f32) -> f32 {
    if v.is_finite() { v.clamp(-1., 1.) } else { 0. }
}
