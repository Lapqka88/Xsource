//! Bake photographed blades, leaves and inflorescences into bent shoots.
//! Source rectangles use 1/1024 coordinates in a normalized square, even
//! for LeafSet020. A card starts at its bottom centre in mesh space.
#[path = "flora/shoots.rs"]
mod shoots;

use super::{ImageDecoder, ImageReader, Pixel, downsample};
use anyhow::{Context, Result, ensure};
use glam::{Vec2, Vec3};
use rayon::prelude::*;
use std::path::Path;
use xsource::wild::{hash, unit};

const SIDE: usize = 1024;
const BLANK: Pixel = [0, 0, 0, 0, 128, 128, 243, 152];
const ROOT: Vec2 = Vec2::new(512., 1018.);
const OAK: usize = 0;
const HORNBEAM: usize = 1;
const BIRCH: usize = 2;
const WILLOW: usize = 3;
const IVY: usize = 4;
const SORREL: usize = 5;
const DANDELION: usize = 6;
const PANICLE: usize = 7;
const GRASS: usize = 8;
const SPIKE: usize = 9;
const REED: usize = 10;
const ASPEN: usize = 11;
const MAPLE: usize = 12;

/// Coloured translucency and diffuse reflectance differ substantially in
/// the sources. Match representative sRGB samples to the in-engine leaves.
/// These are art direction targets, not spectrophotometer readings.
type Span = (u16, u16);
struct Sheet {
    name: &'static str,
    x: &'static [Span],
    y: &'static [Span],
    mean: [u8; 3],
    target: [u8; 3],
}
impl Sheet {
    const fn new(
        name: &'static str,
        x: &'static [Span],
        y: &'static [Span],
        mean: [u8; 3],
        target: [u8; 3],
    ) -> Self {
        Self {
            name,
            x,
            y,
            mean,
            target,
        }
    }
    fn read(&self, dir: &Path) -> Result<Vec<Pixel>> {
        let w = 4096;
        let h = if self.name == "LeafSet020" { 2048 } else { w };
        let mut pixels = vec![BLANK; w as usize * w as usize];
        for (tag, start, n) in [
            ("Color", 0, 3),
            ("Opacity", 3, 1),
            ("NormalGL", 4, 2),
            ("Roughness", 7, 1),
        ] {
            let path = dir.join(format!("{}_4K-JPG_{tag}.jpg", self.name));
            let decoder = ImageReader::open(&path)
                .with_context(|| path.display().to_string())?
                .into_decoder()?;
            ensure!(
                decoder.dimensions() == (w, h),
                "Ожидается {w}×{h} пикселей в {}",
                path.display()
            );
            let image = image::DynamicImage::from_decoder(decoder)?;
            let img = if h == w {
                image.into_rgb8()
            } else {
                image
                    .resize_exact(w, w, image::imageops::FilterType::Triangle)
                    .into_rgb8()
            };
            pixels
                .par_iter_mut()
                .zip(img.as_raw().par_chunks_exact(3))
                .for_each(|(p, rgb)| p[start..start + n].copy_from_slice(&rgb[..n]));
        }
        let mut pixels = downsample(&downsample(&pixels, 4096, true), 2048, true);
        let mul: [f32; 3] = std::array::from_fn(|i| self.target[i] as f32 / self.mean[i] as f32);
        for p in &mut pixels {
            for i in 0..3 {
                p[i] = (p[i] as f32 * mul[i]).round() as u8;
            }
        }
        Ok(pixels)
    }
}
const SHEETS: [Sheet; 13] = [
    Sheet::new(
        "LeafSet016",
        &[(37, 327), (346, 641), (675, 957)],
        &[(36, 468), (573, 967)],
        [149, 179, 74],
        [64, 95, 37],
    ),
    Sheet::new(
        "LeafSet014",
        &[(60, 306), (397, 649), (743, 963)],
        &[(31, 512), (544, 987)],
        [142, 172, 81],
        [71, 98, 38],
    ),
    Sheet::new(
        "LeafSet024",
        &[(48, 297), (392, 630), (735, 973)],
        &[(5, 336), (349, 677), (691, 1016)],
        [116, 149, 68],
        [77, 106, 42],
    ),
    Sheet::new(
        "LeafSet022",
        &[(71, 292), (418, 604), (733, 928)],
        &[(35, 475), (537, 987)],
        [129, 165, 69],
        [70, 98, 48],
    ),
    Sheet::new(
        "LeafSet017",
        &[(46, 441), (606, 932)],
        &[(17, 334), (378, 695), (708, 1012)],
        [120, 140, 98],
        [65, 90, 40],
    ),
    Sheet::new(
        "LeafSet023",
        &[(16, 493), (529, 1016)],
        &[(22, 331), (373, 658), (706, 997)],
        [134, 177, 49],
        [79, 112, 40],
    ),
    Sheet::new(
        "LeafSet020",
        &[(43, 151), (229, 334), (427, 526), (597, 759), (847, 969)],
        &[(76, 952)],
        [170, 195, 89],
        [73, 102, 35],
    ),
    Sheet::new(
        "Foliage003",
        &[(35, 193), (213, 522), (536, 765), (777, 990)],
        &[(159, 855)],
        [130, 135, 95],
        [138, 137, 81],
    ),
    Sheet::new(
        "Foliage006",
        &[(81, 114), (216, 260), (391, 425), (537, 570)],
        &[(24, 493), (518, 1015)],
        [94, 139, 32],
        [76, 106, 35],
    ),
    Sheet::new(
        "Foliage004",
        &[
            (53, 94),
            (269, 332),
            (453, 488),
            (646, 682),
            (780, 821),
            (913, 968),
        ],
        &[(56, 962)],
        [131, 132, 99],
        [134, 130, 73],
    ),
    Sheet::new(
        "Foliage002",
        &[(93, 211), (389, 458), (612, 728), (850, 912)],
        &[(90, 993)],
        [142, 127, 100],
        [150, 137, 76],
    ),
    Sheet::new(
        "LeafSet004",
        &[(112, 363), (384, 643), (661, 929)],
        &[(44, 506), (544, 981)],
        [67, 99, 18],
        [68, 97, 36],
    ),
    Sheet::new(
        "LeafSet010",
        &[(69, 479), (588, 923)],
        &[(49, 472), (513, 1007)],
        [116, 156, 35],
        [78, 103, 39],
    ),
];

