//! Russian-language editor panels: top bar, hierarchy/palette, inspector (with I/O & skeleton preview),
//! content browser, live profiler and console.
use crate::{
    builder_tools::CameraPreset,
    editor::{AtmospherePreset, BottomTab, ContentFilter, LeftTab, RightTab, StudioApp},
    io_inspector, palette, profiler, project_ui, theme,
    viewport::{GizmoSpace, Tool},
};
use eframe::egui::{self, Color32, RichText, ScrollArea, Stroke, Ui};
use xsource::Kind;
use xsource_renderer::View;

const ALL_KINDS: [Kind; 8] = [
    Kind::World,
    Kind::Brush,
    Kind::Prop,
    Kind::Door,
    Kind::Light,
    Kind::Spawn,
    Kind::Trigger,
    Kind::Point,
];

const MATERIAL_STYLES: [(u32, &str); 11] = [
    (0, "Гладкий"),
    (1, "Бетон / плиты"),
    (2, "Металл / панели"),
    (3, "Сигнальная лента"),
    (4, "Профлист"),
    (5, "Стеклопакет"),
    (6, "Решётка"),
    (7, "Асфальт"),
    (8, "Вода"),
    (9, "Сборный бетон"),
    (10, "Вентиляция"),
];

pub fn top_bar(app: &mut StudioApp, ui: &mut Ui) {
    theme::dock(ui);
    let ctx = ui.ctx().clone();
    egui::MenuBar::new().ui(ui, |ui| {
        egui::containers::menu::MenuButton::new("Файл").ui(ui, |ui| {
            if ui.button("Новый уровень").clicked() {
                app.set_scene(xsource::Scene::empty_level(), None);
                app.log("Создан новый уровень");
                ui.close();
            }
            if ui.button("Загрузить «Док 07»").clicked() {
                app.set_scene(xsource::demo(), None);
                app.log("Загружена демонстрационная сцена «Док 07»");
                ui.close();
            }
            if ui.button("Открыть файл…  (Ctrl+O)").clicked() {
                app.open_file_dialog();
                ui.close();
            }
            if ui.button("Подключить папку игры / VPK…").clicked() {
                app.mount_dialog();
                ui.close();
            }
            ui.separator();
            if ui.button("Сохранить  (Ctrl+S)").clicked() {
                app.save_scene(false);
                ui.close();
            }
            if ui.button("Сохранить как…  (Ctrl+Shift+S)").clicked() {
                app.save_scene(true);
                ui.close();
            }
            if ui.button("Скриншот вьюпорта PNG…").clicked() {
                app.export_viewport_png();
                ui.close();
            }
            ui.separator();
            if ui.button("Выход").clicked() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                ui.close();
            }
        });

        egui::containers::menu::MenuButton::new("Правка").ui(ui, |ui| {
            let undo_text = match app.history.undo_label() {
                Some(l) => format!("Отменить: {l}  (Ctrl+Z)"),
                None => "Отменить  (Ctrl+Z)".into(),
            };
            if ui
                .add_enabled(
                    app.history.can_undo() && !app.playing,
                    egui::Button::new(undo_text),
                )
                .clicked()
            {
                app.undo();
                ui.close();
            }
            let redo_text = match app.history.redo_label() {
                Some(l) => format!("Повторить: {l}  (Ctrl+Y)"),
                None => "Повторить  (Ctrl+Y)".into(),
            };
            if ui
                .add_enabled(
                    app.history.can_redo() && !app.playing,
                    egui::Button::new(redo_text),
                )
                .clicked()
            {
                app.redo();
                ui.close();
            }
            ui.separator();
            let has_sel = !app.selection.is_empty() && !app.playing;
            let has_clip = !app.clipboard.is_empty() && !app.playing;
            if ui
                .add_enabled(has_sel, egui::Button::new("Копировать  (Ctrl+C)"))
                .clicked()
            {
                app.copy_selected();
                ui.close();
            }
            if ui
                .add_enabled(has_clip, egui::Button::new("Вставить  (Ctrl+V)"))
                .clicked()
            {
                app.paste_clipboard();
                ui.close();
            }
            if ui
                .add_enabled(has_sel, egui::Button::new("Дублировать  (Ctrl+D)"))
                .clicked()
            {
                app.duplicate_selected();
                ui.close();
            }
            if ui
                .add_enabled(!app.playing, egui::Button::new("Выделить все  (Ctrl+A)"))
                .clicked()
            {
                app.select_all_visible();
                ui.close();
            }
            if ui
                .add_enabled(has_sel, egui::Button::new("Удалить  (Del)"))
                .clicked()
            {
                app.delete_selected();
                ui.close();
            }
            ui.separator();
            if ui
                .add_enabled(has_sel, egui::Button::new("Сфокусировать  (F)"))
                .clicked()
            {
                app.focus_selected();
                ui.close();
            }
            if ui
                .add_enabled(has_sel, egui::Button::new("Прижать к полу  (End)"))
                .clicked()
            {
                app.drop_selected_to_floor();
                ui.close();
            }
            if ui
                .add_enabled(
                    has_sel,
                    egui::Button::new("Выровнять по сетке  (Ctrl+Shift+G)"),
                )
                .clicked()
            {
                app.align_selected_to_grid();
                ui.close();
            }
            if ui
                .add_enabled(has_sel, egui::Button::new("Сбросить углы"))
                .clicked()
            {
                app.reset_selected_angles();
                ui.close();
            }
            if ui
                .add_enabled(has_sel, egui::Button::new("Сбросить масштаб"))
                .clicked()
            {
                app.reset_selected_scale();
                ui.close();
            }
        });

        egui::containers::menu::MenuButton::new("Объект").ui(ui, |ui| {
            palette::create_menu_items(app, ui);
        });

        egui::containers::menu::MenuButton::new("Вид").ui(ui, |ui| {
            ui.checkbox(&mut app.show_left, "Иерархия и палитра");
            ui.checkbox(&mut app.show_right, "Инспектор");
            ui.checkbox(&mut app.show_bottom, "Нижняя панель");
            ui.separator();
            ui.checkbox(&mut app.options.grid, "Сетка пола  (G)");
            ui.checkbox(&mut app.overlays.show_io_links, "Связи Entity I/O в 3D");
            ui.checkbox(&mut app.overlays.show_bounds, "Границы объектов (AABB)");
            ui.checkbox(&mut app.overlays.hide_helpers, "Скрыть триггеры и маркеры");
            ui.checkbox(&mut app.overlays.show_stats, "Телеметрия во вьюпорте");
            ui.separator();
            ui.menu_button("Камера", |ui| {
                for (preset, title) in CameraPreset::ALL {
                    if ui.button(title).clicked() {
                        app.apply_camera_preset(preset);
                        ui.close();
                    }
                }
            });
            ui.separator();
            ui.checkbox(&mut app.options.shadows, "Тени");
            ui.checkbox(&mut app.options.ao, "SSAO");
            ui.checkbox(&mut app.options.normal_maps, "Карты нормалей");
            ui.checkbox(&mut app.options.aa, "FXAA");
        });

        egui::containers::menu::MenuButton::new("Проект").ui(ui, |ui| {
            if ui.button("Новый проект…").clicked() {
                app.project_ui.show_new_modal = true;
                ui.close();
            }
            if ui.button("Открыть проект…").clicked() {
                app.open_project_dialog();
                ui.close();
            }
            if ui.button("Импорт игры / мода Source 1…").clicked() {
                app.project_ui.show_import_modal = true;
                ui.close();
            }
            ui.separator();
            let has_level = app.project.is_some() && app.active_level.is_some() && !app.playing;
            if ui
                .add_enabled(has_level, egui::Button::new("Сохранить уровень в проект"))
                .clicked()
            {
                app.save_active_level_to_project();
                ui.close();
            }
            if ui
                .add_enabled(
                    app.project.is_some(),
                    egui::Button::new("Собрать автономную игру…"),
                )
                .clicked()
            {
                app.project_ui.show_export_modal = true;
                ui.close();
            }
        });

        egui::containers::menu::MenuButton::new("Технологии").ui(ui, |ui| {
            ui.label(RichText::new("Активные подсистемы Xsource:").strong());
            ui.label("• wgpu PBR + HDR lightmaps + SSAO + FXAA");
            ui.label("• RTX Ray Query (BLAS/TLAS) + TAAU апскейлинг");
            ui.label("• Entity I/O VM, скелетная анимация MDL, .vcd, 3D-аудио");
            ui.label("• Проекты xproject.json, импорт Source 1 (VPK/GMA), xsource-player");
            ui.separator();
            if ui.button("Подробнее…").clicked() {
                app.show_tech_window = true;
                ui.close();
            }
        });
    });

    ui.separator();
    ui.horizontal_wrapped(|ui| {
        for (tool, label) in [
            (Tool::Select, "Выбор (Q)"),
            (Tool::Move, "Перем. (W)"),
            (Tool::Rotate, "Вращ. (E)"),
            (Tool::Scale, "Масшт. (R)"),
        ] {
            let active = app.gizmo.tool == tool;
            let btn = egui::Button::new(RichText::new(label).color(if active {
                Color32::WHITE
            } else {
                theme::TEXT_PRIMARY
            }))
            .fill(if active {
                theme::SELECTED
            } else {
                theme::BG_ELEVATED
            });
            if ui.add_enabled(!app.playing, btn).clicked() {
                app.gizmo.tool = tool;
            }
        }

        let space_label = format!("Оси: {} (L)", app.gizmo.space.short_label());
        if ui
            .add_enabled(!app.playing, egui::Button::new(space_label))
            .on_hover_text("Переключить систему координат гизмо: Мир / Локальная (L)")
            .clicked()
        {
            app.gizmo.space = match app.gizmo.space {
                GizmoSpace::World => GizmoSpace::Local,
                GizmoSpace::Local => GizmoSpace::World,
            };
        }

        ui.separator();
        ui.checkbox(&mut app.options.grid, "Сетка");
        let snap_label = match app.snap_step {
            Some(v) => format!("Шаг: {v:.0}"),
            None => "Шаг: Нет".into(),
        };
        egui::ComboBox::from_id_salt("snap_combo")
            .selected_text(snap_label)
            .width(78.0)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut app.snap_step, None, "Нет");
                for step in [1.0, 4.0, 8.0, 16.0, 32.0, 64.0] {
                    ui.selectable_value(&mut app.snap_step, Some(step), format!("{step:.0}"));
                }
            });

        let has_sel = !app.selection.is_empty() && !app.playing;
        if ui
            .add_enabled(has_sel, egui::Button::new("К полу"))
            .on_hover_text("Прижать выбранные объекты к полу (End)")
            .clicked()
        {
            app.drop_selected_to_floor();
        }
        if ui
            .add_enabled(has_sel, egui::Button::new("К сетке"))
            .on_hover_text("Выровнять выбранные объекты по сетке (Ctrl+Shift+G)")
            .clicked()
        {
            app.align_selected_to_grid();
        }

        ui.separator();
        let play_btn = if app.playing {
            egui::Button::new(RichText::new("Стоп (Esc)").strong().color(Color32::WHITE))
                .fill(theme::STOP_RED)
        } else {
            egui::Button::new(RichText::new("Играть (F5)").strong().color(Color32::WHITE))
                .fill(theme::PLAY_GREEN)
        };
        if ui.add(play_btn).clicked() {
            app.toggle_play(&ctx);
        }
        if !app.playing
            && ui
                .button(RichText::new("Отсюда").color(Color32::WHITE))
                .on_hover_text("Запустить игру из текущей позиции камеры редактора (Shift+F5)")
                .clicked()
        {
            app.start_play_from_camera(&ctx);
        }

        ui.separator();
        egui::containers::menu::MenuButton::new("Камера").ui(ui, |ui| {
            ui.label(RichText::new("Вид вьюпорта").strong());
            for (preset, title) in CameraPreset::ALL {
                if ui.button(title).clicked() {
                    app.apply_camera_preset(preset);
                    ui.close();
                }
            }
            ui.separator();
            ui.label(
                RichText::new("Скорость полёта (ПКМ + WASD)")
                    .small()
                    .color(theme::TEXT_MUTED),
            );
            ui.add(egui::Slider::new(&mut app.fly_speed, 40.0..=3000.0).text("ед/с"));
        });

        egui::containers::menu::MenuButton::new("Отладка").ui(ui, |ui| {
            ui.checkbox(&mut app.overlays.show_io_links, "Связи I/O в 3D");
            ui.checkbox(&mut app.overlays.show_bounds, "Границы (AABB)");
            ui.checkbox(&mut app.overlays.hide_helpers, "Скрыть триггеры / маркеры");
            ui.checkbox(&mut app.overlays.show_stats, "Статистика во вьюпорте");
            ui.separator();
            if ui.button("Открыть профайлер").clicked() {
                app.show_bottom = true;
                app.bottom_tab = BottomTab::Profiler;
                ui.close();
            }
        });

        ui.separator();
        let view_label = match app.options.view {
            View::Lit => "Освещение",
            View::Albedo => "Альбедо",
            View::Normal => "Нормали",
            View::Lighting => "Свет",
        };
        egui::ComboBox::from_id_salt("view_mode")
            .selected_text(view_label)
            .width(96.0)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut app.options.view, View::Lit, "Освещение");
                ui.selectable_value(&mut app.options.view, View::Albedo, "Альбедо");
                ui.selectable_value(&mut app.options.view, View::Normal, "Нормали");
                ui.selectable_value(&mut app.options.view, View::Lighting, "Свет");
            });
        ui.toggle_value(&mut app.options.shadows, "Тени");
        ui.toggle_value(&mut app.options.ao, "AO");
        ui.toggle_value(&mut app.options.aa, "AA");
        let rt_avail = app.renderer.capabilities().ray_tracing;
        let mut rtx_on = app.options.rtx_enabled() && rt_avail;
        let rtx_btn = ui
            .add_enabled(
                rt_avail,
                egui::Button::new(RichText::new("RTX").strong().color(if rtx_on {
                    Color32::WHITE
                } else {
                    theme::TEXT_PRIMARY
                }))
                .fill(if rtx_on {
                    theme::SELECTED
                } else {
                    theme::BG_ELEVATED
                }),
            )
            .on_disabled_hover_text("Адаптер не поддерживает wgpu Ray Query");
        if rtx_btn.clicked() {
            rtx_on = !rtx_on;
            app.options.rtx_shadows = rtx_on;
            app.options.rtx_reflections = rtx_on;
            app.options.rtx_gi = rtx_on;
            if rtx_on && app.options.upscale == xsource_renderer::UpscaleMode::Off {
                app.options.upscale = xsource_renderer::UpscaleMode::TaauNative;
            }
        }
    });
}

