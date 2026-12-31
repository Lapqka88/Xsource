use anyhow::{Result, ensure};
use bytemuck::{Pod, Zeroable};
use wgpu::{Device, Queue, TextureFormat as Format, TextureView, TextureViewDimension};
use xsource::{Material, Texture};

// Each layer is a shelf-packed atlas. Keep mip origins aligned and leave a
// texel gutter at the coarsest mip. UV wrapping happens within the rectangle.
const MAX_IMAGE: u32 = 2048;
const LEVELS: u32 = 4;
const PAD: u32 = 1 << (LEVELS - 1);
const MAX_LAYERS: u32 = 48;
const MAX_TEXELS: u64 = MAX_IMAGE as u64 * MAX_IMAGE as u64 * MAX_LAYERS as u64;

#[derive(Default)]
struct Shelf {
    layer: u32,
    x: u32,
    y: u32,
    row: u32,
}

impl Shelf {
    // The same placement code plans the allocation and assigns the final UVs.
    fn place(&mut self, side: u32, [width, height]: [u32; 2]) -> [u32; 4] {
        let border = if width.max(height) + 2 * PAD <= side {
            PAD
        } else {
            0
        };
        let w = (width + 2 * border).next_multiple_of(PAD);
        let h = (height + 2 * border).next_multiple_of(PAD);
        if self.x + w > side {
            self.x = 0;
            self.y += self.row;
            self.row = 0;
        }
        if self.y + h > side {
            self.layer += 1;
            self.x = 0;
            self.y = 0;
            self.row = 0;
        }
        let placement = [self.layer, self.x, self.y, border];
        self.x += w;
        self.row = self.row.max(h);
        placement
    }
}

fn layout(sizes: &[[u32; 2]], max_side: u32, max_layers: u32) -> Result<(u32, u32)> {
    ensure!(
        sizes.iter().flatten().all(|v| (1..=MAX_IMAGE).contains(v)),
        "Размер текстуры материала вне диапазона 1–{MAX_IMAGE} пикселей"
    );
    let largest = sizes.iter().flatten().copied().max().unwrap_or(0);
    ensure!(
        largest <= max_side,
        "Размер текстуры превышает возможности адаптера"
    );
    // A 2048² layer only fits 3×3 padded 512² images. Try the exact shelf
    // widths for powers of two plus their gutters (4×528, 8×272, etc.).
    // Prefer gutters even on the largest textures when the device allows it.
    let preferred = if sizes.is_empty() {
        PAD
    } else {
        (largest + 2 * PAD).min(max_side).next_multiple_of(PAD)
    };
    let candidates = [preferred, MAX_IMAGE].into_iter().chain(
        [1, 2, 4, 8, 16, 32]
            .into_iter()
            .map(|n| MAX_IMAGE + 2 * n * PAD),
    );
    let mut best = None;
    for side in candidates.filter(|&s| (largest..=max_side).contains(&s)) {
        let mut shelf = Shelf::default();
        let budget = (MAX_TEXELS / u64::from(side).pow(2)) as u32;
        let limit = max_layers.min(MAX_LAYERS).min(budget);
        for &size in sizes {
            shelf.place(side, size);
            if shelf.layer >= limit {
                break;
            }
        }
        let layers = shelf.layer + 1;
        let cost = u64::from(side).pow(2) * u64::from(layers);
        // Keep the legacy no-gutter 2048 layout as a last resort for scenes
        // that already used the whole allocation before adaptive packing.
        let score = (side < preferred, cost, layers, side);
        if layers <= limit && best.is_none_or(|current| score < current) {
            best = Some(score);
        }
    }
    best.map(|(_, _, layers, side)| (side, layers))
        .ok_or_else(|| {
            anyhow::anyhow!(
                "Превышен лимит памяти атласа текстур ({} изображений)",
                sizes.len()
            )
        })
}

#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
pub struct Surface {
    color_emission: [f32; 4],
    physical: [f32; 4],
    rect: [f32; 4],
    flags: [u32; 4],
    normal_rect: [f32; 4],
    detail: [u32; 4],
}
impl Surface {
    pub(crate) fn compressed(&mut self, layer: u32, x: u32, y: u32, side: u32) {
        self.rect = [x as f32, y as f32, side as f32, side as f32];
        self.normal_rect = self.rect;
        self.flags[2] = layer;
        self.flags[3] = 2;
        self.detail[0] = layer + 1;
    }
    pub fn update(&mut self, mat: &Material) {
        self.color_emission = mat.color.extend(mat.emission).to_array();
        self.physical = [
            mat.roughness,
            mat.metal,
            mat.detail.alpha_reference.unwrap_or(0.46),
            mat.detail.opacity.unwrap_or(1.),
        ];
        self.flags[0] = mat.style;
        self.flags[1] = mat.alpha_test as u32;
        self.detail[1] = mat.detail.translucent as u32;
        self.detail[2] = mat.detail.unlit as u32;
        self.detail[3] = mat.detail.env_mask_alpha as u32;
    }
}
pub const SKY_SIDE: u32 = 1024;

