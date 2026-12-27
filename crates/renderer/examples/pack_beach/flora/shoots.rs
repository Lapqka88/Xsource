//! Growth rules for a card. Distinct axes for the parent shoot, pairs
//! of lateral shoots, terminal buds and individual blades.
use super::{
    ASPEN, BIRCH, Card, DANDELION, GRASS, HORNBEAM, IVY, MAPLE, OAK, PANICLE, REED, ROOT, SORREL,
    SPIKE, WILLOW, along,
};
use glam::Vec2;
use std::f32::consts::TAU;

impl Card<'_> {
    fn floret(&mut self, heart: Vec2, radius: f32, warm: f32) {
        let start = self.rand(0., TAU);
        let lean = self.rand(0.42, 0.97);
        for k in 0..5 {
            let axis = along(start + TAU * k as f32 * 0.2);
            let d = axis * Vec2::new(1., lean) * radius * self.rand(0.68, 1.08);
            let c = self.rand(0.78, 1.05);
            let rgb = [
                (243. * c) as u8,
                ((184. + warm * 43.) * c) as u8,
                ((33. + warm * 108.) * c) as u8,
            ];
            self.stroke(heart + d * 0.52, heart + d, radius * 0.48, rgb);
        }
        self.stroke(heart, heart + Vec2::Y, radius * 0.34, [198, 112, 11]);
    }

    fn twig(&mut self, a: Vec2, tip: Vec2, length: f32, set: usize, level: f32, bloom: bool) {
        let axis = tip - a;
        let angle = axis.x.atan2(-axis.y);
        let count = (axis.length() / length * 2.9).ceil().max(5.) as usize;
        let base = length * 0.022;
        let mut last = a;
        let ratio = match set {
            WILLOW => 0.44,
            HORNBEAM => 0.56,
            MAPLE => 0.92,
            BIRCH | ASPEN => 0.734,
            _ => 0.628,
        };
        let bias = self.rand(-0.49, 0.49);
        let phase = self.rand(0., TAU);
        let mut leaves = Vec::with_capacity(count);
        for i in 0..count {
            let t = (i as f32 + 1.) / count as f32;
            let turn = phase + 2.457 * i as f32;
            let off = self.rand(-0.064, 0.064) * length;
            let lateral = 2. * (1. - t) * t;
            let p = a.lerp(tip, t) + along(angle).perp() * (length * bias * lateral + off);
            self.stroke(last, p, (base * (1.28 - 0.79 * t)).max(0.95), [76, 58, 32]);
            last = p;
            let mut rotation = turn.sin().signum() * self.rand(0.56, 1.61) * (1. - 0.52 * t * t);
            if i + 1 == count {
                rotation *= 0.21;
            }
            let span = length * (1.04 - 0.39 * t * t) * self.rand(0.78, 1.17);
            let w = ratio * span * (0.39 + 0.65 * turn.sin().abs());
            let stem = p + along(angle + rotation) * (span * 0.16);
            let lift = self.rand(-0.18, 0.24);
            let shade = level * (0.76 + 0.32 * t + 0.13 * turn.cos() + lift);
            self.stroke(p, stem, (span * 0.012).max(0.89), [87, 86, 32]);
            leaves.push((turn.cos(), stem, angle + rotation, span, w, shade));
        }
        leaves.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, stem, rot, span, w, shade) in leaves {
            self.blade(set, stem, rot, span, w, shade);
        }
        if bloom {
            let q = tip + along(angle) * length * 1.65;
            self.stroke(tip, q, base, [113, 108, 32]);
            for i in 0..18 {
                let v = i as f32 / 18.;
                let rot = 2.4 * i as f32 + phase;
                let p = tip.lerp(q, v) + along(rot) * length * (0.18 - 0.135 * v);
                let r = length * self.rand(0.054, 0.132) * (1. - 0.47 * v);
                self.floret(p, r, 0.13);
            }
        }
    }

    fn lateral(&mut self, set: usize, count: usize, length: f32, bloom: bool) {
        let bend = self.rand(-0.23, 0.23);
        let skew = self.rand(-0.12, 0.12);
        let end = Vec2::new(
            512. + skew * 1024.,
            length * if bloom { 2.1 } else { 1.17 } + 13.,
        );
        let spine = |t: f32| ROOT.lerp(end, t) + Vec2::X * (t * (1. - t) * bend * 1730.);
        let mut p = ROOT;
        for i in 0..10 {
            let q = spine((i + 1) as f32 / 10.);
            self.stroke(p, q, 7.8 - 0.63 * i as f32, [71, 54, 30]);
            p = q;
        }
        let mut tips = Vec::new();
        for i in 0..count {
            let side = if i % 2 == 0 { -1. } else { 1. };
            let t = (i as f32 + self.rand(0.056, 0.95)) / count as f32;
            let branch = spine(t * 0.89 + 0.03);
            let spread = (0.70 + (t * 3.48).sin() * 0.32) * self.rand(0.61, 1.13);
            let shift = if bloom { 1.6 * length } else { length * 0.76 };
            let x = 512. + (490. - shift) * side * spread;
            let y = (branch.y - self.rand(118., 385.) + 102. * t).max(end.y + 24. * spread);
            let dest = Vec2::new(x, y);
            let light = self.rand(0.86, 1.17) + t * 0.067;
            let blade = length * self.rand(0.88, 1.096);
            tips.push((branch, dest, blade, light));
            if count > 10 && self.rand(0., 1.) > 0.22 {
                let rot = self.rand(-0.94, 0.94) + side * 0.27;
                let start = branch.lerp(dest, self.rand(0.04, 0.62));
                let alt = (start + along(rot) * self.rand(137., 318.))
                    .clamp(Vec2::new(shift, end.y), Vec2::new(1024. - shift, 896.));
                tips.push((start, alt, blade * 0.85, light * 0.953));
            }
        }
        tips.push((spine(0.594), end, length * 1.09, 1.07));
        for (start, tip, len, light) in tips {
            self.twig(start, tip, len, set, light, bloom);
        }
    }

    const TREE_LEAVES: [usize; 8] = [OAK, OAK, HORNBEAM, MAPLE, BIRCH, BIRCH, ASPEN, WILLOW];

    pub(super) fn canopy(&mut self, i: usize) {
        let set = Self::TREE_LEAVES[i % 8];
        if i < 8 {
            // Reserve a gutter even for the arched midrib. Mip filtering
            // must not introduce a second silhouette along a quad edge.
            for k in 0..4 {
                let root = Vec2::new(256. + 512. * (k % 2) as f32, 492. + 512. * (k / 2) as f32);
                self.selected = Some(k + i * 4);
                self.blade(set, root, 0., 472., 436., 1.);
            }
        } else {
            // An open, three-tip twig. The spaces between the laterals let
            // the next shoot behind it contribute to the silhouette.
            let skew = self.rand(-70., 70.);
            let leader = Vec2::new(506. + skew, 187.);
            self.twig(ROOT, leader, 213., set, 0.96, false);
            for k in 0..2 {
                let t = self.rand(0.18, 0.34) + 0.16 * k as f32;
                let tip = Vec2::new(192. + 634. * k as f32, self.rand(261., 490.));
                self.twig(ROOT.lerp(leader, t), tip, 184., set, 1., false);
            }
        }
    }

    pub(super) fn crown(&mut self, i: usize) {
        let set = Self::TREE_LEAVES[i % 8];
        let distant = i >= 8;
        let len = if distant { 74. } else { 124. } * if i % 8 >= 4 { 0.91 } else { 1. };
        let count = if distant { 20 } else { 13 };
        self.lateral(set, count, len, false);
    }

    pub(super) fn shrub(&mut self, i: usize) {
        let (leaf, count, size) = match i / 4 {
            0 => (WILLOW, 9, 87.),
            1 => (ASPEN, 14, 138.),
            2 => (HORNBEAM, 12, 123.),
            _ => (MAPLE, 11, 154.),
        };
        self.lateral(leaf, count + i % 4, size, i < 4);
    }

    pub(super) fn meadow(&mut self, i: usize) {
        let drift = self.rand(-0.295, 0.295);
        for pass in 0..3 {
            for _ in 0..(43 - pass * 6) {
                let x = self.rand(83., 942.);
                let root = Vec2::new(x, 1017.);
                let angle = drift + self.rand(-0.596, 0.596) + (512. - x) * 0.00072;
                let length = self.rand(412., 969.) * (1. - pass as f32 * 0.17);
                let light = self.rand(0.62, 1.19) + 0.029 * pass as f32;
                let w = length * self.rand(0.015, 0.045);
                self.blade(GRASS, root, angle, length, w, light);
            }
            if pass == 1 && i >= 4 {
                for _ in 0..18 {
                    let x = self.rand(97., 935.);
                    let p = Vec2::new(x, 1017.);
                    let a = drift + self.rand(-0.51, 0.51) + (512. - x) * 0.00057;
                    let light = self.rand(0.69, 1.22);
                    if i < 8 {
                        let head = [SPIKE, REED, PANICLE, REED][i % 4];
                        let tip = p + along(a) * self.rand(687., 990.);
                        let start = p.lerp(tip, 0.783);
                        self.stroke(p, start, 2.1, [104, 122, 50]);
                        self.blade(
                            head,
                            start,
                            a,
                            start.distance(tip),
                            if head == PANICLE { 53. } else { 21. },
                            light,
                        );
                    } else if i < 12 {
                        let root = p + along(a) * self.rand(47., 287.);
                        let len = self.rand(196., 454.);
                        let rot = a + self.rand(-0.83, 0.83);
                        self.stroke(p, root, 3., [73, 98, 36]);
                        self.blade(
                            if i.is_multiple_of(2) {
                                SORREL
                            } else {
                                DANDELION
                            },
                            root,
                            rot,
                            len,
                            len * 0.417,
                            light,
                        );
                    } else {
                        let tip = p + along(a) * self.rand(426., 934.);
                        self.stroke(p, tip, 2.7, [71, 98, 32]);
                        let w = self.rand(7.5, 23.);
                        self.floret(tip, w, (i % 4) as f32 / 3.);
                        let mid = p.lerp(tip, 0.641);
                        let sub = mid + along(a + 0.548) * 104.;
                        self.stroke(mid, sub, 2., [85, 108, 38]);
                        self.floret(sub, w * 0.8, 0.43);
                    }
                }
            }
        }
    }
    pub(super) fn single(&mut self, i: usize) {
        let id = [IVY, SORREL, DANDELION, ASPEN][i / 4];
        self.blade(id, ROOT, 0., 998., 838., 1.);
    }
}
