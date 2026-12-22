//! Russian-language editor panels: top bar, hierarchy, inspector, content browser and console.
use crate::{
    commands::SceneSnapshot,
    editor::{BottomTab, ContentFilter, RightTab, SpawnItem, StudioApp},
    project_ui, theme,
    viewport::Tool,
};
use eframe::egui::{self, Color32, RichText, ScrollArea, Ui};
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
            if ui.button("Открыть файл…").clicked() {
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
            let has_sel = app.options.selected.is_some() && !app.playing;
            if ui
                .add_enabled(has_sel, egui::Button::new("Дублировать  (Ctrl+D)"))
                .clicked()
            {
                app.duplicate_selected();
                ui.close();
            }
            if ui
                .add_enabled(has_sel, egui::Button::new("Удалить  (Del)"))
                .clicked()
            {
                app.delete_selected();
                ui.close();
            }
            if ui
                .add_enabled(has_sel, egui::Button::new("Сфокусировать  (F)"))
                .clicked()
            {
                app.focus_selected();
                ui.close();
            }
        });

        egui::containers::menu::MenuButton::new("Объект").ui(ui, |ui| {
            for (item, label) in SpawnItem::ALL {
                if ui
                    .add_enabled(!app.playing, egui::Button::new(label))
                    .clicked()
                {
                    app.spawn_primitive(item);
                    ui.close();
                }
            }
        });

        egui::containers::menu::MenuButton::new("Вид").ui(ui, |ui| {
            ui.checkbox(&mut app.show_left, "Иерархия");
            ui.checkbox(&mut app.show_right, "Инспектор");
            ui.checkbox(&mut app.show_bottom, "Контент и консоль");
            ui.separator();
            ui.checkbox(&mut app.options.grid, "Сетка  (G)");
            ui.checkbox(&mut app.options.shadows, "Тени");
            ui.checkbox(&mut app.options.ao, "SSAO");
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
            ui.label(RichText::new("Активно сейчас:").strong());
            ui.label("• wgpu PBR + HDR lightmaps + SSAO + FXAA");
            ui.label("• Проекты xproject.json, импорт Source 1 (VPK/GMA), xsource-player");
            ui.separator();
            ui.label(RichText::new("В разработке (следующий этап):").strong());
            ui.label("• RTX Ray Tracing (BLAS/TLAS, Ray Query)");
            ui.label("• Апскейлинг (TAAU / DLSS)");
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
            (Tool::Move, "Перемещение (W)"),
            (Tool::Rotate, "Вращение (E)"),
            (Tool::Scale, "Масштаб (R)"),
        ] {
            let active = app.gizmo.tool == tool;
            let btn = egui::Button::new(RichText::new(label).color(if active {
                Color32::WHITE
            } else {
                theme::TEXT_PRIMARY
            }))
            .fill(if active {
                theme::ACCENT_BLUE
            } else {
                theme::BG_ELEVATED
            });
            if ui.add_enabled(!app.playing, btn).clicked() {
                app.gizmo.tool = tool;
            }
        }

        ui.separator();
        ui.checkbox(&mut app.options.grid, "Сетка");
        let snap_label = match app.snap_step {
            Some(v) => format!("Шаг: {v:.0}"),
            None => "Шаг: Нет".into(),
        };
        egui::ComboBox::from_id_salt("snap_combo")
            .selected_text(snap_label)
            .width(84.0)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut app.snap_step, None, "Нет");
                for step in [1.0, 4.0, 8.0, 16.0, 32.0, 64.0] {
                    ui.selectable_value(&mut app.snap_step, Some(step), format!("{step:.0}"));
                }
            });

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

        ui.separator();
        let view_label = match app.options.view {
            View::Lit => "Освещение",
            View::Albedo => "Альбедо",
            View::Normal => "Нормали",
            View::Lighting => "Свет",
        };
        egui::ComboBox::from_id_salt("view_mode")
            .selected_text(view_label)
            .width(102.0)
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
                    theme::ACCENT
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

