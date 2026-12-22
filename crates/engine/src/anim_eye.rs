//! The Source "Eyes" shader projects the iris relative to the eyeball
//! center. The model's original UVs alone only address the sclera.
use super::*;
use glam::Vec2;

pub(super) struct Eye {
    center: Vec3,
    side: Vec3,
    up: Vec3,
    scale: f32,
}

impl Eye {
    pub(super) fn read(
        data: &[u8],
        bones: &[Bone],
        part: usize,
        choice: usize,
        mesh: usize,
    ) -> Option<Self> {
        let n = |at| usize::try_from(read_i32_le(data, at)?).ok();
        let f = |at| read_f32_le(data, at).filter(|v| v.is_finite() && v.abs() < 1e5);
        let vector = |at: usize| Some(Vec3::new(f(at)?, f(at + 4)?, f(at + 8)?));
        if part >= n(232)? {
            return None;
        }
        let p = n(236)?.checked_add(part.checked_mul(16)?)?;
        if choice >= n(p + 4)? {
            return None;
        }
        let m = p
            .checked_add(n(p + 12)?)?
            .checked_add(choice.checked_mul(148)?)?;
        if mesh >= n(m + 72)? {
            return None;
        }
        let slot = m
            .checked_add(n(m + 76)?)?
            .checked_add(mesh.checked_mul(116)?)?;
        if n(slot + 24)? != 1 {
            return None;
        }
        let index = n(slot + 28)?;
        if index >= n(m + 100)?.min(128) {
            return None;
        }
        let at = m.checked_add(n(m + 104)?)?.checked_add(index * 172)?;
        let bone = bones.get(n(at + 4)?)?;
        let matrix = bone.inverse_bind.inverse();
        let center = matrix.transform_point3(vector(at + 8)?);
        if !center.is_finite() {
            return None;
        }
        let up = matrix.transform_vector3(vector(at + 28)?).try_normalize()?;
        // The bind pose can face a different axis than an entity in play.
        let forward = matrix.transform_vector3(vector(at + 40)?).try_normalize()?;
        let side = up.cross(forward).try_normalize()?;
        let up = forward.cross(side).normalize();
        let radius = f(at + 24)?.clamp(0.01, 64.);
        let scale = f(at + 60)?.clamp(0.08 / radius, 1.2 / radius);
        Some(Self {
            center,
            up,
            side,
            scale,
        })
    }
    pub(super) fn uv(&self, bind_pos: Vec3) -> Vec2 {
        let offset = bind_pos - self.center;
        let uv = Vec2::new(offset.dot(self.side), -offset.dot(self.up)) * (0.5 * self.scale)
            + Vec2::splat(0.5);
        uv.clamp(Vec2::splat(0.004), Vec2::splat(0.996))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pupil_is_centered_and_does_not_repeat_at_eyelids() {
        let eye = Eye {
            center: Vec3::Z * 65.,
            side: Vec3::Y,
            up: Vec3::Z,
            scale: 1.6,
        };
        assert_eq!(eye.uv(eye.center + Vec3::X * 0.5), Vec2::splat(0.5));
        assert!(eye.uv(eye.center + Vec3::Z * 0.22).y < 0.5);
        assert!(eye.uv(eye.center - Vec3::Y * 10.).x > 0.);
    }
}
