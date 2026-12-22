//! Project tab and modals: New Project, Source 1 Mod Importer/Recompiler, Standalone Build.
use crate::{editor::StudioApp, theme};
use eframe::egui::{self, Color32, RichText, ScrollArea, Ui};
use std::path::PathBuf;
use xsource::{
    import::GameInfoSummary,
    project::{ExportReport, Project, ProjectTemplate},
};

pub struct ProjectUiState {
    pub show_new_modal: bool,
    pub new_name: String,
    pub new_dir: Option<PathBuf>,
    pub new_template: ProjectTemplate,

    pub show_import_modal: bool,
    pub import_source_dir: Option<PathBuf>,
    pub import_extra_mounts: Vec<PathBuf>,
    pub import_out_dir: Option<PathBuf>,
    pub import_summary: Option<GameInfoSummary>,
    pub import_selected_maps: Vec<(String, bool)>,
    pub import_search: String,
    pub import_error: Option<String>,

    pub show_export_modal: bool,
    pub export_dist_dir: Option<PathBuf>,
    pub export_report: Option<ExportReport>,
    pub export_error: Option<String>,

    pub new_level_title: String,
}

impl Default for ProjectUiState {
    fn default() -> Self {
        Self {
            show_new_modal: false,
            new_name: "Моя игра Xsource".into(),
            new_dir: None,
            new_template: ProjectTemplate::Dock07,
            show_import_modal: false,
            import_source_dir: None,
            import_extra_mounts: Vec::new(),
            import_out_dir: None,
            import_summary: None,
            import_selected_maps: Vec::new(),
            import_search: String::new(),
            import_error: None,
            show_export_modal: false,
            export_dist_dir: None,
            export_report: None,
            export_error: None,
            new_level_title: "Новый уровень".into(),
        }
    }
}

pub fn project_tab(app: &mut StudioApp, ui: &mut Ui) {
    if app.project.is_none() {
        ui.horizontal_wrapped(|ui| {
            if ui.button("Новый проект…").clicked() {
                app.project_ui.show_new_modal = true;
            }
            if ui.button("Открыть проект…").clicked() {
                app.open_project_dialog();
            }
            if ui.button("Импорт Source-игры / мода…").clicked() {
                app.project_ui.show_import_modal = true;
            }
        });
        ui.label(
            RichText::new(
                "Проект хранит уровни .xscene, связи переходов между картами и настройки сборки автономного билда (xproject.json).",
            )
            .color(theme::TEXT_MUTED),
        );
        return;
    }

    let mut action_open = None;
    let mut action_start = None;
    let mut action_add = None;
    let mut action_save = false;
    let mut action_export = false;

    if let Some((project, dir)) = &app.project {
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("Проект: {}", project.name));
            ui.label(
                RichText::new(format!("({})", dir.display()))
                    .small()
                    .color(theme::TEXT_MUTED),
            );
            ui.separator();
            ui.add(
                egui::TextEdit::singleline(&mut app.project_ui.new_level_title)
                    .hint_text("Название уровня")
                    .desired_width(140.0),
            );
            if ui
                .add_enabled(!app.playing, egui::Button::new("+ Новый уровень"))
                .clicked()
            {
                let title = app.project_ui.new_level_title.trim().to_owned();
                if !title.is_empty() {
                    action_add = Some(title);
                }
            }
            if ui
                .add_enabled(
                    !app.playing && app.active_level.is_some(),
                    egui::Button::new("Сохранить уровень в проект"),
                )
                .clicked()
            {
                action_save = true;
            }
            if ui
                .button(RichText::new("Собрать игру…").color(Color32::WHITE))
                .clicked()
            {
                action_export = true;
            }
        });
        ui.separator();

        let start_id = project.start_level.clone();
        let active_idx = app.active_level;
        ScrollArea::vertical()
            .id_salt("project_levels_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (idx, lvl) in project.levels.iter().enumerate() {
                    let is_start = lvl.id == start_id;
                    let is_active = active_idx == Some(idx);
                    ui.horizontal(|ui| {
                        let btn_label = if is_active {
                            "Открыт"
                        } else {
                            "Открыть"
                        };
                        if ui.small_button(btn_label).clicked() {
                            action_open = Some(idx);
                        }
                        if is_start {
                            ui.colored_label(theme::PLAY_GREEN, "[старт]");
                        } else if ui.small_button("Сделать стартовым").clicked() {
                            action_start = Some(idx);
                        }
                        ui.strong(&lvl.title);
                        ui.label(
                            RichText::new(format!(
                                "•  {} треуг.  •  {}",
                                lvl.triangles, lvl.scene_file
                            ))
                            .small()
                            .color(theme::TEXT_MUTED),
                        );
                        if !lvl.next_levels.is_empty() {
                            ui.label(
                                RichText::new(format!("-> {}", lvl.next_levels.join(", ")))
                                    .small()
                                    .color(theme::ACCENT),
                            );
                        }
                    });
                }
            });
    }

    if let Some(idx) = action_open {
        app.open_project_level(idx);
    }
    if let Some(idx) = action_start {
        app.set_start_level(idx);
    }
    if let Some(title) = action_add {
        app.add_level_to_project(&title);
    }
    if action_save {
        app.save_active_level_to_project();
    }
    if action_export {
        app.project_ui.show_export_modal = true;
    }
}

