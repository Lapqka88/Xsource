//! Standalone pause screen. Keep it independent of the editor dock layout.
use super::PlayerApp;
use eframe::egui::{
    self, Align2, Color32, FontId, Rect, RichText, Stroke, Ui, ViewportCommand, pos2, vec2,
};

use crate::glass::{self, BORDER, HOVER, INK, MUTED, ROW, TEXT};
use crate::player_ui::AMBER as ACCENT;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Tab {
    Home,
    Play,
    Maps,
    Video,
    Input,
}

enum Action {
    Resume,
    Restart,
    Restore,
    Mark,
    Quit,
    Project(usize),
    Map(String),
}

fn menu_row(ui: &mut Ui, label: &str, key: &str, primary: bool, enabled: bool) -> bool {
    let (r, response) = ui.allocate_exact_size(
        vec2(ui.available_width(), if primary { 48. } else { 38. }),
        if enabled {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        },
    );
    let hovered = enabled && (response.hovered() || response.has_focus());
    let bg = match (primary, hovered) {
        (true, true) => Color32::from_rgb(182, 242, 255),
        (true, false) => ACCENT,
        (false, true) => HOVER,
        _ => ROW,
    };
    let p = ui.painter();
    let edge = if primary {
        Color32::from_white_alpha(190)
    } else if hovered {
        ACCENT
    } else {
        BORDER
    };
    glass::surface(p, r, r.height() * 0.5, bg, edge);
    let tint = if primary {
        INK
    } else if !enabled {
        Color32::from_rgb(144, 161, 180)
    } else {
        TEXT
    };
    let right = r.right() - 18.;
    let shortcut = p.layout_no_wrap(
        key.into(),
        FontId::monospace(13.),
        if primary { INK } else { MUTED },
    );
    let max_width = (r.width() - 46. - shortcut.size().x).max(0.);
    let left = r.left() + 18.;
    p.with_clip_rect(Rect::from_min_size(
        pos2(left, r.top()),
        vec2(max_width, r.height()),
    ))
    .text(
        pos2(left, r.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(if primary { 18. } else { 15. }),
        tint,
    );
    p.galley(
        pos2(
            right - shortcut.size().x,
            r.center().y - shortcut.size().y * 0.5,
        ),
        shortcut,
        tint,
    );
    if enabled {
        response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
    } else {
        false
    }
}

fn hint(ui: &mut Ui, text: impl Into<String>) {
    ui.label(RichText::new(text).size(13.).color(MUTED));
}
fn section(ui: &mut Ui, text: &str) {
    ui.add_space(4.);
    ui.label(RichText::new(text).strong().size(15.).color(TEXT));
}
fn brand(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 37.), egui::Sense::hover());
    let p = ui.painter();
    let c = r.left_center() + vec2(16., 0.);
    for (a, b) in [
        ((-12., -12.), (12., 12.)),
        ((3., -3.), (12., -12.)),
        ((-12., 12.), (-3., 3.)),
    ] {
        p.line_segment(
            [c + vec2(a.0, a.1), c + vec2(b.0, b.1)],
            Stroke::new(5., ACCENT),
        );
    }
    p.text(
        r.left_center() + vec2(45., 0.),
        Align2::LEFT_CENTER,
        "XSOURCE",
        FontId::proportional(25.),
        TEXT,
    );
    p.text(
        r.right_center(),
        Align2::RIGHT_CENTER,
        "П А У З А",
        FontId::monospace(13.),
        ACCENT,
    );
}

// Sample only the pause pane from the existing scene texture. A slight
// magnification and a small, rotated set of taps soften the refracted view.
// No intermediate full-screen target or copy back to the CPU is needed.
fn pause_pane(p: &egui::Painter, image: egui::TextureId, screen: Rect, frame: Rect) {
    let radius = 28.;
    p.add(
        egui::epaint::RectShape::filled(
            frame.translate(vec2(0., 10.)).expand(2.),
            radius,
            Color32::from_black_alpha(104),
        )
        .with_blur_width(26.),
    );
    let src = Rect::from_center_size(frame.center(), frame.size() * 0.945);
    for i in 0..9 {
        let offset = egui::Vec2::angled(2.4 * i as f32) * (i as f32).sqrt() * 3.4;
        let sample = src.translate(offset);
        let uv = Rect::from_min_max(
            ((sample.min - screen.min) / screen.size()).to_pos2(),
            ((sample.max - screen.min) / screen.size()).to_pos2(),
        );
        p.add(
            egui::epaint::RectShape::filled(
                frame,
                radius,
                Color32::from_white_alpha((255 / (i + 1)) as u8),
            )
            .with_texture(image, uv),
        );
    }
    glass::surface(
        p,
        frame,
        radius,
        Color32::from_rgba_unmultiplied(8, 20, 37, 205),
        Color32::from_white_alpha(92),
    );
}

