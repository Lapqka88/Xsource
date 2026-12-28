//! Shared Play-mode HUD rendered in both Xsource Studio and standalone xsource-player.
//! Pure egui::Painter drawing with Cyrillic/ASCII labels (zero tofu glyphs).
use eframe::egui::{self, Align2, Color32, FontId, Painter, Pos2, Rect, Stroke};
use xsource::{Scene, sim::Simulation};

use crate::glass::{self, ACCENT, BORDER as BORDER_HUD, MUTED as TEXT_MUTED, TEXT as TEXT_PRIMARY};
const VITAL: Color32 = Color32::from_rgb(121, 245, 212);
const CRITICAL: Color32 = Color32::from_rgb(255, 113, 117);

pub fn read_actions(i: &egui::InputState, input: &mut xsource::sim::PlayerInput) {
    use egui::Key;
    input.primary_action = i.pointer.primary_pressed() || i.pointer.primary_down();
    input.reload = i.key_pressed(Key::R);
    let pressed = |key| {
        i.events
            .iter()
            .any(|e| matches!(e,egui::Event::Key{key:k,pressed:true,repeat:false,..} if *k==key))
    };
    input.coast = xsource::sim::CoastInput {
        game: pressed(Key::F2),
        mark: pressed(Key::F3),
        grab: i.pointer.primary_pressed(),
        scoop: i.key_down(Key::B),
        dig: i.key_down(Key::U),
        dump: i.key_down(Key::O),
        tamp: i.key_down(Key::P),
        release: i.pointer.primary_released(),
        throw: pressed(Key::Q),
        tap: i.pointer.secondary_pressed(),
        press: i.pointer.secondary_down(),
        scrape: i.key_down(Key::X),
        spin: i.key_down(Key::R),
        push: i.pointer.middle_down(),
        strong: pressed(Key::G),
        surge: pressed(Key::T),
        light: pressed(Key::L),
        help: pressed(Key::H),
        heat: i.key_down(Key::C),
        hose: i.key_down(Key::Z),
        unpin: pressed(Key::Y),
        wind: pressed(Key::J),
        thermal: pressed(Key::K),
        refill: pressed(Key::N),
        sample: pressed(Key::I),
    };
    for (slot, key) in [
        Key::Num1,
        Key::Num2,
        Key::Num3,
        Key::Num4,
        Key::Num5,
        Key::Num6,
        Key::Num7,
        Key::Num8,
        Key::Num9,
        Key::Num0,
    ]
    .iter()
    .enumerate()
    {
        if i.key_pressed(*key) {
            input.slot = slot as u8 + 1;
        }
    }
    for event in &i.events {
        if let egui::Event::MouseWheel { delta, .. } = event
            && delta.y != 0.
        {
            input.cycle = -(delta.y.signum() as i8);
        }
    }
}

fn draw_materials(p: &Painter, view: Rect, scene: &Scene, camp: &xsource::lab::Camp, help: bool) {
    let target = camp.focus;
    let mut name = "Мастерская у воды";
    let mut value = String::new();
    let mut warm = camp.heating;
    if let Some(hit) = target
        && let Some(e) = scene.entities.get(hit.entity)
    {
        let sample = if let Some(f) = camp.panels.iter().find(|f| f.entity == hit.entity) {
            f.cloth.nodes.get(hit.node).map(|p| &p.patch)
        } else if let Some(wood) = camp.logs.iter().find(|l| l.entity == hit.entity) {
            (0..wood.skin.len())
                .min_by(|&a, &b| {
                    wood.point(a)
                        .distance_squared(hit.pos)
                        .total_cmp(&wood.point(b).distance_squared(hit.pos))
                })
                .map(|index| &wood.skin[index])
        } else {
            None
        };
        if let Some(patch) = sample {
            name = &e.name;
            warm |= patch.temp_c > 160.;
            value = format!(
                "{:.0} °C    Влага {:.0}%    Целостность {:.0}%",
                patch.temp_c,
                patch.saturation() * 100.,
                patch.integrity() * 100.
            );
            if patch.oil_kg > 1e-7 || patch.salt_kg > 1e-7 {
                value = format!(
                    "{:.0} °C   Влага {:.0}%   Соль {:.0} г/м²   Масло {:.0}%",
                    patch.temp_c,
                    patch.saturation() * 100.,
                    patch.salt_kg * 1000. / patch.area_m2,
                    patch.oil_fraction() * 100.
                );
            }
        } else if let Some(t) = camp.tanks.iter().find(|t| t.entity == hit.entity) {
            name = &e.name;
            value = format!(
                "{:.1} л    {:.0} кг/м³    Слой {:.0} мм",
                t.volume() * 1e3,
                t.mass_kg() / t.volume().max(1e-8),
                (t.level() - t.bottom.z) * 1e3
            );
        } else if e.property("coast_item") == Some("float") {
            name = &e.name;
            if let Some(t) = camp.tanks.iter().find(|t| t.contains(hit.pos.truncate())) {
                let liquid = scene.entities[t.entity].name.trim_start_matches("Чаша · ");
                value = format!(
                    "{liquid}    {:.0} кг/м³",
                    t.mass_kg() / t.volume().max(1e-8)
                );
            }
        }
    }
    let accent = if warm {
        Color32::from_rgb(255, 172, 80)
    } else {
        Color32::from_rgb(148, 229, 224)
    };
    if help || camp.infrared || camp.heating || camp.flowing || !value.is_empty() || camp.tick < 540
    {
        let width = (view.width() - 28.).clamp(236., 319.);
        let at = view.left_top() + egui::vec2(16., 16.);
        let h = if help { 168. } else { 82. };
        let bg = Rect::from_min_size(at, egui::vec2(width, h));
        p.rect_filled(bg, 10., Color32::from_rgba_unmultiplied(13, 22, 27, 210));
        let line = |x: f32, y: f32, text: &str, sz: f32, c: Color32| {
            p.text(
                at + egui::vec2(x, y),
                Align2::LEFT_CENTER,
                text,
                FontId::proportional(sz),
                c,
            );
        };
        let norm = Color32::from_rgb(239, 242, 242);
        let hint = Color32::from_rgb(197, 210, 217);
        let meter = if camp.infrared {
            "Тепловизор"
        } else {
            name
        };
        line(13., 17., meter, 14.4, accent);
        let water = format!("{:.1} л", camp.nozzle_litres());
        line(
            width - 54.,
            17.,
            &water,
            13.,
            Color32::from_rgb(162, 213, 250),
        );
        let px = (width / 22.3).min(13.);
        let details = if value.is_empty() {
            "Наведите на полотно, чашу или полено"
        } else {
            &value
        };
        line(13., 40., details, px, norm);
        line(
            13.,
            62.,
            &format!("C   нагрев      Z   {}     H   помощь", camp.nozzle_name()),
            px,
            hint,
        );
        if help {
            line(
                13.,
                84.,
                "ЛКМ   потянуть ткань       Y   снять зажим",
                px,
                hint,
            );
            line(13., 106., "J   ветер       K   тепловизор", px, hint);
            line(13., 128., "I   из чаши        N   чистая вода", px, hint);
            line(
                13.,
                150.,
                "F5   запомнить       F9   восстановить",
                px,
                hint,
            );
        }
    }
}

