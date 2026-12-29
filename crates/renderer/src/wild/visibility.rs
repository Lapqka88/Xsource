//! A terrain cross-section can reject distant crowns, never sun casters.
//! All triangulations interpolate vertices at or above the tile minimum.
//! Test the entire projected box, including its nearest and farthest corners.
use super::{Landscape, Vec2, Vec3};

fn blocked(eye: Vec3, base: Vec3, size: f32, minimum: impl Fn(Vec2, Vec2) -> f32) -> bool {
    let v = base - eye;
    let axis = usize::from(v.y.abs() > v.x.abs());
    let depth = v[axis].abs();
    // Enclose the full rotated card, including the wind excursion and top.
    let pad = 1.6 * size + 2.;
    if depth < 192. + pad {
        return false;
    }
    let lateral = v[1 - axis];
    let top = v.z + pad;
    for d in [64., 128., 256., 512., 1024.] {
        if d >= depth - pad {
            break;
        }
        let near = d / (depth - pad);
        let far = d / (depth + pad);
        let high = eye.z + (top * near).max(top * far) + 1.;
        let mut lo = eye.truncate();
        lo[axis] += v[axis].signum() * d;
        let mut hi = lo;
        lo[1 - axis] += ((lateral - pad) * near).min((lateral - pad) * far);
        hi[1 - axis] += ((lateral + pad) * near).max((lateral + pad) * far);
        if minimum(lo - Vec2::splat(0.1), hi + Vec2::splat(0.1)) > high {
            return true;
        }
    }
    false
}
pub(super) fn occluded(world: &Landscape, eye: Vec3, base: Vec3, size: f32) -> bool {
    blocked(eye, base, size, |lo, hi| {
        if lo.min_element() < -world.extent() || hi.max_element() > world.extent() {
            return f32::NEG_INFINITY;
        }
        let n = world.tile_count();
        let a = world.address(lo);
        let b = world.address(hi);
        let mut h = f32::INFINITY;
        for row in a / n..=b / n {
            for x in a % n..=b % n {
                h = h.min(world.tiles[row * n + x].min_h);
            }
        }
        h
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ridges_must_block_every_corner_including_the_top() {
        for axis in [Vec3::X, Vec3::NEG_X, Vec3::Y, Vec3::NEG_Y] {
            let base = axis * 256.;
            assert!(blocked(Vec3::ZERO, base, 10., |_, _| 10.));
            assert!(!blocked(Vec3::ZERO, base, 10., |_, _| 4.));
            assert!(!blocked(Vec3::ZERO, base, 10., |lo, hi| {
                if (hi - lo).max_element() > 8. {
                    0.
                } else {
                    50.
                }
            }));
            assert!(!blocked(Vec3::ZERO, base * 0.45, 10., |_, _| 100.));
        }
    }
}
