//! Russian-language editor panels: top bar, hierarchy/palette, inspector (with I/O & skeleton preview),
//! content browser, live profiler and console.
use crate::{
    builder_tools::CameraPreset,
    editor::{AtmospherePreset, BottomTab, ContentFilter, LeftTab, RightTab, StudioApp},
    icons::{self, Mark, tab},
    io_inspector, palette, profiler, project_ui, theme,
};
use eframe::egui::{self, Color32, RichText, ScrollArea, Stroke, Ui};
use xsource::Kind;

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
        crate::workspace::menu_start(ui);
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

        egui::containers::menu::MenuButton::new("Справка").ui(ui, |ui| {
            if ui.button("Движок и оборудование…").clicked() {
                app.show_tech_window = true;
                ui.close();
            }
            if ui.button("Открыть профайлер").clicked() {
                app.show_bottom = true;
                app.bottom_tab = BottomTab::Profiler;
                ui.close();
            }
        });
        crate::workspace::menu_end(app, ui);
    });
    ui.separator();
    crate::workspace::tools(app, ui);
}

pub fn left_panel(app: &mut StudioApp, ui: &mut Ui) {
    theme::dock(ui);
    let config = xsource::wild::Config::from_scene(&app.scene);
    if config.is_none() && app.left_tab == LeftTab::Map {
        app.left_tab = LeftTab::Hierarchy;
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 3.;
        ui.spacing_mut().button_padding.x = 5.;
        if config.is_some() {
            tab(ui, &mut app.left_tab, LeftTab::Map, "Карта");
        }
        tab(ui, &mut app.left_tab, LeftTab::Hierarchy, "Иерархия");
        tab(ui, &mut app.left_tab, LeftTab::Palette, "Палитра");
        if app.left_tab == LeftTab::Hierarchy {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_enabled_ui(!app.playing, |ui| {
                    egui::containers::menu::MenuButton::new("+").ui(ui, |ui| {
                        palette::create_menu_items(app, ui);
                    });
                });
            });
        }
    });
    ui.separator();

    match app.left_tab {
        LeftTab::Map => {
            if let Some(c) = config {
                crate::terrain_panel::show(app, ui, c);
            }
        }
        LeftTab::Hierarchy => hierarchy_tab(app, ui),
        LeftTab::Palette => palette::palette_panel(app, ui),
    }
}