/// Renders the full in-game HUD overlay (fade, crosshair, HEV health bar, captions, prompts, controls).
fn wild_hud(p: &Painter, view: Rect, sim: &Simulation, w: &xsource::sim::Wilderness) {
    use xsource::{sim::units::to_meters, wild::Species};
    let c = view.center();
    let feet = to_meters(sim.player_pos);
    let sample = w.surface(feet.truncate());
    let icon = if w.focus.is_some() || w.sand_focus.is_some() {
        VITAL
    } else {
        Color32::from_white_alpha(187)
    };
    if sim.aim_fraction > 0.85 && !sim.third_person {
        p.circle_filled(c, 3.8, Color32::from_rgba_unmultiplied(255, 45, 20, 45));
        p.circle_filled(c, 1.55, Color32::from_rgb(255, 68, 34));
        p.circle_filled(c, 0.65, Color32::from_rgb(255, 230, 180));
    } else {
        p.circle_filled(c, 2.1, Color32::from_black_alpha(88));
        p.circle_stroke(c, 2.1, Stroke::new(0.95, icon));
    }
    if w.swing > 0. {
        let d = egui::vec2(4., 4.) * (1. + w.swing);
        p.line_segment([c - d, c + d], Stroke::new(w.swing * 1.6, icon));
    }
    let position = Pos2::new(c.x, view.bottom() - 47.);
    if w.help {
        let state = if sim.noclip {
            "Полёт"
        } else if w.swimming {
            "В воде"
        } else {
            "Пешком"
        };
        let title = format!(
            "{}    •    {}    •    {}    •    {:.1} м/с",
            sample.biome(),
            state,
            if w.air.progress() < 1. {
                format!(
                    "{} · {:.0} %",
                    w.weather.label(),
                    (w.air.progress() * 100.).floor()
                )
            } else {
                w.weather.label().to_owned()
            },
            w.wind.length()
        );
        let info = format!(
            "№ {}    Высота {:.1} м    Тел рядом {}    Перемещено {}",
            w.world.config.seed,
            feet.z,
            w.resident_objects(),
            w.moved.len()
        );
        let lines = format!(
            "{title}\n{info}\n1 Роща     2 Ручей     3 Поляна     4 Пляж     5 Перевал     6 Снег     7 Панорама     8 Прибой\n9 Тропа к броду     0 Пойменный луг     V Полёт     Shift Быстрее     Пробел Вверх     Ctrl Вниз\nПКМ Рубить     Е Взять     Q Бросить     СКМ Толкнуть     G Сила\nU Копать     O Высыпать грунт     P Трамбовать     F6 Сохранить грунт     F10 Загрузить\nB Набрать песок     ПКМ Сыпать     Q Высыпать     Y Волна     Shift+Y Дальняя волна\nT Погода     J Порывы ветра     L Солнце     H Скрыть"
        );
        draw_badge_centered(p, position - egui::vec2(0., 51.), &lines, BORDER_HUD);
        return;
    }
    if w.message_time > 0. {
        draw_badge_centered(p, position, &w.message, BORDER_HUD);
    } else if let Some(material) = w.earth.material() {
        draw_badge_centered(
            p,
            position,
            &format!(
                "{}   •   {:.1} л   •   {:.1} кг       U  Копать     O  Высыпать     P  Трамбовать",
                material.label(),
                w.earth.volume_m3() * 1000.,
                w.earth.mass_kg()
            ),
            BORDER_HUD,
        );
    } else if w.grains.hand_m3 > 0.0000001 {
        draw_badge_centered(
            p,
            position,
            &format!(
                "Песок  {:.2} л    •    Влажность  {:.0}%       ПКМ   Сыпать     Q   Высыпать",
                w.grains.hand_m3 * 1000.,
                w.grains.wet * 100.
            ),
            BORDER_HUD,
        );
    } else if let Some(o) = w.held.and_then(|id| w.moved.get(&id)) {
        draw_badge_centered(
            p,
            position,
            &format!(
                "{}   {:.1} кг     Е   Отпустить      Q   Бросить",
                o.source.kind.name(),
                o.source.mass_kg()
            ),
            BORDER_HUD,
        );
    } else if let Some(point) = w.sand_focus
        && let Some(s) = w.shore.as_ref()
    {
        let wet = s.ground.wetness(s.local(point.truncate()));
        let name = if wet > 0.87 {
            "Мокрый песок"
        } else if wet > 0.32 {
            "Влажный песок"
        } else {
            "Песок"
        };
        draw_badge_centered(
            p,
            position,
            &format!("{name}    U   Копать     P   Трамбовать     B   Набрать     Y   Волна"),
            BORDER_HUD,
        );
    } else if let Some(o) = w.focus
        && w.distance < 3.8
    {
        let prompt = if o.kind.tree() && !w.moved.contains_key(&o.id) {
            let done = w.cuts.get(&o.id).copied().unwrap_or_default();
            if w.distance > 2.75 {
                format!("{:.1} м", o.height)
            } else if done > 0. {
                format!("ПКМ   Рубить    {:.0}%", done * 100.)
            } else {
                "ПКМ   Рубить".into()
            }
        } else if matches!(o.kind, Species::Shrub | Species::Stump) {
            "".to_owned()
        } else if o.mass_kg() <= 36. || w.strong {
            "Е   Взять".to_owned()
        } else {
            "G   Усилить захват".to_owned()
        };
        if !prompt.is_empty() {
            draw_badge_centered(
                p,
                position,
                &format!("{}   {:.1} кг     {prompt}", o.kind.name(), o.mass_kg()),
                BORDER_HUD,
            );
        }
    } else if sim.time < 6. {
        draw_badge_centered(
            p,
            position,
            "1–9, 0   Места      V   Полёт      H   Управление",
            BORDER_HUD,
        );
    }
}

