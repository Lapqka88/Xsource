//! Responsive editor commands. The status strip stays reachable with all docks hidden.
use crate::{
    editor::{BottomTab, RightTab, StudioApp},
    icons::{self, Mark, action},
    theme,
    viewport::{GizmoSpace, Tool},
};
use eframe::egui::{self, Align, Align2, FontId, Layout, RichText, Ui, vec2};
use xsource::{
    Vec3,
    sim::{STAND_EYE, Weather, units::to_hammer},
    wild::{Config, Landmark, VISITS},
};
use xsource_renderer::View;

pub fn menu_start(ui: &mut Ui) {
    icons::logo(ui, ui.available_width() >= 780.);
    ui.separator();
}

pub fn menu_end(app: &mut StudioApp, ui: &mut Ui) {
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 2.;
        for (ico, prop, hint) in [
            (Mark::Right, &mut app.show_right, "Инспектор"),
            (Mark::Footer, &mut app.show_bottom, "Нижняя панель"),
            (Mark::Left, &mut app.show_left, "Иерархия и палитра"),
        ] {
            if action(ui, ico, "", *prop, hint).clicked() {
                *prop = !*prop;
            }
        }
        let width = ui.available_width();
        if width > 130. {
            ui.add_space(16.);
            if app.history.is_dirty() {
                let (r, resp) = ui.allocate_exact_size(vec2(13., 18.), egui::Sense::hover());
                ui.painter()
                    .circle_filled(r.center(), 3.4, egui::Color32::from_rgb(245, 185, 101));
                resp.on_hover_text("Есть несохранённые изменения");
            }
            ui.add(
                egui::Label::new(RichText::new(&app.scene.name).color(theme::TEXT_MUTED))
                    .truncate(),
            );
        }
    });
}

fn launch(app: &mut StudioApp, ui: &mut Ui, compact: bool) {
    let playing = app.playing;
    let (label, key, mark, fill) = if playing {
        ("Стоп", "Esc", Mark::Stop, theme::STOP_RED)
    } else {
        ("Играть", "F5", Mark::Play, theme::PLAY_GREEN)
    };
    let (r, resp) = ui.allocate_exact_size(
        vec2(if compact { 36. } else { 107. }, 28.),
        egui::Sense::click(),
    );
    let fill = if resp.hovered() {
        fill.gamma_multiply(0.86)
    } else {
        fill
    };
    let p = ui.painter();
    p.rect_filled(r, 5., fill);
    let col = egui::Color32::from_rgb(13, 28, 26);
    icons::paint(p, r.left_center() + vec2(17., 0.), mark, col);
    if !compact {
        p.text(
            r.left_center() + vec2(31., 0.),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(14.),
            col,
        );
        p.text(
            r.right_center() - vec2(9., 0.),
            Align2::RIGHT_CENTER,
            key,
            FontId::monospace(11.5),
            col.gamma_multiply(0.8),
        );
    }
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    if resp.on_hover_text(format!("{label}  ·  {key}")).clicked() {
        app.toggle_play(ui.ctx());
    }
}

