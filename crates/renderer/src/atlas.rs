use anyhow::{Result, ensure};
use bytemuck::{Pod, Zeroable};
use wgpu::{Device, Queue, TextureFormat as Format, TextureView, TextureViewDimension};
use xsource::{Material, Texture};

// Each layer is a shelf-packed atlas. Keep mip origins aligned and leave a
// texel gutter at the coarsest mip. UV wrapping happens within the rectangle.
const SIDE: u32 = 2048;
const LEVELS: u32 = 4;
const PAD: u32 = 1 << (LEVELS - 1);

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
    let (mut layer, mut x, mut y, mut row) = (0u32, 0u32, 0u32, 0u32);
    let mut jobs = Vec::new();
    for (i, t, normal) in list {
        let border = if t.width + 2 * PAD > SIDE || t.height + 2 * PAD > SIDE {
            0
        } else {
            PAD
        };
        let w = (t.width + border * 2).next_multiple_of(PAD);
        let h = (t.height + border * 2).next_multiple_of(PAD);
        ensure!(
            w <= SIDE && h <= SIDE,
            "Texture exceeds {SIDE}px. Reimport this asset."
        );
        if x + w > SIDE {
            x = 0;
            y += row;
            row = 0;
        }
        if y + h > SIDE {
            layer += 1;
            x = 0;
            y = 0;
            row = 0;
        }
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
        x += w;
        row = row.max(h);
    }
    ensure!(layer < 48, "Превышен лимит памяти атласа текстур");
    let side = if jobs.is_empty() { 8 } else { SIDE };
    let tex = make(
        dev,
        wgpu::Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: layer + 1,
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