pub fn walk_controls(i: &egui::InputState, scene: &Scene, sim: &mut Simulation) {
    if (i.key_pressed(egui::Key::T) || i.key_pressed(egui::Key::G))
        && xsource::sim::motion::is_lab(scene)
    {
        if i.key_pressed(egui::Key::T) {
            sim.toggle_walk();
        }
        if i.key_pressed(egui::Key::G) {
            sim.toggle_run();
        }
    }
}

fn motion_hud(
    p: &Painter,
    view: Rect,
    state: xsource::sim::motion::MotionState,
    prompt: Option<&str>,
    exit_hint: &str,
) {
    use xsource::sim::motion::Phase;
    let (label, tint) = match state.phase {
        Phase::Balancing => ("Равновесие", VITAL),
        Phase::Walking if state.running => ("Быстрый шаг", ACCENT),
        Phase::Walking => ("Ходьба", VITAL),
        Phase::Staggering => ("Шаг для опоры", ACCENT),
        Phase::Bracing if state.npc.is_some() => ("Защита", Color32::from_rgb(255, 195, 84)),
        Phase::Bracing => ("Защита при падении", Color32::from_rgb(255, 195, 84)),
        Phase::Fallen => ("На полу", CRITICAL),
        Phase::Recovering => ("Подъём", ACCENT),
    };
    let wide = view.width() > 940.;
    let anchor = view.left_bottom() + egui::vec2(20., if wide { -20. } else { -69. });
    let size = egui::vec2(232., 86.);
    let panel = Rect::from_min_size(anchor - egui::vec2(0., size.y), size);
    glass::surface(
        p,
        panel,
        14.,
        Color32::from_rgba_unmultiplied(11, 20, 32, 220),
        BORDER_HUD,
    );
    let at = panel.left_top() + egui::vec2(16., 17.);
    p.circle_filled(at + egui::vec2(3., 0.), 3.5, tint);
    p.text(
        at + egui::vec2(14., 0.),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(16.),
        TEXT_PRIMARY,
    );
    for (i, name) in ["Левая", "Правая"].iter().enumerate() {
        let pos = at + egui::vec2(i as f32 * 104., 26.);
        let grounded = state.supported_feet[i];
        let stroke = if grounded { tint } else { TEXT_MUTED };
        let bar = Rect::from_min_size(pos - egui::vec2(0., 3.), egui::vec2(18., 6.));
        if grounded {
            p.rect_filled(bar, 2., stroke);
        } else {
            p.rect_stroke(bar, 2., Stroke::new(1., stroke), egui::StrokeKind::Inside);
        }
        p.text(
            pos + egui::vec2(24., 0.),
            Align2::LEFT_CENTER,
            *name,
            FontId::proportional(12.),
            stroke,
        );
    }
    p.text(
        at + egui::vec2(0., 50.),
        Align2::LEFT_CENTER,
        format!(
            "Центр масс   {:.2} м     {:.2} м/с",
            state.center_m.z,
            state.velocity_mps.length()
        ),
        FontId::proportional(13.),
        TEXT_PRIMARY,
    );
    if state.npc.is_some() {
        p.text(
            egui::pos2(panel.right() - 13., at.y),
            Align2::RIGHT_CENTER,
            format!("{} шаг.", state.steps),
            FontId::proportional(12.),
            TEXT_PRIMARY,
        );
        let mode = if state.paused { "идти" } else { "стоп" };
        let speed = if state.running {
            "медленнее"
        } else {
            "быстрее"
        };
        draw_badge_centered(
            p,
            view.center_top() + egui::vec2(0., if wide { 34. } else { 67. }),
            &format!("T — {mode}       G — {speed}"),
            BORDER_HUD,
        );
    }
    let action = prompt.unwrap_or(if state.npc.is_some() {
        "Наведите прицел на персонажа"
    } else {
        "Наведите прицел на манекен"
    });
    draw_badge_centered(
        p,
        view.center_bottom() - egui::vec2(0., 36.),
        action,
        ACCENT,
    );
    if wide {
        p.text(
            view.right_bottom() - egui::vec2(20., 36.),
            Align2::RIGHT_CENTER,
            exit_hint,
            FontId::proportional(13.),
            TEXT_PRIMARY,
        );
    }
}

