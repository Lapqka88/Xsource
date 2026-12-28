//! Player-only model picker. Keep just the VPK index between levels.
use crate::glass::{self, ACCENT, BORDER, MUTED, TEXT};
use anyhow::{Context, Result};
use eframe::egui::{self, Color32, Key, Rect, RichText, vec2};
use std::path::Path;
use xsource::{
    Scene,
    import::{
        Content,
        actors::{Group, catalog, group},
    },
    sim::motion,
};

pub struct Roster {
    fs: Content,
    entries: Vec<Entry>,
    pub opened: bool,
    pub selected: usize,
    pub error: Option<String>,
    tab: Option<Group>,
    search: String,
    inspect: bool,
}
struct Entry {
    path: String,
    label: String,
    group: Group,
}

fn label(path: &str) -> String {
    let name = path.trim_start_matches("models/").trim_end_matches(".mdl");
    match name {
        "alyx" => "Аликс Вэнс",
        "barney" => "Барни Калхаун",
        "breen" => "Уоллес Брин",
        "eli" => "Илай Вэнс",
        "gman" => "Джи-мен",
        "gman_high" => "Джи-мен · крупный план",
        "kleiner" => "Айзек Кляйнер",
        "monk" => "Отец Григорий",
        "mossman" => "Джудит Моссман",
        "odessa" => "Одесса Кэббедж",
        "police" => "Гражданская оборона",
        "police_cheaple" => "Гражданская оборона · вариант",
        "combine_soldier" => "Солдат Альянса",
        "combine_soldier_prisonguard" => "Охранник тюрьмы",
        "combine_super_soldier" => "Элитный солдат",
        "soldier_stripped" => "Солдат без брони",
        "stalker" => "Сталкер",
        "vortigaunt" => "Вортигонт",
        "vortigaunt_slave" => "Вортигонт в оковах",
        "player" => "Игрок",
        "dog" => "Пёс",
        "advisor" => "Советник",
        "antlion" => "Муравьиный лев",
        "antlion_guard" => "Мирмидонт",
        "barnacle" => "Барнакл",
        "headcrabclassic" => "Хедкраб",
        "headcrab" => "Быстрый хедкраб",
        "headcrabblack" => "Ядовитый хедкраб",
        "lamarr" => "Ламарр",
        "zombie/classic" => "Зомби",
        "zombie/fast" => "Быстрый зомби",
        "zombie/poison" => "Ядовитый зомби",
        "combine_strider" => "Страйдер",
        "manhack" => "Мэнхэк",
        "combine_scanner" => "Сканер",
        _ => return name.trim_start_matches("humans/").replace('_', " "),
    }
    .into()
}

impl Roster {
    pub fn open(root: &Path, addons: &[std::path::PathBuf]) -> Result<Self> {
        let mut fs = Content::default();
        for addon in addons {
            fs.mount(addon)
                .with_context(|| format!("Не удалось подключить ресурс {}", addon.display()))?;
        }
        fs.mount(root)
            .context("Не удалось открыть папку игровых данных")?;
        let entries = catalog(&fs)
            .into_iter()
            .map(|path| Entry {
                label: label(&path),
                group: group(&path),
                path,
            })
            .collect::<Vec<_>>();
        let tab = entries
            .first()
            .and_then(|e| (e.group != Group::Other).then_some(e.group));
        Ok(Self {
            fs,
            entries,
            selected: 0,
            opened: true,
            error: None,
            tab,
            search: String::new(),
            inspect: false,
        })
    }
    pub fn select_path(&mut self, path: &str) -> Result<Scene> {
        let key = xsource::import::clean(path).context("Недопустимый путь к модели")?;
        let index = self
            .entries
            .iter()
            .position(|e| e.path == key)
            .context("В каталоге нет такой модели с геометрией")?
            + 2;
        let scene = self.room(index)?;
        self.selected = index;
        self.opened = false;
        self.tab = match self.entries[index - 2].group {
            Group::Other => None,
            g => Some(g),
        };
        Ok(scene)
    }
    pub fn room(&mut self, index: usize) -> Result<Scene> {
        match index {
            0 => Ok(motion::test_scene()),
            1 => Ok(motion::walk_scene()),
            i => {
                let entry = self.entries.get(i - 2).context("Нет такой модели")?;
                let model = self.fs.preview_model(&entry.path)?;
                motion::model_room(model, self.inspect)
            }
        }
    }

