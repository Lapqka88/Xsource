//! Interactive cartography for the procedural world. Uses the simulation dataset.
#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
use eframe::egui::{self, Color32 as C, RichText, Vec2 as V, pos2, vec2};
use std::{sync::Arc, time::Instant};
use xsource::{
    Vec2,
    sim::Weather,
    wild::{Config, Landmark, Landscape, VISITS},
};

const MINT: C = C::from_rgb(125, 224, 184);
const PALE: C = C::from_rgb(170, 191, 197);
const INK: C = C::from_rgb(12, 24, 29);
const SIDE: usize = 1536;

#[path = "../cartography.rs"]
mod cartography;

fn atlas(w: &Landscape, layer: usize) -> egui::ColorImage {
    cartography::atlas(w, layer, SIDE)
}

struct Map {
    world: Arc<Landscape>,
    texture: egui::TextureHandle,
    params: Config,
    layer: usize,
    center: V,
    zoom: f32,
    point: Vec2,
    mark: Landmark,
    weather: Weather,
    custom: bool,
    message: String,
    time: f32,
    pins: [Vec2; VISITS.len()],
}
impl Map {
    fn new(ctx: &egui::Context, params: Config) -> Self {
        let now = Instant::now();
        let world = Landscape::shared(params).expect("validated world");
        let texture = ctx.load_texture("Ландшафт", atlas(&world, 0), egui::TextureOptions::LINEAR);
        let pins = VISITS.map(|m| params.view(m).0.truncate());
        Self {
            params,
            texture,
            world,
            pins,
            layer: 0,
            center: V::splat(0.5),
            zoom: 1.,
            point: pins[0],
            mark: Landmark::Forest,
            weather: Weather::Clear,
            custom: false,
            message: String::new(),
            time: now.elapsed().as_secs_f32(),
        }
    }
    fn uv(&self, p: Vec2) -> V {
        vec2(p.x, -p.y) / self.world.config.span as f32 + V::splat(0.5)
    }
    fn focus(&mut self, mark: Landmark) {
        self.mark = mark;
        self.custom = false;
        self.point = self.pins[mark as usize];
        self.center = self.uv(self.point);
        self.zoom = if mark == Landmark::Vista { 1.5 } else { 4. };
    }
    fn launch(&self, player: bool) -> anyhow::Result<()> {
        use std::{env, process::Command};
        let executable = env::current_exe()?;
        let root = executable
            .parent()
            .ok_or_else(|| anyhow::anyhow!("Нет каталога приложения"))?;
        let stem = executable
            .file_stem()
            .and_then(|v| v.to_str())
            .unwrap_or_default();
        let base = if player { "xsource-player" } else { "xsource" };
        let packaged = if player {
            "Xsource-Wilds"
        } else {
            "Xsource-Land"
        };
        let binary = match stem
            .strip_prefix("Xsource-World-")
            .filter(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
        {
            Some(n) => format!("{packaged}-{n}"),
            None => base.to_owned(),
        };
        let bin = root.join(format!("{binary}{}", env::consts::EXE_SUFFIX));
        anyhow::ensure!(
            bin.is_file(),
            "Нужен файл {} рядом с генератором",
            bin.file_name().unwrap_or_default().to_string_lossy()
        );
        let c = self.world.config;
        let mut cmd = Command::new(bin);
        cmd.current_dir(root)
            .args([
                "--forest",
                "--size",
                "1490x900",
                "--upscale",
                "native",
                "--sun",
                "43",
            ])
            .arg("--weather")
            .arg(self.weather.key())
            .arg("--seed")
            .arg(c.seed.to_string())
            .arg("--span")
            .arg(c.span.to_string())
            .arg("--density")
            .arg(c.density.to_string())
            .arg("--relief")
            .arg(c.relief.to_string());
        if self.custom {
            cmd.arg("--point")
                .arg(self.point.x.to_string())
                .arg(self.point.y.to_string());
        } else {
            cmd.arg("--start").arg(self.mark.key());
        }
        let mut child = cmd.spawn()?;
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(())
    }
    fn save(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Xsource", &["xscene"])
            .set_file_name(format!("Долина-{}.xscene", self.world.config.seed))
            .save_file()
        else {
            return;
        };
        if path.exists() {
            self.message = "Выберите новое имя для карты".into();
            return;
        }
        let c = self.world.config;
        let scene = if self.custom {
            c.survey(self.point)
        } else {
            c.scene(self.mark)
        };
        self.message = match scene.map_err(anyhow::Error::msg).and_then(|mut s| {
            self.weather.apply(&mut s);
            s.save(&path)
        }) {
            Ok(()) => "Карта сохранена".into(),
            Err(e) => format!("Ошибка записи • {e}"),
        };
    }
    fn sidebar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        ui.spacing_mut().item_spacing = vec2(8., 9.);
        ui.label(
            RichText::new("XSOURCE     /     ЛАНДШАФТ")
                .size(12.)
                .color(MINT)
                .strong(),
        );
        ui.label(RichText::new("Долина").size(33.).strong());
        let c = self.world.config;
        ui.label(
            RichText::new(format!(
                "№ {}    ·    {:.2} км²    ·    {:.2} с",
                c.seed,
                (c.span as f32 * 0.001).powi(2),
                self.time
            ))
            .color(PALE),
        );
        ui.label(format!(
            "{} деревьев   ·   {} участков",
            self.world.trees.len(),
            self.world.tiles.len()
        ));
        ui.separator();
        let mut build = false;
        ui.horizontal(|ui| {
            ui.label("Номер мира");
            ui.add(egui::DragValue::new(&mut self.params.seed).speed(1));
            if ui.button("Следующий").clicked() {
                self.params.seed = self.params.seed.wrapping_add(1);
                build = true
            }
        });
        ui.horizontal(|ui| {
            for n in [1024, 2048, 4096, 8192] {
                ui.selectable_value(&mut self.params.span, n, format!(" {n} "));
            }
            ui.label("м");
        });
        ui.add(egui::Slider::new(&mut self.params.density, 0.0..=1.6).text("Густота леса"));
        ui.add(egui::Slider::new(&mut self.params.relief, 0.5..=1.8).text("Рельеф"));
        if ui
            .add_sized(
                [ui.available_width(), 36.],
                egui::Button::new(RichText::new("Создать мир").strong().color(INK)).fill(MINT),
            )
            .clicked()
            || build
        {
            let weather = self.weather;
            *self = Self::new(&ctx, self.params);
            self.weather = weather;
        }
        let prev = self.layer;
        ui.separator();
        ui.label(RichText::new("СЛОЙ КАРТЫ").size(12.).color(PALE));
        ui.horizontal_wrapped(|ui| {
            for (i, s) in ["Ландшафт", "Высоты", "Влага", "Кроны"]
                .into_iter()
                .enumerate()
            {
                ui.selectable_value(&mut self.layer, i, s);
            }
        });
        if prev != self.layer {
            self.texture
                .set(atlas(&self.world, self.layer), egui::TextureOptions::LINEAR);
        }
        ui.label(RichText::new("ТОЧКА СТАРТА").size(12.).color(PALE));
        ui.horizontal_wrapped(|ui| {
            for m in VISITS {
                if ui
                    .selectable_label(!self.custom && m == self.mark, m.label())
                    .clicked()
                {
                    self.focus(m)
                }
            }
        });
        ui.label(RichText::new("ПОГОДА НА СТАРТЕ").size(12.).color(PALE));
        ui.horizontal_wrapped(|ui| {
            for mode in Weather::ALL {
                ui.selectable_value(&mut self.weather, mode, mode.label());
            }
        });
        let changed = self.params != self.world.config;
        ui.horizontal(|ui| {
            let label = if self.custom {
                "Полёт из точки"
            } else {
                "Играть в 3D"
            };
            let w = (ui.available_width() - ui.spacing().item_spacing.x) * 0.5;
            for (play, text) in [(true, label), (false, "Студия 3D")] {
                let b = if play {
                    egui::Button::new(RichText::new(text).strong().color(INK)).fill(MINT)
                } else {
                    egui::Button::new(text)
                };
                if ui.add_enabled(!changed, b.min_size(vec2(w, 36.))).clicked() {
                    self.message = match self.launch(play) {
                        Ok(()) => "Открывается отдельное окно 3D".into(),
                        Err(e) => format!("Не удалось открыть 3D • {e}"),
                    };
                }
            }
        });
        if changed {
            ui.colored_label(PALE, "Примените параметры кнопкой «Создать мир».");
        }
        let a = self.world.at(self.point);
        ui.separator();
        ui.label(RichText::new(a.biome()).size(20.).color(MINT));
        ui.label(format!(
            "X {:.0} м      Y {:.0} м      Z {:.1} м",
            self.point.x, self.point.y, a.h
        ));
        ui.label(format!(
            "Влажность {:.0} %   ·   Глубина {:.2} м",
            a.wet * 100.,
            a.depth()
        ));
        ui.horizontal(|ui| {
            if ui.button("Вся карта").clicked() {
                self.zoom = 1.;
                self.center = V::splat(0.5);
            }
            if ui.button("Сохранить .xscene").clicked() {
                self.save();
            }
        });
        ui.colored_label(
            PALE,
            "Колесо меняет масштаб. Перетащите карту мышью. Щелчком выберите место полёта или точку старта.",
        );
        if !self.message.is_empty() {
            ui.label(&self.message);
        }
    }
}
impl eframe::App for Map {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        egui::Panel::left("settings")
            .default_size(326.)
            .min_size(318.)
            .resizable(false)
            .frame(egui::Frame::new().fill(INK).inner_margin(17.))
            .show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| self.sidebar(ui));
            });
        egui::CentralPanel::no_frame().show(ui, |ui| {
            let (r, response) =
                ui.allocate_exact_size(ui.available_size(), egui::Sense::click_and_drag());
            let side = r.size().min_elem();
            let center = r.center();
            if let Some(mouse) = response.hover_pos() {
                let amt = ui.input(|i| i.smooth_scroll_delta.y);
                let old = self.zoom;
                self.zoom = (old * (amt * 0.0045).exp()).clamp(1., 24.);
                self.center += (mouse - center) / side * (1. / old - 1. / self.zoom);
            }
            if response.dragged() {
                self.center -= response.drag_delta() / (side * self.zoom)
            }
            self.center = self
                .center
                .clamp(V::splat(0.5 / self.zoom), V::splat(1. - 0.5 / self.zoom));
            let rect = egui::Rect::from_center_size(
                center + (V::splat(0.5) - self.center) * (self.zoom * side),
                V::splat(side * self.zoom),
            );
            if let Some(pos) = response
                .interact_pointer_pos()
                .filter(|p| response.clicked() && rect.contains(*p))
            {
                let s = (pos - rect.center()) / rect.width() * self.world.config.span as f32;
                self.point = Vec2::new(s.x, -s.y);
                self.custom = true;
                for mark in VISITS {
                    let uv = self.uv(self.pins[mark as usize]);
                    let loc = rect.min + uv * rect.width();
                    if pos.distance(loc) < 10.
                        || egui::Rect::from_min_size(loc + vec2(9., -12.), vec2(84., 24.))
                            .contains(pos)
                    {
                        self.mark = mark;
                        self.point = self.pins[mark as usize];
                        self.custom = false;
                        break;
                    }
                }
            }
            let painter = ui.painter();
            painter.rect_filled(r, 0., C::from_rgb(7, 17, 22));
            painter.image(
                self.texture.id(),
                rect,
                egui::Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                C::WHITE,
            );
            let mut labels: Vec<egui::Rect> = Vec::new();
            for index in std::iter::once(self.mark as usize)
                .chain((0..VISITS.len()).filter(|i| *i != self.mark as usize))
            {
                let pos = rect.min + self.uv(self.pins[index]) * rect.width();
                if !r.contains(pos) {
                    continue;
                }
                let active = !self.custom && index == self.mark as usize;
                let color = if active { MINT } else { C::WHITE };
                let box1 = egui::Rect::from_min_size(pos + vec2(9., -12.), vec2(84., 24.));
                painter.circle_filled(pos, 6., INK);
                painter.circle_filled(pos, 3., color);
                if labels.iter().any(|b| b.intersects(box1)) {
                    continue;
                }
                labels.push(box1);
                painter.rect_filled(box1, 5., C::from_black_alpha(174));
                painter.text(
                    box1.center(),
                    egui::Align2::CENTER_CENTER,
                    VISITS[index].label(),
                    egui::FontId::proportional(14.),
                    color,
                );
            }
            let pt = rect.min + self.uv(self.point) * rect.width();
            painter.circle_stroke(pt, 10., (1.5, C::WHITE));
            let base = r.left_bottom() + vec2(18., -20.);
            let m = (self.world.config.span as f32 / (side * self.zoom) * 118.).max(1.);
            let meters = 2_f32.powf(m.log2().round());
            let len = meters * side * self.zoom / self.world.config.span as f32;
            painter.rect_filled(
                egui::Rect::from_min_size(base - vec2(8., 31.), vec2(len + 18., 41.)),
                4.,
                C::from_black_alpha(149),
            );
            painter.line_segment([base, base + vec2(len, 0.)], (2., C::WHITE));
            painter.text(
                base - vec2(0., 24.),
                egui::Align2::LEFT_TOP,
                format!("{meters:.0} м"),
                egui::FontId::proportional(14.),
                C::WHITE,
            );
        });
    }
}
fn export_map(path: &std::path::Path) -> anyhow::Result<()> {
    let w = Landscape::generate(Config::default()).map_err(anyhow::Error::msg)?;
    let pixels = atlas(&w, 0);
    let mut out = std::io::BufWriter::new(std::fs::File::create_new(path)?);
    let data: Vec<u8> = pixels
        .pixels()
        .iter()
        .flat_map(|p| [p.r(), p.g(), p.b()])
        .collect();
    use image::ImageEncoder;
    image::codecs::png::PngEncoder::new(&mut out).write_image(
        &data,
        SIDE as u32,
        SIDE as u32,
        image::ExtendedColorType::Rgb8,
    )?;
    std::io::Write::flush(&mut out)?;
    Ok(())
}
fn main() -> eframe::Result {
    let args: Vec<_> = std::env::args_os().collect();
    if args.len() == 3 && args[1] == "--map" {
        if let Err(e) = export_map(std::path::Path::new(&args[2])) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return Ok(());
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1210., 866.])
            .with_min_inner_size([790., 592.]),
        ..Default::default()
    };
    eframe::run_native(
        "Xsource • Генератор мира",
        options,
        Box::new(|cc| {
            cc.egui_ctx.set_theme(egui::Theme::Dark);
            Ok(Box::new(Map::new(&cc.egui_ctx, Config::default())))
        }),
    )
}