impl PlayerApp {
    fn home_page(&mut self, ui: &mut Ui, screen: Rect) -> Option<Action> {
        let ctx = ui.ctx().clone();
        let w = screen.width();
        let h = screen.height();
        let k = (h / 770.).min(w / 1050.).clamp(0.5, 1.5);
        let x = screen.left() + w * 0.078;
        let top = screen.top() + h * 0.15;
        let p = ui.painter_at(screen);
        let mut shade = egui::Mesh::default();
        for (u, a) in [(0., 220), (0.29, 181), (0.7, 38), (1., 14)] {
            for y in [screen.top(), screen.bottom()] {
                shade.colored_vertex(
                    pos2(screen.left() + u * w, y),
                    Color32::from_rgba_unmultiplied(8, 11, 10, a),
                );
            }
        }
        for i in [0, 2, 4] {
            shade.add_triangle(i, i + 1, i + 2);
            shade.add_triangle(i + 1, i + 2, i + 3);
        }
        p.add(shade);
        let white = Color32::from_rgb(242, 240, 224);
        p.text(
            pos2(x, top),
            Align2::LEFT_TOP,
            "X S O U R C E",
            FontId::proportional(48. * k),
            white,
        );
        p.rect_filled(
            Rect::from_min_size(pos2(x + 2. * k, top + 73. * k), vec2(31., 3.) * k),
            0.,
            ACCENT,
        );
        p.text(
            pos2(x + 46. * k, top + 74. * k),
            Align2::LEFT_CENTER,
            "P L A Y E R",
            FontId::monospace(14. * k),
            ACCENT,
        );
        let mut rows = vec![
            (
                if self.sim.health > 0. {
                    "Продолжить"
                } else {
                    "Начать заново"
                },
                "Esc",
                0,
            ),
            ("Новая игра", "", 1),
            ("Сохранить игру", "F5", 2),
            ("Загрузить игру", "F9", 3),
        ];
        if self.roster.is_some() {
            rows.push(("Мастерская", "F2", 4));
        }
        if self.project.is_some() || !self.mounted_maps.is_empty() {
            rows.push(("Выбрать карту", "", 5));
        }
        rows.extend([
            ("Настройки", "", 6),
            ("Управление и звук", "", 7),
            ("Консоль", "F3", 8),
            ("Выйти", "", 9),
        ]);
        let n = rows.len();
        let index = &mut self.shell.menu_index;
        *index = (*index).min(n - 1);
        let mut choice = None;
        if ctx.input(|i| i.key_pressed(egui::Key::ArrowDown)) {
            *index = (*index + 1) % n;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::ArrowUp)) {
            *index = (*index + n - 1) % n;
        }
        let keys = ctx.input(|i| i.key_pressed(egui::Key::Enter));
        let mut over = None;
        let row = ((h * 0.72 - 130. * k) / n as f32).clamp(24., 39. * k.max(0.7));
        for (i, (label, key, action)) in rows.iter().enumerate() {
            let y = top + 127. * k + row * i as f32;
            let r = Rect::from_min_size(pos2(x - 12. * k, y), vec2(310. * k, row));
            let response = ui.interact(r, ui.scope_id().with(("home", i)), egui::Sense::click());
            if response.hovered() {
                over = Some(i);
                if ctx.input(|i| i.pointer.delta().length_sq() > 0.) {
                    *index = i;
                }
            }
            let enabled = match action {
                2 => self.sim.health > 0.,
                3 => self.checkpoint.is_some(),
                _ => true,
            };
            let selected = *index == i;
            let tint = if !enabled {
                Color32::from_gray(142)
            } else if selected {
                ACCENT
            } else {
                white
            };
            if selected {
                p.rect_filled(
                    Rect::from_min_size(
                        pos2(r.left() - 6. * k, y + row * 0.22),
                        vec2(3. * k, row * 0.56),
                    ),
                    0.,
                    tint,
                );
            }
            p.text(
                pos2(x, r.center().y),
                Align2::LEFT_CENTER,
                *label,
                FontId::proportional(21. * k),
                tint,
            );
            if selected || !enabled {
                p.text(
                    r.right_center(),
                    Align2::RIGHT_CENTER,
                    *key,
                    FontId::monospace(13. * k),
                    tint,
                );
            }
            if enabled
                && (response
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                    || keys && selected)
            {
                choice = Some(*action);
            }
        }
        if over.is_some() && self.shell.hover != over {
            self.shell.cue(0);
        }
        self.shell.hover = over;
        p.text(
            pos2(x, screen.bottom() - h * 0.065),
            Align2::LEFT_BOTTOM,
            format!(
                "{}    /    {:02}  {:02}",
                self.scene.name,
                self.sim.time as u32 / 60,
                self.sim.time as u32 % 60
            ),
            FontId::monospace(13. * k),
            Color32::from_gray(206),
        );
        match choice? {
            0 if self.sim.health > 0. => return Some(Action::Resume),
            0 | 1 => return Some(Action::Restart),
            2 => return Some(Action::Mark),
            3 => return Some(Action::Restore),
            4 => {
                if let Some(r) = self.roster.as_mut() {
                    r.opened = true;
                }
            }
            5 => self.tab = Tab::Maps,
            6 => self.tab = Tab::Video,
            7 => self.tab = Tab::Input,
            8 => self.toggle_console(&ctx),
            _ => return Some(Action::Quit),
        }
        None
    }

    pub(super) fn pause_menu(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let screen = ctx.content_rect();
        let height = screen.height();
        let width = screen.width();
        let margin = (width * 0.05).clamp(12., 80.);
        let w = 414_f32.min(width - margin * 2.);
        let h = (height - 36.).clamp(260., 540.);
        let origin = screen.left_center() + vec2(margin, -h * 0.5);
        let frame = Rect::from_min_size(origin, vec2(w, h));
        let backdrop = ui.painter_at(screen);
        let mut action;
        if self.tab == Tab::Home {
            action = self.home_page(ui, screen);
        } else {
            backdrop.rect_filled(screen, 0., Color32::from_rgba_unmultiplied(12, 14, 12, 100));
            action = None;
            egui::Area::new(egui::Id::unique("xsource.pause"))
                .fixed_pos(origin)
                .fade_in(self.ui_capture.is_none())
                .order(egui::Order::Foreground)
                .movable(false)
                .show(&ctx, |ui| {
                    ui.set_min_size(frame.size());
                    ui.set_max_size(frame.size());
                    pause_pane(ui.painter(), self.tex_id, screen, frame);
                    ui.scope_builder(egui::UiBuilder::new().max_rect(frame.shrink(23.)), |ui| {
                        ui.spacing_mut().item_spacing = vec2(7., 7.);
                        ui.spacing_mut().interact_size.y = 24.;
                        ui.spacing_mut().slider_width = 137.;
                        ui.horizontal(|ui| {
                            if ui.button("‹   Назад").clicked() {
                                self.tab = Tab::Home;
                            }
                            brand(ui);
                        });
                        let level = self
                            .project
                            .as_ref()
                            .and_then(|(project, _)| project.levels.get(self.level_idx))
                            .map_or(&self.scene.name, |lvl| &lvl.title);
                        ui.add(
                            egui::Label::new(RichText::new(level).color(TEXT).size(20.)).truncate(),
                        );
                        let tabs = [
                            (Tab::Play, "Игра"),
                            (Tab::Maps, "Карты"),
                            (Tab::Video, "Графика"),
                            (Tab::Input, "Ввод и звук"),
                        ];
                        let (r, _) = ui.allocate_exact_size(
                            vec2(ui.available_width(), 38.),
                            egui::Sense::hover(),
                        );
                        ui.painter()
                            .rect_filled(r, 19., Color32::from_black_alpha(62));
                        let mut x = r.left();
                        for (tab, title) in tabs {
                            let tw = r.width()
                                * match tab {
                                    Tab::Home | Tab::Play => 0.17,
                                    Tab::Maps => 0.22,
                                    Tab::Video => 0.27,
                                    Tab::Input => 0.34,
                                };
                            let t = Rect::from_min_size(pos2(x, r.top()), vec2(tw, r.height()));
                            let res = ui
                                .interact(t, ui.scope_id().with(tab as u8), egui::Sense::click())
                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                            if res.clicked() {
                                self.tab = tab;
                            }
                            let selected = self.tab == tab;
                            if selected || res.hovered() {
                                glass::surface(
                                    ui.painter(),
                                    t.shrink(2.),
                                    17.,
                                    if selected { HOVER } else { ROW },
                                    if selected {
                                        ACCENT.gamma_multiply(0.58)
                                    } else {
                                        BORDER
                                    },
                                );
                            }
                            ui.painter().text(
                                t.center(),
                                Align2::CENTER_CENTER,
                                title,
                                FontId::proportional(14.),
                                if selected {
                                    ACCENT
                                } else if res.hovered() {
                                    TEXT
                                } else {
                                    MUTED
                                },
                            );
                            x += tw;
                        }
                        ui.add_space(4.);
                        egui::ScrollArea::vertical()
                            .id_salt(("page", self.tab as u8))
                            .auto_shrink([false, false])
                            .max_height(ui.available_height())
                            .show(ui, |ui| match self.tab {
                                Tab::Home | Tab::Play => action = self.game_page(ui),
                                Tab::Maps => action = self.maps_page(ui),
                                Tab::Video => self.graphics_page(ui),
                                Tab::Input => self.controls_page(ui),
                            });
                    });
                });
        }
        if let Some((text, when)) = &self.notice
            && when.elapsed().as_secs_f32() < 3.0
        {
            let painter = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Tooltip,
                egui::Id::unique("xsource.notice"),
            ));
            let label = painter.layout(
                text.clone(),
                FontId::proportional(14.),
                TEXT,
                (width - 80.).clamp(100., 640.),
            );
            let bg = Rect::from_center_size(
                screen.center_bottom() - vec2(0., label.size().y * 0.5 + 24.),
                label.size() + vec2(28., 14.),
            );
            glass::badge(&painter, bg, BORDER);
            painter.galley(bg.min + vec2(14., 7.), label, TEXT);
        }
        match action {
            Some(Action::Resume) => self.set_paused(&ctx, false),
            Some(Action::Restart) => self.restart_level(&ctx),
            Some(Action::Restore) => {
                self.quick_load();
                self.set_paused(&ctx, false);
            }
            Some(Action::Mark) => self.quick_save(),
            Some(Action::Quit) => ctx.send_viewport_cmd(ViewportCommand::Close),
            Some(Action::Project(i)) => self.load_level_index(&ctx, i, None),
            Some(Action::Map(map)) => self.load_mounted_map(&ctx, &map, None),
            None => {}
        }
    }
    fn game_page(&mut self, ui: &mut Ui) -> Option<Action> {
        let alive = self.sim.health > 0.;
        let mut action = None;
        if menu_row(
            ui,
            if alive {
                "Продолжить"
            } else {
                "Начать заново"
            },
            if alive { "Esc" } else { "Enter" },
            true,
            true,
        ) {
            action = Some(if alive {
                Action::Resume
            } else {
                Action::Restart
            });
        }
        if menu_row(ui, "Создать точку возврата", "F5", false, alive) {
            action = Some(Action::Mark);
        }
        let restore = self.checkpoint.is_some();
        if menu_row(ui, "Вернуться к точке", "F9", false, restore) {
            action = Some(Action::Restore);
        }
        let checkpoint = if let Some((_, sim)) = &self.checkpoint {
            let t = sim.time as u32;
            format!(
                "Точка на {:02} мин {:02} с. Действует до смены карты.",
                t / 60,
                t % 60
            )
        } else {
            "Точка возврата действует до смены карты.".into()
        };
        hint(ui, checkpoint);
        ui.add_space(5.);
        if alive && menu_row(ui, "Перезапустить уровень", "", false, true) {
            action = Some(Action::Restart);
        }
        if menu_row(
            ui,
            "Управление",
            if self.show_controls { "−" } else { "+" },
            false,
            true,
        ) {
            self.show_controls = !self.show_controls;
        }
        if self.show_controls {
            for (key, text) in [
                ("W A S D", "Движение"),
                ("Shift / Ctrl", "Бег и приседание"),
                ("Пробел", "Прыжок"),
                ("E", "Взаимодействие"),
                ("ЛКМ", "Выстрел или бросок"),
                ("1–9 / колесо", "Смена оружия"),
                ("R", "Перезарядка"),
                ("F", "Фонарь"),
                ("V", "Свободный полёт"),
                ("Enter", "Выйти из камеры карты"),
                ("F1 / F11", "Статистика и полный экран"),
            ] {
                ui.horizontal(|ui| {
                    ui.add_sized(
                        [112., 22.],
                        egui::Label::new(RichText::new(key).monospace().color(ACCENT)),
                    );
                    ui.label(text);
                });
            }
        }
        if menu_row(ui, "Выйти из Xsource", "", false, true) {
            action = Some(Action::Quit);
        }
        ui.add_space(6.);
        let [w, h] = self.renderer.output_size();
        let rt = if self.options.rtx_enabled() {
            "Трассировка"
        } else {
            "Растеризация"
        };
        let aa = if !self.options.upscale.is_temporal() && !self.options.aa {
            "без сглаживания"
        } else {
            self.renderer.active_upscale().short_label()
        };
        hint(ui, format!("{w} × {h}    ·    {rt}    ·    {aa}"));
        action
    }
    fn maps_page(&mut self, ui: &mut Ui) -> Option<Action> {
        ui.add(
            egui::TextEdit::singleline(&mut self.map_search)
                .hint_text("Название карты")
                .desired_width(f32::INFINITY)
                .margin(egui::Margin::symmetric(9, 8)),
        );
        let q = self.map_search.trim().to_lowercase();
        let mut action = None;
        let levels = self
            .project
            .as_ref()
            .map(|(p, _)| p.levels.as_slice())
            .unwrap_or_default();
        let mut matches = Vec::new();
        if !levels.is_empty() {
            for (i, level) in levels.iter().enumerate() {
                if level.title.to_lowercase().contains(&q) || level.id.to_lowercase().contains(&q) {
                    matches.push((i, level.title.as_str()));
                }
            }
        } else {
            for (i, level) in self.mounted_maps.iter().enumerate() {
                if level.to_lowercase().contains(&q) {
                    matches.push((i, level.trim_start_matches("maps/")));
                }
            }
        }
        if levels.is_empty() && self.mounted_maps.is_empty() {
            hint(
                ui,
                "Уровень открыт отдельно. Для выбора карт откройте папку с gameinfo.txt или проект Xsource.",
            );
        } else if matches.is_empty() {
            hint(ui, "Карт с таким названием нет.");
        } else {
            hint(
                ui,
                format!(
                    "Найдено карт — {}. Выбор откроет карту заново.",
                    matches.len()
                ),
            );
            for (idx, label) in matches {
                let current = if levels.is_empty() {
                    self.scene.name.eq_ignore_ascii_case(label)
                } else {
                    idx == self.level_idx
                };
                if menu_row(ui, label, if current { "здесь" } else { "→" }, false, true) {
                    action = Some(if levels.is_empty() {
                        Action::Map(self.mounted_maps[idx].clone())
                    } else {
                        Action::Project(idx)
                    });
                }
            }
        }
        action
    }

    fn graphics_page(&mut self, ui: &mut Ui) {
        ui.add(
            egui::Slider::new(&mut self.settings.fov, 40.0..=115.0)
                .text("Поле зрения")
                .suffix("°"),
        );
        ui.checkbox(&mut self.vsync, "Вертикальная синхронизация")
            .on_hover_text("Отключите для максимальной частоты кадров. Возможны разрывы изображения. Действует до выхода.");
        crate::video::graphics(ui, &self.renderer, &mut self.options);
        ui.separator();
        ui.checkbox(&mut self.telemetry, "Статистика рендера   F1");
        let mut full = ui.input(|i| i.viewport().fullscreen.unwrap_or(false));
        if ui.checkbox(&mut full, "Полный экран   F11").changed() {
            ui.ctx()
                .send_viewport_cmd(ViewportCommand::Fullscreen(full));
        }
    }
    fn controls_page(&mut self, ui: &mut Ui) {
        section(ui, "Управление");
        ui.add(
            egui::Slider::new(&mut self.sensitivity, 0.02..=0.5)
                .fixed_decimals(2)
                .text("Чувствительность"),
        );
        ui.checkbox(&mut self.options.flashlight, "Фонарь   F");
        ui.add(
            egui::Slider::new(&mut self.sim.camera_motion, 0.0..=1.0).text("Покачивание камеры"),
        );
        ui.checkbox(&mut self.shell.hide_hud, "Скрыть интерфейс в игре");
        hint(
            ui,
            "O — сменить кратность, ПКМ — прицелиться, F3 или Ё — консоль.",
        );
        ui.checkbox(
            &mut self.sim.physical_animation,
            "Физическая анимация NPC · Euphoria",
        );
        hint(
            ui,
            "При отключении живые NPC используют клипы модели. При отсутствии подходящей анимации сохраняется физический скелет.",
        );
        hint(
            ui,
            "ПКМ — прицеливание. X или средняя кнопка — второй режим оружия.",
        );
        if ui
            .checkbox(&mut self.sim.allow_cameras, "Камеры карты")
            .changed()
            && !self.sim.allow_cameras
        {
            self.sim.release_camera();
        }
        hint(ui, "Enter возвращает управление во время показа сцены.");
        ui.separator();
        section(ui, "Звук и текст");
        ui.add(
            egui::Slider::new(&mut self.sim.audio.master_volume, 0.0..=1.5)
                .fixed_decimals(2)
                .text("Громкость"),
        );
        ui.checkbox(&mut self.show_subtitles, "Показывать субтитры");
        hint(
            ui,
            "Громкость влияет только на звук в Xsource. Настройки действуют до закрытия Player.",
        );
    }
}