    fn filtered(&self) -> Vec<usize> {
        let q = self.search.trim().to_lowercase();
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                if q.is_empty() {
                    self.tab.is_none_or(|t| e.group == t)
                } else {
                    e.path.contains(&q) || e.label.to_lowercase().contains(&q)
                }
            })
            .map(|(i, _)| i + 2)
            .collect()
    }
    pub fn hotkey(&self, i: &egui::InputState) -> Option<usize> {
        if i.key_pressed(Key::Home) {
            return Some(0);
        }
        let prev = i.key_pressed(Key::PageUp);
        if !prev && !i.key_pressed(Key::PageDown) {
            return None;
        }
        let ids = self.filtered();
        if ids.is_empty() {
            return None;
        }
        let at = ids.iter().position(|&n| n == self.selected);
        let len = ids.len();
        let k = if prev {
            (at.unwrap_or(0) + len - 1) % len
        } else {
            at.map_or(0, |p| (p + 1) % len)
        };
        Some(ids[k])
    }

    pub fn hint(&self, p: &egui::Painter, r: Rect, active: bool, stats: bool) {
        let name = match self.selected {
            0 => "Манекен",
            1 => "Вектор 02",
            n => self.entries[n - 2].label.as_str(),
        };
        let mode = if active {
            "Физика"
        } else {
            "Осмотр"
        };
        let pos = r.left_top() + vec2(16., if stats { 52. } else { 16. });
        glass::telemetry(
            p,
            pos,
            &format!("{name}   /   {mode}     •     F2   Выбор     PgUp / PgDn   Смена"),
        );
    }

    pub fn menu(&mut self, ui: &mut egui::Ui) -> Option<usize> {
        let ctx = ui.ctx().clone();
        let screen = ctx.content_rect();
        let width = (screen.width() * 0.38).clamp(312., 398.);
        let height = (screen.height() - 44.).clamp(390., 710.);
        let origin = screen.left_center() + vec2(20., -height * 0.5);
        let frame = Rect::from_min_size(origin, vec2(width, height));
        let mut choice = None;
        egui::Area::new(egui::Id::unique("actors.picker"))
            .fixed_pos(origin)
            .fade_in(false)
            .order(egui::Order::Foreground)
            .movable(false)
            .show(&ctx, |ui| {
                ui.set_min_size(frame.size());
                ui.set_max_size(frame.size());
                glass::surface(
                    ui.painter(),
                    frame,
                    18.,
                    Color32::from_rgba_unmultiplied(13, 23, 33, 246),
                    BORDER,
                );
                ui.scope_builder(egui::UiBuilder::new().max_rect(frame.shrink(18.)), |ui| {
                    ui.spacing_mut().item_spacing = vec2(5., 6.);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("XSOURCE   /   ИСПЫТАТЕЛЬНЫЙ ЗАЛ")
                                .size(11.)
                                .strong()
                                .color(ACCENT),
                        );
                    });
                    ui.label(
                        RichText::new("Выбор персонажа")
                            .size(23.)
                            .strong()
                            .color(TEXT),
                    );
                    ui.horizontal(|ui| {
                        let w = (ui.available_width() - 6.) * 0.5;
                        for (n, title) in ["Манекен", "Вектор 02"].into_iter().enumerate()
                        {
                            if ui
                                .add_sized(
                                    [w, 33.],
                                    egui::Button::new(title).selected(self.selected == n),
                                )
                                .clicked()
                            {
                                choice = Some(n);
                            }
                        }
                    });
                    ui.add_space(2.);
                    let search = ui.add(
                        egui::TextEdit::singleline(&mut self.search)
                            .hint_text("Поиск по имени или файлу MDL")
                            .desired_width(f32::INFINITY)
                            .margin(egui::Margin::symmetric(10, 8)),
                    );
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.;
                        for (tab, name) in [
                            (Some(Group::Cast), "Герои"),
                            (Some(Group::Citizens), "Жители"),
                            (Some(Group::Creatures), "Существа"),
                            (None, "Все"),
                        ] {
                            if ui
                                .selectable_label(self.tab == tab && self.search.is_empty(), name)
                                .clicked()
                            {
                                self.tab = tab;
                                self.search.clear();
                            }
                        }
                    });
                    let ids = self.filtered();
                    if search.lost_focus() && ctx.input(|i| i.key_pressed(Key::Enter)) {
                        choice = ids.first().copied();
                    }
                    ui.label(
                        RichText::new(format!(
                            "Найдено {}    /    Нажмите на имя для запуска",
                            ids.len()
                        ))
                        .size(12.)
                        .color(MUTED),
                    );
                    let list_h = (ui.available_height()
                        - if self.error.is_some() { 125. } else { 79. })
                    .max(75.);
                    let list_h = (list_h / 44.).floor().max(1.) * 44.;
                    ui.allocate_ui(vec2(ui.available_width(), list_h), |ui| {
                        if ids.is_empty() {
                            ui.label(if self.entries.is_empty() {
                                "Нет моделей с геометрией. Проверьте папку игры."
                            } else {
                                "Совпадений нет. Попробуйте другое имя."
                            });
                        }
                        egui::ScrollArea::vertical()
                            .id_salt(("actors", self.tab.map(|t| t as u8), &self.search))
                            .max_height(list_h)
                            .auto_shrink([false, false])
                            .show_rows(ui, 38., ids.len(), |ui, range| {
                                for row in range {
                                    let n = ids[row];
                                    let e = &self.entries[n - 2];
                                    let (r, res) = ui.allocate_exact_size(
                                        vec2(ui.available_width() - 4., 38.),
                                        egui::Sense::click(),
                                    );
                                    let p = ui.painter_at(r);
                                    let active = self.selected == n;
                                    if active || res.hovered() {
                                        p.rect_filled(r, 6., glass::HOVER);
                                    } else if row % 2 == 0 {
                                        p.rect_filled(r, 6., glass::ROW);
                                    }
                                    let at = r.left_top() + vec2(9., 3.);
                                    p.text(
                                        at,
                                        egui::Align2::LEFT_TOP,
                                        &e.label,
                                        egui::FontId::proportional(14.),
                                        if active { ACCENT } else { TEXT },
                                    );
                                    p.text(
                                        at + vec2(0., 18.),
                                        egui::Align2::LEFT_TOP,
                                        &e.path,
                                        egui::FontId::proportional(11.),
                                        MUTED,
                                    );
                                    if res
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .clicked()
                                    {
                                        choice = Some(n);
                                    }
                                }
                            });
                    });
                    if let Some(err) = &self.error {
                        ui.add(
                            egui::Label::new(RichText::new(err).color(Color32::LIGHT_RED))
                                .truncate(),
                        );
                    }
                    ui.separator();
                    ui.checkbox(&mut self.inspect, "Только осмотр модели без ходьбы");
                    ui.label(
                        RichText::new("F2 / Esc   Вернуться в зал      •      PgUp / PgDn   Смена")
                            .size(12.)
                            .color(MUTED),
                    );
                });
            });
        choice
    }
}
