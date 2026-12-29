//! Dedicated outdoor forward renderer. Scene entities and the ground texture
//! share the same world coordinates in the simulation. Only the VP is in HU.
mod bank;
mod canopy;
mod clouds;
mod coppice;
mod impostor;
mod light;
mod meadow;
mod mesh;
mod plants;
mod scans;
mod sections;
mod skyline;
mod sprigs;
#[cfg(test)]
mod tests;
mod timber;
mod visibility;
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
    sim::{Atmosphere, Weather, units::to_meters},
    wild::{Config, Landscape, TILE},
};
const SKYLIGHT_SIDE: u32 = 640;
const SHADER: &str = concat!(
    include_str!("common.wgsl"),
    "\n",
    include_str!("wild.wgsl"),
    "\n",
    include_str!("leaves.wgsl"),
    "\n",
    include_str!("sunshade.wgsl"),
    "\n",
    include_str!("river.wgsl"),
    "\n",
    include_str!("grass.wgsl"),
    "\n",
    include_str!("clouds.wgsl"),
    "\n",
    include_str!("boulder.wgsl")
);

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
    climate: [f32; 4],
    windfield: [f32; 4],
    bolt: [f32; 4],
    sky: [f32; 4],
    shore: [f32; 4],
    cascade: [[[f32; 4]; 4]; 4],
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
    // R is skylight obstruction and G is the crown envelope in metres.
    // Signed lateral offset / distance beyond the two ends of the path
    // are interpolated separately, allowing sub-texel widths in the shader.
    let mut cover = vec![[0u8, 0, 255, 255]; side * side];
    if !w.config.legacy() {
        for (row, line) in cover.chunks_mut(side).enumerate() {
            let crossing = w.config.path_crossing(row as f32 * w.step - w.extent());
            if crossing.y > 6. {
                continue;
            }
            for (x, pixel) in line.iter_mut().enumerate() {
                pixel[2] =
                    ((x as f32 * w.step - w.extent() - crossing.x) * 12. + 128.).round() as u8;
                pixel[3] = (crossing.y * 36.).round() as u8;
            }
        }
    }
    for t in &w.trees {
        let p = (t.pos.truncate() + Vec2::splat(w.extent())) / w.step;
        let r = (t.width * 1.17 / w.step).max(0.78);
        for y in (p.y - r) as usize..=((p.y + r) as usize).min(side - 1) {
            for x in (p.x - r) as usize..=((p.x + r) as usize).min(side - 1) {
                let shade = 1. - Vec2::new(x as f32, y as f32).distance_squared(p) / (r * r);
                let b = &mut cover[y * side + x];
                if shade > 0. {
                    b[0] = b[0].saturating_add((shade * 218.) as u8);
                    let h =
                        t.pos.z - w.grid[y * side + x].h + t.height * (0.62 + 0.38 * shade.sqrt());
                    b[1] = b[1].max((h * 7.) as u8);
                }
            }
        }
    }
    let canopy = create(
        "Light through the canopy",
        Format::Rgba8Unorm,
        bytemuck::cast_slice(&cover),
        4,
    );
    [height, biome, canopy]
}

