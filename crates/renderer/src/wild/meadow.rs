//! Procedural tapered blades rooted in the terrain. Each level drops entire
//! stems and segments, retaining the same seeds for the surviving blades.
use super::{
    Buffer, Device, HDR, Landscape, MOTION, Pod, Queue, RenderPipeline, Usage, Vec2, Vec3,
    Zeroable, buffer, pipeline,
};
use std::collections::BTreeMap;
use std::ops::Range;
use xsource::{sim::Wilderness, wild::Tuft};
mod sward;
const CAPACITY: usize = 195_000;
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct Stem {
    origin: [f32; 4],
    shape: [f32; 4],
    state: [f32; 4],
}
pub(super) struct Meadow {
    patches: BTreeMap<(i32, i32), Vec<Tuft>>,
    swaths: Option<sward::Sward>,
    slots: [Vec<Stem>; 6],
    pub instances: Buffer,
    pub indices: Buffer,
    pub ranges: [Range<u32>; 6],
    pub sward: RenderPipeline,
    pub sward_shadow: RenderPipeline,
    pub visible: RenderPipeline,
    pub shadow: RenderPipeline,
}
impl Meadow {
    pub fn new(d: &Device, shader: &wgpu::ShaderModule, photos: bool) -> Self {
        let mut indices = vec![];
        let ranges = [(14, 1), (8, 2), (5, 4)].map(|(count, step)| {
            let start = indices.len() as u32;
            for k in 0..count {
                let mut row = k * 9;
                while row < k * 9 + 8 {
                    let top = row + 2 * step;
                    indices.extend([row, row + 1, top]);
                    if top < k * 9 + 8 {
                        indices.extend([top, row + 1, top + 1]);
                    }
                    row = top;
                }
            }
            start..indices.len() as u32
        });
        let cutouts = sward::indices(&mut indices);
        let [a, b, c] = ranges;
        let [leaves, near, far] = cutouts;
        let ranges = [a, b, c, leaves, near, far];
        Self {
            swaths: photos.then(sward::Sward::default),
            sward: pipeline(
                d,
                shader,
                "wild_sward",
                Some("sward_lit"),
                &[HDR, MOTION],
                true,
            ),
            sward_shadow: pipeline(
                d,
                shader,
                "wild_shadow_sward",
                Some("sward_alpha"),
                &[],
                true,
            ),
            instances: d.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Grass tussocks"),
                size: (CAPACITY * size_of::<Stem>()) as u64,
                usage: Usage::STORAGE | Usage::COPY_DST,
                mapped_at_creation: false,
            }),
            indices: buffer(d, "Tapered blades", Usage::INDEX, &indices),
            ranges,
            visible: pipeline(
                d,
                shader,
                "wild_grass",
                Some("grass_lit"),
                &[HDR, MOTION],
                true,
            ),
            shadow: pipeline(d, shader, "wild_shadow_grass", None, &[], true),
            patches: Default::default(),
            slots: Default::default(),
        }
    }
    pub fn upload(
        &mut self,
        q: &Queue,
        w: &Landscape,
        eye: Vec3,
        state: Option<&Wilderness>,
        inside: impl Fn(Vec3, f32) -> bool,
    ) -> [Range<u32>; 6] {
        let center = (eye.truncate() / 4.).floor().as_ivec2();
        self.patches
            .retain(|&(x, y), _| (x - center.x).abs() <= 15 && (y - center.y).abs() <= 15);
        for slot in &mut self.slots {
            slot.clear();
        }
        for y in center.y - 14..=center.y + 14 {
            for x in center.x - 14..=center.x + 14 {
                let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5) * 4.;
                let ground = w.at(p);
                let delta = p.extend(ground.h) - eye;
                if delta.length_squared() > 56. * 56. || !inside(delta, 5.1) {
                    continue;
                }
                let patch = self.patches.entry((x, y)).or_insert_with(|| {
                    let mut plants = Vec::new();
                    w.tufts(x, y, |a| plants.push(a));
                    w.litter(x, y, |a| plants.push(a));
                    plants
                });
                let scars = state.map(|s| s.burn_marks(p, 2.)).unwrap_or_default();
                for herb in patch.iter() {
                    let root = herb.root;
                    if scars.iter().any(|b| {
                        b.truncate().distance_squared(root.truncate())
                            < (b.z * (0.9 + 0.38 * herb.seed)).powi(2)
                    }) {
                        continue;
                    }
                    let delta = root - eye;
                    let d = delta.length();
                    if herb.kind == 4 {
                        let fade = ((14. - d) / 5.).clamp(0., 1.);
                        if fade < 0.1 || !inside(delta, 0.61) {
                            continue;
                        }
                        let soil = state.and_then(|s| s.shore.as_deref());
                        if let Some(s) = soil
                            && s.contains(root.truncate())
                            && s.ground.disturbed(s.local(root.truncate()))
                        {
                            continue;
                        }
                        self.slots[0].push(Stem {
                            origin: root.extend(herb.height * fade).to_array(),
                            shape: [herb.seed, herb.color, herb.shade, 4.],
                            state: [0.; 4],
                        });
                        continue;
                    }
                    let fine = matches!(herb.kind, 1 | 3 | 5);
                    let cutoff = if herb.kind == 5 {
                        19.
                    } else if fine {
                        42.
                    } else {
                        53.
                    };
                    if d > cutoff || !inside(delta, herb.height + 0.16) {
                        continue;
                    }
                    let choice = (herb.seed * 79.316).fract();
                    let shifted = d * (0.78 + 0.39 * choice);
                    let level =
                        usize::from(shifted > 8.5) + usize::from(shifted > 19.5 && herb.kind != 5);
                    let fade = ((cutoff - d) * 0.12).clamp(0., 1.);
                    let lod_drop = if fine {
                        ((d - 8.) * 0.022).clamp(0., 0.51)
                    } else {
                        ((d - 9.) * 0.023).clamp(0., 0.83)
                    };
                    let retention = ((choice - lod_drop) * 10. + 0.5).clamp(0., 1.);
                    if retention <= 0. {
                        continue;
                    }
                    let mut root = root;
                    let mut bend = Vec2::ZERO;
                    let mut wet = 0.;
                    if let Some(s) = state
                        && d < 15.
                    {
                        if s.bent_plants() > 0 && d < 10. {
                            bend = s.bend(root.truncate());
                        }
                        if let Some(zone) = s.shore.as_ref().filter(|z| z.contains(root.truncate()))
                        {
                            let p = root.truncate();
                            if zone.ground.disturbed(zone.local(p)) {
                                continue;
                            }
                            root.z = zone.elevation(p) - 0.017;
                            let water = zone.water_at(p);
                            let depth = water.depth;
                            if depth > 0.004 {
                                let sub = (depth / herb.height).min(1.);
                                bend += water.velocity.clamp_length_max(1.63) * 0.49 * sub;
                                wet = sub;
                            }
                        }
                    }
                    let h = herb.height * fade * retention;
                    if h < 0.021 {
                        continue;
                    }
                    // When a photographic bank is available, reuse the planted
                    // roots and the very same deflection from the simulation.
                    // Keep the ribbon version for worlds without this bank.
                    if herb.kind == 1 && self.swaths.is_some() {
                        let group = if herb.shade < 0.39 {
                            56
                        } else if herb.color < 0.574 {
                            60
                        } else {
                            48
                        };
                        let leaf = group + ((herb.seed * 4.) as u32).min(3);
                        self.slots[3].push(Stem {
                            origin: (root - Vec3::Z * 0.020)
                                .extend(h * (0.61 + 0.29 * choice))
                                .to_array(),
                            shape: [
                                herb.seed,
                                herb.color * (1. - 0.49 * wet),
                                herb.shade,
                                leaf as f32,
                            ],
                            state: [bend.x, bend.y, 0.239, d],
                        });
                        continue;
                    }
                    self.slots[level].push(Stem {
                        origin: root.extend(h).to_array(),
                        shape: [herb.seed, herb.color, herb.shade, herb.kind as f32],
                        state: [bend.x, bend.y, level as f32, wet],
                    });
                }
            }
        }
        if let Some(layer) = self.swaths.as_mut() {
            layer.gather(w, eye, state, &inside, &mut self.slots[3..]);
        }
        let mut base = 0;
        std::array::from_fn(|i| {
            let slot = &mut self.slots[i];
            slot.truncate(CAPACITY - base);
            let start = base;
            if !slot.is_empty() {
                q.write_buffer(
                    &self.instances,
                    (base * size_of::<Stem>()) as u64,
                    bytemuck::cast_slice(slot),
                );
                base += slot.len();
            }
            start as u32..base as u32
        })
    }
}
