//! Bridge between the fifteen rigid links and the model-space skin palette.
//! The original bind transforms belong to the asset and never change.
use super::{CHEST, FEET, HEAD, PELVIS, SEGMENTS, link};
use crate::{Mat4, Quat, Vec3, anim::SkeletonData, sim::units::to_hammer};

#[derive(Clone, Debug)]
pub(in crate::sim) struct Rig {
    bone: [usize; SEGMENTS],
    // Nearest driven ancestor, including the bone itself.
    driver: Vec<Option<usize>>,
    structural: Vec<bool>,
    pivot: [Vec3; SEGMENTS],
    align: [Quat; SEGMENTS],
}

fn limb(name: &str) -> Option<usize> {
    Some(match name {
        "upperarm" | "arm" | "armupper" => 3,
        "forearm" | "lowerarm" | "armlower" => 4,
        "hand" | "wrist" => 5,
        "thigh" | "upleg" | "upperleg" | "legupper" => 6,
        "calf" | "shin" | "leg" | "lowerleg" | "leglower" => 7,
        "foot" | "ankle" => 8,
        _ => return None,
    })
}

pub(in crate::sim) fn part(name: &str) -> Option<usize> {
    // Match whole names. For instance, L_Hand must not pick up a hand helper.
    let mut key = name.rsplit([':', '|']).next()?.to_ascii_lowercase();
    key.retain(|c| c.is_ascii_alphanumeric());
    // ValveBiped uses separate twist helpers in addition to Hand,
    // Calf and Foot, occasionally much later in the hierarchy.
    if key.starts_with("valvebiped")
        && ["wrist", "shin", "ankle"]
            .iter()
            .any(|suffix| key.ends_with(suffix))
    {
        return None;
    }
    let mut stem = key.as_str();
    for prefix in ["valvebiped", "mixamorig", "bip001", "bip01"] {
        stem = stem.strip_prefix(prefix).unwrap_or(stem);
    }
    match stem {
        "pelvis" | "hips" | "hip" => return Some(PELVIS),
        "chest" | "upperchest" | "thorax" => return Some(CHEST),
        "head" | "head1" | "head01" => return Some(HEAD),
        _ => {}
    }
    if let Some(level) = stem.strip_prefix("spine")
        && (level.is_empty() || level.parse::<u8>().is_ok())
    {
        return Some(CHEST);
    }
    for (side, offset) in [("left", 0), ("right", 6), ("l", 0), ("r", 6)] {
        if let Some(base) = stem
            .strip_prefix(side)
            .and_then(limb)
            .or_else(|| stem.strip_suffix(side).and_then(limb))
        {
            return Some(base + offset);
        }
    }
    None
}

fn valid_transform(m: &Mat4) -> bool {
    m.is_finite()
        && m.x_axis.w.abs() < 1e-4
        && m.y_axis.w.abs() < 1e-4
        && m.z_axis.w.abs() < 1e-4
        && (m.w_axis.w - 1.).abs() < 1e-4
        && (0.001..1000.).contains(&m.determinant().abs())
}

