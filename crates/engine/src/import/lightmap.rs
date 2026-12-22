//! First static style from the LDR or HDR BSP lighting lump. Keep a full
//! scalar lightmap for materials without normal maps and for older readers.
use crate::Texture;
use glam::Vec2;
use std::sync::Arc;
use vformats::bsp::ColorRgbExp;

const SIZE: usize = 4096;
pub const SURF_BUMPLIGHT: i32 = 0x0800;

#[derive(Default)]
pub struct Atlas {
    // A shelf per power-of-two height keeps many tiny luxel patches from
    // consuming the full height of a large face in the same row.
    shelves: [Option<(usize, usize)>; 12],
    height: usize,
    data: Vec<u8>,
    pub directional: usize,
    pub fallback: usize,
}

fn encode(texel: ColorRgbExp, stride: u8) -> [u8; 4] {
    let ColorRgbExp { r, g, b, exponent } = texel;
    let scale = 2f32.powi(i32::from(exponent).clamp(-32, 32)) / 64.;
    let peak = f32::from(r.max(g).max(b)) * scale;
    let gain = 0.25 * scale / (1. + peak * 0.25);
    let [r, g, b] = [r, g, b].map(|v| ((v as f32 * gain).sqrt() * 255.).round() as u8);
    [r, g, b, stride]
}

impl Atlas {
    fn reserve(&mut self, w: usize, h: usize) -> Option<(usize, usize)> {
        let height = h.next_power_of_two();
        let shelf = &mut self.shelves[height.ilog2() as usize];
        let (x, y) = match *shelf {
            Some((x, y)) if x + w <= SIZE => (x, y),
            _ if self.height + height <= SIZE => {
                let y = self.height;
                self.height += height;
                self.data.resize(SIZE * self.height * 4, 0);
                (0, y)
            }
            _ => return None,
        };
        *shelf = Some((x + w, y));
        Some((x, y))
    }

    pub fn insert(
        &mut self,
        offset: i32,
        size: [i32; 2],
        bump: bool,
        light: &[ColorRgbExp],
    ) -> Option<(Vec2, Vec2)> {
        if offset < 0 || offset % 4 != 0 || size.iter().any(|s| !(0..2048).contains(s)) {
            return None;
        }
        let [w, h] = size.map(|s| s as usize + 1);
        let light = light.get(offset as usize / 4..)?;
        let count = w * h;
        if light.len() < count {
            return None;
        }
        // In alpha, 255 is an ordinary face (also the old XSC encoding).
        // The other valid values are the spacing in luxels of three adjacent
        // directional rectangles. Vertex UVs always refer to the first one.
        let four = bump && w < 255 && light.len() >= count * 4;
        let (x, y, layers) = if let Some((x, y)) = four.then(|| self.reserve(w * 4, h)).flatten() {
            self.directional += 1;
            (x, y, 4)
        } else {
            if bump {
                self.fallback += 1;
            }
            let (x, y) = self.reserve(w, h)?;
            (x, y, 1)
        };
        for layer in 0..layers {
            let src = &light[layer * count..(layer + 1) * count];
            let stride = if layer == 0 && layers == 4 {
                w as u8
            } else {
                255
            };
            for (j, row) in src.chunks_exact(w).enumerate() {
                let at = ((y + j) * SIZE + x + layer * w) * 4;
                for (&s, d) in row.iter().zip(self.data[at..].as_chunks_mut::<4>().0) {
                    *d = encode(s, stride);
                }
            }
        }
        Some((
            Vec2::new(x as f32, y as f32) + 0.5,
            Vec2::new((w - 1) as f32, (h - 1) as f32),
        ))
    }

    pub fn finish(self) -> Option<Arc<Texture>> {
        (!self.data.is_empty()).then(|| {
            Arc::new(Texture {
                width: SIZE as u32,
                height: self.height as u32,
                pixels: self.data,
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn red(r: u8) -> ColorRgbExp {
        ColorRgbExp {
            r,
            g: 0,
            b: 0,
            exponent: 0,
        }
    }

    #[test]
    fn layout_preserves_each_luxel_across_all_four_layers() {
        let mut atlas = Atlas::default();
        let light: Vec<_> = (0..18).map(red).collect();
        let (uv, limit) = atlas.insert(8, [1, 1], true, &light).unwrap();
        assert_eq!(uv, Vec2::splat(0.5));
        assert_eq!(limit, Vec2::ONE);
        assert_eq!(atlas.directional, 1);
        let (next, _) = atlas.insert(0, [1, 1], false, &light).unwrap();
        assert_eq!(next.x, 8.5);
        let image = atlas.finish().unwrap();
        for layer in 0..4 {
            for j in 0..4 {
                let src = 2 + layer * 4 + j;
                let dest = (j / 2 * SIZE + layer * 2 + j % 2) * 4;
                let stride = if layer == 0 { 2 } else { 255 };
                assert_eq!(image.pixels[dest..dest + 4], encode(light[src], stride));
            }
        }
    }

    #[test]
    fn truncated_or_oversized_bump_data_falls_back_to_scalar() {
        let mut atlas = Atlas::default();
        let data = vec![red(42); 2048];
        for (offset, size) in [(0, [254, 0]), (0, [2047, 0]), (8188, [0, 0])] {
            let (base, _) = atlas.insert(offset, size, true, &data).unwrap();
            assert_eq!(
                atlas.data[(base.y as usize * SIZE + base.x as usize) * 4 + 3],
                255
            );
        }
        assert_eq!((atlas.directional, atlas.fallback), (0, 3));
        for (offset, size) in [
            (-1, [0, 0]),
            (3, [0, 0]),
            (8192, [0, 0]),
            (0, [-1, 0]),
            (0, [2048, 2047]),
        ] {
            assert!(atlas.insert(offset, size, true, &data).is_none());
        }
    }
}
