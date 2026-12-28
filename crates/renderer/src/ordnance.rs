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
}
impl Effects {
    pub fn new(d: &Device, module: &wgpu::ShaderModule) -> Self {
        Self {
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
        &self,
        d: &Device,
        q: &Queue,
        encoder: &mut wgpu::CommandEncoder,
        t: &Targets,
        u: &Buffer,
        sim: &Simulation,
        scene: &xsource::Scene,
        eye: Vec3,
    ) {
        let eye = to_meters(eye);
        let mut order = sim.ordnance.particles.iter().take(3072).collect::<Vec<_>>();
        order.sort_by_cached_key(|m| std::cmp::Reverse(m.pos.distance_squared(eye).to_bits()));
        let mut data = Vec::with_capacity((order.len() + sim.ordnance.decals.len()) * 3);
        for m in sim
            .ordnance
            .decals
            .iter()
            .take(xsource::sim::ballistics::MAX_DECALS)
        {
            let Some((center, normal, tangent)) = m.pose(scene, sim) else {
                continue;
            };
            if center.distance_squared(eye) > 80. * 80. {
                continue;
            }
            data.push(center.extend(m.radius).to_array());
            data.push(normal.extend(m.kind as u8 as f32).to_array());
            data.push(tangent.extend(m.opacity).to_array());
        }
        for m in order {
            data.push(m.pos.extend(m.radius).to_array());
            data.push(m.velocity.extend(m.kind as u8 as f32).to_array());
            data.push([m.age, m.age / m.life, m.seed, 0.]);
        }
        q.write_buffer(&self.particles, 0, bytemuck::cast_slice(&data));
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
