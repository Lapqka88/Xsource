//! Standalone Xsource game runtime (no editor UI).
#[path = "../audio_out.rs"]
mod audio_out;

use anyhow::{Context, Result, bail, ensure};
use eframe::egui::{
    self, Color32, CornerRadius, FontId, Key, Pos2, Rect, RichText, Stroke, ViewportCommand,
    Visuals,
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
use xsource_renderer::{Options, Renderer, Stats};

#[derive(Clone)]
struct Args {
    target: Option<PathBuf>,
    level: Option<String>,
    size: [u32; 2],
    ui_capture: Option<PathBuf>,
}

impl Default for Args {
    fn default() -> Self {
        Self {
            target: None,
            level: None,
            size: [1440, 900],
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
            "--level" => a.level = Some(value()?),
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
                    "Xsource Player {} | Rust + wgpu\nxsource-player [PROJECT_OR_SCENE] [--level ID] [--size WxH] [--ui-capture FILE.png]",
                    env!("CARGO_PKG_VERSION")
                );
                std::process::exit(0);
            }
            _ if !arg.starts_with('-') && a.target.is_none() => a.target = Some(arg.into()),
            _ => bail!("Неизвестный аргумент: {arg}"),
        }
    }
    Ok(a)
}

type LoadedProject = (Project, PathBuf);

fn discover_initial(args: &Args) -> Result<(Option<LoadedProject>, Scene, usize)> {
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
        return Ok((None, xsource::demo(), 0));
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
        return Ok((Some((project, dir)), scene, idx));
    }

    let scene = import::load(&path, &[])?;
    Ok((None, scene, 0))
}

struct PlayerApp {
    render_state: egui_wgpu::RenderState,
    renderer: Renderer,
    tex_id: egui::TextureId,
    gpu_name: String,

    project: Option<(Project, PathBuf)>,
    level_idx: usize,
    settings: GameSettings,
    scene: Scene,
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
        renderer.resize_scaled([800, 600], xsource_renderer::UpscaleMode::Off);
        renderer.upload(&scene)?;
        let tex_id = render_state.renderer.write().register_native_texture(
            &render_state.device,
            renderer.view(),
            wgpu::FilterMode::Linear,
        );

        let settings = project
            .as_ref()
            .map(|(p, _)| p.settings)
            .unwrap_or_default();
        scene.camera.fov = settings.fov;
        let options = Options {
            shadows: settings.shadows,
            ao: settings.ao,
            aa: settings.aa,
            exposure: settings.exposure,
            ..Default::default()
        };
        let sim = Simulation::start_with_settings(&scene, &settings);
        let audio_out = args.ui_capture.is_none().then(audio_out::AudioOutput::new);

