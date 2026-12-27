//! Coverage and normals of small shoots, made once in the renderer. Alpha
//! includes the wood between leaves so backlit branch tips remain connected.
use super::canopy::{N, atlas};
use glam::Vec2;
use wgpu::{Device, Queue, TextureView};
use xsource::wild::{hash, unit};
pub(super) const LAYERS: u32 = 24;
pub(super) const LEAF: u32 = 4096 | 1024;
pub(super) struct Twig {
    pixels: Vec<[u8; 4]>,
    state: u32,
    kind: u32,
}
impl Twig {
    fn rand(&mut self) -> f32 {
        self.state = self.state.wrapping_mul(1664525).wrapping_add(1013904223);
        unit(self.state)
    }
    fn put(&mut self, x: i32, y: i32, v: [u8; 4]) {
        if x >= 1 && x < N as i32 - 1 && y >= 1 && y < N as i32 - 1 {
            self.pixels[y as usize * N + x as usize] = v;
        }
    }
    fn stroke(&mut self, a: Vec2, b: Vec2, r: f32, color: [u8; 4]) {
        let n = (b - a).length().ceil().max(1.);
        for k in 0..=n as usize {
            let u = k as f32 / n;
            let p = a.lerp(b, u);
            let d = (r * (1. - u * 0.68)).max(0.66);
            let middle = p.round().as_ivec2();
            let delta = d.ceil() as i32;
            for y in middle.y - delta..=middle.y + delta {
                for x in middle.x - delta..=middle.x + delta {
                    if Vec2::new(x as f32, y as f32).distance_squared(p) <= d * d {
                        self.put(x, y, color)
                    }
                }
            }
        }
    }
    fn leaf(&mut self, p: Vec2, dir: Vec2, len: f32, tone: f32) {
        let half = len * (0.183 + 0.211 * self.rand());
        let side = dir.perp();
        let phase = self.rand() * 5.73;
        let tilt = 2. * self.rand() - 1.;
        let curl = 0.25 * self.rand() - 0.125;
        let base = 0.62 + 0.45 * self.rand();
        let mid = p + dir * (len * 0.5);
        let lo = (mid - Vec2::splat(len * 0.63)).floor().as_ivec2();
        let hi = (mid + Vec2::splat(len * 0.63)).ceil().as_ivec2();
        for y in lo.y..=hi.y {
            for x in lo.x..=hi.x {
                let d = Vec2::new(x as f32, y as f32) - p;
                let t = d.dot(dir) / len;
                if !(0.0..1.0).contains(&t) {
                    continue;
                }
                let u = d.dot(side) / half - curl * (t * std::f32::consts::PI).sin();
                let shape = if self.kind == 0 {
                    // Lobed blades broaden toward the outer half.
                    (0.63 + 0.56 * t) * (0.86 + 0.16 * (t * 31. + phase).cos())
                } else {
                    (1.3 - 0.795 * t) * (0.95 + 0.045 * (t * 67. + phase).cos())
                };
                if u.abs() > shape * (4. * t * (1. - t)).sqrt() {
                    continue;
                }
                let vein = if u.abs() < 0.066 || ((t - u.abs() * 0.16) * 32.).cos() > 0.968 {
                    1.15
                } else {
                    1.
                };
                let normal = side * (tilt * 0.66 + u * 0.54) + dir * (t - 0.4) * 0.51;
                let gain = tone * base * (0.817 + 0.23 * t - 0.115 * u) * vein;
                self.put(
                    x,
                    y,
                    [
                        (210. * gain).clamp(38., 255.) as u8,
                        (127.5 + 103. * normal.x) as u8,
                        (127.5 + 103. * normal.y) as u8,
                        255,
                    ],
                );
            }
        }
    }
    fn bud(&mut self, p: Vec2, dir: Vec2, size: f32, tone: f32) {
        let q = p + dir * size;
        let side = dir.perp();
        let needles = self.kind >= 2;
        self.stroke(p, q, size * 0.018, [13, 128, 128, 255]);
        let n = if needles { 34 } else { 9 };
        for j in 0..n {
            let f = (j as f32 + 0.91 * self.rand()) / n as f32;
            let sign = if j % 2 == 0 { 1. } else { -1. };
            let t = dir * (0.44 + 0.6 * self.rand()) + side * (sign * (1.07 - 0.74 * f));
            let start = p.lerp(q, f);
            if needles {
                let len = size * (0.091 + 0.176 * self.rand());
                let gain = (tone * (132. + self.rand() * 111.)) as u8;
                let tip = start + t * len;
                self.stroke(
                    start,
                    tip,
                    len * 0.103,
                    [
                        gain,
                        (114. + 80. * t.x) as u8,
                        (125. + 66. * t.y) as u8,
                        255,
                    ],
                );
            } else {
                let len = size * (0.232 + 0.136 * self.rand());
                self.leaf(start, t.normalize(), len, tone);
            }
        }
    }
    fn branch(&mut self, root: Vec2, tip: Vec2, tone: f32) {
        let len = root.distance(tip);
        let dir = (tip - root).normalize_or_zero();
        let side = dir.perp();
        self.stroke(root, tip, len * 0.011, [9, 128, 128, 255]);
        let n = if self.kind >= 2 { 18 } else { 13 };
        for i in 0..n {
            let f = (i as f32 + self.rand() * 0.89) / n as f32;
            let s = if i % 2 == 0 { 1. } else { -1. };
            let reach = (0.23 + 0.184 * self.rand()) * (1. - f * 0.53);
            let v = dir * (0.38 + 0.38 * self.rand()) + side * (s * (0.85 - 0.41 * f));
            let light = tone * (0.61 + 0.51 * self.rand() + 0.115 * f);
            self.bud(root.lerp(tip, f), v.normalize(), len * reach, light);
        }
    }
    pub(super) fn draw(id: u32) -> Vec<[u8; 4]> {
        let mut job = Self {
            pixels: vec![[0; 4]; N * N],
            state: hash(8039, id as i32, 870),
            kind: (id % 12) / 4,
        };
        let n = N as f32;
        let root = Vec2::new(n * 0.5, n - 3.);
        let top = Vec2::new(n * (0.401 + 0.199 * job.rand()), n * 0.098);
        if id < 12 {
            job.branch(root, top, 1.);
        } else {
            // The outer LOD packs several adjacent shoots, rather than
            // magnifying the blade size to cover the same crown.
            job.stroke(root, top, n * 0.009, [13, 128, 128, 255]);
            for i in 0..8 {
                let f = (i as f32 + 0.31 * job.rand()) * 0.103;
                let p = root.lerp(top, f + 0.033);
                let side = if i % 2 == 0 { 1. } else { -1. };
                let w = 0.39 - 0.27 * f;
                let q = Vec2::new(
                    n * (0.5 + side * w * (0.66 + job.rand() * 0.34)),
                    n * (0.761 - f * 0.899 - 0.116 * job.rand()).max(0.047),
                );
                let light = 0.64 + job.rand() * 0.39;
                job.branch(p, q, light);
            }
            job.branch(root.lerp(top, 0.63), top, 1.);
        }
        job.pixels
    }
}
pub(super) fn texture(d: &Device, q: &Queue) -> TextureView {
    atlas(d, q, "Leaf clusters and twigs", LAYERS, Twig::draw)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn crowns_have_leaf_coverage_and_no_bleed() {
        for n in 0..LAYERS {
            let pixels = Twig::draw(n);
            let ratio = pixels.iter().filter(|v| v[3] > 0).count() as f32 / (N * N) as f32;
            assert!((0.095..0.83).contains(&ratio), "{n}: {ratio}");
            for i in 0..N {
                assert_eq!(pixels[i * N][3] + pixels[i * N + N - 1][3], 0);
                assert_eq!(pixels[i][3] + pixels[(N - 1) * N + i][3], 0);
            }
        }
    }
}
