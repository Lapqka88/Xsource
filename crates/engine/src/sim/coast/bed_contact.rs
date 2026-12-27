//! Specialise only convex hull against a moving bed. Rapier still solves the
//! contacts, other pairs and continuous sweeps. Treat the bed as a solid
//! half-space under each sample, including when sand rises past a thin shell.
use crate::Vec3;
use rapier3d::{
    geometry::{ContactData, ContactManifold, ContactManifoldData},
    parry::{
        math::Pose,
        query::{
            self, DefaultQueryDispatcher as DefaultQueries, PersistentQueryDispatcher,
            QueryDispatcher, Unsupported, details::NormalConstraints,
        },
        shape::{ConvexPolyhedron, HeightField, PackedFeatureId as Feature, Shape},
    },
};

#[derive(Clone, Copy)]
pub(in crate::sim) struct BedQueries;

impl query::WorkspaceData for BedQueries {
    fn as_typed_workspace_data(&self) -> query::TypedWorkspaceData<'_> {
        query::TypedWorkspaceData::Custom
    }

    fn clone_dyn(&self) -> Box<dyn query::WorkspaceData> {
        Box::new(*self)
    }
}

struct Candidate {
    p: Vec3,
    local: Vec3,
    n: Vec3,
    gap: f32,
    id: Feature,
    cell: Feature,
}

fn contacts(
    transform: Pose,
    bed: &HeightField,
    hull: &ConvexPolyhedron,
    margin: f32,
    flipped: bool,
    out: &mut Vec<ContactManifold>,
) {
    let a = bed.scale();
    let inv_x = bed.cell_width().recip();
    let inv_z = bed.cell_height().recip();
    let y_max = bed.root_aabb().maxs.y + margin;
    let heights = bed.heights();
    let mut sectors: [Option<Candidate>; 8] = Default::default();
    let mut sample = |local: Vec3, id: Feature| {
        let p = transform * local;
        if p.y > y_max {
            return;
        }
        let x = (p.x + a.x * 0.5) * inv_x;
        let z = (p.z + a.z * 0.5) * inv_z;
        if x < 0. || x >= bed.ncols() as f32 || z < 0. || z >= bed.nrows() as f32 {
            return;
        }
        let (i, j) = (z as usize, x as usize);
        if bed
            .cell_status(i, j)
            .contains(rapier3d::parry::shape::HeightFieldCellStatus::CELL_REMOVED)
        {
            return;
        }
        let (u, v) = (x - j as f32, z - i as f32);
        let (h00, h01, h10, h11) = (
            heights[(i, j)],
            heights[(i, j + 1)],
            heights[(i + 1, j)],
            heights[(i + 1, j + 1)],
        );
        let lerp = |p: f32, q: f32, t: f32| p + (q - p) * t;
        let height = lerp(lerp(h00, h01, u), lerp(h10, h11, u), v) * a.y;
        let dh = p.y - height;
        if dh > margin * 2. {
            return;
        }
        let dx = lerp(h01 - h00, h11 - h10, v) * a.y * inv_x;
        let dz = lerp(h10 - h00, h11 - h01, u) * a.y * inv_z;
        let n = Vec3::new(-dx, 1., -dz).normalize();
        let gap = dh * n.y;
        if gap > margin {
            return;
        }
        let d = p - transform.translation;
        let k = usize::from(d.x < 0.)
            + 2 * usize::from(d.z < 0.)
            + 4 * usize::from(d.x.abs() > d.z.abs());
        if sectors[k].as_ref().is_none_or(|old| gap < old.gap) {
            let cell = Feature::face((i * bed.ncols() + j) as u32);
            sectors[k] = Some(Candidate {
                p,
                local,
                n,
                gap,
                id,
                cell,
            });
        }
    };
    let vertices = hull.points();
    for (i, &p) in vertices.iter().enumerate() {
        sample(p, Feature::vertex(i as u32));
    }
    // Probe broad faces and long edges too, so a narrow ridge can lift a
    // slab even if all its corners are in a hollow.
    if hull
        .points()
        .first()
        .is_some_and(|p| p.length_squared() > 0.012)
    {
        for (i, edge) in hull.edges().iter().enumerate() {
            let [p, q] = edge.vertices.map(|k| vertices[k as usize]);
            if p.distance_squared(q) > 0.0064 {
                sample((p + q) * 0.5, Feature::edge(i as u32));
            }
        }
        let up = transform.rotation.inverse() * Vec3::Y;
        for (i, f) in hull.faces().iter().enumerate() {
            if f.normal.dot(up) > -0.18 {
                continue;
            }
            let start = f.first_vertex_or_edge as usize;
            let ids = &hull.vertices_adj_to_face()[start..start + f.num_vertices_or_edges as usize];
            let mut center = Vec3::ZERO;
            for &k in ids {
                center += vertices[k as usize];
            }
            sample(center / (ids.len() as f32), Feature::face(i as u32));
        }
    }
    let mut count = 0;
    for c in sectors.into_iter().flatten() {
        let n2 = transform.rotation.inverse() * (-c.n);
        let (n1, n2) = if flipped { (n2, c.n) } else { (c.n, n2) };
        let mut point = query::TrackedContact::flipped(
            c.p - c.n * c.gap,
            c.local,
            c.cell,
            c.id,
            c.gap,
            flipped,
        );
        if count == out.len() {
            out.push(ContactManifold::new());
        }
        let m = &mut out[count];
        if let Some(old) = m.points.first()
            && m.local_n1.dot(n1) > 0.96
            && old.fid1 == point.fid1
            && old.fid2 == point.fid2
        {
            point.data = old.data;
        }
        m.local_n1 = n1;
        m.local_n2 = n2;
        m.points.clear();
        m.points.push(point);
        count += 1;
    }
    out.truncate(count);
}