pub fn tools(app: &mut StudioApp, ui: &mut Ui) {
    let w = ui.available_width();
    let landscape = Config::from_scene(&app.scene);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 3.;
        ui.add_enabled_ui(!app.playing, |ui| {
            if action(ui, Mark::Save, "", false, "Сохранить  ·  Ctrl+S").clicked() {
                app.save_scene(false);
            }
            for (redo, ico, allowed, tip) in [
                (
                    false,
                    Mark::Undo,
                    app.history.can_undo(),
                    "Отменить  ·  Ctrl+Z",
                ),
                (
                    true,
                    Mark::Redo,
                    app.history.can_redo(),
                    "Повторить  ·  Ctrl+Y",
                ),
            ] {
                if ui
                    .add_enabled_ui(allowed, |ui| action(ui, ico, "", false, tip))
                    .inner
                    .clicked()
                {
                    if redo {
                        app.redo();
                    } else {
                        app.undo();
                    }
                }
            }
            ui.separator();
            for (tool, ico, key) in [
                (Tool::Select, Mark::Pick, "Q"),
                (Tool::Move, Mark::Move, "W"),
                (Tool::Rotate, Mark::Rotate, "E"),
                (Tool::Scale, Mark::Scale, "R"),
            ] {
                if action(
                    ui,
                    ico,
                    if w >= 1260. { key } else { "" },
                    app.gizmo.tool == tool,
                    &format!("{}  ·  {key}", tool.title()),
                )
                .clicked()
                {
                    app.gizmo.tool = tool;
                }
            }
            ui.separator();
            if action(
                ui,
                Mark::Globe,
                if w >= 1100. {
                    app.gizmo.space.short_label()
                } else {
                    ""
                },
                app.gizmo.space == GizmoSpace::Local,
                "Мировые или локальные оси  ·  L",
            )
            .clicked()
            {
                app.gizmo.space = match app.gizmo.space {
                    GizmoSpace::World => GizmoSpace::Local,
                    GizmoSpace::Local => GizmoSpace::World,
                };
            }
            if action(ui, Mark::Grid, "", app.options.grid, "Показать сетку  ·  G").clicked()
            {
                app.options.grid = !app.options.grid;
            }
            let step = app
                .snap_step
                .map_or("Нет".to_string(), |s| format!("{s:.0}"));
            let (r, _) = ui.allocate_exact_size(vec2(19., 23.), egui::Sense::hover());
            icons::paint(
                ui.painter(),
                r.center(),
                Mark::Snap,
                if app.snap_step.is_some() {
                    theme::ACCENT
                } else {
                    theme::TEXT_MUTED
                },
            );
            egui::ComboBox::from_id_salt("snap_combo")
                .width(52.)
                .selected_text(step)
                .show_ui(ui, |ui| {
                    ui.strong("Шаг привязки");
                    ui.selectable_value(&mut app.snap_step, None, "Нет");
                    for v in [1., 4., 8., 16., 32., 64.] {
                        ui.selectable_value(&mut app.snap_step, Some(v), format!("{v:.0}"));
                    }
                    ui.separator();
                    ui.add_enabled_ui(!app.selection.is_empty(), |ui| {
                        if ui.button("К полу    End").clicked() {
                            app.drop_selected_to_floor();
                            ui.close();
                        }
                        if ui.button("К сетке    Ctrl+Shift+G").clicked() {
                            app.align_selected_to_grid();
                            ui.close();
                        }
                    });
                })
                .response
                .on_hover_text("Привязка, выравнивание и перенос к полу");
        });
        ui.separator();
        if w >= 870. {
            let view = &mut app.options.view;
            let name = |v: View| match v {
                View::Lit => "Освещение",
                View::Albedo => "Альбедо",
                View::Normal => "Нормали",
                View::Lighting => "Свет",
            };
            egui::ComboBox::from_id_salt("view_mode")
                .width(104.)
                .selected_text(name(*view))
                .show_ui(ui, |ui| {
                    for v in [View::Lit, View::Albedo, View::Normal, View::Lighting] {
                        ui.selectable_value(view, v, name(v));
                    }
                });
        }
        if let Some(c) = landscape {
            ui.add_enabled_ui(!app.playing, |ui| {
                egui::ComboBox::from_id_salt("wild_camera")
                    .width(105.)
                    .selected_text("Локации")
                    .show_ui(ui, |ui| {
                        for mark in VISITS {
                            if ui.button(mark.label()).clicked() {
                                visit(app, c, mark);
                                ui.close();
                            }
                        }
                    });
            });
            if w >= 1150. {
                let mut mode = weather(app);
                egui::ComboBox::from_id_salt("wild_weather")
                    .width(84.)
                    .selected_text(mode.label())
                    .show_ui(ui, |ui| weather_list(ui, &mut mode));
                change_weather(app, mode);
            }
        }
        let on = app.show_right && app.right_tab == RightTab::Graphics;
        if action(
            ui,
            Mark::Settings,
            if w > 1000. { "Графика" } else { "" },
            on,
            "Качество, эффекты и цвет",
        )
        .clicked()
        {
            app.show_right = true;
            app.right_tab = if on {
                RightTab::Scene
            } else {
                RightTab::Graphics
            };
        }
        let compact = ui.available_width() < 121.;
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            launch(app, ui, compact);
            if app.playing && ui.available_width() > 163. {
                ui.label(
                    RichText::new(if app.play_tools {
                        "Tab   Вернуться в игру"
                    } else {
                        "Tab   Освободить мышь"
                    })
                    .small()
                    .color(theme::ACCENT),
                );
            }
            if !app.playing && ui.available_width() >= 36. {
                let caption = if ui.available_width() >= 121. {
                    "Отсюда"
                } else {
                    ""
                };
                if action(
                    ui,
                    Mark::Camera,
                    caption,
                    false,
                    "Играть с позиции камеры  ·  Shift+F5",
                )
                .clicked()
                {
                    app.start_play_from_camera(ui.ctx());
                }
            }
        });
    });
}

