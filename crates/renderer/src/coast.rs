//! Dedicated forward passes for the moving strand. Keep the opaque buffers
//! intact while sampling their refraction and reflection on a displaced grid.
mod lab;
mod particles;
pub(crate) mod scans;
use super::{
    Buffer, Camera, DEPTH, Device, Format, HDR, MOTION, Mat4, Options, Queue, RenderPipeline,
    RenderScene, Res, Stats, Targets, TextureView, Vec3, color_clear, depth, geometry, pipeline,
    target,
};
use xsource::{
    Scene,
    coast::{FLOW_HEIGHT, FLOW_WIDTH, Ground, HEIGHT, Sea, WIDTH, ground_from_scene},
};
const LAND: usize = WIDTH * HEIGHT;
const SEA: usize = FLOW_WIDTH * FLOW_HEIGHT;
const HEADER: usize = LAND + 2 * SEA;
const LIMIT: usize = 8192;
// One vec4 of bounds, then two (pores, film) pairs per vec4.
const WET_BASE: usize = particles::END;
const WET_END: usize = WET_BASE + xsource::sim::MAX_WET_SAMPLES / 2 + LIMIT * 2;
const RES: u32 = 352;
const RINGS: u32 = 312;
const _: () = assert!(LAND == 230337 && SEA == 57825);
const SHADER: &str = concat!(
    include_str!("common.wgsl"),
    "\n",
    include_str!("scans.wgsl"),
    "\n",
    include_str!("coast.wgsl"),
    "\n",
    include_str!("water.wgsl"),
    "\n",
    include_str!("grains.wgsl"),
    "\n",
    include_str!("lab.wgsl"),
    "\n",
    include_str!("plume.wgsl")
);

pub(super) fn light_matrix(camera: &Camera, sun: Vec3) -> Mat4 {
    use glam::camera::rh::{proj::directx, view};
    let axis = if sun.z.abs() > 0.98 { Vec3::Y } else { Vec3::Z };
    let view = view::look_to_mat4(Vec3::ZERO, -sun, axis);
    let far = 438.;
    let spacing = 2. * far / 2048.;
    let center = view.transform_point3(camera.pos + camera.forward() * 118.);
    let origin = (center / spacing).round() * spacing;
    directx::orthographic(-far, far, -far, far, 1., 4800.)
        * Mat4::from_translation(-origin - Vec3::Z * 2400.)
        * view
}

pub(super) struct Shore {
    scans: scans::Scans,
    bed: RenderPipeline,
    shadow: RenderPipeline,
    surf: RenderPipeline,
    sky: RenderPipeline,
    field: Buffer,
    data: Vec<[f32; 4]>,
    surface: Vec<[f32; 4]>,
    fallback: (Ground, Sea),
    stamp: Option<(u64, u64, usize)>,
    opaque: Option<([u32; 2], TextureView, TextureView)>,
    grid: Buffer,
    grains: particles::Granules,
    lab: lab::Materials,
}

pub(super) struct Frame<'a> {
    pub d: &'a Device,
    pub q: &'a Queue,
    pub encoder: &'a mut wgpu::CommandEncoder,
    pub geometry: &'a geometry::Geometry,
    pub uniform: &'a Buffer,
    pub shadow: &'a TextureView,
    pub compare: &'a wgpu::Sampler,
    pub linear: &'a wgpu::Sampler,
    pub targets: &'a Targets,
    pub frame: RenderScene<'a>,
    pub o: Options,
    pub stats: &'a mut Stats,
}

