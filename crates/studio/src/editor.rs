//! Main Xsource Studio application controller built on eframe 0.38 and egui-wgpu.
use crate::{
    Args,
    builder_tools::{
        CameraPreset, apply_camera_preset, compute_spawn_position, drop_entities_to_floor,
        snap_vec3,
    },
    capture,
    commands::{History, SceneSnapshot},
    palette::{PaletteState, PresetId, spawn_preset_into_scene},
    panels,
    profiler::ProfilerState,
    project_ui::{self, ProjectUiState},
    theme,
    viewport::{self, GizmoSpace, GizmoState, ViewportOverlays},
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
    Camera, Entity, Kind, Mat4, Scene, Vec3,
    anim::{AnimPlayer, skin_mesh},
    import,
    project::{PROJECT_FILE, Project},
    sim::{PlayerInput, STAND_EYE, Simulation},
};
use xsource_renderer::{Options, Renderer, Stats, UpscaleMode};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LeftTab {
    Map,
    Hierarchy,
    Palette,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RightTab {
    Object,
    Io,
    Materials,
    Scene,
    Graphics,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BottomTab {
    Project,
    Content,
    Profiler,
    Console,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ContentFilter {
    All,
    Maps,
    Models,
    Materials,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AtmospherePreset {
    Day,
    SunsetCity17,
    Night,
    StudioRtx,
}

impl AtmospherePreset {
    pub const ALL: [(Self, &'static str); 4] = [
        (Self::Day, "День"),
        (Self::SunsetCity17, "Закат / Сити 17"),
        (Self::Night, "Ночь"),
        (Self::StudioRtx, "Студия RTX"),
    ];
}

pub struct AnimPreviewState {
    pub entity: Option<usize>,
    pub mesh_id: Option<usize>,
    pub sequence: usize,
    pub playing: bool,
    pub looping: bool,
    pub time: f32,
    pub speed: f32,
    pub seq_search: String,
}

impl Default for AnimPreviewState {
    fn default() -> Self {
        Self {
            entity: None,
            mesh_id: None,
            sequence: 0,
            playing: false,
            looping: true,
            time: 0.0,
            speed: 1.0,
            seq_search: String::new(),
        }
    }
}

pub struct StudioApp {
    pub render_state: egui_wgpu::RenderState,
    pub renderer: Renderer,
    pub tex_id: egui::TextureId,
    pub gpu_name: String,

    pub scene: Scene,
    pub scene_path: Option<PathBuf>,
    pub selected: Option<usize>,
    pub selection: Vec<usize>,
    pub clipboard: Vec<Entity>,
    pub history: History,

    pub options: Options,
    pub overlays: ViewportOverlays,
    pub gizmo: GizmoState,
    pub snap_step: Option<f32>,
    pub angle_snap: f32,
    pub fly_speed: f32,

    pub playing: bool,
    pub sim: Option<Simulation>,
    audio_out: Option<crate::audio_out::AudioOutput>,
    edit_backup: Option<(Scene, Option<usize>, Vec<usize>)>,
    play_level_changed: bool,
    cursor_locked: bool,
    editor_grid: bool,
    pub play_tools: bool,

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
    pub left_tab: LeftTab,
    pub navigator: crate::terrain_panel::Navigator,
    pub right_tab: RightTab,
    pub bottom_tab: BottomTab,
    pub show_tech_window: bool,

    pub palette: PaletteState,
    pub profiler: ProfilerState,
    pub anim_preview: AnimPreviewState,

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
        ngx: bool,
    ) -> std::result::Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        theme::apply(&cc.egui_ctx);
        let render_state = cc
            .wgpu_render_state
            .clone()
            .ok_or("Требуется wgpu backend для Xsource Studio")?;
        let info = render_state.adapter.get_info();
        let gpu_name = info.name.clone();
        let mut renderer = Renderer::with_adapter(
            &render_state.device,
            &render_state.queue,
            &render_state.adapter,
            ngx,
        );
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
        let has_world = xsource::wild::Config::from_scene(&scene).is_some();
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
            selection: Vec::new(),
            clipboard: Vec::new(),
            history: History::default(),
            options: args.options,
            overlays: ViewportOverlays::default(),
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
            editor_grid: false,
            play_tools: false,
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
            show_bottom: false,
            navigator: Default::default(),
            left_tab: if has_world {
                LeftTab::Map
            } else {
                LeftTab::Hierarchy
            },
            right_tab: if has_world {
                RightTab::Scene
            } else {
                RightTab::Object
            },
            bottom_tab: BottomTab::Console,
            show_tech_window: false,
            palette: PaletteState::default(),
            profiler: ProfilerState::default(),
            anim_preview: AnimPreviewState::default(),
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
        if let Some(sel) = args.select
            && sel < app.scene.entities.len()
        {
            app.select_single(Some(sel));
        }
        if let Some(tabs) = &args.tabs {
            app.apply_tab_spec(tabs);
        }
        if args.play {
            app.toggle_play(&cc.egui_ctx);
            if args.motion.lab.is_some()
                && args.ui_capture.is_some()
                && let Some(sim) = app.sim.as_mut()
            {
                args.motion.seek(&mut app.scene, sim, args.at)?;
            }
            if args.surge
                && let Some(w) = app.sim.as_mut().and_then(|s| s.wilderness.as_mut())
            {
                w.surge();
            }
            if let Some(coast) = app.sim.as_mut().and_then(|s| s.coast.as_mut()) {
                coast.take = args.take;
                if args.surge {
                    coast.water.trigger_surge();
                }
            }
        }
        Ok(app)
    }

    fn apply_tab_spec(&mut self, spec: &str) {
        for part in spec.split(',') {
            if matches!(
                part.trim().to_ascii_lowercase().as_str(),
                "project" | "console" | "profiler" | "content"
            ) {
                self.show_bottom = true;
            }
            match part.trim().to_ascii_lowercase().as_str() {
                "map" => self.left_tab = LeftTab::Map,
                "hierarchy" => self.left_tab = LeftTab::Hierarchy,
                "palette" => self.left_tab = LeftTab::Palette,
                "object" => self.right_tab = RightTab::Object,
                "io" => self.right_tab = RightTab::Io,
                "materials" => self.right_tab = RightTab::Materials,
                "scene" => self.right_tab = RightTab::Scene,
                "graphics" => self.right_tab = RightTab::Graphics,
                "project" => self.bottom_tab = BottomTab::Project,
                "content" => self.bottom_tab = BottomTab::Content,
                "profiler" => self.bottom_tab = BottomTab::Profiler,
                "console" => self.bottom_tab = BottomTab::Console,
                _ => {}
            }
        }
    }

    pub fn capture_snapshot(&self) -> SceneSnapshot {
        SceneSnapshot::capture(&self.scene, self.selected, &self.selection)
    }

    pub fn is_selected(&self, idx: usize) -> bool {
        self.selection.contains(&idx)
    }

    pub fn select_single(&mut self, idx: Option<usize>) {
        let valid = idx.filter(|&i| i < self.scene.entities.len());
        self.selected = valid;
        self.selection.clear();
        if let Some(i) = valid {
            self.selection.push(i);
        }
        if !self.playing {
            self.options.selected = valid;
        }
        self.sync_anim_preview_target();
    }

    pub fn toggle_select(&mut self, idx: usize) {
        if idx >= self.scene.entities.len() {
            return;
        }
        toggle_selection_vec(&mut self.selected, &mut self.selection, idx);
        if !self.playing {
            self.options.selected = self.selected;
        }
        self.sync_anim_preview_target();
    }

    pub fn select_range_in_order(&mut self, ordered: &[usize], target: usize) {
        if target >= self.scene.entities.len() {
            return;
        }
        let anchor = self.selected.unwrap_or(target);
        select_range_vec(
            &mut self.selected,
            &mut self.selection,
            ordered,
            anchor,
            target,
        );
        if !self.playing {
            self.options.selected = self.selected;
        }
        self.sync_anim_preview_target();
    }

    pub fn select_all_visible(&mut self) {
        if self.playing {
            return;
        }
        self.selection = self
            .scene
            .entities
            .iter()
            .enumerate()
            .filter_map(|(i, e)| (!e.hidden).then_some(i))
            .collect();
        self.selected = self.selection.first().copied();
        self.options.selected = self.selected;
        self.sync_anim_preview_target();
    }

    pub fn clear_selection(&mut self) {
        self.selected = None;
        self.selection.clear();
        if !self.playing {
            self.options.selected = None;
        }
        self.sync_anim_preview_target();
    }

    fn sync_anim_preview_target(&mut self) {
        let new_mesh = self
            .selected
            .and_then(|i| self.scene.entities.get(i))
            .and_then(|e| e.mesh)
            .filter(|&mid| {
                self.scene
                    .meshes
                    .get(mid)
                    .is_some_and(|m| m.skeleton.is_some())
            });
        if self.anim_preview.entity != self.selected || self.anim_preview.mesh_id != new_mesh {
            self.anim_preview.playing = false;
            self.anim_preview.entity = self.selected;
            self.anim_preview.mesh_id = new_mesh;
            self.anim_preview.sequence = 0;
            self.anim_preview.time = 0.0;
            if let Some(mid) = new_mesh
                && let Some(skel) = self.scene.meshes.get(mid).and_then(|m| m.skeleton.as_ref())
            {
                self.anim_preview.looping = skel.sequences.first().is_none_or(|s| s.looping);
            }
        }
    }

    pub fn apply_anim_preview_pose(&mut self) {
        let Some(mid) = self.anim_preview.mesh_id else {
            return;
        };
        let Some(skel) = self
            .scene
            .meshes
            .get(mid)
            .and_then(|m| m.skeleton.as_ref())
            .cloned()
        else {
            return;
        };
        if skel.sequences.is_empty() {
            return;
        }
        let seq_idx = self.anim_preview.sequence.min(skel.sequences.len() - 1);
        let mut player = AnimPlayer::new(seq_idx, self.anim_preview.looping);
        player.time = self.anim_preview.time.max(0.0);
        let mats = player.sample_bone_matrices(&skel);
        let mesh = Arc::make_mut(&mut self.scene.meshes[mid]);
        mesh.bounds = skin_mesh(&skel, &mats, &mut mesh.vertices);
        mesh.version = mesh.version.wrapping_add(1);
    }

    pub fn reset_anim_preview_pose(&mut self) {
        self.anim_preview.playing = false;
        self.anim_preview.time = 0.0;
        let Some(mid) = self.anim_preview.mesh_id else {
            return;
        };
        let Some(skel) = self
            .scene
            .meshes
            .get(mid)
            .and_then(|m| m.skeleton.as_ref())
            .cloned()
        else {
            return;
        };
        let identity = vec![Mat4::IDENTITY; skel.bones.len()];
        let mesh = Arc::make_mut(&mut self.scene.meshes[mid]);
        mesh.bounds = skin_mesh(&skel, &identity, &mut mesh.vertices);
        mesh.version = mesh.version.wrapping_add(1);
    }

    fn update_anim_preview(&mut self, ctx: &egui::Context, dt: f32) {
        if self.playing || !self.anim_preview.playing {
            return;
        }
        let Some(mid) = self.anim_preview.mesh_id else {
            self.anim_preview.playing = false;
            return;
        };
        let Some(skel) = self
            .scene
            .meshes
            .get(mid)
            .and_then(|m| m.skeleton.as_ref())
            .cloned()
        else {
            self.anim_preview.playing = false;
            return;
        };
        if skel.sequences.is_empty() {
            self.anim_preview.playing = false;
            return;
        }
        let seq_idx = self.anim_preview.sequence.min(skel.sequences.len() - 1);
        let mut player = AnimPlayer::new(seq_idx, self.anim_preview.looping);
        player.time = self.anim_preview.time;
        player.rate = self.anim_preview.speed.clamp(0.05, 4.0);
        let finished = player.advance(dt, &skel);
        self.anim_preview.time = player.time;
        if finished {
            self.anim_preview.playing = false;
        }
        let mats = player.sample_bone_matrices(&skel);
        let mesh = Arc::make_mut(&mut self.scene.meshes[mid]);
        mesh.bounds = skin_mesh(&skel, &mats, &mut mesh.vertices);
        mesh.version = mesh.version.wrapping_add(1);
        ctx.request_repaint();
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
        let source = if let Some((backup, _, _)) = &self.edit_backup {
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
        let Some(transfer) = self
            .sim
            .as_mut()
            .and_then(|s| s.take_transition(&self.scene))
        else {
            return;
        };
        let next_name = transfer.destination.clone();
        if let Some((project, dir)) = self.project.as_ref() {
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
                    let mut sim = Simulation::start_with_settings(&self.scene, &settings);
                    sim.arrive(&self.scene, &transfer);
                    self.sim = Some(sim);
                    self.needs_upload = true;
                    self.play_level_changed = true;
                    self.log(format!("Переход в игре на уровень «{}»", self.scene.name));
                }
                Err(e) => self.log(format!("Ошибка загрузки уровня «{next_name}»: {e}")),
            }
            return;
        }

        // Also support live changelevel across mounted Source maps when no xproject is open!
        if !self.mounts.is_empty() {
            let wanted_bsp = format!("maps/{next_name}.bsp");
            let found = self.content_items.iter().find(|it| {
                it.eq_ignore_ascii_case(&wanted_bsp)
                    || Path::new(it)
                        .file_stem()
                        .is_some_and(|s| s.to_string_lossy().eq_ignore_ascii_case(&next_name))
                        && (it.ends_with(".bsp") || it.ends_with(".vmf"))
            });
            if let Some(asset) = found.cloned()
                && let Ok(fs) = self.build_temp_content()
                && let Ok(scene) = import::open(fs, &asset)
            {
                self.scene = scene;
                let mut sim = Simulation::start(&self.scene);
                sim.arrive(&self.scene, &transfer);
                self.sim = Some(sim);
                self.needs_upload = true;
                self.play_level_changed = true;
                self.log(format!("Переход в игре на карту «{asset}»"));
                return;
            }
        }
        self.log(format!(
            "Переход trigger_changelevel -> {next_name} (карта не найдена в проекте или контенте)"
        ));
    }

    pub fn active_camera(&self) -> Camera {
        if self.playing
            && let Some(sim) = &self.sim
        {
            sim.render_camera(self.scene.camera.fov)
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
            self.audio_out = None;
            self.edit_backup = None;
            self.cursor_locked = false;
        }
        self.scene = scene;
        self.scene_path = path;
        self.navigator = Default::default();
        if xsource::wild::Config::from_scene(&self.scene).is_some() {
            self.left_tab = LeftTab::Map;
            self.right_tab = RightTab::Scene;
        } else {
            self.left_tab = LeftTab::Hierarchy;
            self.right_tab = RightTab::Object;
        }
        self.selected = None;
        self.selection.clear();
        self.options.selected = None;
        self.selected_material = 0;
        self.anim_preview = AnimPreviewState::default();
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
                if let Some(root) = import::map_root(path)
                    && !self.mounts.contains(&root)
                {
                    self.mount_path(&root);
                }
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
        let source = if let Some((backup, _, _)) = &self.edit_backup {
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
                self.log(format!(
                    "Открыт ресурс: {asset} ({} объектов, {} треуг.)",
                    scene.entities.len(),
                    scene.triangles()
                ));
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
        let before = self.capture_snapshot();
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
        let spawn_pos = compute_spawn_position(&self.scene, 0.0, true, self.snap_step);
        let mut inserted = Vec::new();
        for mut e in imported.entities {
            e.mesh = e.mesh.map(|id| id + mesh_offset);
            e.material = e.material.map(|id| id + mat_offset);
            e.pos = spawn_pos;
            self.scene.entities.push(e);
            inserted.push(self.scene.entities.len() - 1);
        }
        self.selection = inserted.clone();
        self.selected = inserted.last().copied();
        self.options.selected = self.selected;
        self.sync_anim_preview_target();
        self.needs_upload = true;
        self.history.push(format!("Вставка {asset}"), before);
        self.log(format!("Вставлена модель: {asset}"));
    }

    pub fn spawn_preset(&mut self, preset: PresetId) {
        if self.playing {
            return;
        }
        let before = self.capture_snapshot();
        let (idx, label, added_mesh) =
            spawn_preset_into_scene(&mut self.scene, preset, &self.palette, self.snap_step);
        if added_mesh {
            self.needs_upload = true;
        }
        self.select_single(Some(idx));
        self.history.push(label.clone(), before);
        self.log(label);
    }

    pub fn copy_selected(&mut self) {
        if self.playing || self.selection.is_empty() {
            return;
        }
        let mut indices = self.selection.clone();
        indices.sort_unstable();
        self.clipboard = indices
            .into_iter()
            .filter_map(|i| self.scene.entities.get(i).cloned())
            .collect();
        self.log(format!(
            "Скопировано объектов в буфер: {}",
            self.clipboard.len()
        ));
    }

    pub fn paste_clipboard(&mut self) {
        if self.playing || self.clipboard.is_empty() {
            return;
        }
        let before = self.capture_snapshot();
        let offset = Vec3::new(
            self.snap_step.unwrap_or(32.0),
            self.snap_step.unwrap_or(32.0),
            0.0,
        );
        let added = paste_entities_into_scene(&mut self.scene, &self.clipboard, offset);
        self.selection = added.clone();
        self.selected = added.last().copied();
        self.options.selected = self.selected;
        self.sync_anim_preview_target();
        self.history
            .push(format!("Вставка ({} об.)", added.len()), before);
        self.log(format!("Вставлено объектов: {}", added.len()));
    }

    pub fn duplicate_selected(&mut self) {
        if self.playing || self.selection.is_empty() {
            return;
        }
        let before = self.capture_snapshot();
        let mut indices = self.selection.clone();
        indices.sort_unstable();
        let copies: Vec<Entity> = indices
            .into_iter()
            .filter_map(|i| self.scene.entities.get(i).cloned())
            .collect();
        let offset = Vec3::new(32.0, 32.0, 0.0);
        let added = paste_entities_into_scene(&mut self.scene, &copies, offset);
        self.selection = added.clone();
        self.selected = added.last().copied();
        self.options.selected = self.selected;
        self.sync_anim_preview_target();
        self.history
            .push(format!("Дублирование ({})", added.len()), before);
    }

    pub fn delete_selected(&mut self) {
        if self.playing || self.selection.is_empty() {
            return;
        }
        let before = self.capture_snapshot();
        let count = delete_entities_from_scene(&mut self.scene, &self.selection);
        if count > 0 {
            self.clear_selection();
            self.history.push(format!("Удаление ({count} об.)"), before);
        }
    }

    pub fn drop_selected_to_floor(&mut self) {
        if self.playing || self.selection.is_empty() {
            return;
        }
        let before = self.capture_snapshot();
        let moved = drop_entities_to_floor(&mut self.scene, &self.selection);
        if moved > 0 {
            self.history.push("Прижать к полу", before);
            self.log(format!("Прижато к полу объектов: {moved}"));
        } else {
            self.log("Под выбранными объектами не найдена поверхность");
        }
    }

    pub fn align_selected_to_grid(&mut self) {
        if self.playing || self.selection.is_empty() {
            return;
        }
        let step = self.snap_step.unwrap_or(16.0).max(1.0);
        let before = self.capture_snapshot();
        let mut changed = false;
        for &idx in &self.selection {
            if let Some(e) = self.scene.entities.get_mut(idx) {
                let snapped = snap_vec3(e.pos, step);
                if (snapped - e.pos).length_squared() > 1e-6 {
                    e.pos = snapped;
                    changed = true;
                }
            }
        }
        if changed {
            self.history
                .push(format!("Выравнивание по сетке ({step:.0})"), before);
        }
    }

    pub fn reset_selected_angles(&mut self) {
        if self.playing || self.selection.is_empty() {
            return;
        }
        let before = self.capture_snapshot();
        let mut changed = false;
        for &idx in &self.selection {
            if let Some(e) = self.scene.entities.get_mut(idx)
                && e.angles != Vec3::ZERO
            {
                e.angles = Vec3::ZERO;
                changed = true;
            }
        }
        if changed {
            self.history.push("Сброс углов", before);
        }
    }

    pub fn reset_selected_scale(&mut self) {
        if self.playing || self.selection.is_empty() {
            return;
        }
        let before = self.capture_snapshot();
        let mut changed = false;
        for &idx in &self.selection {
            if let Some(e) = self.scene.entities.get_mut(idx) {
                let target = if matches!(e.mesh, Some(0 | 1)) {
                    Vec3::splat(64.0)
                } else {
                    Vec3::ONE
                };
                if e.scale != target {
                    e.scale = target;
                    changed = true;
                }
            }
        }
        if changed {
            self.history.push("Сброс масштаба", before);
        }
    }

    pub fn apply_camera_preset(&mut self, preset: CameraPreset) {
        apply_camera_preset(&mut self.scene, &self.selection, preset);
    }

    pub fn apply_atmosphere_preset(&mut self, preset: AtmospherePreset) {
        if self.playing {
            return;
        }
        let before = self.capture_snapshot();
        let rt_avail = self.renderer.capabilities().ray_tracing;
        apply_atmosphere_to_scene(&mut self.scene, &mut self.options, preset, rt_avail);
        let title = AtmospherePreset::ALL
            .iter()
            .find(|(p, _)| *p == preset)
            .map_or("Атмосфера", |(_, n)| *n);
        self.history.push(format!("Пресет «{title}»"), before);
        self.log(format!("Применён пресет атмосферы «{title}»"));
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
        if let Some(label) =
            self.history
                .undo(&mut self.scene, &mut self.selected, &mut self.selection)
        {
            self.options.selected = self.selected;
            self.sync_anim_preview_target();
            self.needs_upload = true;
            self.log(format!("Отменено: {label}"));
        }
    }

    pub fn redo(&mut self) {
        if self.playing {
            return;
        }
        if let Some(label) =
            self.history
                .redo(&mut self.scene, &mut self.selected, &mut self.selection)
        {
            self.options.selected = self.selected;
            self.sync_anim_preview_target();
            self.needs_upload = true;
            self.log(format!("Повторено: {label}"));
        }
    }

    pub fn toggle_play(&mut self, ctx: &egui::Context) {
        if self.playing {
            self.stop_play(ctx);
        } else {
            self.start_play(ctx, None);
        }
    }

    pub fn start_play_from_camera(&mut self, ctx: &egui::Context) {
        if self.playing {
            self.stop_play(ctx);
        }
        let cam = self.scene.camera;
        self.start_play(ctx, Some(cam));
    }

    fn start_play(&mut self, ctx: &egui::Context, from_camera: Option<Camera>) {
        self.history.commit_drag(false);
        self.anim_preview.playing = false;
        self.edit_backup = Some((self.scene.clone(), self.selected, self.selection.clone()));
        self.play_level_changed = false;
        let settings = self
            .project
            .as_ref()
            .map(|(p, _)| p.settings)
            .unwrap_or_default();
        let mut sim = Simulation::start_with_settings(&self.scene, &settings);
        if let Some(cam) = from_camera {
            // Places player eyes exactly at the current editor camera position & look angles.
            sim.player_pos = cam.pos - Vec3::Z * STAND_EYE;
            sim.yaw = cam.yaw;
            sim.pitch = cam.pitch.clamp(-89.0, 89.0);
            sim.player_vel = Vec3::ZERO;
            if let Some(w) = &sim.wilderness {
                let p = xsource::sim::units::to_meters(sim.player_pos);
                let land = w.world.at(p.truncate());
                sim.noclip = p.z > land.h.max(land.water) + 1.;
            }
            sim.grounded = false;
        }
        self.profiler.sync_from_sim(&sim);
        self.sim = Some(sim);
        if self.ui_capture.is_none() {
            self.audio_out = Some(crate::audio_out::AudioOutput::new());
        }
        self.playing = true;
        self.options.selected = None;
        self.editor_grid = self.options.grid;
        self.options.grid = false;
        self.play_tools = false;
        if self.ui_capture.is_none() {
            ctx.send_viewport_cmd(ViewportCommand::CursorGrab(egui::CursorGrab::Locked));
            ctx.send_viewport_cmd(ViewportCommand::CursorVisible(false));
            self.cursor_locked = true;
        }
        if from_camera.is_some() {
            self.log("Запущена игра от текущей камеры (Esc или F5 — выход)");
        } else {
            self.log("Запущен режим игры (Esc или F5 — выход)");
        }
    }

    fn stop_play(&mut self, ctx: &egui::Context) {
        if let Some(sim) = &self.sim {
            self.profiler.sync_from_sim(sim);
        }
        self.playing = false;
        self.sim = None;
        self.audio_out = None;
        self.options.grid = self.editor_grid;
        self.play_tools = false;
        if let Some((backup, sel, selection)) = self.edit_backup.take() {
            self.scene = backup;
            self.selected = sel;
            self.selection = selection;
            self.options.selected = sel;
            self.sync_anim_preview_target();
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
    }

    fn update_play(&mut self, ctx: &egui::Context, dt: f32) {
        if self.ui_capture.is_some() && xsource::sim::motion::is_lab(&self.scene) {
            return;
        }
        if (self.sim.as_ref().is_some_and(|s| s.health <= 0.)
            && ctx.input(|i| i.key_pressed(Key::Enter)))
            || (!self.play_tools
                && ctx.input(|i| i.key_pressed(Key::R))
                && xsource::sim::motion::is_lab(&self.scene))
        {
            self.stop_play(ctx);
            self.start_play(ctx, None);
            return;
        }
        let Some(sim) = self.sim.as_mut() else {
            return;
        };
        if self.ui_capture.is_none()
            && ctx.input(|i| i.key_pressed(Key::Tab))
            && !ctx.text_edit_focused()
        {
            self.play_tools = !self.play_tools;
            self.cursor_locked = !self.play_tools;
            ctx.send_viewport_cmd(ViewportCommand::CursorGrab(if self.cursor_locked {
                egui::CursorGrab::Locked
            } else {
                egui::CursorGrab::None
            }));
            ctx.send_viewport_cmd(ViewportCommand::CursorVisible(!self.cursor_locked));
        }
        let mut yaw = sim.yaw;
        let mut pitch = sim.pitch;
        let mut input = PlayerInput::default();
        ctx.input(|i| {
            if self.play_tools {
                return;
            }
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
            crate::play_hud::read_actions(i, &mut input);
            crate::play_hud::walk_controls(i, &self.scene, sim);
            input.toggle_noclip = i.key_pressed(Key::V);
            if i.key_pressed(Key::F) {
                self.options.flashlight = !self.options.flashlight;
            }
        });
        input.yaw = yaw;
        input.pitch = pitch;
        if ctx.input(|i| i.key_pressed(Key::Enter)) && sim.in_cutscene_camera() {
            sim.skip_cinematic(&mut self.scene);
            input.yaw = sim.yaw;
            input.pitch = sim.pitch;
        }
        sim.step(&mut self.scene, input, dt);
        if let Some(out) = self.audio_out.as_mut() {
            let cam = sim.camera(self.scene.camera.fov);
            out.pump(sim, &self.scene, &cam);
        }
        self.profiler.sync_from_sim(sim);
        self.handle_play_changelevel();
        ctx.request_repaint();
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let editing = ctx.text_edit_focused();
        let rmb = ctx.input(|i| i.pointer.secondary_down());
        let action = ctx.input(|i| {
            i.events
                .iter()
                .find_map(|e| shortcut(e, editing, self.playing, rmb))
        });
        match action {
            Some(Shortcut::Play) => self.toggle_play(ctx),
            Some(Shortcut::PlayFromCamera) => self.start_play_from_camera(ctx),
            Some(Shortcut::Undo) => self.undo(),
            Some(Shortcut::Redo) => self.redo(),
            Some(Shortcut::Open) => self.open_file_dialog(),
            Some(Shortcut::Save(copy)) => self.save_scene(copy),
            Some(Shortcut::Copy) => self.copy_selected(),
            Some(Shortcut::Paste) => self.paste_clipboard(),
            Some(Shortcut::Duplicate) => self.duplicate_selected(),
            Some(Shortcut::SelectAll) => self.select_all_visible(),
            Some(Shortcut::Snap) => self.align_selected_to_grid(),
            Some(Shortcut::Drop) => self.drop_selected_to_floor(),
            Some(Shortcut::Delete) => self.delete_selected(),
            Some(Shortcut::Focus) => self.focus_selected(),
            Some(Shortcut::Grid) => self.options.grid = !self.options.grid,
            Some(Shortcut::SwitchSpace) => {
                self.gizmo.space = match self.gizmo.space {
                    GizmoSpace::World => GizmoSpace::Local,
                    GizmoSpace::Local => GizmoSpace::World,
                };
            }
            Some(Shortcut::Tool(tool)) => self.gizmo.tool = tool,
            None => {}
        }
    }

    fn update_title(&self, ctx: &egui::Context) {
        let dirty = if self.history.is_dirty() { " *" } else { "" };
        let mode = if self.playing { " [Игра]" } else { "" };
        let name = self
            .scene_path
            .as_deref()
            .and_then(Path::file_name)
            .and_then(|file| file.to_str())
            .unwrap_or(&self.scene.name);
        ctx.send_viewport_cmd(ViewportCommand::Title(format!(
            "Xsource Studio — {name}{dirty}{mode}"
        )));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shortcut {
    Play,
    PlayFromCamera,
    Undo,
    Redo,
    Open,
    Save(bool),
    Copy,
    Paste,
    Duplicate,
    SelectAll,
    Snap,
    Drop,
    Delete,
    Focus,
    Grid,
    SwitchSpace,
    Tool(viewport::Tool),
}

fn shortcut(event: &egui::Event, editing: bool, playing: bool, rmb: bool) -> Option<Shortcut> {
    // Modifiers can be released before the end of a frame. Use the state at
    // key-down, including the clipboard events translated by egui-winit.
    let (key, modifiers) = match event {
        egui::Event::Key {
            key,
            pressed: true,
            repeat: false,
            modifiers,
            ..
        } => (*key, *modifiers),
        egui::Event::Copy if !editing && !playing => return Some(Shortcut::Copy),
        egui::Event::Paste(_) | egui::Event::PasteImage(_) if !editing && !playing => {
            return Some(Shortcut::Paste);
        }
        _ => return None,
    };
    if key == Key::F5 {
        return Some(if modifiers.shift && !playing {
            Shortcut::PlayFromCamera
        } else {
            Shortcut::Play
        });
    }
    if playing {
        return (key == Key::Escape).then_some(Shortcut::Play);
    }
    if editing || modifiers.alt {
        return None;
    }
    Some(match (modifiers.command, modifiers.shift, key) {
        (true, false, Key::Z) => Shortcut::Undo,
        (true, _, Key::Y) | (true, true, Key::Z) => Shortcut::Redo,
        (true, false, Key::O) => Shortcut::Open,
        (true, shift, Key::S) => Shortcut::Save(shift),
        (true, false, Key::C) => Shortcut::Copy,
        (true, false, Key::V) => Shortcut::Paste,
        (true, false, Key::D) => Shortcut::Duplicate,
        (true, false, Key::A) => Shortcut::SelectAll,
        (true, true, Key::G) => Shortcut::Snap,
        (false, _, Key::End) => Shortcut::Drop,
        (false, _, Key::Delete) => Shortcut::Delete,
        (false, _, Key::F) => Shortcut::Focus,
        (false, false, Key::G) => Shortcut::Grid,
        (false, _, Key::L) if !rmb => Shortcut::SwitchSpace,
        (false, _, Key::Q) if !rmb => Shortcut::Tool(viewport::Tool::Select),
        (false, _, Key::W) if !rmb => Shortcut::Tool(viewport::Tool::Move),
        (false, _, Key::E) if !rmb => Shortcut::Tool(viewport::Tool::Rotate),
        (false, _, Key::R) if !rmb => Shortcut::Tool(viewport::Tool::Scale),
        _ => return None,
    })
}

pub fn toggle_selection_vec(selected: &mut Option<usize>, selection: &mut Vec<usize>, idx: usize) {
    if let Some(pos) = selection.iter().position(|&x| x == idx) {
        selection.remove(pos);
        if *selected == Some(idx) {
            *selected = selection.last().copied();
        }
    } else {
        selection.push(idx);
        selection.sort_unstable();
        selection.dedup();
        *selected = Some(idx);
    }
}

pub fn select_range_vec(
    selected: &mut Option<usize>,
    selection: &mut Vec<usize>,
    ordered: &[usize],
    anchor: usize,
    target: usize,
) {
    let a_pos = ordered.iter().position(|&x| x == anchor);
    let t_pos = ordered.iter().position(|&x| x == target);
    if let (Some(a), Some(t)) = (a_pos, t_pos) {
        let (lo, hi) = if a <= t { (a, t) } else { (t, a) };
        selection.clear();
        for &id in &ordered[lo..=hi] {
            if !selection.contains(&id) {
                selection.push(id);
            }
        }
        selection.sort_unstable();
        *selected = Some(target);
    } else {
        selection.clear();
        selection.push(target);
        *selected = Some(target);
    }
}

pub fn paste_entities_into_scene(scene: &mut Scene, source: &[Entity], offset: Vec3) -> Vec<usize> {
    let mut added = Vec::with_capacity(source.len());
    for orig in source {
        let mut copy = orig.clone();
        copy.name = format!("{} (копия)", copy.name);
        copy.pos += offset;
        if let Some((_, tn)) = copy
            .properties
            .iter_mut()
            .find(|(k, _)| k.eq_ignore_ascii_case("targetname"))
            && !tn.trim().is_empty()
        {
            *tn = format!("{tn}_copy");
        }
        scene.entities.push(copy);
        added.push(scene.entities.len() - 1);
    }
    added
}

pub fn delete_entities_from_scene(scene: &mut Scene, selection: &[usize]) -> usize {
    let mut indices: Vec<usize> = selection
        .iter()
        .copied()
        .filter(|&i| i < scene.entities.len())
        .collect();
    indices.sort_unstable();
    indices.dedup();
    let count = indices.len();
    for idx in indices.into_iter().rev() {
        scene.entities.remove(idx);
    }
    count
}

pub fn apply_atmosphere_to_scene(
    scene: &mut Scene,
    options: &mut Options,
    preset: AtmospherePreset,
    rt_avail: bool,
) {
    let sun_dir = |elev_deg: f32, azim_deg: f32| -> Vec3 {
        let e = elev_deg.to_radians();
        let a = azim_deg.to_radians();
        Vec3::new(e.cos() * a.cos(), e.cos() * a.sin(), e.sin()).normalize()
    };
    match preset {
        AtmospherePreset::Day => {
            scene.sun = sun_dir(48.0, -38.0);
            scene.sunlight = 2.5;
            scene.haze = 0.00007;
            options.exposure = 1.05;
        }
        AtmospherePreset::SunsetCity17 => {
            scene.sun = sun_dir(14.0, 142.0);
            scene.sunlight = 2.15;
            scene.haze = 0.00028;
            options.exposure = 1.15;
        }
        AtmospherePreset::Night => {
            scene.sun = sun_dir(28.0, -130.0);
            scene.sunlight = 0.42;
            scene.haze = 0.00038;
            options.exposure = 0.85;
        }
        AtmospherePreset::StudioRtx => {
            scene.sun = sun_dir(56.0, -52.0);
            scene.sunlight = 2.85;
            scene.haze = 0.00002;
            options.exposure = 1.0;
            if rt_avail {
                options.rtx_shadows = true;
                options.rtx_reflections = true;
                options.rtx_gi = true;
                if options.upscale == UpscaleMode::Off {
                    options.upscale = UpscaleMode::TaauNative;
                }
            }
        }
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
            self.profiler.push_frame(dt);
        }

        self.handle_shortcuts(&ctx);
        if self.playing {
            self.update_play(&ctx, dt);
        } else {
            self.update_anim_preview(&ctx, dt);
        }
        self.update_title(&ctx);

        egui::Panel::top("top_bar")
            .frame(theme::dock_frame(ui.style()))
            .show(ui, |ui| panels::top_bar(self, ui));

        egui::Panel::bottom("workspace_status")
            .frame(theme::dock_frame(ui.style()).inner_margin(egui::Margin::symmetric(10, 3)))
            .show(ui, |ui| crate::workspace::status(self, ui));
        let mut show_bottom = self.show_bottom;
        egui::Panel::bottom("bottom_panel")
            .frame(theme::dock_frame(ui.style()))
            .resizable(true)
            .default_size(152.0)
            .min_size(120.0)
            .show_collapsible(ui, &mut show_bottom, |ui| panels::bottom_panel(self, ui));
        self.show_bottom = show_bottom;

        let mut show_left = self.show_left;
        egui::Panel::left("hierarchy")
            .frame(theme::dock_frame(ui.style()))
            .resizable(true)
            .default_size(247.0)
            .min_size(190.0)
            .show_collapsible(ui, &mut show_left, |ui| panels::left_panel(self, ui));
        self.show_left = show_left;

        let mut show_right = self.show_right;
        egui::Panel::right("inspector")
            .frame(theme::dock_frame(ui.style()))
            .resizable(true)
            .default_size(330.0)
            .min_size(240.0)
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
    let (wgpu_options, ngx) = crate::graphics_device::configuration()?;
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
        Box::new(move |cc| Ok(Box::new(StudioApp::new(cc, scene, &args_owned, ngx)?))),
    )
    .map_err(|e| anyhow::anyhow!("Ошибка запуска Xsource Studio: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_use_event_modifiers_and_respect_editing() {
        let press = |key, command, shift| egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers {
                command,
                shift,
                ..Default::default()
            },
        };
        let edit = |e| shortcut(&e, false, false, false);
        assert_eq!(edit(press(Key::Z, true, false)), Some(Shortcut::Undo));
        assert_eq!(edit(press(Key::Z, true, true)), Some(Shortcut::Redo));
        assert_eq!(edit(press(Key::Y, true, false)), Some(Shortcut::Redo));
        assert_eq!(edit(press(Key::S, true, true)), Some(Shortcut::Save(true)));
        assert_eq!(edit(press(Key::O, true, false)), Some(Shortcut::Open));
        assert_eq!(edit(egui::Event::Copy), Some(Shortcut::Copy));
        assert_eq!(edit(egui::Event::Paste("a".into())), Some(Shortcut::Paste));
        assert_eq!(shortcut(&egui::Event::Copy, true, false, false), None);
        assert_eq!(
            shortcut(&press(Key::Z, true, false), true, false, false),
            None
        );
        assert_eq!(
            shortcut(&press(Key::W, false, false), false, false, true),
            None
        );
        assert_eq!(
            shortcut(&press(Key::Delete, false, false), false, true, false),
            None
        );
        assert_eq!(
            shortcut(&press(Key::Escape, false, false), false, true, false),
            Some(Shortcut::Play)
        );
    }

    #[test]
    fn multi_select_toggle_and_range_work() {
        let mut selected = Some(1);
        let mut selection = vec![1];
        toggle_selection_vec(&mut selected, &mut selection, 3);
        assert_eq!(selection, vec![1, 3]);
        assert_eq!(selected, Some(3));

        toggle_selection_vec(&mut selected, &mut selection, 3);
        assert_eq!(selection, vec![1]);
        assert_eq!(selected, Some(1));

        let ordered = vec![0, 1, 2, 3, 4];
        select_range_vec(&mut selected, &mut selection, &ordered, 1, 4);
        assert_eq!(selection, vec![1, 2, 3, 4]);
        assert_eq!(selected, Some(4));
    }

    #[test]
    fn paste_and_batch_delete_preserve_scene_integrity() {
        let mut scene = Scene::empty_level();
        let initial = scene.entities.len();
        let clip = scene.entities.clone();
        let added = paste_entities_into_scene(&mut scene, &clip, Vec3::new(32.0, 0.0, 0.0));
        assert_eq!(added.len(), initial);
        assert_eq!(scene.entities.len(), initial * 2);

        let removed = delete_entities_from_scene(&mut scene, &added);
        assert_eq!(removed, initial);
        assert_eq!(scene.entities.len(), initial);
        scene.validate().expect("scene valid after paste/delete");
    }

    #[test]
    fn atmosphere_presets_set_valid_sun_and_rtx() {
        let mut scene = Scene::empty_level();
        let mut opts = Options::default();
        for (preset, _) in AtmospherePreset::ALL {
            apply_atmosphere_to_scene(&mut scene, &mut opts, preset, true);
            assert!((scene.sun.length() - 1.0).abs() < 1e-4);
            assert!(scene.sunlight > 0.0);
        }
        assert!(opts.rtx_enabled());
    }
}

#[cfg(test)]
mod session_tests;
