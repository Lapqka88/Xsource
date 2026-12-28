//! Standalone runtime overlays. The console only dispatches typed Player actions.
use super::{PlayerApp, actors, pause};
use eframe::egui::{self, Align2, Color32, FontId, Key, Rect, Stroke, pos2, vec2};
use std::{collections::BTreeMap, sync::Arc};
use xsource::audio::{AudioClip, AudioMixer};
pub(super) const AMBER: Color32 = Color32::from_rgb(255, 194, 86);

#[derive(Default)]
pub(super) struct PlayerUi {
    pub console: bool,
    was_playing: bool,
    input: String,
    output: Vec<String>,
    history: Vec<String>,
    index: usize,
    clips: BTreeMap<String, Arc<AudioClip>>,
    mixer: AudioMixer,
    pub hover: Option<usize>,
    pub hide_hud: bool,
    pub menu_index: usize,
}

const COMMANDS: &[&str] = &[
    "help",
    "clear",
    "status",
    "getpos",
    "maps",
    "map",
    "fov",
    "volume",
    "sensitivity",
    "cl_bob",
    "cl_showfps",
    "hud_draw",
    "optic",
    "save",
    "load",
    "restart",
    "resume",
    "spawnmenu",
    "options",
    "disconnect",
    "quit",
];

pub fn scope(p: &egui::Painter, r: Rect, zoom: f32) {
    let c = r.center();
    let radius = r.width().min(r.height()) * 0.452;
    let mut ring = egui::Mesh::default();
    for i in 0..=160u32 {
        let d = egui::Vec2::angled(i as f32 * std::f32::consts::TAU / 160.);
        for (distance, alpha) in [
            (radius * 0.81, 0),
            (radius * 0.97, 97),
            (radius, 255),
            (r.size().length(), 255),
        ] {
            ring.colored_vertex(c + d * distance, Color32::from_black_alpha(alpha));
        }
        if i > 0 {
            for j in 0..3 {
                let v = 4 * (i - 1) + j;
                ring.add_triangle(v, v + 1, v + 4);
                ring.add_triangle(v + 4, v + 1, v + 5);
            }
        }
    }
    p.add(ring);
    p.circle_stroke(c, radius + 1., Stroke::new(1.7, Color32::from_gray(51)));
    for axis in [vec2(1., 0.), vec2(-1., 0.), vec2(0., 1.), vec2(0., -1.)] {
        let side = vec2(axis.y, -axis.x);
        for (from, to, width) in [(0.014, 0.54, 1.35), (0.54, 0.96, 4.)] {
            p.line_segment(
                [c + axis * radius * from, c + axis * radius * to],
                Stroke::new(width, Color32::BLACK),
            );
        }
        for n in 1..10 {
            let center = c + axis * radius * 0.052 * n as f32;
            let tick = side * radius * if n % 2 == 0 { 0.022 } else { 0.009 };
            p.line_segment(
                [center - tick, center + tick],
                Stroke::new(1.3, Color32::BLACK),
            );
        }
    }
    p.circle_filled(c, 2.2, Color32::from_rgb(247, 63, 27));
    p.text(
        c + vec2(0., radius + 13.),
        Align2::CENTER_TOP,
        format!("{zoom:.1}×    O"),
        FontId::monospace(13.),
        AMBER,
    );
}