pub fn draw_play_hud(
    painter: &Painter,
    rect: Rect,
    scene: &Scene,
    sim: Option<&Simulation>,
    paused: bool,
    exit_hint: &str,
    show_subtitles: bool,
) {
    let c = rect.center();
    if let Some(s) = sim
        && !paused
        && (!s.combat.flashes.is_empty() || s.combat.blast.is_some())
    {
        gun_effects(painter, rect, s, scene.camera.fov);
    }
    if let Some(s) = sim
        && let Some(w) = &s.wilderness
        && s.health > 0.
    {
        if !paused {
            wild_hud(painter, rect, s, w);
            if s.inventory.hit_feedback > 0. {
                for n in 0..4 {
                    let v = egui::Vec2::angled((n as f32 + 0.5) * std::f32::consts::FRAC_PI_2);
                    painter
                        .line_segment([c + v * 7., c + v * 12.], Stroke::new(1.7, Color32::WHITE));
                }
            }
            if s.inventory.hurt_feedback > 0.
                && let Some(origin) = s.inventory.attacker
            {
                let v = origin - s.player_pos;
                let bearing = s.yaw.to_radians() - v.y.atan2(v.x) - std::f32::consts::FRAC_PI_2;
                let arc = (0..23)
                    .map(|i| {
                        c + egui::Vec2::angled(bearing - 0.44 + i as f32 * 0.04)
                            * rect.height()
                            * 0.13
                    })
                    .collect();
                painter.add(egui::Shape::line(
                    arc,
                    Stroke::new(
                        4.,
                        Color32::from_rgba_unmultiplied(
                            245,
                            73,
                            45,
                            (s.inventory.hurt_feedback * 960.) as u8,
                        ),
                    ),
                ));
            }
        }
        return;
    }
    if let Some(coast) = sim.and_then(|s| s.coast.as_ref()) {
        let hand = &coast.hand;
        if !paused {
            if let Some(s) = sim {
                draw_beach_trials(painter, rect, scene, s);
            }
            if let Some(lab) = &coast.camp
                && coast.trials.mode == xsource::sim::BeachGame::Free
            {
                draw_materials(painter, rect, scene, lab, hand.help);
            }
            if hand.help {
                let mode = if hand.strong {
                    "усиленный"
                } else {
                    "обычный"
                };
                let target = hand.grip.or_else(|| hand.focus.map(|p| p.entity));
                let info = target
                    .and_then(|id| {
                        let entity = scene.entities.get(id)?;
                        let body = sim?.body_state(id)?;
                        Some(format!("{}    {:.2} кг", entity.name, body.mass_kg))
                    })
                    .unwrap_or_else(|| "Берег".to_owned());
                let info = if coast.grains.hand_m3 > 0. {
                    format!("Песок в руке    {:.2} л", coast.grains.hand_m3 * 1000.)
                } else {
                    info
                };
                let text = format!(
                    "{info}    ·    Захват {mode}\nЛКМ удерживать     E взять или отпустить     G усилить\nКолесо дистанция     СКМ толкать     R вращать     Q бросить\nB зачерпнуть     ПКМ сыпать или ударить     X прижать\nL свет     T волна     F2 испытания     H скрыть"
                );
                draw_badge_centered(
                    painter,
                    Pos2::new(c.x, rect.bottom() - 72.),
                    &text,
                    BORDER_HUD,
                );
            } else if let Some(note) = hand.message() {
                draw_badge_centered(
                    painter,
                    Pos2::new(c.x, rect.bottom() - 46.),
                    note,
                    BORDER_HUD,
                );
            }
            painter.circle_filled(c, 2.4, Color32::from_black_alpha(127));
            painter.circle_stroke(c, 2.4, Stroke::new(0.82, Color32::from_white_alpha(149)));
        }
        return;
    }
    if let Some(sim) = sim {
        let fade = sim.screen_fade;
        if fade[3] > 0.005 {
            let color = Color32::from_rgba_unmultiplied(
                (fade[0].clamp(0.0, 1.0) * 255.0) as u8,
                (fade[1].clamp(0.0, 1.0) * 255.0) as u8,
                (fade[2].clamp(0.0, 1.0) * 255.0) as u8,
                (fade[3].clamp(0.0, 1.0) * 255.0) as u8,
            );
            painter.rect_filled(rect, 0.0, color);
        }
    }

    let in_cutscene = sim.is_some_and(Simulation::in_cutscene_camera);
    let interactive = sim.is_some_and(|s| s.prompt.is_some() || s.held_prop.is_some());
    if !in_cutscene && !paused && sim.is_none_or(|s| s.health > 0.) {
        if sim.is_some_and(|s| s.aim_fraction > 0.85 && !s.third_person) {
            painter.circle_filled(c, 1.8, Color32::from_rgb(255, 66, 34));
        } else {
            draw_crosshair(painter, c, interactive);
        }
    }

    let Some(sim) = sim else {
        return;
    };
    if sim.health <= 0. && !paused {
        painter.rect_filled(rect, 0., Color32::from_black_alpha(145));
        glass::surface(
            painter,
            Rect::from_center_size(c, egui::vec2(368., 118.)),
            24.,
            Color32::from_rgba_unmultiplied(20, 15, 29, 179),
            CRITICAL.gamma_multiply(0.42),
        );
        painter.text(
            c - egui::vec2(0., 20.),
            Align2::CENTER_CENTER,
            "Вы погибли",
            FontId::proportional(30.),
            CRITICAL,
        );
        painter.text(
            c + egui::vec2(0., 20.),
            Align2::CENTER_CENTER,
            "Enter — вернуться к точке старта",
            FontId::proportional(17.),
            TEXT_PRIMARY,
        );
        return;
    }
    if let Some(state) = sim.motion_states().next()
        && xsource::sim::motion::is_lab(scene)
    {
        if !paused {
            motion_hud(painter, rect, state, sim.prompt.as_deref(), exit_hint);
            if let Some(weapon) = sim
                .inventory
                .active()
                .filter(|w| w.class == "weapon_trainer")
                && let Some(g) = sim.combat.guards.values().next()
            {
                let ammo = if sim.inventory.reloading() {
                    "Зарядка".into()
                } else {
                    format!("{} / {}", weapon.clip, sim.inventory.reserve())
                };
                let status = if g.hp == 0. {
                    "Цель повержена".into()
                } else {
                    format!("Цель   {:.0}", g.hp)
                };
                glass::telemetry(
                    painter,
                    rect.left_top() + egui::vec2(16., 16.),
                    &format!(
                        "ТК-4     {ammo}     •     ОЗ   {:.0}     •     {status}",
                        sim.health
                    ),
                );
            }
        }
        return;
    }
    let inv = &sim.inventory;
    if sim.underwater() && !paused {
        painter.rect_filled(rect, 0., Color32::from_rgba_unmultiplied(12, 82, 112, 85));
        draw_badge_centered(
            painter,
            c + egui::vec2(0., 62.),
            &format!("Воздух   {:.0} с", sim.air_seconds()),
            TEXT_MUTED,
        );
    }
    if sim.on_ladder() && !paused {
        draw_badge_centered(
            painter,
            c + egui::vec2(0., 62.),
            "W / S — по лестнице     Пробел — спрыгнуть",
            TEXT_MUTED,
        );
    }
    if !paused && !in_cutscene {
        if inv.hurt_feedback > 0. {
            if let Some(origin) = inv.attacker {
                let dir = (origin - sim.player_pos).truncate().normalize_or_zero();
                let facing = sim.yaw.to_radians();
                let theta = facing - dir.y.atan2(dir.x) - std::f32::consts::FRAC_PI_2;
                let radius = rect.height().min(rect.width()) * 0.15;
                let arc = (0..=22)
                    .map(|i| c + egui::Vec2::angled(theta - 0.44 + i as f32 * 0.04) * radius)
                    .collect();
                painter.add(egui::Shape::line(
                    arc,
                    Stroke::new(
                        5.,
                        Color32::from_rgba_unmultiplied(
                            255,
                            84,
                            55,
                            (inv.hurt_feedback * 950.) as u8,
                        ),
                    ),
                ));
            }
            painter.rect_filled(
                rect,
                0.,
                Color32::from_rgba_unmultiplied(146, 5, 2, (inv.hurt_feedback * 245.) as u8),
            );
        }
        if inv.flash > 0. && sim.trial.is_none() {
            painter.circle_filled(
                c + egui::vec2(4., 16.),
                11.,
                Color32::from_rgba_unmultiplied(255, 195, 84, (inv.flash * 1500.) as u8),
            );
        }
        if inv.hit_feedback > 0. {
            for x in [-1., 1.] {
                for y in [-1., 1.] {
                    painter.line_segment(
                        [c + egui::vec2(x, y) * 6., c + egui::vec2(x, y) * 10.],
                        Stroke::new(2., TEXT_PRIMARY),
                    );
                }
            }
        }
        if let Some(weapon) = inv.active() {
            let bottom = rect.bottom() - 48.;
            let panel = Rect::from_min_max(
                Pos2::new(rect.right() - 206., bottom - 52.),
                Pos2::new(rect.right() - 14., bottom),
            );
            glass::badge(painter, panel, BORDER_HUD);
            painter.text(
                panel.left_top() + egui::vec2(12., 9.),
                Align2::LEFT_TOP,
                format!("[{}]  {}", weapon.slot, weapon.label()),
                FontId::proportional(12.),
                TEXT_PRIMARY,
            );
            let text = if inv.reloading() {
                "ПЕРЕЗАРЯДКА".into()
            } else if weapon.capacity > 0 {
                format!("{}   /   {}", weapon.clip, inv.reserve())
            } else {
                "БЛИЖНИЙ БОЙ".into()
            };
            painter.text(
                panel.right_bottom() - egui::vec2(12., 6.),
                Align2::RIGHT_BOTTOM,
                text,
                FontId::proportional(16.),
                VITAL,
            );
        }
    }

    // Centered/positioned game_text HUD message
    if let Some(msg) = &sim.hud_message {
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
        let bg = Rect::from_center_size(Pos2::new(mx, my), galley.size() + egui::vec2(24.0, 14.0));
        glass::badge(painter, bg, BORDER_HUD);
        painter.galley(bg.min + egui::vec2(12.0, 7.0), galley, fg);
    }

    // Health and status readout
    if !in_cutscene && !paused {
        draw_vital_panel(painter, rect, scene, sim);
    }

    // Subtitles stack
    if show_subtitles && !sim.subtitles.is_empty() && !paused {
        let mut y = rect.bottom()
            - if sim.prompt.is_some() && !in_cutscene {
                96.0
            } else {
                64.0
            };
        for sub in sim.subtitles.iter().rev() {
            let text = if let Some(sp) = &sub.speaker
                && !sp.starts_with(['!', '#'])
                && !sp.contains('_')
                && sp.chars().any(|c| !c.is_ascii() || c.is_uppercase())
            {
                format!("{sp}: {}", sub.text)
            } else {
                sub.text.clone()
            };
            let galley = painter.layout(
                text,
                FontId::proportional(13.0),
                TEXT_PRIMARY,
                (rect.width() * 0.68).max(240.0),
            );
            let size = galley.size() + egui::vec2(20.0, 10.0);
            let bg = Rect::from_center_size(Pos2::new(c.x, y - size.y * 0.5), size);
            glass::badge(painter, bg, BORDER_HUD);
            painter.galley(bg.min + egui::vec2(10.0, 5.0), galley, TEXT_PRIMARY);
            y -= size.y + 6.0;
        }
    }

    // Interaction prompt
    if let Some(prompt) = &sim.prompt
        && !paused
        && !in_cutscene
    {
        draw_badge_centered(
            painter,
            Pos2::new(c.x, rect.bottom() - 56.0),
            prompt,
            ACCENT,
        );
    }

    // Bottom control hints
    if paused || (!in_cutscene && !sim.noclip && sim.time > 8.) {
        return;
    }
    let controls = if in_cutscene {
        format!("Enter — пропустить сцену  •  {exit_hint}")
    } else if sim.noclip {
        format!(
            "WASD — полёт  •  Пробел/Ctrl — вверх/вниз  •  Shift — быстро  •  E — действие  •  ЛКМ — бросить  •  V — ходьба  •  {exit_hint}"
        )
    } else {
        format!(
            "WASD — ходьба  •  Пробел — прыжок  •  Shift — бег  •  Ctrl — присед  •  E — действие  •  F — фонарь  •  V — полёт  •  {exit_hint}"
        )
    };
    draw_badge_centered(
        painter,
        Pos2::new(c.x, rect.bottom() - 22.0),
        &controls,
        BORDER_HUD,
    );
}