impl Shore {
    pub fn new(d: &Device, q: &Queue, s: &Scene, previous: Option<&Self>) -> Self {
        let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Coast"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let bed = pipeline(
            d,
            &module,
            "strand_vertex",
            Some("strand_fragment"),
            &[HDR, MOTION],
            true,
        );
        let shadow = pipeline(d, &module, "vs_shadow", None, &[], true);
        let sky = pipeline(d, &module, "sea_quad", Some("behind"), &[HDR], true);
        let surf = pipeline(
            d,
            &module,
            "wave_vertex",
            Some("wave_fragment"),
            &[HDR],
            true,
        );
        let mut indices = Vec::with_capacity((RES * RINGS * 6) as usize);
        for y in 0..RINGS {
            for x in 0..RES {
                let a = y * (RES + 1) + x;
                let b = a + RES + 1;
                indices.extend([a, a + 1, b, b, a + 1, b + 1]);
            }
        }
        let grid = geometry::buffer(d, "Surf grid", wgpu::BufferUsages::INDEX, &indices);
        let ground = ground_from_scene(s);
        let water = Sea::new(&ground, 0., true);
        let data = vec![[0.; 4]; lab::END];
        let field = geometry::buffer(
            d,
            "Shore SI fields",
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            &data,
        );
        Self {
            scans: previous
                .map(|p| p.scans.clone())
                .unwrap_or_else(|| scans::Scans::new(d, q)),
            bed,
            shadow,
            sky,
            surf,
            field,
            data,
            surface: vec![[0.; 4]; SEA],
            fallback: (ground, water),
            stamp: None,
            opaque: None,
            grid,
            grains: particles::Granules::new(d, &module),
            lab: lab::Materials::new(d, &module),
        }
    }

    fn upload(&mut self, frame: RenderScene<'_>, q: &Queue) {
        let live = frame.simulation.and_then(|s| s.coast.as_ref());
        let (g, w) = match live {
            Some(c) => (&c.ground, &c.water),
            None => (&self.fallback.0, &self.fallback.1),
        };
        let stamp = (
            g.version(),
            frame.simulation.map_or(0, |s| s.tick_count()),
            g.heights().as_ptr() as usize,
        );
        if self.stamp != Some(stamp) {
            for (i, &height) in g.heights().iter().enumerate() {
                let [wet, churn] = g.finish_at(i);
                self.data[i] = [height, wet, churn, g.film_at(i)];
            }
            reconstruct_surface(w, g, &mut self.data[LAND..HEADER], &mut self.surface);
            q.write_buffer(&self.field, 0, bytemuck::cast_slice(&self.data[..HEADER]));
            self.stamp = Some(stamp);
        }
        let mut offset = HEADER;
        let mut next = WET_BASE;
        for (i, e) in frame.scene.entities.iter().take(LIMIT).enumerate() {
            let wet = live
                .and_then(|c| c.immersion.get(i))
                .copied()
                .unwrap_or_default();
            self.data[offset] = [wet.wet, wet.fraction, wet.waterline_m, 0.];
            let material = e.material.or_else(|| {
                frame
                    .scene
                    .meshes
                    .get(e.mesh?)
                    .and_then(|m| m.vertices.first())
                    .map(|v| v.material)
            });
            if let Some(m) = material.and_then(|m| frame.scene.materials.get(m as usize)) {
                self.data[offset + 1] = m.color.extend(m.style as f32).to_array();
            }
            let mut wet_state = 0.;
            if let Some(map) = live.and_then(|c| c.moisture.get(i))
                && map.peak > 0.
                && map.size >= 2
                && next + 1 + map.samples.len().div_ceil(2) <= WET_END
            {
                wet_state = next as f32;
                self.data[next] = map.half.extend(map.size as f32).to_array();
                next += 1;
                for pair in map.samples.chunks(2) {
                    let a = pair[0];
                    let b = pair.get(1).copied().unwrap_or_default();
                    self.data[next] = [a.x, a.y, b.x, b.y];
                    next += 1;
                }
            }
            self.data[offset + 2] = e.scale.extend(wet_state).to_array();
            offset += 3;
        }
        if next > WET_BASE {
            q.write_buffer(
                &self.field,
                (WET_BASE * 16) as u64,
                bytemuck::cast_slice(&self.data[WET_BASE..next]),
            );
        }
        let end = self.lab.update(frame, &mut self.data);
        q.write_buffer(
            &self.field,
            (lab::BASE * 16) as u64,
            bytemuck::cast_slice(&self.data[lab::BASE..end]),
        );
        let end = self.grains.update(frame, &mut self.data);
        if end > particles::BASE {
            q.write_buffer(
                &self.field,
                (particles::BASE * 16) as u64,
                bytemuck::cast_slice(&self.data[particles::BASE..end]),
            );
        }
        q.write_buffer(
            &self.field,
            (HEADER * 16) as u64,
            bytemuck::cast_slice(&self.data[HEADER..offset]),
        );
    }

    pub fn draw(&mut self, f: Frame<'_>) {
        let Frame {
            d,
            q,
            encoder,
            geometry,
            uniform,
            shadow,
            compare,
            linear,
            targets,
            frame,
            o,
            stats,
        } = f;
        self.upload(frame, q);
        let size = targets.internal_size;
        if self.opaque.as_ref().is_none_or(|(s, ..)| *s != size) {
            let make = |format: Format| {
                target(d, format, size, wgpu::TextureUsages::empty())
                    .create_view(&Default::default())
            };
            self.opaque = Some((size, make(HDR), make(DEPTH)));
        }
        let (_, color, z) = self.opaque.as_ref().unwrap();
        let group = |pipe: &RenderPipeline, bindings: &[u32]| {
            let resources = [
                uniform.as_entire_binding(),
                self.field.as_entire_binding(),
                Res::TextureView(shadow),
                Res::Sampler(compare),
                Res::TextureView(color),
                Res::TextureView(z),
                Res::Sampler(linear),
                Res::TextureView(&self.scans.sand[0]),
                Res::TextureView(&self.scans.sand[1]),
                Res::TextureView(&self.scans.sand[2]),
                Res::TextureView(&self.scans.objects[0]),
                Res::TextureView(&self.scans.objects[1]),
                Res::TextureView(&self.scans.objects[2]),
                Res::Sampler(&self.scans.sampler),
            ];
            let entries: Vec<_> = bindings
                .iter()
                .map(|&binding| wgpu::BindGroupEntry {
                    binding,
                    resource: resources[binding as usize].clone(),
                })
                .collect();
            d.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Coast"),
                layout: &pipe.get_bind_group_layout(0),
                entries: &entries,
            })
        };
        if o.shadows {
            let bind = group(&self.shadow, &[0, 1]);
            let mut p = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Sand and stone shadows"),
                color_attachments: &[],
                depth_stencil_attachment: depth(shadow),
                ..Default::default()
            });
            p.set_pipeline(&self.shadow);
            p.set_bind_group(0, &bind, &[]);
            geometry.draw(&mut p, geometry::Layer::Shadow);
            if !self.lab.cloth.is_empty() {
                p.set_pipeline(&self.lab.shadow);
                p.set_bind_group(0, &group(&self.lab.shadow, &[0, 1]), &[]);
                p.draw(0..3, self.lab.cloth.clone());
            }
            self.grains
                .draw(&mut p, &group(self.grains.bind(true), &[0, 1]), true);
        }
        {
            let bind = group(&self.bed, &[0, 1, 2, 3, 7, 8, 9, 10, 11, 12, 13]);
            let mut p = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Wet and dry surfaces"),
                color_attachments: &[color_clear(color), color_clear(&targets.motion)],
                depth_stencil_attachment: depth(z),
                ..Default::default()
            });
            p.set_pipeline(&self.bed);
            p.set_bind_group(0, &bind, &[]);
            geometry.draw(&mut p, geometry::Layer::World);
            if !self.lab.cloth.is_empty() {
                p.set_pipeline(&self.lab.textile);
                p.set_bind_group(
                    0,
                    &group(&self.lab.textile, &[0, 1, 2, 3, 10, 11, 12, 13]),
                    &[],
                );
                p.draw(0..3, self.lab.cloth.clone());
                stats.triangles += self.lab.cloth.len();
                stats.draws += 1;
            }
            self.grains.draw(
                &mut p,
                &group(self.grains.bind(false), &[0, 1, 2, 3]),
                false,
            );
        }
        let back = group(&self.sky, &[0, 1, 4, 5]);
        let water = group(&self.surf, &[0, 1, 2, 3, 4, 5, 6]);
        let mut p = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Sky, underwater volume and surf"),
            color_attachments: &[color_clear(&targets.hdr)],
            depth_stencil_attachment: depth(&targets.depth),
            ..Default::default()
        });
        p.set_pipeline(&self.sky);
        p.set_bind_group(0, &back, &[]);
        p.draw(0..3, 0..1);
        p.set_pipeline(&self.surf);
        p.set_bind_group(0, &water, &[]);
        p.set_index_buffer(self.grid.slice(..), wgpu::IndexFormat::Uint32);
        p.draw_indexed(0..RES * RINGS * 6, 0, 0..1);
        if self.lab.tanks > 0 {
            p.set_pipeline(&self.lab.liquid);
            p.set_bind_group(0, &group(&self.lab.liquid, &[0, 1, 2, 3, 4, 5, 6]), &[]);
            p.draw(0..24 * 24 * 6, 0..self.lab.tanks);
            stats.triangles += self.lab.tanks as usize * 24 * 24 * 2;
            stats.draws += 1;
        }
        if !self.lab.particles.is_empty() {
            p.set_pipeline(&self.lab.plume);
            p.set_bind_group(0, &group(&self.lab.plume, &[0, 1, 4, 5]), &[]);
            p.draw(0..6, self.lab.particles.clone());
            stats.triangles += self.lab.particles.len() * 2;
            stats.draws += 1;
        }
        stats.draws += 2;
        stats.triangles += (RES * RINGS * 2 + 1) as usize;
    }
}

