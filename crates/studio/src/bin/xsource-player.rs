//! Standalone Xsource game runtime (no editor UI) with HL2-ready HUD, Pause RTX/TAAU & level selector.
#[path = "../audio_out.rs"]
mod audio_out;
#[path = "../play_hud.rs"]
mod play_hud;

use anyhow::{Context, Result, bail, ensure};
use eframe::egui::{
    self, Color32, CornerRadius, FontId, Key, Pos2, Rect, RichText, ScrollArea, Stroke,
    ViewportCommand, Visuals,
};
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
    Scene, import,
    project::{GameSettings, PROJECT_FILE, Project},
    sim::{PlayerInput, Simulation},
};
use xsource_renderer::{Options, Renderer, Stats, UpscaleMode};

#[derive(Clone)]
struct Args {
    target: Option<PathBuf>,
    mounts: Vec<PathBuf>,
    level: Option<String>,
    size: [u32; 2],
    rtx: bool,
    start_paused: bool,
    telemetry: bool,
    rtx_relight: bool,
    upscale: Option<UpscaleMode>,
    ui_capture: Option<PathBuf>,
}

impl Default for Args {
    fn default() -> Self {
        Self {
            target: None,
            mounts: Vec::new(),
            level: None,
            size: [1440, 900],
            rtx: false,
            start_paused: false,
            telemetry: false,
            rtx_relight: false,
            upscale: None,
            ui_capture: None,
        }
    }
}

fn parse_args() -> Result<Args> {
    let mut a = Args::default();
    let mut iter = std::env::args().skip(1);
    while let Some(arg) = iter.next() {
        let mut value = || {
            iter.next()
                .with_context(|| format!("{arg} требует значение"))
        };
        match arg.as_str() {
            "--mount" => a.mounts.push(value()?.into()),
            "--level" => a.level = Some(value()?),
            "--paused" => a.start_paused = true,
            "--stats" => a.telemetry = true,
            "--rtx" => a.rtx = true,
            "--rtx-relight" => {
                a.rtx = true;
                a.rtx_relight = true;
            }
            "--upscale" => {
                let mode = value()?;
                a.upscale = Some(UpscaleMode::from_cli(&mode).context(
                    "Используйте --upscale off|native|quality|balanced|performance|ultra",
                )?);
            }
            "--ui-capture" => a.ui_capture = Some(value()?.into()),
            "--size" => {
                let text = value()?;
                let (w, h) = text
                    .split_once('x')
                    .context("Используйте --size 1920x1080")?;
                a.size = [w.parse()?, h.parse()?];
                ensure!(
                    a.size.iter().all(|&s| (64..=8192).contains(&s)),
                    "Некорректный размер окна"
                );
            }
            "-h" | "--help" => {
                println!(
                    "Xsource Player {} | Rust + wgpu\nxsource-player [PROJECT_OR_SCENE_OR_GAME_DIR] [--paused] [--stats] [--mount GAME_DIR] [--level ID] [--rtx] [--rtx-relight] [--upscale MODE] [--size WxH] [--ui-capture FILE.png]",
                    env!("CARGO_PKG_VERSION")
                );
                std::process::exit(0);
            }
            _ if !arg.starts_with('-') && a.target.is_none() => a.target = Some(arg.into()),
            _ => bail!("Неизвестный аргумент: {arg}"),
        }
    }
    if let Some(target) = a.target.clone() {
        if let Some(root) = import::map_root(&target) {
            if !a.mounts.contains(&root) {
                a.mounts.insert(0, root);
            }
        } else if target.is_dir()
            && !target.join(PROJECT_FILE).exists()
            && target.join("maps").is_dir()
            || target.is_file()
                && target
                    .file_name()
                    .is_some_and(|f| f.eq_ignore_ascii_case("gameinfo.txt"))
        {
            let root = if target.is_dir() {
                target
            } else {
                target.parent().context("Укажите папку игры")?.to_owned()
            };
            a.mounts.insert(0, root);
            a.target = None;
            if a.level.is_none() {
                a.level = Some(String::new());
            }
        }
    }
    Ok(a)
}