pub(super) struct Valley {
    world: Arc<Landscape>,
    maps: scans::Materials,
    fields: [TextureView; 3],
    sky_noise: TextureView,
    skylight: TextureView,
    cloud_pass: RenderPipeline,
    skyline: Option<skyline::RangeMesh>,
    crowns: TextureView,
    sprigs: TextureView,
    config: Buffer,
    items: Buffer,
    mesh: Buffer,
    ranges: Vec<std::ops::Range<u32>>,
    earth: RenderPipeline,
    ledges: RenderPipeline,
    sections: sections::Cache,
    sky: RenderPipeline,
    trees: RenderPipeline,
    water: RenderPipeline,
    background: RenderPipeline,
    parcels: RenderPipeline,
    bank: bank::Bank,
    opaque: Option<([u32; 2], TextureView, TextureView)>,
    solid: RenderPipeline,
    shapes: Option<mesh::Shapes>,
    herbs: plants::GroundCover,
    meadow: meadow::Meadow,
    sun: light::Sun,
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
        let photos = maps.has_flora;
        let shapes = old
            .and_then(|v| v.shapes.clone())
            .or_else(|| mesh::Shapes::new(d));
        let fields = field(d, q, &world);
        let sprigs = old
            .map(|v| v.sprigs.clone())
            .unwrap_or_else(|| sprigs::texture(d, q));
        let crowns = old
            .map(|v| v.crowns.clone())
            .unwrap_or_else(|| impostor::texture(d, q));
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
        let count = world.tiles.len() * 3 + world.trees.len() + 256;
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
        let skyline = c
            .highlands()
            .then(|| skyline::RangeMesh::new(d, &world, &module));
        Ok(Self {
            skyline,
            world,
            maps,
            fields,
            skylight: crate::target(
                d,
                Format::Rgba8Unorm,
                [SKYLIGHT_SIDE, SKYLIGHT_SIDE],
                wgpu::TextureUsages::empty(),
            )
            .create_view(&Default::default()),
            cloud_pass: pipeline(
                d,
                &module,
                "wild_sky",
                Some("weather_light"),
                &[Format::Rgba8Unorm],
                false,
            ),
            sky_noise: old
                .map(|v| v.sky_noise.clone())
                .unwrap_or_else(|| clouds::texture(d, q)),
            crowns,
            sprigs,
            config,
            items,
            mesh,
            ranges,
            earth: make("wild_land", "ground_color"),
            sections: Default::default(),
            ledges: make("wild_section", "ground_color"),
            trees: make("wild_crown", "crown_color"),
            sky: make("wild_sky", "atmosphere"),
            water: pipeline(d, &module, "wild_water", Some("river_color"), &[HDR], true),
            background: pipeline(
                d,
                &module,
                "wild_sky",
                Some("river_background"),
                &[HDR],
                true,
            ),
            parcels: make("wild_packet_quad", "packet_color"),
            bank: bank::Bank::new(d),
            opaque: None,
            solid: make("wild_scan", "scan_color"),
            shapes,
            herbs: plants::GroundCover::default(),
            meadow: meadow::Meadow::new(d, &module, photos),
            sun: light::Sun::new(d, &module),
        })
    }
    pub fn draw(&mut self, camera: &Camera, f: Frame<'_>) {
        let Frame {
            d,
            q,
            encoder,
            uniform,
            linear,
            compare,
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
                && z < 8120. + r
                && rel.dot(right).abs() < tx * z + r * (1. + tx * tx).sqrt()
                && rel.dot(up).abs() < ty * z + r * (1. + ty * ty).sqrt()
        };
        let time = frame.simulation.map_or(f.o.time, |s| s.time);
        let sim = frame.simulation;
        let forest = sim.and_then(|s| s.wilderness.as_deref());
        let initial;
        let (air, wind, wet) = if let Some(s) = forest {
            (&s.air, s.wind, s.wet)
        } else {
            let mode = Weather::from_scene(frame.scene);
            initial = Atmosphere::new(mode, w.config.seed);
            (&initial, mode.wind(), mode.rain() * 0.62)
        };
        let drift = if forest.is_some() {
            air.drift()
        } else {
            wind * time
        };
        let weather = [wind.x, wind.y, wet, SKYLIGHT_SIDE as f32];
        let climate = [air.mist(), air.rain(), air.storm(), air.cloud_cover()];
        let strike = air.lightning.as_ref();
        let cloud_seed = xsource::wild::unit(xsource::wild::hash(w.config.seed, 47, 98));
        let windfield = [
            drift.x,
            drift.y,
            cloud_seed,
            strike.map_or(0., |b| b.strength()),
        ];
        let bolt = strike.map_or([0.; 4], |b| {
            b.foot.extend(xsource::wild::unit(b.seed)).to_array()
        });
        let sun = frame.scene.sun.try_normalize().unwrap_or(Vec3::Z);
        let mut matrices = light::matrices(eye, forward, sun);
        let shadows = f.o.shadows && sun.z > 0.005 && self.shapes.is_some();
        let refresh = shadows && self.sun.refresh(&mut matrices, sun, forest);
        let alpha = sim.map_or(1., |s| s.interpolation_alpha());
        let ([batches, near, far], (grass, (shore, grains))) = rayon::join(
            || {
                if let Some(shapes) = &mut self.shapes {
                    let mut list = plants::Plants {
                        shapes,
                        world: w,
                        state: forest,
                        eye,
                        inside: &inside,
                        alpha,
                        sun: shadows.then_some([matrices[0], matrices[1]]),
                    };
                    list.nearby(&mut self.herbs);
                    self.herbs.gather(&mut list);
                    shapes.upload(q)
                } else {
                    Default::default()
                }
            },
            || {
                rayon::join(
                    || self.meadow.upload(q, w, eye, forest, inside),
                    || self.bank.upload(q, forest, eye.truncate()),
                )
            },
        );
        let waterline = forest.map_or_else(
            || w.at(eye.truncate()).water,
            |w| w.surface(eye.truncate()).water,
        );
        // Limit light shafts to paths through a stand. Surface lighting
        // uses the world-space canopy at the shaded point.
        let mut shelter = 0.;
        if shadows {
            for y in -2..=2 {
                for x in -2..=2 {
                    let foot = w.at(eye.truncate() + Vec2::new(x as f32, y as f32) * 3.8);
                    let weight = ((15. - (eye.z - foot.h)) / 9.).clamp(0., 1.);
                    shelter += foot.canopy * weight * 0.04;
                }
            }
        }
        let underwood = ((shelter - 0.31) * 1.79).clamp(0., 1.);
        let meta = Meta {
            shore,
            size: [w.extent(), w.step, w.side as f32, time],
            right: right.extend(tx).to_array(),
            forward: forward.extend(ty).to_array(),
            weather,
            climate,
            windfield,
            bolt,
            sky: [
                shadows as u32 as f32,
                waterline - eye.z,
                underwood * underwood * (3. - 2. * underwood),
                self.skyline.as_ref().map_or(0., |r| r.stride as f32),
            ],
            cascade: matrices.map(|m| m.to_cols_array_2d()),
        };
        q.write_buffer(&self.config, 0, bytemuck::bytes_of(&meta));
        let mut ground: [Vec<Item>; 7] = Default::default();
        let mut liquid: [Vec<Item>; 7] = Default::default();
        bank::Bank::tiles(shore, &mut ground, &mut liquid);
        let mut stands = light::Casters::default();
        for (i, tile) in w.tiles.iter().enumerate() {
            let center = tile.center.extend((tile.min_h + tile.max_h) * 0.5 + 7.);
            let delta = center - eye;
            let radius = 37. + (tile.max_h - tile.min_h) * 0.5;
            let draw = (shadows && delta.length_squared() < 129. * 129.) || inside(delta, radius);
            let tier = if refresh {
                light::Tier::from_bounds(&matrices, center, radius)
            } else {
                light::Tier::Beyond
            };
            if !draw && tier == light::Tier::Beyond {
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
            stands.ground(tier, record);
            if draw {
                ground[lod].push(record);
                if tile.min_h < w.at(tile.center).water + 2.7 {
                    liquid[lod].push(record);
                }
            }
            for tree in w.trees_in(i) {
                if forest.is_some_and(|s| s.moved.contains_key(&tree.id)) {
                    continue;
                }
                let weight = if self.shapes.is_none() {
                    1.
                } else {
                    plants::impostor_weight(tree.pos.distance_squared(eye))
                };
                let visible = draw
                    && weight > 0.
                    && inside(
                        tree.pos + Vec3::Z * (tree.height * 0.5) - eye,
                        tree.height * 0.78,
                    )
                    && !visibility::occluded(w, eye, tree.pos, tree.height.max(tree.width));
                if !visible && tier == light::Tier::Beyond {
                    continue;
                }
                let variant = tree.architecture().expect("standing tree");
                stands.crown(
                    tier,
                    visible,
                    Item {
                        pos: tree.pos.extend(variant as f32).to_array(),
                        shape: [tree.width, tree.height, tree.random(67), weight],
                    },
                );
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
        let base = data.len();
        let layers = stands.finish(&mut data);
        let first = data.len() as u32;
        if let Some(s) = forest.and_then(|w| w.shore.as_deref()) {
            self.sections.append(s, &mut data);
        }
        let sections = first..data.len() as u32;
        let needed = std::mem::size_of_val(data.as_slice()) as u64;
        if needed > self.items.size() {
            self.items = d.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Outdoor instances and excavated strata"),
                size: needed.next_multiple_of(65536),
                usage: Usage::STORAGE | Usage::COPY_DST,
                mapped_at_creation: false,
            });
        }
        q.write_buffer(&self.items, 0, bytemuck::cast_slice(&data));
        let size = targets.internal_size;
        if self.opaque.as_ref().is_none_or(|(s, ..)| *s != size) {
            let view = |format| {
                crate::target(d, format, size, wgpu::TextureUsages::empty())
                    .create_view(&Default::default())
            };
            self.opaque = Some((size, view(HDR), view(crate::DEPTH)));
        }
        let (_, color, z) = self.opaque.as_ref().unwrap();
        let mut resources = vec![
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
        if let Some(shapes) = &self.shapes {
            resources.push(shapes.vertices.as_entire_binding());
            resources.push(shapes.instances.as_entire_binding());
        } else {
            resources.extend([
                self.items.as_entire_binding(),
                self.items.as_entire_binding(),
            ]);
        }
        for bank in &self.maps.habitats {
            for view in bank {
                resources.push(Res::TextureView(view));
            }
        }
        resources.push(Res::TextureView(&self.sun.array));
        resources.push(Res::Sampler(compare));
        resources.push(Res::TextureView(color));
        resources.push(Res::TextureView(z));
        resources.push(self.bank.buffer.as_entire_binding());
        resources.push(self.meadow.instances.as_entire_binding());
        resources.push(Res::TextureView(&self.sprigs));
        resources.push(Res::TextureView(&self.sky_noise));
        resources.extend(self.maps.flora.iter().map(Res::TextureView));
        resources.push(self.skyline.as_ref().map_or_else(
            || self.items.as_entire_binding(),
            |far| far.sites.as_entire_binding(),
        ));
        resources.push(Res::TextureView(&self.skylight));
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
        {
            // Integrate cloud optical depth in four altitude intervals on the
            // sun's rays. The same field lights water, woodland and sky.
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Light through the clouds"),
                color_attachments: &[color_clear(&self.skylight)],
                ..Default::default()
            });
            pass.set_pipeline(&self.cloud_pass);
            pass.set_bind_group(0, &group(&self.cloud_pass, &[0, 1, 9, 27]), &[]);
            pass.draw(0..3, 0..1);
        }
        if shadows && let Some(shapes) = &self.shapes {
            for k in 0..if refresh { 2 } else { 0 } {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("Woodland skyline"),
                    depth_stencil_attachment: depth(&self.sun.depth[k + 2]),
                    ..Default::default()
                });
                let land = &self.sun.terrain[k + 2];
                pass.set_pipeline(land);
                pass.set_bind_group(0, &group(land, &[1, 2, 3]), &[]);
                pass.set_index_buffer(self.mesh.slice(..), wgpu::IndexFormat::Uint32);
                if k == 1 {
                    pass.draw_indexed(self.ranges[2].clone(), 0, layers.terrain[1].clone());
                }
                pass.draw_indexed(self.ranges[4].clone(), 0, layers.terrain[0].clone());
                let canopy = &self.sun.canopy[k];
                pass.set_pipeline(canopy);
                pass.set_bind_group(0, &group(canopy, &[0, 1, 2, 10, 11]), &[]);
                pass.draw(0..6, layers.shadow[k].clone());
            }
            for (k, set) in [near, far].into_iter().enumerate() {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("Sun through branches"),
                    depth_stencil_attachment: depth(&self.sun.depth[k]),
                    ..Default::default()
                });
                let land = &self.sun.terrain[k];
                let flora = &self.sun.foliage[k];
                pass.set_pipeline(land);
                pass.set_index_buffer(self.mesh.slice(..), wgpu::IndexFormat::Uint32);
                pass.set_bind_group(0, &group(land, &[0, 1, 2, 3, 24]), &[]);
                for (idx, inst) in &terrain {
                    if idx.len() > 3000 || k == 1 && idx.len() > 1000 {
                        pass.draw_indexed(idx.clone(), 0, inst.clone());
                    }
                }
                pass.set_pipeline(flora);
                pass.set_index_buffer(shapes.indices.slice(..), wgpu::IndexFormat::Uint32);
                pass.set_bind_group(
                    0,
                    &group(flora, &[0, 1, 3, 6, 10, 12, 13, 14, 17, 26, 28]),
                    &[],
                );
                for b in set {
                    pass.draw_indexed(b.indices, 0, b.instances);
                }
                if k == 0 && !grass[0].is_empty() {
                    let g = &self.meadow;
                    pass.set_pipeline(&g.shadow);
                    pass.set_bind_group(0, &group(&g.shadow, &[0, 1, 3, 24, 25]), &[]);
                    pass.set_index_buffer(g.indices.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(g.ranges[0].clone(), 0, grass[0].clone());
                }
                if k == 0 && (!grass[3].is_empty() || !grass[4].is_empty()) {
                    let g = &self.meadow;
                    pass.set_pipeline(&g.sward_shadow);
                    pass.set_bind_group(0, &group(&g.sward_shadow, &[0, 1, 3, 10, 25, 28]), &[]);
                    pass.set_index_buffer(g.indices.slice(..), wgpu::IndexFormat::Uint32);
                    for i in [3, 4] {
                        pass.draw_indexed(g.ranges[i].clone(), 0, grass[i].clone());
                    }
                }
            }
        }
        let mut p = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Land and river"),
            color_attachments: &[color_clear(color), color_clear(&targets.motion)],
            depth_stencil_attachment: depth(z),
            ..Default::default()
        });
        let mut draws = 3;
        let mut triangles = 2 + 2 * layers.visible.len();
        p.set_index_buffer(self.mesh.slice(..), wgpu::IndexFormat::Uint32);
        p.set_pipeline(&self.earth);
        p.set_bind_group(
            0,
            &group(
                &self.earth,
                &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 20, 21, 24, 32],
            ),
            &[],
        );
        for (indices, instances) in terrain {
            draws += 1;
            triangles += indices.len() / 3 * instances.len();
            p.draw_indexed(indices, 0, instances);
        }
        if !sections.is_empty() {
            p.set_pipeline(&self.ledges);
            p.set_bind_group(
                0,
                &group(
                    &self.ledges,
                    &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 20, 21, 24, 32],
                ),
                &[],
            );
            draws += 1;
            triangles += sections.len() / 3;
            p.draw(sections, 0..1);
        }
        p.set_pipeline(&self.trees);
        p.set_bind_group(
            0,
            &group(&self.trees, &[0, 1, 2, 5, 10, 11, 20, 21, 32]),
            &[],
        );
        p.draw(0..6, layers.visible.clone());
        let mut count = 0;
        if let Some(shapes) = &self.shapes {
            p.set_index_buffer(shapes.indices.slice(..), wgpu::IndexFormat::Uint32);
            p.set_pipeline(&self.solid);
            p.set_bind_group(
                0,
                &group(
                    &self.solid,
                    &[
                        0, 1, 3, 5, 6, 7, 8, 9, 10, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 26, 28,
                        29, 30, 32,
                    ],
                ),
                &[],
            );
            for b in &batches {
                draws += 1;
                triangles += b.indices.len() / 3 * b.instances.len();
                count += b.instances.len();
                p.draw_indexed(b.indices.clone(), 0, b.instances.clone());
            }
        }
        if grass.iter().any(|r| !r.is_empty()) {
            let g = &self.meadow;
            p.set_pipeline(&g.visible);
            p.set_bind_group(
                0,
                &group(&g.visible, &[0, 1, 3, 5, 10, 20, 21, 24, 25, 32]),
                &[],
            );
            p.set_index_buffer(g.indices.slice(..), wgpu::IndexFormat::Uint32);
            for (i, (instances, indices)) in grass.into_iter().zip(&g.ranges).enumerate() {
                if i == 3 && self.maps.has_flora {
                    p.set_pipeline(&g.sward);
                    p.set_bind_group(
                        0,
                        &group(&g.sward, &[0, 1, 3, 5, 10, 20, 21, 25, 28, 29, 32]),
                        &[],
                    );
                }
                if instances.is_empty() {
                    continue;
                }
                triangles += instances.len() * indices.len() / 3;
                count += instances.len();
                draws += 1;
                p.draw_indexed(indices.clone(), 0, instances);
            }
        }
        if grains > 0 {
            p.set_pipeline(&self.parcels);
            p.set_bind_group(
                0,
                &group(&self.parcels, &[0, 1, 6, 7, 8, 9, 10, 20, 21, 24, 32]),
                &[],
            );
            p.draw(0..6, 0..grains);
            triangles += 2 * grains as usize;
            draws += 1;
        }
        if let Some(far) = &self.skyline {
            p.set_pipeline(&far.pipe);
            p.set_index_buffer(far.indices.slice(..), wgpu::IndexFormat::Uint32);
            p.set_bind_group(0, &group(&far.pipe, &[0, 1, 10, 20, 21, 31, 32]), &[]);
            p.draw_indexed(0..far.count, 0, 0..1);
            triangles += far.count as usize / 3;
            draws += 1;
        }
        p.set_pipeline(&self.sky);
        p.set_bind_group(0, &group(&self.sky, &[0, 1, 9, 10, 27, 32]), &[]);
        p.draw(0..3, 0..1);
        drop(p);
        let mut p = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Refracted stream and surf"),
            color_attachments: &[color_clear(&targets.hdr)],
            depth_stencil_attachment: depth(&targets.depth),
            ..Default::default()
        });
        p.set_pipeline(&self.background);
        p.set_bind_group(0, &group(&self.background, &[0, 1, 22, 23]), &[]);
        p.draw(0..3, 0..1);
        draws += 1;
        triangles += 1;
        p.set_pipeline(&self.water);
        p.set_index_buffer(self.mesh.slice(..), wgpu::IndexFormat::Uint32);
        p.set_bind_group(
            0,
            &group(&self.water, &[0, 1, 2, 3, 5, 10, 20, 21, 22, 23, 24, 32]),
            &[],
        );
        for (indices, instances) in streams {
            draws += 1;
            triangles += indices.len() / 3 * instances.len();
            p.draw_indexed(indices, 0, instances);
        }
        *stats = Stats {
            visible: base + layers.visible.len() + count,
            total: w.trees.len() + w.tiles.len() * 2 + count,
            triangles,
            draws,
        };
    }
}