pub fn field_hud(p: &egui::Painter, r: Rect, sim: &xsource::sim::Simulation) {
    let k = (r.height() / 810.).min(r.width() / 1050.).clamp(0.68, 1.55);
    let tile = |x: f32, w: f32, label: &str, value: String, alert: bool| {
        let at = pos2(x, r.bottom() - k * 91.);
        let tint = if alert {
            Color32::from_rgb(255, 108, 66)
        } else {
            AMBER
        };
        p.rect_filled(
            Rect::from_min_size(at, vec2(w, 63.) * k),
            4.,
            Color32::from_rgba_unmultiplied(13, 14, 11, 180),
        );
        p.text(
            at + vec2(12., 10.) * k,
            Align2::LEFT_TOP,
            label,
            FontId::proportional(12. * k),
            tint,
        );
        p.text(
            at + vec2(w - 11., 33.) * k,
            Align2::RIGHT_CENTER,
            value,
            FontId::monospace(30. * k),
            tint,
        );
    };
    let start = r.left() + 30. * k;
    tile(
        start,
        139.,
        "ОЗ",
        format!("{:.0}", sim.health.max(0.)),
        sim.health < 25.,
    );
    if sim.inventory.armor > 0. && r.width() > 640. {
        tile(
            start + 148. * k,
            150.,
            "БРОНЯ",
            format!("{:.0}", sim.inventory.armor),
            false,
        );
    }
    if let Some(w) = sim.inventory.active().filter(|w| w.capacity > 0) {
        let x = r.right() - 273. * k;
        tile(
            x,
            243.,
            if sim.inventory.reloading() {
                "СМЕНА"
            } else {
                "БОЕЗАПАС"
            },
            format!("{}  {:03}", w.clip, sim.inventory.reserve()),
            w.clip == 0,
        );
        p.line_segment(
            [
                pos2(x + 154. * k, r.bottom() - 79. * k),
                pos2(x + 154. * k, r.bottom() - 40. * k),
            ],
            Stroke::new(k, AMBER),
        );
    }
    let zoom = sim
        .optic_zoom()
        .map_or("Механика".into(), |v| format!("Оптика {v:.1}×"));
    let l = match sim.trial.as_ref().map(|t| t.kind.as_str()) {
        Some("pda") => {
            let pos = xsource::sim::units::to_meters(sim.player_pos);
            format!("КПК   X {:.1}    Y {:.1}    Z {:.1} м", pos.x, pos.y, pos.z)
        }
        Some("heal") => "ЛКМ    Лечение".into(),
        Some("use") => "ЛКМ    Показать применение".into(),
        _ if sim.can_aim() => format!("O    {zoom}"),
        _ => String::new(),
    };
    if r.width() > 800. && !l.is_empty() {
        p.text(
            r.right_bottom() - vec2(33., 103.) * k,
            Align2::RIGHT_BOTTOM,
            l,
            FontId::monospace(13. * k),
            AMBER,
        );
    }
}

impl PlayerUi {
    pub fn new(roster: Option<&actors::Roster>, console: bool) -> Self {
        let mut state = Self {
            console,
            ..Default::default()
        };
        state
            .output
            .push("Xsource Player    /    help выводит список команд".into());
        let mut local = 0;
        for (i, name) in ["buttonrollover", "buttonclick", "buttonclickrelease"]
            .iter()
            .enumerate()
        {
            let path = format!("sound/ui/{name}.wav");
            let clip = roster
                .and_then(|r| r.fs.read(&path).ok())
                .filter(|bytes| bytes.len() <= 1 << 20)
                .and_then(|data| xsource::audio::decode_audio(&path, &data).ok());
            local += usize::from(clip.is_some());
            let clip = clip.unwrap_or_else(|| {
                let samples = (0..2205)
                    .map(|n| {
                        let t = n as f32 / 44100.;
                        let pulse = (t * [4800., 3500., 5900.][i]).sin();
                        pulse * (-115. * t).exp() * 0.37
                    })
                    .collect();
                AudioClip {
                    sample_rate: 44100,
                    channels: 1,
                    samples,
                    duration: 0.05,
                    loop_start: None,
                }
            });
            state.clips.insert(i.to_string(), Arc::new(clip));
        }
        eprintln!("Звуки меню из локальных ресурсов {local}/3");
        state
    }
    pub fn cue(&mut self, i: usize) {
        self.mixer
            .play(i.to_string(), None, 1., 0., 0.63, 1., false, None);
    }
    fn log(&mut self, entry: String) {
        self.output.push(entry);
        if self.output.len() > 160 {
            self.output.remove(0);
        }
    }
    fn recall(&mut self, diff: isize) {
        self.index = self
            .index
            .saturating_add_signed(diff)
            .min(self.history.len());
        self.input = self.history.get(self.index).cloned().unwrap_or_default();
    }
}

fn value(arg: &str, min: f32, max: f32) -> Option<f32> {
    arg.parse::<f32>()
        .ok()
        .filter(|v| v.is_finite() && (min..=max).contains(v))
}

