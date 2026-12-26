use super::{aabb_intersects, aabb_triangle_intersects};
use crate::{Bounds, Kind, Scene, Vec3, Volume};

#[derive(Clone, Copy, Debug)]
enum Shape {
    Hull(usize),
    Triangle(usize, usize),
    Entity(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ContactTarget {
    Hull,
    Entity(usize),
}
#[derive(Clone, Copy, Debug)]
struct Item {
    bounds: Bounds,
    shape: Shape,
}
#[derive(Debug)]
struct Node {
    bounds: Bounds,
    begin: usize,
    end: usize,
    skip: usize,
}
#[derive(Debug, Default)]
pub(crate) struct CollisionIndex {
    nodes: Vec<Node>,
    items: Vec<Item>,
    triangles: Vec<[Vec3; 3]>,
    movable: Vec<usize>,
    initial_count: usize,
}

fn partition(nodes: &mut Vec<Node>, items: &mut [Item], first: usize) {
    if items.is_empty() {
        return;
    }
    let mut bounds = Bounds::default();
    for item in items.iter() {
        bounds.include(item.bounds.min);
        bounds.include(item.bounds.max);
    }
    let node = nodes.len();
    nodes.push(Node {
        bounds,
        begin: first,
        end: first + items.len(),
        skip: 0,
    });
    if items.len() > 8 {
        let axis = bounds.size().max_position();
        let middle = items.len() / 2;
        items.select_nth_unstable_by(middle, |a, b| {
            a.bounds.center()[axis].total_cmp(&b.bounds.center()[axis])
        });
        let (left, right) = items.split_at_mut(middle);
        partition(nodes, left, first);
        partition(nodes, right, first + middle);
        nodes[node].end = first;
    }
    nodes[node].skip = nodes.len();
}

impl CollisionIndex {
    pub fn new(scene: &Scene) -> Self {
        let mut nodes = Vec::new();
        let mut items = Vec::new();
        let mut triangles = Vec::new();
        let mut movable = Vec::new();
        for (i, h) in scene.space.hulls.iter().enumerate() {
            if matches!(h.kind, Volume::Solid | Volume::PlayerClip) {
                items.push(Item {
                    bounds: h.bounds,
                    shape: Shape::Hull(i),
                });
            }
        }
        for (i, e) in scene.entities.iter().enumerate() {
            let Some(m) = e.mesh.and_then(|id| scene.meshes.get(id)) else {
                continue;
            };
            if e.kind == Kind::Trigger {
                continue;
            }
            if e.kind == Kind::World
                && e.solid
                && !e.hidden
                && triangles.len() + m.indices.len() / 3 < 1_500_000
            {
                let tr = e.transform();
                for &[a, b, c] in m.indices.as_chunks::<3>().0 {
                    let mat = e.material.unwrap_or(m.vertices[a as usize].material);
                    if scene.materials[mat as usize].style == 8 {
                        continue;
                    }
                    let tri = [a, b, c].map(|v| tr.transform_point3(m.vertices[v as usize].pos));
                    let mut bounds = Bounds::default();
                    for p in tri {
                        bounds.include(p);
                    }
                    items.push(Item {
                        bounds,
                        shape: Shape::Triangle(i, triangles.len()),
                    });
                    triangles.push(tri);
                }
            } else if e.kind == Kind::Prop
                && e.property("classname").is_none()
                && e.property("model").is_some()
            {
                if e.solid {
                    items.push(Item {
                        bounds: scene.bounds(e),
                        shape: Shape::Entity(i),
                    });
                }
            } else if e.solid || matches!(e.kind, Kind::Brush | Kind::Door | Kind::Prop) {
                movable.push(i);
            }
        }
        partition(&mut nodes, &mut items, 0);
        Self {
            nodes,
            items,
            triangles,
            movable,
            initial_count: scene.entities.len(),
        }
    }
    pub fn player(&self, scene: &Scene, b: Bounds, a: Option<usize>, other: Option<usize>) -> bool {
        self.overlap(scene, b, a, other, true).is_some()
    }
    pub fn body(&self, scene: &Scene, b: Bounds, a: Option<usize>, other: Option<usize>) -> bool {
        self.overlap(scene, b, a, other, false).is_some()
    }

    pub(super) fn player_obstacle(
        &self,
        scene: &Scene,
        b: Bounds,
        ignore: Option<usize>,
    ) -> Option<usize> {
        match self.overlap(scene, b, ignore, None, true)? {
            ContactTarget::Entity(id) => Some(id),
            ContactTarget::Hull => None,
        }
    }

    pub(super) fn supports(&self, scene: &Scene, id: usize, probe: Bounds) -> bool {
        scene.entities.get(id).is_some_and(|e| {
            e.solid && (e.kind == Kind::World || entity_intersects(scene, id, probe))
        })
    }

    /// Axis-aligned motion has an exact swept box. Search prefixes of that
    /// box, never just the destination, even for paper-thin world triangles.
    pub(super) fn sweep_axis(
        &self,
        scene: &Scene,
        bounds: Bounds,
        id: usize,
        axis: usize,
        delta: f32,
    ) -> (f32, Option<ContactTarget>) {
        let query = |distance: f32| {
            let mut swept = bounds;
            swept.min[axis] += distance.min(0.);
            swept.max[axis] += distance.max(0.);
            self.overlap(scene, swept, Some(id), None, false)
        };
        let Some(mut contact) = query(delta) else {
            return (delta, None);
        };
        let mut free = 0.;
        let mut blocked = delta;
        for _ in 0..16 {
            if (blocked - free).abs() <= 0.003 {
                break;
            }
            let mid = (free + blocked) * 0.5;
            if let Some(hit) = query(mid) {
                contact = hit;
                blocked = mid;
            } else {
                free = mid;
            }
        }
        (free, Some(contact))
    }
    /// World solids block sight, interaction and footsteps. Invisible
    /// player clips and liquids are deliberately excluded from this query.
    pub(crate) fn clear_path(
        &self,
        scene: &Scene,
        from: Vec3,
        to: Vec3,
        ignore: Option<usize>,
    ) -> bool {
        let delta = to - from;
        let len = delta.length();
        len < 1.
            || self
                .nearest(scene, from, delta / len, len - 0.5, ignore)
                .is_none()
    }
    pub(crate) fn ground(
        &self,
        scene: &Scene,
        pos: Vec3,
        drop: f32,
        ignore: Option<usize>,
    ) -> Option<f32> {
        let from = pos + Vec3::Z * 24.;
        self.nearest(scene, from, Vec3::NEG_Z, 24. + drop.max(1.), ignore)
            .map(|t| from.z - t)
    }
    fn nearest(
        &self,
        scene: &Scene,
        origin: Vec3,
        dir: Vec3,
        limit: f32,
        ignore: Option<usize>,
    ) -> Option<f32> {
        let include = |id| {
            Some(id) != ignore
                && scene.entities.get(id).is_some_and(|e: &crate::Entity| {
                    e.solid && !e.hidden && e.mesh.is_some() && e.kind != Kind::Trigger
                })
        };
        let mut best = limit;
        let mut i = 0;
        while let Some(node) = self.nodes.get(i) {
            if node.bounds.ray(origin, dir).is_none_or(|t| t >= best) {
                i = node.skip;
                continue;
            }
            for item in &self.items[node.begin..node.end] {
                if item.bounds.ray(origin, dir).is_none_or(|t| t >= best) {
                    continue;
                }
                let dist = match item.shape {
                    Shape::Hull(idx) => scene
                        .space
                        .hulls
                        .get(idx)
                        .filter(|h| h.kind == Volume::Solid)
                        .and_then(|h| h.ray_entry(origin, dir, best)),
                    Shape::Triangle(e, tri) if include(e) => {
                        ray_triangle(origin, dir, self.triangles[tri])
                    }
                    Shape::Entity(e) if include(e) => {
                        scene.trace_one(e, origin, dir, best).map(|h| h.distance)
                    }
                    _ => None,
                };
                if let Some(t) = dist {
                    best = best.min(t);
                }
            }
            i += 1;
        }
        for id in self
            .movable
            .iter()
            .copied()
            .chain(self.initial_count..scene.entities.len())
        {
            if include(id)
                && let Some(hit) = scene.trace_one(id, origin, dir, best)
            {
                best = hit.distance;
            }
        }
        (best < limit).then_some(best)
    }
    fn overlap(
        &self,
        scene: &Scene,
        b: Bounds,
        a: Option<usize>,
        other: Option<usize>,
        is_player: bool,
    ) -> Option<ContactTarget> {
        let include = |id: usize| {
            Some(id) != a
                && Some(id) != other
                && scene
                    .entities
                    .get(id)
                    .is_some_and(|e| e.solid && e.kind != Kind::Trigger)
        };
        let mut i = 0;
        while let Some(node) = self.nodes.get(i) {
            if !aabb_intersects(node.bounds, b) {
                i = node.skip;
                continue;
            }
            for item in &self.items[node.begin..node.end] {
                if !aabb_intersects(item.bounds, b) {
                    continue;
                }
                let hit = match item.shape {
                    Shape::Hull(idx) => scene.space.hulls.get(idx).is_some_and(|h| {
                        (is_player || h.kind != Volume::PlayerClip) && h.overlaps(b)
                    }),
                    Shape::Triangle(e, t) => {
                        let [v0, v1, v2] = self.triangles[t];
                        include(e) && aabb_triangle_intersects(b, v0, v1, v2)
                    }
                    Shape::Entity(e) => include(e) && entity_intersects(scene, e, b),
                };
                if hit {
                    return Some(match item.shape {
                        Shape::Hull(_) => ContactTarget::Hull,
                        Shape::Triangle(e, _) | Shape::Entity(e) => ContactTarget::Entity(e),
                    });
                }
            }
            i += 1;
        }
        self.movable
            .iter()
            .copied()
            .chain(self.initial_count..scene.entities.len())
            .find(|&id| include(id) && entity_intersects(scene, id, b))
            .map(ContactTarget::Entity)
    }
}

fn ray_triangle(origin: Vec3, dir: Vec3, [a, b, c]: [Vec3; 3]) -> Option<f32> {
    let e1 = b - a;
    let e2 = c - a;
    let p = dir.cross(e2);
    let det = e1.dot(p);
    if det.abs() < 1e-9 {
        return None;
    }
    let s = origin - a;
    let u = s.dot(p) / det;
    let q = s.cross(e1);
    let v = dir.dot(q) / det;
    let t = e2.dot(q) / det;
    (u >= 0. && v >= 0. && u + v <= 1. && t > 0.).then_some(t)
}

fn entity_intersects(scene: &Scene, id: usize, b: Bounds) -> bool {
    let e = &scene.entities[id];
    let Some(mesh_id) = e.mesh else {
        return false;
    };
    if !aabb_intersects(scene.bounds(e), b) {
        return false;
    }
    if mesh_id == 0 && e.angles.length_squared() < 1e-6 {
        return true;
    }
    let m = &scene.meshes[mesh_id];
    let tr = e.transform();
    m.indices.as_chunks::<3>().0.iter().any(|idx| {
        let [a, b1, c] = idx.map(|v| tr.transform_point3(m.vertices[v as usize].pos));
        aabb_triangle_intersects(b, a, b1, c)
    })
}
