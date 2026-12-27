//! Incremental transfer of material patches and surviving membrane faces.
//! Keep all offsets in vec4 units, exactly representable f32 integers.
use super::{Device, HDR, MOTION, RenderPipeline, RenderScene, Vec3, pipeline};
use xsource::lab::{MAX_CINDERS, MAX_PARCELS, Patch};

pub(super) const BASE: usize = super::WET_END;
const _: () = assert!(BASE == 524163);
const LIGHTS: usize = 8;
const VESSEL: usize = BASE + 1 + LIGHTS;
const START: usize = VESSEL + 8 * 6;
// Six sheets, 28 logs with 56 rings, live gas, sparks and a stream.
pub(super) const END: usize =
    START + 6 * 25 * 23 * 6 + 28 * 561 + 3 * (MAX_PARCELS + MAX_CINDERS + 512);
const _: () = assert!(END < 1 << 24);

pub(super) struct Materials {
    pub textile: RenderPipeline,
    pub shadow: RenderPipeline,
    pub liquid: RenderPipeline,
    pub plume: RenderPipeline,
    pub cloth: std::ops::Range<u32>,
    pub tanks: u32,
    pub particles: std::ops::Range<u32>,
}
fn state(p: &Patch) -> [f32; 4] {
    [
        p.temp_c,
        p.integrity(),
        (p.saturation() + 0.93 * p.oil_fraction()).min(1.),
        (p.output.ember_w / (p.area_m2 * 173_000.)).min(1.),
    ]
}
impl Materials {
    pub fn new(device: &Device, module: &wgpu::ShaderModule) -> Self {
        Self {
            textile: pipeline(
                device,
                module,
                "fabric_vertex",
                Some("fabric_fragment"),
                &[HDR, MOTION],
                true,
            ),
            shadow: pipeline(device, module, "fabric_shadow", None, &[], true),
            liquid: pipeline(
                device,
                module,
                "tank_vertex",
                Some("tank_fragment"),
                &[HDR],
                true,
            ),
            plume: pipeline(
                device,
                module,
                "plume_vertex",
                Some("plume_fragment"),
                &[HDR],
                true,
            ),
            cloth: 0..0,
            tanks: 0,
            particles: 0..0,
        }
    }

