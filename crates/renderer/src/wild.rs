//! Dedicated outdoor forward renderer. Scene entities and the ground texture
//! share the same world coordinates in the simulation. Only the VP is in HU.
mod canopy;
mod scans;
use super::{
    Format, HDR, MOTION, Res, Stats, coast::Frame, color_clear, depth, geometry::buffer, pipeline,
};
use anyhow::Result;
use bytemuck::{Pod, Zeroable};
use glam::{Vec2, Vec3};
use std::sync::Arc;
use wgpu::{Buffer, BufferUsages as Usage, Device, Queue, RenderPipeline, TextureView};
use xsource::{
    Camera,
    sim::units::to_meters,
    wild::{Config, Landscape, TILE},
};
const SHADER: &str = concat!(include_str!("common.wgsl"), "\n", include_str!("wild.wgsl"));

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Item {
    pos: [f32; 4],
    shape: [f32; 4],
}
#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Meta {
    size: [f32; 4],
    right: [f32; 4],
    forward: [f32; 4],
    weather: [f32; 4],
}

fn field(d: &Device, q: &Queue, w: &Landscape) -> [TextureView; 3] {
    let side = w.side;
    let extent = wgpu::Extent3d {
        width: side as u32,
        height: side as u32,
        depth_or_array_layers: 1,
    };
    let create = |label: &str, format, data: &[u8], stride| {
        let t = d.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            view_formats: &[],
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        });
        q.write_texture(
            t.as_image_copy(),
            data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(side as u32 * stride),
                rows_per_image: None,
            },
            extent,
        );
        t.create_view(&Default::default())
    };
    let heights = w
        .grid
        .iter()
        .map(|a| [a.h.to_bits(), a.water.to_bits()])
        .collect::<Vec<_>>();
    let height = create(
        "Heights",
        Format::Rg32Uint,
        bytemuck::cast_slice(&heights),
        8,
    );
    drop(heights);
    let chemistry = w
        .grid
        .iter()
        .map(|a| [a.canopy, a.wet, a.rock, a.snow].map(|v| (v * 255.).round() as u8))
        .collect::<Vec<_>>();
    let biome = create(
        "Soil",
        Format::Rgba8Unorm,
        bytemuck::cast_slice(&chemistry),
        4,
    );
    drop(chemistry);
    let mut cover = vec![0u8; side * side];
    for t in &w.trees {
        let p = (t.pos.truncate() + Vec2::splat(w.extent())) / w.step;
        let r = (t.width * 1.17 / w.step).max(0.78);
        for y in (p.y - r) as usize..=((p.y + r) as usize).min(side - 1) {
            for x in (p.x - r) as usize..=((p.x + r) as usize).min(side - 1) {
                let shade = 1. - Vec2::new(x as f32, y as f32).distance_squared(p) / (r * r);
                let b = &mut cover[y * side + x];
                *b = (*b).max((shade * 298.) as u8);
            }
        }
    }
    let canopy = create("Light through the canopy", Format::R8Unorm, &cover, 1);
    [height, biome, canopy]
}

pub(super) struct Valley {
    world: Arc<Landscape>,
    maps: scans::Materials,
    fields: [TextureView; 3],
    crowns: TextureView,
    config: Buffer,
    items: Buffer,
    mesh: Buffer,
    ranges: Vec<std::ops::Range<u32>>,
    earth: RenderPipeline,
    sky: RenderPipeline,
    trees: RenderPipeline,
    water: RenderPipeline,
}

fn mesh(d: &Device) -> (Buffer, Vec<std::ops::Range<u32>>) {
    let mut idx = vec![];
    let mut ranges = vec![];
    for lod in 0..=6 {
        let start = idx.len() as u32;
        let n = 1 << lod;
        let side = n + 3;
        for y in 0..n + 2 {
            for x in 0..n + 2 {
                let i = y * side + x;
                idx.extend([i, i + 1, i + side, i + side, i + 1, i + side + 1]);
            }
        }
        ranges.push(start..idx.len() as u32);
    }
    (buffer(d, "Landscape rings", Usage::INDEX, &idx), ranges)
}