pub fn left_panel(app: &mut StudioApp, ui: &mut Ui) {
    theme::dock(ui);
    ui.horizontal(|ui| {
        ui.selectable_value(&mut app.left_tab, LeftTab::Hierarchy, "Иерархия");
        ui.selectable_value(&mut app.left_tab, LeftTab::Palette, "Палитра");
        if app.left_tab == LeftTab::Hierarchy {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_enabled_ui(!app.playing, |ui| {
                    egui::containers::menu::MenuButton::new("+ Создать").ui(ui, |ui| {
                        palette::create_menu_items(app, ui);
                    });
                });
            });
        }
    });
    ui.separator();

    match app.left_tab {
        LeftTab::Hierarchy => hierarchy_tab(app, ui),
        LeftTab::Palette => palette::palette_panel(app, ui),
    }
}

fn hierarchy_tab(app: &mut StudioApp, ui: &mut Ui) {
    ui.add(
        egui::TextEdit::singleline(&mut app.hierarchy_search)
            .hint_text("Поиск объекта…")
            .desired_width(f32::INFINITY),
    );
    let filter_label = app.hierarchy_filter.map_or("Все типы", Kind::title);
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt("hierarchy_filter")
            .selected_text(filter_label)
            .width((ui.available_width() - 62.0).max(110.0))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut app.hierarchy_filter, None, "Все типы");
                for k in ALL_KINDS {
                    ui.selectable_value(&mut app.hierarchy_filter, Some(k), k.title());
                }
            });
        let count_text = if app.selection.len() > 1 {
            format!("Выбр: {}", app.selection.len())
        } else {
            format!("({})", app.scene.entities.len())
        };
        ui.label(RichText::new(count_text).small().color(theme::TEXT_MUTED));
    });
    ui.separator();

    let query = app.hierarchy_search.to_ascii_lowercase();
    let filter = app.hierarchy_filter;
    let visible_order: Vec<usize> = app
        .scene
        .entities
        .iter()
        .enumerate()
        .filter(|(_, e)| {
            if let Some(k) = filter
                && e.kind != k
            {
                return false;
            }
            if !query.is_empty()
                && !e.name.to_ascii_lowercase().contains(&query)
                && !e
                    .property("classname")
                    .is_some_and(|c| c.to_ascii_lowercase().contains(&query))
                && !e
                    .property("targetname")
                    .is_some_and(|t| t.to_ascii_lowercase().contains(&query))
            {
                return false;
            }
            true
        })
        .map(|(i, _)| i)
        .collect();

    let mods = ui.input(|i| i.modifiers);
    let mut click_select: Option<(usize, bool, bool)> = None;
    let mut double_focus = None;
    let mut toggle_vis = None;

    ScrollArea::vertical()
        .id_salt("hierarchy_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for &idx in &visible_order {
                let e = &app.scene.entities[idx];
                let selected = app.is_selected(idx);
                ui.horizontal(|ui| {
                    let (dot_rect, dot_resp) =
                        ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::click());
                    let dot_center = dot_rect.center();
                    if e.hidden {
                        ui.painter().circle_stroke(
                            dot_center,
                            3.5,
                            egui::Stroke::new(1.2, theme::TEXT_MUTED),
                        );
                    } else {
                        ui.painter()
                            .circle_filled(dot_center, 3.8, theme::TEXT_PRIMARY);
                    }
                    if dot_resp
                        .on_hover_text(if e.hidden {
                            "Показать"
                        } else {
                            "Скрыть"
                        })
                        .clicked()
                    {
                        toggle_vis = Some(idx);
                    }
                    ui.colored_label(
                        theme::kind_color(e.kind),
                        RichText::new(format!("[{}]", theme::kind_tag(e.kind))).monospace(),
                    );
                    let resp = ui.selectable_label(selected, &e.name);
                    if resp.clicked() {
                        click_select = Some((idx, mods.command, mods.shift));
                    }
                    if resp.double_clicked() {
                        double_focus = Some(idx);
                    }
                });
            }
        });

    if let Some(idx) = toggle_vis
        && !app.playing
    {
        let before = app.capture_snapshot();
        app.scene.entities[idx].hidden = !app.scene.entities[idx].hidden;
        app.history.push("Видимость объекта", before);
    }
    if let Some((idx, ctrl, shift)) = click_select {
        if shift {
            app.select_range_in_order(&visible_order, idx);
        } else if ctrl {
            app.toggle_select(idx);
        } else {
            app.select_single(Some(idx));
        }
    }
    if let Some(idx) = double_focus {
        app.select_single(Some(idx));
        if !app.playing {
            app.focus_selected();
        }
    }
}

