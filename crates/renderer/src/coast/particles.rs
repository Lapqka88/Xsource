//! Transient grains are separate from the slow-changing world geometry.
use super::{Device, HDR, MOTION, RenderPipeline, RenderScene, Vec3, pipeline};
use xsource::sim::units::to_meters;

pub(super) const BASE: usize = super::HEADER + super::LIMIT * 3;
pub(super) const CAPACITY: usize = 2048;
pub(super) const END: usize = BASE + CAPACITY * 3;
const _: () = assert!(BASE == 370563);

pub(super) struct Granules {
    surface: RenderPipeline,
    shadow: RenderPipeline,
    count: [u32; 3],
}

impl Granules {
    pub fn new(device: &Device, module: &wgpu::ShaderModule) -> Self {
        Self {
            surface: pipeline(
                device,
                module,
                "grain_vertex",
                Some("grain_fragment"),
                &[HDR, MOTION],
                true,
            ),
            shadow: pipeline(device, module, "grain_shadow", None, &[], true),
            count: [0; 3],
        }
    }

    pub fn update(&mut self, frame: RenderScene<'_>, data: &mut [[f32; 4]]) -> usize {
        self.count = [0; 3];
        let Some(coast) = frame.simulation.and_then(|s| s.coast.as_ref()) else {
            return BASE;
        };
        let grains = &coast.grains;
        let mut i = BASE;
        let mut push = |kind: usize,
                        position: Vec3,
                        radius: f32,
                        axis: Vec3,
                        wet: f32,
                        seed: f32,
                        span: [usize; 2]| {
            if i >= END || radius < 1e-5 {
                return;
            }
            data[i] = position.extend(radius).to_array();
            data[i + 1] = axis.extend(wet).to_array();
            data[i + 2] = [kind as f32, seed, span[0] as f32, span[1] as f32];
            i += 3;
            self.count[kind] += 1;
        };
        if grains.hand_m3 > 0. {
            push(
                0,
                grains.palm,
                grains.radius_m(),
                Vec3::Z,
                grains.wet,
                0.26,
                [0; 2],
            );
        }
        // Each cap blends only with deposits on the same body. Use the same
        // range in the shadow pass so that the soft shoulder casts a shadow.
        let mut spots: Vec<_> = grains
            .coats
            .iter()
            .filter(|s| s.radius_m() >= 1e-5)
            .collect();
        spots.sort_by_key(|s| s.entity);
        let mut start = usize::from(grains.hand_m3 > 0.);
        for group in spots.chunk_by(|a, b| a.entity == b.entity) {
            let span = [start, start + group.len()];
            start += group.len();
            for patch in group {
                let transform = frame.transform(patch.entity);
                let (_, rotation, origin) = transform.to_scale_rotation_translation();
                let position = to_meters(origin) + rotation * patch.local;
                push(
                    1,
                    position,
                    patch.radius_m(),
                    rotation * patch.normal,
                    patch.wet,
                    patch.seed,
                    span,
                );
            }
        }
        for g in &grains.falling {
            let alpha = frame.simulation.unwrap().interpolation_alpha();
            let position = g.position - g.velocity * (1. - alpha) / 60.;
            push(
                2,
                position,
                (g.volume_m3 * 0.23873).cbrt(),
                g.velocity,
                g.wet,
                g.seed,
                [0; 2],
            );
        }
        i
    }

    pub fn bind(&self, shadow: bool) -> &RenderPipeline {
        if shadow { &self.shadow } else { &self.surface }
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, bg: &wgpu::BindGroup, shadow: bool) {
        if self.count == [0; 3] {
            return;
        }
        pass.set_pipeline(self.bind(shadow));
        pass.set_bind_group(0, bg, &[]);
        let mut first = 0;
        for (i, &n) in self.count.iter().enumerate() {
            let vertices = [48 * 32 * 6, 16 * 10 * 6, 24 * 6][i];
            if n > 0 {
                pass.draw(0..vertices, first..first + n);
            }
            first += n;
        }
    }
}
