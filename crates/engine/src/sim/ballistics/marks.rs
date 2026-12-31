//! Surface stamps outlive sparks. Keep rigid hits in body space and discard
//! ground hits once their original bed erodes or gets covered by a wave.
use super::*;
use crate::wild::{Object, Species};

pub const MAX_DECALS: usize = 512;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum DecalKind {
    Pock = 9,
    Splinter,
    Chip,
    Scorch,
}

#[derive(Clone, Debug)]
pub struct Decal {
    pub entity: Option<usize>,
    pub object: Option<Object>,
    pub kind: DecalKind,
    pub radius: f32,
    pub opacity: f32,
    pub age: f32,
    point: Vec3,
    normal: Vec3,
    tangent: Vec3,
}

fn object_frame(o: Object, sim: &Simulation, alpha: f32) -> Option<(Vec3, crate::Quat)> {
    let w = sim.wilderness.as_ref()?;
    // A stump keeps the originating ID even after the trunk falls.
    Some(
        w.moved
            .get(&o.id)
            .filter(|body| body.source.kind == o.kind)
            .map_or_else(|| o.rest_pose(&w.world), |body| body.pose(alpha)),
    )
}

impl Decal {
    pub fn pose(&self, scene: &Scene, sim: &Simulation) -> Option<(Vec3, Vec3, Vec3)> {
        if let Some(o) = self.object {
            let (origin, rot) = object_frame(o, sim, sim.interpolation_alpha())?;
            return Some((
                origin + rot * self.point,
                rot * self.normal,
                rot * self.tangent,
            ));
        }
        let Some(id) = self.entity else {
            return Some((self.point, self.normal, self.tangent));
        };
        let e = scene.entities.get(id)?;
        if e.hidden || !e.solid {
            return None;
        }
        let rot = crate::rotation(e.angles);
        Some((
            to_meters(e.pos) + rot * self.point,
            rot * self.normal,
            rot * self.tangent,
        ))
    }
}

impl Ordnance {
    pub(super) fn imprint(
        &mut self,
        sim: &Simulation,
        s: &Scene,
        hit: &crate::RayHit,
        object: Option<Object>,
        r: &Round,
        normal: Vec3,
    ) {
        if r.wet || !normal.is_finite() || normal.length_squared() < 0.5 {
            return;
        }
        let normal = normal.normalize();
        let (entity, point, n, mut kind) = if let Some(o) = object {
            if o.kind == Species::Shrub {
                return;
            }
            let Some((origin, rot)) = object_frame(o, sim, 1.) else {
                return;
            };
            let inv = rot.conjugate();
            let kind = if matches!(o.kind, Species::Rock | Species::Pebble) {
                DecalKind::Chip
            } else {
                DecalKind::Splinter
            };
            (None, inv * (r.pos - origin), inv * normal, kind)
        } else if hit.entity == usize::MAX {
            let Some(w) = &sim.wilderness else { return };
            let ground = w.surface(r.pos.truncate());
            if ground.depth() > 0.01 || (r.pos.z - ground.h).abs() > 0.095 || normal.z < 0.2 {
                return;
            }
            (None, r.pos, normal, DecalKind::Pock)
        } else {
            let Some(e) = s.entities.get(hit.entity) else {
                return;
            };
            if !e.solid
                || e.hidden
                || sim.combat.guards.contains_key(&hit.entity)
                || e.property("xsource_walk_route").is_some()
            {
                return;
            }
            let inv = crate::rotation(e.angles).conjugate();
            let wood = sim
                .body_state(hit.entity)
                .and_then(|b| b.material)
                .is_some_and(|m| m.key == "wood");
            (
                Some(hit.entity),
                inv * (r.pos - to_meters(e.pos)),
                inv * normal,
                if wood {
                    DecalKind::Splinter
                } else {
                    DecalKind::Chip
                },
            )
        };
        if r.kind != Payload::Tracer {
            kind = DecalKind::Scorch;
        }
        // Cosmetic variation must not consume the flight/fragment random stream.
        let noise = r.pos.x.to_bits().rotate_left(11) ^ r.pos.y.to_bits() ^ self.tick;
        let variation = noise.wrapping_mul(0x9e37_79b9);
        let radius = match kind {
            DecalKind::Scorch if entity.is_none() && object.is_none() => 0.43,
            DecalKind::Scorch => 0.124,
            DecalKind::Pock => 0.115,
            DecalKind::Splinter => 0.089,
            DecalKind::Chip => 0.063,
        } * (0.84 + 0.32 * (variation & 65535) as f32 / 65535.);
        let turn = (variation >> 16) as f32 * std::f32::consts::TAU / 65535.;
        let fibre = match object {
            Some(o) if o.kind == Species::Driftwood => Vec3::X,
            Some(_) => Vec3::Z,
            None => Vec3::Y,
        };
        let tangent = if kind == DecalKind::Splinter && n.dot(fibre).abs() < 0.96 {
            (fibre - n * n.dot(fibre)).normalize()
        } else {
            crate::Quat::from_axis_angle(n, turn) * n.any_orthonormal_vector()
        };
        if self.decals.len() >= MAX_DECALS {
            self.decals.remove(0);
        }
        self.decals.push(Decal {
            entity,
            object,
            point,
            normal: n,
            tangent,
            kind,
            radius,
            age: 0.,
            opacity: 1.,
        });
    }

