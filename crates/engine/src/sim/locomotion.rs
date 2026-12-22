use super::{PlayerInput, Scene, Simulation, Vec3, parse_vec3, player_bounds, rotation};
use crate::Volume;

#[derive(Debug, Clone, Copy)]
struct Ladder {
    entity: usize,
    low: Vec3,
    high: Vec3,
}

#[derive(Debug, Clone, Default)]
pub(super) struct Traversal {
    ladders: Vec<Ladder>,
    liquids: Vec<usize>,
    active: Option<usize>,
    dismount: f32,
    submerged: bool,
    air: f32,
    hurt: f32,
}

impl Traversal {
    pub fn new(scene: &Scene) -> Self {
        let mut result = Self {
            air: 12.,
            ..Self::default()
        };
        for (entity, e) in scene.entities.iter().enumerate() {
            let class = e.property("classname").unwrap_or("");
            let (mut low, mut high) = match class {
                "func_useableladder" => {
                    let (Some(a), Some(b)) = (
                        e.property("point0").and_then(parse_vec3),
                        e.property("point1").and_then(parse_vec3),
                    ) else {
                        continue;
                    };
                    (a, b)
                }
                "func_ladder" => {
                    let b = scene.bounds(e);
                    let mut a = b.center();
                    a.z = b.min.z;
                    let mut top = a;
                    top.z = b.max.z;
                    (a, top)
                }
                _ => continue,
            };
            if low.z > high.z {
                std::mem::swap(&mut low, &mut high);
            }
            if high.z - low.z > 8. {
                result.ladders.push(Ladder { entity, low, high });
            }
        }
        result.liquids = scene
            .space
            .hulls
            .iter()
            .enumerate()
            .filter(|(_, h)| matches!(h.kind, Volume::Water | Volume::Slime))
            .map(|(i, _)| i)
            .collect();
        result
    }
    pub fn detach(&mut self) {
        self.active = None;
        self.submerged = false;
        self.dismount = 0.3;
    }
}

impl Simulation {
    pub fn on_ladder(&self) -> bool {
        self.traversal.active.is_some()
    }
    pub fn underwater(&self) -> bool {
        self.traversal.submerged
    }
    pub fn air_seconds(&self) -> f32 {
        self.traversal.air
    }
    pub(super) fn special_movement(&mut self, scene: &Scene, input: PlayerInput, dt: f32) -> bool {
        let h = self.height();
        let feet = self.player_pos;
        let eye = feet + Vec3::Z * self.eye_height;
        let forward = rotation(Vec3::new(0., self.yaw, 0.)) * Vec3::X;
        let t = &mut self.traversal;
        t.dismount = (t.dismount - dt).max(0.);
        t.hurt = (t.hurt - dt).max(0.);
        let mut swimming = false;
        let mut slime = false;
        t.submerged = false;
        for &i in &t.liquids {
            let Some(hull) = scene.space.hulls.get(i) else {
                continue;
            };
            swimming |= hull.contains(feet + Vec3::Z * h * 0.48);
            t.submerged |= hull.contains(eye);
            slime |= hull.kind == Volume::Slime && hull.contains(feet + Vec3::Z * 4.);
        }
        if t.submerged {
            t.air = (t.air - dt).max(0.);
        } else {
            t.air = 12.;
        }
        if t.hurt <= 0. && (t.air <= 0. || slime) {
            self.inventory
                .damage(&mut self.health, if slime { 12. } else { 6. });
            t.hurt = 1.;
        }
        if t.active.is_none()
            && t.dismount <= 0.
            && !input.jump
            && (input.forward.abs() > 0.1 || input.interact)
        {
            for (i, l) in t.ladders.iter().enumerate() {
                if self.killed.contains(&l.entity)
                    || feet.z < l.low.z - 24.
                    || feet.z > l.high.z + 12.
                {
                    continue;
                }
                let fraction = ((feet.z - l.low.z) / (l.high.z - l.low.z)).clamp(0., 1.);
                let nearest = l.low.lerp(l.high, fraction);
                let delta = (nearest - feet).truncate();
                if delta.length() > 43. {
                    continue;
                }
                let descending = feet.z >= l.high.z - 4.;
                if !input.interact
                    && ((descending && input.forward > 0. && self.pitch < 32.)
                        || (!descending && input.forward < 0.))
                {
                    continue;
                }
                if delta.length() > 12.
                    && delta.normalize().dot(forward.truncate()) < 0.24
                    && !input.interact
                {
                    continue;
                }
                if !self.collision.clear_path(
                    scene,
                    feet + Vec3::Z * 8.,
                    nearest + Vec3::Z * 8.,
                    Some(l.entity),
                ) {
                    continue;
                }
                t.active = Some(i);
                self.io
                    .fire_output(l.entity, "OnPlayerGotOnLadder", None, self.time, None);
                break;
            }
        }
        if let Some(i) = t.active {
            let ladder = t.ladders[i];
            if input.jump || self.killed.contains(&ladder.entity) {
                t.detach();
                self.player_vel = Vec3::Z * 180. - forward * 120.;
                self.io
                    .fire_output(ladder.entity, "OnPlayerGotOffLadder", None, self.time, None);
                self.grounded = false;
                return false;
            }
            let sign = if self.pitch > 40. { -1. } else { 1. };
            let dz = input.forward * sign * 146. * dt;
            let z = (feet.z + dz).clamp(ladder.low.z, ladder.high.z);
            let p = ladder.low.lerp(
                ladder.high,
                (z - ladder.low.z) / (ladder.high.z - ladder.low.z),
            );
            let centered = feet.lerp(p, (dt * 16.).min(1.)).with_z(z);
            let free = |pos| {
                !self
                    .collision
                    .player(scene, player_bounds(pos, h), Some(ladder.entity), None)
            };
            if free(centered) {
                self.player_pos = centered;
            } else if free(feet.with_z(z)) {
                self.player_pos.z = z;
            }
            self.player_vel = Vec3::ZERO;
            self.grounded = false;
            if (dz > 0. && z >= ladder.high.z - 0.01) || (dz < 0. && z <= ladder.low.z + 0.01) {
                t.detach();
                self.io
                    .fire_output(ladder.entity, "OnPlayerGotOffLadder", None, self.time, None);
                if dz > 0. {
                    self.player_vel = forward * 105. + Vec3::Z * 95.;
                }
            }
            return true;
        }
        if !swimming {
            return false;
        }
        let dir = rotation(Vec3::new(self.pitch, self.yaw, 0.)) * Vec3::X;
        let vertical = if input.jump {
            1.
        } else if input.crouch {
            -1.
        } else {
            -0.06
        };
        let wish =
            (dir * input.forward + forward.cross(Vec3::Z) * input.right + Vec3::Z * vertical)
                .clamp_length_max(1.);
        self.player_vel = self.player_vel.lerp(wish * 160., (dt * 5.).min(1.));
        self.move_horizontal(scene, Vec3::X * self.player_vel.x * dt, h);
        self.move_horizontal(scene, Vec3::Y * self.player_vel.y * dt, h);
        self.move_vertical(scene, self.player_vel.z * dt, h);
        true
    }
}
