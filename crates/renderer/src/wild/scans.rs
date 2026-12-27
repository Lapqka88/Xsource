use crate::{
    beach_materials as pack,
    coast::scans::{textures, upload_plane},
};
use anyhow::{Result, ensure};
use std::{
    env,
    fs::File,
    path::{Path, PathBuf},
};
use wgpu::{Device, Queue, TextureView};

#[derive(Clone)]
pub(super) struct Materials {
    pub views: [TextureView; 3],
    pub sampler: wgpu::Sampler,
    pub plants: Option<PathBuf>,
}

fn pack_path() -> Option<PathBuf> {
    env::var_os("XSOURCE_WORLD_PACK")
        .map(PathBuf::from)
        .or_else(|| {
            let path = env::current_exe()
                .ok()?
                .parent()?
                .join("materials/world.xmat");
            path.is_file().then_some(path)
        })
}
fn load(d: &Device, q: &Queue, path: &Path, side: u32) -> Result<[TextureView; 3]> {
    ensure!(
        d.features()
            .contains(wgpu::Features::TEXTURE_COMPRESSION_BC),
        "Нет поддержки BC3 и BC5"
    );
    let mut f = File::open(path)?;
    ensure!(
        f.metadata()?.len() == pack::catalog_len(&pack::WORLD),
        "Размер комплекта не совпадает"
    );
    ensure!(
        d.limits().max_texture_dimension_2d >= side,
        "Недостаточное разрешение на GPU"
    );
    let maps = textures(d, side, pack::WORLD.len() as u32);
    let mut n = 0;
    let mut queued = 0;
    pack::stream_catalog(&mut f, side, true, |id, map, lod, width, data| {
        upload_plane(q, &maps[map], id as u32, lod, width, data);
        n += data.len();
        queued += data.len();
        if queued >= 48 * 1024 * 1024 {
            q.submit([]);
            queued = 0;
        }
    })?;
    if queued > 0 {
        q.submit([]);
    }
    eprintln!(
        "Долина · Poly Haven CC0 · {} × {side} · BC3/BC5 · {:.1} МиБ",
        pack::WORLD.len(),
        n as f64 / 1048576.
    );
    Ok(maps.map(|t| t.create_view(&Default::default())))
}

impl Materials {
    pub fn new(d: &Device, q: &Queue) -> Self {
        let size = match env::var("XSOURCE_WORLD_TEXTURES")
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str()
        {
            "off" | "0" => 0,
            "1k" => 1024,
            "2k" => 2048,
            _ => 4096,
        };
        let path = pack_path();
        let data =
            path.as_deref()
                .filter(|_| size > 0)
                .and_then(|path| match load(d, q, path, size) {
                    Ok(maps) => Some(maps),
                    Err(e) => {
                        eprintln!("Встроенные материалы долины. {e}");
                        None
                    }
                });
        let views = data.unwrap_or_else(|| {
            textures(d, 1, pack::WORLD.len() as u32).map(|t| t.create_view(&Default::default()))
        });
        let sampler = d.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("PBR anisotropic"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 4,
            ..Default::default()
        });
        Self {
            views,
            sampler,
            plants: path.and_then(|p| p.parent().map(|dir| dir.join("plants"))),
        }
    }
}
