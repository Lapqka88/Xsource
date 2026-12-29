use super::{Landscape, Sample, hash, smooth, unit};
use crate::{Vec2, Vec3};
use rayon::prelude::*;

pub const TILE: usize = 32;
pub const VISITS: [Landmark; 10] = [
    Landmark::Forest,
    Landmark::River,
    Landmark::Meadow,
    Landmark::Beach,
    Landmark::Ridge,
    Landmark::Snow,
    Landmark::Vista,
    Landmark::Surf,
    Landmark::Trail,
    Landmark::Field,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Landmark {
    #[default]
    Forest,
    River,
    Meadow,
    Beach,
    Ridge,
    Snow,
    Vista,
    Surf,
    Trail,
    Field,
}
impl Landmark {
    pub fn key(self) -> &'static str {
        match self {
            Self::Forest => "forest",
            Self::River => "river",
            Self::Meadow => "meadow",
            Self::Beach => "beach",
            Self::Ridge => "ridge",
            Self::Snow => "snow",
            Self::Vista => "vista",
            Self::Surf => "surf",
            Self::Trail => "trail",
            Self::Field => "field",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Forest => "Роща",
            Self::River => "Ручей",
            Self::Meadow => "Поляна",
            Self::Beach => "Пляж",
            Self::Ridge => "Перевал",
            Self::Snow => "Вершина",
            Self::Vista => "Панорама",
            Self::Surf => "Кромка воды",
            Self::Trail => "Тропа к броду",
            Self::Field => "Пойменный луг",
        }
    }
}
impl std::str::FromStr for Landmark {
    type Err = &'static str;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        VISITS.into_iter().find(|m| m.key() == s).ok_or(
            "Укажите forest, river, meadow, beach, ridge, snow, vista, surf, trail или field",
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Species {
    Oak,
    Birch,
    Fir,
    Pine,
    Rock,
    Driftwood,
    Stump,
    Pebble,
    Shrub,
    Alder,
    Aspen,
}
impl Species {
    pub fn tree(self) -> bool {
        matches!(
            self,
            Self::Oak | Self::Birch | Self::Fir | Self::Pine | Self::Alder | Self::Aspen
        )
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Alder => "Ольха",
            Self::Aspen => "Осина",
            Self::Oak => "Дуб",
            Self::Birch => "Берёза",
            Self::Fir => "Пихта",
            Self::Pine => "Сосна",
            Self::Rock => "Валун",
            Self::Driftwood => "Валежник",
            Self::Stump => "Пень",
            Self::Pebble => "Камень",
            Self::Shrub => "Куст",
        }
    }
    pub fn density(self) -> f32 {
        match self {
            Self::Alder => 530.,
            Self::Aspen => 490.,
            Self::Oak => 735.,
            Self::Birch => 630.,
            Self::Fir => 460.,
            Self::Pine => 535.,
            Self::Stump => 580.,
            Self::Driftwood => 470.,
            Self::Shrub => 240.,
            Self::Rock | Self::Pebble => 2640.,
        }
    }
}
/// Stable id uses the originating cell, never the order in which cells loaded.
/// For fallen timber, height is length. For stone, width is the second radius.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Object {
    pub id: u32,
    pub kind: Species,
    pub pos: Vec3,
    pub yaw: f32,
    pub height: f32,
    pub radius: f32,
    pub width: f32,
}
impl Object {
    pub fn mass_kg(self) -> f32 {
        let v = if let Some(i) = self.stone_id() {
            super::boulder::stock()[i].volume * self.radius * self.width * self.height
        } else if self.kind.tree() {
            self.radius.powi(2) * self.height * 1.53
        } else if matches!(self.kind, Species::Driftwood | Species::Stump) {
            std::f32::consts::PI * self.radius.powi(2) * self.height
        } else {
            2.0943952 * self.radius * self.width * self.height
        };
        v * self.kind.density()
    }
    pub fn random(self, index: i32) -> f32 {
        unit(hash(self.id ^ 319701, index, 0))
    }
}
#[derive(Clone, Debug)]
pub struct Tile {
    pub center: Vec2,
    pub min_h: f32,
    pub max_h: f32,
    pub range: std::ops::Range<usize>,
}
impl Landscape {
    pub fn tile_count(&self) -> usize {
        self.config.span as usize / TILE
    }
    pub fn address(&self, p: Vec2) -> usize {
        let n = self.tile_count();
        let v = ((p + Vec2::splat(self.extent())) / TILE as f32).as_uvec2();
        (v.x as usize).min(n - 1) + n * (v.y as usize).min(n - 1)
    }
    pub fn tile_ids(&self, p: Vec2, r: f32) -> impl Iterator<Item = usize> + use<> {
        let n = self.tile_count();
        let lo = self.address(p - Vec2::splat(r));
        let hi = self.address(p + Vec2::splat(r));
        (lo / n..=hi / n).flat_map(move |y| (lo % n..=hi % n).map(move |x| y * n + x))
    }
    pub fn trees_in(&self, tile: usize) -> &[Object] {
        &self.trees[self.tiles[tile].range.clone()]
    }
    pub(super) fn populate(&mut self) {
        let n = self.tile_count();
        let points = self.clearings;
        let data: Vec<_> = (0..n * n)
            .into_par_iter()
            .map(|id| {
                let x = (id % n) * TILE;
                let y = (id / n) * TILE;
                let corner = Vec2::new(x as f32, y as f32) - Vec2::splat(self.extent());
                let mut tile = Tile {
                    center: corner + Vec2::splat(TILE as f32 * 0.5),
                    min_h: f32::MAX,
                    max_h: f32::MIN,
                    range: 0..0,
                };
                let mut trees = Vec::new();
                for iy in (0..=TILE).step_by(self.step as usize) {
                    let j = (y + iy) / self.step as usize * self.side + x / self.step as usize;
                    for a in &self.grid[j..=j + TILE / self.step as usize] {
                        tile.min_h = tile.min_h.min(a.h);
                        tile.max_h = tile.max_h.max(a.h);
                    }
                }
                if tile.max_h > 1.45 && !self.config.legacy() {
                    self.grove(id, corner, &mut trees);
                } else if tile.max_h > 1.45 {
                    for j in 0..64 {
                        let id = (id * 64 + j) as u32;
                        let k = |salt| unit(hash(self.config.seed ^ 0x81dca2, id as i32, salt));
                        let p = corner
                            + Vec2::new((j % 8) as f32, (j / 8) as f32) * 4.
                            + Vec2::splat(0.55)
                            + Vec2::new(k(1), k(2)) * 2.90;
                        let a = self.at(p);
                        let cover = smooth(0.08, 0.68, a.canopy);
                        if k(0) >= (0.021 + 0.79 * cover) * self.config.density
                            || a.h < 1.65
                            || a.depth() > 0.
                            || a.snow > 0.42
                            || a.rock > 0.84
                            || self.normal(p).z < 0.7
                            || points.iter().any(|q| q.distance_squared(p) < 3.8)
                        {
                            continue;
                        }
                        let ever =
                            (smooth(69., 161., a.h) * 0.84 + 0.15 * (1. - a.wet) + a.rock * 0.35)
                                .min(1.);
                        let kind = if k(3) < ever {
                            if k(4) < 0.38 + 0.36 * a.wet {
                                Species::Fir
                            } else {
                                Species::Pine
                            }
                        } else if k(4) < 0.23 + a.wet * 0.25 {
                            Species::Birch
                        } else {
                            Species::Oak
                        };
                        let major = match kind {
                            Species::Oak => 15.,
                            Species::Birch => 13.4,
                            Species::Fir => 19.,
                            _ => 21.,
                        };
                        let height = major
                            * (0.39 + 0.84 * k(5).sqrt())
                            * (1. - 0.39 * a.snow)
                            * (0.91 + 0.16 * k(6));
                        let crown = match kind {
                            Species::Oak => 0.316,
                            Species::Birch => 0.197,
                            _ => 0.165,
                        };
                        let radius = height
                            * (0.009 + 0.008 * k(7))
                            * if kind == Species::Oak { 1.24 } else { 0.87 };
                        trees.push(Object {
                            id,
                            kind,
                            pos: p.extend(a.h),
                            height,
                            radius,
                            yaw: k(8) * std::f32::consts::TAU,
                            width: height * crown * (0.8 + k(9) * 0.35),
                        });
                    }
                }
                (tile, trees)
            })
            .collect();
        self.trees.reserve(data.iter().map(|(_, t)| t.len()).sum());
        for (mut tile, list) in data {
            tile.range = self.trees.len()..self.trees.len() + list.len();
            self.trees.extend(list);
            self.tiles.push(tile);
        }
    }

