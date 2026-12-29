//! Streamable outdoor worlds. Coordinates are in metres until the Scene boundary.
//! Save the generator parameters, not a separate mesh for each tree.
mod botany;
pub mod boulder;
pub mod catalog;
mod groves;
pub mod growth;
mod herbs;
mod highlands;
mod kinds;
mod valley;
pub use herbs::Herb;
mod library;
mod margin;
pub use botany::{Plant, read_collection};
pub use kinds::Model;
pub use library::{Collection, Detail, Form, LEVELS, Point, SCULPT, habitat_path};
mod relief;
mod stands;
mod tuft;
use crate::{
    Camera, Entity, Kind, Scene, Vec2, Vec3,
    sim::{STAND_EYE, units::to_hammer},
};
use rayon::prelude::*;
pub use relief::{Channel, smooth};
pub use stands::{Landmark, Object, Species, TILE, Tile, VISITS};
use std::sync::{Arc, Mutex, Weak};
pub use tuft::Tuft;

pub const VERSION: &str = "valley6";
const GLADES: &str = "valley5";
const WOODLAND: &str = "valley4";
const HIGHLANDS: &str = "valley3";
const LOWLANDS: &str = "valley2";
const PREVIOUS: &str = "valley1";

/// Layout markers determine the terrain, stand rules and bookmark positions.
/// Leave previously saved spawn points in their original surroundings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layout {
    Original,
    Lowlands,
    Highlands,
    Woodland,
    Glades,
    #[default]
    Thickets,
}
impl Layout {
    pub fn marker(self) -> &'static str {
        match self {
            Self::Original => PREVIOUS,
            Self::Lowlands => LOWLANDS,
            Self::Highlands => HIGHLANDS,
            Self::Woodland => WOODLAND,
            Self::Glades => GLADES,
            Self::Thickets => VERSION,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Config {
    pub seed: u32,
    pub span: u32,
    pub density: f32,
    pub relief: f32,
    pub layout: Layout,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            seed: 731,
            span: 4096,
            density: 1.,
            relief: 1.,
            layout: Layout::default(),
        }
    }
}
impl Config {
    pub fn legacy(self) -> bool {
        self.layout == Layout::Original
    }
    pub fn highlands(self) -> bool {
        matches!(
            self.layout,
            Layout::Highlands | Layout::Woodland | Layout::Glades | Layout::Thickets
        )
    }
    pub fn woodland(self) -> bool {
        matches!(
            self.layout,
            Layout::Woodland | Layout::Glades | Layout::Thickets
        )
    }
    pub fn glades(self) -> bool {
        matches!(self.layout, Layout::Glades | Layout::Thickets)
    }
    pub fn thickets(self) -> bool {
        self.layout == Layout::Thickets
    }
    // Salt spray reaches inland along hollows. Keep the same irregular
    // boundary at all detail levels, including the distant grass layer.
    fn coastal_cover(self, p: Vec2, height: f32) -> f32 {
        if !self.thickets() || height >= 5. {
            return 1.;
        }
        smooth(
            2.35,
            4.35,
            height + 0.63 * relief::noise(self.seed ^ 0x765, p * 0.114),
        )
    }
    pub fn checked(self) -> Result<Self, &'static str> {
        if !matches!(self.span, 1024 | 2048 | 4096 | 8192) {
            return Err("Размер карты должен быть 1024, 2048, 4096 или 8192 м");
        }
        if !(0.0..=1.6).contains(&self.density) {
            return Err("Густота леса должна быть от 0 до 1,6");
        }
        if !(0.5..=1.8).contains(&self.relief) {
            return Err("Масштаб рельефа должен быть от 0,5 до 1,8");
        }
        Ok(self)
    }
    pub fn from_scene(scene: &Scene) -> Option<Self> {
        let e = scene.entities.iter().find(|e| {
            e.kind == Kind::World
                && matches!(
                    e.property("xsource_world"),
                    Some(VERSION | GLADES | WOODLAND | HIGHLANDS | LOWLANDS | PREVIOUS)
                )
        })?;
        Self {
            layout: match e.property("xsource_world")? {
                PREVIOUS => Layout::Original,
                LOWLANDS => Layout::Lowlands,
                HIGHLANDS => Layout::Highlands,
                WOODLAND => Layout::Woodland,
                GLADES => Layout::Glades,
                VERSION => Layout::Thickets,
                _ => return None,
            },
            seed: e.property("seed")?.parse().ok()?,
            span: e.property("span")?.parse().ok()?,
            density: e.property("density")?.parse().ok()?,
            relief: e.property("relief")?.parse().ok()?,
        }
        .checked()
        .ok()
    }
    pub fn scene(self, start: Landmark) -> Result<Scene, &'static str> {
        self.checked()?;
        let mut s = Scene::new(&format!("Долина • {}", self.seed));
        let mut e = Entity::new("Рельеф и лес", Kind::World, Vec3::ZERO);
        e.solid = false;
        e.properties = vec![
            ("xsource_world".into(), self.layout.marker().into()),
            ("seed".into(), self.seed.to_string()),
            ("span".into(), self.span.to_string()),
            ("density".into(), self.density.to_string()),
            ("relief".into(), self.relief.to_string()),
            ("landmark".into(), start.key().to_string()),
        ];
        s.entities.push(e);
        let (p, yaw, pitch) = self.view(start);
        let feet = to_hammer(p);
        s.camera = Camera {
            pos: feet + Vec3::Z * STAND_EYE,
            yaw,
            pitch,
            fov: if self.legacy() { 66. } else { 53. },
        };
        let mut spawn = Entity::new("Начало пути", Kind::Spawn, feet);
        spawn.angles = Vec3::new(pitch, yaw, 0.);
        s.entities.push(spawn);
        crate::coast::daylight(&mut s, if self.legacy() { 34. } else { 43. });
        Ok(s)
    }
    /// A hand-picked map position starts in free flight just above the
    /// surface. This avoids forcing a standing player inside a rock or trunk.
    pub fn survey(self, p: Vec2) -> Result<Scene, &'static str> {
        self.checked()?;
        if !p.is_finite() || p.abs().max_element() > self.span as f32 * 0.5 {
            return Err("Координаты точки должны быть внутри карты");
        }
        let p = p.clamp(
            Vec2::splat(1. - self.span as f32 * 0.5),
            Vec2::splat(self.span as f32 * 0.5 - 1.),
        );
        let g = self.on_grid(p).0;
        let mut scene = self.scene(Landmark::Vista)?;
        let yaw = if p.length_squared() > 4. {
            (-p).to_angle().to_degrees()
        } else {
            0.
        };
        let pos = to_hammer(p.extend(g.h.max(g.water) + 3.6));
        let spawn = scene
            .entities
            .iter_mut()
            .find(|e| e.kind == Kind::Spawn)
            .ok_or("Не задана точка старта")?;
        spawn.pos = pos;
        spawn.angles = Vec3::new(19., yaw, 0.);
        scene.camera.pos = pos + Vec3::Z * STAND_EYE;
        scene.camera.pitch = 19.;
        scene.camera.yaw = yaw;
        Ok(scene)
    }
    /// Resolve a stable choice for both a player start and an editor bookmark.
    pub fn view(self, mark: Landmark) -> (Vec3, f32, f32) {
        let size = self.span as f32;
        if !self.legacy()
            && let Some(view) = self.crossing_view(mark)
        {
            return view;
        }
        let x = |v: f32| self.channel(v).y;
        let (anchor, yaw, pitch, alt) = match mark {
            Landmark::Surf => return self.surf(),
            Landmark::Forest => (Vec2::new(0., x(0.) + 21.), -47., 7., 0.),
            Landmark::River => (
                Vec2::new(0., x(0.) - self.channel(0.).half_width - 1.6),
                ((x(12.) - x(0.) + 6.) / 12.).atan().to_degrees(),
                11.,
                0.,
            ),
            Landmark::Meadow | Landmark::Trail | Landmark::Field => (
                Vec2::new(-0.104 * size, x(-0.104 * size) + 63.),
                20.,
                6.,
                0.,
            ),
            Landmark::Beach => (
                Vec2::new(-0.354 * size + 25., x(-0.354 * size) - 48.),
                147.,
                9.,
                0.,
            ),
            Landmark::Ridge => (Vec2::new(0.10 * size, 0.27 * size), -92., 13., 0.),
            Landmark::Snow => (Vec2::new(0.352 * size, 0.29 * size), -131., 14., 0.),
            Landmark::Vista => (
                Vec2::new(-0.18 * size, -0.064 * size),
                19.,
                16.,
                136. * (size / 4096.).sqrt(),
            ),
        };
        let mut best = (f32::NEG_INFINITY, anchor);
        for i in 0..192 {
            let reach = match mark {
                Landmark::Forest => 48.,
                Landmark::River => 12.,
                Landmark::Beach => 124.,
                Landmark::Meadow => 103.,
                _ => size * 0.123,
            };
            let p =
                anchor + Vec2::from_angle(i as f32 * 2.399963) * ((i as f32 / 192.).sqrt() * reach);
            let (a, slope) = self.on_grid(p);
            let score = match mark {
                Landmark::Forest => a.canopy * 3.4 - (a.h - a.water - 1.8).abs() * 0.095,
                Landmark::River => {
                    -(a.h - a.water - 0.18).abs() * 30.
                        - (p.y - self.channel(p.x).y + self.channel(p.x).half_width + 1.6).abs()
                }
                Landmark::Meadow | Landmark::Trail | Landmark::Field => {
                    -a.canopy * 5. - a.rock * 2. + (a.h - a.water).min(9.) * 0.072
                }
                Landmark::Beach => -(a.h - 0.94).abs() * 4. - a.canopy * 3.,
                Landmark::Ridge => a.canopy * 1.65 + a.rock + a.h * 0.003 - a.snow * 4.,
                Landmark::Snow => a.snow * 6. + a.h * 0.006,
                Landmark::Vista => -i as f32,
                Landmark::Surf => unreachable!(),
            } - slope * 1.6
                - if slope > 0.42 { 24. } else { 0. }
                - i as f32 * 0.0035
                - if a.h - a.water < 0.08 { 90. } else { 0. };
            if score > best.0 {
                best = (score, p)
            }
        }
        let p = best.1;
        let yaw = if mark == Landmark::River {
            (x(p.x + 14.) - p.y).atan2(14.).to_degrees()
        } else {
            yaw
        };
        (p.extend(self.on_grid(p).0.h + alt + 0.07), yaw, pitch)
    }
    // Find an exposed beach lip across a bounded set of cross-sections
    // outside the delta. Do not rely on the nominal unwarped coastline.
    fn surf(self) -> (Vec3, f32, f32) {
        let size = self.span as f32;
        let x = -0.354 * size;
        let mut best = (f32::NEG_INFINITY, Vec3::ZERO, 0.);
        for line in 0..15 {
            let y = self.channel(x).y - 95. - line as f32 * 11.;
            for k in -39..39 {
                let p = Vec2::new(x + k as f32 * 2., y);
                let (a, slope) = self.on_grid(p);
                if a.water > 0.015 || !(0.076..0.42).contains(&a.h) {
                    continue;
                }
                let wet = self.on_grid(p - Vec2::X * 7.).0;
                let dry = self.on_grid(p + Vec2::X * 4.).0;
                let score = wet.depth().min(0.39) + dry.h.min(0.46) * 0.45
                    - slope * 0.68
                    - (a.h - 0.155).abs() * 3.
                    - line as f32 * 0.006;
                if score > best.0 {
                    let v = Vec2::new(-1., 0.38).to_angle().to_degrees();
                    best = (score, p.extend(a.h + 0.07), v);
                }
            }
        }
        if !best.0.is_finite() {
            return self.view(Landmark::Beach);
        }
        (best.1, best.2, 21.)
    }
    fn on_grid(self, p: Vec2) -> (Sample, f32) {
        let s = if self.span <= 2048 { 1. } else { 2. };
        let a = (p / s).floor() * s;
        let f = (p - a) / s;
        let b = self.at(a);
        let c = self.at(a + Vec2::X * s);
        let d = self.at(a + Vec2::Y * s);
        let e = self.at(a + Vec2::splat(s));
        let slope = Vec2::new(
            (c.h - b.h) * (1. - f.y) + (e.h - d.h) * f.y,
            (d.h - b.h) * (1. - f.x) + (e.h - c.h) * f.x,
        )
        .length()
            / s;
        (b.mix(c, f.x).mix(d.mix(e, f.x), f.y), slope)
    }
}

