//! Procedural architecture meshes, scene surface raycasting, floor snapping and camera presets.
use std::f32::consts::PI;
use xsource::{Bounds, Entity, Kind, Mesh, Scene, Vec2, Vec3, Vertex};

#[derive(Clone, Copy, Debug)]
pub struct SurfaceHit {
    pub t: f32,
    pub point: Vec3,
    pub normal: Vec3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CameraPreset {
    Perspective,
    Top,
    Front,
    Side,
}

impl CameraPreset {
    pub const ALL: [(Self, &'static str); 4] = [
        (Self::Perspective, "Перспектива"),
        (Self::Top, "Сверху (+Z)"),
        (Self::Front, "Спереди (-X)"),
        (Self::Side, "Сбоку (+Y)"),
    ];
}

pub fn snap_value(value: f32, step: Option<f32>) -> f32 {
    match step {
        Some(s) if s > 0.0 => (value / s).round() * s,
        _ => value,
    }
}

pub fn snap_vec3(v: Vec3, step: f32) -> Vec3 {
    if step <= 0.0 || !step.is_finite() {
        return v;
    }
    Vec3::new(
        (v.x / step).round() * step,
        (v.y / step).round() * step,
        (v.z / step).round() * step,
    )
}

fn push_quad(mesh: &mut Mesh, p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3, normal: Vec3, mat: u32) {
    let n = normal.normalize_or_zero();
    if n.length_squared() < 0.5 {
        return;
    }
    let u_axis = if n.z.abs() > 0.9 {
        Vec3::X
    } else {
        Vec3::Z.cross(n).normalize_or_zero()
    };
    let v_axis = n.cross(u_axis).normalize_or_zero();
    let uv = |p: Vec3| Vec2::new(p.dot(u_axis) + 0.5, -p.dot(v_axis) + 0.5);

    let pts = if (p1 - p0).cross(p2 - p0).dot(n) >= 0.0 {
        [p0, p1, p2, p3]
    } else {
        [p0, p3, p2, p1]
    };
    let verts = pts.map(|p| Vertex::new(p, n, uv(p), mat));
    mesh.polygon(&verts);
}

fn push_tri(mesh: &mut Mesh, p0: Vec3, p1: Vec3, p2: Vec3, normal: Vec3, mat: u32) {
    let n = normal.normalize_or_zero();
    if n.length_squared() < 0.5 {
        return;
    }
    let u_axis = if n.z.abs() > 0.9 {
        Vec3::X
    } else {
        Vec3::Z.cross(n).normalize_or_zero()
    };
    let v_axis = n.cross(u_axis).normalize_or_zero();
    let uv = |p: Vec3| Vec2::new(p.dot(u_axis) + 0.5, -p.dot(v_axis) + 0.5);

    let pts = if (p1 - p0).cross(p2 - p0).dot(n) >= 0.0 {
        [p0, p1, p2]
    } else {
        [p0, p2, p1]
    };
    let verts = pts.map(|p| Vertex::new(p, n, uv(p), mat));
    mesh.polygon(&verts);
}

fn push_box(mesh: &mut Mesh, min: Vec3, max: Vec3, mat: u32) {
    if (max.x - min.x) <= 1e-5 || (max.y - min.y) <= 1e-5 || (max.z - min.z) <= 1e-5 {
        return;
    }
    let (x0, y0, z0) = (min.x, min.y, min.z);
    let (x1, y1, z1) = (max.x, max.y, max.z);
    // +X
    push_quad(
        mesh,
        Vec3::new(x1, y0, z0),
        Vec3::new(x1, y1, z0),
        Vec3::new(x1, y1, z1),
        Vec3::new(x1, y0, z1),
        Vec3::X,
        mat,
    );
    // -X
    push_quad(
        mesh,
        Vec3::new(x0, y1, z0),
        Vec3::new(x0, y0, z0),
        Vec3::new(x0, y0, z1),
        Vec3::new(x0, y1, z1),
        Vec3::NEG_X,
        mat,
    );
    // +Y
    push_quad(
        mesh,
        Vec3::new(x1, y1, z0),
        Vec3::new(x0, y1, z0),
        Vec3::new(x0, y1, z1),
        Vec3::new(x1, y1, z1),
        Vec3::Y,
        mat,
    );
    // -Y
    push_quad(
        mesh,
        Vec3::new(x0, y0, z0),
        Vec3::new(x1, y0, z0),
        Vec3::new(x1, y0, z1),
        Vec3::new(x0, y0, z1),
        Vec3::NEG_Y,
        mat,
    );
    // +Z
    push_quad(
        mesh,
        Vec3::new(x0, y0, z1),
        Vec3::new(x1, y0, z1),
        Vec3::new(x1, y1, z1),
        Vec3::new(x0, y1, z1),
        Vec3::Z,
        mat,
    );
    // -Z
    push_quad(
        mesh,
        Vec3::new(x0, y1, z0),
        Vec3::new(x1, y1, z0),
        Vec3::new(x1, y0, z0),
        Vec3::new(x0, y0, z0),
        Vec3::NEG_Z,
        mat,
    );
}

/// Builds a watertight procedural multi-step staircase in unit `[-0.5, 0.5]` space, ascending along `+X`.
pub fn build_stairs_mesh(steps: u32) -> Mesh {
    let steps = steps.clamp(2, 32);
    let mut mesh = Mesh::default();
    let dx = 1.0 / steps as f32;
    let dz = 1.0 / steps as f32;

    for i in 0..steps {
        let x0 = -0.5 + i as f32 * dx;
        let x1 = -0.5 + (i + 1) as f32 * dx;
        let z_prev = -0.5 + i as f32 * dz;
        let z_top = -0.5 + (i + 1) as f32 * dz;

        // Top tread (+Z)
        push_quad(
            &mut mesh,
            Vec3::new(x0, -0.5, z_top),
            Vec3::new(x1, -0.5, z_top),
            Vec3::new(x1, 0.5, z_top),
            Vec3::new(x0, 0.5, z_top),
            Vec3::Z,
            0,
        );
        // Front riser (-X)
        push_quad(
            &mut mesh,
            Vec3::new(x0, 0.5, z_prev),
            Vec3::new(x0, -0.5, z_prev),
            Vec3::new(x0, -0.5, z_top),
            Vec3::new(x0, 0.5, z_top),
            Vec3::NEG_X,
            0,
        );
        // Left side (+Y)
        push_quad(
            &mut mesh,
            Vec3::new(x1, 0.5, -0.5),
            Vec3::new(x0, 0.5, -0.5),
            Vec3::new(x0, 0.5, z_top),
            Vec3::new(x1, 0.5, z_top),
            Vec3::Y,
            0,
        );
        // Right side (-Y)
        push_quad(
            &mut mesh,
            Vec3::new(x0, -0.5, -0.5),
            Vec3::new(x1, -0.5, -0.5),
            Vec3::new(x1, -0.5, z_top),
            Vec3::new(x0, -0.5, z_top),
            Vec3::NEG_Y,
            0,
        );
    }
    // Back face (+X)
    push_quad(
        &mut mesh,
        Vec3::new(0.5, -0.5, -0.5),
        Vec3::new(0.5, 0.5, -0.5),
        Vec3::new(0.5, 0.5, 0.5),
        Vec3::new(0.5, -0.5, 0.5),
        Vec3::X,
        0,
    );
    // Bottom face (-Z)
    push_quad(
        &mut mesh,
        Vec3::new(-0.5, 0.5, -0.5),
        Vec3::new(0.5, 0.5, -0.5),
        Vec3::new(0.5, -0.5, -0.5),
        Vec3::new(-0.5, -0.5, -0.5),
        Vec3::NEG_Z,
        0,
    );
    mesh
}

/// Builds a watertight procedural ramp/wedge in unit `[-0.5, 0.5]` space, ascending along `+X`.
pub fn build_wedge_mesh() -> Mesh {
    let mut mesh = Mesh::default();
    let slope_n = Vec3::new(-1.0, 0.0, 1.0).normalize();

    // Sloped ramp top
    push_quad(
        &mut mesh,
        Vec3::new(-0.5, -0.5, -0.5),
        Vec3::new(0.5, -0.5, 0.5),
        Vec3::new(0.5, 0.5, 0.5),
        Vec3::new(-0.5, 0.5, -0.5),
        slope_n,
        0,
    );
    // Back face (+X)
    push_quad(
        &mut mesh,
        Vec3::new(0.5, -0.5, -0.5),
        Vec3::new(0.5, 0.5, -0.5),
        Vec3::new(0.5, 0.5, 0.5),
        Vec3::new(0.5, -0.5, 0.5),
        Vec3::X,
        0,
    );
    // Bottom face (-Z)
    push_quad(
        &mut mesh,
        Vec3::new(-0.5, 0.5, -0.5),
        Vec3::new(0.5, 0.5, -0.5),
        Vec3::new(0.5, -0.5, -0.5),
        Vec3::new(-0.5, -0.5, -0.5),
        Vec3::NEG_Z,
        0,
    );
    // Left triangle (+Y)
    push_tri(
        &mut mesh,
        Vec3::new(0.5, 0.5, -0.5),
        Vec3::new(-0.5, 0.5, -0.5),
        Vec3::new(0.5, 0.5, 0.5),
        Vec3::Y,
        0,
    );
    // Right triangle (-Y)
    push_tri(
        &mut mesh,
        Vec3::new(-0.5, -0.5, -0.5),
        Vec3::new(0.5, -0.5, -0.5),
        Vec3::new(0.5, -0.5, 0.5),
        Vec3::NEG_Y,
        0,
    );
    mesh
}

/// Builds a watertight procedural architectural archway in unit `[-0.5, 0.5]` space.
/// Opening passes along `X`, spans `Y`, and rises along `Z`.
pub fn build_arch_mesh(segments: u32, opening_width: f32, opening_height: f32) -> Mesh {
    let segs = segments.clamp(4, 24);
    let open_w = opening_width.clamp(0.25, 0.85);
    let radius = open_w * 0.5;
    let open_h = opening_height.clamp(radius + 0.1, 0.92);
    let z_spring = (-0.5 + open_h - radius).clamp(-0.4, 0.45 - radius);

    let mut mesh = Mesh::default();

    // Left and right solid pillars up to the arch spring line
    push_box(
        &mut mesh,
        Vec3::new(-0.5, -0.5, -0.5),
        Vec3::new(0.5, -radius, z_spring),
        0,
    );
    push_box(
        &mut mesh,
        Vec3::new(-0.5, radius, -0.5),
        Vec3::new(0.5, 0.5, z_spring),
        0,
    );

    // Semicircular arch spandrel segments from angle 0 (+Y) to PI (-Y)
    let outer_pt = |theta: f32| -> (f32, f32) {
        let c = theta.cos();
        let s = theta.sin();
        // Ray from (0, z_spring) toward outer frame y in [-0.5, 0.5], z <= 0.5
        let mut t = f32::MAX;
        if c > 1e-4 {
            t = t.min(0.5 / c);
        } else if c < -1e-4 {
            t = t.min(-0.5 / c);
        }
        if s > 1e-4 {
            t = t.min((0.5 - z_spring) / s);
        }
        let oy = (c * t).clamp(-0.5, 0.5);
        let oz = (z_spring + s * t).clamp(z_spring, 0.5);
        (oy, oz)
    };

    for i in 0..segs {
        let a0 = PI * (i as f32) / (segs as f32);
        let a1 = PI * ((i + 1) as f32) / (segs as f32);

        let iy0 = radius * a0.cos();
        let iz0 = z_spring + radius * a0.sin();
        let iy1 = radius * a1.cos();
        let iz1 = z_spring + radius * a1.sin();

        let (oy0, oz0) = outer_pt(a0);
        let (oy1, oz1) = outer_pt(a1);

        // Front face (+X)
        push_quad(
            &mut mesh,
            Vec3::new(0.5, iy0, iz0),
            Vec3::new(0.5, oy0, oz0),
            Vec3::new(0.5, oy1, oz1),
            Vec3::new(0.5, iy1, iz1),
            Vec3::X,
            0,
        );
        // Back face (-X)
        push_quad(
            &mut mesh,
            Vec3::new(-0.5, iy1, iz1),
            Vec3::new(-0.5, oy1, oz1),
            Vec3::new(-0.5, oy0, oz0),
            Vec3::new(-0.5, iy0, iz0),
            Vec3::NEG_X,
            0,
        );
        // Inner arch soffit (facing inward toward arch center)
        let mid_a = 0.5 * (a0 + a1);
        let soffit_n = Vec3::new(0.0, -mid_a.cos(), -mid_a.sin()).normalize();
        push_quad(
            &mut mesh,
            Vec3::new(-0.5, iy0, iz0),
            Vec3::new(0.5, iy0, iz0),
            Vec3::new(0.5, iy1, iz1),
            Vec3::new(-0.5, iy1, iz1),
            soffit_n,
            0,
        );
        // Outer perimeter segment (top / sides of the spandrel)
        let edge = Vec3::new(0.0, oy1 - oy0, oz1 - oz0);
        let out_n = Vec3::X.cross(edge).normalize_or_zero();
        if edge.length() > 1e-4 && out_n.length_squared() > 0.5 {
            push_quad(
                &mut mesh,
                Vec3::new(-0.5, oy0, oz0),
                Vec3::new(-0.5, oy1, oz1),
                Vec3::new(0.5, oy1, oz1),
                Vec3::new(0.5, oy0, oz0),
                out_n,
                0,
            );
        }
    }

    // Ensure top cap if outer_pt hit corners cleanly — check corner gaps at (+0.5, 0.5) and (-0.5, 0.5)
    // Add a thin lintel cap if the arch apex is below 0.5 (already covered by outer_pt),
    // and ensure outer bounds cover exact [-0.5, 0.5] cube.
    mesh
}

/// Raycasts against visible mesh entities in `scene`, skipping any index in `exclude`.
pub fn raycast_scene_excluding(
    scene: &Scene,
    origin: Vec3,
    dir: Vec3,
    exclude: &[usize],
    solid_only: bool,
) -> Option<SurfaceHit> {
    let dir = dir.try_normalize()?;
    let mut best_t = f32::MAX;
    let mut best: Option<SurfaceHit> = None;

    for (id, e) in scene.entities.iter().enumerate() {
        if e.hidden || exclude.contains(&id) {
            continue;
        }
        if solid_only && !e.solid {
            continue;
        }
        let Some(mesh_id) = e.mesh else {
            continue;
        };
        let Some(m) = scene.meshes.get(mesh_id) else {
            continue;
        };
        let Some(bt) = scene.bounds(e).ray(origin, dir) else {
            continue;
        };
        if bt >= best_t {
            continue;
        }
        let xform = e.transform();
        let inv = xform.inverse();
        let p = inv.transform_point3(origin);
        let d = inv.transform_vector3(dir);

        for tri in m.indices.as_chunks::<3>().0 {
            let a = m.vertices[tri[0] as usize].pos;
            let b_pt = m.vertices[tri[1] as usize].pos;
            let c_pt = m.vertices[tri[2] as usize].pos;
            let ab = b_pt - a;
            let ac = c_pt - a;
            let v = d.cross(ac);
            let det = ab.dot(v);
            if det.abs() < 1e-10 {
                continue;
            }
            let u = (p - a).dot(v) / det;
            if !(0.0..=1.0).contains(&u) {
                continue;
            }
            let q = (p - a).cross(ab);
            let w = d.dot(q) / det;
            let r = ac.dot(q) / det;
            if w >= 0.0 && w + u <= 1.0 && r > 0.001 && r < best_t {
                let local_n = ab.cross(ac).normalize_or_zero();
                let mut world_n = inv
                    .transpose()
                    .transform_vector3(local_n)
                    .normalize_or_zero();
                if world_n.dot(dir) > 0.0 {
                    world_n = -world_n;
                }
                best_t = r;
                best = Some(SurfaceHit {
                    t: r,
                    point: origin + dir * r,
                    normal: if world_n.length_squared() > 0.5 {
                        world_n
                    } else {
                        Vec3::Z
                    },
                });
            }
        }
    }
    best
}

/// Computes a clean spawn position in front of the editor camera:
/// tries raycasting onto a surface in front of the camera (up to 640 units),
/// otherwise drops down onto a floor below the nominal 220-unit point, then snaps XY (and Z if airborne) to grid.
pub fn compute_spawn_position(
    scene: &Scene,
    half_height: f32,
    feet_origin: bool,
    snap_step: Option<f32>,
) -> Vec3 {
    let cam = scene.camera;
    let fwd = cam.forward();

    let mut pos = if let Some(hit) = raycast_scene_excluding(scene, cam.pos, fwd, &[], true)
        && hit.t <= 640.0
    {
        if feet_origin {
            hit.point + Vec3::Z * 1.0
        } else {
            hit.point + hit.normal * half_height
        }
    } else {
        let base = cam.pos + fwd * 220.0;
        if let Some(floor) =
            raycast_scene_excluding(scene, base + Vec3::Z * 32.0, Vec3::NEG_Z, &[], true)
            && floor.t <= 512.0
        {
            let z = if feet_origin {
                floor.point.z + 1.0
            } else {
                floor.point.z + half_height
            };
            Vec3::new(base.x, base.y, z)
        } else {
            base
        }
    };

    if let Some(step) = snap_step
        && step > 0.0
    {
        pos.x = snap_value(pos.x, Some(step));
        pos.y = snap_value(pos.y, Some(step));
        if !feet_origin && half_height < 1.0 {
            pos.z = snap_value(pos.z, Some(step));
        }
    }
    pos
}

/// Returns whether an entity uses its feet/bottom as origin (spawns, NPCs, ground items).
pub fn is_feet_origin_entity(e: &Entity) -> bool {
    if e.kind == Kind::Spawn {
        return true;
    }
    if let Some(cls) = e.property("classname") {
        let l = cls.to_ascii_lowercase();
        return l.starts_with("npc_")
            || l.starts_with("info_player_")
            || l.starts_with("info_node")
            || l.starts_with("item_")
            || l.starts_with("weapon_");
    }
    false
}

/// Drops all specified entities vertically down onto solid scene geometry below them.
/// Returns the number of entities whose Z coordinate changed.
pub fn drop_entities_to_floor(scene: &mut Scene, indices: &[usize]) -> usize {
    let valid: Vec<usize> = indices
        .iter()
        .copied()
        .filter(|&i| i < scene.entities.len())
        .collect();
    let mut moved = 0usize;

    for &idx in &valid {
        let e = &scene.entities[idx];
        let b = scene.bounds(e);
        let xy_center = Vec3::new(b.center().x, b.center().y, b.max.z.max(e.pos.z) + 4.0);
        let hit = raycast_scene_excluding(scene, xy_center, Vec3::NEG_Z, &valid, true);
        if let Some(h) = hit {
            let new_z = if e.mesh.is_some() {
                let offset_to_bottom = e.pos.z - b.min.z;
                h.point.z + offset_to_bottom
            } else if is_feet_origin_entity(e) {
                h.point.z + 1.0
            } else {
                h.point.z + 8.0
            };
            if (scene.entities[idx].pos.z - new_z).abs() > 1e-3 {
                scene.entities[idx].pos.z = new_z;
                moved += 1;
            }
        }
    }
    moved
}

/// Computes combined world-space bounds for a set of entities, falling back to scene bounds.
pub fn selection_bounds(scene: &Scene, selection: &[usize]) -> Bounds {
    let mut out = Bounds::default();
    let mut any = false;
    for &idx in selection {
        if let Some(e) = scene.entities.get(idx) {
            let b = scene.bounds(e);
            out.include(b.min);
            out.include(b.max);
            any = true;
        }
    }
    if !any {
        for e in &scene.entities {
            if !e.hidden {
                let b = scene.bounds(e);
                out.include(b.min);
                out.include(b.max);
                any = true;
            }
        }
    }
    if !any {
        Bounds {
            min: Vec3::splat(-128.0),
            max: Vec3::splat(128.0),
        }
    } else {
        out
    }
}

/// Positions the editor camera according to a standard viewport preset around current selection or scene.
pub fn apply_camera_preset(scene: &mut Scene, selection: &[usize], preset: CameraPreset) {
    let b = selection_bounds(scene, selection);
    let center = b.center();
    let dist = (b.size().length() * 0.95).clamp(220.0, 2400.0);
    match preset {
        CameraPreset::Perspective => {
            scene.camera.pos = center + Vec3::new(-dist * 0.72, -dist * 0.58, dist * 0.48);
            scene.camera.look_at(center);
        }
        CameraPreset::Top => {
            scene.camera.pos = center + Vec3::Z * dist;
            scene.camera.yaw = 0.0;
            scene.camera.pitch = 89.0;
        }
        CameraPreset::Front => {
            scene.camera.pos = center + Vec3::X * dist;
            scene.camera.yaw = 180.0;
            scene.camera.pitch = 0.0;
        }
        CameraPreset::Side => {
            scene.camera.pos = center - Vec3::Y * dist;
            scene.camera.yaw = 90.0;
            scene.camera.pitch = 0.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn assert_valid_procedural_mesh(mesh: &Mesh, min_tris: usize) {
        assert!(
            mesh.indices.len() >= min_tris * 3,
            "expected at least {min_tris} tris, got {}",
            mesh.indices.len() / 3
        );
        assert_eq!(mesh.indices.len() % 3, 0);
        assert!(mesh.bounds.min.is_finite() && mesh.bounds.max.is_finite());
        assert!(mesh.bounds.min.cmple(mesh.bounds.max).all());
        for v in &mesh.vertices {
            assert!(v.pos.is_finite());
            assert!(v.normal.is_finite());
            assert!((v.normal.length() - 1.0).abs() < 1e-3);
            assert!(v.lm.x < 0.0 && v.lm.y < 0.0);
        }
        let mut scene = Scene::empty_level();
        let id = scene.meshes.len();
        scene.meshes.push(Arc::new(mesh.clone()));
        let mut e = Entity::block("Proc", Vec3::new(0.0, 0.0, 64.0), Vec3::splat(96.0), 0);
        e.mesh = Some(id);
        scene.entities.push(e);
        scene.validate().expect("procedural mesh must validate");
    }

    #[test]
    fn stairs_mesh_is_valid_and_multi_step() {
        let m = build_stairs_mesh(8);
        assert_valid_procedural_mesh(&m, 8 * 8);
        assert!((m.bounds.min - Vec3::splat(-0.5)).length() < 1e-4);
        assert!((m.bounds.max - Vec3::splat(0.5)).length() < 1e-4);
    }

    #[test]
    fn wedge_mesh_is_valid() {
        let m = build_wedge_mesh();
        assert_valid_procedural_mesh(&m, 8);
        assert!((m.bounds.min - Vec3::splat(-0.5)).length() < 1e-4);
        assert!((m.bounds.max - Vec3::splat(0.5)).length() < 1e-4);
    }

    #[test]
    fn arch_mesh_is_valid() {
        let m = build_arch_mesh(10, 0.55, 0.72);
        assert_valid_procedural_mesh(&m, 40);
        assert!((m.bounds.min - Vec3::splat(-0.5)).length() < 1e-4);
        assert!((m.bounds.max - Vec3::splat(0.5)).length() < 1e-4);
    }

    #[test]
    fn drop_to_floor_places_block_flush_on_ground() {
        let mut scene = Scene::empty_level();
        // Floor top in empty_level is at z = 0.0 (center -8, height 16)
        let cube = Entity::block(
            "Floating",
            Vec3::new(64.0, 0.0, 180.0),
            Vec3::splat(64.0),
            0,
        );
        scene.entities.push(cube);
        let idx = scene.entities.len() - 1;

        let moved = drop_entities_to_floor(&mut scene, &[idx]);
        assert_eq!(moved, 1);
        assert!((scene.entities[idx].pos.z - 32.0).abs() < 1e-2);
        assert!(scene.bounds(&scene.entities[idx]).min.z.abs() < 1e-2);
    }

    #[test]
    fn snap_vec3_rounds_to_grid() {
        assert_eq!(
            snap_vec3(Vec3::new(15.2, -9.0, 33.4), 16.0),
            Vec3::new(16.0, -16.0, 32.0)
        );
    }

    #[test]
    fn camera_presets_produce_finite_camera() {
        let mut scene = Scene::empty_level();
        for (preset, _) in CameraPreset::ALL {
            apply_camera_preset(&mut scene, &[0], preset);
            assert!(scene.camera.pos.is_finite());
            assert!(scene.camera.yaw.is_finite());
            assert!(scene.camera.pitch.abs() < 90.0);
        }
    }
}
