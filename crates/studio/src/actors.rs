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
    pub(super) fs: Content,
    entries: Vec<Entry>,
    workshop: bool,
    pub field: Option<(Scene, xsource::sim::workshop::Kit)>,
    items: xsource::import::workshop::Items,
    section: usize,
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
    workshop: bool,
    section: usize,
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
    pub fn open(
        root: &Path,
        addons: &[std::path::PathBuf],
        workshop: Option<&Path>,
        defs: Option<&Path>,
    ) -> Result<Self> {
        let mut fs = Content::default();
        let keys = workshop
            .map(|dir| xsource::import::workshop::mount(&mut fs, dir))
            .transpose()?
            .unwrap_or_default();
        let mut items = defs
            .map(|file| xsource::import::workshop::definitions(file, &keys))
            .transpose()?
            .unwrap_or_default();
        if let Some(dir) = workshop {
            xsource::import::workshop::read_loadout(&fs, dir, &keys, &mut items)?;
        }
        let plugins = keys.into_iter().collect::<std::collections::BTreeSet<_>>();
        for addon in addons {
            fs.mount(addon)
                .with_context(|| format!("Не удалось подключить ресурс {}", addon.display()))?;
        }
        fs.mount(root)
            .context("Не удалось открыть папку игровых данных")?;
        xsource::import::workshop::arsenal(&fs, &mut items);
        let mut entries = catalog(&fs)
            .into_iter()
            .map(|path| {
                let item = items.get(&path);
                let section = match item.map(|i| i.kind.as_str()) {
                    Some(_) if path.starts_with("models/weapons/") && !plugins.contains(&path) => 7,
                    Some("hands") if path.contains("/gunslinger mod/hands/") => 11,
                    Some("supply") => 9,
                    Some("actor" | "hands") => 1,
                    Some("gun" | "bow") => 2,
                    Some("melee") => 3,
                    Some("blast") => 4,
                    Some(_) => 5,
                    None if plugins.contains(&path) && xsource::sim::workshop::hostile(&path) => 8,
                    None if plugins.contains(&path)
                        && !path.starts_with("models/hlvr/")
                        && !path.starts_with("models/weapons/")
                        && !path.contains("/rust") =>
                    {
                        9
                    }
                    None => 6,
                };
                Entry {
                    label: item
                        .map(|d| d.title.clone())
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| {
                            if section == 8 {
                                if path.contains("femalecaptain") {
                                    "Капитан · вариант 2".into()
                                } else if path.contains("femalegrunt") {
                                    "Пехотинец · вариант 2".into()
                                } else if path.contains("beta_grunt") {
                                    "Пехотинец · прототип".into()
                                } else if path.contains("captain") {
                                    "Капитан".into()
                                } else {
                                    "Пехотинец".into()
                                }
                            } else if section == 9 {
                                path.rsplit('/')
                                    .next()
                                    .unwrap_or(&path)
                                    .trim_end_matches(".mdl")
                                    .replace('_', " ")
                            } else {
                                label(&path)
                            }
                        }),
                    workshop: plugins.contains(&path) || section == 7,
                    section,
                    group: group(&path),
                    path,
                }
            })
            .collect::<Vec<_>>();
        let workshop = !plugins.is_empty() || !items.is_empty();
        if workshop {
            entries.sort_by_key(|e| (!e.workshop, e.section));
        }
        let tab = entries
            .first()
            .and_then(|e| (e.group != Group::Other).then_some(e.group));
        Ok(Self {
            fs,
            entries,
            selected: 0,
            opened: true,
            error: None,
            tab: if workshop { Some(Group::Other) } else { tab },
            section: if items.is_empty() { 6 } else { 0 },
            items,
            workshop,
            field: None,
            search: String::new(),
            inspect: false,
        })
    }

    fn prop_dimensions(&mut self, path: &str) -> Result<(f32, f32)> {
        let model = self.fs.preview_model(path)?;
        let slot = model
            .entities
            .first()
            .and_then(|e| e.mesh)
            .context("Нет меша")?;
        let size = xsource::sim::units::to_meters(model.meshes[slot].bounds.size());
        Ok((size.truncate().length() * 0.5, size.z * 0.5))
    }
    pub fn start_field(&mut self, base: Scene, path: Option<&str>, ambush: bool) -> Result<Scene> {
        let mut kit = xsource::sim::workshop::Kit::new(&self.items);
        let prop = path.filter(|p| self.entries.iter().any(|e| e.path == *p && e.section == 9));
        if let Some(path) = path.filter(|_| prop.is_none()) {
            let item = self
                .items
                .get(path)
                .context("Нет описания для запуска в лесу")?;
            if item.class.starts_with("gunslinger_") {
                kit.hands = Some(path.into());
                if let Some(key) = self.items.keys().find(|k| k.ends_with("/w_iwp_ak103.mdl")) {
                    kit.tool = key.clone();
                }
            } else if item.kind == "actor" {
                kit.suit = path.into()
            } else {
                kit.tool = path.into()
            }
        }
        anyhow::ensure!(
            !kit.tool.is_empty(),
            "Нет доступного снаряжения в папке игры и аддонах"
        );
        if ambush {
            let spawn = base.spawn().context("Нет старта")?;
            let config = xsource::wild::Config::from_scene(&base).context("Нужен лес")?;
            let world = xsource::wild::Landscape::shared(config).map_err(anyhow::Error::msg)?;
            let feet = xsource::sim::units::to_meters(spawn.pos);
            let dir = xsource::rotation(xsource::Vec3::Y * spawn.angles.y) * xsource::Vec3::X;
            let position = feet + dir * 7.2;
            let p = position.with_z(world.at(position.truncate()).h + 0.05);
            kit.props.push((
                if self
                    .fs
                    .exists("models/hlvr/characters/combine/grunt/combine_grunt_hlvr_npc.mdl")
                {
                    "models/hlvr/characters/combine/grunt/combine_grunt_hlvr_npc.mdl".into()
                } else {
                    "models/combine_soldier.mdl".into()
                },
                xsource::sim::units::to_hammer(p),
                spawn.angles.y + 180.,
                true,
            ));
        }
        if let Some(key) = prop {
            let spawn = base.spawn().context("Нет старта")?;
            let config = xsource::wild::Config::from_scene(&base).context("Нужен лес")?;
            let world = xsource::wild::Landscape::shared(config).map_err(anyhow::Error::msg)?;
            let feet = xsource::sim::units::to_meters(spawn.pos);
            let dir = xsource::rotation(xsource::Vec3::Y * spawn.angles.y) * xsource::Vec3::X;
            let (radius, h) = self.prop_dimensions(key)?;
            let pos = feet
                + dir * (1.9 + radius)
                + xsource::Vec3::Z.cross(dir) * if ambush { 0.95 } else { 0. };
            let p = pos.with_z(world.at(pos.truncate()).h + h + 0.12);
            kit.props.push((
                key.into(),
                xsource::sim::units::to_hammer(p),
                spawn.angles.y + 180.,
                false,
            ));
        }
        let mut scene = kit.assemble(&mut self.fs, &self.items, base.clone())?;
        if ambush
            && let Some((_, target, _, _)) = kit.props.first()
            && let Some(spawn) = scene
                .entities
                .iter_mut()
                .find(|e| e.kind == xsource::Kind::Spawn)
        {
            let mut cam = scene.camera;
            cam.pos = spawn.pos + xsource::Vec3::Z * 64.;
            cam.look_at(*target + xsource::Vec3::Z * 50.);
            spawn.angles.x = cam.pitch;
        }
        self.selected = self
            .entries
            .iter()
            .position(|e| e.path == kit.tool)
            .map_or(0, |n| n + 2);
        if ambush && self.entries.iter().any(|e| e.section == 8) {
            self.section = 8;
        } else if let Some(e) = self
            .selected
            .checked_sub(2)
            .and_then(|i| self.entries.get(i))
        {
            self.section = if kit.tool.starts_with("models/weapons/w_iwp_") {
                10
            } else {
                e.section
            };
        }
        if prop.is_some() {
            self.section = 9;
        }
        self.field = Some((base, kit));
        self.opened = false;
        Ok(scene)
    }
    pub fn field_scene(
        &mut self,
        index: usize,
        sim: &xsource::sim::Simulation,
        scene: &Scene,
    ) -> Result<Scene> {
        use xsource::{
            Kind, Vec3,
            sim::units::{to_hammer, to_meters},
        };
        let (base, old) = self.field.as_ref().context("Нет генератора")?;
        let mut base = base.clone();
        base.sun = scene.sun;
        let mut kit = old.clone();
        for ((_, p, yaw, _), e) in kit.props.iter_mut().zip(scene.entities.iter().filter(|e| {
            e.property("xsource_drop").is_some() || e.property("xsource_walk_route").is_some()
        })) {
            *p = e.pos;
            *yaw = e.angles.y;
        }
        let w = sim.wilderness.as_ref().context("Нет ландшафта")?;
        let mut feet = to_meters(sim.player_pos);
        if sim.piloting() || sim.noclip {
            feet.z = w.surface(feet.truncate()).h + 0.12;
        }
        let spawn = base
            .entities
            .iter_mut()
            .find(|e| e.kind == Kind::Spawn)
            .context("Нет старта")?;
        spawn.pos = to_hammer(feet);
        spawn.angles = Vec3::new(sim.pitch, sim.yaw, 0.);
        match index {
            0 => {
                kit.props.pop();
            }
            1 => {
                kit.props.clear();
            }
            _ => {
                let entry = self.entries.get(index - 2).context("Неизвестный предмет")?;
                let path = entry.path.clone();
                let key = &path;
                let kind = self.items.get(key).map_or("", |d| d.kind.as_str());
                if !self.inspect && entry.section == 11 {
                    kit.hands = Some(key.clone());
                    if !kit.tool.starts_with("models/weapons/w_iwp_")
                        && !kit.tool.contains("/rust/")
                    {
                        if let Some(tool) =
                            self.items.keys().find(|k| k.ends_with("/w_iwp_ak103.mdl"))
                        {
                            kit.tool = tool.clone();
                        } else {
                            kit.tool = key.clone();
                        }
                    }
                } else if !self.inspect && kind == "actor" {
                    kit.suit = key.clone();
                } else if !self.inspect && !kind.is_empty() && kind != "supply" {
                    kit.tool = key.clone();
                } else {
                    anyhow::ensure!(
                        kit.props.len() < 8,
                        "Уже 8 объектов. Уберите один или очистите площадку."
                    );
                    let npc = entry.section == 8
                        || kind == "actor"
                        || matches!(entry.group, Group::Cast | Group::Citizens);
                    let forward = xsource::rotation(Vec3::Y * sim.yaw) * Vec3::X;
                    let pos = if npc {
                        let center = feet
                            + forward
                                * if xsource::sim::workshop::hostile(key) {
                                    7.2
                                } else {
                                    4.5
                                };
                        let p = [0., 1., -1., 2., -2., 3., -3., 4.]
                            .into_iter()
                            .map(|lane| center + Vec3::Z.cross(forward) * (lane * 1.6))
                            .find(|candidate| {
                                kit.props.iter().all(|(_, p, _, _)| {
                                    to_meters(p.truncate()).distance(candidate.truncate()) > 1.
                                })
                            })
                            .context("Нет места для NPC")?;
                        p.with_z(w.surface(p.truncate()).h + 0.05)
                    } else {
                        let (radius, h) = self.prop_dimensions(key)?;
                        let p = feet + forward * (1.9 + radius);
                        p.with_z(w.surface(p.truncate()).h + h + 0.33)
                    };
                    kit.props.push((path, to_hammer(pos), sim.yaw + 180., npc));
                }
            }
        }
        let mut result = kit.assemble(&mut self.fs, &self.items, base)?;
        // Placement appends, undoes the last item or clears everything.
        // Surviving actors therefore retain their order even when gear changes indices.
        for (e, g) in result
            .entities
            .iter_mut()
            .filter(|e| e.property("xsource_raider") == Some("1"))
            .zip(sim.combat.guards.values())
        {
            e.properties
                .push(("xsource_remaining_hp".into(), g.hp.to_string()));
        }
        self.field.as_mut().unwrap().1 = kit;
        Ok(result)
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
        self.tab = if self.entries[index - 2].workshop {
            self.section = if self.entries[index - 2].section == 6 {
                6
            } else {
                0
            };
            Some(Group::Other)
        } else {
            match self.entries[index - 2].group {
                Group::Other => None,
                g => Some(g),
            }
        };
        Ok(scene)
    }
    pub fn room(&mut self, index: usize) -> Result<Scene> {
        match index {
            0 => Ok(motion::test_scene()),
            1 => Ok(motion::walk_scene()),
            i => {
                let entry = self.entries.get(i - 2).context("Нет такой модели")?;
                if !self.inspect
                    && let Some(item) = self.items.get(&entry.path)
                {
                    return xsource::sim::workshop::room(&mut self.fs, &entry.path, item);
                }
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
                    if self.tab == Some(Group::Other) {
                        e.workshop
                            && match self.section {
                                0 => e.section != 6 && e.section != 9,
                                6 => true,
                                10 => {
                                    e.path.starts_with("models/weapons/w_iwp_")
                                        && self.items.contains_key(&e.path)
                                }
                                n => e.section == n,
                            }
                    } else {
                        self.tab.is_none_or(|t| e.group == t)
                    }
                } else {
                    e.path.contains(&q)
                        || e.label.to_lowercase().contains(&q)
                        || self
                            .items
                            .get(&e.path)
                            .is_some_and(|d| d.class.contains(&q))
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

    pub fn hint(
        &self,
        p: &egui::Painter,
        r: Rect,
        active: bool,
        stats: bool,
        sim: &xsource::sim::Simulation,
    ) {
        if sim.field_tools || sim.ordnance.selected.is_some() {
            let mode = if sim.field_tools {
                "Инструменты  •  E взять   B песок   ПКМ действие   Q бросить   H помощь"
            } else {
                "Полигон  •  F7 вернуть снаряжение"
            };
            glass::telemetry(
                p,
                r.left_top() + vec2(16., if stats { 52. } else { 16. }),
                mode,
            );
            return;
        }
        let trial = sim.trial.as_ref();
        let name = if let Some((_, kit)) = &self.field {
            self.items
                .get(&kit.tool)
                .map_or("Лес", |i| i.title.as_str())
        } else {
            match self.selected {
                0 => "Манекен",
                1 => "Вектор 02",
                n => self.entries[n - 2].label.as_str(),
            }
        };
        if let Some(t) = trial {
            let info = match t.kind.as_str() {
                "rotor" => format!(
                    "Высота {:.1} м    Скорость {:.1} м/с    WASD   Мышь    Пробел / Ctrl",
                    t.height, t.speed
                ),
                "heal" => "ЛКМ    Лечение и восстановление здоровья".into(),
                "use" => "ЛКМ    Показать применение препарата".into(),
                "pda" => format!(
                    "КПК    X {:.0} м    Y {:.0} м    Высота {:.1} м",
                    xsource::sim::units::to_meters(sim.player_pos.x),
                    xsource::sim::units::to_meters(sim.player_pos.y),
                    xsource::sim::units::to_meters(sim.player_pos.z)
                ),
                _ => format!(
                    "{}     Попадания {}    Очки {:.0}",
                    match t.kind.as_str() {
                        "gravity" => "ЛКМ   Толкнуть    ПКМ   Взять / отпустить предмет",
                        "bait" => "ЛКМ   Бросить приманку",
                        "melee"
                            if t.tool.starts_with("iwp_")
                                || matches!(t.tool.as_str(), "crowbar" | "stunstick") =>
                            "ЛКМ   Удар",
                        "melee" => "ЛКМ   Удар    ПКМ   Бросок",
                        "hands" => "ЛКМ   Удар",
                        "blast" if t.tool == "slam" => "ЛКМ   Заряд    ПКМ   Подрыв    R   Ещё",
                        "blast" => "ЛКМ   Пуск    R   Перезарядка",
                        "bow" if t.tool == "crossbow" =>
                            "ЛКМ   Стрельба    ПКМ   Прицел    R   Зарядить",
                        "gun" if t.tool == "shotgun" =>
                            "ЛКМ   Выстрел    ПКМ   Прицел    X   Дуплет    R   Зарядить",
                        "gun" if t.tool == "smg1" =>
                            "ЛКМ   Огонь    ПКМ   Прицел    X   Граната    R   Зарядить",
                        "gun" if t.tool == "ar2" =>
                            "ЛКМ   Огонь    ПКМ   Прицел    X   Импульс    R   Зарядить",
                        _ => "ЛКМ   Стрельба    ПКМ   Прицел    R   Перезарядка",
                    },
                    t.hits,
                    t.points
                ),
            };
            glass::telemetry(
                p,
                r.left_top() + vec2(16., if stats { 86. } else { 50. }),
                &info,
            );
        }
        let mode = if trial.is_some() {
            "Испытание"
        } else if active {
            "Физика"
        } else {
            "Осмотр"
        };
        let pos = r.left_top() + vec2(16., if stats { 52. } else { 16. });
        let status = if let Some((_, kit)) = &self.field {
            let suit = self.items.get(&kit.suit).map_or("", |i| i.title.as_str());
            format!("Q   Спавн     F4   Камера     •     {suit}     •     {name}")
        } else {
            format!("{name}   /   {mode}     •     F2   Выбор     PgUp / PgDn   Смена")
        };
        if trial.is_some() {
            let inv = &sim.inventory;
            let ammo = if let Some(w) = inv.active().filter(|w| w.capacity > 0) {
                if inv.reloading() {
                    "Перезарядка".into()
                } else if let Some(t) = trial.filter(|t| matches!(t.tool.as_str(), "smg1" | "ar2"))
                {
                    format!("{} / {}  +{}", w.clip, inv.reserve(), t.alternate_ammo)
                } else {
                    format!("{} / {}", w.clip, inv.reserve())
                }
            } else {
                String::new()
            };
            glass::telemetry(
                p,
                r.right_top() + vec2(-202., if stats { 52. } else { 16. }),
                &format!("ОЗ   {:.0}    {ammo}", sim.health),
            );
        }
        glass::telemetry(p, pos, &status);
    }

    pub fn menu(&mut self, ui: &mut egui::Ui) -> Option<usize> {
        let ctx = ui.ctx().clone();
        let screen = ctx.content_rect();
        let width = (screen.width() * 0.38)
            .clamp(312., if self.workshop { 462. } else { 398. })
            .min(screen.width() - 40.);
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
                            RichText::new(if self.field.is_some() {
                                "XSOURCE   /   ЛЕС"
                            } else {
                                "XSOURCE   /   ИСПЫТАТЕЛЬНЫЙ ЗАЛ"
                            })
                            .size(11.)
                            .strong()
                            .color(ACCENT),
                        );
                    });
                    ui.label(
                        RichText::new(if self.field.is_some() {
                            "Меню спавна"
                        } else if self.workshop {
                            "Персонажи и предметы"
                        } else {
                            "Выбор персонажа"
                        })
                        .size(23.)
                        .strong()
                        .color(TEXT),
                    );
                    ui.horizontal(|ui| {
                        let w = (ui.available_width() - 6.) * 0.5;
                        let commands = if self.field.is_some() {
                            ["Убрать последний", "Очистить спавн"]
                        } else {
                            ["Манекен", "Вектор 02"]
                        };
                        for (n, title) in commands.into_iter().enumerate() {
                            if ui
                                .add_sized(
                                    [w, 33.],
                                    egui::Button::new(title)
                                        .selected(self.field.is_none() && self.selected == n),
                                )
                                .clicked()
                            {
                                choice = Some(n);
                            }
                        }
                    });
                    ui.add_space(2.);
                    if self.field.is_some()
                        && let Some(n) = self
                            .entries
                            .iter()
                            .position(|e| e.path == "models/combine_soldier.mdl")
                        && ui
                            .add_sized(
                                [ui.available_width(), 30.],
                                egui::Button::new("+   Противник с SMG1     ·     7 м впереди"),
                            )
                            .clicked()
                    {
                        choice = Some(n + 2);
                    }
                    let search = ui.add(
                        egui::TextEdit::singleline(&mut self.search)
                            .hint_text("Поиск по имени или файлу MDL")
                            .desired_width(f32::INFINITY)
                            .margin(egui::Margin::symmetric(10, 8)),
                    );
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.;
                        for (tab, name) in [
                            (Some(Group::Other), "Арсенал и аддоны"),
                            (Some(Group::Cast), "Герои"),
                            (Some(Group::Citizens), "Жители"),
                            (Some(Group::Creatures), "Существа"),
                            (None, "Все"),
                        ] {
                            if tab == Some(Group::Other) && !self.workshop {
                                continue;
                            }
                            if ui
                                .selectable_label(self.tab == tab && self.search.is_empty(), name)
                                .clicked()
                            {
                                self.tab = tab;
                                self.search.clear();
                            }
                        }
                    });
                    if self.tab == Some(Group::Other)
                        && self.search.is_empty()
                        && !self.items.is_empty()
                    {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 3.;
                            for (i, name) in [
                                (0, "Все"),
                                (7, "HL2"),
                                (10, "IWP"),
                                (11, "Руки"),
                                (8, "Alyx · NPC"),
                                (9, "Пропы"),
                                (1, "Тело"),
                                (2, "Огонь"),
                                (3, "Бой"),
                                (4, "Взрыв"),
                                (5, "Ещё"),
                                (6, "Модели"),
                            ] {
                                if i >= 7
                                    && !self.entries.iter().any(|e| {
                                        if i == 10 {
                                            e.path.starts_with("models/weapons/w_iwp_")
                                                && self.items.contains_key(&e.path)
                                        } else {
                                            e.section == i
                                        }
                                    })
                                {
                                    continue;
                                }
                                ui.selectable_value(&mut self.section, i, name);
                            }
                        });
                    }
                    let ids = self.filtered();
                    if search.lost_focus() && ctx.input(|i| i.key_pressed(Key::Enter)) {
                        choice = ids.first().copied();
                    }
                    ui.label(
                        RichText::new(format!(
                            "Найдено {}    /    {}",
                            ids.len(),
                            if self.field.is_some() {
                                "Нажмите на предмет или персонажа"
                            } else {
                                "Нажмите на имя для запуска"
                            }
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
                            .id_salt((
                                "actors",
                                self.tab.map(|t| t as u8),
                                self.section,
                                &self.search,
                            ))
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
                                        self.items
                                            .get(&e.path)
                                            .map(|d| match d.kind.as_str() {
                                                "heal" => "Лечение   /   восстановление",
                                                "supply" => {
                                                    "Снабжение   /   в поле E пополняет запас"
                                                }
                                                "use" => "Препарат   /   демонстрация применения",
                                                "pda" => "КПК   /   координаты",
                                                "hands"
                                                    if e.section == 11 && self.field.is_some() =>
                                                {
                                                    "Надеть с оружием IWP или Rust"
                                                }
                                                "actor" if d.class.contains("scientist") => {
                                                    "NPC   /   поиск и огонь очередями"
                                                }
                                                "actor" => {
                                                    if self.field.is_some() {
                                                        "Костюм   /   надеть или поставить NPC"
                                                    } else {
                                                        "Костюм   /   ходьба и падения"
                                                    }
                                                }
                                                "rotor" => "Миникоптер   /   полёт",
                                                "gravity" => "Гравипушка   /   толчок и захват",
                                                "bait" => "Приманка   /   отвлечь преследователя",
                                                "melee"
                                                    if e.section == 7
                                                        || d.class.starts_with("iwp_") =>
                                                {
                                                    "Ближний бой   /   удар"
                                                }
                                                "melee" => "Ближний бой   /   бросок",
                                                "hands" => "Без оружия   /   удар",
                                                "bow" if d.class == "crossbow" => {
                                                    "Арбалет   /   прицел и болт"
                                                }
                                                "bow" => "Лук   /   полёт стрелы",
                                                "blast" => "Снаряд   /   взрыв",
                                                _ => "Тир   /   стрельба",
                                            })
                                            .unwrap_or(if e.section == 8 {
                                                "Альянс   /   вооружённый противник"
                                            } else {
                                                &e.path
                                            }),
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
                    if self.field.is_some() {
                        ui.checkbox(&mut self.inspect, "Поставить перед собой вместо экипировки");
                    } else {
                        ui.checkbox(&mut self.inspect, "Только осмотр модели");
                    }
                    ui.label(
                        RichText::new(if self.field.is_some() {
                            "Q / Esc   В лес     •     Костюм надевается на игрока"
                        } else {
                            "F2 / Esc   Вернуться в зал      •      PgUp / PgDn   Смена"
                        })
                        .size(12.)
                        .color(MUTED),
                    );
                });
            });
        choice
    }
}
