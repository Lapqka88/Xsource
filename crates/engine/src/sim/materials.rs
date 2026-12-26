//! Art-directable contact coefficients, not measured engineering data.
//! Static definitions are shared. Object mass and velocity belong to the body.
use super::colliders;
use crate::{Entity, Scene, io::prop_f32};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PhysicalMaterial {
    pub key: &'static str,
    pub label: &'static str,
    pub density_kg_m3: f32,
    pub static_friction: f32,
    pub dynamic_friction: f32,
    pub restitution: f32,
}

const fn material(
    key: &'static str,
    label: &'static str,
    density_kg_m3: f32,
    static_friction: f32,
    dynamic_friction: f32,
    restitution: f32,
) -> PhysicalMaterial {
    PhysicalMaterial {
        key,
        label,
        density_kg_m3,
        static_friction,
        dynamic_friction,
        restitution,
    }
}

pub const MATERIALS: &[PhysicalMaterial] = &[
    material("wood", "Сухое дерево", 600., 0.55, 0.36, 0.35),
    material("wet_wood", "Мокрое дерево", 800., 0.38, 0.23, 0.22),
    material("plywood", "Фанера", 560., 0.5, 0.32, 0.32),
    material("steel", "Сталь", 7850., 0.5, 0.3, 0.24),
    material("aluminum", "Алюминий", 2700., 0.46, 0.32, 0.28),
    material("copper", "Медь", 8960., 0.48, 0.34, 0.18),
    material("concrete", "Бетон", 2350., 0.8, 0.58, 0.16),
    material("brick", "Кирпич", 1800., 0.72, 0.56, 0.18),
    material("glass", "Стекло", 2500., 0.4, 0.24, 0.43),
    material("rubber", "Резина", 1100., 1.05, 0.85, 0.75),
    material("plastic", "Пластик", 950., 0.42, 0.28, 0.48),
    material("paper", "Бумага", 800., 0.51, 0.41, 0.07),
    material("cardboard", "Картон", 200., 0.59, 0.43, 0.12),
    material("cotton", "Хлопок", 160., 0.72, 0.52, 0.05),
    material("wool", "Шерсть", 130., 0.8, 0.61, 0.04),
    material("leather", "Кожа", 860., 0.63, 0.47, 0.24),
    material("ceramic", "Керамика", 2400., 0.44, 0.31, 0.3),
    material("sand", "Песок", 1600., 0.76, 0.65, 0.03),
    material("granite", "Гранит", 2670., 0.70, 0.52, 0.16),
    material("limestone", "Известняк", 2280., 0.72, 0.56, 0.10),
    material("mud", "Грязь", 1700., 0.34, 0.21, 0.01),
    material("soil", "Грунт", 1450., 0.74, 0.57, 0.08),
    material("asphalt", "Асфальт", 2300., 0.9, 0.69, 0.12),
    material("water", "Вода", 1000., 0., 0., 0.),
    material("ice", "Лёд", 917., 0.07, 0.03, 0.28),
    material("snow", "Снег", 250., 0.31, 0.16, 0.04),
    material("oil", "Масло", 880., 0.03, 0.02, 0.),
    material("vegetation", "Растительность", 360., 0.7, 0.54, 0.09),
];

pub fn lookup(name: &str) -> Option<&'static PhysicalMaterial> {
    let name = name.trim();
    if name.len() > 64 {
        return None;
    }
    let lower = name.to_ascii_lowercase();
    let key = match lower.as_str() {
        "metal" | "metalpanel" | "metalgrate" | "metalvent" | "metal_box" | "metal_barrel"
        | "metalvehicle" | "solidmetal" | "metal_bouncy" | "metal_solid" => "steel",
        "wood_box" | "wood_crate" | "wood_furniture" | "wood_plank" | "wood_solid"
        | "wood_panel" | "wood_lowdensity" => "wood",
        "aluminium" => "aluminum",
        "rubbertire" => "rubber",
        "plastic_barrel" | "plastic_box" | "plastic_solid" => "plastic",
        "glassbottle" | "glassfloor" => "glass",
        "plaster" | "rock" | "boulder" => "concrete",
        "tile" | "porcelain" => "ceramic",
        "dirt" | "gravel" => "soil",
        "grass" | "foliage" => "vegetation",
        "cloth" | "carpet" => "cotton",
        other => other,
    };
    MATERIALS.iter().find(|m| m.key == key)
}

pub fn surface(entity: &Entity) -> Option<&'static PhysicalMaterial> {
    [
        "xsource_material",
        "surfaceprop",
        "xsource_surfaceprop",
        "xsource_vmt_surfaceprop",
    ]
    .into_iter()
    .find_map(|k| lookup(entity.property(k)?))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MassSource {
    Override,
    Phy,
    Density,
    Legacy,
}

#[derive(Clone, Copy, Debug)]
pub struct BodySettings {
    pub material: Option<&'static PhysicalMaterial>,
    pub mass_kg: f32,
    pub source: MassSource,
}

pub fn is_body(e: &Entity) -> bool {
    e.mesh.is_some()
        && e.property("classname").is_some_and(|class| {
            [
                "prop_physics",
                "prop_physics_multiplayer",
                "prop_physics_override",
            ]
            .iter()
            .any(|key| class.eq_ignore_ascii_case(key))
        })
}

impl BodySettings {
    pub fn from_entity(scene: &Scene, entity: usize) -> Option<Self> {
        let e = scene.entities.get(entity)?;
        if !is_body(e) {
            return None;
        }
        let shape = colliders::dynamic(scene, e)?;
        Self::from_shape(scene, e, &shape)
    }

    pub(super) fn from_shape(
        scene: &Scene,
        e: &Entity,
        shape: &colliders::Geometry,
    ) -> Option<Self> {
        let material = surface(e);
        let explicit = prop_f32(e, "massoverride", 0.);
        let phy = prop_f32(e, "xsource_phy_mass", 0.);
        let (mass, source) = if explicit > 0. {
            (explicit, MassSource::Override)
        } else if phy > 0. {
            (phy, MassSource::Phy)
        } else if let Some(m) = material {
            (
                shape.shape.mass_properties(m.density_kg_m3).mass(),
                MassSource::Density,
            )
        } else {
            // Keep the pickup threshold of projects without physical material data.
            (
                (scene.bounds(e).size().element_product() / 4096.).clamp(0.5, 250.),
                MassSource::Legacy,
            )
        };
        let scale = prop_f32(e, "massScale", 1.).clamp(0.05, 100.);
        let mass_kg = (mass * scale).clamp(0.05, 50000.);
        mass_kg.is_finite().then_some(Self {
            material,
            source,
            mass_kg,
        })
    }
}