pub fn hierarchy_panel(app: &mut StudioApp, ui: &mut Ui) {
    ui.horizontal(|ui| {
        ui.strong("Иерархия");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_enabled_ui(!app.playing, |ui| {
                egui::containers::menu::MenuButton::new("+ Создать").ui(ui, |ui| {
                    for (item, label) in SpawnItem::ALL {
                        if ui.button(label).clicked() {
                            app.spawn_primitive(item);
                            ui.close();
                        }
                    }
                });
            });
        });
    });
    ui.add(
        egui::TextEdit::singleline(&mut app.hierarchy_search)
            .hint_text("Поиск объекта…")
            .desired_width(f32::INFINITY),
    );
    let filter_label = app.hierarchy_filter.map_or("Все типы", Kind::title);
    egui::ComboBox::from_id_salt("hierarchy_filter")
        .selected_text(filter_label)
        .width(ui.available_width())
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut app.hierarchy_filter, None, "Все типы");
            for k in ALL_KINDS {
                ui.selectable_value(&mut app.hierarchy_filter, Some(k), k.title());
            }
        });
    ui.separator();

    let query = app.hierarchy_search.to_ascii_lowercase();
    let filter = app.hierarchy_filter;
    let mut click_select = None;
    let mut double_focus = None;
    let mut toggle_vis = None;

    ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for (idx, e) in app.scene.entities.iter().enumerate() {
                if let Some(k) = filter
                    && e.kind != k
                {
                    continue;
                }
                if !query.is_empty() && !e.name.to_ascii_lowercase().contains(&query) {
                    continue;
                }
                let selected = app.selected == Some(idx);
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
                        click_select = Some(idx);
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
        let before = SceneSnapshot::capture(&app.scene, app.selected);
        app.scene.entities[idx].hidden = !app.scene.entities[idx].hidden;
        app.history.push("Видимость объекта", before);
    }
    if let Some(idx) = click_select {
        app.selected = Some(idx);
        if !app.playing {
            app.options.selected = Some(idx);
        }
    }
    if let Some(idx) = double_focus {
        app.selected = Some(idx);
        if !app.playing {
            app.options.selected = Some(idx);
            app.focus_selected();
        }
    }
}

pub fn inspector_panel(app: &mut StudioApp, ui: &mut Ui) {
    ui.horizontal(|ui| {
        ui.selectable_value(&mut app.right_tab, RightTab::Object, "Объект");
        ui.selectable_value(&mut app.right_tab, RightTab::Materials, "Материалы");
        ui.selectable_value(&mut app.right_tab, RightTab::Scene, "Сцена");
    });
    ui.separator();

    ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| match app.right_tab {
            RightTab::Object => inspector_object(app, ui),
            RightTab::Materials => inspector_materials(app, ui),
            RightTab::Scene => inspector_scene(app, ui),
        });
}