pub fn modals(app: &mut StudioApp, ctx: &egui::Context) {
    new_project_modal(app, ctx);
    import_mod_modal(app, ctx);
    export_build_modal(app, ctx);
}

fn new_project_modal(app: &mut StudioApp, ctx: &egui::Context) {
    if !app.project_ui.show_new_modal {
        return;
    }
    let mut open = app.project_ui.show_new_modal;
    let mut create_dir = None;
    egui::Window::new("Новый проект Xsource")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .default_width(440.0)
        .show(ctx, |ui| {
            ui.label("Название проекта:");
            ui.add(
                egui::TextEdit::singleline(&mut app.project_ui.new_name)
                    .desired_width(f32::INFINITY),
            );
            ui.separator();
            ui.label("Шаблон стартового уровня:");
            let current_label = ProjectTemplate::ALL
                .iter()
                .find(|(t, _)| *t == app.project_ui.new_template)
                .map_or("", |(_, l)| *l);
            egui::ComboBox::from_id_salt("new_proj_template")
                .selected_text(current_label)
                .width(ui.available_width())
                .show_ui(ui, |ui| {
                    for (tpl, label) in ProjectTemplate::ALL {
                        ui.selectable_value(&mut app.project_ui.new_template, tpl, label);
                    }
                });
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("Выбрать папку…").clicked()
                    && let Some(dir) = rfd::FileDialog::new().pick_folder()
                {
                    app.project_ui.new_dir = Some(dir);
                }
                let dir_text = app
                    .project_ui
                    .new_dir
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "Папка не выбрана".into());
                ui.label(RichText::new(dir_text).small().color(theme::TEXT_MUTED));
            });
            ui.separator();
            let ready = app.project_ui.new_dir.is_some();
            if ui
                .add_enabled(ready, egui::Button::new("Создать проект"))
                .clicked()
            {
                create_dir = app.project_ui.new_dir.clone();
            }
        });
    app.project_ui.show_new_modal = open;

    if let Some(dir) = create_dir {
        let name = app.project_ui.new_name.clone();
        let tpl = app.project_ui.new_template;
        match Project::create_new(&dir, &name, tpl) {
            Ok(_) => {
                app.project_ui.show_new_modal = false;
                app.log(format!("Создан проект «{name}» в {}", dir.display()));
                app.open_project_path(&dir);
            }
            Err(e) => app.log(format!("Ошибка создания проекта: {e}")),
        }
    }
}

