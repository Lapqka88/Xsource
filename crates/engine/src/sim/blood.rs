//! Small, bounded spray integrated in metres. Only the rendered mesh uses HU.
use super::{
    FIXED_STEP, Simulation,
    units::{to_hammer, to_meters},
};
use crate::{Entity, Kind, Material, Mesh, Scene, Vec2, Vec3, Vertex};
use std::sync::Arc;
const LIMIT: usize = 160;

#[derive(Clone, Debug)]
struct Drop {
    pos: Vec3,
    velocity: Vec3,
    radius: f32,
    age: f32,
    normal: Vec3,
    anchor: Option<(usize, Vec3, Vec3)>,
}
#[derive(Clone, Debug, Default)]
pub(super) struct Spray {
    drops: Vec<Drop>,
    entity: Option<usize>,
    seed: u32,
    material: u32,
}

pub(super) fn attach(scene: &mut Scene) {
    let mut mat = Material::new("Свежая кровь", 0x93131b);
    mat.roughness = 0.25;
    let slot = scene.materials.len() as u32;
    scene.materials.push(mat);
    scene
        .materials
        .push(Material::new("Подсыхающий след", 0x4e1013));
    let mut mesh = Mesh::default();
    for _ in 0..LIMIT {
        let start = mesh.vertices.len() as u32;
        for _ in 0..6 {
            mesh.vertex(Vertex::new(Vec3::ZERO, Vec3::Z, Vec2::ZERO, slot));
        }
        for j in 0..4 {
            let a = start + j;
            let b = start + (j + 1) % 4;
            mesh.indices.extend([a, b, start + 4, b, a, start + 5]);
        }
    }
    let mut e = Entity::new("Следы попаданий", Kind::Prop, Vec3::ZERO);
    e.solid = false;
    e.hidden = true;
    e.mesh = Some(scene.meshes.len());
    e.properties.push(("xsource_spray".into(), "1".into()));
    scene.meshes.push(mesh.into());
    scene.entities.push(e);
}
impl Spray {
    pub(super) fn new(scene: &Scene) -> Self {
        let Some((id, material)) = scene.entities.iter().enumerate().find_map(|(id, e)| {
            e.property("xsource_spray")?;
            let mesh = scene.meshes.get(e.mesh?)?;
            let material = mesh.vertices.first()?.material;
            (mesh.vertices.len() == 6 * LIMIT && (material as usize) + 1 < scene.materials.len())
                .then_some((id, material))
        }) else {
            return Self::default();
        };
        Self {
            entity: Some(id),
            material,
            seed: 71,
            ..Default::default()
        }
    }
    pub(super) fn emit(&mut self, pos: Vec3, dir: Vec3, damage: f32) {
        if self.entity.is_none() || !pos.is_finite() || !dir.is_finite() || damage <= 0. {
            return;
        }
        let n = (damage * 0.5).clamp(7., 24.) as usize;
        let evict = (self.drops.len() + n).saturating_sub(LIMIT);
        self.drops.drain(..evict);
        let mut rnd = || {
            self.seed = self.seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (self.seed >> 8) as f32 / 16777216.
        };
        for j in 0..n {
            let r = 0.003 + 0.009 * rnd();
            let jitter = Vec3::new(rnd() - 0.5, rnd() - 0.5, rnd() - 0.36) * 3.3;
            let v = dir * (if j % 3 == 0 { 2.1 } else { -1.3 }) * (0.6 + rnd()) + jitter;
            self.drops.push(Drop {
                pos: to_meters(pos),
                velocity: v,
                radius: r,
                age: 0.,
                normal: Vec3::ZERO,
                anchor: None,
            });
        }
    }
}

