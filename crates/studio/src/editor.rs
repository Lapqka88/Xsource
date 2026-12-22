//! Main Xsource Studio application controller built on eframe 0.38 and egui-wgpu.
use crate::{
    Args, capture,
    commands::{History, SceneSnapshot},
    panels,
    project_ui::{self, ProjectUiState},
    theme,
    viewport::{self, GizmoState},
};
use anyhow::{Context, Result};
use eframe::egui::{self, Key, ViewportCommand};
use eframe::egui_wgpu;
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};
use xsource::{
    Camera, Entity, Kind, Scene, Vec3, import,
    project::{PROJECT_FILE, Project},
    sim::{PlayerInput, Simulation},
};
use xsource_renderer::{Options, Renderer, Stats};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RightTab {
    Object,
    Materials,
    Scene,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BottomTab {
    Project,
    Content,
    Console,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ContentFilter {
    All,
    Maps,
    Models,
    Materials,
}

#[derive(Clone, Copy)]
pub enum SpawnItem {
    Cube,
    Cylinder,
    Light,
    Spawn,
    Door,
    Trigger,
    Point,
}

impl SpawnItem {
    pub const ALL: [(Self, &'static str); 7] = [
        (Self::Cube, "Куб / Браш"),
        (Self::Cylinder, "Цилиндр"),
        (Self::Light, "Источник света"),
        (Self::Spawn, "Старт игрока"),
        (Self::Door, "Дверь"),
        (Self::Trigger, "Триггер"),
        (Self::Point, "Точка"),
    ];
}

pub struct StudioApp {
    pub render_state: egui_wgpu::RenderState,
    pub renderer: Renderer,
    pub tex_id: egui::TextureId,
    pub gpu_name: String,

    pub scene: Scene,
    pub scene_path: Option<PathBuf>,
    pub selected: Option<usize>,
    pub history: History,

    pub options: Options,
    pub gizmo: GizmoState,
    pub snap_step: Option<f32>,
    pub angle_snap: f32,
    pub fly_speed: f32,

    pub playing: bool,
    pub sim: Option<Simulation>,
    audio_out: Option<crate::audio_out::AudioOutput>,
    edit_backup: Option<(Scene, Option<usize>)>,
    play_level_changed: bool,
    cursor_locked: bool,

    pub project: Option<(Project, PathBuf)>,
    pub active_level: Option<usize>,
    pub project_ui: ProjectUiState,

    uploaded_counts: (usize, usize),
    pub needs_upload: bool,

    pub mounts: Vec<PathBuf>,
    pub content: import::Content,
    pub content_items: Vec<String>,
    pub content_filter: ContentFilter,
    pub content_search: String,

    pub show_left: bool,
    pub show_right: bool,
    pub show_bottom: bool,
    pub right_tab: RightTab,
    pub bottom_tab: BottomTab,
    pub show_tech_window: bool,

    pub hierarchy_search: String,
    pub hierarchy_filter: Option<Kind>,
    pub material_search: String,
    pub selected_material: usize,
    pub new_prop_key: String,
    pub new_prop_val: String,

    pub log: Vec<String>,
    pub stats: Stats,
    pub frame_ms: f32,
    pub fps: f32,
    last_frame: Instant,
    pub start_time: Instant,

    ui_capture: Option<PathBuf>,
    frame_count: u32,
    capture_sent: bool,
    capture_done: Arc<AtomicBool>,
    capture_error: Arc<Mutex<Option<String>>>,
}

impl StudioApp {
    fn new(
        cc: &eframe::CreationContext<'_>,
        scene: Scene,
        args: &Args,
    ) -> std::result::Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        theme::apply(&cc.egui_ctx);
        let render_state = cc
            .wgpu_render_state
            .clone()
            .ok_or("Требуется wgpu backend для Xsource Studio")?;
        let info = render_state.adapter.get_info();
        let gpu_name = info.name.clone();
        let mut renderer = Renderer::new(&render_state.device, &render_state.queue, &info);
        renderer.resize_scaled([800, 500], args.options.upscale);
        let tex_id = render_state.renderer.write().register_native_texture(
            &render_state.device,
            renderer.view(),
            wgpu::FilterMode::Linear,
        );

        let mut content = import::Content::default();
        let mut mounts = Vec::new();
        let mut log = Vec::new();
        for m in &args.mounts {
            match content.mount(m) {
                Ok(()) => {
                    mounts.push(m.clone());
                    log.push(format!("Подключён каталог: {}", m.display()));
                }
                Err(e) => log.push(format!("Ошибка подключения {}: {e}", m.display())),
            }
        }
        let content_items = content.list();
        let uploaded_counts = (scene.meshes.len(), scene.materials.len());
        let mut app = Self {
            render_state,
            renderer,
            tex_id,
            gpu_name,
            scene,
            scene_path: args
                .file
                .as_ref()
                .filter(|p| {
                    p.extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("xscene"))
                })
                .cloned(),
            selected: None,
            history: History::default(),
            options: args.options,
            gizmo: GizmoState::default(),
            snap_step: Some(16.0),
            angle_snap: 15.0,
            fly_speed: 420.0,
            playing: false,
            sim: None,
            audio_out: None,
            edit_backup: None,
            play_level_changed: false,
            cursor_locked: false,
            project: None,
            active_level: None,
            project_ui: ProjectUiState::default(),
            uploaded_counts,
            needs_upload: true,
            mounts,
            content,
            content_items,
            content_filter: ContentFilter::All,
            content_search: String::new(),
            show_left: true,
            show_right: true,
            show_bottom: true,
            right_tab: RightTab::Object,
            bottom_tab: BottomTab::Console,
            show_tech_window: false,
            hierarchy_search: String::new(),
            hierarchy_filter: None,
            material_search: String::new(),
            selected_material: 0,
            new_prop_key: String::new(),
            new_prop_val: String::new(),
            log,
            stats: Stats::default(),
            frame_ms: 0.0,
            fps: 0.0,
            last_frame: Instant::now(),
            start_time: Instant::now(),
            ui_capture: args.ui_capture.clone(),
            frame_count: 0,
            capture_sent: false,
            capture_done: Arc::new(AtomicBool::new(false)),
            capture_error: Arc::new(Mutex::new(None)),
        };
        app.log(format!(
            "Xsource Studio готов: «{}» ({} объектов, {} треуг.)",
            app.scene.name,
            app.scene.entities.len(),
            app.scene.triangles()
        ));
        if let Some(f) = &args.file
            && (f.is_dir()
                || f.file_name()
                    .is_some_and(|n| n.eq_ignore_ascii_case(PROJECT_FILE))
                || f.extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("json")))
        {
            app.open_project_path(f);
        }
        if args.play {
            app.toggle_play(&cc.egui_ctx);
        }
        Ok(app)
    }

    pub fn find_player_binary() -> Option<PathBuf> {
        let exe = std::env::current_exe().ok()?;
        let candidate = exe
            .parent()?
            .join(format!("xsource-player{}", std::env::consts::EXE_SUFFIX));
        candidate.is_file().then_some(candidate)
    }

    pub fn open_project_dialog(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("Проект Xsource", &["json"])
            .pick_file()
        {
            self.open_project_path(&path);
        }
    }

    pub fn open_project_path(&mut self, path: &Path) {
        match Project::load(path) {
            Ok((project, dir)) => {
                let start_idx = project
                    .levels
                    .iter()
                    .position(|l| l.id.eq_ignore_ascii_case(&project.start_level))
                    .unwrap_or(0);
                let title = project.name.clone();
                self.project = Some((project, dir));
                self.active_level = None;
                self.bottom_tab = BottomTab::Project;
                self.show_bottom = true;
                self.log(format!("Открыт проект «{title}»"));
                self.open_project_level(start_idx);
            }
            Err(e) => self.log(format!("Ошибка открытия проекта {}: {e}", path.display())),
        }
    }

    pub fn open_project_level(&mut self, idx: usize) {
        let Some((project, dir)) = &self.project else {
            return;
        };
        let Some(entry) = project.levels.get(idx) else {
            return;
        };
        let path = match project.level_path(dir, &entry.scene_file) {
            Ok(p) => p,
            Err(e) => {
                self.log(format!("Ошибка пути уровня: {e}"));
                return;
            }
        };
        match Scene::load(&path) {
            Ok(scene) => {
                self.active_level = Some(idx);
                self.set_scene(scene, Some(path));
            }
            Err(e) => self.log(format!("Ошибка загрузки уровня {}: {e}", path.display())),
        }
    }

    pub fn save_active_level_to_project(&mut self) {
        let Some((mut project, dir)) = self.project.clone() else {
            return;
        };
        let Some(idx) = self.active_level else {
            return;
        };
        let Some(scene_file) = project.levels.get(idx).map(|e| e.scene_file.clone()) else {
            return;
        };
        let path = match project.level_path(&dir, &scene_file) {
            Ok(p) => p,
            Err(e) => {
                self.log(format!("Ошибка пути уровня: {e}"));
                return;
            }
        };
        let source = if let Some((backup, _)) = &self.edit_backup {
            backup
        } else {
            &self.scene
        };
        if let Err(e) = source.save(&path) {
            self.log(format!("Ошибка сохранения уровня: {e}"));
            return;
        }
        let Some(entry) = project.levels.get_mut(idx) else {
            return;
        };
        entry.entities = source.entities.len();
        entry.triangles = source.triangles();
        entry.next_levels = xsource::project::extract_changelevels(source);
        if let Err(e) = project.save(&dir) {
            self.log(format!("Ошибка сохранения xproject.json: {e}"));
            return;
        }
        self.project = Some((project, dir));
        self.scene_path = Some(path.clone());
        self.history.mark_saved();
        self.log(format!("Уровень сохранён в проект: {}", path.display()));
    }

    pub fn add_level_to_project(&mut self, title: &str) {
        let Some((mut project, dir)) = self.project.clone() else {
            return;
        };
        let mut scene = Scene::empty_level();
        scene.name = title.to_owned();
        match project.add_level(&dir, title, &scene) {
            Ok(_) => {
                let idx = project.levels.len() - 1;
                self.project = Some((project, dir));
                self.open_project_level(idx);
                self.log(format!("Добавлен уровень «{title}»"));
            }
            Err(e) => self.log(format!("Ошибка добавления уровня: {e}")),
        }
    }

    pub fn set_start_level(&mut self, idx: usize) {
        let Some((mut project, dir)) = self.project.clone() else {
            return;
        };
        if let Some(entry) = project.levels.get(idx) {
            project.start_level = entry.id.clone();
            if let Err(e) = project.save(&dir) {
                self.log(format!("Ошибка сохранения стартового уровня: {e}"));
                return;
            }
            self.log(format!("Стартовый уровень: «{}»", entry.title));
            self.project = Some((project, dir));
        }
    }

    fn handle_play_changelevel(&mut self) {
        let Some(next_name) = self.sim.as_mut().and_then(|s| s.next_level.take()) else {
            return;
        };
        let Some((project, dir)) = self.project.as_ref() else {
            self.log(format!(
                "Переход trigger_changelevel -> {next_name} (проект не открыт)"
            ));
            return;
        };
        let Some(idx) = project.levels.iter().position(|l| {
            l.id.eq_ignore_ascii_case(&next_name)
                || l.title.eq_ignore_ascii_case(&next_name)
                || l.source_map.as_deref().is_some_and(|m| {
                    Path::new(m)
                        .file_stem()
                        .is_some_and(|s| s.to_string_lossy().eq_ignore_ascii_case(&next_name))
                })
        }) else {
            self.log(format!("Уровень «{next_name}» не найден в проекте"));
            return;
        };
        let path = match project.level_path(dir, &project.levels[idx].scene_file) {
            Ok(p) => p,
            Err(e) => {
                self.log(format!("Ошибка пути уровня: {e}"));
                return;
            }
        };
        let settings = project.settings;
        match Scene::load(&path) {
            Ok(scene) => {
                self.scene = scene;
                self.sim = Some(Simulation::start_with_settings(&self.scene, &settings));
                self.needs_upload = true;
                self.play_level_changed = true;
                self.log(format!("Переход в игре на уровень «{}»", self.scene.name));
            }
            Err(e) => self.log(format!("Ошибка загрузки уровня «{next_name}»: {e}")),
        }
    }

    pub fn active_camera(&self) -> Camera {
        if self.playing
            && let Some(sim) = &self.sim
        {
            sim.camera(self.scene.camera.fov)
        } else {
            self.scene.camera
        }
    }

    pub fn log(&mut self, msg: impl Into<String>) {
        self.log.push(msg.into());
        if self.log.len() > 500 {
            self.log.drain(..self.log.len() - 500);
        }
    }

    pub fn ensure_gpu_upload(&mut self) {
        let counts = (self.scene.meshes.len(), self.scene.materials.len());
        if !self.needs_upload && self.uploaded_counts == counts {
            return;
        }
        match self.renderer.upload(&self.scene) {
            Ok(()) => {
                self.uploaded_counts = counts;
                self.needs_upload = false;
            }
            Err(e) => {
                self.needs_upload = false;
                self.uploaded_counts = counts;
                self.log(format!("Ошибка загрузки сцены на GPU: {e}"));
            }
        }
    }

    pub fn set_scene(&mut self, scene: Scene, path: Option<PathBuf>) {
        if self.playing {
            self.playing = false;
            self.sim = None;
            self.edit_backup = None;
            self.cursor_locked = false;
        }
        self.scene = scene;
        self.scene_path = path;
        self.selected = None;
        self.options.selected = None;
        self.selected_material = 0;
        self.history.clear();
        self.needs_upload = true;
    }

    pub fn open_file_dialog(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter(
                "Карты и ресурсы Source / Xsource",
                &["xscene", "vmf", "bsp", "mdl", "vmt", "vtf"],
            )
            .pick_file()
        {
            self.open_path(&path);
        }
    }

    pub fn open_path(&mut self, path: &Path) {
        match import::load(path, &self.mounts) {
            Ok(scene) => {
                let is_xscene = path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("xscene"));
                self.log(format!(
                    "Открыто: {} ({} объектов, {} треуг.)",
                    path.display(),
                    scene.entities.len(),
                    scene.triangles()
                ));
                self.set_scene(scene, is_xscene.then(|| path.to_owned()));
            }
            Err(e) => self.log(format!("Не удалось открыть {}: {e}", path.display())),
        }
    }

    pub fn save_scene(&mut self, save_as: bool) {
        let target = if save_as || self.scene_path.is_none() {
            rfd::FileDialog::new()
                .add_filter("Сцена Xsource", &["xscene"])
                .set_file_name(format!("{}.xscene", self.scene.name))
                .save_file()
                .map(|mut p| {
                    if !p
                        .extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("xscene"))
                    {
                        p.set_extension("xscene");
                    }
                    p
                })
        } else {
            self.scene_path.clone()
        };
        let Some(path) = target else {
            return;
        };
        let source = if let Some((backup, _)) = &self.edit_backup {
            backup
        } else {
            &self.scene
        };
        match source.save(&path) {
            Ok(()) => {
                self.scene_path = Some(path.clone());
                self.history.mark_saved();
                self.log(format!("Сохранено: {}", path.display()));
            }
            Err(e) => self.log(format!("Ошибка сохранения {}: {e}", path.display())),
        }
    }

    pub fn export_viewport_png(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("PNG изображение", &["png"])
            .set_file_name("xsource_viewport.png")
            .save_file()
        else {
            return;
        };
        match capture::save(
            &self.render_state.device,
            &self.render_state.queue,
            self.renderer.output(),
            &path,
        ) {
            Ok(()) => self.log(format!("Скриншот сохранён: {}", path.display())),
            Err(e) => self.log(format!("Ошибка сохранения скриншота: {e}")),
        }
    }

    pub fn mount_dialog(&mut self) {
        if let Some(dir) = rfd::FileDialog::new().pick_folder() {
            self.mount_path(&dir);
        }
    }

    pub fn mount_path(&mut self, path: &Path) {
        match self.content.mount(path) {
            Ok(()) => {
                if !self.mounts.iter().any(|p| p == path) {
                    self.mounts.push(path.to_owned());
                }
                self.content_items = self.content.list();
                self.bottom_tab = BottomTab::Content;
                self.show_bottom = true;
                self.log(format!(
                    "Подключён каталог {}: найдено {} ресурсов",
                    path.display(),
                    self.content_items.len()
                ));
            }
            Err(e) => self.log(format!("Ошибка подключения {}: {e}", path.display())),
        }
    }

    fn build_temp_content(&self) -> Result<import::Content> {
        let mut fs = import::Content::default();
        for p in &self.mounts {
            fs.mount(p).with_context(|| format!("{}", p.display()))?;
        }
        Ok(fs)
    }

    pub fn open_content_asset(&mut self, asset: &str) {
        let fs = match self.build_temp_content() {
            Ok(fs) => fs,
            Err(e) => {
                self.log(format!("Ошибка доступа к контенту: {e}"));
                return;
            }
        };
        match import::open(fs, asset) {
            Ok(scene) => {
                self.log(format!("Открыт ресурс: {asset}"));
                self.set_scene(scene, None);
            }
            Err(e) => self.log(format!("Ошибка открытия {asset}: {e}")),
        }
    }

    pub fn insert_model_asset(&mut self, asset: &str) {
        if self.playing {
            return;
        }
        let fs = match self.build_temp_content() {
            Ok(fs) => fs,
            Err(e) => {
                self.log(format!("Ошибка доступа к контенту: {e}"));
                return;
            }
        };
        let imported = match import::open(fs, asset) {
            Ok(s) => s,
            Err(e) => {
                self.log(format!("Не удалось вставить {asset}: {e}"));
                return;
            }
        };
        let before = SceneSnapshot::capture(&self.scene, self.selected);
        let mat_offset = self.scene.materials.len() as u32;
        let mesh_offset = self.scene.meshes.len();
        self.scene.materials.extend(imported.materials);
        for mesh_arc in imported.meshes {
            let mut m = (*mesh_arc).clone();
            for v in &mut m.vertices {
                v.material += mat_offset;
            }
            self.scene.meshes.push(Arc::new(m));
        }
        let spawn_pos = self.scene.camera.pos + self.scene.camera.forward() * 220.0;
        let mut last_idx = None;
        for mut e in imported.entities {
            e.mesh = e.mesh.map(|id| id + mesh_offset);
            e.material = e.material.map(|id| id + mat_offset);
            e.pos = spawn_pos;
            self.scene.entities.push(e);
            last_idx = Some(self.scene.entities.len() - 1);
        }
        self.selected = last_idx;
        self.options.selected = last_idx;
        self.needs_upload = true;
        self.history.push(format!("Вставка {asset}"), before);
        self.log(format!("Вставлена модель: {asset}"));
    }

    pub fn spawn_primitive(&mut self, item: SpawnItem) {
        if self.playing {
            return;
        }
        let before = SceneSnapshot::capture(&self.scene, self.selected);
        let pos = self.scene.camera.pos + self.scene.camera.forward() * 220.0;
        let e = match item {
            SpawnItem::Cube => Entity::block("Куб", pos, Vec3::splat(64.0), 0),
            SpawnItem::Cylinder => {
                let mut e = Entity::block("Цилиндр", pos, Vec3::new(48.0, 48.0, 96.0), 0);
                e.mesh = Some(1);
                e
            }
            SpawnItem::Light => {
                let mut e = Entity::new("Свет", Kind::Light, pos);
                e.power = 320.0;
                e
            }
            SpawnItem::Spawn => Entity::new("Старт игрока", Kind::Spawn, pos),
            SpawnItem::Door => {
                let mut e = Entity::block("Дверь", pos, Vec3::new(16.0, 96.0, 128.0), 0);
                e.kind = Kind::Door;
                e.travel = Vec3::Z * 128.0;
                e.power = 120.0;
                e
            }
            SpawnItem::Trigger => {
                let mut e = Entity::block("Триггер", pos, Vec3::splat(96.0), 0);
                e.kind = Kind::Trigger;
                e.solid = false;
                e.hidden = true;
                e
            }
            SpawnItem::Point => Entity::new("Точка", Kind::Point, pos),
        };
        let label = format!("Создание «{}»", e.name);
        self.scene.entities.push(e);
        let idx = self.scene.entities.len() - 1;
        self.selected = Some(idx);
        self.options.selected = Some(idx);
        self.history.push(label, before);
    }

    pub fn duplicate_selected(&mut self) {
        if self.playing {
            return;
        }
        let Some(idx) = self.selected.filter(|&i| i < self.scene.entities.len()) else {
            return;
        };
        let before = SceneSnapshot::capture(&self.scene, self.selected);
        let mut copy = self.scene.entities[idx].clone();
        copy.name = format!("{} (копия)", copy.name);
        copy.pos += Vec3::new(32.0, 32.0, 0.0);
        self.scene.entities.push(copy);
        let new_idx = self.scene.entities.len() - 1;
        self.selected = Some(new_idx);
        self.options.selected = Some(new_idx);
        self.history.push("Дублирование", before);
    }

    pub fn delete_selected(&mut self) {
        if self.playing {
            return;
        }
        let Some(idx) = self.selected.filter(|&i| i < self.scene.entities.len()) else {
            return;
        };
        let before = SceneSnapshot::capture(&self.scene, self.selected);
        let name = self.scene.entities.remove(idx).name;
        self.selected = None;
        self.options.selected = None;
        self.history.push(format!("Удаление «{name}»"), before);
    }

    pub fn focus_selected(&mut self) {
        if let Some(idx) = self.selected.filter(|&i| i < self.scene.entities.len()) {
            let e = self.scene.entities[idx].clone();
            let mut cam = self.scene.camera;
            self.scene.focus(&mut cam, &e);
            self.scene.camera = cam;
        }
    }

    pub fn undo(&mut self) {
        if self.playing {
            return;
        }
        if let Some(label) = self.history.undo(&mut self.scene, &mut self.selected) {
            self.options.selected = self.selected;
            self.needs_upload = true;
            self.log(format!("Отменено: {label}"));
        }
    }

    pub fn redo(&mut self) {
        if self.playing {
            return;
        }
        if let Some(label) = self.history.redo(&mut self.scene, &mut self.selected) {
            self.options.selected = self.selected;
            self.needs_upload = true;
            self.log(format!("Повторено: {label}"));
        }
    }

    pub fn toggle_play(&mut self, ctx: &egui::Context) {
        if self.playing {
            self.playing = false;
            self.sim = None;
            self.audio_out = None;
            if let Some((backup, sel)) = self.edit_backup.take() {
                self.scene = backup;
                self.selected = sel;
                self.options.selected = sel;
                if self.play_level_changed {
                    self.needs_upload = true;
                    self.play_level_changed = false;
                }
            }
            if self.cursor_locked {
                ctx.send_viewport_cmd(ViewportCommand::CursorGrab(egui::CursorGrab::None));
                ctx.send_viewport_cmd(ViewportCommand::CursorVisible(true));
                self.cursor_locked = false;
            }
            self.log("Возврат в режим редактирования");
        } else {
            self.edit_backup = Some((self.scene.clone(), self.selected));
            self.play_level_changed = false;
            let settings = self
                .project
                .as_ref()
                .map(|(p, _)| p.settings)
                .unwrap_or_default();
            self.sim = Some(Simulation::start_with_settings(&self.scene, &settings));
            if self.ui_capture.is_none() {
                self.audio_out = Some(crate::audio_out::AudioOutput::new());
            }
            self.playing = true;
            self.options.selected = None;
            self.options.grid = false;
            if self.ui_capture.is_none() {
                ctx.send_viewport_cmd(ViewportCommand::CursorGrab(egui::CursorGrab::Locked));
                ctx.send_viewport_cmd(ViewportCommand::CursorVisible(false));
                self.cursor_locked = true;
            }
            self.log("Запущен режим игры (Esc или F5 — выход)");
        }
    }

    fn update_play(&mut self, ctx: &egui::Context, dt: f32) {
        let Some(sim) = self.sim.as_mut() else {
            return;
        };
        let mut yaw = sim.yaw;
        let mut pitch = sim.pitch;
        let mut input = PlayerInput::default();
        ctx.input(|i| {
            let delta = i.pointer.motion().unwrap_or(i.pointer.delta());
            if delta.length_sq() > 0.0 && self.ui_capture.is_none() {
                yaw -= delta.x * 0.16;
                pitch = (pitch + delta.y * 0.16).clamp(-89.0, 89.0);
            }
            if i.key_down(Key::W) || i.key_down(Key::ArrowUp) {
                input.forward += 1.0;
            }
            if i.key_down(Key::S) || i.key_down(Key::ArrowDown) {
                input.forward -= 1.0;
            }
            if i.key_down(Key::D) || i.key_down(Key::ArrowRight) {
                input.right += 1.0;
            }
            if i.key_down(Key::A) || i.key_down(Key::ArrowLeft) {
                input.right -= 1.0;
            }
            input.jump = i.key_down(Key::Space);
            input.sprint = i.modifiers.shift;
            input.crouch = i.modifiers.ctrl;
            input.interact = i.key_pressed(Key::E);
            input.primary_action = i.pointer.primary_pressed();
            input.toggle_noclip = i.key_pressed(Key::V);
        });
        input.yaw = yaw;
        input.pitch = pitch;
        sim.step(&mut self.scene, input, dt);
        if let Some(out) = self.audio_out.as_mut() {
            let cam = sim.camera(self.scene.camera.fov);
            out.pump(sim, &self.scene, &cam);
        }
        self.handle_play_changelevel();
        ctx.request_repaint();
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.key_pressed(Key::F5)) {
            self.toggle_play(ctx);
            return;
        }
        if self.playing {
            if ctx.input(|i| i.key_pressed(Key::Escape)) {
                self.toggle_play(ctx);
            }
            return;
        }
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let rmb = ctx.input(|i| i.pointer.secondary_down());
        let (undo, redo, save, save_as, dup, del, focus, grid, q, w, e, r) = ctx.input(|i| {
            let cmd = i.modifiers.command;
            let shift = i.modifiers.shift;
            (
                cmd && !shift && i.key_pressed(Key::Z),
                (cmd && i.key_pressed(Key::Y)) || (cmd && shift && i.key_pressed(Key::Z)),
                cmd && !shift && i.key_pressed(Key::S),
                cmd && shift && i.key_pressed(Key::S),
                cmd && i.key_pressed(Key::D),
                i.key_pressed(Key::Delete),
                i.key_pressed(Key::F),
                i.key_pressed(Key::G),
                i.key_pressed(Key::Q),
                i.key_pressed(Key::W),
                i.key_pressed(Key::E),
                i.key_pressed(Key::R),
            )
        });
        if undo {
            self.undo();
        } else if redo {
            self.redo();
        } else if save_as {
            self.save_scene(true);
        } else if save {
            self.save_scene(false);
        } else if dup {
            self.duplicate_selected();
        } else if del {
            self.delete_selected();
        } else if focus {
            self.focus_selected();
        } else if grid {
            self.options.grid = !self.options.grid;
        } else if !rmb {
            if q {
                self.gizmo.tool = viewport::Tool::Select;
            } else if w {
                self.gizmo.tool = viewport::Tool::Move;
            } else if e {
                self.gizmo.tool = viewport::Tool::Rotate;
            } else if r {
                self.gizmo.tool = viewport::Tool::Scale;
            }
        }
    }

    fn update_title(&self, ctx: &egui::Context) {
        let dirty = if self.history.is_dirty() { " *" } else { "" };
        let mode = if self.playing { " [Игра]" } else { "" };
        ctx.send_viewport_cmd(ViewportCommand::Title(format!(
            "Xsource Studio — {}{dirty}{mode}",
            self.scene.name
        )));
    }
}

