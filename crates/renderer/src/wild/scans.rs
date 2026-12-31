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
use xsource::wild::catalog::{LARGE_SCANS, SCANS};

#[derive(Clone)]
pub(super) struct Materials {
    pub views: [TextureView; 3],
    pub flora: [TextureView; 3],
    pub has_flora: bool,
    pub sampler: wgpu::Sampler,
    pub habitats: [[TextureView; 3]; 2],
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
    let extra = path.with_file_name("upland.xmat");
    let upland = extra.is_file().then_some(extra.as_path());
    let field = env::var_os("XSOURCE_FIELD_PACK")
        .map(PathBuf::from)
        .unwrap_or_else(|| path.with_file_name("field.xmat"));
    if field.is_file() {
        match terrain(d, q, path, side, upland, Some(&field)) {
            Ok(maps) => return Ok(maps),
            Err(err) => eprintln!("Без дополнительных материалов берега и леса. {err:#}"),
        }
    }
    if upland.is_some() {
        match terrain(d, q, path, side, upland, None) {
            Ok(maps) => return Ok(maps),
            Err(err) => eprintln!("Без дополнительных поверхностей долины. {err:#}"),
        }
    }
    terrain(d, q, path, side, None, None)
}

fn terrain(
    d: &Device,
    q: &Queue,
    path: &Path,
    side: u32,
    upland: Option<&Path>,
    field: Option<&Path>,
) -> Result<[TextureView; 3]> {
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
    let layers = pack::WORLD.len()
        + if upland.is_some() {
            pack::UPLAND.len()
        } else {
            0
        };
    let base = layers;
    let layers = if field.is_some() {
        base + pack::FIELD.len()
    } else {
        base
    };
    ensure!(
        layers as u32 <= d.limits().max_texture_array_layers,
        "Недостаточно слоёв текстур"
    );
    let maps = textures(d, side, layers as u32);
    let mut n = 0;
    let mut queued = 0;
    let mut send = |id: usize, map: usize, lod: u32, width: u32, data: &[u8]| {
        upload_plane(q, &maps[map], id as u32, lod, width, data);
        n += data.len();
        queued += data.len();
        if queued >= 48 * 1024 * 1024 {
            q.submit([]);
            queued = 0;
        }
    };
    if let Some(extra) = field {
        pack::stream_field(&mut File::open(extra)?, side, |id, m, l, w, data| {
            send(base + id, m, l, w, data)
        })?;
    }
    if let Some(extra) = upland {
        pack::stream_upland(&mut File::open(extra)?, side, |id, m, l, w, data| {
            send(id + pack::WORLD.len(), m, l, w, data)
        })?;
    }
    pack::stream_catalog(&mut f, side, true, send)?;
    if queued > 0 {
        q.submit([]);
    }
    eprintln!(
        "Долина · Poly Haven CC0 · {} × {side} · BC3/BC5 · {:.1} МиБ",
        layers,
        n as f64 / 1048576.
    );
    Ok(maps.map(|t| t.create_view(&Default::default())))
}

fn leaves(d: &Device, q: &Queue, path: &Path) -> Result<[TextureView; 3]> {
    let mut f = File::open(path)?;
    ensure!(
        f.metadata()?.len() == pack::catalog_len(&pack::FLORA),
        "Неверный размер библиотеки растений"
    );
    // Validate the optional extension before allocating a larger array. A
    // broken sidecar must not make the main 64-layer library disappear.
    let mut extra = File::open(path.with_file_name("canopy.xmat"))
        .ok()
        .and_then(|mut source| {
            if let Err(e) = pack::stream_canopy(&mut source, 1024, |_, _, _, _, _| {}) {
                eprintln!("Пропущены отдельные листья. {e:#}");
                return None;
            }
            Some(source)
        });
    let count = pack::FLORA.len()
        + if extra.is_some() {
            pack::CANOPY.len()
        } else {
            0
        };
    let maps = textures(d, 1024, count as u32);
    let mut queued = 0;
    pack::stream_flora(&mut f, 1024, |id, map, lod, width, data| {
        upload_plane(q, &maps[map], id as u32, lod, width, data);
        queued += data.len();
        if queued >= 48 * 1024 * 1024 {
            q.submit([]);
            queued = 0;
        }
    })?;
    if queued > 0 {
        q.submit([]);
    }
    if let Some(source) = &mut extra {
        pack::stream_canopy(source, 1024, |id, map, lod, width, data| {
            upload_plane(
                q,
                &maps[map],
                (pack::FLORA.len() + id) as u32,
                lod,
                width,
                data,
            );
        })?;
        q.submit([]);
    }
    eprintln!("Ветви и травы · ambientCG CC0 · {count} × 1024 · BC3/BC5");
    Ok(maps.map(|t| t.create_view(&Default::default())))
}