pub fn inspector_panel(app: &mut StudioApp, ui: &mut Ui) {
    theme::dock(ui);
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(&mut app.right_tab, RightTab::Object, "Объект");
        ui.selectable_value(&mut app.right_tab, RightTab::Io, "Связи I/O");
        ui.selectable_value(&mut app.right_tab, RightTab::Materials, "Материалы");
        ui.selectable_value(&mut app.right_tab, RightTab::Scene, "Сцена");
    });
    ui.separator();

    ScrollArea::vertical()
        .id_salt("inspector_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| match app.right_tab {
            RightTab::Object => inspector_object(app, ui),
            RightTab::Io => io_inspector::io_inspector_ui(app, ui),
            RightTab::Materials => inspector_materials(app, ui),
            RightTab::Scene => inspector_scene(app, ui),
        });
}

fn inspector_object(app: &mut StudioApp, ui: &mut Ui) {
    if app.selection.len() > 1 && !app.playing {
        egui::Frame::NONE
            .fill(theme::BG_ELEVATED)
            .stroke(Stroke::new(1.0, theme::ACCENT_BLUE))
            .corner_radius(12.0)
            .inner_margin(egui::Margin::same(6))
            .show(ui, |ui| {
                ui.strong(format!("Выбрано объектов: {}", app.selection.len()));
                ui.horizontal_wrapped(|ui| {
                    if ui.small_button("К полу").clicked() {
                        app.drop_selected_to_floor();
                    }
                    if ui.small_button("К сетке").clicked() {
                        app.align_selected_to_grid();
                    }
                    if ui.small_button("Сброс углов").clicked() {
                        app.reset_selected_angles();
                    }
                    if ui.small_button("Дубл.").clicked() {
                        app.duplicate_selected();
                    }
                    if ui.small_button("Удалить").clicked() {
                        app.delete_selected();
                    }
                });
            });
        ui.add_space(4.0);
    }

    let Some(idx) = app.selected.filter(|&i| i < app.scene.entities.len()) else {
        ui.label(RichText::new("Объект не выбран").color(theme::TEXT_MUTED));
        ui.label(
            RichText::new(
                "Выберите сущность в иерархии или кликните во вьюпорте (Ctrl+клик — мультивыбор).",
            )
            .small()
            .color(theme::TEXT_MUTED),
        );
        return;
    };

    if app.playing {
        let e = &app.scene.entities[idx];
        ui.strong(&e.name);
        ui.label(format!("Тип: {}", e.kind.title()));
        ui.label(format!(
            "Позиция: {:.1}, {:.1}, {:.1}",
            e.pos.x, e.pos.y, e.pos.z
        ));
        ui.label(
            RichText::new("Остановите симуляцию (Esc / F5) для редактирования.")
                .small()
                .color(theme::ACCENT),
        );
        return;
    }

    let snap = app.capture_snapshot();
    let mut discrete_change = false;
    let mut drag_started = false;
    let mut drag_stopped = false;
    let mut drag_changed = false;
    let mut action_drop = false;
    let mut action_grid = false;
    let mut action_reset_rot = false;
    let mut action_reset_scale = false;

    let mat_names: Vec<String> = app.scene.materials.iter().map(|m| m.name.clone()).collect();
    let mesh_id_opt = app.scene.entities[idx].mesh;
    let e = &mut app.scene.entities[idx];

    ui.label(RichText::new("Имя").small().color(theme::TEXT_MUTED));
    let name_resp = ui.text_edit_singleline(&mut e.name);
    if name_resp.gained_focus() {
        app.history.begin_drag("Переименование", snap.clone());
    }
    if name_resp.lost_focus() {
        app.history.commit_drag(true);
    }

    ui.horizontal(|ui| {
        ui.label("Тип:");
        egui::ComboBox::from_id_salt("entity_kind")
            .selected_text(e.kind.title())
            .show_ui(ui, |ui| {
                for k in ALL_KINDS {
                    if ui.selectable_value(&mut e.kind, k, k.title()).changed() {
                        discrete_change = true;
                    }
                }
            });
    });

    ui.horizontal(|ui| {
        if ui.checkbox(&mut e.solid, "Твёрдый").changed() {
            discrete_change = true;
        }
        if ui.checkbox(&mut e.hidden, "Скрыт").changed() {
            discrete_change = true;
        }
    });

    ui.separator();
    ui.strong("Трансформ (Hammer)");
    let (s, st, c) = vec3_editor(ui, "Позиция", &mut e.pos, 1.0, None);
    drag_started |= s;
    drag_stopped |= st;
    drag_changed |= c;
    let (s, st, c) = vec3_editor(ui, "Углы (P/Y/R)", &mut e.angles, 0.5, None);
    drag_started |= s;
    drag_stopped |= st;
    drag_changed |= c;
    let (s, st, c) = vec3_editor(ui, "Масштаб", &mut e.scale, 0.05, Some(0.01));
    drag_started |= s;
    drag_stopped |= st;
    drag_changed |= c;

    ui.horizontal_wrapped(|ui| {
        if ui.small_button("К полу").on_hover_text("End").clicked() {
            action_drop = true;
        }
        if ui
            .small_button("К сетке")
            .on_hover_text("Ctrl+Shift+G")
            .clicked()
        {
            action_grid = true;
        }
        if ui.small_button("Сброс углов").clicked() {
            action_reset_rot = true;
        }
        if ui.small_button("Сброс масштаба").clicked() {
            action_reset_scale = true;
        }
    });

    ui.horizontal(|ui| {
        ui.label("Оттенок:");
        let mut rgb = [e.tint.x, e.tint.y, e.tint.z];
        if ui.color_edit_button_rgb(&mut rgb).changed() {
            e.tint = xsource::Vec3::from_array(rgb);
            discrete_change = true;
        }
    });

    if e.mesh.is_some() {
        let cur_mat = e
            .material
            .and_then(|i| mat_names.get(i as usize).map(String::as_str))
            .unwrap_or("Из меша");
        ui.horizontal(|ui| {
            ui.label("Материал:");
            egui::ComboBox::from_id_salt("entity_mat")
                .selected_text(cur_mat)
                .width(155.0)
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_value(&mut e.material, None, "Из меша")
                        .changed()
                    {
                        discrete_change = true;
                    }
                    for (mi, name) in mat_names.iter().enumerate() {
                        if ui
                            .selectable_value(&mut e.material, Some(mi as u32), name)
                            .changed()
                        {
                            discrete_change = true;
                        }
                    }
                });
        });
    }

    match e.kind {
        Kind::Light => {
            ui.separator();
            ui.strong("Параметры света");
            let r = ui.add(
                egui::DragValue::new(&mut e.power)
                    .speed(4.0)
                    .range(1.0..=5000.0)
                    .prefix("Мощность: "),
            );
            drag_started |= r.drag_started();
            drag_stopped |= r.drag_stopped();
            drag_changed |= r.changed();
        }
        Kind::Door => {
            ui.separator();
            ui.strong("Параметры двери");
            let (s, st, c) = vec3_editor(ui, "Ход", &mut e.travel, 1.0, None);
            drag_started |= s;
            drag_stopped |= st;
            drag_changed |= c;
            let r = ui.add(
                egui::DragValue::new(&mut e.power)
                    .speed(2.0)
                    .range(1.0..=2048.0)
                    .prefix("Скорость: "),
            );
            drag_started |= r.drag_started();
            drag_stopped |= r.drag_stopped();
            drag_changed |= r.changed();
        }
        _ => {}
    }

    if drag_started {
        app.history.begin_drag("Изменение объекта", snap.clone());
    }
    if drag_stopped {
        app.history.commit_drag(true);
    } else if discrete_change || (drag_changed && !drag_started) {
        app.history.push("Изменение объекта", snap.clone());
    }

    if action_drop {
        app.drop_selected_to_floor();
    } else if action_grid {
        app.align_selected_to_grid();
    } else if action_reset_rot {
        app.reset_selected_angles();
    } else if action_reset_scale {
        app.reset_selected_scale();
    }

    // Live Skeletal Animation Previewer (when entity mesh has skeleton)
    if let Some(mid) = mesh_id_opt
        && app
            .scene
            .meshes
            .get(mid)
            .is_some_and(|m| m.skeleton.is_some())
    {
        ui.separator();
        skeleton_preview_section(app, ui, mid);
    }

    // KeyValues section
    ui.separator();
    let kv_snap = app.capture_snapshot();
    let mut kv_changed = false;
    let e = &mut app.scene.entities[idx];
    ui.strong("Свойства KeyValues");
    let mut remove_prop = None;
    for (pi, (k, v)) in e.properties.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            let rk = ui.add(egui::TextEdit::singleline(k).desired_width(98.0));
            let rv = ui.add(egui::TextEdit::singleline(v).desired_width(130.0));
            if rk.changed() || rv.changed() {
                kv_changed = true;
            }
            if ui
                .small_button("x")
                .on_hover_text("Удалить свойство")
                .clicked()
            {
                remove_prop = Some(pi);
            }
        });
    }
    if let Some(pi) = remove_prop {
        e.properties.remove(pi);
        kv_changed = true;
    }
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut app.new_prop_key)
                .hint_text("ключ")
                .desired_width(98.0),
        );
        ui.add(
            egui::TextEdit::singleline(&mut app.new_prop_val)
                .hint_text("значение")
                .desired_width(130.0),
        );
        if ui
            .small_button("+")
            .on_hover_text("Добавить свойство")
            .clicked()
            && !app.new_prop_key.trim().is_empty()
        {
            app.scene.entities[idx]
                .properties
                .push((app.new_prop_key.trim().to_owned(), app.new_prop_val.clone()));
            app.new_prop_key.clear();
            app.new_prop_val.clear();
            kv_changed = true;
        }
    });
    if kv_changed {
        app.history.push("Правка KeyValues", kv_snap);
    }
}

