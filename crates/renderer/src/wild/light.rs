//! Two sun-space cascades, aligned to shadow texels to avoid crawling when
//! walking. The near layer resolves needles while the far layer spans the bank.
use super::{Device, RenderPipeline, TextureView, pipeline};
use glam::{Mat4, Vec3};
const RES: u32 = 2048;
pub(super) struct Sun {
    pub depth: [TextureView; 2],
    pub array: TextureView,
    pub foliage: [RenderPipeline; 2],
    pub terrain: [RenderPipeline; 2],
}
pub fn matrices(eye: Vec3, dir: Vec3, sun: Vec3) -> [Mat4; 2] {
    let up = if sun.z.abs() > 0.92 { Vec3::Y } else { Vec3::Z };
    let axis = glam::camera::rh::view::look_to_mat4(Vec3::ZERO, -sun, up);
    [15., 68.].map(|r| {
        let center = axis.transform_point3(eye + dir * r * 0.49);
        let texel = (r * 2.) / RES as f32;
        let anchor = (center.truncate() / texel).round() * texel;
        let cam = Mat4::from_translation((-anchor).extend(-center.z - 132.)) * axis;
        glam::camera::rh::proj::directx::orthographic(-r, r, -r, r, 0.1, 265.) * cam
    })
}
impl Sun {
    pub fn new(d: &Device, shader: &wgpu::ShaderModule) -> Self {
        let map = d.create_texture(&wgpu::TextureDescriptor {
            label: Some("Valley cascades"),
            size: wgpu::Extent3d {
                width: RES,
                height: RES,
                depth_or_array_layers: 2,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: crate::DEPTH,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        Self {
            depth: [0, 1].map(|i| {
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
            terrain: ["wild_shadow_earth0", "wild_shadow_earth1"]
                .map(|v| pipeline(d, shader, v, None, &[], true)),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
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
