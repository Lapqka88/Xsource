//! Secondary vegetation draws real cutouts in crossed, curved planes.
//! A given patch keeps its roots, phase and species as LOD changes. Only
//! the number of visible stems and the curvature of each plane change.
use super::{Landscape, Stem, Tuft, Vec2, Vec3, Wilderness};
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Sward {
    patches: BTreeMap<(i32, i32), Vec<Tuft>>,
}

impl Sward {
    pub fn gather(
        &mut self,
        w: &Landscape,
        eye: Vec3,
        state: Option<&Wilderness>,
        inside: &impl Fn(Vec3, f32) -> bool,
        slots: &mut [Vec<Stem>],
    ) {
        let center = (eye.truncate() / 8.).floor().as_ivec2();
        self.patches
            .retain(|&(x, y), _| (x - center.x).abs() <= 20 && (y - center.y).abs() <= 20);
        for y in center.y - 18..=center.y + 18 {
            for x in center.x - 18..=center.x + 18 {
                let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5) * 8.;
                if p.abs().max_element() >= w.extent() {
                    continue;
                }
                let v = p.extend(w.at(p).h) - eye;
                if v.length_squared() > 149. * 149. || !inside(v, 10.) {
                    continue;
                }
                let patch = self.patches.entry((x, y)).or_insert_with(|| {
                    let mut b = Vec::new();
                    w.swaths(x, y, |a| b.push(a));
                    b
                });
                let burns = state.map(|s| s.burn_marks(p, 4.)).unwrap_or_default();
                for herb in patch.iter() {
                    let mut root = herb.root;
                    if burns
                        .iter()
                        .any(|b| b.truncate().distance_squared(root.truncate()) < b.z * b.z)
                    {
                        continue;
                    }
                    let delta = root - eye;
                    let d = delta.length();
                    let rosette = herb.kind >= 48;
                    let far = if rosette { 39. } else { 139. };
                    if d > far || !inside(delta, herb.height + 0.54) {
                        continue;
                    }
                    let rank = (herb.seed * 136.73).fract();
                    let cutoff = if rosette {
                        far * (0.62 + rank * 0.38)
                    } else {
                        19. + 104. * rank
                    };
                    let fade = ((cutoff - d) / if rosette { 6. } else { 33. }).clamp(0., 1.);
                    let h = herb.height * fade;
                    if h < 0.042 {
                        continue;
                    }
                    let level = if rosette {
                        0
                    } else if d < 25. + 8. * rank {
                        1
                    } else {
                        2
                    };
                    let mut bend = Vec2::ZERO;
                    let width = if rosette {
                        0.239
                    } else {
                        (0.502 + 0.227 * herb.seed + 0.261 * herb.height)
                            * (1. + 0.003 * d.min(51.))
                    };
                    let mut color = herb.color;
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
                            root.z = zone.elevation(p) - 0.037;
                            let water = zone.water_at(p);
                            let sub = (water.depth / herb.height).clamp(0., 1.);
                            bend += water.velocity.clamp_length_max(1.63) * 0.49 * sub;
                            color *= 1. - 0.49 * sub;
                        }
                    }
                    slots[level].push(Stem {
                        origin: root.extend(h).to_array(),
                        shape: [herb.seed, color, herb.shade, herb.kind as f32],
                        state: [bend.x, bend.y, width, d],
                    });
                }
            }
        }
    }
}

/// 7 broad leaves per rosette, two intersecting planes near the player,
/// one inclined plane in the distance. All roots and midribs are anchored.
pub(super) fn indices(indices: &mut Vec<u32>) -> [std::ops::Range<u32>; 3] {
    [(7u32, 2u32, 2u32), (2, 2, 1), (1, 1, 1)].map(|(count, rows, cols)| {
        let first = indices.len() as u32;
        for plane in 0..count {
            for y in 0..rows {
                for x in 0..cols {
                    let index = |i: u32, j: u32| {
                        plane * 9 + (y + j) * (2 / rows) * 3 + (x + i) * (2 / cols)
                    };
                    let a = index(0, 0);
                    let b = index(1, 0);
                    let c = index(0, 1);
                    let d = index(1, 1);
                    indices.extend([a, b, c, c, b, d]);
                }
            }
        }
        first..indices.len() as u32
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn canopy_uses_only_complete_cards_in_the_shader_layout() {
        let mut data = vec![0; 7];
        let cuts = super::indices(&mut data);
        for (r, (planes, triangles)) in cuts.into_iter().zip([(7, 56), (2, 8), (1, 2)]) {
            let indices = &data[r.start as usize..r.end as usize];
            assert_eq!(indices.len(), triangles * 3);
            assert!(indices.iter().all(|i| *i < 9 * planes));
            for tri in indices.as_chunks::<3>().0 {
                assert!(tri.iter().all(|i| i / 9 == tri[0] / 9));
                assert!(tri[0] != tri[1] && tri[0] != tri[2] && tri[1] != tri[2]);
            }
        }
    }
}
