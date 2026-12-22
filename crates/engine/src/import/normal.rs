//! Convert Source's normal and self-shadowed bump data to linear tangent
//! vectors. The alpha channel remains a material mask, never gamma-corrected.
use super::assets::decode_texture;
use crate::{Texture, Vec3};
use anyhow::{Context, Result, ensure};
use vformats::{
    Limits,
    vtf::{self, VtfFormat},
};

const SSBUMP: u32 = 0x0800_0000;

fn encode(n: Vec3) -> [u8; 3] {
    n.try_normalize()
        .unwrap_or(Vec3::Z)
        .to_array()
        .map(|x| ((x * 0.5 + 0.5) * 255.).round() as u8)
}

fn normalize(pixels: &mut [u8], signed: bool, ssbump: bool) {
    for rgba in pixels.as_chunks_mut::<4>().0 {
        let [r, g, b, _] = *rgba;
        let n = if ssbump {
            // The three channels store visibility along Source's orthogonal
            // bump-light basis, not XYZ components of a unit normal.
            let [a, b, c] = [r, g, b].map(|v| v as f32);
            Vec3::new(
                0.4082483 * (2. * a - b - c),
                0.70710677 * (b - c),
                0.57735026 * (a + b + c),
            )
        } else if signed {
            let x = ((r as i8) as f32 / 127.).max(-1.);
            let y = ((g as i8) as f32 / 127.).max(-1.);
            Vec3::new(x, y, (1. - x * x - y * y).max(0.).sqrt())
        } else {
            let v = Vec3::new(r as f32, g as f32, b as f32) / 127.5 - Vec3::ONE;
            Vec3::new(v.x, v.y, v.z.max(0.))
        };
        rgba[..3].copy_from_slice(&encode(n));
    }
}

fn bc4(data: &[u8]) -> [u8; 16] {
    let a = data[0] as u16;
    let b = data[1] as u16;
    let mut table = [data[0], data[1], 0, 0, 0, 0, 0, 255];
    let d = if a > b { 7u16 } else { 5 };
    for i in 1..d {
        table[1 + i as usize] = (((d - i) * a + i * b + d / 2) / d) as u8;
    }
    let mut bits = 0u64;
    for (i, &v) in data[2..8].iter().enumerate() {
        bits |= (v as u64) << (i * 8);
    }
    std::array::from_fn(|i| table[((bits >> (i * 3)) & 7) as usize])
}

fn bc5(raw: &mut [u8], limit: u32) -> Result<Texture> {
    // BC3 and BC5 both use contiguous 16-byte 4x4 blocks. Use the library's
    // resource table and face/mip validation with the same storage size.
    // This is an in-memory copy of a normal texture, never the original file.
    raw.get_mut(52..56)
        .context("Нет формата VTF")?
        .copy_from_slice(&15i32.to_le_bytes());
    let file = vtf::parse(raw, &Limits::default())?;
    let chain = file.raw_bc(0, 0).context("Нет блоков BC5")?;
    let mip = chain
        .mips
        .iter()
        .rev()
        .find(|m| m.width.max(m.height) <= limit)
        .or_else(|| chain.mips.first())
        .context("Нет уровней BC5")?;
    let (w, h) = (mip.width as usize, mip.height as usize);
    ensure!(
        w > 0
            && h > 0
            && w <= 4096
            && h <= 4096
            && w.div_ceil(4) * h.div_ceil(4) * 16 == mip.data.len(),
        "Некорректные блоки BC5"
    );
    let mut pixels = vec![0; w * h * 4];
    for (i, block) in mip.data.as_chunks::<16>().0.iter().enumerate() {
        let (x, y) = (4 * (i % w.div_ceil(4)), 4 * (i / w.div_ceil(4)));
        let red = bc4(&block[..8]);
        let green = bc4(&block[8..]);
        for j in 0..16 {
            let (u, v) = (x + j % 4, y + j / 4);
            if u >= w || v >= h {
                continue;
            }
            let (nx, ny) = (red[j] as f32 / 127.5 - 1., green[j] as f32 / 127.5 - 1.);
            let norm = encode(Vec3::new(nx, ny, (1. - nx * nx - ny * ny).max(0.).sqrt()));
            let off = 4 * (v * w + u);
            pixels[off..off + 3].copy_from_slice(&norm);
            pixels[off + 3] = 255;
        }
    }
    if w.max(h) > limit as usize {
        let img = image::RgbaImage::from_raw(w as u32, h as u32, pixels).context("Размер BC5")?;
        let resized = image::DynamicImage::ImageRgba8(img)
            .thumbnail(limit, limit)
            .to_rgba8();
        let (width, height) = resized.dimensions();
        let mut pixels = resized.into_raw();
        normalize(&mut pixels, false, false);
        Ok(Texture {
            width,
            height,
            pixels,
        })
    } else {
        Ok(Texture {
            width: w as u32,
            height: h as u32,
            pixels,
        })
    }
}