impl eframe::App for StudioApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f32().min(0.1);
        self.last_frame = now;
        if dt > 0.0001 {
            let ms = dt * 1000.0;
            self.frame_ms = if self.frame_ms == 0.0 {
                ms
            } else {
                self.frame_ms * 0.9 + ms * 0.1
            };
            self.fps = 1000.0 / self.frame_ms.max(0.01);
        }

        self.handle_shortcuts(&ctx);
        if self.playing {
            self.update_play(&ctx, dt);
        }
        self.update_title(&ctx);

        egui::Panel::top("top_bar")
            .frame(egui::Frame::side_top_panel(ui.style()).fill(theme::BG_DARK))
            .show(ui, |ui| panels::top_bar(self, ui));

        let mut show_bottom = self.show_bottom;
        egui::Panel::bottom("bottom_panel")
            .resizable(true)
            .default_size(185.0)
            .min_size(110.0)
            .show_collapsible(ui, &mut show_bottom, |ui| panels::bottom_panel(self, ui));
        self.show_bottom = show_bottom;

        let mut show_left = self.show_left;
        egui::Panel::left("hierarchy")
            .resizable(true)
            .default_size(255.0)
            .min_size(175.0)
            .show_collapsible(ui, &mut show_left, |ui| panels::hierarchy_panel(self, ui));
        self.show_left = show_left;

        let mut show_right = self.show_right;
        egui::Panel::right("inspector")
            .resizable(true)
            .default_size(315.0)
            .min_size(220.0)
            .show_collapsible(ui, &mut show_right, |ui| panels::inspector_panel(self, ui));
        self.show_right = show_right;

        egui::CentralPanel::no_frame().show(ui, |ui| viewport::show(self, ui, dt));
        panels::tech_window(self, &ctx);
        project_ui::modals(self, &ctx);

        self.frame_count = self.frame_count.saturating_add(1);
        let capture_wait = if self.options.upscale.is_temporal() || self.options.rtx_enabled() {
            12
        } else {
            4
        };
        if let Some(path) = self.ui_capture.clone() {
            if self.capture_done.load(Ordering::Acquire) {
                if let Some(err) = self.capture_error.lock().unwrap().take() {
                    eprintln!("ui-capture error: {err}");
                }
                ctx.send_viewport_cmd(ViewportCommand::Close);
            } else if self.frame_count >= capture_wait && !self.capture_sent {
                self.capture_sent = true;
                let done = Arc::clone(&self.capture_done);
                let err_slot = Arc::clone(&self.capture_error);
                let ctx_cb = ctx.clone();
                ctx.request_screenshot(move |img: Arc<egui::ColorImage>| {
                    let result = image::save_buffer(
                        &path,
                        img.as_raw(),
                        img.width() as u32,
                        img.height() as u32,
                        image::ColorType::Rgba8,
                    );
                    if let Err(e) = result {
                        *err_slot.lock().unwrap() = Some(e.to_string());
                    }
                    done.store(true, Ordering::Release);
                    ctx_cb.request_repaint();
                });
            }
            ctx.request_repaint();
        }
    }
}

pub(super) fn run(args: &Args, scene: Scene) -> Result<()> {
    let mut wgpu_options = egui_wgpu::WgpuConfiguration::default();
    if let egui_wgpu::WgpuSetup::CreateNew(ref mut create) = wgpu_options.wgpu_setup {
        create.device_descriptor = Arc::new(xsource_renderer::device_descriptor);
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Xsource Studio")
            .with_inner_size([args.size[0] as f32, args.size[1] as f32])
            .with_min_inner_size([960.0, 600.0]),
        wgpu_options,
        ..Default::default()
    };
    let args_owned = args.clone();
    eframe::run_native(
        "Xsource Studio",
        options,
        Box::new(move |cc| Ok(Box::new(StudioApp::new(cc, scene, &args_owned)?))),
    )
    .map_err(|e| anyhow::anyhow!("Ошибка запуска Xsource Studio: {e}"))
}