impl PlayerApp {
    pub(super) fn ui_audio(&mut self, ctx: &egui::Context) {
        let state = &mut self.shell;
        if self.paused && ctx.input(|i| i.pointer.primary_pressed()) {
            state.cue(1);
        }
        if self.paused && ctx.input(|i| i.pointer.primary_released()) {
            state.cue(2);
        }
        if let Some(out) = self.audio_out.as_mut()
            && !state.mixer.voices.is_empty()
        {
            state.mixer.master_volume = self.sim.audio.master_volume;
            out.mix(&mut state.mixer, &state.clips, &self.scene.camera);
        }
    }
    pub(super) fn toggle_console(&mut self, ctx: &egui::Context) {
        if self.shell.console {
            self.shell.console = false;
            if self.shell.was_playing {
                self.set_paused(ctx, false);
            }
        } else {
            self.shell.was_playing = !self.paused;
            if !self.paused {
                self.set_paused(ctx, true);
            }
            self.shell.console = true;
            self.shell.index = self.shell.history.len();
        }
        self.shell.cue(1);
    }
    pub(super) fn console_keys(&mut self, ctx: &egui::Context) -> bool {
        let toggle = ctx.input(|i| {
            i.key_pressed(Key::Backtick)
                || i.key_pressed(Key::F3)
                || i.events
                    .iter()
                    .any(|e| matches!(e,egui::Event::Text(t) if matches!(t.as_str(),"ё"|"Ё"|"~")))
        });
        if toggle || self.shell.console && ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.toggle_console(ctx);
            ctx.input_mut(|i| {
                i.events.retain(
                    |e| !matches!(e,egui::Event::Text(t) if matches!(t.as_str(),"ё"|"Ё"|"~"|"`")),
                )
            });
            return true;
        }
        self.shell.console
    }
    fn command(&mut self, ctx: &egui::Context, line: &str) -> String {
        let (cmd, arg) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let arg = arg.trim();
        macro_rules! setting {
            ($v:expr,$lo:expr,$hi:expr) => {{
                if !arg.is_empty() {
                    let Some(n) = value(arg, $lo, $hi) else {
                        return format!("Допустимо от {} до {}", $lo, $hi);
                    };
                    $v = n;
                }
                return format!("{cmd} = {:.2}", $v);
            }};
        }
        match cmd.to_ascii_lowercase().as_str() {
            "help" => return COMMANDS.join("   "),
            "clear" => {
                self.shell.output.clear();
                return String::new();
            }
            "status" => {
                return format!(
                    "{}   ·   {:.1} c   ·   {:.0} FPS   ·   {}",
                    self.scene.name, self.sim.time, self.fps, self.gpu_name
                );
            }
            "getpos" => {
                let v = xsource::sim::units::to_meters(self.sim.player_pos);
                return format!(
                    "X {:.2}   Y {:.2}   Z {:.2} м     угол {:.1}°",
                    v.x, v.y, v.z, self.sim.yaw
                );
            }
            "volume" => setting!(self.sim.audio.master_volume, 0., 1.),
            "fov" => setting!(self.settings.fov, 35., 105.),
            "sensitivity" => setting!(self.sensitivity, 0.02, 0.5),
            "cl_bob" => setting!(self.sim.camera_motion, 0., 1.),
            "cl_showfps" | "hud_draw" => {
                let fps = cmd.eq_ignore_ascii_case("cl_showfps");
                let mut v = if fps {
                    self.telemetry
                } else {
                    !self.shell.hide_hud
                };
                match arg {
                    "" => {}
                    "1" => v = true,
                    "0" => v = false,
                    _ => return "Укажите 0 или 1".into(),
                }
                if fps {
                    self.telemetry = v;
                } else {
                    self.shell.hide_hud = !v;
                }
                return format!("{cmd} = {}", u8::from(v));
            }
            "optic" => {
                if !self.sim.can_aim() {
                    return "Возьмите оружие".into();
                }
                if !arg.is_empty() {
                    let Some(zoom) = value(arg, 1., 12.) else {
                        return "Кратность от 1 до 12".into();
                    };
                    if let Some(t) = self.sim.trial.as_mut() {
                        t.magnification = zoom;
                    }
                }
                return format!("Оптика {:.1}×", self.sim.optic_zoom().unwrap_or(1.));
            }
            "save" => {
                if self.sim.health <= 0. {
                    return "Нет живого игрока".into();
                }
                self.quick_save();
            }
            "load" => {
                if self.checkpoint.is_none() {
                    return "Точки возврата нет".into();
                }
                self.quick_load();
            }
            "maps" => {
                return self
                    .mounted_maps
                    .iter()
                    .filter(|m| m.contains(arg))
                    .take(30)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("   ");
            }
            "map" => {
                let Some(map) = super::named_map(&self.mounted_maps, arg).cloned() else {
                    return "Нет такой подключённой карты".into();
                };
                self.shell.console = false;
                self.load_mounted_map(ctx, &map, None);
            }
            "restart" => {
                self.shell.console = false;
                self.restart_level(ctx);
            }
            "resume" | "spawnmenu" | "options" | "disconnect" => {
                let play = cmd.eq_ignore_ascii_case("resume");
                let spawn = cmd.eq_ignore_ascii_case("spawnmenu");
                if spawn && self.roster.is_none() {
                    return "Каталог отключён".into();
                }
                if let Some(r) = &mut self.roster {
                    r.opened = spawn;
                }
                self.shell.console = false;
                self.set_paused(ctx, !play);
                if cmd.eq_ignore_ascii_case("options") {
                    self.tab = pause::Tab::Video;
                }
            }
            "quit" => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            _ => return "Неизвестная команда. Введите help".into(),
        }
        "Готово".into()
    }
    pub(super) fn console_panel(&mut self, ctx: &egui::Context) {
        let rect = ctx.content_rect();
        let w = (rect.width() * 0.79).clamp(250., 820.);
        let h = (rect.height() * 0.60).clamp(175., 480.);
        let mut run = false;
        let state = &mut self.shell;
        egui::Area::new(egui::Id::unique("player.console"))
            .fixed_pos(rect.left_top() + vec2(22., 22.))
            .movable(false)
            .fade_in(false)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(22, 25, 23, 247))
                    .inner_margin(12)
                    .stroke(Stroke::new(1., Color32::from_gray(116)))
                    .show(ui, |ui| {
                        ui.set_width(w - 24.);
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new("КОНСОЛЬ     /     XSOURCE")
                                    .strong()
                                    .color(AMBER),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.weak("F3    Закрыть");
                                },
                            );
                        });
                        ui.separator();
                        egui::ScrollArea::vertical()
                            .stick_to_bottom(true)
                            .max_height(h - 89.)
                            .min_scrolled_height(40.)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                for l in &state.output {
                                    ui.label(egui::RichText::new(l).monospace().size(15.).color(
                                        if l.starts_with('>') {
                                            AMBER
                                        } else {
                                            Color32::from_gray(223)
                                        },
                                    ));
                                }
                            });
                        ui.separator();
                        if ctx.input(|i| i.key_pressed(Key::ArrowUp)) {
                            state.recall(-1);
                        }
                        if ctx.input(|i| i.key_pressed(Key::ArrowDown)) {
                            state.recall(1);
                        }
                        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Tab)) {
                            let prefix = state.input.trim().to_lowercase();
                            let choices = COMMANDS
                                .iter()
                                .copied()
                                .filter(|cmd| cmd.starts_with(&prefix))
                                .collect::<Vec<_>>();
                            if let [cmd] = choices.as_slice() {
                                state.input = format!("{cmd} ");
                            } else if !choices.is_empty() {
                                state.log(choices.join("   "));
                            }
                        }
                        ui.horizontal(|ui| {
                            let response = ui.add(
                                egui::TextEdit::singleline(&mut state.input)
                                    .font(egui::TextStyle::Monospace)
                                    .char_limit(180)
                                    .desired_width(w - 144.)
                                    .hint_text("help"),
                            );
                            response.request_focus();
                            run = ui.button("Выполнить").clicked()
                                || ctx.input(|i| i.key_pressed(Key::Enter));
                        });
                    });
            });
        if run {
            let line = std::mem::take(&mut self.shell.input).trim().to_owned();
            if !line.is_empty() {
                self.shell.log(format!("> {line}"));
                if self.shell.history.len() >= 64 {
                    self.shell.history.remove(0);
                }
                self.shell.history.push(line.clone());
                self.shell.index = self.shell.history.len();
                let result = self.command(ctx, &line);
                if !result.is_empty() {
                    self.shell.log(result);
                }
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn console_recall_and_numeric_limits() {
        let mut ui = PlayerUi {
            history: vec!["status".into(), "cl_bob 0".into()],
            index: 2,
            ..Default::default()
        };
        ui.recall(-1);
        assert_eq!(ui.input, "cl_bob 0");
        ui.recall(-10);
        assert_eq!(ui.input, "status");
        ui.recall(2);
        assert_eq!(ui.input, "");
        assert_eq!(value("0.4", 0., 1.), Some(0.4));
        for raw in ["NaN", "inf", "-0.1", "1.01", "1 quit"] {
            assert!(value(raw, 0., 1.).is_none());
        }
    }
}