fn named_map<'a>(maps: &'a [String], name: &str) -> Option<&'a String> {
    let key = name.trim().replace('\\', "/");
    maps.iter()
        .find(|m| m.eq_ignore_ascii_case(&key))
        .or_else(|| {
            maps.iter()
                .find(|m| m.eq_ignore_ascii_case(&format!("maps/{key}.bsp")))
        })
        .or_else(|| {
            maps.iter().find(|m| {
                Path::new(m)
                    .file_stem()
                    .is_some_and(|stem| stem.eq_ignore_ascii_case(&key))
            })
        })
}

type LoadedProject = (Project, PathBuf);

fn discover_initial(args: &Args) -> Result<(Option<LoadedProject>, Scene, usize, Vec<String>)> {
    let mut mounted_maps = Vec::new();
    if !args.mounts.is_empty() {
        let mut fs = import::Content::default();
        for m in &args.mounts {
            fs.mount(m)?;
        }
        mounted_maps = fs
            .list()
            .into_iter()
            .filter(|s| s.ends_with(".bsp") || s.ends_with(".vmf"))
            .collect();
        if args.target.is_none()
            && let Some(wanted) = &args.level
        {
            let selected = if wanted.is_empty() {
                mounted_maps
                    .iter()
                    .find(|m| !m.starts_with("maps/background") && !m.starts_with("maps/credits"))
                    .or(mounted_maps.first())
            } else {
                named_map(&mounted_maps, wanted)
            }
            .context("Карта не найдена в подключённых каталогах")?;
            let scene = import::open(fs, selected)?;
            return Ok((None, scene, 0, mounted_maps));
        }
    }

    let target = args.target.clone().or_else(|| {
        let exe_manifest = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join(PROJECT_FILE)));
        if let Some(p) = exe_manifest
            && p.is_file()
        {
            return Some(p);
        }
        let cwd_manifest = PathBuf::from(PROJECT_FILE);
        cwd_manifest.is_file().then_some(cwd_manifest)
    });

    let Some(path) = target else {
        return Ok((None, xsource::demo(), 0, mounted_maps));
    };

    if path.is_dir()
        || path
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case(PROJECT_FILE))
        || path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("json"))
    {
        let (project, dir) = Project::load(&path)?;
        let wanted = args.level.as_deref().unwrap_or(&project.start_level);
        let idx = project
            .levels
            .iter()
            .position(|l| l.id.eq_ignore_ascii_case(wanted))
            .unwrap_or(0);
        let scene_path = project.level_path(&dir, &project.levels[idx].scene_file)?;
        let scene = Scene::load(&scene_path)?;
        return Ok((Some((project, dir)), scene, idx, mounted_maps));
    }

    let scene = if path.is_file() {
        import::load(&path, &args.mounts)?
    } else {
        let mut fs = import::Content::default();
        for m in &args.mounts {
            fs.mount(m)?;
        }
        import::open(fs, &path.to_string_lossy())?
    };
    Ok((None, scene, 0, mounted_maps))
}

struct PlayerApp {
    render_state: egui_wgpu::RenderState,
    renderer: Renderer,
    tex_id: egui::TextureId,
    gpu_name: String,

    project: Option<(Project, PathBuf)>,
    mounts: Vec<PathBuf>,
    mounted_maps: Vec<String>,
    map_search: String,
    level_idx: usize,
    settings: GameSettings,
    scene: Scene,
    original: Scene,
    checkpoint: Option<(Scene, Simulation)>,
    entry: Option<xsource::sim::Transition>,
    telemetry: bool,
    sim: Simulation,
    audio_out: Option<audio_out::AudioOutput>,
    options: Options,
    stats: Stats,

    paused: bool,
    cursor_locked: bool,
    notice: Option<(String, Instant)>,

    frame_ms: f32,
    fps: f32,
    last_frame: Instant,
    start_time: Instant,

    ui_capture: Option<PathBuf>,
    frame_count: u32,
    capture_sent: bool,
    capture_done: Arc<AtomicBool>,
    capture_error: Arc<Mutex<Option<String>>>,
}