    pub fn update(&mut self, frame: RenderScene<'_>, data: &mut [[f32; 4]]) -> usize {
        self.cloth = 0..0;
        self.tanks = 0;
        self.particles = 0..0;
        data[BASE] = [0.; 4];
        let Some(sim) = frame.simulation else {
            return BASE + 1;
        };
        let Some(camp) = sim.coast.as_ref().and_then(|c| c.camp.as_ref()) else {
            return BASE + 1;
        };
        let alpha = sim.interpolation_alpha();
        let item = |id: usize| super::HEADER + id * 3;
        let mut lights = [(Vec3::ZERO, 0_f32); LIGHTS];
        for source in &camp.air.sources {
            let at = source.p + Vec3::Z * 0.095;
            let mut k = 0;
            for (i, (p, energy)) in lights.iter().enumerate() {
                if *energy == 0. || p.distance_squared(at) < 0.22 * 0.22 {
                    k = i;
                    break;
                }
                if lights[k].0.distance_squared(at) > p.distance_squared(at) {
                    k = i;
                }
            }
            let (p, energy) = &mut lights[k];
            *energy += source.watts;
            *p = p.lerp(at, source.watts / *energy);
        }
        let count = lights.iter().filter(|(_, energy)| *energy > 0.).count();
        data[BASE] = [
            u8::from(camp.infrared) as f32,
            count as f32,
            camp.tick as f32 / 60.,
            u8::from(camp.heating) as f32,
        ];
        for (i, (p, energy)) in lights.into_iter().enumerate() {
            data[BASE + 1 + i] = p.extend(energy).to_array();
        }
        for tank in &camp.tanks {
            let i = VESSEL + self.tanks as usize * 6;
            self.tanks += 1;
            data[i] = tank.bottom.extend(tank.level()).to_array();
            data[i + 1] = tank.size.extend(tank.interface()).to_array();
            data[i + 2] = [
                tank.amounts[0] as f32,
                tank.aqueous_density(),
                tank.volume() as f32,
                0.,
            ];
            data[i + 3] = std::array::from_fn(|j| tank.modes[j].amplitude);
            data[i + 4] = [tank.modes[4].amplitude, 0., 0., 0.];
            data[i + 5] = std::array::from_fn(|j| tank.modes[j].velocity);
        }
        let mut cursor = START;
        for log in &camp.logs {
            data[item(log.entity)][3] = cursor as f32;
            data[cursor] = log.half.extend(log.rings as f32).to_array();
            cursor += 1;
            for patch in &log.skin {
                data[cursor] = state(patch);
                cursor += 1;
            }
        }
        let mut sheets = [0; 6];
        for (f, panel) in camp.panels.iter().enumerate() {
            data[item(panel.entity)][3] = -1.;
            let cloth = &panel.cloth;
            sheets[f] = cursor;
            let w = cloth.sheet.columns;
            for (i, n) in cloth.nodes.iter().enumerate() {
                let pos = n.previous.lerp(n.pos, alpha);
                let u = (i % w) as f32 / (w - 1) as f32;
                let v = (i / w) as f32 / (cloth.sheet.rows - 1) as f32;
                data[cursor] = pos.extend(u).to_array();
                data[cursor + 1] = cloth.normal(i).extend(v).to_array();
                data[cursor + 2] = n.previous.extend(n.strain).to_array();
                data[cursor + 3] = state(&n.patch);
                cursor += 4;
            }
        }
        let first = cursor;
        for (f, panel) in camp.panels.iter().enumerate() {
            for [i, j, k] in panel.cloth.triangles() {
                let at = |i| (sheets[f] + i * 4) as f32;
                data[cursor] = [at(i), at(j), at(k), item(panel.entity) as f32];
                cursor += 1;
            }
        }
        self.cloth = first as u32..cursor as u32;
        // Sort translucent elements once on CPU, far to near. The same
        // pipeline accepts water droplets, fire, ash, steam and sparks.
        let mut records =
            Vec::with_capacity(camp.air.gas.len() + camp.drops.len() + camp.air.sparks.len());
        for a in &camp.air.gas {
            records.push([
                a.p.extend(a.radius).to_array(),
                a.v.extend(a.age).to_array(),
                [a.kelvin, a.vapor, a.soot, a.power],
            ]);
        }
        for a in &camp.air.sparks {
            records.push([
                a.p.extend(0.0031).to_array(),
                a.v.extend(a.life).to_array(),
                [-1., a.heat, 0., 0.],
            ]);
        }
        for a in &camp.drops {
            records.push([
                a.p.extend(0.54 * (a.liquid.volume_m3() * 0.239).cbrt())
                    .to_array(),
                a.v.extend(a.age).to_array(),
                [
                    -2.,
                    a.liquid.oil_kg / a.liquid.mass_kg().max(1e-8),
                    a.liquid.salt_kg / a.liquid.mass_kg().max(1e-8),
                    0.,
                ],
            ]);
        }
        let eye = xsource::sim::units::to_meters(sim.camera(63.).pos);
        let distance =
            |x: &[[f32; 4]; 3]| Vec3::from_array([x[0][0], x[0][1], x[0][2]]).distance_squared(eye);
        records.sort_unstable_by(|a, b| distance(b).total_cmp(&distance(a)));
        let first = cursor / 3 + 1;
        cursor = first * 3;
        for record in records {
            data[cursor..cursor + 3].copy_from_slice(&record);
            cursor += 3;
        }
        self.particles = first as u32..(cursor / 3) as u32;
        cursor
    }
}
