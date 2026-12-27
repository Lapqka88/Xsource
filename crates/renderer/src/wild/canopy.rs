//! Mip reduction shared by distant tree views and leaf clusters.
use wgpu::{Device, Queue, TextureView};

pub(super) const N: usize = 256;
pub(super) fn atlas(
    d: &Device,
    q: &Queue,
    label: &str,
    count: u32,
    paint: impl Fn(u32) -> Vec<[u8; 4]>,
) -> TextureView {
    let t = d.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: N as u32,
            height: N as u32,
            depth_or_array_layers: count,
        },
        mip_level_count: 9,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        view_formats: &[],
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
    });
    for id in 0..count {
        let mut src = paint(id);
        for mip in 0..9 {
            let n = N >> mip;
            q.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &t,
                    mip_level: mip,
                    origin: wgpu::Origin3d { x: 0, y: 0, z: id },
                    aspect: wgpu::TextureAspect::All,
                },
                bytemuck::cast_slice(&src),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * n as u32),
                    rows_per_image: None,
                },
                wgpu::Extent3d {
                    width: n as u32,
                    height: n as u32,
                    depth_or_array_layers: 1,
                },
            );
            if n == 1 {
                break;
            }
            for y in 0..n / 2 {
                for x in 0..n / 2 {
                    let j = 2 * y * n + 2 * x;
                    let b = [src[j], src[j + 1], src[j + n], src[j + n + 1]];
                    let a = b.iter().map(|p| p[3] as u32).sum::<u32>();
                    let mut v: [u8; 4] = std::array::from_fn(|i| {
                        (b.iter().map(|p| p[i] as u32 * p[3] as u32).sum::<u32>() / a.max(1)) as u8
                    });
                    v[3] = (a / 4) as u8;
                    src[y * n / 2 + x] = v;
                }
            }
            src.truncate(n * n / 4);
        }
    }
    t.create_view(&Default::default())
}
