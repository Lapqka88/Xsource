//! Recover the miniaturized background using the camera's BSP area.
//! Do not infer membership from distance: separate rooms can share a wall.
use crate::{Entity, Vec3};
use anyhow::Result;
use std::collections::HashSet;
use vformats::{
    Limits,
    bsp::{Bsp, Leaf, Node, Plane},
};

#[derive(Clone, Copy)]
struct View {
    origin: Vec3,
    scale: f32,
    area: i16,
}

#[derive(Default)]
pub(super) struct Sky {
    views: Vec<View>,
    faces: Vec<u16>,
    leaves: Vec<u16>,
}

fn area_at(
    mut node: i32,
    pos: Vec3,
    planes: &[Plane],
    nodes: &[Node],
    leaves: &[Leaf],
) -> Option<i16> {
    // A cycle in a malformed tree cannot trap the importer.
    for _ in 0..512 {
        if node < 0 {
            let leaf = leaves.get((!node) as usize)?;
            return (leaf.cluster >= 0 && leaf.area() > 0).then_some(leaf.area());
        }
        let n = nodes.get(node as usize)?;
        let p = planes.get(n.plane as usize)?;
        node = n.children[usize::from(pos.dot(Vec3::from_array(p.normal)) < p.dist)];
    }
    None
}

impl Sky {
    pub(super) fn load(
        map: &Bsp<'_>,
        root: i32,
        planes: &[Plane],
        limits: &Limits,
        face_count: usize,
        cameras: &[(Vec3, f32)],
        playable: &[Vec3],
    ) -> Result<Self> {
        let mut sky = Self::default();
        if cameras.is_empty() {
            return Ok(sky);
        }
        let leaves = map.leafs(limits)?;
        let nodes = map.nodes(limits)?;
        let at = |pos| area_at(root, pos, planes, &nodes, &leaves);
        let occupied: HashSet<_> = playable.iter().copied().filter_map(at).collect();
        for &(origin, scale) in cameras.iter().take(64) {
            let Some(area) = at(origin) else { continue };
            if occupied.contains(&area) || sky.views.iter().any(|v| v.area == area) {
                continue;
            }
            sky.views.push(View {
                origin,
                scale,
                area,
            });
        }
        if sky.views.is_empty() {
            return Ok(sky);
        }
        let indices = map.leaf_faces(limits)?;
        sky.faces = vec![0; face_count];
        sky.leaves = vec![0; leaves.len()];
        let mut shared = vec![false; face_count];
        let mut work = 0usize;
        for (i, leaf) in leaves.iter().enumerate() {
            if leaf.cluster < 0 {
                continue;
            }
            let layer = sky
                .views
                .iter()
                .position(|v| v.area == leaf.area())
                .map_or(0, |id| id as u16 + 1);
            sky.leaves[i] = layer;
            let start = usize::from(leaf.first_leaf_face);
            let end = start + usize::from(leaf.leaf_face_count);
            let Some(faces) = indices.get(start..end) else {
                continue;
            };
            work += faces.len();
            anyhow::ensure!(
                work <= indices.len().saturating_mul(4),
                "Слишком много ссылок на грани неба"
            );
            for &id in faces {
                let k = usize::from(id);
                if let Some(face) = sky.faces.get_mut(k) {
                    if layer == 0 || (*face != 0 && *face != layer) {
                        shared[k] = true;
                    }
                    *face = if shared[k] { 0 } else { layer };
                }
            }
        }
        Ok(sky)
    }
    pub(super) fn face(&self, id: usize) -> u16 {
        self.faces.get(id).copied().unwrap_or(0)
    }
    pub(super) fn prop(&self, leaves: &[u16]) -> u16 {
        if leaves.len() > 1024 {
            return 0;
        }
        let Some(&first) = leaves.first() else {
            return 0;
        };
        let Some(&layer) = self.leaves.get(usize::from(first)) else {
            return 0;
        };
        if layer != 0
            && leaves
                .iter()
                .all(|&idx| self.leaves.get(usize::from(idx)) == Some(&layer))
        {
            layer
        } else {
            0
        }
    }
    pub(super) fn project(&self, layer: u16, entity: &mut Entity) {
        let Some(view) = self.views.get(usize::from(layer).wrapping_sub(1)) else {
            return;
        };
        entity.pos = (entity.pos - view.origin) * view.scale;
        entity.scale *= view.scale;
        entity.solid = false;
        entity
            .properties
            .push(("xsource_skybox".into(), "1".into()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn background_props_need_unambiguous_leaf_ownership() {
        let sky = Sky {
            views: vec![View {
                origin: Vec3::splat(64.),
                scale: 16.,
                area: 2,
            }],
            faces: vec![1, 0],
            leaves: vec![0, 1, 1],
        };
        assert_eq!(sky.prop(&[1, 2]), 1);
        assert_eq!(sky.prop(&[0, 1]), 0);
        assert_eq!(sky.prop(&[1, 8]), 0);
        assert_eq!(sky.face(2), 0);
        let mut prop = Entity::block("Test", Vec3::new(65., 64., 63.), Vec3::splat(2.), 0);
        sky.project(1, &mut prop);
        assert_eq!(prop.pos, Vec3::new(16., 0., -16.));
        assert_eq!(prop.scale, Vec3::splat(32.));
        assert!(prop.is_background() && !prop.solid);
        let mut scene = crate::Scene::empty_level();
        scene.entities.clear();
        scene.entities.push(prop);
        assert!(scene.pick(Vec3::new(-128., 0., -16.), Vec3::X).is_none());
    }
}