impl Rig {
    pub(super) fn bind(skeleton: &SkeletonData) -> Option<Self> {
        // The skin vertex format uses u8 bone indices. Validate in hierarchy
        // order so malformed assets cannot produce cycles or ambiguous limbs.
        if !(SEGMENTS..=256).contains(&skeleton.bones.len()) {
            return None;
        }
        let mut bone = [usize::MAX; SEGMENTS];
        let mut driver = Vec::with_capacity(skeleton.bones.len());
        for (index, b) in skeleton.bones.iter().enumerate() {
            if b.parent < -1
                || b.parent >= index as i32
                || !b.bind_pos.is_finite()
                || !b.bind_rot.is_normalized()
                || !valid_transform(&b.inverse_bind)
            {
                return None;
            }
            let parent = driver.get(b.parent as usize).copied().flatten();
            let id = part(&b.name);
            if let Some(i) = id {
                if i == CHEST && parent == Some(CHEST) {
                    // ValveBiped has several spine bones above the waist.
                    // Keep the first as driver and retain animation higher up.
                } else {
                    // Some older rigs parent the first spine and pelvis
                    // to the same neutral Bip01 root.
                    let sibling_spine = i == CHEST
                        && b.parent >= 0
                        && bone[PELVIS] != usize::MAX
                        && b.parent == skeleton.bones[bone[PELVIS]].parent
                        && skeleton.bones[b.parent as usize]
                            .name
                            .eq_ignore_ascii_case("ValveBiped.Bip01");
                    if bone[i] != usize::MAX
                        || (i != PELVIS && !sibling_spine && parent != Some(link(i).parent))
                    {
                        return None;
                    }
                    bone[i] = index;
                }
            }
            driver.push(id.or(parent));
        }
        if bone.contains(&usize::MAX) {
            return None;
        }
        // A clip may turn the upper spine or raise a clavicle to aim.
        // Never blend that rotation into a chain between two physical
        // joints: it would pull armour and shoulders away from the arms.
        let mut structural = vec![false; driver.len()];
        for &idx in &bone {
            let mut j = idx;
            while j < driver.len() && !structural[j] {
                structural[j] = true;
                j = skeleton.bones[j].parent as usize;
            }
        }
        // Holsters, armour flaps and pouches on the trunk are often posed
        // for the original weapon clip. Keep them with the physical torso.
        for (fixed, owner) in structural.iter_mut().zip(&driver) {
            *fixed |= matches!(*owner, Some(PELVIS | CHEST));
        }
        let mut pivot = bone.map(|i| skeleton.bones[i].inverse_bind.inverse().w_axis.truncate());
        if pivot.iter().any(|v| !v.is_finite()) || pivot[HEAD].z <= pivot[PELVIS].z {
            return None;
        }
        // An asset's first spine bone may sit at the pelvis. Locate the drive
        // on the pelvis-to-neck line instead of translating the entire chest.
        let waist = (link(CHEST).pivot.z - link(PELVIS).center.z)
            / (link(HEAD).pivot.z - link(PELVIS).center.z);
        pivot[CHEST] = pivot[PELVIS].lerp(pivot[HEAD], waist);
        // MDL geometry is often authored facing -Y. Resolve the common
        // bind frame first, before folding the limbs. Otherwise one arm is
        // driven in front of the sternum and the other through the back.
        let shoulders = (pivot[3] - pivot[9]).truncate().try_normalize()?;
        let hips = (pivot[6] - pivot[12]).truncate().try_normalize()?;
        let left = (shoulders + hips).try_normalize()?;
        let basis = Quat::from_rotation_z(left.angle_to(glam::Vec2::Y));
        let mut align = [basis; SEGMENTS];
        for i in [3, 4, 6, 7, 9, 10, 12, 13] {
            let axis = (pivot[i + 1] - pivot[i]).try_normalize()?;
            // Minimal swing folds both T and A poses down, preserving bind
            // roll. Axial twists from Rapier are then applied on top.
            align[i] = Quat::from_rotation_arc(basis * axis, Vec3::NEG_Z) * basis;
        }
        for i in [5, 11] {
            align[i] = align[i - 1];
        }
        Some(Self {
            bone,
            driver,
            structural,
            pivot,
            align,
        })
    }

    pub(super) fn palm(&self, pose: &[Mat4], hand: usize) -> Vec3 {
        // The retargeted wrist follows the imported upper/lower arm lengths.
        let m = pose[self.bone[hand]];
        m.transform_point3(self.pivot[hand])
            + m.transform_vector3(self.align[hand].inverse() * Vec3::NEG_Z) * to_hammer(0.08)
    }

