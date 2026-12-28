//! Collider construction. Visual mesh indices and BSP planes stay immutable.
use super::{collision::CollisionIndex, units::to_meters};
use crate::{Entity, Hull, Kind, Mesh, Quat, Scene, Vec3, Vec4};
use rapier3d::{
    parry::transformation::vhacd::{VHACD, VHACDParameters},
    prelude::{Pose, SharedShape},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColliderKind {
    Box,
    Sphere,
    Cylinder,
    Capsule,
    Convex,
    Compound,
    Decomposition,
    Triangles,
}

#[derive(Clone)]
pub(super) struct Geometry {
    pub shape: SharedShape,
    pub local: Pose,
    pub kind: ColliderKind,
}

fn block(half: Vec3) -> SharedShape {
    SharedShape::cuboid(half.x, half.y, half.z)
}

fn valid_size(size: Vec3) -> bool {
    size.is_finite() && size.min_element() > 0.0001 && size.max_element() < 10000.
}

fn compound(e: &Entity) -> Option<SharedShape> {
    let mut parts = Vec::new();
    for (_, value) in e
        .properties
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case("xsource_box"))
    {
        if parts.len() >= 64 || value.len() > 256 {
            return None;
        }
        let mut vals = value.split_ascii_whitespace();
        let mut vec = || -> Option<Vec3> {
            Some(Vec3::new(
                vals.next()?.parse().ok()?,
                vals.next()?.parse().ok()?,
                vals.next()?.parse().ok()?,
            ))
        };
        let center = to_meters(vec()?);
        let half = to_meters(vec()? * 0.5);
        if vals.next().is_some()
            || !center.is_finite()
            || center.abs().max_element() > 100.
            || !valid_size(half)
        {
            return None;
        }
        parts.push((Pose::from_translation(center), block(half)));
    }
    (!parts.is_empty()).then(|| SharedShape::compound(parts))
}

fn mesh_points(m: &Mesh, e: &Entity) -> Option<Vec<Vec3>> {
    if m.indices.iter().any(|&i| i as usize >= m.vertices.len()) {
        return None;
    }
    let points = m
        .vertices
        .iter()
        .map(|v| to_meters(v.pos * e.scale))
        .collect::<Vec<_>>();
    points
        .iter()
        .all(|p| p.is_finite() && p.abs().max_element() < 10000.)
        .then_some(points)
}

fn convex(points: &[Vec3]) -> Option<SharedShape> {
    let &a = points.first()?;
    let b = points
        .iter()
        .map(|&v| v - a)
        .max_by(|u, v| u.length_squared().total_cmp(&v.length_squared()))?;
    let n = points
        .iter()
        .map(|&v| b.cross(v - a))
        .max_by(|u, v| u.length_squared().total_cmp(&v.length_squared()))?
        .try_normalize()?;
    // A flat mesh has no 3D inertia. Never pass co-planar point clouds to
    // the hull builder as a substitute for a solid with finite thickness.
    if !points.iter().any(|&v| n.dot(v - a).abs() > 0.0001) {
        return None;
    }
    let shape = SharedShape::convex_hull(points)?;
    let volume = shape.mass_properties(1.).mass();
    (volume.is_finite() && volume > 1e-10).then_some(shape)
}

/// Bound the cost of the convex contact proxy independently of the visible
/// tessellation. Keep actual extreme points in a set of support directions.
pub(crate) fn weathered_hull(mesh: &Mesh, e: &Entity) -> Option<SharedShape> {
    if mesh.vertices.len() > 65536 {
        return None;
    }
    let points = mesh_points(mesh, e)?;
    let mut support = Vec::with_capacity(80);
    for i in 0..80 {
        let d = if i < 6 {
            [
                Vec3::X,
                Vec3::Y,
                Vec3::Z,
                Vec3::NEG_X,
                Vec3::NEG_Y,
                Vec3::NEG_Z,
            ][i]
        } else {
            let z = 1. - 2. * (i as f32 - 5.5) / 74.;
            let (s, c) = (2.399963 * i as f32).sin_cos();
            let r = (1. - z * z).sqrt();
            Vec3::new(r * c, r * s, z)
        };
        let mut best = f32::NEG_INFINITY;
        let mut point = Vec3::ZERO;
        for &p in &points {
            let h = p.dot(d);
            if h > best {
                best = h;
                point = p;
            }
        }
        if !support.contains(&point) {
            support.push(point);
        }
    }
    convex(&support)
}

