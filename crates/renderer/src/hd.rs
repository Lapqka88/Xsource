//! Native BC3/BC5 surfaces. Each level owns a bank next to its XSC file.
//! One 8K image or four 4K images share a layer. Mip 9 still has 8x8
//! texels per quadrant, so blocks never straddle a material boundary.
use crate::atlas::Surface;
use anyhow::{Context, Result, ensure};
use std::{fs::File, io::Read, path::Path};
use wgpu::{Device, Queue, TextureFormat, TextureView};
use xsource::Material;

const MIPS: u32 = 10;
const MAX_TILES: u32 = 20;
fn payload(side: u32) -> u64 {
    (0..MIPS).map(|m| u64::from(side >> m).pow(2) * 2).sum()
}

pub fn pack(
    dev: &Device,
    queue: &Queue,
    mats: &[Material],
    bank: &Path,
) -> Result<(TextureView, TextureView, Vec<Surface>)> {
    ensure!(
        dev.features()
            .contains(wgpu::Features::TEXTURE_COMPRESSION_BC),
        "Для XHD нужна поддержка BC3/BC5"
    );
    let mut records = vec![Surface::default(); mats.len()];
    let mut jobs = Vec::new();
    let mut tiles = 0;
    for (i, m) in mats.iter().enumerate() {
        records[i].update(m);
        let Some(id) = m.surface_id() else {
            ensure!(
                m.texture.is_none() && m.detail.normal.is_none(),
                "В этом уровне все растровые материалы должны быть XHD"
            );
            continue;
        };
        let mut f = File::open(m.surface_file(bank)?)?;
        let mut head = [0; 8];
        f.read_exact(&mut head)?;
        let size = u32::from_le_bytes(head[4..].try_into()?);
        ensure!(
            &head[..4] == b"XHD1"
                && matches!(size, 4096 | 8192)
                && f.metadata()?.len() == 12 + payload(size),
            "Некорректная карта {id}"
        );
        tiles += if size == 8192 { 4 } else { 1 };
        ensure!(
            tiles <= MAX_TILES,
            "Превышен бюджет карт высокого разрешения"
        );
        jobs.push((i, size, f));
    }
    jobs.sort_by_key(|j| std::cmp::Reverse(j.1));
    let side = jobs.first().context("Пустой каталог поверхностей")?.1;
    let per = (side / 4096).pow(2);
    let layers = tiles.div_ceil(per);
    ensure!(
        side <= dev.limits().max_texture_dimension_2d
            && layers <= dev.limits().max_texture_array_layers,
        "Адаптер не поддерживает XHD этого разрешения"
    );
    let textures = [TextureFormat::Bc3RgbaUnormSrgb, TextureFormat::Bc5RgUnorm].map(|format| {
        dev.create_texture(&wgpu::TextureDescriptor {
            label: Some("XHD surfaces"),
            size: wgpu::Extent3d {
                width: side,
                height: side,
                depth_or_array_layers: layers,
            },
            format,
            mip_level_count: MIPS,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        })
    });
    let mut pixels = vec![];
    let mut tile = 0;
    let mut total = 0;
    for (i, size, mut file) in jobs {
        let layer = tile / per;
        let x = (tile % per) % 2 * 4096;
        let y = (tile % per) / 2 * 4096;
        tile += (size / 4096).pow(2);
        records[i].compressed(layer, x, y, size);
        let mut crc = crc32fast::Hasher::new();
        for mip in 0..MIPS {
            let w = size >> mip;
            pixels.resize((w * w) as usize, 0);
            for texture in &textures {
                file.read_exact(&mut pixels)?;
                crc.update(&pixels);
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture,
                        mip_level: mip,
                        origin: wgpu::Origin3d {
                            x: x >> mip,
                            y: y >> mip,
                            z: layer,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    &pixels,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(w * 4),
                        rows_per_image: None,
                    },
                    wgpu::Extent3d {
                        width: w,
                        height: w,
                        depth_or_array_layers: 1,
                    },
                );
            }
        }
        let mut sum = [0; 4];
        file.read_exact(&mut sum)?;
        ensure!(
            crc.finalize().to_le_bytes() == sum,
            "Ошибка контрольной суммы {}",
            mats[i].name
        );
        total += payload(size);
        queue.submit([]);
    }
    let [albedo, normals] = textures.map(|t| {
        t.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        })
    });
    eprintln!(
        "XHD • {side} × {side} × {layers} • BC3 + BC5 • {MIPS} уровней • {:.1} МиБ",
        total as f64 / 1048576.
    );
    Ok((albedo, normals, records))
}

#[cfg(test)]
mod tests {
    #[test]
    fn mip_payload_sizes() {
        assert_eq!(super::payload(8192), 4 * super::payload(4096));
        assert_eq!(super::payload(4096), 44_739_200);
    }
}