fn draw_crosshair(painter: &Painter, c: Pos2, interactive: bool) {
    let color = if interactive {
        VITAL
    } else {
        Color32::from_rgba_unmultiplied(245, 248, 250, 215)
    };
    let gap = if interactive { 3.5 } else { 2.5 };
    let len = if interactive { 8.5 } else { 7.0 };
    let stroke = Stroke::new(if interactive { 1.8 } else { 1.5 }, color);
    for dir in [egui::Vec2::X, -egui::Vec2::X, egui::Vec2::Y, -egui::Vec2::Y] {
        let segment = [c + dir * gap, c + dir * len];
        painter.line_segment(
            segment,
            Stroke::new(stroke.width + 1.7, Color32::from_black_alpha(150)),
        );
        painter.line_segment(segment, stroke);
    }
    if interactive {
        painter.circle_stroke(c, 12., Stroke::new(1., VITAL.gamma_multiply(0.6)));
        painter.circle_filled(c, 1.4, VITAL);
    }
}

fn draw_vital_panel(painter: &Painter, rect: Rect, scene: &Scene, sim: &Simulation) {
    let hp = sim.health.clamp(0.0, 999.0);
    let hp_color = if hp <= 25.0 { CRITICAL } else { VITAL };

    let panel_w = 152.0;
    let panel_h = 52.0;
    let base_y = rect.bottom() - 48.0;
    let box_rect = Rect::from_min_size(
        Pos2::new(rect.left() + 14.0, base_y - panel_h),
        egui::vec2(panel_w, panel_h),
    );
    glass::badge(painter, box_rect, hp_color.gamma_multiply(0.46));

    // Small vector cross icon (medical / vitality)
    let icon_c = Pos2::new(box_rect.left() + 18.0, box_rect.top() + 20.0);
    painter.rect_filled(
        Rect::from_center_size(icon_c, egui::vec2(10.0, 3.2)),
        1.0,
        hp_color,
    );
    painter.rect_filled(
        Rect::from_center_size(icon_c, egui::vec2(3.2, 10.0)),
        1.0,
        hp_color,
    );

    painter.text(
        Pos2::new(box_rect.left() + 30.0, box_rect.top() + 13.0),
        Align2::LEFT_TOP,
        "ЗДОРОВЬЕ",
        FontId::proportional(10.0),
        TEXT_MUTED,
    );
    painter.text(
        Pos2::new(box_rect.right() - 10.0, box_rect.top() + 20.0),
        Align2::RIGHT_CENTER,
        format!("{:.0}", hp.round()),
        FontId::proportional(22.0),
        hp_color,
    );

    // Progress bar along bottom of vitality panel
    let bar_bg = Rect::from_min_max(
        Pos2::new(box_rect.left() + 10.0, box_rect.bottom() - 13.0),
        Pos2::new(box_rect.right() - 10.0, box_rect.bottom() - 8.0),
    );
    painter.rect_filled(
        bar_bg,
        2.0,
        Color32::from_rgba_unmultiplied(45, 52, 62, 200),
    );
    let frac = (hp / 100.0).clamp(0.0, 1.0);
    let bar_fg = Rect::from_min_max(
        bar_bg.min,
        Pos2::new(bar_bg.left() + bar_bg.width() * frac, bar_bg.bottom()),
    );
    painter.rect_filled(bar_fg, 2.5, hp_color);
    if bar_fg.width() > 4. {
        painter.hline(
            bar_fg.left() + 2.0..=bar_fg.right() - 2.,
            bar_fg.top() + 1.,
            Stroke::new(1., Color32::from_white_alpha(134)),
        );
    }

    // Status pills above vitality panel (noclip, crouch, held prop, soundscape)
    let mut pill_y = box_rect.top() - 8.0;
    if sim.inventory.suit || sim.inventory.armor > 0. {
        pill_y = draw_left_pill(
            painter,
            Pos2::new(box_rect.left(), pill_y),
            &format!("БРОНЯ   {:.0}", sim.inventory.armor),
            Color32::from_rgb(0x5e, 0xc1, 0xdb),
        );
    }
    if let Some(prop_idx) = sim.held_prop {
        let prop_name = scene
            .entities
            .get(prop_idx)
            .map(|e| e.name.as_str())
            .unwrap_or("Предмет");
        pill_y = draw_left_pill(
            painter,
            Pos2::new(box_rect.left(), pill_y),
            &format!("В руках: {prop_name}  •  ЛКМ — бросить"),
            VITAL,
        );
    }
    if sim.noclip {
        pill_y = draw_left_pill(
            painter,
            Pos2::new(box_rect.left(), pill_y),
            "РЕЖИМ ПОЛЁТА (NOCLIP)",
            Color32::from_rgb(0x5c, 0xc9, 0x6b),
        );
    } else if sim.crouching {
        pill_y = draw_left_pill(
            painter,
            Pos2::new(box_rect.left(), pill_y),
            "ПРИСЕД",
            TEXT_MUTED,
        );
    }
    if let Some(sc) = &sim.active_soundscape {
        let _ = draw_left_pill(
            painter,
            Pos2::new(box_rect.left(), pill_y),
            &format!("Звуковая зона: {sc}"),
            BORDER_HUD,
        );
    }
}