fn skeleton_preview_section(app: &mut StudioApp, ui: &mut Ui, mesh_id: usize) {
    let Some(skel) = app
        .scene
        .meshes
        .get(mesh_id)
        .and_then(|m| m.skeleton.as_ref())
        .cloned()
    else {
        return;
    };

    app.anim_preview.mesh_id = Some(mesh_id);
    if !skel.sequences.is_empty() && app.anim_preview.sequence >= skel.sequences.len() {
        app.anim_preview.sequence = 0;
    }

    egui::Frame::NONE
        .fill(theme::BG_ELEVATED)
        .stroke(Stroke::new(1.0, theme::BORDER))
        .corner_radius(12.0)
        .inner_margin(egui::Margin::same(6))
        .show(ui, |ui| {
            ui.strong("Анимация скелета");
            ui.label(
                RichText::new(format!(
                    "Кости: {}  •  Клипы: {}  •  Последовательности: {}",
                    skel.bones.len(),
                    skel.clips.len(),
                    skel.sequences.len()
                ))
                .small()
                .color(theme::TEXT_MUTED),
            );

            if skel.sequences.is_empty() {
                ui.label(
                    RichText::new("У модели нет последовательностей анимации.")
                        .small()
                        .color(theme::TEXT_MUTED),
                );
                return;
            }

            if skel.sequences.len() > 16 {
                ui.add(
                    egui::TextEdit::singleline(&mut app.anim_preview.seq_search)
                        .hint_text("Фильтр последовательности…")
                        .desired_width(f32::INFINITY),
                );
            }

            let cur_seq = &skel.sequences[app.anim_preview.sequence];
            let cur_label = if cur_seq.activity.is_empty() {
                cur_seq.name.clone()
            } else {
                format!("{} ({})", cur_seq.name, cur_seq.activity)
            };

            let mut pose_changed = false;
            let q = app.anim_preview.seq_search.trim().to_ascii_lowercase();
            egui::ComboBox::from_id_salt("skel_seq_combo")
                .selected_text(cur_label)
                .width(ui.available_width())
                .show_ui(ui, |ui| {
                    for (si, seq) in skel.sequences.iter().enumerate() {
                        if !q.is_empty()
                            && !seq.name.to_ascii_lowercase().contains(&q)
                            && !seq.activity.to_ascii_lowercase().contains(&q)
                        {
                            continue;
                        }
                        let text = if seq.activity.is_empty() {
                            format!("{si}: {}", seq.name)
                        } else {
                            format!("{si}: {} [{}]", seq.name, seq.activity)
                        };
                        if ui
                            .selectable_value(&mut app.anim_preview.sequence, si, text)
                            .changed()
                        {
                            app.anim_preview.time = 0.0;
                            app.anim_preview.looping = seq.looping;
                            pose_changed = true;
                        }
                    }
                });

            let clip = skel
                .clips
                .get(skel.sequences[app.anim_preview.sequence].clip_index as usize);
            let (fps, max_frame, duration) = if let Some(c) = clip {
                let fps = c.fps.max(1.0);
                let mf = c.frame_count.saturating_sub(1);
                (fps, mf, mf as f32 / fps)
            } else {
                (30.0, 0, 0.0)
            };

            let mut do_reset = false;
            ui.horizontal_wrapped(|ui| {
                let play_text = if app.anim_preview.playing {
                    "Пауза"
                } else {
                    "Пуск"
                };
                let play_fill = if app.anim_preview.playing {
                    theme::SELECTED
                } else {
                    theme::PLAY_GREEN
                };
                if ui
                    .add(
                        egui::Button::new(RichText::new(play_text).strong().color(Color32::WHITE))
                            .fill(play_fill),
                    )
                    .clicked()
                {
                    app.anim_preview.playing = !app.anim_preview.playing;
                    if app.anim_preview.playing {
                        pose_changed = true;
                    }
                }
                ui.checkbox(&mut app.anim_preview.looping, "Цикл");
                if ui.small_button("Сброс позы").clicked() {
                    do_reset = true;
                }
            });

            if max_frame > 0 {
                let mut frame = (app.anim_preview.time * fps).clamp(0.0, max_frame as f32);
                let scrub = ui.add(
                    egui::Slider::new(&mut frame, 0.0..=(max_frame as f32))
                        .fixed_decimals(1)
                        .text(format!("/ {max_frame} к.")),
                );
                if scrub.changed() {
                    app.anim_preview.playing = false;
                    app.anim_preview.time = frame / fps;
                    pose_changed = true;
                }
                ui.label(
                    RichText::new(format!(
                        "Время: {:.2} / {:.2} с  ({:.0} FPS)",
                        app.anim_preview.time, duration, fps
                    ))
                    .small()
                    .color(theme::TEXT_MUTED),
                );
            } else {
                ui.label(
                    RichText::new("Статичная поза (1 кадр)")
                        .small()
                        .color(theme::TEXT_MUTED),
                );
            }

            ui.add(
                egui::Slider::new(&mut app.anim_preview.speed, 0.1..=3.0)
                    .fixed_decimals(2)
                    .text("Скорость"),
            );

            if do_reset {
                app.reset_anim_preview_pose();
            } else if pose_changed {
                app.apply_anim_preview_pose();
            }
        });
}