/// Keep one array across map changes. Rects in the frame uniform tell the
/// shader how much of each layer is populated, including non-square VTFs.
pub fn sky_array(dev: &Device) -> wgpu::Texture {
    make(
        dev,
        wgpu::Extent3d {
            width: SKY_SIDE,
            height: SKY_SIDE,
            depth_or_array_layers: 6,
        },
        Format::Rgba8UnormSrgb,
        1,
    )
}
pub fn upload_sky(q: &Queue, sky: &wgpu::Texture, scene: &xsource::Scene) -> Result<[[f32; 4]; 6]> {
    let mut rects = [[0.; 4]; 6];
    if let Some(faces) = &scene.environment.skybox {
        for (i, t) in faces.iter().enumerate() {
            ensure!(
                t.width <= SKY_SIDE && t.height <= SKY_SIDE,
                "Skybox face exceeds {SKY_SIDE}px"
            );
            let mut dest = sky.as_image_copy();
            dest.origin.z = i as u32;
            q.write_texture(
                dest,
                &t.pixels,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(t.width * 4),
                    rows_per_image: None,
                },
                wgpu::Extent3d {
                    width: t.width,
                    height: t.height,
                    depth_or_array_layers: 1,
                },
            );
            rects[i] = [t.width as f32, t.height as f32, 0., 0.];
        }
    }
    Ok(rects)
}
fn make(
    dev: &Device,
    extent: wgpu::Extent3d,
    format: Format,
    mip_level_count: u32,
) -> wgpu::Texture {
    dev.create_texture(&wgpu::TextureDescriptor {
        label: Some("Content atlas"),
        size: extent,
        mip_level_count,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
        // A single allocation has sRGB and linear views. Filtering a vector
        // must happen in linear space, never after an sRGB transfer curve.
        view_formats: if format == Format::Rgba8UnormSrgb {
            &[Format::Rgba8Unorm]
        } else {
            &[]
        },
    })
}
pub fn lightmap(dev: &Device, q: &Queue, t: Option<&Texture>) -> TextureView {
    let fallback = Texture {
        width: 1,
        height: 1,
        pixels: vec![128; 4],
    };
    let t = t.unwrap_or(&fallback);
    let extent = wgpu::Extent3d {
        width: t.width,
        height: t.height,
        depth_or_array_layers: 1,
    };
    let tex = make(dev, extent, Format::Rgba8Unorm, 1);
    q.write_texture(
        tex.as_image_copy(),
        &t.pixels,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4 * t.width),
            rows_per_image: None,
        },
        extent,
    );
    tex.create_view(&Default::default())
}
pub fn pack(
    dev: &Device,
    q: &Queue,
    mats: &[Material],
) -> Result<(TextureView, TextureView, Vec<Surface>)> {
    let mut records = vec![Surface::default(); mats.len()];
    let mut list = Vec::new();
    for (i, m) in mats.iter().enumerate() {
        records[i].update(m);
        if let Some(t) = &m.texture {
            list.push((i, t, false));
        }
        if let Some(t) = &m.detail.normal {
            list.push((i, t, true));
        }
    }
    list.sort_by_key(|(_, t, _)| std::cmp::Reverse((t.height, t.width)));
    let sizes: Vec<_> = list.iter().map(|(_, t, _)| [t.width, t.height]).collect();
    let limits = dev.limits();
    let (side, layers) = layout(
        &sizes,
        limits.max_texture_dimension_2d,
        limits.max_texture_array_layers,
    )?;
    let mut shelf = Shelf::default();
    let mut jobs = Vec::new();
    for ((i, t, normal), size) in list.into_iter().zip(sizes) {
        let [layer, x, y, border] = shelf.place(side, size);
        let rect = [
            (x + border) as f32,
            (y + border) as f32,
            t.width as f32,
            t.height as f32,
        ];
        if normal {
            records[i].normal_rect = rect;
            records[i].detail[0] = layer + 1;
        } else {
            records[i].rect = rect;
            records[i].flags[2] = layer;
            records[i].flags[3] = 1;
        }
        jobs.push((t, layer, x, y, border));
    }
    debug_assert_eq!(shelf.layer + 1, layers);
    let tex = make(
        dev,
        wgpu::Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: layers,
        },
        Format::Rgba8UnormSrgb,
        LEVELS,
    );
    let mut buf = Vec::new();
    for (t, layer, x, y, pad) in jobs {
        let mut pixels = t.pixels.clone();
        let (mut w, mut h) = (t.width, t.height);
        for mip in 0..LEVELS {
            let p = pad >> mip;
            let (ww, hh) = (w + 2 * p, h + 2 * p);
            buf.resize((ww * hh * 4) as usize, 0u8);
            for j in 0..hh {
                let src = ((j + h * PAD - p) % h * w * 4) as usize;
                let dst = (j * ww * 4) as usize;
                let start = dst + (4 * p) as usize;
                buf[start..start + (4 * w) as usize]
                    .copy_from_slice(&pixels[src..src + (4 * w) as usize]);
                for a in 0..p {
                    for (u, v) in [(a, (w * PAD - p + a) % w), (w + p + a, a % w)] {
                        let off = dst + u as usize * 4;
                        let s = src + v as usize * 4;
                        buf[off..off + 4].copy_from_slice(&pixels[s..s + 4]);
                    }
                }
            }
            q.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &tex,
                    mip_level: mip,
                    origin: wgpu::Origin3d {
                        x: x >> mip,
                        y: y >> mip,
                        z: layer,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                &buf,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(ww * 4),
                    rows_per_image: None,
                },
                wgpu::Extent3d {
                    width: ww,
                    height: hh,
                    depth_or_array_layers: 1,
                },
            );
            if mip == LEVELS - 1 {
                break;
            }
            let nw = (w / 2).max(1);
            let nh = (h / 2).max(1);
            for j in 0..nh {
                for i in 0..nw {
                    let a = ((j * 2 * w + i * 2) * 4) as usize;
                    let b = a + if w > 1 { 4 } else { 0 };
                    let stride = if h > 1 { (w * 4) as usize } else { 0 };
                    for c in 0..4 {
                        let sum = pixels[a + c] as u32
                            + pixels[b + c] as u32
                            + pixels[a + stride + c] as u32
                            + pixels[b + stride + c] as u32;
                        pixels[((j * nw + i) * 4) as usize + c] = (sum / 4) as u8;
                    }
                }
            }
            w = nw;
            h = nh;
        }
    }
    Ok((
        tex.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(TextureViewDimension::D2Array),
            ..Default::default()
        }),
        tex.create_view(&wgpu::TextureViewDescriptor {
            label: Some("Linear normal vectors"),
            dimension: Some(TextureViewDimension::D2Array),
            format: Some(Format::Rgba8Unorm),
            ..Default::default()
        }),
        records,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn padded_power_of_two_textures_stay_within_the_existing_budget() {
        let sizes = [[512, 512]; 448];
        // The old fixed 2048 grid needed 50 layers for these 448 textures.
        assert!(layout(&sizes, 2048, 256).is_err());
        let (side, layers) = layout(&sizes, 8192, 256).unwrap();
        assert_eq!((side, layers), (2112, 28));
        assert!(u64::from(side).pow(2) * u64::from(layers) <= MAX_TEXELS);
    }

    #[test]
    fn each_mip_keeps_its_gutter_and_has_no_overlapping_writes() {
        let sizes = [
            [2048, 1024],
            [800, 1019],
            [143, 512],
            [512, 511],
            [701, 129],
            [19, 32],
            [8, 8],
            [1, 1],
        ]
        .repeat(5);
        let (side, layers) = layout(&sizes, 8192, 256).unwrap();
        let mut shelf = Shelf::default();
        let mut placed = Vec::new();
        for [w, h] in sizes {
            let [layer, x, y, pad] = shelf.place(side, [w, h]);
            assert!(layer < layers);
            assert_eq!([x % PAD, y % PAD, pad], [0, 0, PAD]);
            for level in 0..LEVELS {
                let (a, b) = (x >> level, y >> level);
                let r = a + (w >> level).max(1) + 2 * (pad >> level);
                let s = b + (h >> level).max(1) + 2 * (pad >> level);
                assert!(r <= (side >> level) && s <= (side >> level));
                for &(z, mip, left, top, right, bottom) in &placed {
                    if layer == z && level == mip {
                        assert!(r <= left || s <= top || a >= right || b >= bottom);
                    }
                }
                placed.push((layer, level, a, b, r, s));
            }
        }
        assert_eq!(shelf.layer + 1, layers);
    }

    #[test]
    fn empty_small_and_out_of_budget_atlases_are_bounded() {
        assert_eq!(layout(&[], 2048, 1).unwrap(), (8, 1));
        assert_eq!(layout(&[[64, 32]], 2048, 1).unwrap(), (80, 1));
        assert_eq!(layout(&[[2048, 2048]], 2048, 1).unwrap(), (2048, 1));
        assert_eq!(layout(&[[2048, 2048]; 48], 8192, 256).unwrap(), (2048, 48));
        assert!(layout(&[[2048, 2048]; 2], 8192, 1).is_err());
        assert!(layout(&[[2048, 2048]; 49], 8192, 256).is_err());
        assert!(layout(&[[0, 1]], 2048, 1).is_err());
        assert!(layout(&[[u32::MAX, 1]], 8192, 256).is_err());
    }
}