pub(crate) struct Herbarium(Vec<Vec<Pixel>>);
impl Herbarium {
    pub fn load(dir: &Path) -> Result<Self> {
        SHEETS
            .iter()
            .map(|s| s.read(dir))
            .collect::<Result<Vec<_>>>()
            .map(Self)
    }
    pub fn layer(&self, i: usize) -> Vec<Pixel> {
        let mut card = Card {
            photos: self,
            pixels: vec![BLANK; SIDE * SIDE],
            state: hash(779, i as i32, 99),
            selected: None,
        };
        match i {
            0..16 => card.crown(i),
            16..32 => card.shrub(i - 16),
            32..48 => card.meadow(i - 32),
            48..64 => card.single(i - 48),
            64..80 => card.canopy(i - 64),
            _ => unreachable!(),
        }
        card.pixels
    }
}

struct Card<'a> {
    photos: &'a Herbarium,
    pixels: Vec<Pixel>,
    state: u32,
    selected: Option<usize>,
}

fn along(rad: f32) -> Vec2 {
    Vec2::new(rad.sin(), -rad.cos())
}

impl Card<'_> {
    fn rand(&mut self, a: f32, b: f32) -> f32 {
        self.state = hash(self.state, 331, 487);
        a + (b - a) * unit(self.state)
    }
    fn stroke(&mut self, a: Vec2, b: Vec2, radius: f32, rgb: [u8; 3]) {
        let d = b - a;
        let dir = d / d.length_squared().max(0.01);
        let lo = (a.min(b) - radius - 1.).max(Vec2::splat(2.)).as_ivec2();
        let hi = (a.max(b) + radius + 1.).min(Vec2::splat(1022.)).as_ivec2();
        for y in lo.y..hi.y {
            for x in lo.x..hi.x {
                let p = Vec2::new(x as f32, y as f32) - a;
                let t = p.dot(dir).clamp(0., 1.);
                let delta = p - d * t;
                let r = radius * (1. - 0.39 * t);
                let alpha = ((r + 0.76 - delta.length()) * 255.) as u8;
                if alpha > 24 {
                    let n = delta * (104. / r);
                    self.pixels[y as usize * SIDE + x as usize] = [
                        rgb[0],
                        rgb[1],
                        rgb[2],
                        alpha,
                        (128. + n.x) as u8,
                        (128. - n.y) as u8,
                        211,
                        172,
                    ];
                }
            }
        }
    }

    /// The lateral axis follows the curved midrib. Rotate GL normals along
    /// with the cutout; retain individual tilt even when shoots share a mesh.
    fn blade(&mut self, set: usize, root: Vec2, angle: f32, length: f32, width: f32, light: f32) {
        let s = &SHEETS[set];
        let column = self.selected.unwrap_or(self.state as usize % 269);
        let row = self
            .selected
            .map(|k| k / s.x.len())
            .unwrap_or(self.state as usize >> 15);
        let (x0, x1) = s.x[column % s.x.len()];
        let (y0, y1) = s.y[row % s.y.len()];
        let dir = along(angle);
        let side = dir.perp();
        let arch = if set == GRASS {
            self.rand(-0.174, 0.174)
        } else {
            self.rand(-0.049, 0.049)
        };
        let tip = root + dir * length;
        let reach = side.abs() * (0.5 * width + length * arch.abs()) + 1.;
        let lo = (root.min(tip) - reach).max(Vec2::splat(3.)).as_ivec2();
        let hi = (root.max(tip) + reach).min(Vec2::splat(1021.)).as_ivec2();
        let tilt = Vec2::new(self.rand(-0.61, 0.61), self.rand(-0.48, 0.49));
        let tint = Vec3::new(self.rand(0.93, 1.08), 1., self.rand(0.92, 1.13)) * light;
        let src = &self.photos.0[set];
        for y in lo.y..hi.y {
            for x in lo.x..hi.x {
                let q = Vec2::new(x as f32, y as f32) - root;
                let v = q.dot(dir) / length;
                if !(0. ..=1.).contains(&v) {
                    continue;
                }
                let u = (q.dot(side) - 4. * v * (1. - v) * arch * length) / width + 0.5;
                if !(0. ..=1.).contains(&u) {
                    continue;
                }
                let (sx, sy) = if set == SORREL { (v, u) } else { (u, 1. - v) };
                let tx = x0 as usize + (sx * (x1 - x0) as f32) as usize;
                let ty = y0 as usize + (sy * (y1 - y0) as f32) as usize;
                let mut p = src[ty * SIDE + tx];
                if p[3] < 42 {
                    continue;
                }
                let xy = (Vec2::new(p[4] as f32, p[5] as f32) - 127.5) / 127.5;
                let uv = if set == SORREL { xy.perp() } else { xy };
                let normal = Vec2::from_angle(-angle)
                    .rotate(uv * 0.68 + tilt + Vec2::new((u - 0.5) * 0.43, (v - 0.5) * 0.24));
                let n = normal.clamp_length_max(0.91) * 127.5 + 127.5;
                p[4] = n.x as u8;
                p[5] = n.y as u8;
                p[6] = (176. + v * 58. + 12. * light) as u8;
                for i in 0..3 {
                    p[i] = (p[i] as f32 * tint[i]) as u8;
                }
                let dst = &mut self.pixels[y as usize * SIDE + x as usize];
                if p[3] > 111 || dst[3] < p[3] {
                    *dst = p;
                }
            }
        }
    }
}