fn decompose(points: &[Vec3], mesh: &Mesh) -> Option<SharedShape> {
    // Decomposition is explicit and bounded. Empty/flat inputs must never
    // reach Compound::new, which requires at least one valid convex child.
    if points.len() > 4096 || mesh.indices.len() > 24576 {
        return None;
    }
    let indices: Vec<_> = mesh
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .copied()
        .filter(|tri| {
            let [a, b, c] = tri.map(|i| points[i as usize]);
            (b - a).cross(c - a).length_squared() > 1e-14
        })
        .collect();
    if indices.len() < 4 || convex(points).is_none() {
        return None;
    }
    let params = VHACDParameters {
        resolution: 32,
        max_convex_hulls: 12,
        ..Default::default()
    };
    let parts: Vec<_> = VHACD::decompose(&params, points, &indices, true)
        .compute_exact_convex_hulls(points, &indices)
        .into_iter()
        .filter_map(|(v, t)| SharedShape::convex_mesh(v, &t).map(|h| (Pose::IDENTITY, h)))
        .collect();
    (!parts.is_empty()).then(|| SharedShape::compound(parts))
}

pub(super) fn dynamic(scene: &Scene, e: &Entity) -> Option<Geometry> {
    let mesh = scene.meshes.get(e.mesh?)?;
    let center = to_meters(mesh.bounds.center() * e.scale);
    let half = to_meters(mesh.bounds.size() * e.scale.abs() * 0.5).max(Vec3::splat(0.002));
    if !valid_size(half) || !center.is_finite() || center.abs().max_element() > 10000. {
        return None;
    }
    let local = Pose::from_translation(center);
    let key = e.property("xsource_collider").unwrap_or("auto");
    let cylinder = e.mesh == Some(1) && (half.x - half.y).abs() < 0.00001;
    let (shape, local, kind) = match key {
        "active_segment" if let Some((shape, kind)) = super::motion::shape(e) => {
            (shape, Pose::IDENTITY, kind)
        }
        "support_hull" if let Some(shape) = weathered_hull(mesh, e) => {
            (shape, Pose::IDENTITY, ColliderKind::Convex)
        }
        "sphere" => (
            SharedShape::ball(half.min_element()),
            local,
            ColliderKind::Sphere,
        ),
        "capsule" => {
            let r = half.min_element();
            (
                SharedShape::capsule_z((half.z - r).max(0.), r),
                local,
                ColliderKind::Capsule,
            )
        }
        "cylinder" | "auto" if cylinder || key == "cylinder" => (
            SharedShape::cylinder(half.z, half.x.min(half.y)),
            Pose::from_parts(center, Quat::from_rotation_x(std::f32::consts::FRAC_PI_2)),
            ColliderKind::Cylinder,
        ),
        "compound" if let Some(shape) = compound(e) => {
            (shape, Pose::IDENTITY, ColliderKind::Compound)
        }
        "decompose"
            if mesh.vertices.len() <= 4096
                && let Some(shape) =
                    mesh_points(mesh, e).and_then(|points| decompose(&points, mesh)) =>
        {
            (shape, Pose::IDENTITY, ColliderKind::Decomposition)
        }
        "convex" | "auto"
            if e.mesh != Some(0)
                && mesh.vertices.len() <= 8192
                && let Some(shape) = mesh_points(mesh, e).and_then(|points| convex(&points)) =>
        {
            (shape, Pose::IDENTITY, ColliderKind::Convex)
        }
        _ => (block(half), local, ColliderKind::Box),
    };
    Some(Geometry { shape, local, kind })
}

