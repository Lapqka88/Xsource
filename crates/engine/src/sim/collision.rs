use super::{aabb_intersects, aabb_triangle_intersects};
use crate::{Bounds, Kind, Scene, Vec3, Volume};

#[derive(Clone, Copy, Debug)]
enum Shape {
    Hull(usize),
    Triangle(usize, usize),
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
#[derive(Debug)]
pub(super) struct CollisionIndex {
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
        self.overlap(scene, b, a, other, true)
    }
    pub fn body(&self, scene: &Scene, b: Bounds, a: Option<usize>, other: Option<usize>) -> bool {
        self.overlap(scene, b, a, other, false)
    }
    fn overlap(
        &self,
        scene: &Scene,
        b: Bounds,
        a: Option<usize>,
        other: Option<usize>,
        is_player: bool,
    ) -> bool {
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
                    return true;
                }
            }
            i += 1;
        }
        self.movable
            .iter()
            .copied()
            .chain(self.initial_count..scene.entities.len())
            .any(|id| include(id) && entity_intersects(scene, id, b))
    }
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
