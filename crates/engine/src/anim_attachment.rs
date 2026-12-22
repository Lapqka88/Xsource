//! Animated model attachments for point_viewcontrol and parented props.
use super::*;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Attachment {
    pub name: String,
    pub bone: u16,
    /// In model space at the bind pose. A skin matrix places this transform
    /// at the current animated pose, including gesture and blend layers.
    pub bind_transform: Mat4,
}

pub(super) fn read(bytes: &[u8], bones: &[Bone]) -> Vec<Attachment> {
    let mut out = Vec::new();
    let number = |at| usize::try_from(read_i32_le(bytes, at)?).ok();
    let Some(count) = number(240).filter(|n| *n <= 512) else {
        return out;
    };
    let Some(table) = number(244) else {
        return out;
    };
    if bytes.len().saturating_sub(table) < 92 * count {
        return out;
    }
    for i in 0..count {
        let at = table + i * 92;
        let Some(name) = read_i32_le(bytes, at).and_then(|rel| read_rel_cstr(bytes, at, rel))
        else {
            continue;
        };
        let Some(index) = number(at + 8).filter(|&n| n < bones.len() && n <= u16::MAX as usize)
        else {
            continue;
        };
        let rows: [[f32; 4]; 3] = std::array::from_fn(|r| {
            std::array::from_fn(|c| {
                read_f32_le(bytes, at + 12 + (r * 4 + c) * 4).unwrap_or(f32::NAN)
            })
        });
        if !rows
            .iter()
            .flatten()
            .all(|x| x.is_finite() && x.abs() < 1.0e6)
        {
            continue;
        }
        let bind_transform = bones[index].inverse_bind.inverse() * mat4_from_pose_to_bone(rows);
        if bind_transform.is_finite() {
            out.push(Attachment {
                name,
                bone: index as u16,
                bind_transform,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn attachment_origin_is_local_to_animated_bone() {
        let mut bytes = vec![0u8; 512];
        for (at, v) in [(240, 1i32), (244, 300), (300, 92), (308, 0)] {
            bytes[at..at + 4].copy_from_slice(&v.to_le_bytes());
        }
        for (i, v) in [1.0f32, 0., 0., 1., 0., 1., 0., 2., 0., 0., 1., 3.]
            .into_iter()
            .enumerate()
        {
            bytes[312 + i * 4..316 + i * 4].copy_from_slice(&v.to_le_bytes());
        }
        bytes[392..395].copy_from_slice(b"eye");
        let bones = [Bone {
            name: "root".into(),
            parent: -1,
            bind_pos: Vec3::Z * 60.,
            bind_rot: Quat::IDENTITY,
            inverse_bind: Mat4::from_translation(-Vec3::Z * 60.),
        }];
        let a = read(&bytes, &bones);
        assert_eq!(a[0].name, "eye");
        assert_eq!(
            a[0].bind_transform.transform_point3(Vec3::ZERO),
            Vec3::new(1., 2., 63.)
        );
        assert!(read(&bytes[..391], &bones).is_empty());
        assert!(read(&bytes, &[]).is_empty());
        bytes[240..244].copy_from_slice(&i32::MAX.to_le_bytes());
        assert!(read(&bytes, &bones).is_empty());
    }
}