    /// The same scatter is used by the local collision set, interactions
    /// and drawing. Small items outside the active radius need no allocation.
    pub fn scatter(&self, tile: usize, mut emit: impl FnMut(Object)) {
        if !self.config.legacy() {
            self.margin(tile, &mut emit);
            return;
        }
        let corner = self.tiles[tile].center - Vec2::splat(TILE as f32 * 0.5);
        for j in 0..256 {
            let id = 0x80000000_u32 | ((tile * 256 + j) as u32);
            let k = |salt| unit(hash(self.config.seed ^ 0x69c53, id as i32, salt));
            let p = corner
                + Vec2::new((j % 16) as f32, (j / 16) as f32) * 2.
                + Vec2::splat(0.1)
                + Vec2::new(k(1), k(2)) * 1.8;
            let a: Sample = self.at(p);
            if a.depth() > 1.4 {
                continue;
            }
            let roll = k(0);
            let gravel = smooth(0.96, 0., (a.h - a.water).abs());
            let (kind, height, radius, width) = if roll < 0.026 + a.rock * 0.31 + gravel * 0.095 {
                let rad = (0.16 + 1.12 * k(3).powi(3)) * (1. + a.rock * 1.38);
                (
                    Species::Rock,
                    rad * (0.52 + 1.25 * k(4)),
                    rad,
                    rad * (0.54 + 0.46 * k(6)),
                )
            } else if roll > 0.88 - gravel * 0.27 {
                let rad = 0.024 + k(4) * 0.098;
                (
                    Species::Pebble,
                    rad * (0.6 + 0.78 * k(5)),
                    rad,
                    rad * (0.55 + k(6) * 0.42),
                )
            } else if roll < 0.048 + a.canopy * 0.05 {
                let rad = 0.025 + 0.079 * k(4).powi(2);
                (Species::Driftwood, rad * (8. + k(5) * 16.), rad, rad)
            } else if roll > 0.85 && a.canopy > 0.42 {
                (Species::Stump, 0.32 + 0.27 * k(4), 0.14 + 0.22 * k(3), 0.42)
            } else if a.depth() <= 0.
                && a.h > 1.75
                && roll < 0.098 + a.canopy * 0.23
                && a.rock < 0.53
                && a.snow < 0.33
            {
                let scale = 0.48 + k(3).powi(2) * 1.44;
                (Species::Shrub, scale, scale * 0.14, scale * 0.72)
            } else {
                continue;
            };
            let clearance = if kind == Species::Driftwood {
                height * 0.5
            } else {
                width.max(radius)
            };
            if self
                .clearings
                .iter()
                .any(|q| q.distance_squared(p) < (clearance + 0.9).powi(2))
            {
                continue;
            }
            if radius > 0.19
                && (self.normal(p).z < 0.57
                    || self.trees_in(tile).iter().any(|t| {
                        t.pos.truncate().distance_squared(p) < (radius + t.radius).powi(2)
                    }))
            {
                continue;
            }
            emit(Object {
                id,
                kind,
                pos: p.extend(a.h),
                height,
                radius,
                width,
                yaw: k(7) * std::f32::consts::TAU,
            });
        }
    }
}
