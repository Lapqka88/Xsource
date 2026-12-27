//! Offline simplification with an attribute penalty. Drop degenerate triangles
//! before remapping and compact the vertex buffer after each reduction.
use meshopt::SimplifyOptions as Opt;
use xsource::{
    Mesh,
    wild::{Detail, Point},
};
pub fn surface(src: &Mesh, limit: usize, level: usize, out: &mut Detail) {
    let vs = &src.vertices;
    let positions = vs.iter().map(|v| v.pos.to_array()).collect::<Vec<_>>();
    let mut idx = src.indices.clone();
    if idx.len() > 3 * limit {
        let attrib = vs
            .iter()
            .flat_map(|v| [v.normal.x, v.normal.y, v.normal.z, v.uv.x, v.uv.y])
            .collect::<Vec<_>>();
        let w = [0.009, 0.009, 0.009, 0.045, 0.045];
        let lock = vec![false; vs.len()];
        idx = meshopt::simplify_with_attributes_and_locks_decoder(
            &idx,
            &positions,
            &attrib,
            &w,
            20,
            &lock,
            3 * limit,
            [0.024, 0.075, 0.17][level],
            Opt::Prune | Opt::Regularize,
            None,
        );
        if idx.len() > limit * 5 {
            let relaxed = meshopt::simplify_with_attributes_and_locks_decoder(
                &idx,
                &positions,
                &attrib,
                &w,
                20,
                &lock,
                3 * limit,
                0.35,
                Opt::Prune | Opt::Permissive | Opt::Regularize,
                None,
            );
            if relaxed.len() >= 12 {
                idx = relaxed;
            }
        }
        if idx.len() < 3 {
            idx = meshopt::simplify_decoder(
                &src.indices,
                &positions,
                3 * limit,
                0.4,
                Opt::Permissive,
                None,
            );
        }
        if idx.len() > limit * 9 {
            let short = meshopt::simplify_sloppy_decoder(&idx, &positions, 3 * limit, 0.16, None);
            if short.len() >= 12 {
                idx = short;
            }
        }
    }
    if idx.len() < 3 {
        return;
    }
    let mut ordered = meshopt::optimize_vertex_cache(&idx, vs.len());
    let vertices = meshopt::optimize_vertex_fetch(&mut ordered, vs);
    let offset = out.vertices.len() as u32;
    for v in vertices {
        out.vertices.push(Point {
            pos: v.pos,
            normal: v.normal,
            uv: v.uv,
            material: v.material,
        });
    }
    out.indices.extend(ordered.into_iter().map(|i| i + offset));
}