pub(super) fn decode(mut raw: Vec<u8>, limit: u32, ssbump: bool) -> Result<Texture> {
    let limit = limit.clamp(1, 2048);
    let format = i32::from_le_bytes(raw.get(52..56).context("Усечённая VTF")?.try_into()?);
    let minor = u32::from_le_bytes(raw[8..12].try_into()?);
    if format == 37 || (format == 34 && minor >= 5) {
        return bc5(&mut raw, limit);
    }
    let file = vtf::parse(&raw, &Limits::default())?;
    let signed = matches!(
        file.format(),
        VtfFormat::Uv88 | VtfFormat::Uvlx8888 | VtfFormat::Uvwq8888
    );
    let ssbump = ssbump || file.flags() & SSBUMP != 0;
    if signed {
        // Decode signed axes before filtering, so -1 and +1 do not average
        // to an almost horizontal normal in zero-centred UV88.
        let mut level = 0;
        while level + 1 < file.mip_count() && (file.width().max(file.height()) >> level) > limit {
            level += 1;
        }
        let mut tex = file.decode_rgba(0, 0, level, &Limits::default())?;
        normalize(&mut tex.rgba, true, false);
        if tex.width.max(tex.height) <= limit {
            return Ok(Texture {
                width: tex.width,
                height: tex.height,
                pixels: tex.rgba,
            });
        }
        let image = image::RgbaImage::from_raw(tex.width, tex.height, tex.rgba)
            .context("Ошибочная карта UV88")?;
        let small = image::DynamicImage::ImageRgba8(image)
            .thumbnail(limit, limit)
            .to_rgba8();
        let (width, height) = small.dimensions();
        let mut pixels = small.into_raw();
        normalize(&mut pixels, false, false);
        return Ok(Texture {
            width,
            height,
            pixels,
        });
    }
    let (mut result, _) = decode_texture(&raw, limit)?;
    normalize(&mut result.pixels, false, ssbump);
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn signed_neutral_and_visibility_basis() {
        let mut neutral = [0, 0, 0, 82];
        normalize(&mut neutral, true, false);
        assert_eq!(neutral, [128, 128, 255, 82]);
        let mut signed = [192, 32, 0, 200];
        normalize(&mut signed, true, false);
        assert!(signed[0] < 70 && signed[1] > 154 && signed[2] > 225);
        let mut visibility = [255, 0, 0, 5, 145, 145, 145, 6, 0, 0, 0, 7];
        normalize(&mut visibility, false, true);
        assert!(visibility[0] > 228 && visibility[2] > 194);
        assert_eq!(&visibility[4..], &[128, 128, 255, 6, 128, 128, 255, 7]);
    }
    #[test]
    fn block_endpoints_and_clipped_edges() {
        assert_eq!(
            bc4(&[60, 180, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]),
            [255; 16]
        );
        assert_eq!(
            bc4(&[254, 44, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]),
            [74; 16]
        );
        let mut buf = vec![0u8; 96];
        buf[..4].copy_from_slice(b"VTF\0");
        buf[4] = 7;
        buf[8] = 2;
        buf[12] = 80;
        buf[16] = 3;
        buf[18] = 2;
        buf[24] = 1;
        buf[52] = 37;
        buf[56] = 1;
        buf[57..61].fill(0xff);
        buf[63] = 1;
        buf[80] = 128;
        buf[88] = 128;
        let image = decode(buf.clone(), 128, false).unwrap();
        assert_eq!((image.width, image.height, image.pixels.len()), (3, 2, 24));
        assert_eq!(&image.pixels[..4], &[128, 128, 255, 255]);
        assert!(decode(buf[..95].to_vec(), 128, false).is_err());
        assert!(decode(Vec::new(), 64, false).is_err());
    }
}