impl PlayerApp {
    fn new(
        cc: &eframe::CreationContext<'_>,
        project: Option<(Project, PathBuf)>,
        mut scene: Scene,
        level_idx: usize,
        mounted_maps: Vec<String>,
        args: &Args,
    ) -> std::result::Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        let mut visuals = Visuals::dark();
        visuals.panel_fill = Color32::from_rgb(0x1b, 0x1f, 0x24);
        visuals.window_fill = Color32::from_rgb(0x23, 0x28, 0x30);
        visuals.window_stroke = Stroke::new(1.0, Color32::from_rgb(0x32, 0x39, 0x44));
        visuals.window_corner_radius = CornerRadius::same(6);
        cc.egui_ctx.set_visuals(visuals);

        let render_state = cc
            .wgpu_render_state
            .clone()
            .ok_or("Требуется wgpu backend для Xsource Player")?;
        let info = render_state.adapter.get_info();
        let gpu_name = info.name.clone();
        let mut renderer = Renderer::new(&render_state.device, &render_state.queue, &info);

        let settings = project
            .as_ref()
            .map(|(p, _)| p.settings)
            .unwrap_or_default();
        scene.camera.fov = settings.fov;
        let rt_avail = renderer.capabilities().ray_tracing;
        let rtx_on = args.rtx && rt_avail;
        let upscale = args.upscale.unwrap_or(if rtx_on {
            UpscaleMode::TaauNative
        } else {
            UpscaleMode::Off
        });
        let options = Options {
            shadows: settings.shadows,
            ao: settings.ao,
            aa: settings.aa,
            exposure: settings.exposure,
            rtx_shadows: rtx_on,
            rtx_reflections: rtx_on,
            rtx_gi: rtx_on,
            rtx_relight: rtx_on && args.rtx_relight,
            upscale,
            ..Default::default()
        };

        renderer.resize_scaled([800, 600], options.upscale);
        renderer.upload(&scene)?;
        let tex_id = render_state.renderer.write().register_native_texture(
            &render_state.device,
            renderer.view(),
            wgpu::FilterMode::Linear,
        );

        let sim = Simulation::start_with_settings(&scene, &settings);
        let audio_out = args.ui_capture.is_none().then(audio_out::AudioOutput::new);

        let mut cursor_locked = false;
        if args.ui_capture.is_none() && !args.start_paused {
            cc.egui_ctx
                .send_viewport_cmd(ViewportCommand::CursorGrab(egui::CursorGrab::Locked));
            cc.egui_ctx
                .send_viewport_cmd(ViewportCommand::CursorVisible(false));
            cursor_locked = true;
        }

        let title = project
            .as_ref()
            .map(|(p, _)| format!("{} — {}", p.name, scene.name))
            .unwrap_or_else(|| format!("Xsource Player — {}", scene.name));
        cc.egui_ctx.send_viewport_cmd(ViewportCommand::Title(title));