fn hierarchy_tab(app: &mut StudioApp, ui: &mut Ui) {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(egui::vec2(20., 24.), egui::Sense::hover());
        icons::paint(ui.painter(), r.center(), Mark::Search, theme::TEXT_MUTED);
        ui.add(
            egui::TextEdit::singleline(&mut app.hierarchy_search)
                .hint_text("Найти объект")
                .desired_width(f32::INFINITY),
        );
    });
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

    let query = app.hierarchy_search.trim().to_lowercase();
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
                && !e.name.to_lowercase().contains(&query)
                && !e
                    .property("classname")
                    .is_some_and(|c| c.to_lowercase().contains(&query))
                && !e
                    .property("targetname")
                    .is_some_and(|t| t.to_lowercase().contains(&query))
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

    if visible_order.is_empty() {
        ui.add_space(12.);
        ui.label(RichText::new("Объектов не найдено").color(theme::TEXT_MUTED));
        if ui.button("Сбросить фильтры").clicked() {
            app.hierarchy_search.clear();
            app.hierarchy_filter = None;
        }
        return;
    }
    ui.spacing_mut().item_spacing.y = 1.;
    ScrollArea::vertical()
        .id_salt("hierarchy_scroll")
        .auto_shrink([false, false])
        .show_rows(ui, 27., visible_order.len(), |ui, range| {
            for &idx in &visible_order[range] {
                let e = &app.scene.entities[idx];
                let selected = app.is_selected(idx);
                let (r, _) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width() - 5., 27.),
                    egui::Sense::hover(),
                );
                let mut name_rect = r;
                name_rect.max.x -= 27.;
                let mut vis_rect = r;
                vis_rect.min.x = name_rect.max.x;
                let name = ui.interact(
                    name_rect,
                    ui.make_persistent_id(("object", idx)),
                    egui::Sense::click(),
                );
                name.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::Button, true, selected, &e.name)
                });
                let vis = ui.interact(
                    vis_rect,
                    ui.make_persistent_id(("visible", idx)),
                    egui::Sense::click(),
                );
                let p = ui.painter();
                if selected || name.hovered() || vis.hovered() {
                    p.rect_filled(
                        r,
                        4.,
                        if selected {
                            theme::SELECTED
                        } else {
                            theme::BG_ELEVATED
                        },
                    );
                }
                if selected {
                    p.vline(
                        r.left() + 1.,
                        r.top() + 4. ..=r.bottom() - 4.,
                        Stroke::new(2., theme::ACCENT),
                    );
                }
                let muted = theme::TEXT_MUTED;
                icons::paint(
                    p,
                    r.left_center() + egui::vec2(16., 0.),
                    icons::object(e.kind),
                    if e.hidden {
                        muted
                    } else {
                        theme::kind_color(e.kind)
                    },
                );
                let text = p.with_clip_rect(p.clip_rect().intersect(name_rect));
                text.text(
                    r.left_center() + egui::vec2(33., 0.),
                    egui::Align2::LEFT_CENTER,
                    &e.name,
                    egui::FontId::proportional(13.5),
                    if e.hidden {
                        muted
                    } else if selected {
                        theme::ACCENT
                    } else {
                        theme::TEXT_PRIMARY
                    },
                );
                icons::paint(
                    p,
                    vis_rect.center(),
                    if e.hidden { Mark::Hidden } else { Mark::Eye },
                    if vis.hovered() {
                        theme::ACCENT
                    } else if selected || e.hidden {
                        muted
                    } else {
                        muted.gamma_multiply(0.52)
                    },
                );
                if vis
                    .on_hover_text(if e.hidden {
                        "Показать"
                    } else {
                        "Скрыть"
                    })
                    .clicked()
                {
                    toggle_vis = Some(idx);
                }
                if name.clicked() {
                    click_select = Some((idx, mods.command, mods.shift));
                }
                if name.double_clicked() {
                    double_focus = Some(idx);
                }
                name.on_hover_text(format!(
                    "{}  ·  {}\nДвойной щелчок — фокус",
                    e.kind.title(),
                    e.name
                ));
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
        ui.spacing_mut().button_padding.x = 5.;
        ui.spacing_mut().item_spacing.x = 3.;
        tab(ui, &mut app.right_tab, RightTab::Object, "Объект");
        tab(ui, &mut app.right_tab, RightTab::Io, "Связи");
        tab(ui, &mut app.right_tab, RightTab::Materials, "Материалы");
        tab(ui, &mut app.right_tab, RightTab::Scene, "Сцена");
        if icons::action(
            ui,
            Mark::Settings,
            "",
            app.right_tab == RightTab::Graphics,
            "Графика",
        )
        .clicked()
        {
            app.right_tab = RightTab::Graphics;
        }
    });
    ui.separator();
    ScrollArea::vertical()
        .id_salt(("inspector_scroll", app.right_tab as u8))
        .auto_shrink([false, false])
        .show(ui, |ui| match app.right_tab {
            RightTab::Object => inspector_object(app, ui),
            RightTab::Io => io_inspector::io_inspector_ui(app, ui),
            RightTab::Materials => inspector_materials(app, ui),
            RightTab::Scene => inspector_scene(app, ui),
            RightTab::Graphics => crate::video::graphics(ui, &app.renderer, &mut app.options),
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

    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(egui::vec2(20., 24.), egui::Sense::hover());
        icons::paint(
            ui.painter(),
            r.center(),
            icons::object(e.kind),
            theme::kind_color(e.kind),
        );
        ui.strong(e.kind.title());
        ui.small(format!("  #{idx}"));
    });
    let name_resp = ui.add(
        egui::TextEdit::singleline(&mut e.name)
            .desired_width(f32::INFINITY)
            .hint_text("Имя объекта"),
    );
    app.history.widget(
        "Переименование",
        &snap,
        name_resp.gained_focus(),
        name_resp.changed(),
        name_resp.lost_focus(),
    );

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
    ui.strong("Трансформация");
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

    app.history.widget(
        "Изменение объекта",
        &snap,
        drag_started,
        drag_changed || discrete_change,
        drag_stopped,
    );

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
        let column = ((ui.available_width() - ui.spacing().item_spacing.x * 2.) / 3.).floor();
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
            let r = ui.add_sized([column, 25.], dv);
            ui.painter().vline(
                r.rect.left() + 1.,
                r.rect.top() + 4. ..=r.rect.bottom() - 4.,
                Stroke::new(2., color),
            );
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

    let query = app.material_search.to_lowercase();
    ScrollArea::vertical()
        .id_salt("materials_list")
        .max_height(180.0)
        .show(ui, |ui| {
            for (i, m) in app.scene.materials.iter().enumerate() {
                if !query.is_empty() && !m.name.to_lowercase().contains(&query) {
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
        discrete |= nr.changed();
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
            discrete |= r.changed();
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
    app.history.widget(
        "Правка материала",
        &snap,
        drag_started,
        discrete,
        drag_stopped,
    );
}

fn inspector_scene(app: &mut StudioApp, ui: &mut Ui) {
    crate::workspace::terrain(app, ui);
    ui.label(
        RichText::new("Название уровня")
            .small()
            .color(theme::TEXT_MUTED),
    );
    let snap = app.capture_snapshot();
    let name = ui.add_enabled(
        !app.playing,
        egui::TextEdit::singleline(&mut app.scene.name).desired_width(f32::INFINITY),
    );
    app.history.widget(
        "Название уровня",
        &snap,
        name.gained_focus(),
        name.changed(),
        name.lost_focus(),
    );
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
    if !app.playing {
        let controls = [r1, r2, r3, r4];
        app.history.widget(
            "Настройка атмосферы",
            &snap,
            controls.iter().any(|r| r.drag_started()),
            controls.iter().any(|r| r.changed()),
            controls.iter().any(|r| r.drag_stopped()),
        );
    }

    ui.separator();
    ui.strong("Камера");
    let r = ui.add(
        egui::Slider::new(&mut app.scene.camera.fov, 30.0..=120.0)
            .text("Поле зрения")
            .suffix("°"),
    );
    if !app.playing {
        app.history.widget(
            "Поле зрения",
            &snap,
            r.drag_started(),
            r.changed(),
            r.drag_stopped(),
        );
    }
    ui.add(egui::Slider::new(&mut app.fly_speed, 40.0..=3000.0).text("Скорость полёта"));
    ui.checkbox(&mut app.options.flashlight, "Фонарь камеры");
    if icons::action(
        ui,
        Mark::Lens,
        "Графика и цвет",
        false,
        "Открыть настройки изображения",
    )
    .clicked()
    {
        app.right_tab = RightTab::Graphics;
    }
    ui.separator();
    ui.strong("Сводка сцены");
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
                if !query.is_empty() && !item.to_lowercase().contains(&query) {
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
                app.renderer.active_upscale().title(),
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
