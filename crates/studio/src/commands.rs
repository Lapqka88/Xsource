//! Snapshot-based Undo/Redo history for editor actions, multi-selection and gizmo drags.
use xsource::{Entity, Material, Scene, Vec3};

const DEFAULT_LIMIT: usize = 100;

#[derive(Clone)]
pub struct SceneSnapshot {
    pub entities: Vec<Entity>,
    pub materials: Vec<Material>,
    pub name: String,
    pub fov: f32,
    pub sun: Vec3,
    pub sunlight: f32,
    pub haze: f32,
    pub selected: Option<usize>,
    pub selection: Vec<usize>,
}

impl SceneSnapshot {
    pub fn capture(scene: &Scene, selected: Option<usize>, selection: &[usize]) -> Self {
        let mut sel: Vec<usize> = selection
            .iter()
            .copied()
            .filter(|&i| i < scene.entities.len())
            .collect();
        if let Some(primary) = selected.filter(|&i| i < scene.entities.len())
            && !sel.contains(&primary)
        {
            sel.push(primary);
        }
        sel.sort_unstable();
        sel.dedup();
        Self {
            entities: scene.entities.clone(),
            materials: scene.materials.clone(),
            name: scene.name.clone(),
            fov: scene.camera.fov,
            sun: scene.sun,
            sunlight: scene.sunlight,
            haze: scene.haze,
            selected: selected.filter(|&i| i < scene.entities.len()),
            selection: sel,
        }
    }

    pub fn apply(
        self,
        scene: &mut Scene,
        selected: &mut Option<usize>,
        selection: &mut Vec<usize>,
    ) {
        scene.entities = self.entities;
        scene.materials = self.materials;
        scene.name = self.name;
        scene.camera.fov = self.fov;
        scene.sun = self.sun;
        scene.sunlight = self.sunlight;
        scene.haze = self.haze;
        let len = scene.entities.len();
        selection.clear();
        for idx in self.selection {
            if idx < len && !selection.contains(&idx) {
                selection.push(idx);
            }
        }
        selection.sort_unstable();
        *selected = self
            .selected
            .filter(|&i| i < len)
            .or_else(|| selection.last().copied());
        if let Some(primary) = *selected
            && !selection.contains(&primary)
        {
            selection.push(primary);
            selection.sort_unstable();
        }
    }
}

pub struct History {
    undo: Vec<(String, SceneSnapshot)>,
    redo: Vec<(String, SceneSnapshot)>,
    pending_drag: Option<(String, SceneSnapshot, bool)>,
    saved_depth: Option<usize>,
    limit: usize,
}

impl Default for History {
    fn default() -> Self {
        Self::new(DEFAULT_LIMIT)
    }
}

