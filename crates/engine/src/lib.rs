//! Xsource uses Source coordinates throughout: +Z up, +X forward, +Y left.
//! Distances are Hammer units. Angles are pitch, yaw, roll in degrees.
pub mod anim;
pub mod audio;
pub mod choreo;
pub mod coast;
mod demo;
pub use demo::demo;
pub mod import;
pub mod io;
pub mod lab;
pub mod npc;
pub mod project;
mod scene;
pub mod sim;
mod spatial;
pub mod wild;
pub use glam::{Mat4, Quat, Vec2, Vec3, Vec4};
pub use scene::*;
pub use spatial::*;
