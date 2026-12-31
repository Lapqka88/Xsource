//! Offline BC3/BC5 pairs for the walk. Colour A holds roughness or coverage.
use super::{bc, downsample, source};
use anyhow::{Result, ensure};
use rayon::prelude::*;
use std::{
    fs,
    io::{BufWriter, Write},
    path::Path,
};

pub(super) fn pack(bank: &Path, forest: &Path, output: &Path) -> Result<()> {
    fs::create_dir_all(output)?;
    for (name, k, mask) in [
        ("asphalt_02", 8, false),
        ("rusty_metal_sheet", 4, false),
        ("cracked_concrete_wall", 4, false),
        ("pine_bark", 4, false),
        ("fir_tree_01_twig", 4, true),
        ("grass_medium_01", 4, true),
        ("nettle_plant", 4, true),
        ("weed_plant_02", 4, true),
        ("forest_ground_04", 4, false),
        ("rock_surface", 4, false),
        ("dry_river_pebbles", 4, false),
        ("grass_path_3", 4, false),
        ("sign", 4, false),
        ("pine_tree_01_twig", 4, true),
        ("shrub_03", 4, true),
        ("moss_01", 4, true),
        ("mud_forest", 4, false),
    ] {
        let path = output.join(format!("{name}.xhd"));
        if path.is_file() {
            continue;
        }
        let sign = name == "sign";
        let id = if sign { "rusty_metal_sheet" } else { name };
        let root = if bank.join(format!("{id}_diff_{k}k.jpg")).is_file() {
            bank
        } else {
            forest
        };
        let mut size = k * 1024;
        let mut pixels = source(root, id, size, mask)?;
        if sign {
            let paint = image::open(bank.join("sign.png"))?.into_rgb8();
            ensure!(
                paint.dimensions() == (size, size),
                "Неверное разрешение знака"
            );
            pixels.par_iter_mut().enumerate().for_each(|(i, p)| {
                let x = (i % 4096) as u32;
                let y = (i / 4096) as u32;
                let edge = x.min(y).min(4095 - x.max(y)) as f32;
                let rust = (p[0] as f32 - p[2] as f32).max(0.);
                let chip = (0.15
                    + rust * 0.005
                    + (p[3] as f32 - 128.).abs() * 0.003
                    + (1. - edge / 120.).max(0.) * 0.72)
                    .clamp(0.1, 1.);
                let ink = paint.get_pixel(x, y);
                let shade = 0.76 + p[1] as f32 / 470.;
                for j in 0..3 {
                    p[j] = (ink[j] as f32 * shade * (1. - chip) + chip * p[j] as f32) as u8;
                }
            });
        }
        let tmp = path.with_extension("tmp");
        let mut out = BufWriter::new(fs::File::create(&tmp)?);
        out.write_all(b"XHD1")?;
        out.write_all(&size.to_le_bytes())?;
        let mut hash = crc32fast::Hasher::new();
        pixels.par_iter_mut().for_each(|p| {
            let occlusion = 0.56 + 0.44 * p[6] as f32 / 255.;
            for c in &mut p[..3] {
                *c = (*c as f32 * occlusion).round() as u8;
            }
        });
        for mip in 0..10 {
            if !mask {
                pixels.par_iter_mut().for_each(|p| p[3] = p[7]);
            }
            for channel in 0..2 {
                let bytes = bc::encode(&pixels, size, channel);
                out.write_all(&bytes)?;
                hash.update(&bytes);
            }
            if mip != 9 {
                pixels = downsample(&pixels, size as usize, mask);
                size /= 2;
            }
        }
        out.write_all(&hash.finalize().to_le_bytes())?;
        out.flush()?;
        drop(out);
        fs::rename(tmp, &path)?;
        eprintln!("{name} · {k}K · BC3 + BC5");
    }
    Ok(())
}
