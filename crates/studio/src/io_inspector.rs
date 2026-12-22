//! Visual Entity I/O Inspector, Source output serializer/parser and 3D viewport link extraction.
use crate::{commands::SceneSnapshot, editor::StudioApp, theme};
use eframe::egui::{self, Color32, RichText, Stroke, Ui};
use std::collections::HashSet;
use xsource::{
    Entity, Scene,
    io::{
        IoOutput, TargetResolution, collect_entity_outputs, entity_targetname, parse_output_value,
        resolve_targets,
    },
};

pub const COMMON_EVENTS: &[&str] = &[
    "OnPressed",
    "OnStartTouch",
    "OnEndTouch",
    "OnTrigger",
    "OnMapSpawn",
    "OnOpen",
    "OnFullyOpen",
    "OnClose",
    "OnFullyClosed",
    "OnBreak",
    "OnTimer",
    "OnTrue",
    "OnFalse",
    "OnCase01",
    "OnCase02",
    "OnHitMax",
    "OnHitMin",
    "OnCompletion",
    "OnPlayerUse",
    "OnPass",
    "OutValue",
];

pub const COMMON_INPUTS: &[&str] = &[
    "Trigger",
    "Open",
    "Close",
    "Toggle",
    "Lock",
    "Unlock",
    "Enable",
    "Disable",
    "Start",
    "Stop",
    "Kill",
    "PlaySound",
    "StopSound",
    "Fade",
    "StartShake",
    "Display",
    "SetAnimation",
    "BeginSequence",
    "StartForward",
    "SetSpeed",
    "Add",
    "Subtract",
    "SetValue",
    "TurnOn",
    "TurnOff",
    "Break",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IncomingLink {
    pub source: usize,
    pub source_name: String,
    pub summary: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkKind {
    IoOutgoing,
    IoIncoming,
    TargetRef,
    Parent,
    PathChain,
}

#[derive(Clone, Debug)]
pub struct ViewportLink {
    pub from: usize,
    pub to: usize,
    pub label: String,
    pub kind: LinkKind,
}

/// Formats an `IoOutput` back into standard Source KeyValue string (`target,input,param,delay,times`).
/// Uses `\x1b` separator only if one of the text fields contains a comma.
pub fn format_output_value(out: &IoOutput) -> String {
    let sep = if out.target.contains(',') || out.input.contains(',') || out.param.contains(',') {
        '\u{1b}'
    } else {
        ','
    };
    let delay = if (out.delay - out.delay.round()).abs() < 1e-4 {
        format!("{}", out.delay.round() as i64)
    } else {
        format!("{:.2}", out.delay)
    };
    format!(
        "{}{sep}{}{sep}{}{sep}{delay}{sep}{}",
        out.target.trim(),
        out.input.trim(),
        out.param.trim(),
        out.times_left
    )
}

/// Returns all Source I/O outputs on `entity` together with their index in `entity.properties`.
pub fn parse_entity_outputs_indexed(entity: &Entity) -> Vec<(usize, IoOutput)> {
    let mut out = Vec::new();
    for (idx, (k, v)) in entity.properties.iter().enumerate() {
        let lower = k.to_ascii_lowercase();
        let is_output = lower.starts_with("on") || lower == "outvalue";
        if !is_output || (!v.contains('\u{1b}') && !v.contains(',')) {
            continue;
        }
        if let Some(parsed) = parse_output_value(k, v) {
            out.push((idx, parsed));
        }
    }
    out
}

/// Suggests a sensible default Event/Input pair for a new output based on entity classname.
pub fn default_output_for_entity(entity: &Entity) -> IoOutput {
    let cls = entity
        .property("classname")
        .unwrap_or("")
        .to_ascii_lowercase();
    let (event, input) = match cls.as_str() {
        "func_button" | "func_rot_button" => ("OnPressed", "Toggle"),
        "trigger_once" | "trigger_multiple" | "trigger_teleport" | "trigger_push" => {
            ("OnStartTouch", "Trigger")
        }
        "logic_auto" => ("OnMapSpawn", "Trigger"),
        "logic_relay" => ("OnTrigger", "Trigger"),
        "logic_timer" => ("OnTimer", "Trigger"),
        "logic_branch" => ("OnTrue", "Trigger"),
        "logic_case" => ("OnCase01", "Trigger"),
        "math_counter" => ("OnHitMax", "Trigger"),
        "func_door" | "func_door_rotating" => ("OnFullyOpen", "Trigger"),
        "func_breakable" => ("OnBreak", "Trigger"),
        "path_track" => ("OnPass", "Trigger"),
        "logic_choreographed_scene" => ("OnCompletion", "Trigger"),
        _ => ("OnTrigger", "Trigger"),
    };
    IoOutput {
        event: event.to_owned(),
        target: "!self".to_owned(),
        input: input.to_owned(),
        param: String::new(),
        delay: 0.0,
        times_left: -1,
    }
}

/// Reverse lookup: finds every entity in `scene` that targets `target_idx` via I/O or key references.
pub fn collect_incoming_links(scene: &Scene, target_idx: usize) -> Vec<IncomingLink> {
    let mut incoming = Vec::new();
    if target_idx >= scene.entities.len() {
        return incoming;
    }

    for (src_idx, src) in scene.entities.iter().enumerate() {
        if src_idx == target_idx {
            continue;
        }
        for out in collect_entity_outputs(src) {
            if let TargetResolution::Entities(hits) =
                resolve_targets(scene, &out.target, Some(src_idx), None)
                && hits.contains(&target_idx)
            {
                let delay_suffix = if out.delay > 1e-3 {
                    format!(" ({:.2}с)", out.delay)
                } else {
                    String::new()
                };
                incoming.push(IncomingLink {
                    source: src_idx,
                    source_name: src.name.clone(),
                    summary: format!("{} -> {}{delay_suffix}", out.event, out.input),
                });
            }
        }
        for key in ["target", "parentname", "m_iszEntity", "altpath"] {
            if let Some(val) = src.property(key)
                && !val.trim().is_empty()
                && let TargetResolution::Entities(hits) =
                    resolve_targets(scene, val, Some(src_idx), None)
                && hits.contains(&target_idx)
            {
                incoming.push(IncomingLink {
                    source: src_idx,
                    source_name: src.name.clone(),
                    summary: format!("{key} = {val}"),
                });
            }
        }
    }
    incoming
}

/// Collects 3D viewport arrows for selected entities: I/O outputs, incoming I/O, target/parent refs and path_track chains.
pub fn collect_viewport_links(scene: &Scene, selected: &[usize]) -> Vec<ViewportLink> {
    let mut links = Vec::new();
    let mut seen: HashSet<(usize, usize, u8)> = HashSet::new();

    for &sel in selected {
        let Some(e) = scene.entities.get(sel) else {
            continue;
        };

        // 1. Outgoing Entity I/O
        for out in collect_entity_outputs(e) {
            if let TargetResolution::Entities(hits) =
                resolve_targets(scene, &out.target, Some(sel), None)
            {
                for dst in hits {
                    if dst != sel && seen.insert((sel, dst, 0)) {
                        links.push(ViewportLink {
                            from: sel,
                            to: dst,
                            label: format!("{} -> {}", out.event, out.input),
                            kind: LinkKind::IoOutgoing,
                        });
                    }
                }
            }
        }

        // 2. Incoming Entity I/O
        for inc in collect_incoming_links(scene, sel) {
            if inc.source != sel && seen.insert((inc.source, sel, 1)) {
                links.push(ViewportLink {
                    from: inc.source,
                    to: sel,
                    label: inc.summary,
                    kind: LinkKind::IoIncoming,
                });
            }
        }

        // 3. parentname & target / m_iszEntity
        if let Some(parent_name) = e.property("parentname")
            && !parent_name.trim().is_empty()
            && let TargetResolution::Entities(hits) =
                resolve_targets(scene, parent_name, Some(sel), None)
        {
            for p in hits {
                if p != sel && seen.insert((sel, p, 2)) {
                    links.push(ViewportLink {
                        from: sel,
                        to: p,
                        label: "родитель".into(),
                        kind: LinkKind::Parent,
                    });
                }
            }
        }
        for key in ["target", "m_iszEntity", "altpath"] {
            if let Some(val) = e.property(key)
                && !val.trim().is_empty()
                && let TargetResolution::Entities(hits) =
                    resolve_targets(scene, val, Some(sel), None)
            {
                for dst in hits {
                    if dst != sel && seen.insert((sel, dst, 3)) {
                        links.push(ViewportLink {
                            from: sel,
                            to: dst,
                            label: key.to_owned(),
                            kind: LinkKind::TargetRef,
                        });
                    }
                }
            }
        }

        // 4. Trace full path_track / path_corner chain if this entity participates in one
        let cls = e.property("classname").unwrap_or("").to_ascii_lowercase();
        if matches!(
            cls.as_str(),
            "path_track" | "path_corner" | "func_tracktrain"
        ) {
            let mut cur = sel;
            let mut visited = HashSet::new();
            visited.insert(cur);
            for _ in 0..64 {
                let Some(next_name) = scene.entities[cur].property("target") else {
                    break;
                };
                if next_name.trim().is_empty() {
                    break;
                }
                let TargetResolution::Entities(hits) =
                    resolve_targets(scene, next_name, Some(cur), None)
                else {
                    break;
                };
                let Some(&next_idx) = hits.first() else {
                    break;
                };
                if seen.insert((cur, next_idx, 4)) {
                    links.push(ViewportLink {
                        from: cur,
                        to: next_idx,
                        label: "путь".into(),
                        kind: LinkKind::PathChain,
                    });
                }
                if !visited.insert(next_idx) {
                    break;
                }
                cur = next_idx;
            }
        }
    }

    links
}

/// Renders the visual Entity I/O tab inside the right Inspector panel.
pub fn io_inspector_ui(app: &mut StudioApp, ui: &mut Ui) {
    let Some(idx) = app.selected.filter(|&i| i < app.scene.entities.len()) else {
        ui.label(RichText::new("Объект не выбран").color(theme::TEXT_MUTED));
        ui.label(
            RichText::new(
                "Выберите сущность, чтобы настроить исходящие и просмотреть входящие связи Source Entity I/O.",
            )
            .small()
            .color(theme::TEXT_MUTED),
        );
        return;
    };

    let cls = app.scene.entities[idx]
        .property("classname")
        .unwrap_or("—")
        .to_owned();
    let cur_tn = app.scene.entities[idx]
        .property("targetname")
        .unwrap_or("")
        .to_owned();

    ui.horizontal(|ui| {
        ui.strong(&app.scene.entities[idx].name);
        ui.label(
            RichText::new(format!("[{cls}]"))
                .small()
                .monospace()
                .color(theme::ACCENT),
        );
    });

    // Editable targetname synced to KeyValues
    let mut edit_tn = cur_tn.clone();
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("targetname:")
                .small()
                .color(theme::TEXT_MUTED),
        );
        let resp = ui.add_enabled(
            !app.playing,
            egui::TextEdit::singleline(&mut edit_tn)
                .hint_text("имя цели…")
                .desired_width(145.0),
        );
        if resp.changed() && !app.playing {
            let snap = app.capture_snapshot();
            let props = &mut app.scene.entities[idx].properties;
            if let Some((_, v)) = props
                .iter_mut()
                .find(|(k, _)| k.eq_ignore_ascii_case("targetname"))
            {
                *v = edit_tn;
            } else if !edit_tn.trim().is_empty() {
                props.push(("targetname".into(), edit_tn));
            }
            app.history.push("Изменение targetname", snap);
        }
    });

    ui.separator();

    // Collect known targetnames for target combo suggestions
    let mut scene_targets: Vec<String> = app
        .scene
        .entities
        .iter()
        .filter_map(|e| e.property("targetname").filter(|s| !s.is_empty()))
        .map(str::to_owned)
        .collect();
    scene_targets.sort();
    scene_targets.dedup();

    // ---- Outgoing Outputs ----
    let outputs = parse_entity_outputs_indexed(&app.scene.entities[idx]);
    ui.horizontal(|ui| {
        ui.strong(format!("Исходящие выходы ({})", outputs.len()));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add_enabled(!app.playing, egui::Button::new("+ Добавить выход").small())
                .clicked()
            {
                let snap = app.capture_snapshot();
                let new_out = default_output_for_entity(&app.scene.entities[idx]);
                let raw = format_output_value(&new_out);
                app.scene.entities[idx]
                    .properties
                    .push((new_out.event, raw));
                app.history.push("Добавление I/O выхода", snap);
            }
        });
    });

    let mut jump_to: Option<usize> = None;
    let mut delete_prop_idx: Option<usize> = None;
    let mut updated_entry: Option<(usize, IoOutput, SceneSnapshot)> = None;

    if outputs.is_empty() {
        ui.label(
            RichText::new("Нет настроенных выходов (On* / OutValue).")
                .small()
                .color(theme::TEXT_MUTED),
        );
    }

    for (card_i, (prop_idx, mut out)) in outputs.into_iter().enumerate() {
        let before_edit = out.clone();
        let snap = app.capture_snapshot();

        // Resolve target entity for quick jump button & visual status
        let resolved_targets = match resolve_targets(&app.scene, &out.target, Some(idx), None) {
            TargetResolution::Entities(v) => v,
            TargetResolution::Player => Vec::new(),
        };
        let target_is_special = out.target.starts_with('!');
        let target_valid = target_is_special || !resolved_targets.is_empty();

        egui::Frame::NONE
            .fill(theme::BG_ELEVATED)
            .stroke(Stroke::new(
                1.0,
                if target_valid {
                    theme::BORDER
                } else {
                    theme::STOP_RED.linear_multiply(0.7)
                },
            ))
            .corner_radius(12.0)
            .inner_margin(egui::Margin::same(6))
            .show(ui, |ui| {
                ui.add_enabled_ui(!app.playing, |ui| {
                    // Row 1: Event + quick combo + delete
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Событие:").small().color(theme::TEXT_MUTED));
                        ui.add(
                            egui::TextEdit::singleline(&mut out.event)
                                .desired_width(110.0)
                                .id_salt(("io_ev", idx, prop_idx, card_i)),
                        );
                        egui::ComboBox::from_id_salt(("io_ev_pick", idx, prop_idx, card_i))
                            .selected_text("...")
                            .width(34.0)
                            .show_ui(ui, |ui| {
                                for &ev in COMMON_EVENTS {
                                    if ui.selectable_label(out.event == ev, ev).clicked() {
                                        out.event = ev.to_owned();
                                    }
                                }
                            });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .small_button("Удалить")
                                .on_hover_text("Удалить выход")
                                .clicked()
                            {
                                delete_prop_idx = Some(prop_idx);
                            }
                        });
                    });

                    // Row 2: Target + combo + jump button
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Цель:").small().color(theme::TEXT_MUTED));
                        ui.add(
                            egui::TextEdit::singleline(&mut out.target)
                                .desired_width(110.0)
                                .id_salt(("io_tgt", idx, prop_idx, card_i)),
                        );
                        egui::ComboBox::from_id_salt(("io_tgt_pick", idx, prop_idx, card_i))
                            .selected_text("...")
                            .width(34.0)
                            .show_ui(ui, |ui| {
                                for special in ["!player", "!self", "!activator"] {
                                    if ui
                                        .selectable_label(out.target == special, special)
                                        .clicked()
                                    {
                                        out.target = special.to_owned();
                                    }
                                }
                                if !scene_targets.is_empty() {
                                    ui.separator();
                                    for tn in &scene_targets {
                                        if ui.selectable_label(&out.target == tn, tn).clicked() {
                                            out.target = tn.clone();
                                        }
                                    }
                                }
                            });
                        if let Some(&first_hit) = resolved_targets.first() {
                            if ui
                                .small_button("Перейти")
                                .on_hover_text(format!(
                                    "Выбрать цель: {} ({} совп.)",
                                    app.scene.entities[first_hit].name,
                                    resolved_targets.len()
                                ))
                                .clicked()
                            {
                                jump_to = Some(first_hit);
                            }
                        } else if !target_is_special {
                            ui.label(RichText::new("не найдена").small().color(theme::STOP_RED));
                        }
                    });

                    // Row 3: Input + combo
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Команда:").small().color(theme::TEXT_MUTED));
                        ui.add(
                            egui::TextEdit::singleline(&mut out.input)
                                .desired_width(115.0)
                                .id_salt(("io_in", idx, prop_idx, card_i)),
                        );
                        egui::ComboBox::from_id_salt(("io_in_pick", idx, prop_idx, card_i))
                            .selected_text("...")
                            .width(34.0)
                            .show_ui(ui, |ui| {
                                for &inp in COMMON_INPUTS {
                                    if ui.selectable_label(out.input == inp, inp).clicked() {
                                        out.input = inp.to_owned();
                                    }
                                }
                            });
                    });

                    // Row 4: Param, Delay, Refire count
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Парам:").small().color(theme::TEXT_MUTED));
                        ui.add(
                            egui::TextEdit::singleline(&mut out.param)
                                .hint_text("—")
                                .desired_width(72.0)
                                .id_salt(("io_prm", idx, prop_idx, card_i)),
                        );
                        ui.add(
                            egui::DragValue::new(&mut out.delay)
                                .speed(0.05)
                                .range(0.0..=3600.0)
                                .suffix(" с"),
                        )
                        .on_hover_text("Задержка (секунды)");
                        ui.add(
                            egui::DragValue::new(&mut out.times_left)
                                .speed(0.2)
                                .range(-1..=999)
                                .prefix("x"),
                        )
                        .on_hover_text("Количество срабатываний (-1 = бесконечно)");
                    });
                });
            });

        if out != before_edit && !app.playing {
            updated_entry = Some((prop_idx, out, snap));
        }
        ui.add_space(3.0);
    }

    if let Some(pi) = delete_prop_idx
        && !app.playing
    {
        let snap = app.capture_snapshot();
        if pi < app.scene.entities[idx].properties.len() {
            app.scene.entities[idx].properties.remove(pi);
            app.history.push("Удаление I/O выхода", snap);
        }
    } else if let Some((pi, new_out, snap)) = updated_entry
        && pi < app.scene.entities[idx].properties.len()
    {
        app.scene.entities[idx].properties[pi] =
            (new_out.event.clone(), format_output_value(&new_out));
        app.history.push("Правка I/O выхода", snap);
    }

    ui.separator();

    // ---- Incoming Links ----
    let incoming = collect_incoming_links(&app.scene, idx);
    let tn_display = entity_targetname(&app.scene.entities[idx]).to_owned();
    ui.strong(format!(
        "Входящие связи ({}) для «{tn_display}»",
        incoming.len()
    ));
    if incoming.is_empty() {
        ui.label(
            RichText::new("Другие сущности не ссылаются на этот объект.")
                .small()
                .color(theme::TEXT_MUTED),
        );
    } else {
        for link in incoming {
            egui::Frame::NONE
                .fill(theme::BG_INPUT)
                .stroke(Stroke::new(1.0, theme::BORDER))
                .corner_radius(10.0)
                .inner_margin(egui::Margin::symmetric(6, 4))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            ui.label(
                                RichText::new(&link.source_name)
                                    .strong()
                                    .color(Color32::from_rgb(0x6c, 0xc8, 0x82)),
                            );
                            ui.label(
                                RichText::new(&link.summary)
                                    .small()
                                    .monospace()
                                    .color(theme::TEXT_MUTED),
                            );
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("Перейти").clicked() {
                                jump_to = Some(link.source);
                            }
                        });
                    });
                });
        }
    }

    if let Some(target) = jump_to {
        app.select_single(Some(target));
        app.focus_selected();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xsource::{Kind, Vec3};

    #[test]
    fn output_format_roundtrips_with_engine_parser() {
        let orig = IoOutput {
            event: "OnPressed".into(),
            target: "main_door".into(),
            input: "Open".into(),
            param: "1".into(),
            delay: 0.75,
            times_left: -1,
        };
        let encoded = format_output_value(&orig);
        let parsed = parse_output_value(&orig.event, &encoded).expect("should parse");
        assert_eq!(parsed, orig);

        let with_comma = IoOutput {
            event: "OnTrigger".into(),
            target: "hud_msg".into(),
            input: "SetText".into(),
            param: "Привет, Сити 17".into(),
            delay: 1.5,
            times_left: 1,
        };
        let encoded2 = format_output_value(&with_comma);
        assert!(encoded2.contains('\u{1b}'));
        let parsed2 = parse_output_value(&with_comma.event, &encoded2).expect("should parse esc");
        assert_eq!(parsed2, with_comma);
    }

    #[test]
    fn incoming_and_viewport_links_resolve_correctly() {
        let mut scene = Scene::empty_level();
        let mut btn = Entity::new("Кнопка 1", Kind::Brush, Vec3::new(0.0, 0.0, 32.0));
        btn.properties
            .push(("classname".into(), "func_button".into()));
        btn.properties.push(("targetname".into(), "btn_1".into()));
        btn.properties
            .push(("OnPressed".into(), "door_1,Open,,0.5,-1".into()));

        let mut door = Entity::new("Дверь 1", Kind::Door, Vec3::new(128.0, 0.0, 64.0));
        door.properties
            .push(("classname".into(), "func_door".into()));
        door.properties.push(("targetname".into(), "door_1".into()));

        scene.entities.push(btn);
        let btn_idx = scene.entities.len() - 1;
        scene.entities.push(door);
        let door_idx = scene.entities.len() - 1;

        let incoming = collect_incoming_links(&scene, door_idx);
        assert_eq!(incoming.len(), 1);
        assert_eq!(incoming[0].source, btn_idx);
        assert!(incoming[0].summary.contains("OnPressed -> Open"));

        let vp_links = collect_viewport_links(&scene, &[btn_idx]);
        assert!(
            vp_links
                .iter()
                .any(|l| l.from == btn_idx && l.to == door_idx && l.kind == LinkKind::IoOutgoing)
        );
    }
}
