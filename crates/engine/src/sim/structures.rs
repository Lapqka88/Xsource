//! Support graph for tagged, initially fixed props. All fragments exist in
//! the rigid world before an impact. Releasing a joint never spawns mass.
mod heat;
mod wall;
use super::{PropBody, Simulation, units::to_meters};
use crate::{
    Scene, Vec3,
    io::{prop_bool, prop_f32, prop_flags},
};
use rapier3d::prelude::RigidBodyType;
use std::collections::{BTreeMap, BTreeSet};
pub use wall::place_barricade;

#[derive(Clone, Debug)]
struct Member {
    prop: usize,
    anchor: bool,
    links: Vec<usize>,
    strength: f32,
    free: bool,
    tint: Vec3,
    heat: f32,
    wood: bool,
    fuel: f32,
    wet: f32,
    immersed: bool,
    size: Vec3,
    pos: Vec3,
}

#[derive(Clone, Debug, Default)]
pub struct Structures {
    members: BTreeMap<usize, Member>,
    pub released: usize,
    pub water_entries: usize,
    pub collision_breaks: usize,
}

impl Structures {
    pub fn total(&self) -> usize {
        self.members.len()
    }
    pub fn is_member(&self, id: usize) -> bool {
        self.members.contains_key(&id)
    }
    pub(super) fn char_fraction(&self, id: usize) -> f32 {
        self.members
            .get(&id)
            .filter(|n| n.wood)
            .map_or(0., |n| 1. - n.fuel)
    }
    pub fn burning(&self) -> impl Iterator<Item = (Vec3, f32)> + '_ {
        self.members
            .values()
            .filter(|n| n.heat > 0.5 && n.fuel > 0.)
            .map(|n| (n.pos, n.heat))
    }
    pub(super) fn new(scene: &Scene, props: &[PropBody]) -> Self {
        let mut result = Self::default();
        let mut names = BTreeMap::new();
        for (i, p) in props.iter().enumerate() {
            let e = &scene.entities[p.entity];
            let (Some(group), Some(key)) = (
                e.property("xsource_structure"),
                e.property("xsource_member"),
            ) else {
                continue;
            };
            if prop_flags(e) & 8 == 0
                || [group, key]
                    .iter()
                    .any(|a| a.is_empty() || a.len() > 96 || a.contains(char::is_whitespace))
                || names.contains_key(&(group, key))
            {
                continue;
            }
            let strength = prop_f32(e, "xsource_strength", 50.);
            if !strength.is_finite() || strength <= 0. {
                continue;
            }
            let Some(mesh) = e.mesh.and_then(|index| scene.meshes.get(index)) else {
                continue;
            };
            let size = to_meters(mesh.bounds.size() * e.scale.abs());
            if !size.is_finite() || size.min_element() <= 0. {
                continue;
            }
            let wood = p.material.is_some_and(|m| m.key == "wood");
            names.insert((group, key), p.entity);
            result.members.insert(
                p.entity,
                Member {
                    prop: i,
                    anchor: prop_bool(e, "xsource_anchor", false),
                    links: vec![],
                    strength,
                    free: false,
                    tint: e.tint,
                    heat: 0.,
                    wood,
                    fuel: if wood { 1. } else { 0. },
                    wet: 0.,
                    immersed: false,
                    pos: to_meters(e.pos),
                    size,
                },
            );
            if names.len() == 1024 {
                break;
            }
        }
        for (&(group, _), &id) in &names {
            if let Some(links) = scene.entities[id].property("xsource_links") {
                for key in links.split_whitespace().take(16) {
                    if let Some(&next) = names.get(&(group, key))
                        && next != id
                        && !result.members[&id].links.contains(&next)
                    {
                        result.members.get_mut(&id).unwrap().links.push(next);
                        result.members.get_mut(&next).unwrap().links.push(id);
                    }
                }
            }
        }
        // Unrooted components are invalid map data. Keep their original physics.
        let rooted = result.supported();
        result.members.retain(|id, _| rooted.contains(id));
        result
    }
    fn supported(&self) -> BTreeSet<usize> {
        let mut stack: Vec<_> = self
            .members
            .iter()
            .filter(|(_, n)| n.anchor && !n.free)
            .map(|(&id, _)| id)
            .collect();
        let mut seen = BTreeSet::new();
        while let Some(id) = stack.pop() {
            let n = &self.members[&id];
            if !n.free && seen.insert(id) {
                stack.extend(&n.links);
            }
        }
        seen
    }
    pub(super) fn ignite(&mut self, id: usize) {
        if let Some(n) = self.members.get_mut(&id)
            && n.fuel > 0.
            && n.wet < 0.44
        {
            n.heat = 1.;
        }
    }
}
impl Simulation {
    // Field props precede the variable Workshop kit. Never carry handles
    // between Rapier worlds, only the joint state and body kinematics.
    pub(super) fn inherit_structures(&mut self, old: &Simulation) {
        if !self
            .structures
            .members
            .keys()
            .eq(old.structures.members.keys())
        {
            return;
        }
        for (&id, n) in &mut self.structures.members {
            let was = &old.structures.members[&id];
            if n.links != was.links || n.size != was.size || n.anchor != was.anchor {
                continue;
            }
            let prop = n.prop;
            *n = was.clone();
            n.prop = prop;
            if !n.free {
                continue;
            }
            let from = &old.rigids.world.bodies[old.props[was.prop].handle];
            let body = &mut self.rigids.world.bodies[self.props[prop].handle];
            body.set_body_type(RigidBodyType::Dynamic, true);
            body.set_position(*from.position(), true);
            body.recompute_mass_properties_from_colliders(&self.rigids.world.colliders);
            body.set_linvel(from.linvel(), true);
            body.set_angvel(from.angvel(), true);
            if from.is_sleeping() {
                body.sleep();
            }
            self.props[prop].previous_pos = old.props[was.prop].previous_pos;
            self.props[prop].previous_rotation = old.props[was.prop].previous_rotation;
        }
        self.structures.released = self.structures.members.values().filter(|n| n.free).count();
        self.structures.water_entries = old.structures.water_entries;
        self.structures.collision_breaks = old.structures.collision_breaks;
    }

