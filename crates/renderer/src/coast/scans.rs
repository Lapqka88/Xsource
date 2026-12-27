//! Optional offline PBR pack. Nothing is fetched at runtime or read from maps.
use crate::beach_materials as pack;
use anyhow::{Result, ensure};
use std::{env, fs::File, path::PathBuf};
use wgpu::{Device, Queue, Texture, TextureFormat, TextureView};

#[derive(Clone)]
pub(super) struct Scans {
    pub sand: [TextureView; 3],
    pub objects: [TextureView; 3],
    pub sampler: wgpu::Sampler,
}

fn pack_path() -> Option<PathBuf> {
    env::var_os("XSOURCE_BEACH_PACK")
        .map(PathBuf::from)
        .or_else(|| {
            let path = env::current_exe()
                .ok()?
                .parent()?
                .join("materials/beach.xmat");
            path.is_file().then_some(path)
        })
}

pub(crate) fn upload_plane(
    queue: &Queue,
    texture: &Texture,
    layer: u32,
    mip: u32,
    side: u32,
    data: &[u8],
) {
    let row = side.div_ceil(4) * 16;
    // A 1×1 or 2×2 BC mip occupies one full physical block.
    let width = side.max(4);
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: mip,
            origin: wgpu::Origin3d {
                x: 0,
                y: 0,
                z: layer,
            },
            aspect: wgpu::TextureAspect::All,
        },
        data,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(row),
            rows_per_image: None,
        },
        wgpu::Extent3d {
            width,
            height: width,
            depth_or_array_layers: 1,
        },
    );
}
pub(crate) fn textures(device: &Device, side: u32, layers: u32) -> [Texture; 3] {
    std::array::from_fn(|map| {
        let format = match (side, map) {
            (1, _) => TextureFormat::Rgba8Unorm,
            (_, 0) => TextureFormat::Bc3RgbaUnormSrgb,
            _ => TextureFormat::Bc5RgUnorm,
        };
        device.create_texture(&wgpu::TextureDescriptor {
            label: Some(
                [
                    "PBR colour and height or alpha",
                    "PBR normal XY",
                    "PBR AO and roughness",
                ][map],
            ),
            size: wgpu::Extent3d {
                width: side,
                height: side,
                depth_or_array_layers: layers,
            },
            mip_level_count: side.ilog2() + 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        })
    })
}

fn profile() -> u32 {
    match env::var("XSOURCE_BEACH_TEXTURES")
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "off" | "0" => 0,
        "2k" => 2048,
        "4k" => 4096,
        _ => 8192,
    }
}

fn load(
    device: &Device,
    queue: &Queue,
    path: PathBuf,
    limit: u32,
) -> Result<([Texture; 3], [Texture; 3])> {
    ensure!(
        device
            .features()
            .contains(wgpu::Features::TEXTURE_COMPRESSION_BC),
        "На адаптере нет BC3/BC5"
    );
    let mut file = File::open(path)?;
    ensure!(
        file.metadata()?.len() == pack::length(),
        "Повреждён файл beach.xmat"
    );
    let max = device.limits().max_texture_dimension_2d.min(limit);
    ensure!(max >= 2048, "Недостаточный размер текстуры");
    let limit = 1 << max.ilog2();
    let sand = textures(device, limit, 1);
    let objects = textures(device, 4096.min(limit), 3);
    let mut total = 0;
    let mut pending = 0;
    pack::stream(&mut file, limit, |id, map, mip, side, data| {
        let texture = if id == 0 { &sand[map] } else { &objects[map] };
        upload_plane(queue, texture, id.saturating_sub(1) as u32, mip, side, data);
        total += data.len();
        pending += data.len();
        if pending >= 32 * 1024 * 1024 {
            queue.submit([]);
            pending = 0;
        }
    })?;
    if pending > 0 {
        queue.submit([]);
    }
    eprintln!(
        "Берег · Poly Haven CC0 · песок {limit}, камень, кора и хлопок {} · BC3/BC5 с mip-уровнями · {:.1} МиБ",
        limit.min(4096),
        total as f64 / 1048576.
    );
    Ok((sand, objects))
}

impl Scans {
    pub fn new(device: &Device, queue: &Queue) -> Self {
        let limit = profile();
        let data = pack_path().filter(|_| limit > 0).and_then(|path| {
            match load(device, queue, path, limit) {
                Ok(data) => Some(data),
                Err(e) => {
                    eprintln!("Берег · процедурные материалы. {e}");
                    None
                }
            }
        });
        // The shader can identify this procedural fallback by the single texel.
        let (sand, objects) =
            data.unwrap_or_else(|| (textures(device, 1, 1), textures(device, 1, 3)));
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Beach anisotropic repeat"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 8,
            ..Default::default()
        });
        let view = |t: Texture| t.create_view(&Default::default());
        Self {
            sand: sand.map(view),
            objects: objects.map(view),
            sampler,
        }
    }
}