    pub(super) fn age_decals(&mut self, sim: &Simulation, s: &Scene) {
        self.decals.retain_mut(|m| {
            let mut rate = 1.;
            if m.object.is_some() {
                if sim.wilderness.is_none() {
                    return false;
                }
            } else if let Some(id) = m.entity {
                if sim.killed.contains(&id) || m.pose(s, sim).is_none() {
                    return false;
                }
                // Follow consumed fuel rather than elapsed time: quenching a board
                // arrests growth, and the scar follows the fragment in body space.
                if m.kind == DecalKind::Scorch {
                    let char = sim.structures.char_fraction(id);
                    if char > 0. {
                        m.radius = m.radius.max(0.11 + 0.68 * char.sqrt());
                    }
                }
            } else if let Some(w) = &sim.wilderness {
                let surface = w.surface(m.point.truncate());
                if (surface.h - m.point.z).abs() > 0.10 {
                    return false;
                }
                rate += w.air.rain() * 9. + surface.depth().clamp(0., 0.1) * 1100.;
            } else {
                return false;
            }
            m.age += FIXED_STEP * rate;
            m.opacity = ((90. - m.age) / 14.).clamp(0., 1.);
            m.opacity > 0.
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wild::{Config, Landmark};

    #[test]
    fn surf_washes_away_ground_marks_while_dry_marks_stay() {
        let scene = Config {
            span: 1024,
            ..Default::default()
        }
        .scene(Landmark::Surf)
        .unwrap();
        let sim = Simulation::start(&scene);
        let shore = sim.wilderness.as_ref().unwrap();
        let mut ord = Ordnance::default();
        for offset in [-7., 12.] {
            let xy = to_meters(sim.player_pos).truncate() + Vec2::X * offset;
            let a = shore.surface(xy);
            assert!(if offset < 0. {
                a.depth() > 0.1
            } else {
                a.depth() < 0.001
            });
            ord.decals.push(Decal {
                entity: None,
                object: None,
                kind: DecalKind::Pock,
                point: xy.extend(a.h),
                normal: Vec3::Z,
                tangent: Vec3::X,
                radius: 0.1,
                opacity: 1.,
                age: 0.,
            });
        }
        let dry = ord.decals[1].point;
        for _ in 0..60 {
            ord.age_decals(&sim, &scene);
        }
        assert_eq!(ord.decals.len(), 1);
        assert_eq!(ord.decals[0].point, dry);
        assert_eq!(ord.decals[0].opacity, 1.);
    }
}