fn draw_left_pill(painter: &Painter, bottom_left: Pos2, text: &str, border: Color32) -> f32 {
    let galley = painter.layout_no_wrap(text.to_owned(), FontId::proportional(11.0), TEXT_PRIMARY);
    let size = galley.size() + egui::vec2(14.0, 7.0);
    let bg = Rect::from_min_size(Pos2::new(bottom_left.x, bottom_left.y - size.y), size);
    glass::badge(painter, bg, border);
    painter.galley(bg.min + egui::vec2(7.0, 3.5), galley, TEXT_PRIMARY);
    bg.top() - 5.0
}

pub fn draw_badge_centered(painter: &Painter, center: Pos2, text: &str, border: Color32) {
    let galley = painter.layout(
        text.to_owned(),
        FontId::proportional(12.0),
        TEXT_PRIMARY,
        (painter.clip_rect().width() - 44.).max(120.),
    );
    let size = galley.size() + egui::vec2(18.0, 10.0);
    let mut bg = Rect::from_center_size(center, size);
    let overflow = bg.bottom() - painter.clip_rect().bottom() + 6.;
    if overflow > 0. {
        bg = bg.translate(egui::vec2(0., -overflow));
    }
    glass::badge(painter, bg, border);
    painter.galley(bg.min + egui::vec2(9.0, 5.0), galley, TEXT_PRIMARY);
}

