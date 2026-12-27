//! CPU encoder for the outdoor, non-metallic surfaces. A normal's second
//! component never shares endpoints with the first. BC3 alpha stores height.
use super::Pixel;
use glam::Vec3;
use rayon::prelude::*;

fn channel(samples: [u8; 16]) -> [u8; 8] {
    let lo = u32::from(*samples.iter().min().unwrap());
    let hi = u32::from(*samples.iter().max().unwrap());
    let range = hi - lo;
    let mut block = u64::from(hi | (lo << 8));
    if let Some(divisor) = std::num::NonZeroU32::new(range) {
        // BC4 indices are max, min, 6/7, 5/7, ..., 1/7.
        for (i, sample) in samples.into_iter().enumerate() {
            let t = ((hi - u32::from(sample)) * 7 + range / 2) / divisor;
            let index = [0_u64, 2, 3, 4, 5, 6, 7, 1][t as usize];
            block |= index << (16 + 3 * i);
        }
    }
    block.to_le_bytes()
}

fn rgb565(c: Vec3) -> u16 {
    let v = (c.clamp(Vec3::ZERO, Vec3::splat(255.)) * (Vec3::new(31., 63., 31.) / 255.))
        .round()
        .as_uvec3();
    ((v.x << 11) | (v.y << 5) | v.z) as u16
}

fn unpack(c: u16) -> Vec3 {
    Vec3::new((c >> 11) as f32, ((c >> 5) & 63) as f32, (c & 31) as f32)
        * (255. / Vec3::new(31., 63., 31.))
}

// Fit a line to the block, refine endpoints using the same four coefficients
// as hardware, then quantise to RGB565 before assigning the final indices.
fn colour(samples: [Vec3; 16]) -> [u8; 8] {
    let mean = samples.iter().copied().sum::<Vec3>() * 0.0625;
    let mut axis = Vec3::ONE;
    for _ in 0..2 {
        let mut next = Vec3::ZERO;
        for &c in &samples {
            let d = c - mean;
            next += d * d.dot(axis);
        }
        axis = next.try_normalize().unwrap_or(Vec3::X);
    }
    let mut lo = 0_f32;
    let mut hi = 0_f32;
    for &c in &samples {
        let x = (c - mean).dot(axis);
        lo = lo.min(x);
        hi = hi.max(x);
    }
    let mut a = mean + axis * lo;
    let mut b = mean + axis * hi;
    for _ in 0..2 {
        let d = b - a;
        let inv = 3. / d.length_squared().max(1e-8);
        let mut s1 = 0.;
        let mut s2 = 0.;
        let mut w = Vec3::ZERO;
        for &c in &samples {
            let t = ((c - a).dot(d) * inv).round().clamp(0., 3.);
            w += c * t;
            s1 += t;
            s2 += t * t;
        }
        let det = 16. * s2 - s1 * s1;
        if det < 0.001 {
            break;
        }
        let slope = (w - mean * s1) * (16. / det);
        a = mean - slope * (s1 / 16.);
        b = a + 3. * slope;
    }
    let a = rgb565(a);
    let b = rgb565(b);
    let (a, b) = (a.max(b), a.min(b));
    let mut block = u64::from(a) | (u64::from(b) << 16);
    if a != b {
        let start = unpack(a);
        let d = unpack(b) - start;
        let scale = 3. / d.length_squared();
        for (i, c) in samples.into_iter().enumerate() {
            let t = ((c - start).dot(d) * scale).round().clamp(0., 3.) as usize;
            block |= [0_u64, 2, 3, 1][t] << (32 + 2 * i);
        }
    }
    block.to_le_bytes()
}

pub fn encode(image: &[Pixel], side: u32, map: usize) -> Vec<u8> {
    let width = side as usize;
    let blocks = width.div_ceil(4);
    let mut output = vec![0; blocks * blocks * 16];
    output
        .par_chunks_mut(blocks * 16)
        .enumerate()
        .for_each(|(y, row)| {
            for (x, dst) in row.as_chunks_mut::<16>().0.iter_mut().enumerate() {
                let pixels: [Pixel; 16] = std::array::from_fn(|i| {
                    let col = (4 * x + i % 4).min(width - 1);
                    let row = (4 * y + i / 4).min(width - 1);
                    image[row * width + col]
                });
                let (a, b) = match map {
                    0 => (
                        channel(pixels.map(|p| p[3])),
                        colour(pixels.map(|p| Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32))),
                    ),
                    1 => (channel(pixels.map(|p| p[4])), channel(pixels.map(|p| p[5]))),
                    2 => (channel(pixels.map(|p| p[6])), channel(pixels.map(|p| p[7]))),
                    _ => unreachable!(),
                };
                dst[..8].copy_from_slice(&a);
                dst[8..].copy_from_slice(&b);
            }
        });
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn channels_are_independent_and_last_mips_use_complete_blocks() {
        let data = [1, 2, 3, 4, 5, 6, 7, 8];
        for (map, values) in [(0, [4, 4]), (1, [5, 6]), (2, [7, 8])] {
            let encoded = encode(&[data], 1, map);
            assert_eq!(encoded.len(), 16);
            assert_eq!(encoded[0], values[0]);
            if map > 0 {
                assert_eq!(encoded[8], values[1]);
            }
        }
        let raw: [u8; 16] = std::array::from_fn(|i| (i * 17) as u8);
        let e = u64::from_le_bytes(channel(raw));
        for (i, v) in raw.into_iter().enumerate() {
            let code = (e >> (16 + i * 3)) & 7;
            let decoded = [255_u8, 0, 219, 182, 146, 109, 73, 36][code as usize];
            assert!(v.abs_diff(decoded) <= 19);
        }
    }

    #[test]
    fn grayscale_ramp_endpoints_and_selector_order() {
        let src = std::array::from_fn(|i| Vec3::splat((i % 4) as f32 * 85.));
        let b = u64::from_le_bytes(colour(src));
        assert_eq!(b as u32, 65535);
        assert_eq!((b >> 32) as u8, 0b00_10_11_01);
    }
}
