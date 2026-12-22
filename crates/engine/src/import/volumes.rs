use crate::{AmbientProbe, Bounds, Hull, MapSpace, Vec3, Volume};
use anyhow::{Context, Result, ensure};
use vformats::{
    Limits,
    bsp::{BrushSide, Bsp, ColorRgbExp, Plane, contents_flags as flags},
};

fn convex_volume(sides: &[BrushSide], planes: &[Plane], kind: Volume) -> Option<Hull> {
    // Brush sides use zero for a regular face even in maps containing
    // displacement terrain. This differs from the face lump's -1 sentinel.
    if !(4..=256).contains(&sides.len()) || sides.iter().any(|s| s.displacement > 0) {
        return None;
    }
    let mut min = Vec3::splat(f32::NEG_INFINITY);
    let mut max = Vec3::splat(f32::INFINITY);
    let mut extra = Vec::new();
    for side in sides {
        let plane = planes.get(side.plane as usize)?;
        let n = Vec3::from_array(plane.normal);
        if !plane.dist.is_finite() || !(0.9..=1.1).contains(&n.length_squared()) {
            return None;
        }
        let axis = n.abs().max_position();
        if n[axis].abs() == 1. && n.length_squared() == 1. {
            if n[axis] > 0. {
                max[axis] = max[axis].min(plane.dist);
            } else {
                min[axis] = min[axis].max(-plane.dist);
            }
        } else {
            extra.push(n.extend(plane.dist));
        }
    }
    if !min.cmplt(max).all()
        || min.abs().max_element() > 131072.
        || max.abs().max_element() > 131072.
    {
        return None;
    }
    Some(Hull {
        kind,
        bounds: Bounds { min, max },
        planes: extra,
    })
}

fn ambient(s: ColorRgbExp) -> Vec3 {
    let rgb = Vec3::new(f32::from(s.r), f32::from(s.g), f32::from(s.b))
        * (2f32.powi(i32::from(s.exponent).clamp(-32, 32)) * 4.);
    rgb / (1. + rgb.max_element() * 0.25)
}

pub(super) fn load(
    bsp: &Bsp<'_>,
    root: i32,
    planes: &[Plane],
    limits: &Limits,
    hdr: bool,
) -> Result<MapSpace> {
    let mut space = MapSpace::default();
    let nodes = bsp.nodes(limits)?;
    let leafs = bsp.leafs(limits)?;
    let brushes = bsp.brushes(limits)?;
    let sides = bsp.brush_sides(limits)?;
    let indices = bsp.leaf_brushes(limits)?;
    let probes = if hdr {
        bsp.leaf_ambient_lighting_hdr(limits)
    } else {
        bsp.leaf_ambient_lighting(limits)
    }
    .unwrap_or_default();
    let offsets = if hdr {
        bsp.leaf_ambient_indices_hdr(limits)
    } else {
        bsp.leaf_ambient_indices(limits)
    }
    .unwrap_or_default();
    // Only traverse the world root. Door and trigger submodels have
    // different roots and must not be baked into static collision.
    let mut stack = vec![root];
    let mut seen_nodes = vec![false; nodes.len()];
    let mut seen_leafs = vec![false; leafs.len()];
    let mut seen_brushes = vec![false; brushes.len()];
    let mut references = 0usize;
    while let Some(next) = stack.pop() {
        if next >= 0 {
            let i = next as usize;
            let node = nodes.get(i).context("Неверный узел BSP")?;
            if std::mem::replace(&mut seen_nodes[i], true) {
                continue;
            }
            stack.extend(node.children);
            continue;
        }
        let index = (!next) as usize;
        let leaf = leafs.get(index).context("Неверный лист BSP")?;
        if std::mem::replace(&mut seen_leafs[index], true) {
            continue;
        }
        let start = leaf.first_leaf_brush as usize;
        let count = leaf.leaf_brush_count as usize;
        references += count;
        ensure!(references <= 4_000_000, "Слишком много связей листов BSP");
        for &id in indices
            .get(start..start + count)
            .context("Ссылка на браш вне массива")?
        {
            let i = id as usize;
            let brush = brushes.get(i).context("Нет такого браша")?;
            if std::mem::replace(&mut seen_brushes[i], true) {
                continue;
            }
            let kind = if brush.contents & (flags::SOLID | flags::WINDOW | flags::GRATE) != 0 {
                Volume::Solid
            } else if brush.contents & flags::PLAYERCLIP != 0 {
                Volume::PlayerClip
            } else if brush.contents & flags::SLIME != 0 {
                Volume::Slime
            } else if brush.contents & flags::WATER != 0 {
                Volume::Water
            } else {
                continue;
            };
            let start = usize::try_from(brush.first_side)?;
            let count = usize::try_from(brush.side_count)?;
            if let Some(part) = sides.get(start..start + count)
                && let Some(hull) = convex_volume(part, planes, kind)
            {
                space.hulls.push(hull);
            }
        }
        if leaf.contents & flags::SOLID != 0 {
            continue;
        }
        let min = Vec3::from_array(leaf.mins.map(f32::from));
        let max = Vec3::from_array(leaf.maxs.map(f32::from));
        if let Some(offset) = offsets.get(index) {
            let start = offset.first_sample as usize;
            let count = offset.sample_count as usize;
            if let Some(values) = probes.get(start..start + count) {
                ensure!(
                    space.probes.len() + count <= 262144,
                    "Слишком много проб освещения"
                );
                for sample in values {
                    let pos = Vec3::from_array(sample.position.map(f32::from)) / 255.;
                    space.probes.push(AmbientProbe {
                        position: min + (max - min) * pos,
                        irradiance: sample.cube.map(ambient),
                    });
                }
            }
        } else if let Some(colors) = leaf.ambient
            && space.probes.len() < 262144
        {
            space.probes.push(AmbientProbe {
                position: (min + max) * 0.5,
                irradiance: colors.map(ambient),
            });
        }
    }
    space.validate()?;
    Ok(space)
}