impl PersistentQueryDispatcher<ContactManifoldData, ContactData> for BedQueries {
    fn contact_manifolds(
        &self,
        p: &Pose,
        a: &dyn Shape,
        b: &dyn Shape,
        d: f32,
        m: &mut Vec<ContactManifold>,
        workspace: &mut Option<query::ContactManifoldsWorkspace>,
    ) -> Result<(), Unsupported> {
        if let (Some(bed), Some(rock)) = (a.as_heightfield(), b.as_convex_polyhedron()) {
            contacts(*p, bed, rock, d, false, m);
        } else if let (Some(bed), Some(rock)) = (b.as_heightfield(), a.as_convex_polyhedron()) {
            contacts(p.inverse(), bed, rock, d, true, m);
        } else {
            return DefaultQueries.contact_manifolds(p, a, b, d, m, workspace);
        }
        // A persistent workspace marks composite pairs for Rapier's solver
        // graph. Our contact count can change at each update of the bed.
        workspace.get_or_insert_with(|| BedQueries.into());
        Ok(())
    }

    fn contact_manifold_convex_convex(
        &self,
        p: &Pose,
        a: &dyn Shape,
        b: &dyn Shape,
        n1: Option<&dyn NormalConstraints>,
        n2: Option<&dyn NormalConstraints>,
        d: f32,
        m: &mut ContactManifold,
    ) -> Result<(), Unsupported> {
        DefaultQueries.contact_manifold_convex_convex(p, a, b, n1, n2, d, m)
    }
}

impl QueryDispatcher for BedQueries {
    fn intersection_test(
        &self,
        p: &Pose,
        a: &dyn Shape,
        b: &dyn Shape,
    ) -> Result<query::ShapeIntersection, Unsupported> {
        DefaultQueries.intersection_test(p, a, b)
    }
    fn distance(
        &self,
        p: &Pose,
        a: &dyn Shape,
        b: &dyn Shape,
    ) -> Result<query::ShapeDistance, Unsupported> {
        DefaultQueries.distance(p, a, b)
    }
    fn contact(
        &self,
        p: &Pose,
        a: &dyn Shape,
        b: &dyn Shape,
        d: f32,
    ) -> Result<Option<query::Contact>, Unsupported> {
        DefaultQueries.contact(p, a, b, d)
    }
    fn closest_points(
        &self,
        p: &Pose,
        a: &dyn Shape,
        b: &dyn Shape,
        d: f32,
    ) -> Result<query::ClosestPoints, Unsupported> {
        DefaultQueries.closest_points(p, a, b, d)
    }
    fn cast_shapes(
        &self,
        p: &Pose,
        v: Vec3,
        a: &dyn Shape,
        b: &dyn Shape,
        o: query::ShapeCastOptions,
    ) -> Result<Option<query::ShapeCastHit>, Unsupported> {
        DefaultQueries.cast_shapes(p, v, a, b, o)
    }
    fn cast_shapes_nonlinear(
        &self,
        p: &query::NonlinearRigidMotion,
        a: &dyn Shape,
        q: &query::NonlinearRigidMotion,
        b: &dyn Shape,
        start: f32,
        end: f32,
        stop: bool,
    ) -> Result<Option<query::ShapeCastHit>, Unsupported> {
        DefaultQueries.cast_shapes_nonlinear(p, a, q, b, start, end, stop)
    }
}