fn habitats(d: &Device, q: &Queue, path: &Path, side: u32) -> Result<[[TextureView; 3]; 2]> {
    ensure!(
        d.features()
            .contains(wgpu::Features::TEXTURE_COMPRESSION_BC)
            && d.limits().max_texture_dimension_2d >= side,
        "Нет поддержки сжатых карт"
    );
    let mut f = File::open(path)?;
    ensure!(
        f.metadata()?.len() == pack::catalog_len(&SCANS),
        "Неверный размер библиотеки"
    );
    let arrays = [
        textures(d, side, LARGE_SCANS as u32),
        textures(d, side.min(2048), (SCANS.len() - LARGE_SCANS) as u32),
    ];
    let mut queued = 0;
    let mut n = 0;
    pack::stream_habitats(&mut f, side, |id, map, lod, width, data| {
        let bank = usize::from(id >= LARGE_SCANS);
        let layer = id - bank * LARGE_SCANS;
        upload_plane(q, &arrays[bank][map], layer as u32, lod, width, data);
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
        "Биомы · Poly Haven CC0 · {} × {side} + {} × {} · {:.1} МиБ",
        LARGE_SCANS,
        SCANS.len() - LARGE_SCANS,
        side.min(2048),
        n as f64 / 1048576.
    );
    Ok(arrays.map(|maps| maps.map(|t| t.create_view(&Default::default()))))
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
        let extra = path
            .as_deref()
            .and_then(Path::parent)
            .filter(|_| data.is_some())
            .and_then(|dir| {
                let p = dir.join("habitats.xmat");
                if !p.is_file() {
                    return None;
                }
                // Retain full-resolution ground while budgeting the separate
                // array of prop, bark and understory materials independently.
                let cap = match env::var("XSOURCE_HABITAT_TEXTURES")
                    .unwrap_or_default()
                    .to_ascii_lowercase()
                    .as_str()
                {
                    "1k" => 1024,
                    "2k" => 2048,
                    _ => size,
                };
                match habitats(d, q, &p, size.min(cap)) {
                    Ok(result) => Some(result),
                    Err(e) => {
                        eprintln!("Встроенные цвета окружения. {e:#}");
                        None
                    }
                }
            });

        let flora = path
            .as_deref()
            .filter(|_| data.is_some())
            .map(|p| p.with_file_name("flora.xmat"))
            .filter(|p| p.is_file())
            .and_then(|p| match leaves(d, q, &p) {
                Ok(maps) => Some(maps),
                Err(e) => {
                    eprintln!("Встроенные листья. {e:#}");
                    None
                }
            });
        let has_flora = flora.is_some();
        let flora =
            flora.unwrap_or_else(|| textures(d, 1, 2).map(|t| t.create_view(&Default::default())));
        let habitats = extra.unwrap_or_else(|| {
            std::array::from_fn(|_| textures(d, 1, 2).map(|t| t.create_view(&Default::default())))
        });
        let views = data.unwrap_or_else(|| {
            textures(d, 1, pack::WORLD.len() as u32).map(|t| t.create_view(&Default::default()))
        });
        let sampler = d.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("PBR anisotropic"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 4,
            ..Default::default()
        });
        Self {
            views,
            flora,
            has_flora,
            sampler,
            habitats,
        }
    }
}