fn vec3_editor(
    ui: &mut Ui,
    label: &str,
    v: &mut xsource::Vec3,
    speed: f32,
    min: Option<f32>,
) -> (bool, bool, bool) {
    ui.label(RichText::new(label).small().color(theme::TEXT_MUTED));
    let mut started = false;
    let mut stopped = false;
    let mut changed = false;
    ui.horizontal(|ui| {
        for (axis, prefix, color) in [
            (0, "X ", Color32::from_rgb(0xe0, 0x6c, 0x6c)),
            (1, "Y ", Color32::from_rgb(0x6c, 0xc8, 0x82)),
            (2, "Z ", Color32::from_rgb(0x6c, 0xa2, 0xe0)),
        ] {
            let mut dv = egui::DragValue::new(&mut v[axis])
                .speed(speed)
                .prefix(prefix);
            if let Some(m) = min {
                dv = dv.range(m..=100_000.0);
            }
            ui.colored_label(color, "");
            let r = ui.add(dv);
            started |= r.drag_started();
            stopped |= r.drag_stopped();
            changed |= r.changed();
        }
    });
    (started, stopped, changed)
}

fn inspector_materials(app: &mut StudioApp, ui: &mut Ui) {
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut app.material_search)
                .hint_text("Поиск материала…")
                .desired_width(155.0),
        );
        if ui
            .add_enabled(!app.playing, egui::Button::new("+ Новый"))
            .clicked()
        {
            let before = app.capture_snapshot();
            let n = app.scene.materials.len();
            let mut m = xsource::Material::new(&format!("Материал {n}"), 0xb8bec4);
            m.style = 1;
            app.scene.materials.push(m);
            app.selected_material = n;
            app.needs_upload = true;
            app.history.push("Новый материал", before);
        }
    });
    ui.separator();

    let query = app.material_search.to_ascii_lowercase();
    ScrollArea::vertical()
        .id_salt("materials_list")
        .max_height(180.0)
        .show(ui, |ui| {
            for (i, m) in app.scene.materials.iter().enumerate() {
                if !query.is_empty() && !m.name.to_ascii_lowercase().contains(&query) {
                    continue;
                }
                if ui
                    .selectable_label(app.selected_material == i, format!("{i}: {}", m.name))
                    .clicked()
                {
                    app.selected_material = i;
                }
            }
        });

    ui.separator();
    let snap = app.capture_snapshot();
    let mut discrete = false;
    let mut drag_started = false;
    let mut drag_stopped = false;
    let Some(m) = app.scene.materials.get_mut(app.selected_material) else {
        return;
    };
    ui.add_enabled_ui(!app.playing, |ui| {
        ui.label(RichText::new("Название").small().color(theme::TEXT_MUTED));
        let nr = ui.text_edit_singleline(&mut m.name);
        if nr.gained_focus() {
            drag_started = true;
        }
        if nr.lost_focus() {
            drag_stopped = true;
        }
        ui.horizontal(|ui| {
            ui.label("Цвет:");
            let mut rgb = [m.color.x, m.color.y, m.color.z];
            if ui.color_edit_button_rgb(&mut rgb).changed() {
                m.color = xsource::Vec3::from_array(rgb);
                discrete = true;
            }
        });
        for r in [
            ui.add(egui::Slider::new(&mut m.roughness, 0.1..=1.0).text("Шероховатость")),
            ui.add(egui::Slider::new(&mut m.metal, 0.0..=1.0).text("Металличность")),
            ui.add(egui::Slider::new(&mut m.emission, 0.0..=8.0).text("Свечение")),
        ] {
            drag_started |= r.drag_started();
            drag_stopped |= r.drag_stopped();
        }
        let style_name = MATERIAL_STYLES
            .iter()
            .find(|(id, _)| *id == m.style)
            .map_or("Свой", |(_, n)| *n);
        egui::ComboBox::from_label("Стиль")
            .selected_text(style_name)
            .show_ui(ui, |ui| {
                for (id, label) in MATERIAL_STYLES {
                    if ui.selectable_value(&mut m.style, id, label).changed() {
                        discrete = true;
                    }
                }
            });
        if ui
            .checkbox(&mut m.alpha_test, "Альфа-вырез (alpha test)")
            .changed()
        {
            discrete = true;
        }
        if let Some(tex) = &m.texture {
            ui.label(
                RichText::new(format!("Текстура: {} x {} px", tex.width, tex.height))
                    .small()
                    .color(theme::TEXT_MUTED),
            );
        } else {
            ui.label(
                RichText::new("Процедурный материал (без VTF)")
                    .small()
                    .color(theme::TEXT_MUTED),
            );
        }
    });
    if drag_started {
        app.history.begin_drag("Правка материала", snap.clone());
    }
    if drag_stopped {
        app.history.commit_drag(true);
    } else if discrete {
        app.history.push("Правка материала", snap);
    }
}

