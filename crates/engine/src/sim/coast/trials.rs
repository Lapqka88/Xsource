//! Optional local scores. These observe normal hand actions, solved contacts
//! and bed heights. They never move an object or fabricate a hit.
use crate::{
    Scene, Vec2, Vec3,
    coast::Ground,
    sim::{Simulation, units::to_meters},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BeachGame {
    #[default]
    Free,
    Aim,
    Distance,
    Mound,
}

impl BeachGame {
    pub fn next(self) -> Self {
        match self {
            Self::Free => Self::Aim,
            Self::Aim => Self::Distance,
            Self::Distance => Self::Mound,
            Self::Mound => Self::Free,
        }
    }
}

impl std::str::FromStr for BeachGame {
    type Err = String;
    fn from_str(name: &str) -> Result<Self, Self::Err> {
        match name {
            "free" => Ok(Self::Free),
            "aim" => Ok(Self::Aim),
            "distance" => Ok(Self::Distance),
            "mound" => Ok(Self::Mound),
            _ => Err(format!(
                "Неизвестный режим «{name}». Доступны free, aim, distance, mound"
            )),
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Flight {
    entity: usize,
    origin: Vec2,
    age: u16,
}

#[derive(Debug, Clone, Default)]
pub struct BeachTrials {
    pub mode: BeachGame,
    pub target: Option<usize>,
    pub mark_m: Option<Vec3>,
    pub hits: u32,
    pub attempts: u32,
    pub streak: u32,
    pub metres: f32,
    pub best_m: f32,
    pub height_m: f32,
    pub best_height_m: f32,
    pub landed: Option<bool>,
    flight: Option<Flight>,
    baseline: f32,
}

fn height(bed: &Ground, p: Vec2) -> f32 {
    let dx = Vec2::X * 0.042;
    let dy = Vec2::Y * 0.042;
    (2. * bed.elevation(p)
        + bed.elevation(p + dx)
        + bed.elevation(p - dx)
        + bed.elevation(p + dy)
        + bed.elevation(p - dy))
        / 6.
}

impl BeachTrials {
    pub fn in_flight(&self) -> bool {
        self.flight.is_some()
    }

    pub(super) fn cast(&mut self, entity: usize, origin: Vec2) {
        if !matches!(self.mode, BeachGame::Aim | BeachGame::Distance) || self.target == Some(entity)
        {
            return;
        }
        self.metres = 0.;
        self.landed = None;
        self.flight = Some(Flight {
            entity,
            origin,
            age: 0,
        });
    }
}

impl Simulation {
    /// F2 changes the measurement, F3 picks a new real object or a patch of
    /// ground under the cursor. Free play remains the default.
    pub fn beach_game(&mut self, scene: &Scene, mode: BeachGame, mark: bool) {
        let Some(c) = self.coast.as_ref() else {
            return;
        };
        let eye = to_meters(self.camera(scene.camera.fov).pos);
        let dir = self.camera(scene.camera.fov).forward();
        let held = c.hand.grip;
        let hit = self.touch_coast(eye, dir, 19., held);
        let selected = hit.filter(|h| h.entity != c.ground_id).map(|p| p.entity);
        let target = if mode == BeachGame::Aim {
            if mark && selected.is_none() {
                self.coast
                    .as_mut()
                    .unwrap()
                    .hand
                    .note("Наведите на камень и нажмите F3");
                return;
            }
            selected.or_else(|| {
                self.props
                    .iter()
                    .filter(|p| {
                        p.mass_kg > 20.
                            && Some(p.entity) != held
                            && !self.killed.contains(&p.entity)
                            && scene.entities[p.entity].property("coast_item") == Some("stone")
                    })
                    .map(|p| {
                        let v = to_meters(scene.entities[p.entity].pos) - eye;
                        (
                            p.entity,
                            dir.dot(v.normalize_or_zero()) - 0.037 * v.length(),
                        )
                    })
                    .max_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|(i, _)| i)
            })
        } else {
            None
        };
        let site = if mode == BeachGame::Mound {
            if mark && hit.is_none_or(|p| p.entity != c.ground_id) {
                self.coast
                    .as_mut()
                    .unwrap()
                    .hand
                    .note("Наведите на песок и нажмите F3");
                return;
            }
            let point = hit
                .filter(|p| p.entity == c.ground_id && p.distance <= 3.25)
                .map(|p| p.point.truncate())
                .or_else(|| hit.filter(|_| mark).map(|p| p.point.truncate()))
                .unwrap_or_else(|| {
                    to_meters(self.player_pos.truncate())
                        + dir.truncate().normalize_or_zero() * 1.45
                });
            let edge = crate::coast::EXTENT - Vec2::splat(0.13);
            Some(point.clamp(-edge, edge))
        } else {
            None
        };
        let c = self.coast.as_mut().unwrap();
        let t = &mut c.trials;
        t.mode = mode;
        t.target = target;
        t.mark_m = target
            .and_then(|id| scene.entities.get(id))
            .map(|e| to_meters(e.pos));
        t.flight = None;
        t.landed = None;
        t.metres = 0.;
        if mode == BeachGame::Distance && mark {
            t.best_m = 0.;
        }
        if let Some(p) = site {
            t.baseline = height(&c.ground, p);
            t.mark_m = Some(p.extend(t.baseline));
            t.height_m = 0.;
        }
        if mode == BeachGame::Free {
            c.hand.note("Свободная игра");
        }
    }

    pub(in crate::sim) fn update_trials(&mut self, scene: &Scene) {
        let Some(c) = self.coast.as_mut() else {
            return;
        };
        let t = &mut c.trials;
        if t.mode == BeachGame::Free {
            return;
        }
        if t.mode == BeachGame::Mound {
            if let Some(p) = t.mark_m.as_mut() {
                let at = p.truncate();
                p.z = height(&c.ground, at);
                t.height_m = (p.z - t.baseline).max(0.);
                t.best_height_m = t.best_height_m.max(t.height_m);
            }
            return;
        }
        if let Some(id) = t.target {
            t.mark_m = scene
                .entities
                .get(id)
                .filter(|_| !self.killed.contains(&id))
                .map(|e| to_meters(e.pos));
        }
        let Some(f) = &mut t.flight else {
            return;
        };
        if c.hand.grip == Some(f.entity) {
            t.flight = None;
            return;
        }
        let Some(e) = scene.entities.get(f.entity) else {
            t.flight = None;
            return;
        };
        f.age += 1;
        let center = to_meters(e.pos);
        t.metres = center.truncate().distance(f.origin);
        let contact = self
            .contacts
            .iter()
            .find(|p| p.entity == f.entity || p.other == Some(f.entity));
        let wet = c
            .immersion
            .get(f.entity)
            .is_some_and(|s| s.fraction > 0.005);
        if contact.is_none() && !wet && f.age < 300 && !self.killed.contains(&f.entity) {
            return;
        }
        if f.age >= 300 && contact.is_none() && !wet {
            t.flight = None;
            return;
        }
        if t.mode == BeachGame::Aim {
            if let Some(goal) = t.target {
                let hit = contact.is_some_and(|p| p.entity == goal || p.other == Some(goal));
                t.attempts = t.attempts.saturating_add(1);
                t.hits = t.hits.saturating_add(u32::from(hit));
                t.streak = if hit { t.streak.saturating_add(1) } else { 0 };
                t.landed = Some(hit);
            }
        } else {
            t.landed = Some(t.metres > t.best_m);
            t.best_m = t.best_m.max(t.metres);
        }
        t.flight = None;
    }
}