fn import_mod_modal(app: &mut StudioApp, ctx: &egui::Context) {
    if !app.project_ui.show_import_modal {
        return;
    }
    let mut open = app.project_ui.show_import_modal;
    let mut do_scan = false;
    let mut do_import = false;
    egui::Window::new("Импорт игры / мода Source 1")
        .open(&mut open)
        .collapsible(false)
        .resizable(true)
        .default_width(560.0)
        .show(ctx, |ui| {
            ui.label("Каталог игры или мода (gameinfo.txt / maps / *_dir.vpk / .gma):");
            ui.horizontal(|ui| {
                if ui.button("Выбрать папку Source…").clicked()
                    && let Some(dir) = rfd::FileDialog::new().pick_folder()
                {
                    app.project_ui.import_source_dir = Some(dir);
                    app.project_ui.import_summary = None;
                    app.project_ui.import_selected_maps.clear();
                    app.project_ui.import_error = None;
                }
                let text = app
                    .project_ui
                    .import_source_dir
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "Не выбрано".into());
                ui.label(RichText::new(text).small().color(theme::TEXT_MUTED));
            });

            ui.horizontal(|ui| {
                if ui.button("+ Добавить базовую игру").clicked()
                    && let Some(dir) = rfd::FileDialog::new().pick_folder()
                    && !app.project_ui.import_extra_mounts.contains(&dir)
                {
                    app.project_ui.import_extra_mounts.push(dir);
                }
                if ui
                    .add_enabled(
                        app.project_ui.import_source_dir.is_some(),
                        egui::Button::new("Сканировать"),
                    )
                    .clicked()
                {
                    do_scan = true;
                }
            });

            let mut remove_idx = None;
            for (i, m) in app.project_ui.import_extra_mounts.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("База: {}", m.display())).small());
                    if ui.small_button("×").clicked() {
                        remove_idx = Some(i);
                    }
                });
            }
            if let Some(i) = remove_idx {
                app.project_ui.import_extra_mounts.remove(i);
            }

            if let Some(err) = &app.project_ui.import_error {
                ui.colored_label(Color32::from_rgb(0xf2, 0x74, 0x6b), err);
            }

            if let Some(summary) = &app.project_ui.import_summary {
                ui.separator();
                ui.strong(format!("Игра / мод: {}", summary.title));
                ui.label(format!(
                    "Пути поиска: {}  •  Архивы: {}  •  Карты: {}  •  Модели: {}  •  Материалы: {}",
                    summary.search_paths.len(),
                    summary.archives,
                    summary.maps.len(),
                    summary.models,
                    summary.materials
                ));
                if !summary.warnings.is_empty() {
                    ui.label(
                        RichText::new(format!("Предупреждений: {}", summary.warnings.len()))
                            .small()
                            .color(theme::ACCENT),
                    );
                }

                ui.horizontal(|ui| {
                    if ui.small_button("Выбрать все").clicked() {
                        for (_, checked) in &mut app.project_ui.import_selected_maps {
                            *checked = true;
                        }
                    }
                    if ui.small_button("Снять все").clicked() {
                        for (_, checked) in &mut app.project_ui.import_selected_maps {
                            *checked = false;
                        }
                    }
                    ui.add(
                        egui::TextEdit::singleline(&mut app.project_ui.import_search)
                            .hint_text("Поиск карты…")
                            .desired_width(180.0),
                    );
                });
                let q = app.project_ui.import_search.to_ascii_lowercase();
                ScrollArea::vertical()
                    .id_salt("import_maps_scroll")
                    .max_height(180.0)
                    .show(ui, |ui| {
                        for (map, checked) in &mut app.project_ui.import_selected_maps {
                            if !q.is_empty() && !map.to_ascii_lowercase().contains(&q) {
                                continue;
                            }
                            ui.checkbox(checked, map.as_str());
                        }
                    });
            }

            ui.separator();
            ui.label("Папка нового проекта Xsource:");
            ui.horizontal(|ui| {
                if ui.button("Выбрать папку назначения…").clicked()
                    && let Some(dir) = rfd::FileDialog::new().pick_folder()
                {
                    app.project_ui.import_out_dir = Some(dir);
                }
                let out_text = app
                    .project_ui
                    .import_out_dir
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "Не выбрано".into());
                ui.label(RichText::new(out_text).small().color(theme::TEXT_MUTED));
            });

            let has_selection = app.project_ui.import_selected_maps.iter().any(|(_, c)| *c);
            let can_import = app.project_ui.import_source_dir.is_some()
                && app.project_ui.import_out_dir.is_some()
                && has_selection;
            if ui
                .add_enabled(
                    can_import,
                    egui::Button::new(RichText::new("Разобрать и перекомпилировать").strong()),
                )
                .clicked()
            {
                do_import = true;
            }
        });
    app.project_ui.show_import_modal = open;

    if do_scan && let Some(src) = app.project_ui.import_source_dir.clone() {
        match Project::inspect_source_dir(&src, &app.project_ui.import_extra_mounts) {
            Ok(summary) => {
                app.project_ui.import_selected_maps =
                    summary.maps.iter().map(|m| (m.clone(), true)).collect();
                app.project_ui.import_summary = Some(summary);
                app.project_ui.import_error = None;
            }
            Err(e) => {
                app.project_ui.import_error = Some(e.to_string());
                app.project_ui.import_summary = None;
                app.project_ui.import_selected_maps.clear();
            }
        }
    }

    if do_import
        && let (Some(src), Some(out)) = (
            app.project_ui.import_source_dir.clone(),
            app.project_ui.import_out_dir.clone(),
        )
    {
        let chosen: Vec<String> = app
            .project_ui
            .import_selected_maps
            .iter()
            .filter_map(|(m, c)| c.then_some(m.clone()))
            .collect();
        match Project::import_source_mod(
            &src,
            &app.project_ui.import_extra_mounts,
            &out,
            Some(&chosen),
            None,
        ) {
            Ok(project) => {
                app.log(format!(
                    "Импортирован мод «{}»: {} уровней -> {}",
                    project.name,
                    project.levels.len(),
                    out.display()
                ));
                app.project_ui.import_error = None;
                app.project_ui.show_import_modal = false;
                app.open_project_path(&out);
            }
            Err(e) => {
                app.project_ui.import_error = Some(e.to_string());
                app.log(format!("Ошибка импорта мода: {e}"));
            }
        }
    }
}