        let mut cursor_locked = false;
        if args.ui_capture.is_none() {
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
            level_idx,
            settings,
            scene,
            sim,
            audio_out,
            options,
            stats: Stats::default(),
            paused: false,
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

    fn load_level_index(&mut self, ctx: &egui::Context, idx: usize) {
        let Some((project, dir)) = self.project.as_ref() else {
            return;
        };
        let Some(entry) = project.levels.get(idx) else {
            return;
        };
        let path: PathBuf = match project.level_path(dir, &entry.scene_file) {
            Ok(p) => p,
            Err(e) => {
                self.notice = Some((format!("Ошибка пути: {e}"), Instant::now()));
                return;
            }
        };
        match Scene::load(&path) {
            Ok(mut scene) => {
                scene.camera.fov = self.settings.fov;
                if let Err(e) = self.renderer.upload(&scene) {
                    self.notice = Some((format!("Ошибка GPU: {e}"), Instant::now()));
                    return;
                }
                self.scene = scene;
                self.level_idx = idx;
                self.sim = Simulation::start_with_settings(&self.scene, &self.settings);
                self.notice = Some((format!("Уровень: «{}»", entry.title), Instant::now()));
                ctx.send_viewport_cmd(ViewportCommand::Title(format!(
                    "{} — {}",
                    project.name, entry.title
                )));
            }
            Err(e) => {
                self.notice = Some((format!("Не удалось загрузить уровень: {e}"), Instant::now()));
            }
        }
    }

    fn restart_level(&mut self, ctx: &egui::Context) {
        if self.project.is_some() {
            self.load_level_index(ctx, self.level_idx);
        } else {
            self.sim = Simulation::start_with_settings(&self.scene, &self.settings);
            self.notice = Some(("Уровень перезапущен".into(), Instant::now()));
        }
    }

    fn handle_changelevel(&mut self, ctx: &egui::Context) {
        let Some(next_name) = self.sim.next_level.take() else {
            return;
        };
        let found = self.project.as_ref().and_then(|(p, _)| {
            p.levels.iter().position(|l| {
                l.id.eq_ignore_ascii_case(&next_name)
                    || l.title.eq_ignore_ascii_case(&next_name)
                    || l.source_map.as_deref().is_some_and(|m| {
                        Path::new(m)
                            .file_stem()
                            .is_some_and(|s| s.to_string_lossy().eq_ignore_ascii_case(&next_name))
                    })
            })
        });
        if let Some(idx) = found {
            self.load_level_index(ctx, idx);
        } else {
            self.notice = Some((
                format!("Переход на «{next_name}» не найден в проекте"),
                Instant::now(),
            ));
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

        if !self.paused {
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
                input.primary_action = i.pointer.primary_pressed();
                input.toggle_noclip = i.key_pressed(Key::V);
            });
            input.yaw = yaw;
            input.pitch = pitch;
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
            if self.renderer.resize_scaled([px_w, px_h], self.options.upscale) {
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

            let c = rect.center();
            let fade = self.sim.screen_fade;
            if fade[3] > 0.005 {
                let color = Color32::from_rgba_unmultiplied(
                    (fade[0].clamp(0.0, 1.0) * 255.0) as u8,
                    (fade[1].clamp(0.0, 1.0) * 255.0) as u8,
                    (fade[2].clamp(0.0, 1.0) * 255.0) as u8,
                    (fade[3].clamp(0.0, 1.0) * 255.0) as u8,
                );
                painter.rect_filled(rect, 0.0, color);
            }

            let in_cutscene = self.sim.in_cutscene_camera();
            if !in_cutscene {
                // Crosshair
                let stroke = Stroke::new(1.6, Color32::from_rgba_unmultiplied(245, 248, 250, 210));
                painter.line_segment([c - egui::vec2(7.0, 0.0), c - egui::vec2(2.0, 0.0)], stroke);
                painter.line_segment([c + egui::vec2(2.0, 0.0), c + egui::vec2(7.0, 0.0)], stroke);
                painter.line_segment([c - egui::vec2(0.0, 7.0), c - egui::vec2(0.0, 2.0)], stroke);
                painter.line_segment([c + egui::vec2(0.0, 2.0), c + egui::vec2(0.0, 7.0)], stroke);
            }

            if let Some(msg) = &self.sim.hud_message {
                let mx = if msg.x < 0.0 {
                    c.x
                } else {
                    rect.left() + msg.x.clamp(0.05, 0.95) * rect.width()
                };
                let my = if msg.y < 0.0 {
                    c.y - 36.0
                } else {
                    rect.top() + msg.y.clamp(0.08, 0.9) * rect.height()
                };
                let fg = Color32::from_rgb(msg.color[0], msg.color[1], msg.color[2]);
                let galley = painter.layout(
                    msg.text.clone(),
                    FontId::proportional(15.0),
                    fg,
                    (rect.width() * 0.72).max(240.0),
                );
                let bg = Rect::from_center_size(
                    Pos2::new(mx, my),
                    galley.size() + egui::vec2(24.0, 14.0),
                );
                painter.rect_filled(bg, 6.0, Color32::from_rgba_unmultiplied(12, 15, 20, 200));
                painter.rect_stroke(
                    bg,
                    6.0,
                    Stroke::new(1.0, Color32::from_rgb(0x32, 0x39, 0x44)),
                    egui::StrokeKind::Inside,
                );
                painter.galley(bg.min + egui::vec2(12.0, 7.0), galley, fg);
            }

            // Telemetry badge
            let title = format!(
                "{:.0} FPS ({:.1} ms)  •  {}  •  {}",
                self.fps, self.frame_ms, self.scene.name, self.gpu_name
            );
            draw_badge(&painter, rect.left_top() + egui::vec2(12.0, 12.0), &title);

            // Level transition notice
            if let Some((text, when)) = &self.notice {
                if when.elapsed().as_secs_f32() < 3.0 {
                    draw_badge_centered(
                        &painter,
                        Pos2::new(c.x, rect.top() + 56.0),
                        text,
                        Color32::from_rgb(0x3d, 0x7c, 0xc9),
                    );
                } else {
                    self.notice = None;
                }
            }

            if !self.sim.subtitles.is_empty() && !self.paused {
                let mut y = rect.bottom()
                    - if self.sim.prompt.is_some() && !in_cutscene {
                        94.0
                    } else {
                        62.0
                    };
                for sub in self.sim.subtitles.iter().rev() {
                    let text = if let Some(sp) = &sub.speaker {
                        format!("{sp}: {}", sub.text)
                    } else {
                        sub.text.clone()
                    };
                    let galley = painter.layout(
                        text,
                        FontId::proportional(13.0),
                        Color32::from_rgb(0xf0, 0xf3, 0xf7),
                        (rect.width() * 0.72).max(240.0),
                    );
                    let size = galley.size() + egui::vec2(20.0, 10.0);
                    let bg = Rect::from_center_size(Pos2::new(c.x, y - size.y * 0.5), size);
                    painter.rect_filled(bg, 5.0, Color32::from_rgba_unmultiplied(12, 15, 20, 210));
                    painter.rect_stroke(
                        bg,
                        5.0,
                        Stroke::new(1.0, Color32::from_rgb(0x32, 0x39, 0x44)),
                        egui::StrokeKind::Inside,
                    );
                    painter.galley(
                        bg.min + egui::vec2(10.0, 5.0),
                        galley,
                        Color32::from_rgb(0xf0, 0xf3, 0xf7),
                    );
                    y -= size.y + 6.0;
                }
            }

            if let Some(prompt) = &self.sim.prompt
                && !self.paused
                && !in_cutscene
            {
                draw_badge_centered(
                    &painter,
                    Pos2::new(c.x, rect.bottom() - 56.0),
                    prompt,
                    Color32::from_rgb(0xe4, 0x7a, 0x2e),
                );
            }
            let controls = if in_cutscene {
                "Камера сцены  •  Esc — пауза"
            } else if self.sim.noclip {
                "WASD — полёт  •  Пробел/Ctrl — вверх/вниз  •  Shift — быстро  •  E — действие  •  ЛКМ — бросить  •  V — ходьба  •  Esc — пауза"
            } else {
                "WASD — ход  •  Пробел — прыжок  •  Shift — бег  •  Ctrl — присед  •  E — действие  •  ЛКМ — бросить  •  V — полёт  •  Esc — пауза"
            };
            draw_badge_centered(
                &painter,
                Pos2::new(c.x, rect.bottom() - 24.0),
                controls,
                Color32::from_rgb(0x32, 0x39, 0x44),
            );
        });

        if self.paused {
            let mut resume = false;
            let mut restart = false;
            let mut load_idx = None;
            let mut quit = false;
            egui::Window::new("Пауза")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .default_width(300.0)
                .show(&ctx, |ui| {
                    if ui.button(RichText::new("Продолжить").strong()).clicked() {
                        resume = true;
                    }
                    if ui.button("Перезапустить уровень").clicked() {
                        restart = true;
                    }
                    if let Some((project, _)) = &self.project
                        && project.levels.len() > 1
                    {
                        ui.separator();
                        ui.label(RichText::new("Выбор уровня").strong());
                        for (i, lvl) in project.levels.iter().enumerate() {
                            if ui
                                .selectable_label(i == self.level_idx, &lvl.title)
                                .clicked()
                            {
                                load_idx = Some(i);
                            }
                        }
                    }
                    ui.separator();
                    ui.label(RichText::new("Настройки графики").strong());
                    ui.checkbox(&mut self.options.shadows, "Тени солнца");
                    ui.checkbox(&mut self.options.ao, "SSAO");
                    ui.checkbox(&mut self.options.aa, "FXAA");
                    ui.add(
                        egui::Slider::new(&mut self.options.exposure, 0.2..=3.0).text("Экспозиция"),
                    );
                    ui.add(egui::Slider::new(&mut self.settings.fov, 40.0..=115.0).text("FOV °"));
                    let rt_avail = self.renderer.capabilities().ray_tracing;
                    ui.separator();
                    ui.label(RichText::new("RTX и апскейлинг").strong());
                    ui.add_enabled_ui(rt_avail, |ui| {
                        ui.checkbox(&mut self.options.rtx_shadows, "RTX Тени");
                        ui.checkbox(&mut self.options.rtx_reflections, "RTX Отражения");
                        ui.checkbox(&mut self.options.rtx_gi, "RTX GI");
                    });
                    egui::ComboBox::from_id_salt("player_upscale")
                        .selected_text(self.options.upscale.title())
                        .show_ui(ui, |ui| {
                            for mode in xsource_renderer::UpscaleMode::ALL {
                                ui.selectable_value(&mut self.options.upscale, mode, mode.title());
                            }
                        });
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
                self.load_level_index(&ctx, i);
                self.set_paused(&ctx, false);
            }
            if quit {
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }

        self.frame_count = self.frame_count.saturating_add(1);
        if let Some(path) = self.ui_capture.clone() {
            if self.capture_done.load(Ordering::Acquire) {
                if let Some(err) = self.capture_error.lock().unwrap().take() {
                    eprintln!("ui-capture error: {err}");
                }
                ctx.send_viewport_cmd(ViewportCommand::Close);
            } else if self.frame_count >= 4 && !self.capture_sent {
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

fn draw_badge_centered(painter: &egui::Painter, center: Pos2, text: &str, border: Color32) {
    let galley = painter.layout_no_wrap(
        text.to_owned(),
        FontId::proportional(12.5),
        Color32::from_rgb(0xe6, 0xeb, 0xf0),
    );
    let bg = Rect::from_center_size(center, galley.size() + egui::vec2(18.0, 10.0));
    painter.rect_filled(bg, 5.0, Color32::from_rgba_unmultiplied(18, 22, 27, 215));
    painter.rect_stroke(bg, 5.0, Stroke::new(1.0, border), egui::StrokeKind::Inside);
    painter.galley(bg.min + egui::vec2(9.0, 5.0), galley, Color32::WHITE);
}

fn main() -> Result<()> {
    let args = parse_args()?;
    let (project, scene, level_idx) = discover_initial(&args)?;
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
                cc, project, scene, level_idx, &args,
            )?))
        }),
    )
    .map_err(|e| anyhow::anyhow!("Ошибка запуска Xsource Player: {e}"))
}