fn draw_beach_trials(p: &Painter, view: Rect, scene: &Scene, sim: &Simulation) {
    use xsource::sim::{BeachGame, units::to_hammer};
    let Some(c) = sim.coast.as_ref() else {
        return;
    };
    let t = &c.trials;
    let yellow = Color32::from_rgb(255, 215, 132);
    let ok = Color32::from_rgb(146, 245, 206);
    let (label, value, hint, action, success) = match t.mode {
        BeachGame::Free => return,
        BeachGame::Aim => {
            let title = if t.in_flight() {
                "В полёте"
            } else {
                match t.landed {
                    Some(true) => "Попадание!",
                    Some(false) => "Мимо",
                    None => "В цель",
                }
            };
            (
                title,
                format!("{} из {}     Серия  {}", t.hits, t.attempts, t.streak),
                if c.hand.grip.is_none() {
                    "E  взять гальку     Q  бросить"
                } else {
                    "Цельтесь чуть выше кольца     Q  бросить"
                },
                "F3  выбрать камень",
                t.landed == Some(true),
            )
        }
        BeachGame::Distance => (
            if t.landed == Some(true) {
                "Новый рекорд!"
            } else {
                "Дальность"
            },
            format!("{:.2} м     Рекорд  {:.2} м", t.metres, t.best_m),
            "E  взять    Q  бросить до первого касания",
            "F3  сбросить рекорд",
            t.landed == Some(true),
        ),
        BeachGame::Mound => (
            if t.height_m >= 0.12 {
                "Выше 12 см!"
            } else {
                "Насыпь до 12 см"
            },
            format!(
                "{:.1} см     Рекорд  {:.1} см",
                t.height_m * 100.,
                t.best_height_m * 100.
            ),
            "B  взять песок    ПКМ  сыпать на метку",
            "F3  выбрать место",
            t.height_m >= 0.12,
        ),
    };
    let tint = if success { ok } else { yellow };
    let width = (view.width() - 28.).clamp(218., 307.);
    let origin = view.left_top() + egui::vec2(16., 16.);
    let r = Rect::from_min_size(origin, egui::vec2(width, 99.));
    p.rect_filled(r, 13., Color32::from_rgba_unmultiplied(15, 23, 29, 203));
    let line = |x: f32, y: f32, s: &str, size: f32, color: Color32| {
        p.text(
            origin + egui::vec2(x, y),
            Align2::LEFT_CENTER,
            s,
            FontId::proportional(size),
            color,
        );
    };
    line(15., 18., label, 16., tint);
    line(15., 41., &value, 15., Color32::WHITE);
    let size = (width / 22.6).min(13.);
    line(15., 64., hint, size, Color32::from_rgb(230, 235, 240));
    line(
        15.,
        83.,
        &format!("F2  сменить режим      {action}"),
        size,
        Color32::from_rgb(182, 197, 208),
    );
    if let Some(mark) = t.mark_m {
        let camera = sim.render_camera(scene.camera.fov);
        let clip = camera.matrix(view.aspect_ratio()) * to_hammer(mark).extend(1.);
        let xy = egui::vec2(clip.x * view.width(), -clip.y * view.height())
            * (0.5 / clip.w.abs().max(0.001));
        let margin = egui::vec2(
            (view.width() * 0.5 - 28.).max(1.),
            (view.height() * 0.5 - 28.).max(1.),
        );
        let factor = (xy.x.abs() / margin.x).max(xy.y.abs() / margin.y);
        let edge = clip.w <= 0. || factor > 1.;
        let vector = if clip.w <= 0. {
            egui::vec2(if xy.x >= 0. { margin.x } else { -margin.x }, 0.)
        } else {
            xy / factor.max(1.)
        };
        let at = view.center() + vector;
        let outer = Stroke::new(4.1, Color32::from_black_alpha(138));
        let inner = Stroke::new(1.66, tint);
        if edge {
            let d = vector.normalized();
            for s in [outer, inner] {
                for side in [-1., 1.] {
                    p.line_segment([at - d * 7. + d.rot90() * side * 6., at + d * 3.], s);
                }
            }
        } else {
            for s in [outer, inner] {
                p.circle_stroke(at, 15., s);
                for axis in [egui::Vec2::X, egui::Vec2::Y] {
                    for side in [-1., 1.] {
                        p.line_segment([at + axis * side * 12., at + axis * side * 18.], s);
                    }
                }
            }
        }
    }
}