fn export_build_modal(app: &mut StudioApp, ctx: &egui::Context) {
    if !app.project_ui.show_export_modal {
        return;
    }
    let mut open = app.project_ui.show_export_modal;
    let mut do_build = false;
    let mut launch_exe = None;
    let player_bin = StudioApp::find_player_binary();

    egui::Window::new("Сборка автономной игры")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .default_width(470.0)
        .show(ctx, |ui| {
            let Some((project, _)) = app.project.as_mut() else {
                ui.label("Сначала откройте или создайте проект.");
                return;
            };
            ui.strong(format!(
                "{}  •  уровней: {}  •  старт: {}",
                project.name,
                project.levels.len(),
                project.start_level
            ));
            ui.separator();
            ui.strong("Настройки игры (сохраняются в билд)");
            ui.add(egui::Slider::new(&mut project.settings.fov, 40.0..=115.0).text("FOV °"));
            ui.add(
                egui::Slider::new(&mut project.settings.gravity, 100.0..=2000.0).text("Гравитация"),
            );
            ui.add(
                egui::Slider::new(&mut project.settings.walk_speed, 60.0..=600.0)
                    .text("Скорость ходьбы"),
            );
            ui.add(
                egui::Slider::new(&mut project.settings.sprint_speed, 100.0..=1000.0)
                    .text("Скорость бега"),
            );
            ui.add(
                egui::Slider::new(&mut project.settings.jump_speed, 80.0..=700.0)
                    .text("Сила прыжка"),
            );
            ui.horizontal(|ui| {
                ui.checkbox(&mut project.settings.shadows, "Тени");
                ui.checkbox(&mut project.settings.ao, "SSAO");
                ui.checkbox(&mut project.settings.aa, "FXAA");
            });
            ui.add(
                egui::Slider::new(&mut project.settings.exposure, 0.2..=3.0).text("Экспозиция"),
            );
            ui.separator();
            let bin_text = match &player_bin {
                Some(p) => format!("Рантайм: {}", p.file_name().unwrap_or_default().to_string_lossy()),
                None => "Рантайм xsource-player не найден рядом с редактором (будут упакованы только данные).".into(),
            };
            ui.label(RichText::new(bin_text).small().color(theme::TEXT_MUTED));
            ui.horizontal(|ui| {
                if ui.button("Выбрать папку сборки…").clicked()
                    && let Some(dir) = rfd::FileDialog::new().pick_folder()
                {
                    app.project_ui.export_dist_dir = Some(dir);
                    app.project_ui.export_report = None;
                    app.project_ui.export_error = None;
                }
                let text = app
                    .project_ui
                    .export_dist_dir
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "Не выбрано".into());
                ui.label(RichText::new(text).small().color(theme::TEXT_MUTED));
            });

            if ui
                .add_enabled(
                    app.project_ui.export_dist_dir.is_some(),
                    egui::Button::new(RichText::new("Собрать автономную игру").strong()),
                )
                .clicked()
            {
                do_build = true;
            }

            if let Some(err) = &app.project_ui.export_error {
                ui.colored_label(Color32::from_rgb(0xf2, 0x74, 0x6b), err);
            }
            if let Some(report) = &app.project_ui.export_report {
                ui.separator();
                let mb = report.total_bytes as f64 / (1024.0 * 1024.0);
                ui.colored_label(
                    theme::PLAY_GREEN,
                    format!(
                        "Сборка готова: {} уровней, {:.2} МБ",
                        report.levels_packed, mb
                    ),
                );
                ui.label(
                    RichText::new(report.output_dir.display().to_string())
                        .small()
                        .color(theme::TEXT_MUTED),
                );
                if let Some(exe) = &report.executable
                    && ui.button("Запустить собранную игру").clicked()
                {
                    launch_exe = Some(exe.clone());
                }
            }
        });
    app.project_ui.show_export_modal = open;

    if do_build && let Some(dist_dir) = app.project_ui.export_dist_dir.clone() {
        if app.active_level.is_some() && !app.playing {
            app.save_active_level_to_project();
        }
        if let Some((project, proj_dir)) = app.project.clone() {
            let _ = project.save(&proj_dir);
            match project.export_standalone(&proj_dir, &dist_dir, player_bin.as_deref()) {
                Ok(report) => {
                    app.log(format!(
                        "Автономная игра собрана: {} ({} уровней)",
                        report.output_dir.display(),
                        report.levels_packed
                    ));
                    app.project_ui.export_report = Some(report);
                    app.project_ui.export_error = None;
                }
                Err(e) => {
                    app.project_ui.export_error = Some(e.to_string());
                    app.log(format!("Ошибка сборки: {e}"));
                }
            }
        }
    }

    if let Some(exe) = launch_exe {
        if let Err(e) = std::process::Command::new(&exe).spawn() {
            app.log(format!("Не удалось запустить {}: {e}", exe.display()));
        } else {
            app.log(format!("Запущено: {}", exe.display()));
        }
    }
}