impl Valley {
    pub fn new(d: &Device, q: &Queue, c: Config, old: Option<&Self>) -> Result<Self> {
        let world = Landscape::shared(c).map_err(anyhow::Error::msg)?;
        let maps = old
            .map(|v| v.maps.clone())
            .unwrap_or_else(|| scans::Materials::new(d, q));
        if maps.plants.as_ref().is_some_and(|p| p.is_dir()) {
            eprintln!("Долина · доступна библиотека подлеска");
        }
        let fields = field(d, q, &world);
        let crowns = old
            .map(|v| v.crowns.clone())
            .unwrap_or_else(|| canopy::texture(d, q));
        let (mesh, ranges) = mesh(d);
        let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Valley"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let make = |vs, fs| pipeline(d, &module, vs, Some(fs), &[HDR, MOTION], true);
        let config = buffer(
            d,
            "Region",
            Usage::UNIFORM | Usage::COPY_DST,
            &[Meta::zeroed()],
        );
        let count = (world.tiles.len() * 2 + world.trees.len()).max(64);
        let items = d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Outdoor instances"),
            size: (count * size_of::<Item>()) as u64,
            usage: Usage::STORAGE | Usage::COPY_DST,
            mapped_at_creation: false,
        });
        eprintln!(
            "Долина · {} м · {} деревьев · {} участков",
            c.span,
            world.trees.len(),
            world.tiles.len()
        );
        Ok(Self {
            world,
            maps,
            fields,
            crowns,
            config,
            items,
            mesh,
            ranges,
            earth: make("wild_land", "ground_color"),
            trees: make("wild_crown", "crown_color"),
            sky: make("wild_sky", "atmosphere"),
            water: make("wild_water", "river_color"),
        })
    }
    pub fn draw(&mut self, camera: &Camera, f: Frame<'_>) {
        let Frame {
            d,
            q,
            encoder,
            uniform,
            linear,
            targets,
            frame,
            stats,
            ..
        } = f;
        let eye = to_meters(camera.pos);
        let w = &self.world;
        let forward = camera.forward();
        let right = camera.right();
        let up = right.cross(forward);
        let [width, height] = targets.internal_size;
        let ty = (camera.fov.to_radians() * 0.5).tan();
        let tx = ty * width as f32 / height as f32;
        let inside = |rel: Vec3, r: f32| {
            let z = rel.dot(forward);
            z > -r
                && z < 3900. + r
                && rel.dot(right).abs() < tx * z + r * (1. + tx * tx).sqrt()
                && rel.dot(up).abs() < ty * z + r * (1. + ty * ty).sqrt()
        };
        let time = frame.simulation.map_or(f.o.time, |s| s.time);
        let meta = Meta {
            size: [w.extent(), w.step, w.side as f32, time],
            right: right.extend(tx).to_array(),
            forward: forward.extend(ty).to_array(),
            weather: [0., 0., 0., 0.],
        };
        q.write_buffer(&self.config, 0, bytemuck::bytes_of(&meta));
        let mut ground: [Vec<Item>; 7] = Default::default();
        let mut liquid: [Vec<Item>; 7] = Default::default();
        let mut stands = Vec::new();
        for (i, tile) in w.tiles.iter().enumerate() {
            let center = tile.center.extend((tile.min_h + tile.max_h) * 0.5 + 7.);
            let delta = center - eye;
            if !inside(delta, 31. + (tile.max_h - tile.min_h) * 0.5) {
                continue;
            }
            let distance = delta.length();
            let lod = match distance {
                x if x < 55. => 6,
                x if x < 119. => 5,
                x if x < 254. => 4,
                x if x < 508. => 3,
                x if x < 1030. => 2,
                _ => 1,
            };
            let origin = tile.center - Vec2::splat(TILE as f32 * 0.5);
            let record = Item {
                pos: [origin.x, origin.y, (1 << lod) as f32, TILE as f32],
                shape: [0.; 4],
            };
            ground[lod].push(record);
            if tile.min_h < w.at(tile.center).water + 2.7 {
                liquid[lod].push(record);
            }
            for tree in w.trees_in(i) {
                if !inside(
                    tree.pos + Vec3::Z * (tree.height * 0.5) - eye,
                    tree.height * 0.73,
                ) {
                    continue;
                }
                let variant = tree.kind as u32 * 4 + (tree.id.wrapping_mul(2654435761) >> 30);
                stands.push(Item {
                    pos: tree.pos.extend(variant as f32).to_array(),
                    shape: [tree.width, tree.height, tree.random(41), tree.random(96)],
                });
            }
        }
        let mut data = Vec::new();
        let mut collect = |list: [Vec<Item>; 7]| {
            let mut r = vec![];
            for (lod, set) in list.into_iter().enumerate().rev() {
                if set.is_empty() {
                    continue;
                }
                let start = data.len() as u32;
                data.extend(set);
                r.push((self.ranges[lod].clone(), start..data.len() as u32));
            }
            r
        };
        let terrain = collect(ground);
        let streams = collect(liquid);
        let base = data.len() as u32;
        data.extend(stands);
        q.write_buffer(&self.items, 0, bytemuck::cast_slice(&data));
        let resources = [
            uniform.as_entire_binding(),
            self.config.as_entire_binding(),
            self.items.as_entire_binding(),
            Res::TextureView(&self.fields[0]),
            Res::TextureView(&self.fields[1]),
            Res::TextureView(&self.fields[2]),
            Res::TextureView(&self.maps.views[0]),
            Res::TextureView(&self.maps.views[1]),
            Res::TextureView(&self.maps.views[2]),
            Res::Sampler(&self.maps.sampler),
            Res::Sampler(linear),
            Res::TextureView(&self.crowns),
        ];
        let group = |pipe: &RenderPipeline, bindings: &[u32]| {
            let entries = bindings
                .iter()
                .map(|&binding| wgpu::BindGroupEntry {
                    binding,
                    resource: resources[binding as usize].clone(),
                })
                .collect::<Vec<_>>();
            d.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Outdoor"),
                layout: &pipe.get_bind_group_layout(0),
                entries: &entries,
            })
        };
        let mut p = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Land and river"),
            color_attachments: &[color_clear(&targets.hdr), color_clear(&targets.motion)],
            depth_stencil_attachment: depth(&targets.depth),
            ..Default::default()
        });
        let mut draws = 2;
        let mut triangles = 1 + 2 * (data.len() - base as usize);
        p.set_index_buffer(self.mesh.slice(..), wgpu::IndexFormat::Uint32);
        p.set_pipeline(&self.earth);
        p.set_bind_group(
            0,
            &group(&self.earth, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10]),
            &[],
        );
        for (indices, instances) in terrain {
            draws += 1;
            triangles += indices.len() / 3 * instances.len();
            p.draw_indexed(indices, 0, instances);
        }
        p.set_pipeline(&self.water);
        p.set_bind_group(0, &group(&self.water, &[0, 1, 2, 3]), &[]);
        for (indices, instances) in streams {
            draws += 1;
            triangles += indices.len() / 3 * instances.len();
            p.draw_indexed(indices, 0, instances);
        }
        p.set_pipeline(&self.trees);
        p.set_bind_group(0, &group(&self.trees, &[0, 1, 2, 10, 11]), &[]);
        p.draw(0..6, base..data.len() as u32);
        p.set_pipeline(&self.sky);
        p.set_bind_group(0, &group(&self.sky, &[0, 1]), &[]);
        p.draw(0..3, 0..1);
        *stats = Stats {
            visible: data.len(),
            total: w.trees.len() + w.tiles.len() * 2,
            triangles,
            draws,
        };
    }
}
