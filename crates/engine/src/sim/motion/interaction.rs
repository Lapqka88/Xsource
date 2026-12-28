use crate::{
    Scene, Vec3, rotation,
    sim::{Simulation, units::to_meters},
};
use rapier3d::prelude::{QueryFilter, Ray};

const REACH_M: f32 = 6.;
const PART_NAMES: [&str; 15] = [
    "Таз",
    "Грудь",
    "Голова",
    "Левое плечо",
    "Левое предплечье",
    "Левая кисть",
    "Левое бедро",
    "Левая голень",
    "Левая стопа",
    "Правое плечо",
    "Правое предплечье",
    "Правая кисть",
    "Правое бедро",
    "Правая голень",
    "Правая стопа",
];

struct Hit {
    actor: usize,
    part: usize,
    mass_kg: f32,
    direction: Vec3,
}

impl Simulation {
    fn shove_target(&self, scene: &Scene) -> Option<Hit> {
        if self.motions.is_empty() {
            return None;
        }
        let eye = to_meters(self.player_pos + Vec3::Z * self.eye_height);
        let direction =
            (rotation(Vec3::new(self.pitch, self.yaw, 0.)) * Vec3::X).try_normalize()?;
        if !eye.is_finite() {
            return None;
        }
        let ray = Ray::new(eye, direction);
        let world = &self.rigids.world;
        let query = world.query_pipeline_with_filter(QueryFilter::default().exclude_sensors());
        // Before the first solver tick the broad phase is empty. Cast against
        // every solid then too, so scenery and ordinary props still occlude limbs.
        let (handle, _) = if query.bvh.is_empty() {
            world
                .colliders
                .iter_enabled()
                .filter(|(_, c)| {
                    !c.is_sensor() && c.parent().is_none_or(|h| world.bodies[h].is_enabled())
                })
                .filter_map(|(h, c)| {
                    let t = c.shape().cast_ray(c.position(), &ray, REACH_M, true)?;
                    Some((h, t))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))
        } else {
            query.cast_ray(&ray, REACH_M, true)
        }?;
        let parent = world.colliders[handle].parent()?;
        let body = &world.bodies[parent];
        let id = usize::try_from(body.user_data).ok()?.checked_sub(1)?;
        if !body.is_dynamic()
            || !body.is_enabled()
            || scene.entities.get(id)?.hidden
            || self.killed.contains(&id)
        {
            return None;
        }
        self.motions.iter().enumerate().find_map(|(actor, motion)| {
            // Preserve the normal use action (dialogue, following) on map NPCs.
            if motion.npc_id().is_some()
                && !super::is_lab(scene)
                && scene.entities[id].property("xsource_active_ragdoll") != Some("1")
            {
                return None;
            }
            let part = motion.handles.iter().position(|&handle| handle == parent)?;
            Some(Hit {
                actor,
                part,
                mass_kg: body.mass(),
                direction,
            })
        })
    }

    pub(in crate::sim) fn shove_prompt(&self, scene: &Scene) -> Option<String> {
        let part = PART_NAMES[self.shove_target(scene)?.part];
        Some(format!(
            "{part}  •  E — толчок  •  Shift+E — сильный толчок"
        ))
    }

    pub(in crate::sim) fn try_shove(&mut self, scene: &Scene, strong: bool) -> bool {
        let Some(hit) = self.shove_target(scene) else {
            return false;
        };
        let parts = self.motions[hit.actor].entities;
        let id = parts[hit.part];
        let direction = (hit.direction * Vec3::new(1., 1., 0.7)).normalize();
        let strength: f32 = if strong { 185. } else { 42. };
        let actor = &mut self.motions[hit.actor];
        if actor.npc_id().is_some() {
            return actor.strike(
                &mut self.rigids.world,
                direction * strength,
                None,
                Some(hit.part),
            );
        }
        if hit.part <= 1 {
            return self.apply_impulse(id, direction * strength);
        }
        // Keep light extremities below the solver's speed cap. Transfer the
        // remaining impulse to the chest for arms/head or the pelvis for legs.
        let trunk = parts[usize::from(matches!(hit.part, 2..=5 | 9..=11))];
        let local = (strength * 0.36).min(hit.mass_kg * 22.);
        let applied = self.apply_impulse(id, direction * local);
        let remaining = if applied { strength - local } else { strength };
        self.apply_impulse(trunk, direction * remaining) || applied
    }
}
