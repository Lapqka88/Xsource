//! Stable sun cascades. Two layers use deforming meshes, followed by two
//! layers that project the same canopy from the direction of the sun.
use super::{Device, Item, RenderPipeline, TextureView, pipeline};
use glam::{Mat4, Vec3};
const RES: u32 = 2048;
const EXTENT: [(f32, f32); 4] = [(15., 132.), (68., 132.), (302., 650.), (1110., 2110.)];
pub(super) struct Sun {
    pub depth: [TextureView; 4],
    pub array: TextureView,
    pub foliage: [RenderPipeline; 2],
    pub terrain: [RenderPipeline; 4],
    pub canopy: [RenderPipeline; 2],
}
pub fn matrices(eye: Vec3, dir: Vec3, sun: Vec3) -> [Mat4; 4] {
    let up = if sun.z.abs() > 0.92 { Vec3::Y } else { Vec3::Z };
    let axis = glam::camera::rh::view::look_to_mat4(Vec3::ZERO, -sun, up);
    EXTENT.map(|(r, half)| {
        let center = axis.transform_point3(eye + dir * r * 0.49);
        let texel = (r * 2.) / RES as f32;
        let anchor = (center.truncate() / texel).round() * texel;
        let cam = Mat4::from_translation((-anchor).extend(-center.z - half)) * axis;
        glam::camera::rh::proj::directx::orthographic(-r, r, -r, r, 0.1, half * 2. + 1.) * cam
    })
}
impl Sun {
    pub fn new(d: &Device, shader: &wgpu::ShaderModule) -> Self {
        let map = d.create_texture(&wgpu::TextureDescriptor {
            label: Some("Valley cascades"),
            size: wgpu::Extent3d {
                width: RES,
                height: RES,
                depth_or_array_layers: 4,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: crate::DEPTH,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        Self {
            depth: [0, 1, 2, 3].map(|i| {
                map.create_view(&wgpu::TextureViewDescriptor {
                    base_array_layer: i,
                    array_layer_count: Some(1),
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    ..Default::default()
                })
            }),
            array: map.create_view(&Default::default()),
            foliage: ["wild_shadow_near", "wild_shadow_far"]
                .map(|v| pipeline(d, shader, v, Some("shadow_alpha"), &[], true)),
            canopy: ["wild_shadow_woodland_shadow", "wild_shadow_mountain_shadow"]
                .map(|v| pipeline(d, shader, v, Some("crown_mask"), &[], true)),
            terrain: [
                "wild_shadow_earth0",
                "wild_shadow_earth1",
                "wild_shadow_woodland_earth",
                "wild_shadow_mountain_earth",
            ]
            .map(|v| pipeline(d, shader, v, None, &[], true)),
        }
    }
}
// Store each tree only once even if two shadow passes and the camera
// all need to draw it. These consecutive subranges overlap.
#[derive(Default)]
pub(super) struct Casters {
    trees: [Vec<Item>; 5],
    land: [Vec<Item>; 2],
}
pub(super) struct Layers {
    pub terrain: [std::ops::Range<u32>; 2],
    pub shadow: [std::ops::Range<u32>; 2],
    pub visible: std::ops::Range<u32>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Tier {
    Inner,
    Outer,
    Beyond,
}
impl Tier {
    pub fn from_bounds(matrices: &[Mat4; 4], center: Vec3, radius: f32) -> Self {
        for k in 2..4 {
            let (width, half) = EXTENT[k];
            let p = matrices[k].transform_point3(center);
            if p.truncate().abs().max_element() < 1. + radius / width
                && (p.z - 0.5).abs() < 0.5 + 0.5 * radius / half
            {
                return if k == 2 { Self::Inner } else { Self::Outer };
            }
        }
        Self::Beyond
    }
}
impl Casters {
    pub fn ground(&mut self, tier: Tier, mut item: Item) {
        let k = match tier {
            Tier::Inner => 0,
            Tier::Outer => 1,
            Tier::Beyond => return,
        };
        item.pos[2] = if k == 0 { 16. } else { 4. };
        self.land[k].push(item);
    }
    pub fn crown(&mut self, tier: Tier, visible: bool, item: Item) {
        let i = match (tier, visible) {
            (Tier::Outer, false) => 0,
            (Tier::Inner, false) => 1,
            (Tier::Inner, true) => 2,
            (Tier::Outer, true) => 3,
            (Tier::Beyond, true) => 4,
            (Tier::Beyond, false) => return,
        };
        self.trees[i].push(item);
    }
    pub fn finish(self, data: &mut Vec<Item>) -> Layers {
        let mut add = |v| {
            let base = data.len() as u32;
            data.extend(v);
            base..data.len() as u32
        };
        let terrain = self.land.map(&mut add);
        let [a, b, c, d, e] = self.trees.map(add);
        Layers {
            terrain,
            shadow: [b.start..c.end, a.start..d.end],
            visible: c.start..e.end,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shadow_only_instances_survive_camera_culling_without_duplication() {
        let mut sets = Casters::default();
        for tier in [Tier::Inner, Tier::Outer, Tier::Beyond] {
            for visible in [true, false] {
                sets.crown(
                    tier,
                    visible,
                    Item {
                        pos: [0.; 4],
                        shape: [0.; 4],
                    },
                );
            }
        }
        let mut data = Vec::new();
        let layers = sets.finish(&mut data);
        assert_eq!(layers.visible.len(), 3);
        assert_eq!(layers.shadow[0].len(), 2);
        assert_eq!(layers.shadow[1].len(), 4);
        assert_eq!(data.len(), 5);
    }
    #[test]
    fn cascade_near_plane_faces_the_sun() {
        for sun in [Vec3::Z, Vec3::new(0.6, -0.8, 0.12).normalize()] {
            let eye = Vec3::new(114., -642., 57.);
            for m in matrices(eye, Vec3::X, sun) {
                let a = m.transform_point3(eye);
                let b = m.transform_point3(eye + sun);
                assert!(a.x.abs() < 1. && a.y.abs() < 1. && a.z > 0. && a.z < 1.);
                assert!(b.z < a.z);
                assert!(a.truncate().distance(b.truncate()) < 1e-4);
            }
        }
    }
}
