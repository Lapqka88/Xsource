//! Coarse continuation of the watershed past the last walkable tile.
//! Every ring has the same number of segments. The four corners share
//! vertices, including the point where the last edge meets the first.
use xsource::{Vec2, wild::Landscape};

const EDGES: usize = 4;
const INTERVALS: usize = 136;

pub(super) struct Skyline {
    pub sites: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
}

impl Skyline {
    pub fn new(w: &Landscape) -> Self {
        let c = w.config;
        let size = c.span as usize;
        let steps = (size / 12).clamp(192, 480).next_multiple_of(8);
        let row = steps * EDGES;
        let boundary = size as f32 * 0.5;
        let mut sites = Vec::with_capacity(row * (INTERVALS + 2));
        let mut indices = Vec::with_capacity(row * 6 * (INTERVALS + 1));
        for ring in 0..=INTERVALS + 1 {
            let distance = ring.saturating_sub(1) as f32;
            let gap = distance * (9.5 + distance * 0.194);
            let d = boundary + gap;
            for step in 0..row {
                let t = -d + (step % steps) as f32 * (2. * d / steps as f32);
                let p = match step / steps {
                    0 => Vec2::new(t, -d),
                    1 => Vec2::new(d, t),
                    2 => Vec2::new(-t, d),
                    _ => Vec2::new(-d, -t),
                };
                let (h, cover) = if ring <= 1 {
                    let a = w.at(p);
                    (a.h.max(a.water), a.canopy)
                } else {
                    let (h, cover) = c.horizon(p, gap);
                    // Continue canopy height outside the last playable tile.
                    // Ramp up over the first rings: do not lift the seam,
                    // marshes or sea. These summits have no collision bodies.
                    let fringe = (gap / 47.).min(1.) * ((h - 1.9) / 8.).clamp(0., 1.);
                    let woods = (cover * c.density).clamp(0., 1.);
                    let crown = (woods * 2.45).min(1.);
                    (h + (10. + 5.2 * woods) * fringe * crown, woods)
                };
                // The heightfield uses independent tile LOD. Seal any gaps
                // where a 2 m detail sample meets the 12 m outer rim.
                let z = if ring == 0 { h - 38. } else { h };
                sites.push([p.x, p.y, z, cover]);
                if ring > 0 {
                    let prev = ((ring - 1) * row) as u32;
                    let a = prev + step as u32;
                    let b = prev + ((step + 1) % row) as u32;
                    let c = a + row as u32;
                    let d = b + row as u32;
                    indices.extend_from_slice(&[a, c, b, b, c, d]);
                }
            }
        }
        Self { sites, indices }
    }
}

pub(super) struct RangeMesh {
    pub sites: wgpu::Buffer,
    pub indices: wgpu::Buffer,
    pub count: u32,
    pub stride: usize,
    pub pipe: wgpu::RenderPipeline,
}

impl RangeMesh {
    pub fn new(device: &wgpu::Device, w: &Landscape, module: &wgpu::ShaderModule) -> Self {
        let data = Skyline::new(w);
        Self {
            stride: data.sites.len() / (INTERVALS + 2),
            sites: super::buffer(
                device,
                "Distant hills",
                wgpu::BufferUsages::STORAGE,
                &data.sites,
            ),
            indices: super::buffer(
                device,
                "Distant hill indices",
                wgpu::BufferUsages::INDEX,
                &data.indices,
            ),
            count: data.indices.len() as u32,
            pipe: super::pipeline(
                device,
                module,
                "wild_far_face",
                Some("far_color"),
                &[super::HDR, super::MOTION],
                true,
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xsource::wild::Config;
    #[test]
    fn outer_ring_is_watertight_and_faces_up() {
        let w = Landscape::generate(Config {
            span: 1024,
            ..Config::default()
        })
        .unwrap();
        let m = Skyline::new(&w);
        let row = m.sites.len() / (INTERVALS + 2);
        let count = row * INTERVALS * 2;
        assert_eq!(m.indices.len(), (count + 2 * row) * 3);
        for i in 0..row {
            let [x, y, z, cover] = m.sites[i + row];
            let p = Vec2::new(x, y);
            let edge = w.at(p);
            assert_eq!(p.abs().max_element(), 512.);
            assert_eq!(z, edge.h.max(edge.water));
            assert_eq!(cover, edge.canopy);
        }
        let mut area = 0.0f64;
        for face in m.indices[6 * row..].as_chunks::<3>().0 {
            let get = |j: u32| {
                let [x, y, z, cover] = m.sites[j as usize];
                assert!(z.is_finite() && (0.0..=1.0).contains(&cover));
                Vec2::new(x, y)
            };
            let a = get(face[0]);
            let twice = (get(face[1]) - a).perp_dot(get(face[2]) - a);
            assert!(twice > 0.);
            area += f64::from(twice) * 0.5;
        }
        let r = f64::from(m.sites.last().unwrap()[0].abs());
        let target = 4. * r * r - 1024. * 1024.;
        assert!((area - target).abs() < 0.00001 * target);
    }
}