impl Simulation {
    pub fn blood_count(&self) -> usize {
        self.spray.drops.len()
    }
    pub(super) fn advance_spray(&mut self, s: &mut Scene) {
        let Some(id) = self.spray.entity else { return };
        if self.spray.drops.is_empty() {
            return;
        }
        let Some(index) = s.entities.get(id).and_then(|e| e.mesh) else {
            return;
        };
        let dt = FIXED_STEP;
        self.spray.drops.retain_mut(|d| {
            d.age += dt;
            if d.age > 22. {
                return false;
            }
            if let Some((i, p, n)) = d.anchor {
                let Some(e) = s.entities.get(i).filter(|e| !e.hidden) else {
                    return false;
                };
                let m = e.transform();
                d.pos = to_meters(m.transform_point3(p));
                d.normal = m
                    .inverse()
                    .transpose()
                    .transform_vector3(n)
                    .normalize_or_zero();
                return d.pos.is_finite() && d.normal != Vec3::ZERO;
            }
            if d.normal != Vec3::ZERO {
                return true;
            }
            // Quadratic drag: smaller droplets decelerate faster.
            d.velocity.z -= 9.81 * dt;
            d.velocity /= 1. + dt * 0.00022 * d.velocity.length() / d.radius;
            let delta = d.velocity * dt;
            let next = d.pos + delta;
            let dir = delta.normalize_or_zero();
            if let Some(hit) = s.trace(
                to_hammer(d.pos),
                dir,
                to_hammer(delta.length() + d.radius),
                |_, e| e.solid && !e.hidden && e.mesh.is_some(),
            ) {
                let m = s.entities[hit.entity].transform();
                let n = if hit.normal.dot(dir) > 0. {
                    -hit.normal
                } else {
                    hit.normal
                };
                d.pos += dir * to_meters(hit.distance) + n * 0.001;
                d.normal = n;
                d.anchor = Some((
                    hit.entity,
                    m.inverse().transform_point3(to_hammer(d.pos)),
                    m.transpose().transform_vector3(n),
                ));
            } else if let Some(w) = &self.wilderness {
                let ground = w.surface(next.truncate());
                if next.z <= ground.water && ground.water > ground.h + 0.005 {
                    return false;
                }
                if next.z <= ground.h + d.radius * 0.3 {
                    let p = next.truncate();
                    d.normal = Vec3::new(
                        ground.h - w.surface(p + Vec2::X * 0.04).h,
                        ground.h - w.surface(p + Vec2::Y * 0.04).h,
                        0.04,
                    )
                    .normalize();
                    d.pos = next.with_z(ground.h + 0.0025);
                } else {
                    d.pos = next;
                }
            } else {
                d.pos = next;
            }
            d.normal != Vec3::ZERO || d.age < 2.
        });
        s.entities[id].hidden = self.spray.drops.is_empty();
        let Some(first) = self.spray.drops.first() else {
            return;
        };
        let mesh = Arc::make_mut(&mut s.meshes[index]);
        let mat = self.spray.material;
        mesh.bounds = Default::default();
        for (i, vs) in mesh.vertices.as_chunks_mut::<6>().0.iter_mut().enumerate() {
            let Some(d) = self.spray.drops.get(i) else {
                for v in vs {
                    v.pos = to_hammer(first.pos);
                }
                continue;
            };
            let wet = d.normal == Vec3::ZERO;
            let axis = if wet {
                d.velocity.try_normalize().unwrap_or(Vec3::Z)
            } else {
                d.normal
            };
            let u = axis.any_orthonormal_vector();
            let v = axis.cross(u);
            let fade = (22. - d.age).min(1.);
            let radius = d.radius * fade * if wet { 1. } else { 2.6 + (i % 5) as f32 * 0.28 };
            let height = if wet {
                radius * (1. + d.velocity.length() * 0.72)
            } else {
                0.001 * fade
            };
            for (j, n) in [u, v, -u, -v, axis, -axis].into_iter().enumerate() {
                let vertex = &mut vs[j];
                vertex.pos = to_hammer(d.pos + n * if j < 4 { radius } else { height });
                vertex.normal = if wet { n } else { axis };
                vertex.material = mat + u32::from(d.age > 5.);
                mesh.bounds.include(vertex.pos);
            }
        }
        mesh.version = mesh.version.wrapping_add(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn spray_sticks_to_moving_surface_and_expires() {
        let mut scene = Scene::new("Коллизия");
        scene.materials.push(Material::new("Плита", 0x999999));
        scene.entities.push(Entity::block(
            "Плита",
            Vec3::ZERO,
            Vec3::new(1200., 1200., 6.),
            0,
        ));
        attach(&mut scene);
        let mut sim = Simulation::start(&scene);
        for _ in 0..10 {
            sim.spray.emit(Vec3::Z * 36., Vec3::X, 90.);
        }
        assert_eq!(sim.blood_count(), LIMIT);
        for _ in 0..75 {
            sim.advance_spray(&mut scene);
        }
        let d = &sim.spray.drops[0];
        assert!(d.anchor.is_some());
        let pos = d.pos;
        scene.entities[0].pos.x += to_hammer(1.);
        sim.advance_spray(&mut scene);
        assert!(sim.spray.drops[0].pos.distance(pos + Vec3::X) < 0.001);
        for d in &mut sim.spray.drops {
            d.age = 22.;
        }
        sim.advance_spray(&mut scene);
        assert_eq!(sim.blood_count(), 0);
        assert!(scene.entities[1].hidden);
    }
}
