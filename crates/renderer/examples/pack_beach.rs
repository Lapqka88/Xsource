//! Offline conversion of verified Poly Haven and ambientCG sources. See tools/fetch-*.ps1.
#[path = "pack_beach/bc.rs"]
mod bc;
#[path = "pack_beach/flora.rs"]
mod flora;
#[path = "pack_beach/hd.rs"]
mod hd;

use anyhow::{Context, Result, ensure};
use glam::Vec3;
use image::{ImageDecoder, ImageReader};
use rayon::prelude::*;
use std::{
    fs::{self, File},
    io::{BufWriter, Write},
    path::Path,
};
use xsource::wild::catalog::{SCANS, masked};
use xsource_renderer::beach_materials as pack;

type Pixel = [u8; 8];

fn source(dir: &Path, name: &str, side: u32, mask: bool) -> Result<Vec<Pixel>> {
    let mut surface = vec![[0; 8]; side as usize * side as usize];
    for (tag, start, n) in [
        ("diff", 0, 3),
        (if mask { "alpha" } else { "disp" }, 3, 1),
        ("nor_gl", 4, 2),
        ("arm", 6, 2),
    ] {
        if (name == "tree_stump_01" || SCANS.iter().any(|&(n, _)| name == n)) && tag == "disp" {
            surface.par_iter_mut().for_each(|p| p[3] = 128);
            continue;
        }
        let tag = if name == "forest_leaves_02" && tag == "diff" {
            "diffuse"
        } else {
            tag
        };
        let path = dir.join(format!("{name}_{tag}_{}k.jpg", side / 1024));
        let decoder = ImageReader::open(&path)
            .with_context(|| path.display().to_string())?
            .into_decoder()?;
        // All four Cotton Jersey sources are 4096 x 4099. Resample together
        // rather than dropping the three bottom rows at the tile boundary.
        let height = match name {
            "cotton_jersey" => 4099,
            "jolcham_oak_bark_01" => 8192,
            _ => side,
        };
        ensure!(
            decoder.dimensions() == (side, height),
            "Ожидается {side}×{height} пикселей в {}",
            path.display()
        );
        let image = image::DynamicImage::from_decoder(decoder)?;
        let img = if height == side {
            image.into_rgb8()
        } else {
            image
                .resize_exact(side, side, image::imageops::FilterType::Triangle)
                .into_rgb8()
        };
        surface
            .par_iter_mut()
            .zip(img.as_raw().par_chunks_exact(3))
            .for_each(|(p, rgb)| p[start..start + n].copy_from_slice(&rgb[..n]));
    }
    Ok(surface)
}

fn linear(x: u8) -> f32 {
    let u = x as f32 / 255.;
    if u <= 0.04045 {
        u / 12.92
    } else {
        ((u + 0.055) / 1.055).powf(2.4)
    }
}

fn srgb(u: f32) -> u8 {
    let x = if u <= 0.0031308 {
        12.92 * u
    } else {
        1.055 * u.powf(1. / 2.4) - 0.055
    };
    (x * 255.).round() as u8
}

