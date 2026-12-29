use super::{
    Landscape, Vec3,
    mesh::{Pose, Shape, Shapes},
};
use glam::Quat;
use xsource::{
    sim::Wilderness,
    wild::{Herb, Model, Object, Species},
};

// The fade is stored in state.w. 0 and 1 retain their meaning for standing
// and felled trees. 2+t and 4+t use complementary tests on a pixel hash.
const TREE_BANDS: [(f32, f32); 3] = [(18.3, 24.3), (46.4, 56.4), (96., 118.)];
pub(super) const GEOMETRY_END: f32 = TREE_BANDS[2].1;

fn transition(d: f32, (a, b): (f32, f32)) -> f32 {
    let t = ((d - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

pub(super) fn impostor_weight(d2: f32) -> f32 {
    let band = TREE_BANDS[2];
    if d2 >= band.1 * band.1 {
        1.
    } else if d2 <= band.0 * band.0 {
        0.
    } else {
        transition(d2.sqrt(), band)
    }
}

fn tree_levels(d: f32, mut add: impl FnMut(usize, f32)) {
    for (level, band) in TREE_BANDS.into_iter().enumerate() {
        if d >= band.1 {
            continue;
        }
        if d <= band.0 {
            add(level, 0.);
        } else {
            let t = transition(d, band);
            add(level, 2. + t);
            if level < 2 {
                add(level + 1, 4. + t);
            }
        }
        break;
    }
}

#[derive(Default, Clone)]
pub(super) struct GroundCover {
    // Base scatter belongs to the immutable Landscape. Motion, cutting,
    // wetness, LOD and visibility still come from this frame.
    scatter: std::collections::BTreeMap<usize, Vec<Object>>,
    patches: std::collections::BTreeMap<(i32, i32), Vec<Herb>>,
}
impl GroundCover {
    pub fn gather(&mut self, visible: &mut Plants<'_>) {
        let scans = visible.shapes.has_scans();
        if !scans && !visible.world.config.thickets() {
            return;
        }
        let eye = visible.eye;
        let w = visible.world;
        let center = (eye.truncate() / 8.).floor().as_ivec2();
        self.patches
            .retain(|&(x, y), _| (x - center.x).abs() <= 6 && (y - center.y).abs() <= 6);
        for y in center.y - 5..=center.y + 5 {
            for x in center.x - 5..=center.x + 5 {
                let p = glam::Vec2::new(x as f32 + 0.5, y as f32 + 0.5) * 8.;
                let z = w.at(p).h;
                let v = p.extend(z) - eye;
                if v.length_squared() > 40. * 40. || !(visible.inside)(v, 8.5) {
                    continue;
                }

                let burns = visible
                    .state
                    .map(|s| s.burn_marks(p, 4.))
                    .unwrap_or_default();
                if v.length_squared() < 22. * 22. {
                    w.fungi(x, y, |pos, h, seed| {
                        let dv = pos - eye;
                        let d = dv.length();
                        let xy = pos.truncate();
                        if d >= 15.
                            || !(visible.inside)(dv, h)
                            || burns
                                .iter()
                                .any(|b| b.truncate().distance_squared(xy) < b.z * b.z)
                            || visible
                                .state
                                .and_then(|s| s.shore.as_ref())
                                .is_some_and(|s| s.contains(xy) && s.ground.disturbed(s.local(xy)))
                        {
                            return;
                        }
                        let size = h * ((15. - d) * 0.31).min(1.);
                        let q = Quat::from_rotation_z(seed * 19.);
                        let pose = Pose::new(
                            pos,
                            q,
                            Vec3::new(0.77 + seed * 0.48, 0.89 + seed * 0.22, 1.) * size,
                            8.,
                            seed,
                            [0.; 4],
                        );
                        let lod = usize::from(d > 3.5) + usize::from(d > 8.);
                        visible.shapes.queue(Shape::Mushroom, lod, pose, 0);
                        if visible.sun.is_some() && d < 7. {
                            visible.shapes.queue(Shape::Mushroom, 1, pose, 1);
                        }
                    });
                }
                if !scans {
                    continue;
                }
                let patch = self.patches.entry((x, y)).or_insert_with(|| {
                    let mut out = Vec::new();
                    w.herbs(x, y, |a| out.push(a));
                    out
                });
                for &h in patch.iter() {
                    let xy = h.pos.truncate();
                    if burns
                        .iter()
                        .any(|b| b.truncate().distance_squared(xy) < b.z * b.z)
                        || visible
                            .state
                            .and_then(|s| s.shore.as_ref())
                            .is_some_and(|s| s.contains(xy) && s.ground.disturbed(s.local(xy)))
                    {
                        continue;
                    }
                    let v = h.pos - eye;
                    let d = v.length();
                    if d > 26. + h.height * 18. || !(visible.inside)(v, 1.3 * h.height) {
                        continue;
                    }
                    let mut height = h.height;
                    let near = matches!(
                        h.model,
                        Model::GrassMedium01 | Model::GrassMedium02 | Model::GrassBermuda01
                    );
                    let lod = if d < if near { 4.6 } else { 5.7 } {
                        0
                    } else if d < 14. {
                        1
                    } else {
                        2
                    };
                    if d > 19. {
                        height *= ((27. + height * 16. - d) * 0.13).clamp(0.01, 1.);
                    }
                    let q = Quat::from_rotation_z(std::f32::consts::TAU * h.random(4));
                    let bend = visible
                        .state
                        .map(|s| s.bend(h.pos.truncate()))
                        .unwrap_or_default();
                    let pose = Pose::new(
                        h.pos,
                        q,
                        Vec3::splat(height),
                        if near { 5. } else { 4. },
                        h.random(3),
                        [1. - h.stiffness, 0., bend.x, bend.y],
                    );
                    if d < 19. && visible.sun.is_some() && height > 0.145 {
                        visible.shapes.queue(
                            Shape::Scan(h.model, h.random(16)),
                            lod.max(1),
                            pose,
                            1,
                        );
                    }
                    visible
                        .shapes
                        .queue(Shape::Scan(h.model, h.random(16)), lod, pose, 0);
                }
            }
        }
    }
}

pub(super) struct Plants<'a> {
    pub shapes: &'a mut Shapes,
    pub world: &'a Landscape,
    pub state: Option<&'a Wilderness>,
    pub eye: Vec3,
    pub inside: &'a dyn Fn(Vec3, f32) -> bool,
    pub alpha: f32,
    pub sun: Option<[glam::Mat4; 2]>,
}
impl Plants<'_> {
    pub fn nearby(&mut self, cover: &mut GroundCover) {
        let w = self.world;
        let eye = self.eye;
        cover
            .scatter
            .retain(|&tile, _| w.tiles[tile].center.distance_squared(eye.truncate()) < 135. * 135.);
        for i in w.tile_ids(eye.truncate(), GEOMETRY_END + 5.) {
            let t = &w.tiles[i];
            let c = t.center.extend((t.min_h + t.max_h) * 0.5 + 7.);
            if (self.sun.is_none() || c.distance_squared(eye) > 147. * 147.)
                && !(self.inside)(c - eye, 32. + (t.max_h - t.min_h) * 0.5)
            {
                continue;
            }
            for &o in w.trees_in(i) {
                if self.state.is_some_and(|s| s.moved.contains_key(&o.id)) {
                    self.insert(
                        Object {
                            kind: Species::Stump,
                            height: 0.37,
                            width: o.radius * 1.52,
                            ..o
                        },
                        false,
                    )
                } else {
                    self.insert(o, false);
                }
            }
            if t.center.distance_squared(eye.truncate()) < 110. * 110. {
                let objects = cover.scatter.entry(i).or_insert_with(|| {
                    let mut objects = Vec::new();
                    w.scatter(i, |o| objects.push(o));
                    objects
                });
                for &o in objects.iter() {
                    if self.state.is_none_or(|s| !s.moved.contains_key(&o.id)) {
                        self.insert(o, false);
                    }
                }
            }
        }
        if let Some(s) = self.state {
            for f in s.moved.values() {
                self.insert(f.source, true);
            }
        }
    }
    fn insert(&mut self, o: Object, loose: bool) {
        let b = loose
            .then(|| self.state.unwrap().moved.get(&o.id))
            .flatten();
        let p = b.map_or(o.pos, |f| f.pos);
        let tree = o.kind.tree();
        let size = o.height.max(o.radius);
        let r = if tree {
            size * 0.81
        } else {
            size.max(o.width) * 1.74
        };
        let d = p.distance(self.eye);
        let end = if tree {
            GEOMETRY_END
        } else if o.kind == Species::Shrub {
            (44. + size * 51.).min(98.)
        } else {
            (size * 53. + 15.).min(87.)
        };
        let visible = (self.inside)(
            p - self.eye + Vec3::Z * (size * 0.44),
            if loose { size * 1.52 } else { r },
        );
        // A felled trunk has no standing-tree impostor.
        if (d > end && !(tree && loose && d < 280.))
            || (!visible && (self.sun.is_none() || d > 126.))
        {
            return;
        }
        let (origin, rot) = b.map_or_else(|| o.rest_pose(self.world), |f| f.pose(self.alpha));
        // Small saplings occupy fewer pixels at the same distance. The
        // root of a large tree can be far below its visible upper branches.
        let detail_d = if tree {
            d * (15. / size).clamp(1., 2.15)
        } else {
            d
        };
        let near = if tree {
            21.3
        } else if o.stone_id().is_some() {
            (size * 13. + 1.3).min(23.)
        } else {
            (size * 6. + 1.4).min(10.)
        };
        let far = if tree {
            51.4
        } else if o.stone_id().is_some() {
            (size * 36. + 5.).min(60.)
        } else {
            (size * 19. + 4.).min(32.)
        };
        let lod = usize::from(detail_d > near) + usize::from(detail_d > far);
        let (source, scale) = if let Some(index) = o.architecture() {
            (Shape::Timber(index), Vec3::new(o.width, o.width, o.height))
        } else if let Some(index) = o.stone_id() {
            (Shape::Stone(index), o.stone_scale())
        } else if let Some(index) = o.coppice(self.world) {
            let spread = 0.739 + o.random(421) * 0.457;
            (
                Shape::Coppice(index),
                Vec3::new(o.height * spread, o.height * spread, o.height),
            )
        } else {
            let Some(species) = o.scan_model(self.world) else {
                return;
            };
            (Shape::Scan(species, o.random(333)), o.model_scale(species))
        };
        let seed = o.random(67);
        let kind = match o.kind {
            Species::Birch | Species::Aspen => 2.,
            Species::Oak | Species::Alder => 1.,
            Species::Fir | Species::Pine => 3.,
            Species::Shrub => 4.,
            Species::Rock | Species::Pebble => 7.,
            Species::Stump | Species::Driftwood => 6.,
        };
        let flex = if loose {
            0.
        } else if tree {
            0.42
        } else if o.kind == Species::Shrub {
            0.71
        } else {
            0.
        };
        let wet = b.map_or_else(
            || ((self.world.at(p.truncate()).water - p.z + 0.055) / 0.12).clamp(0., 1.),
            |f| f.wet,
        );
        let cut = if tree {
            self.state
                .and_then(|s| s.cuts.get(&o.id))
                .copied()
                .unwrap_or_default()
        } else {
            0.
        };
        let state = if o.stone_id().is_some() {
            let at = self.world.at(p.truncate());
            let water = self
                .state
                .map_or(at.water, |s| s.surface(p.truncate()).water);
            let coastal = at.h < 2.8;
            let surface = if !coastal && at.wet > 0.67 && at.canopy > 0.32 {
                4.
            } else if o.random(528) < 0.31 {
                32.
            } else if o.random(749) < 0.29 {
                5.
            } else if !coastal && o.random(718) < 0.46 {
                33.
            } else {
                17.
            };
            [
                surface,
                b.map_or(0., |f| f.wet),
                water,
                if loose { 1. } else { 0. },
            ]
        } else if tree {
            [o.radius, wet, cut, if loose { 1. } else { 0. }]
        } else if o.kind == Species::Shrub {
            let mut bend = self.state.map(|s| s.bend(p.truncate())).unwrap_or_default();
            if let Some(zone) = self
                .state
                .and_then(|s| s.shore.as_ref())
                .filter(|s| s.contains(p.truncate()))
            {
                let water = zone.water_at(p.truncate());
                let ratio = (water.depth / o.height).clamp(0., 1.);
                bend += water.velocity.clamp_length_max(1.45) * (0.391 * ratio);
            }
            [flex, wet, bend.x, bend.y]
        } else {
            [flex, wet, 0., if loose { 1. } else { 0. }]
        };
        let pose = Pose::new(origin, rot, scale, kind, seed, state);
        if let Some(matrices) = self.sun {
            let center = origin + rot * (Vec3::Z * size * 0.46);
            for (k, vp) in matrices.into_iter().enumerate() {
                let pos = vp.transform_point3(center);
                let width = if k == 0 { 15. } else { 68. };
                if pos.truncate().abs().max_element() > 1. + r / width || pos.z < 0. || pos.z > 1. {
                    continue;
                }
                if k == 1 && size < 0.25 {
                    continue;
                }
                if tree && !loose {
                    // Hold the final mesh in the shadow map until the
                    // next cascade takes over. Never draw the impostor
                    // transition into a geometry-only cascade.
                    let shadow_d = if k == 0 {
                        detail_d
                    } else {
                        detail_d.max(TREE_BANDS[0].1)
                    };
                    tree_levels(shadow_d.min(TREE_BANDS[1].1), |level, fade| {
                        let mut item = pose;
                        item.state[3] = fade;
                        self.shapes.queue(source, level, item, k + 1);
                    });
                } else {
                    let shadow_lod = if k == 0 { lod } else { lod.max(1) };
                    self.shapes.queue(source, shadow_lod, pose, k + 1);
                }
            }
        }
        if !visible {
            return;
        }
        if tree && !loose {
            tree_levels(detail_d.min(d.max(TREE_BANDS[1].1)), |level, fade| {
                let mut item = pose;
                item.state[3] = fade;
                self.shapes.queue(source, level, item, 0);
            });
        } else {
            self.shapes.queue(source, lod, pose, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn canopy_crossfades_are_complementary_everywhere() {
        for step in 0..=1400 {
            let d = step as f32 * 0.1;
            let mut meshes = Vec::new();
            tree_levels(d, |lod, fade| meshes.push((lod, fade)));
            let bill = impostor_weight(d * d);
            assert!(meshes.len() <= 2);
            let mut sum = bill;
            for &(lod, fade) in &meshes {
                assert!(lod < 3 && fade != 1.);
                sum += if fade < 2. {
                    1.
                } else if fade < 4. {
                    3. - fade
                } else {
                    fade - 4.
                };
            }
            assert!((sum - 1.).abs() < 1e-5, "coverage at {d} = {sum}");
        }
    }
}
