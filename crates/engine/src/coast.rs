//! Procedural beach. All simulation fields here use metres, seconds and kg.
//! Only the boundary with Scene and the camera uses Hammer units.
mod camp;
pub use camp::camp;
pub(crate) mod geology;
mod ground;
mod imprint;
pub(crate) use imprint::Imprint;
mod scene;
mod sea;
pub(crate) use sea::WaterState;
mod take;
pub use ground::{
    CELL, EarthLoad, Footprint, Ground, HEIGHT, SandResponse, Soil, SoilLaw, Stratum, WIDTH,
    beach_height,
};
pub(crate) use ground::{LOAD_WATER, SoilMemory};
pub use scene::{beach, daylight, ground_from_scene, is_beach};
pub use sea::{Droplet, FLOW_HEIGHT, FLOW_STEP, FLOW_WIDTH, Sea, WaterSample};
pub use take::Take;

pub const SAND: u32 = 20;
pub const STONE: u32 = 21;
pub const SHELL: u32 = 22;
pub const WOOD: u32 = 23;
pub const FRACTURE: u32 = 24;
pub const COTTON: u32 = 25;
pub const BRASS: u32 = 26;
pub const ENAMEL: u32 = 27;
pub const FLOAT: u32 = 28;

use crate::Vec2;

pub const EXTENT: Vec2 = Vec2::new(
    (WIDTH - 1) as f32 * CELL * 0.5,
    (HEIGHT - 1) as f32 * CELL * 0.5,
);

pub(crate) fn interpolate(
    p: Vec2,
    w: usize,
    h: usize,
    stride: f32,
    sample: impl Fn(usize) -> f32,
) -> f32 {
    let v = ((p + EXTENT) / stride).clamp(Vec2::ZERO, Vec2::new((w - 1) as f32, (h - 1) as f32));
    let x = (v.x as usize).min(w - 2);
    let y = (v.y as usize).min(h - 2);
    let f = v - Vec2::new(x as f32, y as f32);
    let i = y * w + x;
    let a = sample(i) * (1. - f.x) + sample(i + 1) * f.x;
    let b = sample(i + w) * (1. - f.x) + sample(i + w + 1) * f.x;
    a * (1. - f.y) + b * f.y
}
