//! Periodic noise for the cloud layer. Coordinates are advected in metres
//! in the shader. None of the lighting or weather is baked in this volume.
use glam::{IVec3, Vec3};
use wgpu::{Device, Queue, TextureView};
use xsource::wild::{hash, unit};

const SIDE: usize = 96;

// Periodic lattice values and a nearest-droplet distance. The cell ID used
// by the hash wraps, but the offset from its local centre stays continuous.
fn value(p: Vec3, n: i32, seed: u32) -> f32 {
    let v = p * n as f32;
    let a = v.floor().as_ivec3();
    let t = v - a.as_vec3();
    let q = t * t * (Vec3::splat(3.) - 2. * t);
    let at = |x: i32, y: i32, z: i32| {
        let slot = (a.y + y).rem_euclid(n) + (a.z + z).rem_euclid(n) * n;
        unit(hash(seed, (a.x + x).rem_euclid(n), slot))
    };
    let row = |y, z| at(0, y, z) * (1. - q.x) + at(1, y, z) * q.x;
    let plane = |z| row(0, z) * (1. - q.y) + row(1, z) * q.y;
    plane(0) * (1. - q.z) + plane(1) * q.z
}
fn billow(p: Vec3, n: i32) -> f32 {
    let cell = p * n as f32;
    let grid = cell.floor().as_ivec3();
    let delta = cell - grid.as_vec3();
    let mut best = 1.6f32;
    for z in -1..=1 {
        for y in -1..=1 {
            for x in -1..=1 {
                let d = IVec3::new(x, y, z);
                let a = grid + d;
                let id = hash(
                    4915,
                    a.x.rem_euclid(n),
                    a.y.rem_euclid(n) + n * a.z.rem_euclid(n),
                );
                let shift = Vec3::new(
                    (id & 1023) as f32,
                    ((id >> 10) & 1023) as f32,
                    ((id >> 20) & 1023) as f32,
                ) * (0.84 / 1024.)
                    + Vec3::splat(0.08);
                let r = (d.as_vec3() + shift - delta).length_squared();
                best = best.min(r);
            }
        }
    }
    (1. - best.sqrt()).max(0.)
}
fn noise(p: Vec3) -> [u8; 4] {
    let swell = value(p, 8, 19401);
    let roll = value(p, 17, 2789);
    let grain = value(p, 34, 6925);
    let body = swell * 0.636 + roll * 0.253 + grain * 0.111;
    let fold = billow(p, 11);
    [body, fold, roll, grain].map(|x| (255. * x).round() as u8)
}
pub(super) fn texture(device: &Device, queue: &Queue) -> TextureView {
    let side = SIDE as u32;
    let size = wgpu::Extent3d {
        width: side,
        height: side,
        depth_or_array_layers: side,
    };
    let t = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Wind-advected billows"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D3,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let mut pixels = vec![[0u8; 4]; SIDE.pow(3)];
    let slab = SIDE.pow(2);
    let threads = std::thread::available_parallelism()
        .map_or(1, |a| a.get())
        .min(8);
    let chunk = SIDE.div_ceil(threads) * slab;
    std::thread::scope(|s| {
        for (i, slice) in pixels.chunks_mut(chunk).enumerate() {
            s.spawn(move || {
                for (j, pixel) in slice.iter_mut().enumerate() {
                    let k = i * chunk + j;
                    let p = Vec3::new(
                        (k % SIDE) as f32,
                        (k / SIDE % SIDE) as f32,
                        (k / slab) as f32,
                    );
                    *pixel = noise((p + Vec3::splat(0.5)) / SIDE as f32);
                }
            });
        }
    });
    queue.write_texture(
        t.as_image_copy(),
        bytemuck::cast_slice(&pixels),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(side * 4),
            rows_per_image: Some(side),
        },
        size,
    );
    t.create_view(&Default::default())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cloud_layer_repeats_continuously_in_three_dimensions() {
        let p = Vec3::new(0.25, 0.4375, 0.875);
        for v in [Vec3::X, Vec3::Y, Vec3::Z] {
            assert_eq!(noise(p), noise(p - v));
            assert_eq!(noise(p), noise(p + v));
        }
    }
}