fn inspector_scene(app: &mut StudioApp, ui: &mut Ui) {
    ui.label(
        RichText::new("Название уровня")
            .small()
            .color(theme::TEXT_MUTED),
    );
    ui.text_edit_singleline(&mut app.scene.name);
    ui.separator();

    ui.strong("Пресеты атмосферы");
    let mut chosen_preset = None;
    ui.horizontal_wrapped(|ui| {
        for (preset, title) in AtmospherePreset::ALL {
            if ui
                .add_enabled(!app.playing, egui::Button::new(title))
                .clicked()
            {
                chosen_preset = Some(preset);
            }
        }
    });
    if let Some(preset) = chosen_preset {
        app.apply_atmosphere_preset(preset);
    }

    ui.separator();
    ui.strong("Солнце и атмосфера");
    let snap = app.capture_snapshot();
    let dir = app.scene.sun.try_normalize().unwrap_or(xsource::Vec3::Z);
    let mut elev = dir.z.asin().to_degrees();
    let mut azim = dir.y.atan2(dir.x).to_degrees();
    let r1 = ui.add(egui::Slider::new(&mut elev, 5.0..=89.0).text("Наклон °"));
    let r2 = ui.add(egui::Slider::new(&mut azim, -180.0..=180.0).text("Азимут °"));
    if r1.changed() || r2.changed() {
        let e_rad = elev.to_radians();
        let a_rad = azim.to_radians();
        app.scene.sun = xsource::Vec3::new(
            e_rad.cos() * a_rad.cos(),
            e_rad.cos() * a_rad.sin(),
            e_rad.sin(),
        )
        .normalize();
    }
    let r3 = ui.add(egui::Slider::new(&mut app.scene.sunlight, 0.0..=6.0).text("Сила солнца"));
    let r4 = ui.add(egui::Slider::new(&mut app.scene.haze, 0.0..=0.001).text("Дымка"));
    if r1.drag_started() || r2.drag_started() || r3.drag_started() || r4.drag_started() {
        app.history.begin_drag("Настройка атмосферы", snap);
    }
    if r1.drag_stopped() || r2.drag_stopped() || r3.drag_stopped() || r4.drag_stopped() {
        app.history.commit_drag(true);
    }

    ui.separator();
    ui.strong("Камера и рендер");
    ui.add(egui::Slider::new(&mut app.scene.camera.fov, 30.0..=120.0).text("FOV °"));
    ui.add(egui::Slider::new(&mut app.fly_speed, 40.0..=3000.0).text("Скорость полёта"));
    ui.add(egui::Slider::new(&mut app.options.exposure, 0.1..=4.0).text("Экспозиция"));
    ui.add(egui::Slider::new(&mut app.options.bloom, 0.0..=0.5).text("Свечение"));
    ui.checkbox(&mut app.options.flashlight, "Фонарь камеры");
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(&mut app.options.shadows, "Тени");
        ui.checkbox(&mut app.options.ao, "SSAO");
        ui.checkbox(&mut app.options.normal_maps, "Карты нормалей");
        ui.checkbox(&mut app.options.aa, "FXAA");
        ui.checkbox(&mut app.options.grid, "Сетка");
    });

    ui.separator();
    ui.strong("RTX Ray Tracing (wgpu Ray Query)");
    let rt_avail = app.renderer.capabilities().ray_tracing;
    if !rt_avail {
        ui.label(
            RichText::new("Недоступно на текущем адаптере — используется растеризация.")
                .small()
                .color(theme::TEXT_MUTED),
        );
    }
    ui.add_enabled_ui(rt_avail, |ui| {
        ui.checkbox(
            &mut app.options.rtx_shadows,
            "RTX Тени (мягкое солнце + лампы)",
        );
        ui.checkbox(&mut app.options.rtx_reflections, "RTX Отражения");
        ui.checkbox(&mut app.options.rtx_gi, "RTX GI (непрямой свет / RTAO)");
        ui.checkbox(&mut app.options.rtx_relight, "RTX Релайт (замена lightmap)");
    });

    ui.separator();
    ui.strong("Апскейлинг и DLSS");
    egui::ComboBox::from_id_salt("upscale_mode_combo")
        .selected_text(app.options.upscale.title())
        .width(ui.available_width())
        .show_ui(ui, |ui| {
            for mode in xsource_renderer::UpscaleMode::ALL {
                ui.selectable_value(&mut app.options.upscale, mode, mode.title());
            }
        });
    let in_sz = app.renderer.internal_size();
    let out_sz = app.renderer.output_size();
    ui.label(
        RichText::new(format!(
            "Разрешение: {}x{} -> {}x{}",
            in_sz[0], in_sz[1], out_sz[0], out_sz[1]
        ))
        .small()
        .color(theme::TEXT_MUTED),
    );
    ui.label(
        RichText::new(&app.renderer.capabilities().dlss.summary)
            .small()
            .color(theme::TEXT_MUTED),
    );

    ui.separator();
    ui.strong("Оборудование и сводка");
    let info = app.render_state.adapter.get_info();
    ui.label(format!("GPU: {}", info.name));
    ui.label(format!("Бэкенд: {:?}", info.backend));
    ui.label(format!(
        "Сущности: {}  •  Меши: {}  •  Материалы: {}",
        app.scene.entities.len(),
        app.scene.meshes.len(),
        app.scene.materials.len()
    ));
    ui.label(format!("Треугольники: {}", app.scene.triangles()));
    ui.label(match &app.scene.lightmap {
        Some(lm) => format!("Lightmap: {} x {} px", lm.width, lm.height),
        None => "Lightmap: нет (реальное время)".into(),
    });
}