        Ok(Self {
            render_state,
            renderer,
            tex_id,
            gpu_name,
            project,
            mounts: args.mounts.clone(),
            mounted_maps,
            map_search: String::new(),
            level_idx,
            settings,
            original: scene.clone(),
            checkpoint: None,
            entry: None,
            telemetry: args.telemetry,
            scene,
            sim,
            audio_out,
            options,
            stats: Stats::default(),
            paused: args.start_paused,
            cursor_locked,
            notice: None,
            frame_ms: 0.0,
            fps: 0.0,
            last_frame: Instant::now(),
            start_time: Instant::now(),
            ui_capture: args.ui_capture.clone(),
            frame_count: 0,
            capture_sent: false,
            capture_done: Arc::new(AtomicBool::new(false)),
            capture_error: Arc::new(Mutex::new(None)),
        })
    }

    fn set_paused(&mut self, ctx: &egui::Context, paused: bool) {
        self.paused = paused;
        if self.ui_capture.is_some() {
            return;
        }
        if paused && self.cursor_locked {
            ctx.send_viewport_cmd(ViewportCommand::CursorGrab(egui::CursorGrab::None));
            ctx.send_viewport_cmd(ViewportCommand::CursorVisible(true));
            self.cursor_locked = false;
        } else if !paused && !self.cursor_locked {
            ctx.send_viewport_cmd(ViewportCommand::CursorGrab(egui::CursorGrab::Locked));
            ctx.send_viewport_cmd(ViewportCommand::CursorVisible(false));
            self.cursor_locked = true;
        }
    }

    fn replace_level(
        &mut self,
        ctx: &egui::Context,
        result: Result<Scene>,
        idx: Option<usize>,
        transfer: Option<xsource::sim::Transition>,
    ) {
        let result = result.and_then(|mut scene| {
            scene.camera.fov = self.settings.fov;
            self.renderer.upload(&scene)?;
            Ok(scene)
        });
        let mut scene = match result {
            Ok(s) => s,
            Err(e) => {
                self.notice = Some((format!("Ошибка загрузки карты — {e:#}"), Instant::now()));
                return;
            }
        };
        let mut sim = Simulation::start_with_settings(&scene, &self.settings);
        sim.audio.master_volume = self.sim.audio.master_volume;
        if let Some(t) = &transfer {
            sim.arrive(&scene, t);
        }
        if let Some(i) = idx {
            self.level_idx = i;
        }
        let title = if idx.is_some() {
            self.project
                .as_ref()
                .map(|(p, _)| p.name.as_str())
                .unwrap_or("Xsource Player")
        } else {
            "Xsource Player"
        };
        self.original = scene.clone();
        self.checkpoint = None;
        self.entry = transfer;
        // Allocate per-entity animated mesh slots before the first viewport frame.
        sim.step(
            &mut scene,
            PlayerInput {
                yaw: sim.yaw,
                pitch: sim.pitch,
                ..Default::default()
            },
            0.,
        );
        self.scene = scene;
        self.sim = sim;
        self.notice = Some((format!("Загружено — {}", self.scene.name), Instant::now()));
        ctx.send_viewport_cmd(ViewportCommand::Title(format!(
            "{title} — {}",
            self.scene.name
        )));
        self.last_frame = Instant::now();
    }

    fn load_level_index(
        &mut self,
        ctx: &egui::Context,
        idx: usize,
        transfer: Option<xsource::sim::Transition>,
    ) {
        let Some((project, dir)) = self.project.as_ref() else {
            return;
        };
        let Some(entry) = project.levels.get(idx) else {
            return;
        };
        let result = project
            .level_path(dir, &entry.scene_file)
            .and_then(|p| Scene::load(&p));
        self.replace_level(ctx, result, Some(idx), transfer);
    }
    fn load_mounted_map(
        &mut self,
        ctx: &egui::Context,
        asset: &str,
        transfer: Option<xsource::sim::Transition>,
    ) {
        let result = (|| {
            let mut fs = import::Content::default();
            for m in &self.mounts {
                fs.mount(m)?;
            }
            import::open(fs, asset)
        })();
        self.replace_level(ctx, result, None, transfer);
    }
    fn restart_level(&mut self, ctx: &egui::Context) {
        self.replace_level(ctx, Ok(self.original.clone()), None, self.entry.clone());
    }
    fn quick_save(&mut self) {
        if self.sim.health <= 0. {
            return;
        }
        self.checkpoint = Some((self.scene.clone(), self.sim.clone()));
        self.notice = Some((
            "Точка возврата создана до выхода с карты".into(),
            Instant::now(),
        ));
    }
    fn quick_load(&mut self) {
        let Some((s, sim)) = self.checkpoint.as_ref() else {
            self.notice = Some((
                "Сначала создайте точку возврата клавишей F5".into(),
                Instant::now(),
            ));
            return;
        };
        if let Err(e) = self.renderer.upload(s) {
            self.notice = Some((format!("Ошибка восстановления — {e}"), Instant::now()));
            return;
        }
        let volume = self.sim.audio.master_volume;
        self.scene = s.clone();
        self.sim = sim.clone();
        self.sim.audio.master_volume = volume;
        self.notice = Some(("Состояние восстановлено".into(), Instant::now()));
        self.last_frame = Instant::now();
    }

    fn handle_changelevel(&mut self, ctx: &egui::Context) {
        let Some(transfer) = self.sim.take_transition(&self.scene) else {
            return;
        };
        let next_name = &transfer.destination;
        let found = self.project.as_ref().and_then(|(p, _)| {
            p.levels.iter().position(|l| {
                l.id.eq_ignore_ascii_case(next_name)
                    || l.title.eq_ignore_ascii_case(next_name)
                    || l.source_map.as_deref().is_some_and(|m| {
                        Path::new(m)
                            .file_stem()
                            .is_some_and(|s| s.eq_ignore_ascii_case(next_name))
                    })
            })
        });
        if let Some(idx) = found {
            self.load_level_index(ctx, idx, Some(transfer));
        } else if let Some(asset) = named_map(&self.mounted_maps, next_name).cloned() {
            self.load_mounted_map(ctx, &asset, Some(transfer));
        } else {
            self.notice = Some((format!("Карта «{next_name}» не найдена"), Instant::now()));
        }
    }
}

