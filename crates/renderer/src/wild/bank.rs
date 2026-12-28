//! Stream the actual two-resolution solver fields. Store heights relative to
//! the window's vertical datum so low ripples also survive at high altitude.
use super::{Item, Usage};
use glam::Vec2;
use wgpu::{Buffer, Device, Queue};
use xsource::{
    coast::{CELL, EXTENT, FLOW_HEIGHT, FLOW_WIDTH, HEIGHT, WIDTH},
    sim::{Waves, Wilderness},
};
const SOIL: usize = WIDTH * HEIGHT;
const LIQUID: usize = FLOW_WIDTH * FLOW_HEIGHT;
const SAND: usize = SOIL + LIQUID * 2;
const MATERIAL: usize = SAND + 1026 + 4096 * 2;
// The last section in shore_data is independent of the moving detail
// patch. One vec4 header, a 256 x 256 packed slot directory for 8192 m,
// then one [elevation delta, vx, vy, foam] per occupied cell.
const WAVES: usize = MATERIAL + SOIL.div_ceil(4);
const PAGES: usize = WAVES + 1 + 256 * 256 / 4;
const AREA: usize = Waves::SIDE * Waves::SIDE;
const ASH: usize = PAGES + Waves::MAX_PAGES * AREA;
const LEN: usize = ASH + 1 + 256 * 256 / 4;
const _: () = assert!(ASH == 691319);
const _: () = assert!(WAVES == 412790 && Waves::SIDE == 32);
pub(super) struct Bank {
    pub buffer: Buffer,
    data: Vec<[f32; 4]>,
}
impl Bank {
    pub fn new(d: &Device) -> Self {
        let buffer = d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Intertidal soil, flow and parcels"),
            size: (LEN * 16) as u64,
            usage: Usage::STORAGE | Usage::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            buffer,
            data: vec![[0.; 4]; LEN],
        }
    }
    fn ash(&mut self, q: &Queue, state: Option<&Wilderness>, eye: Vec2) {
        let offset = (16 * ASH) as u64;
        let origin = (eye / 4.).round() * 4. - Vec2::splat(32.);
        if let Some(w) = state.filter(|w| !w.burns.is_empty()) {
            self.data[ASH] = [origin.x, origin.y, 1., 0.];
            self.data[ASH + 1..].fill([0.; 4]);
            let lower = ((origin.x as i32) - 3, i32::MIN);
            let upper = ((origin.x as i32) + 67, i32::MAX);
            for b in w.burns.range(lower..=upper).map(|(_, b)| *b) {
                let mid = (b.truncate() - origin) * 4.;
                let r = b.z * 4.;
                let lo = (mid - Vec2::splat(r)).floor().as_ivec2();
                let hi = (mid + Vec2::splat(r)).ceil().as_ivec2();
                for y in lo.y.max(0)..=hi.y.min(255) {
                    for x in lo.x.max(0)..=hi.x.min(255) {
                        let k = (y * 256 + x) as usize;
                        let p = &mut self.data[ASH + 1 + k / 4][k % 4];
                        *p = p.max(1. - mid.distance(Vec2::new(x as f32, y as f32)) / r);
                    }
                }
            }
            q.write_buffer(
                &self.buffer,
                offset,
                bytemuck::cast_slice(&self.data[ASH..]),
            );
        } else if self.data[ASH][2] > 0. {
            self.data[ASH] = [0.; 4];
            q.write_buffer(&self.buffer, offset, bytemuck::bytes_of(&self.data[ASH]));
        }
    }
    pub fn upload(&mut self, q: &Queue, state: Option<&Wilderness>, eye: Vec2) -> ([f32; 4], u32) {
        self.ash(q, state, eye);
        let count = state.map_or(0, |w| w.waves.active_pages());
        if count > 0 {
            self.data[WAVES + 1..PAGES].fill([0.; 4]);
            let mut slot = 0;
            state.unwrap().waves.visit(|(x, y), cells| {
                let address = ((y + 128) * 256 + x + 128) as usize;
                self.data[WAVES + 1 + address / 4][address % 4] = (slot + 1) as f32;
                let start = PAGES + slot * AREA;
                self.data[start..start + AREA].copy_from_slice(cells);
                slot += 1;
            });
            self.data[WAVES] = [count as f32, 0., 0., 0.];
            q.write_buffer(
                &self.buffer,
                (16 * WAVES) as u64,
                bytemuck::cast_slice(&self.data[WAVES..PAGES + count * AREA]),
            );
        } else if self.data[WAVES][0] > 0. {
            self.data[WAVES] = [0.; 4];
            q.write_buffer(
                &self.buffer,
                (16 * WAVES) as u64,
                bytemuck::bytes_of(&self.data[WAVES]),
            );
        }
        let Some(w) = state else { return ([0.; 4], 0) };
        let origin = if let Some(s) = w.shore.as_ref() {
            for (i, &height) in s.ground.heights().iter().enumerate() {
                let [wet, churn] = s.ground.finish_at(i);
                self.data[i] = [height, wet, churn, s.ground.film_at(i)];
            }
            for i in 0..LIQUID {
                let a = s.water.sample_at(i);
                self.data[SOIL + i] = [a.surface, a.depth, a.foam, a.sediment];
                self.data[SOIL + LIQUID + i] = [
                    a.velocity.x,
                    a.velocity.y,
                    s.water.stranded_foam(i),
                    s.water.solid_thickness(i),
                ];
            }
            q.write_buffer(&self.buffer, 0, bytemuck::cast_slice(&self.data[..SAND]));
            self.data[MATERIAL..WAVES].fill([0.; 4]);
            for (i, soil) in s.ground.exposed() {
                self.data[MATERIAL + i / 4][i % 4] = soil as u8 as f32 + 1.;
            }
            for i in s.ground.overhang_nodes() {
                self.data[MATERIAL + i / 4][i % 4] += 16.;
            }
            q.write_buffer(
                &self.buffer,
                (16 * MATERIAL) as u64,
                bytemuck::cast_slice(&self.data[MATERIAL..WAVES]),
            );
            s.origin.extend(1.).to_array()
        } else {
            [0.; 4]
        };
        let grains = &w.grains;
        let mut count = 0;
        if grains.hand_m3 > 0.0000001 {
            self.data[SAND] = grains.palm.extend(grains.radius_m()).to_array();
            self.data[SAND + 1] = [grains.wet, 0., 0., 0.];
            count += 1;
        }
        for g in grains.falling.iter().take(512) {
            let at = SAND + count * 2;
            self.data[at] = g.position.extend((g.volume_m3 * 0.23873).cbrt()).to_array();
            self.data[at + 1] = [g.wet, g.seed, g.velocity.length(), 1.];
            count += 1;
        }
        if let Some(s) = w.shore.as_ref() {
            for g in s.water.droplets().iter().take(4096) {
                let at = SAND + count * 2;
                self.data[at] = (s.origin + g.position).extend(g.radius() * 1.23).to_array();
                self.data[at + 1] = [1., g.seed, g.velocity.length(), 2.];
                count += 1;
            }
        }
        if count > 0 {
            q.write_buffer(
                &self.buffer,
                (16 * SAND) as u64,
                bytemuck::cast_slice(&self.data[SAND..SAND + count * 2]),
            );
        }
        (origin, count as u32)
    }
    pub fn tiles(center: [f32; 4], ground: &mut [Vec<Item>; 7], liquid: &mut [Vec<Item>; 7]) {
        if center[3] < 0.5 {
            return;
        }
        let start = Vec2::new(center[0], center[1]) - EXTENT;
        let size = CELL * 64.;
        for y in 0..(HEIGHT - 1) / 64 {
            for x in 0..(WIDTH - 1) / 64 {
                let p = start + Vec2::new(x as f32, y as f32) * size;
                let local = |n: f32| Item {
                    pos: [p.x, p.y, n, size],
                    shape: [1., 0., 0., 0.],
                };
                ground[6].push(local(64.));
                liquid[5].push(local(32.));
            }
        }
        // A visual apron extends the wave train across the join with the
        // far ocean. It is never sampled for buoyancy or collision.
        for y in -2..9 {
            for x in -2..10 {
                if (0..8).contains(&x) && (0..7).contains(&y) {
                    continue;
                }
                let p = start + Vec2::new(x as f32, y as f32) * size;
                liquid[5].push(Item {
                    pos: [p.x, p.y, 32., size],
                    shape: [1., 0., 0., 0.],
                });
            }
        }
    }
}