#[inline]
pub fn hash(seed: u32, x: i32, y: i32) -> u32 {
    let mut v = seed ^ (x as u32).wrapping_mul(0x9e3779b9) ^ (y as u32).wrapping_mul(0x84b45b2d);
    v = (v ^ (v >> 16)).wrapping_mul(0x7feb352d);
    v = (v ^ (v >> 15)).wrapping_mul(0x846ca68b);
    v ^ (v >> 16)
}

#[inline]
pub fn unit(x: u32) -> f32 {
    (x >> 8) as f32 / 16_777_216.
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sample {
    pub h: f32,
    pub water: f32,
    pub canopy: f32,
    pub wet: f32,
    pub rock: f32,
    pub snow: f32,
}
impl Sample {
    pub fn depth(self) -> f32 {
        (self.water - self.h).max(0.)
    }
    fn mix(self, b: Self, f: f32) -> Self {
        let k = |a: f32, b: f32| a + (b - a) * f;
        Self {
            h: k(self.h, b.h),
            water: k(self.water, b.water),
            canopy: k(self.canopy, b.canopy),
            wet: k(self.wet, b.wet),
            rock: k(self.rock, b.rock),
            snow: k(self.snow, b.snow),
        }
    }
    pub fn biome(self) -> &'static str {
        if self.depth() > 0.03 {
            if self.water < 0.01 {
                "Залив"
            } else {
                "Река"
            }
        } else if self.h < 2.1 {
            "Песчаный берег"
        } else if self.snow > 0.44 {
            "Снежное высокогорье"
        } else if self.rock > 0.65 {
            "Скалы"
        } else if self.wet > 0.73 && self.h - self.water < 0.65 {
            "Пойма"
        } else if self.canopy < 0.23 {
            "Луг"
        } else if self.h > 128. {
            "Хвойный лес"
        } else {
            "Смешанный лес"
        }
    }
}