// Filter albedo in linear light and unit normals in tangent space. Increase
// the microfacet width where the smaller footprint hides normal variance.
fn downsample(src: &[Pixel], side: usize, mask: bool) -> Vec<Pixel> {
    let linear: [f32; 256] = std::array::from_fn(|i| linear(i as u8));
    let mut out = vec![[0; 8]; side * side / 4];
    out.par_chunks_mut(side / 2)
        .enumerate()
        .for_each(|(y, row)| {
            for (x, p) in row.iter_mut().enumerate() {
                let j = 2 * y * side + 2 * x;
                let block = [src[j], src[j + 1], src[j + side], src[j + side + 1]];
                let mut average = Vec3::ZERO;
                let mut alpha = 0.;
                for v in block {
                    let x = v[4] as f32 / 127.5 - 1.;
                    let y = v[5] as f32 / 127.5 - 1.;
                    average += Vec3::new(x, y, (1. - x * x - y * y).max(0.).sqrt());
                    alpha += (v[7] as f32 / 255.).powi(4);
                }
                average *= 0.25;
                let n = average.try_normalize().unwrap_or(Vec3::Z);
                let variance = (1. - average.length()).clamp(0., 1.);
                // Retain the colour of the visible part of a cutout, including thin needles.
                // Keep actual coverage in A for derivative-aware alpha testing.
                let weights = block.map(|v| if mask { v[3] as f32 } else { 1. });
                let sum = weights.iter().sum::<f32>().max(1.);
                for k in 0..3 {
                    p[k] = srgb(
                        block
                            .iter()
                            .zip(weights)
                            .map(|(v, w)| linear[v[k] as usize] * w)
                            .sum::<f32>()
                            / sum,
                    );
                }
                for k in [3, 6] {
                    p[k] = ((block.iter().map(|v| u16::from(v[k])).sum::<u16>() + 2) / 4) as u8;
                }
                p[4] = ((n.x + 1.) * 127.5).round() as u8;
                p[5] = ((n.y + 1.) * 127.5).round() as u8;
                p[7] = ((alpha * 0.25 + variance).min(1.).sqrt().sqrt() * 255.).round() as u8;
            }
        });
    out
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().collect();
    if args.len() == 5 && args[1] == "--polygon" {
        return hd::pack(
            Path::new(&args[2]),
            Path::new(&args[3]),
            Path::new(&args[4]),
        );
    }
    ensure!(
        args.len() == 3
            || ((4..=5).contains(&args.len()) && (args[3] == "--flora" || args[3] == "--canopy"))
            || (args.len() == 4
                && (args[3] == "--world"
                    || args[3] == "--habitats"
                    || args[3] == "--upland"
                    || args[3] == "--field")),
        "Укажите каталог JPEG и имя нового файла .xmat [--world | --habitats | --upland | --field | --flora | --canopy [обзор.png]]"
    );
    let dir = Path::new(&args[1]);
    let path = Path::new(&args[2]);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let canopy = args.len() >= 4 && args[3] == "--canopy";
    let greens = canopy || (args.len() >= 4 && args[3] == "--flora");
    let library = greens.then(|| flora::Herbarium::load(dir)).transpose()?;
    let mut preview =
        (args.len() == 5).then(|| image::RgbaImage::new(1536, if canopy { 384 } else { 1536 }));
    let mut out = BufWriter::new(File::create_new(path)?);
    let habitats = args.len() == 4 && args[3] == "--habitats";
    let world = args.len() == 4 && args[3] == "--world";
    let upland = args.len() == 4 && args[3] == "--upland";
    let field = args.len() == 4 && args[3] == "--field";
    let (magic, sets) = if canopy {
        (pack::CANOPY_MAGIC, pack::CANOPY.as_slice())
    } else if greens {
        (pack::FLORA_MAGIC, pack::FLORA.as_slice())
    } else if habitats {
        (pack::HABITAT_MAGIC, SCANS.as_slice())
    } else if upland {
        (pack::UPLAND_MAGIC, pack::UPLAND.as_slice())
    } else if field {
        (pack::FIELD_MAGIC, pack::FIELD.as_slice())
    } else if world {
        (pack::WORLD_MAGIC, pack::WORLD.as_slice())
    } else {
        (pack::MAGIC, pack::SURFACES.as_slice())
    };
    out.write_all(magic)?;
    for (i, &(name, side)) in sets.iter().enumerate() {
        let mask = greens || (world && pack::CUTOUTS.contains(&i)) || (habitats && masked(name));
        let original = if name == "sand_03" {
            8192
        } else if habitats {
            4096
        } else {
            side
        };
        let mut pixels = if let Some(h) = &library {
            h.layer(if canopy { i + pack::FLORA.len() } else { i })
        } else {
            source(dir, name, original, mask)?
        };
        if side < original {
            pixels = downsample(&pixels, original as usize, mask);
        }
        if let Some(sheet) = &mut preview {
            let rgba = image::RgbaImage::from_fn(side, side, |x, y| {
                let p = pixels[(y * side + x) as usize];
                image::Rgba([p[0], p[1], p[2], p[3]])
            });
            let thumb =
                image::imageops::resize(&rgba, 192, 192, image::imageops::FilterType::Lanczos3);
            image::imageops::replace(sheet, &thumb, (i % 8) as i64 * 192, (i / 8) as i64 * 192);
        }
        println!("{i} · {name} {side}×{side}");
        for w in pack::levels(side) {
            if greens {
                flora::dilate(&mut pixels, w as usize);
            }
            for map in 0..pack::MAPS {
                pack::write_map(&mut out, w, &bc::encode(&pixels, w, map))?;
            }
            if w > 1 {
                pixels = downsample(&pixels, w as usize, mask);
            }
        }
        let v = pixels[0];
        println!(
            "  Среднее sRGB/H/XY/AO/R {v:?}, линейный цвет {:?}",
            [linear(v[0]), linear(v[1]), linear(v[2])]
        );
    }
    out.flush()?;
    drop(out);
    if let Some(sheet) = preview {
        let mut target = BufWriter::new(File::create_new(&args[4])?);
        sheet.write_to(&mut target, image::ImageFormat::Png)?;
        target.flush()?;
    }
    if canopy {
        pack::stream_canopy(&mut File::open(path)?, 1024, |_, _, _, _, _| {})?;
    } else if greens {
        pack::stream_flora(&mut File::open(path)?, 1024, |_, _, _, _, _| {})?;
    } else if upland {
        pack::stream_upland(&mut File::open(path)?, 4096, |_, _, _, _, _| {})?;
    } else if field {
        pack::stream_field(&mut File::open(path)?, 4096, |_, _, _, _, _| {})?;
    } else if habitats {
        pack::stream_habitats(&mut File::open(path)?, 4096, |_, _, _, _, _| {})?;
    } else {
        pack::stream_catalog(&mut File::open(path)?, 8192, world, |_, _, _, _, _| {})?;
    }
    println!("Материалы проверены, {} байт", pack::catalog_len(sets));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mip_keeps_neutral_normal_and_averages_in_linear_space() {
        let a = [0, 0, 0, 0, 128, 128, 220, 100];
        let b = [255, 255, 255, 255, 128, 128, 220, 100];
        assert_eq!(
            downsample(&[a, b, b, a], 2, false)[0],
            [188, 188, 188, 128, 128, 128, 220, 100]
        );
    }
    #[test]
    fn transparent_padding_never_darkens_a_leaf() {
        let a = [0, 0, 0, 0, 128, 128, 205, 20];
        let b = [24, 91, 36, 255, 128, 128, 205, 20];
        let p = downsample(&[a, b, a, a], 2, true)[0];
        assert_eq!(&p[..4], &[24, 91, 36, 64]);
    }
    #[test]
    fn unresolved_normal_variation_increases_roughness() {
        let a = [3, 4, 5, 120, 190, 128, 230, 60];
        let b = [3, 4, 5, 120, 65, 128, 230, 60];
        let p = downsample(&[a, b, b, a], 2, false)[0];
        assert!(p[4].abs_diff(128) <= 1 && p[7] > 100);
    }
}