// Extend the free surface into dry obstacle cells before tessellation. Their
// stored level includes the stone itself. Joining it directly to the wet
// neighbours produced steep triangular curtains around the waterline.
fn reconstruct_surface(w: &Sea, g: &Ground, dst: &mut [[f32; 4]], scratch: &mut [[f32; 4]]) {
    let (a, flow) = dst.split_at_mut(SEA);
    for i in 0..SEA {
        let s = w.sample_at(i);
        let rock = w.solid_thickness(i);
        let bed = g.heights()[(i / FLOW_WIDTH * WIDTH + i % FLOW_WIDTH) * 2];
        let confidence = (s.depth * 165.).min(1.);
        let weight = if rock > 0.004 {
            confidence * (s.depth / (rock + 0.001)).min(1.)
        } else {
            1.
        };
        let surface = if s.depth < 0.0002 {
            bed - 0.008
        } else {
            s.surface
        };
        a[i] = [surface, weight, s.foam, s.sediment];
        flow[i] = [s.velocity.x, s.velocity.y, bed, s.depth];
    }
    let filter = |input: &[[f32; 4]], output: &mut [[f32; 4]]| {
        output[..FLOW_WIDTH].copy_from_slice(&input[..FLOW_WIDTH]);
        output[SEA - FLOW_WIDTH..].copy_from_slice(&input[SEA - FLOW_WIDTH..]);
        for i in FLOW_WIDTH..SEA - FLOW_WIDTH {
            let [h, k, f, c] = input[i];
            if i % FLOW_WIDTH == 0 || i % FLOW_WIDTH == FLOW_WIDTH - 1 {
                output[i] = input[i];
                continue;
            }
            let mut height = h * k * 2.;
            let mut sum = k * 2.;
            let mut foam = f * 2.;
            for j in [i - 1, i + 1, i - FLOW_WIDTH, i + FLOW_WIDTH] {
                let [z, w, bubbles, _] = input[j];
                height += z * w;
                sum += w;
                foam += bubbles;
            }
            output[i] = if sum > 0.00001 {
                [height / sum, (sum * 0.26).min(1.), foam * (1. / 6.), c]
            } else {
                [h, 0., 0., c]
            };
        }
    };
    for _ in 0..2 {
        filter(a, scratch);
        filter(scratch, a);
    }
    for i in 0..SEA {
        let thickness = a[i][0] - flow[i][2];
        let wet = flow[i][3] > 0.0001
            || ((FLOW_WIDTH..SEA - FLOW_WIDTH).contains(&i)
                && [i - 1, i + 1, i + FLOW_WIDTH, i - FLOW_WIDTH]
                    .iter()
                    .any(|&j| flow[j][3] > 0.0002));
        a[i][1] = if wet { thickness.max(0.) } else { 0. };
        if !wet && w.solid_thickness(i) < 0.001 && thickness > 0. {
            a[i][0] = flow[i][2] - 0.008;
        }
        // The bed scratch component is now available to shade residual
        // bubbles on sand even after the wet front leaves the cell.
        flow[i][2] = w.stranded_foam(i);
        flow[i][3] = w.visible_residue_at(i);
    }
}

#[test]
fn validate_beach_passes() {
    use wgpu::naga::{
        self,
        valid::{Capabilities, ValidationFlags, Validator},
    };
    let module = naga::front::wgsl::parse_str(SHADER)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(SHADER)));
    Validator::new(ValidationFlags::all(), Capabilities::all())
        .validate(&module)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(SHADER)));
}