fn inspector_object(app: &mut StudioApp, ui: &mut Ui) {
    let Some(idx) = app.selected.filter(|&i| i < app.scene.entities.len()) else {
        ui.label(RichText::new("Объект не выбран").color(theme::TEXT_MUTED));
        ui.label(
            RichText::new("Выберите сущность в иерархии или кликните по ней во вьюпорте.")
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

    let snap = SceneSnapshot::capture(&app.scene, app.selected);
    let mut discrete_change = false;
    let mut drag_started = false;
    let mut drag_stopped = false;
    let mut drag_changed = false;

    let mat_names: Vec<String> = app.scene.materials.iter().map(|m| m.name.clone()).collect();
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
                .width(150.0)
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

    ui.separator();
    ui.strong("Свойства KeyValues");
    let mut remove_prop = None;
    for (pi, (k, v)) in e.properties.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(k).desired_width(92.0));
            ui.add(egui::TextEdit::singleline(v).desired_width(120.0));
            if ui
                .small_button("×")
                .on_hover_text("Удалить свойство")
                .clicked()
            {
                remove_prop = Some(pi);
            }
        });
    }
    if let Some(pi) = remove_prop {
        e.properties.remove(pi);
        discrete_change = true;
    }
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut app.new_prop_key)
                .hint_text("ключ")
                .desired_width(92.0),
        );
        ui.add(
            egui::TextEdit::singleline(&mut app.new_prop_val)
                .hint_text("значение")
                .desired_width(120.0),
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
            discrete_change = true;
        }
    });

    if drag_started {
        app.history.begin_drag("Изменение объекта", snap.clone());
    }
    if drag_stopped {
        app.history.commit_drag(true);
    } else if discrete_change || (drag_changed && !drag_started) {
        app.history.push("Изменение объекта", snap);
    }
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
                .desired_width(145.0),
        );
        if ui
            .add_enabled(!app.playing, egui::Button::new("+ Новый"))
            .clicked()
        {
            let before = SceneSnapshot::capture(&app.scene, app.selected);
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
    let Some(m) = app.scene.materials.get_mut(app.selected_material) else {
        return;
    };
    ui.add_enabled_ui(!app.playing, |ui| {
        ui.label(RichText::new("Название").small().color(theme::TEXT_MUTED));
        ui.text_edit_singleline(&mut m.name);
        ui.horizontal(|ui| {
            ui.label("Цвет:");
            let mut rgb = [m.color.x, m.color.y, m.color.z];
            if ui.color_edit_button_rgb(&mut rgb).changed() {
                m.color = xsource::Vec3::from_array(rgb);
            }
        });
        ui.add(egui::Slider::new(&mut m.roughness, 0.1..=1.0).text("Шероховатость"));
        ui.add(egui::Slider::new(&mut m.metal, 0.0..=1.0).text("Металличность"));
        ui.add(egui::Slider::new(&mut m.emission, 0.0..=8.0).text("Свечение"));
        let style_name = MATERIAL_STYLES
            .iter()
            .find(|(id, _)| *id == m.style)
            .map_or("Свой", |(_, n)| *n);
        egui::ComboBox::from_label("Стиль")
            .selected_text(style_name)
            .show_ui(ui, |ui| {
                for (id, label) in MATERIAL_STYLES {
                    ui.selectable_value(&mut m.style, id, label);
                }
            });
        ui.checkbox(&mut m.alpha_test, "Альфа-вырез (alpha test)");
        if let Some(tex) = &m.texture {
            ui.label(
                RichText::new(format!("Текстура: {} × {} px", tex.width, tex.height))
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
}

fn inspector_scene(app: &mut StudioApp, ui: &mut Ui) {
    ui.label(
        RichText::new("Название уровня")
            .small()
            .color(theme::TEXT_MUTED),
    );
    ui.text_edit_singleline(&mut app.scene.name);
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
    ui.add(egui::Slider::new(&mut app.scene.sunlight, 0.0..=6.0).text("Сила солнца"));
    ui.add(egui::Slider::new(&mut app.scene.haze, 0.0..=0.001).text("Дымка"));

    ui.separator();
    ui.strong("Камера и рендер");
    ui.add(egui::Slider::new(&mut app.scene.camera.fov, 30.0..=120.0).text("FOV °"));
    ui.add(egui::Slider::new(&mut app.fly_speed, 40.0..=2000.0).text("Скорость полёта"));
    ui.add(egui::Slider::new(&mut app.options.exposure, 0.1..=4.0).text("Экспозиция"));
    ui.checkbox(&mut app.options.shadows, "Тени солнца");
    ui.checkbox(&mut app.options.ao, "SSAO");
    ui.checkbox(&mut app.options.aa, "FXAA");
    ui.checkbox(&mut app.options.grid, "Сетка пола (32 ед.)");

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
            "Разрешение: {}×{} -> {}×{}",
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
    ui.label(format!("Сущности: {}", app.scene.entities.len()));
    ui.label(format!("Меши: {}", app.scene.meshes.len()));
    ui.label(format!("Треугольники: {}", app.scene.triangles()));
    ui.label(format!("Материалы: {}", app.scene.materials.len()));
    ui.label(match &app.scene.lightmap {
        Some(lm) => format!("Lightmap: {} × {} px", lm.width, lm.height),
        None => "Lightmap: нет (реальное время)".into(),
    });
}

pub fn bottom_panel(app: &mut StudioApp, ui: &mut Ui) {
    ui.horizontal(|ui| {
        ui.selectable_value(&mut app.bottom_tab, BottomTab::Project, "Проект");
        ui.selectable_value(
            &mut app.bottom_tab,
            BottomTab::Content,
            "Контент Source / VPK",
        );
        ui.selectable_value(&mut app.bottom_tab, BottomTab::Console, "Консоль");
    });
    ui.separator();

    match app.bottom_tab {
        BottomTab::Project => project_ui::project_tab(app, ui),
        BottomTab::Content => content_tab(app, ui),
        BottomTab::Console => console_tab(app, ui),
    }
}

fn content_tab(app: &mut StudioApp, ui: &mut Ui) {
    ui.horizontal_wrapped(|ui| {
        if ui.button("+ Подключить игру / VPK").clicked() {
            app.mount_dialog();
        }
        ui.separator();
        ui.selectable_value(&mut app.content_filter, ContentFilter::All, "Все");
        ui.selectable_value(&mut app.content_filter, ContentFilter::Maps, "Карты");
        ui.selectable_value(&mut app.content_filter, ContentFilter::Models, "Модели");
        ui.selectable_value(
            &mut app.content_filter,
            ContentFilter::Materials,
            "Материалы",
        );
        ui.add(
            egui::TextEdit::singleline(&mut app.content_search)
                .hint_text("Поиск ассета…")
                .desired_width(220.0),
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
            RichText::new(format!("Подключено: {joined}"))
                .small()
                .color(theme::TEXT_MUTED),
        );
    }
    ui.separator();

    let query = app.content_search.to_ascii_lowercase();
    let filter = app.content_filter;
    let mut open_asset = None;
    let mut insert_model = None;

    ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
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
            let matches_filter = match filter {
                ContentFilter::All => true,
                ContentFilter::Maps => item.ends_with(".bsp") || item.ends_with(".vmf"),
                ContentFilter::Models => item.ends_with(".mdl"),
                ContentFilter::Materials => item.ends_with(".vmt") || item.ends_with(".vtf"),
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
                if item.ends_with(".mdl")
                    && ui
                        .add_enabled(!app.playing, egui::Button::new("Вставить").small())
                        .clicked()
                {
                    insert_model = Some(item.clone());
                }
                ui.monospace(item);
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
        .default_width(420.0)
        .show(ctx, |ui| {
            let info = app.render_state.adapter.get_info();
            ui.strong("Текущие возможности");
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
            ui.label(
                "• Проекты xproject.json, импорт gameinfo.txt / VPK / GMA, экспорт xsource-player",
            );
            ui.separator();
            ui.strong("Следующий этап (HL2 Глава 1)");
            ui.label(
                "• Entity I/O VM, func_tracktrain, физика .phy, скелетная анимация MDL и .vcd",
            );
            ui.label("• Подробная матрица: docs/roadmap_hl2_rtx.md");
        });
    app.show_tech_window = open;
}