impl eframe::App for PlayerApp {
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

        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.set_paused(&ctx, !self.paused);
        }

        if ctx.input(|i| i.key_pressed(Key::F1)) {
            self.telemetry = !self.telemetry;
        }
        if ctx.input(|i| i.key_pressed(Key::F11)) {
            let full = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(!full));
        }
        if !self.paused
            && self.ui_capture.is_none()
            && !ctx.input(|i| i.focused)
            && self.frame_count > 5
        {
            self.set_paused(&ctx, true);
        }
        if !self.paused {
            if self.sim.health <= 0. && ctx.input(|i| i.key_pressed(Key::Enter)) {
                self.restart_level(&ctx);
            }
            if ctx.input(|i| i.key_pressed(Key::F)) {
                self.options.flashlight = !self.options.flashlight;
            }
            if ctx.input(|i| i.key_pressed(Key::F5)) {
                self.quick_save();
            }
            if ctx.input(|i| i.key_pressed(Key::F9)) {
                self.quick_load();
            }
            let mut yaw = self.sim.yaw;
            let mut pitch = self.sim.pitch;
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
                play_hud::read_actions(i, &mut input);
                input.toggle_noclip = i.key_pressed(Key::V);
            });
            input.yaw = yaw;
            input.pitch = pitch;
            if ctx.input(|i| i.key_pressed(Key::Enter)) && self.sim.in_cutscene_camera() {
                self.sim.release_camera();
                self.sim.allow_cameras = false;
            }
            self.sim.step(&mut self.scene, input, dt);
            if let Some(out) = self.audio_out.as_mut() {
                let cam = self.sim.camera(self.settings.fov);
                out.pump(&mut self.sim, &self.scene, &cam);
            }
            self.handle_changelevel(&ctx);
        }

        egui::CentralPanel::no_frame().show(ui, |ui| {
            let avail = ui.available_size();
            let size = egui::vec2(avail.x.max(64.0), avail.y.max(64.0));
            let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
            let ppp = ctx.pixels_per_point();
            let px_w = (rect.width() * ppp).round().clamp(64.0, 8192.0) as u32;
            let px_h = (rect.height() * ppp).round().clamp(64.0, 8192.0) as u32;
            if self
                .renderer
                .resize_scaled([px_w, px_h], self.options.upscale)
            {
                self.render_state
                    .renderer
                    .write()
                    .update_egui_texture_from_wgpu_texture(
                        &self.render_state.device,
                        self.renderer.view(),
                        wgpu::FilterMode::Linear,
                        self.tex_id,
                    );
            }

            let cam = self.sim.camera(self.settings.fov);
            self.options.time = self.start_time.elapsed().as_secs_f32();
            self.stats = self.renderer.draw(&self.scene, &cam, self.options);

            let painter = ui.painter_at(rect);
            painter.image(
                self.tex_id,
                rect,
                Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );

            play_hud::draw_play_hud(
                &painter,
                rect,
                &self.scene,
                Some(&self.sim),
                self.paused,
                "Esc — пауза",
            );

            // Top-left telemetry badge
            let rtx_tag = if self.options.rtx_enabled() && self.renderer.capabilities().ray_tracing
            {
                "RTX  •  "
            } else {
                ""
            };
            let title = format!(
                "{rtx_tag}{}  •  {:.0} FPS ({:.1} ms)  •  {}  •  {}",
                self.options.upscale.short_label(),
                self.fps,
                self.frame_ms,
                self.scene.name,
                self.gpu_name
            );
            if self.telemetry {
                draw_badge(&painter, rect.left_top() + egui::vec2(12.0, 12.0), &title);
            }

            // Level transition notice
            if let Some((text, when)) = &self.notice {
                if when.elapsed().as_secs_f32() < 3.0 {
                    play_hud::draw_badge_centered(
                        &painter,
                        Pos2::new(rect.center().x, rect.top() + 56.0),
                        text,
                        Color32::from_rgb(0x3d, 0x7c, 0xc9),
                    );
                } else {
                    self.notice = None;
                }
            }
        });

        if self.paused {
            let mut resume = false;
            let mut restart = false;
            let mut load_idx = None;
            let mut load_mounted = None;
            let mut quit = false;
            let rt_avail = self.renderer.capabilities().ray_tracing;
            let in_sz = self.renderer.internal_size();
            let out_sz = self.renderer.output_size();
            let dlss_summary = self.renderer.capabilities().dlss.summary.clone();

            egui::Window::new("Пауза")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .default_width(438.0)
                .max_height((ctx.content_rect().height() - 96.).max(300.))
                .vscroll(true)
                .show(&ctx, |ui| {
                    ui.horizontal(|ui| {
                        if ui
                            .button(RichText::new("Продолжить").strong().color(Color32::WHITE))
                            .clicked()
                        {
                            resume = true;
                        }
                        if ui.button("Перезапустить уровень").clicked() {
                            restart = true;
                        }
                    });

                    ui.horizontal(|ui| {
                        if ui.button("F5  Запомнить").clicked() {
                            self.quick_save();
                        }
                        if ui
                            .add_enabled(
                                self.checkpoint.is_some(),
                                egui::Button::new("F9  Вернуться"),
                            )
                            .clicked()
                        {
                            self.quick_load();
                            resume = true;
                        }
                    });
                    ui.label(RichText::new("Точка возврата действует до выхода с карты.").small());
                    ui.checkbox(&mut self.telemetry, "F1  Показать частоту кадров");
                    ui.checkbox(&mut self.sim.allow_cameras, "Разрешить камеры карты");
                    ui.label(
                        RichText::new("F11  Полный экран    •    Enter  Выйти из камеры").small(),
                    );
                    if let Some((project, _)) = &self.project
                        && project.levels.len() > 1
                    {
                        ui.separator();
                        ui.label(RichText::new("Выбор уровня проекта").strong());
                        ScrollArea::vertical()
                            .id_salt("player_project_levels")
                            .max_height(120.0)
                            .show(ui, |ui| {
                                for (i, lvl) in project.levels.iter().enumerate() {
                                    if ui
                                        .selectable_label(i == self.level_idx, &lvl.title)
                                        .clicked()
                                    {
                                        load_idx = Some(i);
                                    }
                                }
                            });
                    } else if !self.mounted_maps.is_empty() {
                        ui.separator();
                        ui.label(RichText::new("Выбор карты (Source)").strong());
                        ui.add(
                            egui::TextEdit::singleline(&mut self.map_search)
                                .hint_text("Поиск карты (например d1_trainstation)…")
                                .desired_width(f32::INFINITY),
                        );
                        let q = self.map_search.to_ascii_lowercase();
                        ScrollArea::vertical()
                            .id_salt("player_mounted_maps")
                            .max_height(130.0)
                            .show(ui, |ui| {
                                for m in &self.mounted_maps {
                                    if !q.is_empty() && !m.to_ascii_lowercase().contains(&q) {
                                        continue;
                                    }
                                    if ui.selectable_label(false, m).clicked() {
                                        load_mounted = Some(m.clone());
                                    }
                                }
                            });
                    }

                    ui.separator();
                    ui.label(RichText::new("Графика и звук").strong());
                    ui.horizontal_wrapped(|ui| {
                        ui.checkbox(&mut self.options.shadows, "Тени солнца");
                        ui.checkbox(&mut self.options.ao, "SSAO");
                        ui.checkbox(&mut self.options.aa, "FXAA");
                    });
                    ui.add(
                        egui::Slider::new(&mut self.options.exposure, 0.2..=3.0).text("Экспозиция"),
                    );
                    ui.add(egui::Slider::new(&mut self.options.bloom, 0.0..=0.5).text("Свечение"));
                    ui.checkbox(&mut self.options.flashlight, "Фонарь  [F]");
                    ui.add(egui::Slider::new(&mut self.settings.fov, 40.0..=115.0).text("FOV °"));
                    ui.add(
                        egui::Slider::new(&mut self.sim.audio.master_volume, 0.0..=1.5)
                            .text("Громкость"),
                    );

                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("RTX и апскейлинг").strong());
                        let mut rtx_all = self.options.rtx_enabled() && rt_avail;
                        if ui
                            .add_enabled(
                                rt_avail,
                                egui::Button::new(if rtx_all {
                                    "RTX: ВКЛ"
                                } else {
                                    "RTX: ВЫКЛ"
                                })
                                .small(),
                            )
                            .clicked()
                        {
                            rtx_all = !rtx_all;
                            self.options.rtx_shadows = rtx_all;
                            self.options.rtx_reflections = rtx_all;
                            self.options.rtx_gi = rtx_all;
                            if rtx_all && self.options.upscale == UpscaleMode::Off {
                                self.options.upscale = UpscaleMode::TaauNative;
                            }
                        }
                    });
                    ui.add_enabled_ui(rt_avail, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.checkbox(&mut self.options.rtx_shadows, "Тени");
                            ui.checkbox(&mut self.options.rtx_reflections, "Отражения");
                            ui.checkbox(&mut self.options.rtx_gi, "GI");
                            ui.checkbox(&mut self.options.rtx_relight, "Релайт");
                        });
                    });
                    egui::ComboBox::from_id_salt("player_upscale")
                        .selected_text(self.options.upscale.title())
                        .width(ui.available_width())
                        .show_ui(ui, |ui| {
                            for mode in UpscaleMode::ALL {
                                ui.selectable_value(&mut self.options.upscale, mode, mode.title());
                            }
                        });
                    ui.label(
                        RichText::new(format!(
                            "Рендер: {}x{} -> {}x{}  •  {dlss_summary}",
                            in_sz[0], in_sz[1], out_sz[0], out_sz[1]
                        ))
                        .small()
                        .color(Color32::from_rgb(0x8e, 0x99, 0xa6)),
                    );

                    ui.separator();
                    if ui.button("Выход").clicked() {
                        quit = true;
                    }
                });

            if resume {
                self.set_paused(&ctx, false);
            }
            if restart {
                self.restart_level(&ctx);
                self.set_paused(&ctx, false);
            }
            if let Some(i) = load_idx {
                self.load_level_index(&ctx, i, None);
                self.set_paused(&ctx, false);
            }
            if let Some(asset) = load_mounted {
                self.load_mounted_map(&ctx, &asset, None);
                self.set_paused(&ctx, false);
            }
            if quit {
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }

        self.frame_count = self.frame_count.saturating_add(1);
        let capture_wait = if self.options.upscale.is_temporal() || self.options.rtx_enabled() {
            10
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
        }
        ctx.request_repaint();
    }
}