fn visit(app: &mut StudioApp, config: Config, mark: Landmark) {
    if app.playing {
        return;
    }
    let (p, yaw, pitch) = config.view(mark);
    let cam = &mut app.scene.camera;
    cam.pos = to_hammer(p) + Vec3::Z * STAND_EYE;
    cam.yaw = yaw;
    cam.pitch = pitch;
    app.log(format!("Камера · {}", mark.label()));
}

fn weather(app: &StudioApp) -> Weather {
    app.sim
        .as_ref()
        .and_then(|s| s.wilderness.as_ref())
        .map_or_else(|| Weather::from_scene(&app.scene), |w| w.weather)
}
fn weather_list(ui: &mut Ui, mode: &mut Weather) {
    for w in [
        Weather::Clear,
        Weather::Mist,
        Weather::Rain,
        Weather::Thunder,
    ] {
        ui.selectable_value(mode, w, w.label());
    }
}
fn change_weather(app: &mut StudioApp, w: Weather) {
    if w == weather(app) {
        return;
    }
    if let Some(world) = app.sim.as_mut().and_then(|s| s.wilderness.as_mut()) {
        world.weather = w;
    } else if !app.playing {
        let before = app.capture_snapshot();
        w.apply(&mut app.scene);
        app.history.push("Погода", before);
    }
}

pub fn terrain(app: &mut StudioApp, ui: &mut Ui) {
    let Some(c) = Config::from_scene(&app.scene) else {
        return;
    };
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(20., 24.), egui::Sense::hover());
        icons::paint(ui.painter(), r.center(), Mark::Map, theme::ACCENT);
        ui.strong(format!("Долина {}    ·    {} м", c.seed, c.span));
    });
    let mut m = weather(app);
    ui.horizontal_wrapped(|ui| weather_list(ui, &mut m));
    change_weather(app, m);
    if let Some(w) = app.sim.as_ref().and_then(|s| s.wilderness.as_ref()) {
        ui.label(format!(
            "Ветер {:.1} м/с   ·   Осадки {:.1} мм/ч",
            w.wind.length(),
            w.air.rainfall_m_per_s() * 3_600_000.
        ));
        ui.small("Во время игры смена погоды действует до остановки.");
    } else {
        ui.add_space(5.);
        ui.small("КАМЕРЫ");
        ui.columns(2, |cols| {
            for (i, mark) in VISITS.into_iter().enumerate() {
                let ui = &mut cols[i % 2];
                if ui
                    .add_sized([ui.available_width(), 26.], egui::Button::new(mark.label()))
                    .clicked()
                {
                    visit(app, c, mark);
                }
            }
        });
        ui.small("Shift+F5 запускает игру с позиции камеры.");
    }
    ui.separator();
}

pub fn status(app: &mut StudioApp, ui: &mut Ui) {
    let width = ui.available_width();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.;
        for (tab, ico, title) in [
            (BottomTab::Project, Mark::Project, "Проект"),
            (BottomTab::Content, Mark::Library, "Ресурсы"),
            (BottomTab::Profiler, Mark::Chart, "Профайлер"),
            (BottomTab::Console, Mark::Terminal, "Консоль"),
        ] {
            let on = app.show_bottom && app.bottom_tab == tab;
            if action(ui, ico, if width > 730. { title } else { "" }, on, title).clicked() {
                app.show_bottom = !on;
                app.bottom_tab = tab;
            }
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 15.;
            let a = app.renderer.active_upscale();
            let [x, y] = app.renderer.output_size();
            let [ix, iy] = app.renderer.internal_size();
            ui.colored_label(theme::ACCENT, a.short_label())
                .on_hover_text(format!(
                    "{}   внутри {ix}×{iy}   /   вывод {x}×{y}",
                    a.title()
                ));
            if width > 610. {
                ui.label(RichText::new(format!("{x} × {y}")).color(theme::TEXT_MUTED));
            }
            if width > 900. {
                ui.label(
                    RichText::new(format!("{:.0} к/с    {:.1} мс", app.fps, app.frame_ms))
                        .monospace(),
                );
            }
            if width > 1120. {
                ui.label(RichText::new(&app.gpu_name).color(theme::TEXT_MUTED));
            }
        });
    });
}
