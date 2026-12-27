//! Foliage and twig silhouettes for distant stands. The near field is
//! independent of the atlas. Alpha-weighted reduction keeps small branches.
use wgpu::{Device, Queue, TextureView};
use xsource::{
    Vec2,
    wild::{hash, unit},
};

const N: usize = 256;
const COUNT: u32 = 16;
struct Crown {
    pixels: Vec<[u8; 4]>,
    state: u32,
}
impl Crown {
    fn r(&mut self) -> f32 {
        self.state = self.state.wrapping_mul(1664525).wrapping_add(1013904223);
        unit(self.state)
    }
    fn dab(&mut self, p: Vec2, r: f32, h: f32, c: [u8; 4]) {
        for y in (p.y - h).max(0.) as usize..=((p.y + h) as usize).min(N - 1) {
            let t = 1. - ((p.y - y as f32) / h).powi(2);
            if t <= 0. {
                continue;
            }
            let w = t.sqrt() * r;
            for x in (p.x - w).max(0.) as usize..=((p.x + w) as usize).min(N - 1) {
                self.pixels[y * N + x] = c;
            }
        }
    }
    fn branch(&mut self, p: Vec2, q: Vec2, r: f32) {
        let n = (q - p).length().ceil().max(1.);
        for i in 0..=n as usize {
            let f = i as f32 / n;
            self.dab(p.lerp(q, f), r * (1. - f * 0.68), 1.2, [65, 25, 0, 255]);
        }
    }
    fn tuft(&mut self, p: Vec2, x: f32, y: f32, light: f32) {
        let l = light * (0.62 + 0.38 * self.r());
        for _ in 0..44 {
            let d = Vec2::from_angle(self.r() * 6.2831855) * self.r().sqrt();
            let c = (l * (0.86 + 0.37 * self.r() - 0.29 * d.y - 0.18 * d.length_squared()))
                .clamp(0.06, 1.);
            let v = self.r();
            let r = 0.25 + self.r() * 1.8;
            self.dab(
                p + d * Vec2::new(x, y),
                r,
                r * 0.9,
                [(c * 255.) as u8, (v * 140. + 92.) as u8, 255, 255],
            );
        }
    }
    fn grow(&mut self, id: u32) {
        let pine = id / 4 >= 2;
        let birch = id / 4 == 1;
        let tilt = (self.r() - 0.5) * 22.;
        let root = Vec2::new(128., 255.);
        let top = Vec2::new(128. + tilt, 9.);
        let base = if pine {
            0.12 + self.r() * 0.22
        } else {
            0.20 + self.r() * 0.17
        };
        self.branch(root, top, if birch { 2.1 } else { 3.4 });
        let arms = if pine { 165 } else { 99 };
        for i in 0..arms {
            let f = (i as f32 + self.r()) / arms as f32;
            let height = base + (0.974 - base) * f;
            let p = root.lerp(top, height);
            let d = if i % 2 == 0 { 1. } else { -1. };
            let spread = if pine {
                (1. - f).powf(0.80)
            } else {
                (1. - (f * 1.95 - 0.82).powi(2)).max(0.).sqrt()
            };
            let reach = d * spread * (32. + 69. * self.r().sqrt());
            let dy = if pine {
                reach.abs() * (0.24 * self.r() - 0.10)
            } else {
                -reach.abs() * (0.30 + 0.32 * self.r())
            };
            let q = (p + Vec2::new(reach, dy)).max(Vec2::splat(18.));
            if f < 0.7 {
                self.branch(p, q, 0.84 + 0.65 * (1. - f));
            }
            let l = 0.49 + f * 0.38 + 0.33 * self.r();
            let k = if pine { 8 } else { 15 };
            for _ in 0..k {
                let b = self.r();
                let offset = (self.r() - 0.5) * if pine { 17. } else { 36. };
                let center = p.lerp(q, b.sqrt()) + Vec2::new(offset * 0.68, offset);
                let r = if pine {
                    3.7 + self.r() * 5.
                } else {
                    6.5 + self.r() * 7.
                };
                self.tuft(center, r, if pine { r * 0.74 } else { r * 0.92 }, l);
            }
        }
    }
}

pub(super) fn texture(d: &Device, q: &Queue) -> TextureView {
    let t = d.create_texture(&wgpu::TextureDescriptor {
        label: Some("Distant crowns"),
        size: wgpu::Extent3d {
            width: N as u32,
            height: N as u32,
            depth_or_array_layers: COUNT,
        },
        mip_level_count: 9,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        view_formats: &[],
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
    });
    for id in 0..COUNT {
        let mut crown = Crown {
            pixels: vec![[0; 4]; N * N],
            state: hash(71, id as i32, 11),
        };
        crown.grow(id);
        let mut src = crown.pixels;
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