pub(super) fn scenery(
    scene: &Scene,
    e: &Entity,
    collision: &CollisionIndex,
    solid_hulls: &[bool],
) -> Option<Geometry> {
    if e.kind == Kind::Trigger || e.is_background() || e.property("xsource_first_person").is_some()
    {
        return None;
    }
    let index = e.mesh?;
    if e.material.is_some_and(|id| {
        scene
            .materials
            .get(id as usize)
            .is_none_or(|m| m.style == 8)
    }) {
        return None;
    }
    if index < 2 && e.kind != Kind::World {
        return dynamic(scene, e);
    }
    let mesh = scene.meshes.get(index)?;
    let transform = e.transform();
    let points = mesh_points(mesh, e)?;
    let mut indices = Vec::with_capacity(mesh.indices.len() / 3);
    for &tri in mesh.indices.as_chunks::<3>().0 {
        let material = e
            .material
            .unwrap_or(mesh.vertices[tri[0] as usize].material);
        if scene.materials.get(material as usize)?.style == 8 {
            continue;
        }
        let [a, b, c] = tri.map(|i| points[i as usize]);
        if (b - a).cross(c - a).length_squared() < 1e-14 {
            continue;
        }
        if e.kind == Kind::World
            && !scene.space.hulls.is_empty()
            && collision.covered(
                scene,
                solid_hulls,
                tri.map(|i| transform.transform_point3(mesh.vertices[i as usize].pos)),
            )
        {
            continue;
        }
        indices.push(tri);
    }
    if indices.is_empty() {
        return None;
    }
    let shape = SharedShape::trimesh(points, indices).ok()?;
    Some(Geometry {
        shape,
        local: Pose::IDENTITY,
        kind: ColliderKind::Triangles,
    })
}

/// Intersect each brush face with the other half-spaces in local coordinates.
/// Bevels are part of the authored volume. A failed hull is never filled with
/// a guessed, larger box.
pub(super) fn brush(hull: &Hull) -> Option<(Pose, SharedShape)> {
    let center = hull.bounds.center();
    let half = hull.bounds.size() * 0.5;
    let pose = Pose::from_translation(to_meters(center));
    if !valid_size(to_meters(half))
        || !center.is_finite()
        || hull.planes.len() > 256
        || hull
            .planes
            .iter()
            .any(|v| !v.is_finite() || !(1e-6..=1e6).contains(&v.truncate().length_squared()))
    {
        return None;
    }
    if hull.planes.is_empty() {
        return Some((pose, block(to_meters(half))));
    }
    let mut planes: Vec<Vec4> = hull
        .planes
        .iter()
        .map(|plane| {
            let n = plane.truncate();
            n.extend(plane.w - n.dot(center))
        })
        .collect();
    for (i, axis) in [Vec3::X, Vec3::Y, Vec3::Z].into_iter().enumerate() {
        planes.push(axis.extend(half[i]));
        planes.push((-axis).extend(half[i]));
    }
    let mut vertices = Vec::new();
    let mut poly = Vec::new();
    let mut out = Vec::new();
    for plane in &planes {
        let n = plane.truncate();
        let origin = n * (plane.w / n.length_squared());
        let u = n.normalize().any_orthonormal_vector() * (half.length() * 2.);
        let v = n.normalize().cross(u);
        poly.clear();
        poly.extend([
            origin - u - v,
            origin + u - v,
            origin + u + v,
            origin - u + v,
        ]);
        for other in &planes {
            let Some(&last) = poly.last() else { break };
            let distance = |p: Vec3| other.truncate().dot(p) - other.w;
            let mut prev = last;
            let mut a = distance(prev);
            out.clear();
            for &p in &poly {
                let b = distance(p);
                if (a > 0.001) != (b > 0.001) {
                    out.push(prev.lerp(p, (a / (a - b)).clamp(0., 1.)));
                }
                if b <= 0.001 {
                    out.push(p);
                }
                prev = p;
                a = b;
            }
            std::mem::swap(&mut poly, &mut out);
        }
        if poly.len() >= 3 {
            vertices.extend(poly.iter().copied().map(to_meters));
        }
    }
    if vertices.len() < 4 {
        return None;
    }
    convex(&vertices).map(|shape| (pose, shape))
}