pub fn bottom_panel(app: &mut StudioApp, ui: &mut Ui) {
    theme::dock(ui);
    ui.horizontal(|ui| {
        ui.selectable_value(&mut app.bottom_tab, BottomTab::Project, "Проект");
        ui.selectable_value(
            &mut app.bottom_tab,
            BottomTab::Content,
            "Контент Source / VPK",
        );
        ui.selectable_value(&mut app.bottom_tab, BottomTab::Profiler, "Профайлер");
        ui.selectable_value(&mut app.bottom_tab, BottomTab::Console, "Консоль");
    });
    ui.separator();

    match app.bottom_tab {
        BottomTab::Project => project_ui::project_tab(app, ui),
        BottomTab::Content => content_tab(app, ui),
        BottomTab::Profiler => profiler::profiler_tab(app, ui),
        BottomTab::Console => console_tab(app, ui),
    }
}

fn content_tab(app: &mut StudioApp, ui: &mut Ui) {
    let map_count = app
        .content_items
        .iter()
        .filter(|s| s.ends_with(".bsp") || s.ends_with(".vmf"))
        .count();
    let mdl_count = app
        .content_items
        .iter()
        .filter(|s| s.ends_with(".mdl"))
        .count();

    ui.horizontal_wrapped(|ui| {
        if ui.button("+ Подключить игру / VPK").clicked() {
            app.mount_dialog();
        }
        ui.separator();
        ui.selectable_value(&mut app.content_filter, ContentFilter::All, "Все");
        ui.selectable_value(
            &mut app.content_filter,
            ContentFilter::Maps,
            format!("Карты ({map_count})"),
        );
        ui.selectable_value(
            &mut app.content_filter,
            ContentFilter::Models,
            format!("Модели ({mdl_count})"),
        );
        ui.selectable_value(
            &mut app.content_filter,
            ContentFilter::Materials,
            "Материалы",
        );
        ui.add(
            egui::TextEdit::singleline(&mut app.content_search)
                .hint_text("Поиск ассета (например d1_trainstation)…")
                .desired_width(240.0),
        );
    });
    if !app.mounts.is_empty() {
        let joined = app
            .mounts
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join("  •  ");
        ui.label(
            RichText::new(format!(
                "Подключено: {joined}  •  Двойной клик: .bsp/.vmf — открыть карту, .mdl — вставить перед камерой"
            ))
            .small()
            .color(theme::TEXT_MUTED),
        );
    }
    ui.separator();

    let query = app.content_search.to_ascii_lowercase();
    let filter = app.content_filter;
    let mut open_asset = None;
    let mut insert_model = None;

    ScrollArea::vertical()
        .id_salt("content_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if app.content_items.is_empty() {
                ui.label(
                    RichText::new(
                        "Нет подключённых каталогов Source. Нажмите «+ Подключить игру / VPK» и выберите папку с gameinfo.txt или *_dir.vpk.",
                    )
                    .color(theme::TEXT_MUTED),
                );
                return;
            }
            let mut shown = 0usize;
            for item in &app.content_items {
                let is_map = item.ends_with(".bsp") || item.ends_with(".vmf");
                let is_mdl = item.ends_with(".mdl");
                let is_mat = item.ends_with(".vmt") || item.ends_with(".vtf");
                let matches_filter = match filter {
                    ContentFilter::All => true,
                    ContentFilter::Maps => is_map,
                    ContentFilter::Models => is_mdl,
                    ContentFilter::Materials => is_mat,
                };
                if !matches_filter {
                    continue;
                }
                if !query.is_empty() && !item.to_ascii_lowercase().contains(&query) {
                    continue;
                }
                shown += 1;
                if shown > 300 {
                    ui.label(
                        RichText::new("Показаны первые 300 записей — уточните поиск.")
                            .small()
                            .color(theme::TEXT_MUTED),
                    );
                    break;
                }
                ui.horizontal(|ui| {
                    if ui.small_button("Открыть").clicked() {
                        open_asset = Some(item.clone());
                    }
                    if is_mdl
                        && ui
                            .add_enabled(!app.playing, egui::Button::new("Вставить").small())
                            .clicked()
                    {
                        insert_model = Some(item.clone());
                    }
                    let tag = if is_map {
                        ("[MAP]", theme::PLAY_GREEN)
                    } else if is_mdl {
                        ("[MDL]", theme::ACCENT_BLUE)
                    } else {
                        ("[MAT]", theme::TEXT_MUTED)
                    };
                    ui.colored_label(tag.1, RichText::new(tag.0).small().monospace());
                    let resp = ui.selectable_label(false, RichText::new(item).monospace());
                    if resp.double_clicked() {
                        if is_mdl && !app.playing {
                            insert_model = Some(item.clone());
                        } else {
                            open_asset = Some(item.clone());
                        }
                    }
                });
            }
            if shown == 0 {
                ui.label(RichText::new("Совпадений нет").color(theme::TEXT_MUTED));
            }
        });

    if let Some(asset) = open_asset {
        app.open_content_asset(&asset);
    }
    if let Some(asset) = insert_model {
        app.insert_model_asset(&asset);
    }
}