impl History {
    pub fn new(limit: usize) -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            pending_drag: None,
            saved_depth: Some(0),
            limit: limit.max(1),
        }
    }

    pub fn push(&mut self, label: impl Into<String>, before: SceneSnapshot) {
        self.commit_drag(false);
        // Editing after undo discards the future, including a saved revision
        // in that branch. A matching stack length would otherwise look clean.
        if self
            .saved_depth
            .is_some_and(|depth| depth > self.undo.len())
        {
            self.saved_depth = None;
        }
        self.push_undo(label.into(), before);
        self.redo.clear();
    }

    pub fn begin_drag(&mut self, label: impl Into<String>, before: SceneSnapshot) {
        if self.pending_drag.is_none() {
            self.pending_drag = Some((label.into(), before, false));
        }
    }

    pub fn commit_drag(&mut self, changed: bool) {
        if let Some((label, before, modified)) = self.pending_drag.take()
            && (changed || modified)
        {
            self.push(label, before);
        }
    }

    // Sliders may report a changed value on every frame of a single drag.
    // Text fields can lose focus without ever modifying the scene.
    pub fn widget(
        &mut self,
        label: &str,
        before: &SceneSnapshot,
        start: bool,
        changed: bool,
        end: bool,
    ) {
        if start {
            self.commit_drag(false);
            self.begin_drag(label, before.clone());
        }
        if let Some((owner, _, modified)) = &mut self.pending_drag
            && owner == label
        {
            *modified |= changed;
            if end {
                self.commit_drag(false);
            }
        } else if changed {
            self.push(label, before.clone());
        }
    }

    pub fn undo(
        &mut self,
        scene: &mut Scene,
        selected: &mut Option<usize>,
        selection: &mut Vec<usize>,
    ) -> Option<String> {
        self.commit_drag(false);
        let (label, prev) = self.undo.pop()?;
        let current = SceneSnapshot::capture(scene, *selected, selection);
        self.redo.push((label.clone(), current));
        prev.apply(scene, selected, selection);
        Some(label)
    }

    pub fn redo(
        &mut self,
        scene: &mut Scene,
        selected: &mut Option<usize>,
        selection: &mut Vec<usize>,
    ) -> Option<String> {
        self.commit_drag(false);
        let (label, next) = self.redo.pop()?;
        let current = SceneSnapshot::capture(scene, *selected, selection);
        self.push_undo(label.clone(), current);
        next.apply(scene, selected, selection);
        Some(label)
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.pending_drag = None;
        self.saved_depth = Some(0);
    }

    pub fn is_dirty(&self) -> bool {
        self.pending_drag.as_ref().is_some_and(|p| p.2) || self.saved_depth != Some(self.undo.len())
    }

    pub fn mark_saved(&mut self) {
        self.commit_drag(false);
        self.saved_depth = Some(self.undo.len());
    }

    pub fn can_undo(&self) -> bool {
        self.pending_drag.as_ref().is_some_and(|p| p.2) || !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo_label(&self) -> Option<&str> {
        self.undo.last().map(|(l, _)| l.as_str())
    }

    pub fn redo_label(&self) -> Option<&str> {
        self.redo.last().map(|(l, _)| l.as_str())
    }

    fn push_undo(&mut self, label: String, snap: SceneSnapshot) {
        if self.undo.len() >= self.limit {
            self.undo.remove(0);
            self.saved_depth = self.saved_depth.and_then(|depth| depth.checked_sub(1));
        }
        self.undo.push((label, snap));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn push_undo_redo_restores_state_and_multi_selection() {
        let mut scene = Scene::empty_level();
        let mut selected = Some(0);
        let mut selection = vec![0, 1];
        let mut history = History::default();

        let before = SceneSnapshot::capture(&scene, selected, &selection);
        scene.entities[0].pos = Vec3::new(100.0, 20.0, 30.0);
        selected = Some(1);
        selection = vec![1];
        history.push("Move", before);

        assert!(history.is_dirty());
        assert_eq!(
            history
                .undo(&mut scene, &mut selected, &mut selection)
                .as_deref(),
            Some("Move")
        );
        assert_eq!(scene.entities[0].pos, Vec3::NEG_Z * 8.0);
        assert_eq!(selected, Some(0));
        assert_eq!(selection, vec![0, 1]);

        assert_eq!(
            history
                .redo(&mut scene, &mut selected, &mut selection)
                .as_deref(),
            Some("Move")
        );
        assert_eq!(scene.entities[0].pos, Vec3::new(100.0, 20.0, 30.0));
        assert_eq!(selected, Some(1));
        assert_eq!(selection, vec![1]);
    }

    #[test]
    fn saved_revision_survives_undo_redo_but_not_a_new_branch_or_eviction() {
        let mut scene = Scene::empty_level();
        let (mut selected, mut selection) = (None, vec![]);
        let mut history = History::new(2);
        let edit = |scene: &mut Scene, history: &mut History| {
            history.push("move", SceneSnapshot::capture(scene, None, &[]));
            scene.entities[0].pos.z += 1.;
        };
        edit(&mut scene, &mut history);
        history.mark_saved();
        history.undo(&mut scene, &mut selected, &mut selection);
        assert!(history.is_dirty());
        history.redo(&mut scene, &mut selected, &mut selection);
        assert!(!history.is_dirty());
        history.undo(&mut scene, &mut selected, &mut selection);
        edit(&mut scene, &mut history);
        assert!(history.is_dirty());
        history.mark_saved();
        for _ in 0..3 {
            edit(&mut scene, &mut history);
        }
        while history
            .undo(&mut scene, &mut selected, &mut selection)
            .is_some()
        {
            assert!(history.is_dirty());
        }
    }

    #[test]
    fn drag_coalesces_into_single_undo() {
        let mut scene = Scene::empty_level();
        let mut selected = Some(0);
        let mut selection = vec![0];
        let mut history = History::default();

        let before = SceneSnapshot::capture(&scene, selected, &selection);
        history.begin_drag("Drag", before);
        scene.entities[0].pos.x = 10.0;
        let ignored = SceneSnapshot::capture(&scene, selected, &selection);
        history.begin_drag("Drag", ignored);
        scene.entities[0].pos.x = 42.0;
        history.commit_drag(true);

        assert_eq!(
            history
                .undo(&mut scene, &mut selected, &mut selection)
                .as_deref(),
            Some("Drag")
        );
        assert_eq!(scene.entities[0].pos.x, 0.0);
        assert!(!history.can_undo());
    }

    #[test]
    fn editing_many_frames_restores_pose_and_lens_and_ignores_empty_focus() {
        let mut scene = Scene::empty_level();
        let initial = SceneSnapshot::capture(&scene, Some(0), &[0]);
        let mut h = History::default();
        for i in 0..5 {
            let before = SceneSnapshot::capture(&scene, Some(0), &[0]);
            scene.camera.fov += 1.;
            scene.entities[0].pos.x += 13.;
            scene.name = "New".to_owned();
            h.widget("Drag", &before, i == 0, true, i == 4);
        }
        let mut selected = None;
        let mut selection = Vec::new();
        assert_eq!(
            h.undo(&mut scene, &mut selected, &mut selection).as_deref(),
            Some("Drag")
        );
        assert_eq!(scene.name, initial.name);
        assert_eq!(scene.entities[0].pos, initial.entities[0].pos);
        assert_eq!(scene.camera.fov, initial.fov);
        h.widget("Name", &initial, true, false, false);
        h.widget("Name", &initial, false, false, true);
        assert!(!h.can_undo() && !h.is_dirty() && h.can_redo());
        h.redo(&mut scene, &mut selected, &mut selection);
        assert_eq!(scene.camera.fov, initial.fov + 5.);
        assert_eq!(scene.entities[0].pos.x, initial.entities[0].pos.x + 65.);
    }

    #[test]
    fn new_push_clears_redo_stack() {
        let mut scene = Scene::empty_level();
        let mut selected = Some(0);
        let mut selection = vec![0];
        let mut history = History::default();

        let b1 = SceneSnapshot::capture(&scene, selected, &selection);
        scene.entities[0].pos.x = 10.0;
        history.push("A", b1);
        history.undo(&mut scene, &mut selected, &mut selection);
        assert!(history.can_redo());

        let b2 = SceneSnapshot::capture(&scene, selected, &selection);
        scene.entities[0].pos.x = 20.0;
        history.push("B", b2);
        assert!(!history.can_redo());
    }

    #[test]
    fn history_respects_limit() {
        let mut scene = Scene::empty_level();
        let mut selected = Some(0);
        let mut selection = vec![0];
        let mut history = History::new(2);

        for i in 0..4 {
            let b = SceneSnapshot::capture(&scene, selected, &selection);
            scene.entities[0].pos.x = i as f32 + 1.0;
            history.push(format!("Step {i}"), b);
        }
        assert_eq!(
            history
                .undo(&mut scene, &mut selected, &mut selection)
                .as_deref(),
            Some("Step 3")
        );
        assert_eq!(
            history
                .undo(&mut scene, &mut selected, &mut selection)
                .as_deref(),
            Some("Step 2")
        );
        assert!(
            history
                .undo(&mut scene, &mut selected, &mut selection)
                .is_none()
        );
    }
}