    // Keep locomotion and torso motion. Match hands and gaze to the
    // selected weapon even when the clip was authored for another prop.
    pub(super) fn grip(&self, skeleton: &SkeletonData, pose: &mut [Mat4], pitch: f32) {
        let mut segments =
            std::array::from_fn(|i| Mat4::from_translation(to_hammer(link(i).center)));
        super::walker::grip_pose(&mut segments, 1., pitch);
        let mut aligned = pose.to_vec();
        self.apply(skeleton, &mut aligned, &segments);
        let head = self.bone[HEAD];
        let anchor = pose[head].transform_point3(self.pivot[HEAD]);
        let orient = Mat4::from_quat(Quat::from_rotation_y(pitch * 0.68) * self.align[HEAD]);
        let look = Mat4::from_translation(anchor - orient.transform_point3(self.pivot[HEAD]))
            * orient
            * pose[head].inverse();
        for (i, d) in self.driver.iter().enumerate() {
            if *d == Some(HEAD) && look.is_finite() {
                pose[i] = look * pose[i];
            } else if matches!(d, Some(3..=5 | 9..=11)) {
                pose[i] = aligned[i];
            }
        }
    }

    pub(super) fn apply(
        &self,
        skeleton: &SkeletonData,
        pose: &mut [Mat4],
        segments: &[Mat4; SEGMENTS],
    ) {
        if pose.len() != self.driver.len()
            || skeleton.bones.len() != pose.len()
            || !segments.iter().all(valid_transform)
            || !pose.iter().all(valid_transform)
        {
            return;
        }
        let mut skin = [Mat4::IDENTITY; SEGMENTS];
        for i in 0..SEGMENTS {
            let body = link(i);
            let joint = if i == PELVIS {
                segments[i].w_axis.truncate()
            } else {
                // Transport the original joint through the parent's transform
                // to retain the model's bone lengths. Include solver error at
                // the shared anchor rather than stretching each skin segment.
                let parent = body.parent;
                let anchor = segments[i].transform_point3(to_hammer(body.pivot - body.center));
                let other =
                    segments[parent].transform_point3(to_hammer(body.pivot - link(parent).center));
                skin[parent].transform_point3(self.pivot[i]) + (anchor - other)
            };
            let mut m = segments[i] * Mat4::from_quat(self.align[i]);
            m.w_axis = (joint - m.transform_vector3(self.pivot[i])).extend(1.);
            skin[i] = m;
        }

        // Match the lower sole of shorter/taller rigs in stance. As the chest
        // tips over, hand authority back to the physical pelvis completely.
        let upright = ((segments[CHEST].z_axis.z - 0.65) / 0.28).clamp(0., 1.);
        if upright > 0. {
            let mut ground = f32::INFINITY;
            let mut sole = f32::INFINITY;
            for i in FEET {
                let body = link(i);
                let heel = to_hammer(body.pivot.with_z(0.) - body.center);
                ground = ground.min(segments[i].transform_point3(heel).z);
                sole = sole.min(skin[i].transform_point3(self.pivot[i].with_z(0.)).z);
            }
            let lift = (ground - sole).clamp(-to_hammer(0.3), to_hammer(0.3))
                * upright
                * upright
                * (3. - 2. * upright);
            for m in &mut skin {
                m.w_axis.z += lift;
            }
        }
        // Input is already a skin palette (world * inverse_bind). Preserve
        // animated fingers, attachments and helpers relative to their closest
        // driven ancestor. Compute all deltas before overwriting that palette.
        let delta: [Mat4; SEGMENTS] =
            std::array::from_fn(|i| skin[i] * pose[self.bone[i]].inverse());
        for (index, (m, &driver)) in pose.iter_mut().zip(&self.driver).enumerate() {
            if let Some(i) = driver {
                *m = if self.structural[index] {
                    skin[i]
                } else {
                    delta[i] * *m
                };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn skeleton() -> SkeletonData {
        let scene = super::super::walk_scene();
        scene
            .meshes
            .iter()
            .find_map(|m| m.skeleton.as_deref())
            .unwrap()
            .clone()
    }

    #[test]
    fn folds_t_pose_and_transports_helper_animation_with_the_hand() {
        let mut skel = skeleton();
        let shoulder = to_hammer(link(3).pivot);
        skel.bones[3].name = "mixamorig:LeftArm".into();
        for i in [4, 5] {
            let origin = shoulder + Vec3::Y * to_hammer(link(3).pivot.z - link(i).pivot.z);
            skel.bones[i].inverse_bind = Mat4::from_translation(-origin);
            skel.bones[i].bind_pos = Vec3::Y * to_hammer(link(i - 1).pivot.z - link(i).pivot.z);
        }
        let mut helper = skel.bones[5].clone();
        helper.name = "L_HandHelper".into();
        helper.parent = 5;
        helper.bind_pos = Vec3::ZERO;
        skel.bones.push(helper);
        let rig = Rig::bind(&skel).unwrap();
        let parts = std::array::from_fn(|i| Mat4::from_translation(to_hammer(link(i).center)));
        let mut pose = vec![Mat4::IDENTITY; skel.bones.len()];
        let extra = Mat4::from_translation(Vec3::Y);
        pose[SEGMENTS] = extra;
        rig.apply(&skel, &mut pose, &parts);
        let wrist = pose[5].transform_point3(rig.pivot[5]);
        assert!(wrist.distance(to_hammer(link(5).pivot)) < 0.001);
        assert!(pose[SEGMENTS].abs_diff_eq(pose[5] * extra, 0.001));
    }

    #[test]
    fn sideways_bind_still_faces_the_walk_and_keeps_left_and_right_apart() {
        let mut skel = skeleton();
        let authored = Mat4::from_rotation_z(-std::f32::consts::FRAC_PI_2);
        for b in &mut skel.bones {
            b.inverse_bind *= authored.inverse();
        }
        let rig = Rig::bind(&skel).unwrap();
        let facing = Mat4::from_rotation_z(0.52);
        let parts =
            std::array::from_fn(|i| facing * Mat4::from_translation(to_hammer(link(i).center)));
        let mut pose = vec![Mat4::IDENTITY; SEGMENTS];
        rig.apply(&skel, &mut pose, &parts);
        for i in [3, 4, 5, 6, 8, 9, 10, 11, 12, 14] {
            let expected = facing.transform_point3(to_hammer(link(i).pivot));
            assert!(
                pose[i].transform_point3(rig.pivot[i]).distance(expected) < 0.001,
                "part {i}"
            );
        }
        for i in [PELVIS, CHEST, HEAD, 8, 14] {
            let forward = pose[i].transform_vector3(Vec3::NEG_Y);
            assert!(forward.distance(facing.transform_vector3(Vec3::X)) < 0.001);
        }
    }

    #[test]
    fn valve_wrist_helper_is_not_a_second_hand() {
        let mut skel = skeleton();
        let mut wrist = skel.bones[5].clone();
        wrist.name = "ValveBiped.Bip01_L_Wrist".into();
        skel.bones.push(wrist);
        for name in ["ValveBiped.Bip01_L_Shin", "ValveBiped.Bip01_L_Ankle"] {
            let mut helper = skel.bones[8].clone();
            helper.name = name.into();
            skel.bones.push(helper);
        }
        let rig = Rig::bind(&skel).unwrap();
        assert_eq!(rig.bone[5], 5);
        assert_eq!(rig.driver[SEGMENTS], Some(4));
    }

    #[test]
    fn broken_hierarchy_missing_feet_and_singular_binds_are_rejected() {
        let mut skel = skeleton();
        skel.bones[5].parent = 5;
        assert!(Rig::bind(&skel).is_none());
        skel.bones[5].parent = 4;
        skel.bones[14].inverse_bind = Mat4::ZERO;
        assert!(Rig::bind(&skel).is_none());
        skel.bones.pop();
        assert!(Rig::bind(&skel).is_none());
    }
}
