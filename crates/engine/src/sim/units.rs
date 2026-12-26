//! Source scene distances stay in Hammer units. Convert at the physics boundary.
//! The scale is a project convention, not a rescaling of the imported geometry.
use std::ops::Mul;

pub const METERS_PER_HU: f32 = 0.0254;

#[inline]
pub fn to_meters<T: Mul<f32, Output = T>>(hu: T) -> T {
    hu * METERS_PER_HU
}

#[inline]
pub fn to_hammer<T: Mul<f32, Output = T>>(meters: T) -> T {
    meters * METERS_PER_HU.recip()
}