    pub(super) fn stress(&mut self, id: usize, force: f32) -> bool {
        let Some(n) = self.structures.members.get_mut(&id) else {
            return false;
        };
        if n.free || !force.is_finite() || force <= 0. {
            return false;
        }
        n.strength -= force;
        if n.strength > 0. {
            return false;
        }
        n.free = true;
        let supported = self.structures.supported();
        for (&entity, n) in &mut self.structures.members {
            if entity != id && (n.free || supported.contains(&entity)) {
                continue;
            }
            n.free = true;
            let b = &mut self.rigids.world.bodies[self.props[n.prop].handle];
            b.set_body_type(RigidBodyType::Dynamic, true);
            // A pressure front may apply its impulse before the next solver
            // step. Refresh the inverse mass and inertia of the former support.
            b.recompute_mass_properties_from_colliders(&self.rigids.world.colliders);
            b.wake_up(true);
            self.structures.released += 1;
            self.io
                .fire_output(entity, "OnUnfastened", None, self.time, None);
        }
        true
    }

    pub(super) fn fracture_contacts(&mut self) {
        if self.structures.total() == self.structures.released {
            return;
        }
        let mut loads = BTreeMap::new();
        for c in &self.contacts {
            // The solver has already transferred momentum. Count the largest
            // shock once per body and tick, ignoring resting contacts.
            let load = c.impulse_ns.length();
            if load < 6. {
                continue;
            }
            for id in [Some(c.entity), c.other].into_iter().flatten() {
                if self.structures.members.get(&id).is_some_and(|n| !n.free) {
                    let peak = loads.entry(id).or_insert(0.0_f32);
                    *peak = peak.max(load);
                }
            }
        }
        for (id, peak) in loads {
            if self.stress(id, (peak - 6.) * 2.2) {
                self.structures.collision_breaks += 1;
            }
        }
    }
}