#[derive(Debug)]
pub struct Landscape {
    pub config: Config,
    pub side: usize,
    pub step: f32,
    pub grid: Vec<Sample>,
    pub tiles: Vec<Tile>,
    pub trees: Vec<Object>,
    clearings: [Vec2; VISITS.len()],
}

static LAST: Mutex<Weak<Landscape>> = Mutex::new(Weak::new());

impl Landscape {
    /// Player, Studio and the GPU uploader share one immutable dataset. A world
    /// leaves the cache as soon as its last editor or simulation goes away.
    pub fn shared(config: Config) -> Result<Arc<Self>, &'static str> {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(world) = last.upgrade().filter(|w| w.config == config) {
            return Ok(world);
        }
        let world = Arc::new(Self::generate(config)?);
        *last = Arc::downgrade(&world);
        Ok(world)
    }
    pub fn generate(config: Config) -> Result<Self, &'static str> {
        config.checked()?;
        let step = if config.span <= 2048 { 1. } else { 2. };
        let side = (config.span as f32 / step) as usize + 1;
        let axis = |i: usize| i as f32 * step - config.span as f32 * 0.5;
        let river = (0..side)
            .map(|i| config.channel(axis(i)))
            .collect::<Vec<_>>();
        let mut grid = vec![Sample::default(); side * side];
        grid.par_chunks_mut(side).enumerate().for_each(|(y, row)| {
            for (x, a) in row.iter_mut().enumerate() {
                *a = config.column(Vec2::new(axis(x), axis(y)), river[x]);
            }
        });
        let mut w = Self {
            config,
            side,
            step,
            grid,
            tiles: vec![],
            trees: vec![],
            clearings: VISITS.map(|m| {
                if config.legacy() && matches!(m, Landmark::Trail | Landmark::Field) {
                    Vec2::splat(f32::MAX)
                } else {
                    config.view(m).0.truncate()
                }
            }),
        };
        w.populate();
        Ok(w)
    }
    pub fn extent(&self) -> f32 {
        self.config.span as f32 * 0.5
    }
    #[inline]
    pub fn at(&self, p: Vec2) -> Sample {
        let v = ((p + Vec2::splat(self.extent())) / self.step)
            .clamp(Vec2::ZERO, Vec2::splat(self.side as f32 - 1.));
        let x = (v.x as usize).min(self.side - 2);
        let y = (v.y as usize).min(self.side - 2);
        let i = y * self.side + x;
        let f = v.x - x as f32;
        let a = self.grid[i].mix(self.grid[i + 1], f);
        let j = i + self.side;
        a.mix(self.grid[j].mix(self.grid[j + 1], f), v.y - y as f32)
    }
    pub fn normal(&self, p: Vec2) -> Vec3 {
        let d = self.step * 0.45;
        let dh = |a: Vec2| self.at(p - a * d).h - self.at(p + a * d).h;
        Vec3::new(dh(Vec2::X), dh(Vec2::Y), d * 2.).normalize()
    }
}
