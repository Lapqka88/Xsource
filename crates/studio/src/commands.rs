//! Snapshot-based Undo/Redo history for editor actions and gizmo drags.
use xsource::{Entity, Material, Scene, Vec3};

const DEFAULT_LIMIT: usize = 100;

#[derive(Clone)]
pub struct SceneSnapshot {
    pub entities: Vec<Entity>,
    pub materials: Vec<Material>,
    pub sun: Vec3,
    pub sunlight: f32,
    pub haze: f32,
    pub selected: Option<usize>,
}

impl SceneSnapshot {
    pub fn capture(scene: &Scene, selected: Option<usize>) -> Self {
        Self {
            entities: scene.entities.clone(),
            materials: scene.materials.clone(),
            sun: scene.sun,
            sunlight: scene.sunlight,
            haze: scene.haze,
            selected,
        }
    }

    pub fn apply(self, scene: &mut Scene, selected: &mut Option<usize>) {
        scene.entities = self.entities;
        scene.materials = self.materials;
        scene.sun = self.sun;
        scene.sunlight = self.sunlight;
        scene.haze = self.haze;
        *selected = self.selected.filter(|&i| i < scene.entities.len());
    }
}

pub struct History {
    undo: Vec<(String, SceneSnapshot)>,
    redo: Vec<(String, SceneSnapshot)>,
    pending_drag: Option<(String, SceneSnapshot)>,
    dirty: bool,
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
            dirty: false,
            limit: limit.max(1),
        }
    }

    pub fn push(&mut self, label: impl Into<String>, before: SceneSnapshot) {
        self.pending_drag = None;
        self.push_undo(label.into(), before);
        self.redo.clear();
        self.dirty = true;
    }

    pub fn begin_drag(&mut self, label: impl Into<String>, before: SceneSnapshot) {
        if self.pending_drag.is_none() {
            self.pending_drag = Some((label.into(), before));
        }
    }

    pub fn commit_drag(&mut self, changed: bool) {
        if let Some((label, before)) = self.pending_drag.take()
            && changed
        {
            self.push_undo(label, before);
            self.redo.clear();
            self.dirty = true;
        }
    }

    pub fn undo(&mut self, scene: &mut Scene, selected: &mut Option<usize>) -> Option<String> {
        self.pending_drag = None;
        let (label, prev) = self.undo.pop()?;
        let current = SceneSnapshot::capture(scene, *selected);
        self.redo.push((label.clone(), current));
        prev.apply(scene, selected);
        self.dirty = true;
        Some(label)
    }

    pub fn redo(&mut self, scene: &mut Scene, selected: &mut Option<usize>) -> Option<String> {
        self.pending_drag = None;
        let (label, next) = self.redo.pop()?;
        let current = SceneSnapshot::capture(scene, *selected);
        self.push_undo(label.clone(), current);
        next.apply(scene, selected);
        self.dirty = true;
        Some(label)
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.pending_drag = None;
        self.dirty = false;
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn mark_saved(&mut self) {
        self.dirty = false;
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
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
        }
        self.undo.push((label, snap));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn push_undo_redo_restores_state_and_selection() {
        let mut scene = Scene::empty_level();
        let mut selected = Some(0);
        let mut history = History::default();

        let before = SceneSnapshot::capture(&scene, selected);
        scene.entities[0].pos = Vec3::new(100.0, 20.0, 30.0);
        selected = Some(1);
        history.push("Move", before);

        assert!(history.is_dirty());
        assert_eq!(
            history.undo(&mut scene, &mut selected).as_deref(),
            Some("Move")
        );
        assert_eq!(scene.entities[0].pos, Vec3::NEG_Z * 8.0);
        assert_eq!(selected, Some(0));

        assert_eq!(
            history.redo(&mut scene, &mut selected).as_deref(),
            Some("Move")
        );
        assert_eq!(scene.entities[0].pos, Vec3::new(100.0, 20.0, 30.0));
        assert_eq!(selected, Some(1));
    }

    #[test]
    fn drag_coalesces_into_single_undo() {
        let mut scene = Scene::empty_level();
        let mut selected = Some(0);
        let mut history = History::default();

        let before = SceneSnapshot::capture(&scene, selected);
        history.begin_drag("Drag", before);
        scene.entities[0].pos.x = 10.0;
        let ignored = SceneSnapshot::capture(&scene, selected);
        history.begin_drag("Drag", ignored);
        scene.entities[0].pos.x = 42.0;
        history.commit_drag(true);

        assert_eq!(
            history.undo(&mut scene, &mut selected).as_deref(),
            Some("Drag")
        );
        assert_eq!(scene.entities[0].pos.x, 0.0);
        assert!(!history.can_undo());
    }

    #[test]
    fn new_push_clears_redo_stack() {
        let mut scene = Scene::empty_level();
        let mut selected = Some(0);
        let mut history = History::default();

        let b1 = SceneSnapshot::capture(&scene, selected);
        scene.entities[0].pos.x = 10.0;
        history.push("A", b1);
        history.undo(&mut scene, &mut selected);
        assert!(history.can_redo());

        let b2 = SceneSnapshot::capture(&scene, selected);
        scene.entities[0].pos.x = 20.0;
        history.push("B", b2);
        assert!(!history.can_redo());
    }

    #[test]
    fn history_respects_limit() {
        let mut scene = Scene::empty_level();
        let mut selected = Some(0);
        let mut history = History::new(2);

        for i in 0..4 {
            let b = SceneSnapshot::capture(&scene, selected);
            scene.entities[0].pos.x = i as f32 + 1.0;
            history.push(format!("Step {i}"), b);
        }
        assert_eq!(
            history.undo(&mut scene, &mut selected).as_deref(),
            Some("Step 3")
        );
        assert_eq!(
            history.undo(&mut scene, &mut selected).as_deref(),
            Some("Step 2")
        );
        assert!(history.undo(&mut scene, &mut selected).is_none());
    }
}
