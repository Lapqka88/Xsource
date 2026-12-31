//! Transparent world-space effects, between opaque scene depth and equipment.
use super::*;
use xsource::sim::{
    ballistics::Effect,
    units::{to_hammer, to_meters},
};

pub(super) fn lights(sim: &Simulation) -> impl Iterator<Item = (Vec3, f32, Vec3)> + '_ {
    let flash = sim
        .ordnance
        .particles
        .iter()
        .rev()
        .filter(|m| m.kind == Effect::Shock)
        .map(|m| {
            (
                to_hammer(m.pos + Vec3::Z),
                to_hammer(m.radius * 12.),
                Vec3::new(13., 5.3, 1.48) * (1. - m.age / m.life).powi(3),
            )
        });
    let fire = sim.ordnance.fires.iter().map(|f| {
        (
            to_hammer(f.pos + Vec3::Z * 0.68),
            to_hammer(4.6),
            Vec3::new(2.2, 0.82, 0.19) * f.heat * (1. + 0.11 * (f.age * 25.).sin()),
        )
    });
    let timber = sim.structures.burning().map(|(p, heat)| {
        (
            to_hammer(p + Vec3::Z * 0.22),
            to_hammer(2.4),
            Vec3::new(1.9, 0.64, 0.16) * heat * (1. + 0.10 * (sim.time * 31. + p.y).sin()),
        )
    });
    flash.chain(timber.take(2)).chain(fire).take(4)
}
pub(super) struct Effects {
    pass: RenderPipeline,
    particles: Buffer,
    field: TextureView,
    linear: wgpu::Sampler,
    order: Vec<(u32, usize)>,
    upload: Vec<[f32; 4]>,
}
impl Effects {
    pub fn new(d: &Device, q: &Queue, module: &wgpu::ShaderModule) -> Self {
        Self {
            field: turbulence(d, q),
            linear: d.create_sampler(&wgpu::SamplerDescriptor {
                address_mode_u: wgpu::AddressMode::Repeat,
                address_mode_v: wgpu::AddressMode::Repeat,
                address_mode_w: wgpu::AddressMode::Repeat,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            order: Vec::new(),
            upload: Vec::new(),
            pass: pipeline(
                d,
                module,
                "burst_vertex",
                Some("burst_fragment"),
                &[HDR],
                false,
            ),
            particles: geometry::buffer(
                d,
                "Ballistic effects",
                wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                &[[0f32; 12]; 3072 + xsource::sim::ballistics::MAX_DECALS],
            ),
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        d: &Device,
        q: &Queue,
        encoder: &mut wgpu::CommandEncoder,
        t: &Targets,
        u: &Buffer,
        sim: &Simulation,
        scene: &xsource::Scene,
        frame: &Uniform,
    ) {
        let eye = to_meters(Vec3::from_slice(&frame.eye));
        let planes = geometry::planes(Mat4::from_cols_array_2d(&frame.vp));
        let visible = |p, r| geometry::visible(&planes, to_hammer(p), Vec3::splat(to_hammer(r)));
        let order = &mut self.order;
        order.clear();
        let mut distort = false;
        for (i, m) in sim.ordnance.particles.iter().take(3072).enumerate() {
            if m.radius <= 0. || m.life <= 0. || !m.pos.is_finite() {
                continue;
            }
            // Conservative world bounds for the shader's maximum expansion,
            // lifted flame centres and the entire swept streak, in metres.
            let r = m.radius;
            let reach = match m.kind {
                Effect::Smoke | Effect::Dust => r * 3.12,
                Effect::Steam | Effect::Flame => r * 5.3,
                Effect::Shock => r * 7.13,
                Effect::Trace => r + m.velocity.length() * 1.02,
                Effect::Drop | Effect::Spark => r + m.velocity.length() * 0.01,
                Effect::Clod | Effect::Ember => r,
            };
            if !visible(m.pos, reach) {
                continue;
            }
            distort |= matches!(m.kind, Effect::Flame | Effect::Shock | Effect::Trace);
            order.push((!m.pos.distance_squared(eye).to_bits(), i));
        }
        order.sort_unstable();
        let data = &mut self.upload;
        data.clear();
        for m in sim
            .ordnance
            .decals
            .iter()
            .take(xsource::sim::ballistics::MAX_DECALS)
        {
            let Some((center, normal, tangent)) = m.pose(scene, sim) else {
                continue;
            };
            if center.distance_squared(eye) > 80. * 80. || !visible(center, m.radius) {
                continue;
            }
            data.push(center.extend(m.radius).to_array());
            data.push(normal.extend(m.kind as u8 as f32).to_array());
            data.push(tangent.extend(m.opacity).to_array());
        }
        for &(_, i) in order.iter() {
            let m = &sim.ordnance.particles[i];
            data.push(m.pos.extend(m.radius).to_array());
            data.push(m.velocity.extend(m.kind as u8 as f32).to_array());
            let thermal = if matches!(m.kind, Effect::Smoke | Effect::Flame) {
                sim.ordnance.air_at(m.pos).1
            } else {
                0.
            };
            data.push([m.age, m.age / m.life, m.seed, thermal]);
        }
        if data.is_empty() {
            return;
        }
        let copy = if distort && frame.effects[1] > 0. {
            let copy = t.heat_source.get_or_init(|| {
                target(d, HDR, t.internal_size, wgpu::TextureUsages::COPY_DST)
                    .create_view(&Default::default())
            });
            encoder.copy_texture_to_texture(
                t.hdr.texture().as_image_copy(),
                copy.texture().as_image_copy(),
                t.hdr.texture().size(),
            );
            copy
        } else {
            // Binding 5 is unused for non-refractive draws. Reuse an existing
            // read-only colour view rather than allocating another HDR target.
            &t.history[t.history_idx]
        };
        q.write_buffer(&self.particles, 0, bytemuck::cast_slice(data));
        let group = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Ballistic effects"),
            layout: &self.pass.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: u.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: self.particles.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: Res::TextureView(&t.depth),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: Res::TextureView(&self.field),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: Res::Sampler(&self.linear),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: Res::TextureView(copy),
                },
            ],
        });
        let mut p = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Smoke and projectiles"),
            color_attachments: &[color_clear(&t.hdr).map(|mut a| {
                a.ops.load = wgpu::LoadOp::Load;
                a
            })],
            ..Default::default()
        });
        p.set_pipeline(&self.pass);
        p.set_bind_group(0, &group, &[]);
        p.draw(0..6, 0..(data.len() / 3) as u32);
    }
}

