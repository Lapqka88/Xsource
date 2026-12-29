//! A sparse spring grid for low vegetation. Branches resist passage, lose
//! stiffness when soaked and recover after the load moves off. Coordinates
//! stay in the world frame when the resident physics tiles change.
use super::*;
const CELL: f32 = 0.16;
type Site = (i32, i32);
#[derive(Default, Debug, Clone, Copy)]
struct Stem {
    tilt: Vec2,
    speed: Vec2,
    target: Vec2,
    set: Vec2,
    load: f32,
}
#[derive(Default, Debug, Clone)]
pub(super) struct Brush {
    cells: BTreeMap<Site, Stem>,
}
impl Brush {
    fn press(&mut self, pos: Vec2, v: Vec2, r: f32, pressure: f32) {
        let size = Vec2::splat(r);
        let lo = ((pos - size) / CELL).floor().as_ivec2();
        let hi = ((pos + size) / CELL).ceil().as_ivec2();
        for y in lo.y..=hi.y {
            for x in lo.x..=hi.x {
                let d = Vec2::new(x as f32, y as f32) * CELL - pos;
                let weight = pressure * (1. - d.length_squared() / (r * r));
                if weight < 0.005 {
                    continue;
                }
                let a = self.cells.entry((x, y)).or_default();
                if weight > a.load {
                    let radial = d.try_normalize().unwrap_or(Vec2::Y);
                    let dir = (radial * 0.68 + v.clamp_length_max(4.) * 0.32)
                        .try_normalize()
                        .unwrap_or(radial);
                    a.target = dir * weight.min(1.);
                    a.load = weight;
                }
            }
        }
    }
    fn advance(&mut self, dt: f32, wet: f32) {
        self.cells.retain(|_, a| {
            let loaded = a.load > 0.;
            let stiffness = if loaded { 575. } else { 63. - wet * 21. };
            if loaded {
                a.set = a.set.lerp(a.target * 0.57, (dt * 3.1 * a.load).min(1.));
            } else {
                a.set /= 1. + dt * (0.6 - 0.31 * wet);
            }
            let target = if loaded { a.target } else { a.set };
            let k = a.speed + dt * stiffness * (target - a.tilt);
            a.speed = k / (1. + dt * stiffness.sqrt() * 1.23);
            a.tilt = (a.tilt + dt * a.speed).clamp_length_max(1.);
            a.load = 0.;
            loaded
                || a.tilt.length_squared()
                    + a.speed.length_squared() * 0.22
                    + a.set.length_squared()
                    > 0.00004
        });
    }
}
impl Wilderness {
    pub(in crate::sim) fn gust_at(&mut self, p: Vec2, direction: Vec2, radius: f32, pressure: f32) {
        self.brush.press(p, direction, radius, pressure);
    }
    pub fn bent_plants(&self) -> usize {
        self.brush.cells.len()
    }
    pub fn bend(&self, p: Vec2) -> Vec2 {
        if self.brush.cells.is_empty() {
            return Vec2::ZERO;
        }
        let grid = p / CELL;
        let lo = grid.floor().as_ivec2();
        let f = grid - lo.as_vec2();
        let at = |x, y| {
            self.brush
                .cells
                .get(&(lo.x + x, lo.y + y))
                .map_or(Vec2::ZERO, |a| a.tilt)
        };
        at(0, 0)
            .lerp(at(1, 0), f.x)
            .lerp(at(0, 1).lerp(at(1, 1), f.x), f.y)
    }
    pub(in crate::sim) fn push_brush(&mut self, feet: Vec3, v: Vec3, flying: bool, dt: f32) {
        self.brush_drag = 0.;
        let p = feet.truncate();
        if !flying {
            let a = self.world.at(p);
            if feet.z - a.h < 0.6 && a.h > 0.83 && a.depth() < 0.17 && a.snow < 0.7 {
                self.brush.press(p, v.truncate(), 0.53, 1.34);
            }
            for active in self.active.values() {
                let o = active.object;
                if o.kind != Species::Shrub || feet.z > o.pos.z + o.height || feet.z + 1.6 < o.pos.z
                {
                    continue;
                }
                let d = o.pos.truncate() - p;
                let radius = o.width * 0.73 + 0.29;
                if d.length_squared() > radius * radius {
                    continue;
                }
                let amount = (1. - d.length() / radius).max(0.).sqrt();
                let recovery = 1. - self.bend(o.pos.truncate()).length() * 0.65;
                self.brush_drag += amount * o.height * 0.42 * recovery;
                self.brush
                    .press(p, v.truncate(), radius * 1.14, 0.84 + 0.35 * amount);
            }
        }
        for f in self.moved.values() {
            if f.handle.is_none() || f.pos.truncate().distance_squared(p) > 40. * 40. {
                continue;
            }
            let o = f.source;
            let tree = o.kind.tree();
            let log = o.kind == Species::Driftwood;
            let count = if tree || log {
                (o.height / 0.32).ceil() as i32
            } else {
                1
            };
            let axis = f.rotation * if tree { Vec3::Z } else { Vec3::X };
            for j in 0..count {
                let length = if tree {
                    (0.5 + j as f32) * o.height / count as f32
                } else if log {
                    ((0.5 + j as f32) / count as f32 - 0.5) * o.height
                } else {
                    0.
                };
                let q = f.pos + axis * length;
                if q.z - self.world.at(q.truncate()).h > o.radius + 0.45 {
                    continue;
                }
                let velocity = f.linvel + f.angvel.cross(axis * length);
                self.brush.press(
                    q.truncate(),
                    velocity.truncate(),
                    (o.radius + 0.18).min(1.7),
                    1.2,
                );
            }
        }
        self.brush.advance(dt, self.wet);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn groundcover_stores_deflection_then_springs_back() {
        let mut brush = Brush::default();
        for _ in 0..8 {
            brush.press(Vec2::new(0.004, 0.032), Vec2::X * 4., 0.55, 1.4);
            brush.advance(FIXED_STEP, 0.);
        }
        let max = brush.cells[&(0, 0)].tilt;
        assert!(max.x > 0.62);
        let mut wet = brush.clone();
        for _ in 0..96 {
            brush.advance(FIXED_STEP, 0.);
            wet.advance(FIXED_STEP, 1.);
        }
        let later = brush.cells[&(0, 0)].tilt;
        assert!(later.length() < 0.25 && later.x > 0.004);
        assert!(wet.cells[&(0, 0)].tilt.x > later.x);
        for _ in 0..800 {
            brush.advance(FIXED_STEP, 0.);
        }
        assert!(brush.cells.is_empty());
    }
}