fn draw_badge(painter: &egui::Painter, pos: Pos2, text: &str) {
    let galley = painter.layout_no_wrap(
        text.to_owned(),
        FontId::proportional(11.5),
        Color32::from_rgb(0xe6, 0xeb, 0xf0),
    );
    let bg = Rect::from_min_size(pos, galley.size() + egui::vec2(14.0, 8.0));
    painter.rect_filled(bg, 4.0, Color32::from_rgba_unmultiplied(18, 22, 27, 200));
    painter.rect_stroke(
        bg,
        4.0,
        Stroke::new(1.0, Color32::from_rgb(0x32, 0x39, 0x44)),
        egui::StrokeKind::Inside,
    );
    painter.galley(pos + egui::vec2(7.0, 4.0), galley, Color32::WHITE);
}

fn main() -> Result<()> {
    let args = parse_args()?;
    let (project, scene, level_idx, mounted_maps) = discover_initial(&args)?;
    let mut wgpu_options = egui_wgpu::WgpuConfiguration::default();
    if let egui_wgpu::WgpuSetup::CreateNew(ref mut create) = wgpu_options.wgpu_setup {
        create.device_descriptor = Arc::new(xsource_renderer::device_descriptor);
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Xsource Player")
            .with_inner_size([args.size[0] as f32, args.size[1] as f32])
            .with_min_inner_size([800.0, 600.0]),
        wgpu_options,
        ..Default::default()
    };
    eframe::run_native(
        "Xsource Player",
        options,
        Box::new(move |cc| {
            Ok(Box::new(PlayerApp::new(
                cc,
                project,
                scene,
                level_idx,
                mounted_maps,
                &args,
            )?))
        }),
    )
    .map_err(|e| anyhow::anyhow!("Ошибка запуска Xsource Player: {e}"))
}