// Tileable value noise. Precompute four octaves once, then trilinearly
// interpolate in the parcel's 3D coordinates on the device.
fn turbulence(d: &Device, q: &Queue) -> TextureView {
    use wgpu::util::DeviceExt;
    const SIDE: usize = 64;
    let mut data = Vec::with_capacity(SIDE.pow(3));
    for i in 0..SIDE.pow(3) {
        let mut value = 0.;
        for (period, weight) in [(4, 0.49), (8, 0.28), (16, 0.15), (32, 0.08)] {
            let p = glam::Vec3::new(
                (i % SIDE) as f32,
                ((i / SIDE) % SIDE) as f32,
                (i / (SIDE * SIDE)) as f32,
            ) * (period as f32 / SIDE as f32);
            let a = p.as_uvec3();
            let f = p.fract();
            let t = f * f * (3. - 2. * f);
            let mut corner = 0.;
            for k in 0..8 {
                let bit = glam::UVec3::new(k & 1, (k >> 1) & 1, k >> 2);
                let index = (a + bit) % period;
                let w = glam::Vec3::select(bit.cmpeq(glam::UVec3::ONE), t, glam::Vec3::ONE - t);
                let h = xsource::wild::hash(0x4251 + index.z, index.x as i32, index.y as i32);
                corner += w.x * w.y * w.z * xsource::wild::unit(h);
            }
            value += weight * corner;
        }
        data.push((255. * value) as u8);
    }
    d.create_texture_with_data(
        q,
        &wgpu::TextureDescriptor {
            label: Some("Smoke density"),
            size: wgpu::Extent3d {
                width: 64,
                height: 64,
                depth_or_array_layers: 64,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        &data,
    )
    .create_view(&Default::default())
}
