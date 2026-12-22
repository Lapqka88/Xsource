//! Map-space convex collision and ambient lighting independent of render meshes.
use crate::{Bounds, Vec3, Vec4};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Volume {
    Solid,
    PlayerClip,
    Water,
    Slime,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Hull {
    pub bounds: Bounds,
    /// Interior is dot(point, plane.xyz) <= plane.w. Six axis planes
    /// are represented by bounds. Other planes include authored bevels.
    pub planes: Vec<Vec4>,
    pub kind: Volume,
}
impl Hull {
    pub fn overlaps(&self, bounds: Bounds) -> bool {
        if !self.bounds.min.cmplt(bounds.max).all() || !self.bounds.max.cmpgt(bounds.min).all() {
            return false;
        }
        let center = bounds.center();
        let half = bounds.size() * 0.5;
        self.planes.iter().all(|p| {
            let n = p.truncate();
            n.dot(center) - n.abs().dot(half) < p.w - 0.001
        })
    }
    pub fn contains(&self, point: Vec3) -> bool {
        self.bounds.min.cmple(point).all()
            && self.bounds.max.cmpge(point).all()
            && self.planes.iter().all(|p| p.truncate().dot(point) <= p.w)
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct AmbientProbe {
    pub position: Vec3,
    pub irradiance: [Vec3; 6],
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct MapSpace {
    pub hulls: Vec<Hull>,
    pub probes: Vec<AmbientProbe>,
}
impl MapSpace {
    pub fn is_empty(&self) -> bool {
        self.hulls.is_empty() && self.probes.is_empty()
    }
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.hulls.len() <= 65536 && self.probes.len() <= 262144,
            "Слишком много объёмов или световых проб"
        );
        for hull in &self.hulls {
            let b = hull.bounds;
            ensure!(
                b.min.is_finite()
                    && b.max.is_finite()
                    && b.min.cmplt(b.max).all()
                    && b.min.abs().max_element() <= 131072.
                    && b.max.abs().max_element() <= 131072.
                    && hull.planes.len() <= 256
                    && hull
                        .planes
                        .iter()
                        .all(|p| p.is_finite()
                            && (0.9..=1.1).contains(&p.truncate().length_squared())),
                "Повреждён выпуклый объём"
            );
        }
        ensure!(
            self.probes.iter().all(|p| p.position.is_finite()
                && p.irradiance
                    .iter()
                    .all(|rgb| rgb.is_finite() && rgb.min_element() >= 0.)),
            "Повреждены световые пробы"
        );
        Ok(())
    }
}
