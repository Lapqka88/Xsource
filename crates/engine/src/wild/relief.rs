//! Metric landforms shared by physics, scatter and the height texture.
//! The bed and the water table are continuous across all tile boundaries.
use super::{Config, Sample, hash, unit};
use crate::Vec2;

#[inline]
pub fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

#[inline]
pub(super) fn noise(seed: u32, p: Vec2) -> f32 {
    let q = p.floor();
    let v = p - q;
    let u = v * v * (3. - 2. * v);
    let at = |x: i32, y: i32| unit(hash(seed, q.x as i32 + x, q.y as i32 + y));
    let a = at(0, 0) * (1. - u.x) + at(1, 0) * u.x;
    let b = at(0, 1) * (1. - u.x) + at(1, 1) * u.x;
    (a + (b - a) * u.y) * 2. - 1.
}

fn turn(p: Vec2) -> Vec2 {
    Vec2::new(0.8 * p.x - 0.6 * p.y, 0.6 * p.x + 0.8 * p.y)
}

#[derive(Debug, Clone, Copy)]
pub struct Channel {
    pub y: f32,
    pub half_width: f32,
    pub level: f32,
}
impl Config {
    pub fn channel(self, x: f32) -> Channel {
        if !self.legacy() {
            return self.reach(x);
        }
        let k = self.seed ^ 0x21cd1;
        let size = self.span as f32;
        let f = (size / 4096.).sqrt();
        let phase = unit(hash(k, 191, -447)) * std::f32::consts::TAU;
        let x1 = x / f;
        let y = f
            * (75. * (x1 * 0.00543 + phase).sin()
                + 22. * (x1 * 0.023 + phase * 1.67).sin()
                + 4.6 * (x1 * 0.062 - 1.6 * phase).cos()
                + 0.72 * (x1 * 0.226 + phase).sin());
        let land = x + 0.354 * size;
        let t = land.max(0.);
        // Always falls towards the sea. Short, steeper segments sit between pools.
        let level =
            (t * 0.013 + t * t * (0.012 / size) + 0.16 * ((0.048 * t + phase).sin() - phase.sin()))
                * self.relief;
        let half_width = (3.4
            + 1.24 * noise(k, Vec2::new(x * 0.035, 0.5))
            + 1.25 * (x * 0.012 + phase).sin()
            + 5.8 * smooth(110., 0., land))
        .max(2.1);
        Channel {
            y,
            half_width,
            level,
        }
    }

    pub fn at(self, p: Vec2) -> Sample {
        self.column(p, self.channel(p.x))
    }

    pub(super) fn column(self, p: Vec2, r: Channel) -> Sample {
        if !self.legacy() {
            return self.lowlands(p, r);
        }
        let s = self.seed;
        let scale = self.span as f32;
        let x = p.x;
        let q = p * (4096. / scale);
        let y = (p.y - r.y).abs();
        let bank = y - r.half_width;
        let shore = x + 0.354 * scale;
        let warp = Vec2::new(noise(s ^ 71, q * 0.0031), noise(s ^ 53, q * 0.0031));
        let m = q + warp * 69.;
        let ridge = (1. - noise(s ^ 4, turn(m) * 0.00214).abs()).powi(3);
        let uplift = smooth(0.065, 0.38, (q.y.abs() + q.x.max(0.) * 0.43) / 4096.);
        let massif = (103. + 78. * noise(s ^ 21, m * 0.00155) + 83. * ridge) * uplift;
        let roll = noise(s ^ 39, m * 0.00645) * 7.3 + noise(s ^ 27, turn(m) * 0.012) * 2.65;
        let ledge = noise(s ^ 123, m * 0.008)
            + 0.47 * noise(s ^ 158, turn(m) * 0.0186)
            + 0.17 * noise(s ^ 12, p * 0.13);
        let rock = smooth(0.46, 0.92, ledge + ridge * 0.21 + uplift * 0.2);
        let hill = (8.5 + roll + massif + rock * (4.4 + uplift * 12.))
            * self.relief
            * (scale / 4096.).sqrt();
        let grit = noise(s ^ 75, turn(p) * 0.073) * 0.42 + noise(s ^ 73, p * 0.19) * 0.148;
        let meadow =
            0.58 + 0.015 * bank.max(0.) + (hill + grit) * smooth(4., 94. + uplift * 95., bank);
        let low = 0.075 * bank + 0.07 + grit * 0.48;
        let plain =
            r.level + low + (meadow - low) * smooth(1., 16., bank) + grit * smooth(1., 8., bank);
        let waves =
            warp.x * 46. + noise(s ^ 105, p * 0.011) * 14. + noise(s ^ 111, p * 0.033) * 2.7;
        let coast = shore + waves * smooth(6., 90., y);
        let apron = (coast * 0.053 + grit * 0.34 + 0.27 * noise(s ^ 9, p * 0.04)).max(-23.);
        let base = apron + (plain - apron) * smooth(28., 122., coast);
        let cut = 0.44 + 0.24 * noise(s ^ 13, p * 0.047) + 0.28 * smooth(75., 0., shore);
        let floor = r.level - (cut - grit * 0.28).max(0.31);
        let h = base.min(floor + (base - floor) * smooth(-r.half_width * 0.68, 1.9, bank));
        // The sea stays at datum away from the estuary.
        let water = r.level * (1. - smooth(10., 70., bank) * smooth(122., 50., shore));
        let altitude = h / self.relief / (scale / 4096.).sqrt();
        let wet = (smooth(2.8, -0.05, h - water) * 0.75 + 0.22 + noise(s ^ 77, p * 0.014) * 0.18)
            .clamp(0., 1.);
        let trees = 0.49 + noise(s ^ 37, m * 0.0043) * 0.51 + noise(s ^ 61, turn(p) * 0.018) * 0.22;
        let open = smooth(18., 52., bank) * smooth(140., 72., bank);
        let treeline = smooth(264., 199., altitude);
        let canopy = (trees + 0.42 * smooth(23., 6., bank) - open * 0.31 + uplift * 0.23)
            .clamp(0., 1.)
            * smooth(1., 6., bank)
            * smooth(1.45, 3.8, h)
            * treeline
            * (1. - 0.74 * rock);
        let frost = smooth(207., 267., altitude + 19. * ledge);
        let shale = rock * smooth(4., 19., bank) * smooth(0.4, 6., h);
        Sample {
            h,
            water,
            canopy,
            wet,
            rock: shale,
            snow: frost,
        }
    }
}