// Centered on the skin attachment. The light is evaluated separately in HDR.
fn gun_effects(p: &Painter, view: Rect, sim: &Simulation, fov: f32) {
    let cam = sim.render_camera(fov);
    let vp = cam.matrix(view.width() / view.height());
    let screen = |point: xsource::Vec3| {
        let q = vp * point.extend(1.);
        if q.w <= 0.8 || !q.is_finite() {
            return None;
        }
        let xy = egui::vec2(q.x * view.width(), -q.y * view.height()) * (0.5 / q.w);
        Some(view.center() + xy)
    };
    let tint =
        |r, g, b, a: f32| Color32::from_rgba_unmultiplied(r, g, b, (a.clamp(0., 1.) * 255.) as u8);
    if let Some((pos, born)) = sim.combat.blast
        && let Some(at) = screen(pos)
    {
        let t = ((sim.time - born) / 0.72).clamp(0., 1.);
        let size = (view.height() * 48. / cam.pos.distance(pos).max(10.)).min(view.height() * 0.43);
        for n in 0..32 {
            let v = egui::Vec2::angled(n as f32 * 2.39);
            let d = at + v * (0.2 + t.sqrt()) * size * (0.3 + (n % 7) as f32 * 0.1)
                - egui::vec2(0., t * size * 0.88);
            p.circle_filled(
                d,
                (0.14 + t * 0.28) * size,
                tint(63, 57, 51, (1. - t) * 0.27),
            );
            if t < 0.24 {
                p.circle_filled(d, 0.24 * size, tint(255, 154, 61, 0.54 - t * 2.25));
            }
            let spark = d + v * t * size * 2.;
            p.line_segment(
                [spark, spark + v * size * 0.08],
                Stroke::new(1., tint(255, 202, 122, 1. - t * 1.65)),
            );
        }
    }
    for flash in &sim.combat.flashes {
        let local = flash.source.is_none() && !sim.third_person;
        let age = flash.age;
        let seed = (flash.seed % 101) as f32 * 1.713;
        if flash.impact
            && age < 0.18
            && let Some(point) = screen(flash.end)
        {
            let fade = 1. - age / 0.18;
            let scale =
                (view.height() * 0.35 / cam.pos.distance(flash.end).max(5.)).clamp(0.18, 1.8);
            for j in 0..7 {
                let v = egui::Vec2::angled(seed + j as f32 * 2.4);
                let d = point + v * scale * (2. + age * (55. + j as f32 * 15.))
                    - egui::vec2(0., age * 38.);
                p.circle_filled(
                    d,
                    scale * (1.5 + age * 35.),
                    tint(181, 156, 127, 0.34 * fade),
                );
            }
        }
        let pos = if local {
            sim.muzzle(&cam).unwrap_or(flash.origin)
        } else {
            flash.origin
        };
        let Some(at) = screen(pos) else { continue };
        if !view.expand(64.).contains(at) {
            continue;
        }
        let scale = view.height() / 720.
            * if local {
                1.
            } else {
                (55. / pos.distance(cam.pos)).clamp(0.10, 0.64)
            };
        let axis = (view.center() - at).normalized();
        let k = (1. - age / 0.062).max(0.);
        if k > 0. {
            // Radially interpolated flame core, split by the vents of the muzzle.
            let mut mesh = egui::Mesh::default();
            let c = at + axis * (8. * scale * k);
            mesh.colored_vertex(c, tint(255, 255, 242, k.sqrt()));
            const N: u32 = 54;
            for ring in 0..3 {
                for i in 0..N {
                    let a = std::f32::consts::TAU * i as f32 / N as f32;
                    let ray = egui::Vec2::angled(a);
                    let noise = 0.76 + 0.13 * (17. * a + seed).sin() + 0.11 * (9. * a - seed).cos();
                    let lobe = (3. * a + seed).cos().max(0.).powi(8);
                    let extent = (18. + lobe * 36. + ray.dot(axis).max(0.).powi(10) * 51.) * noise;
                    let (r, col) = match ring {
                        0 => (extent * 0.24, tint(255, 246, 191, k)),
                        1 => (extent * 0.68, tint(255, 164, 50, k * 0.69)),
                        _ => (extent * 1.28, tint(243, 69, 9, 0.)),
                    };
                    mesh.colored_vertex(c + ray * r * scale * (0.58 + 0.42 * k), col);
                    let b = 1 + ring * N + i;
                    let next = 1 + ring * N + (i + 1) % N;
                    if ring == 0 {
                        mesh.add_triangle(0, b, next);
                    } else {
                        mesh.add_triangle(b - N, b, next);
                        mesh.add_triangle(b - N, next, next - N);
                    }
                }
            }
            for i in 1..=12 {
                p.circle_filled(c, scale * (i as f32 * 5.4), tint(255, 147, 44, 0.042 * k));
            }
            p.add(egui::Shape::mesh(mesh));
            if let Some(end) = screen(flash.end) {
                let v = end - at;
                if v.length() < view.width() {
                    p.line_segment(
                        [at + v * 0.38, at + v * 0.88],
                        Stroke::new(0.87, tint(255, 216, 143, 0.46 * k)),
                    );
                }
            }
        }
        let life = age / 0.44;
        for i in 0..8 {
            let a = i as f32 * 2.39 + seed;
            let v = egui::Vec2::angled(a);
            let d = at
                + (axis * (12. + life * 33.) + v * (6. + life * 18.)
                    - egui::vec2(life * -17., life * 65.))
                    * scale;
            p.circle_filled(
                d,
                (4. + 20. * life) * scale,
                tint(185, 188, 183, 0.049 * (1. - life)),
            );
            if age < 0.12 {
                let spark = at + v * (13. + age * (284. + i as f32 * 36.)) * scale;
                p.line_segment(
                    [spark, spark + v * 7. * scale],
                    Stroke::new(1., tint(255, 188, 79, 0.92 - age * 7.5)),
                );
            }
        }
    }
}