/// Keep transparent neighbour colours out of the BC3 line fit and prevent
/// black bilinear fringes on thin cutouts. Never change alpha or coverage.
pub fn dilate(pixels: &mut [Pixel], side: usize) {
    if side <= 1 {
        return;
    }
    let src = pixels.to_vec();
    pixels
        .par_chunks_mut(side)
        .enumerate()
        .for_each(|(y, row)| {
            for (x, p) in row.iter_mut().enumerate() {
                if p[3] > 4 {
                    continue;
                }
                let mut max = p[3];
                for dy in y.saturating_sub(1)..=(y + 1).min(side - 1) {
                    for dx in x.saturating_sub(1)..=(x + 1).min(side - 1) {
                        let s = &src[dy * side + dx];
                        if s[3] > max {
                            max = s[3];
                            let a = p[3];
                            *p = *s;
                            p[3] = a;
                        }
                    }
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn border_padding_preserves_cutout_shape() {
        let leaf = [48, 91, 36, 207, 120, 139, 227, 171];
        let mut pixels = [BLANK; 9];
        pixels[4] = leaf;
        dilate(&mut pixels, 3);
        assert_eq!(pixels[4], leaf);
        for (i, p) in pixels.iter().enumerate() {
            if i != 4 {
                assert_eq!(p[3], 0);
                assert_eq!(&p[..3], &leaf[..3]);
            }
        }
    }

    #[test]
    fn every_source_rectangle_is_addressable_and_manifested() {
        let files = include_str!("../../../../tools/woodland.sha256");
        for s in &SHEETS {
            assert!(files.contains(&format!("  {}_4K-JPG.zip", s.name)));
            for &(a, b) in s.x.iter().chain(s.y) {
                assert!(a < b && b < SIDE as u16);
            }
        }
        for (set, _) in super::super::pack::UPLAND {
            for map in ["diff", "nor_gl", "disp", "arm"] {
                assert!(files.contains(&format!("/{set}/{set}_{map}_4k.jpg")));
            }
        }
    }
}