fn console_tab(app: &mut StudioApp, ui: &mut Ui) {
    ui.horizontal(|ui| {
        ui.label(format!(
            "Заметки сцены: {}  •  События редактора: {}",
            app.scene.notes.len(),
            app.log.len()
        ));
        if ui.small_button("Очистить журнал").clicked() {
            app.log.clear();
        }
    });
    ui.separator();
    ScrollArea::vertical()
        .id_salt("console_scroll")
        .auto_shrink([false, false])
        .stick_to_bottom(true)
        .show(ui, |ui| {
            for note in &app.scene.notes {
                ui.monospace(RichText::new(format!("[сцена] {note}")).color(theme::TEXT_MUTED));
            }
            for entry in &app.log {
                ui.monospace(entry);
            }
        });
}

pub fn tech_window(app: &mut StudioApp, ctx: &egui::Context) {
    if !app.show_tech_window {
        return;
    }
    let mut open = app.show_tech_window;
    egui::Window::new("Технологии Xsource")
        .open(&mut open)
        .resizable(false)
        .default_width(440.0)
        .show(ctx, |ui| {
            let info = app.render_state.adapter.get_info();
            ui.strong("Активные возможности Xsource");
            ui.label(format!("Адаптер: {} ({:?})", info.name, info.backend));
            ui.label("• Forward HDR (Rgba16Float), Motion Vectors (Rg16Float), ACES Filmic");
            ui.label("• Текстурный атлас с мип-уровнями и HDR lightmap BSP");
            ui.label(format!(
                "• RTX Ray Query (BLAS/TLAS): {}",
                if app.renderer.capabilities().ray_tracing {
                    "поддерживается"
                } else {
                    "недоступно (fallback)"
                }
            ));
            ui.label(format!(
                "• Апскейлер: {} | {}",
                app.options.upscale.title(),
                app.renderer.capabilities().dlss.summary
            ));
            ui.label("• Source 1 Entity I/O VM, скелетная анимация MDL, .vcd, 3D-аудио");
            ui.label(
                "• Проекты xproject.json, импорт gameinfo.txt / VPK / GMA, экспорт xsource-player",
            );
            ui.separator();
            ui.label("Подробная матрица совместимости: docs/roadmap_hl2_rtx.md");
        });
    app.show_tech_window = open;
}
