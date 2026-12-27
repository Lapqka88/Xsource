//! Camera controls shared by Studio and Player.
use crate::glass::{ACCENT, MUTED, TEXT};
use anyhow::{Context, Result, bail};
use eframe::egui::{self, RichText, Ui};
use xsource_renderer::{Dial, Options, grade::CONTROLS};

pub(crate) fn parse(
    flag: &str,
    mut next: impl FnMut() -> Result<String>,
) -> Result<Option<(Dial, f32)>> {
    let Some(c) = CONTROLS
        .iter()
        .find(|c| Some(c.key) == flag.strip_prefix("--"))
    else {
        return Ok(None);
    };
    let v: f32 = next()?
        .parse()
        .with_context(|| format!("{flag} требует число"))?;
    if !v.is_finite() {
        bail!("Недопустимое значение {flag}");
    }
    Ok(Some((c.id, c.bound(v))))
}

fn heading(ui: &mut Ui, label: &str) {
    ui.add_space(6.);
    ui.label(RichText::new(label).color(ACCENT).size(12.).strong());
    ui.add_space(2.);
}

fn slider(ui: &mut Ui, o: &mut Options, id: Dial) {
    let c = id.info();
    let mut value = o.dial(id);
    let response = ui
        .push_id(c.key, |ui| {
            let compact = ui.available_width() < 281.;
            let label = RichText::new(c.label).size(13.).color(TEXT);
            if compact {
                ui.label(label.clone());
            }
            ui.horizontal(|ui| {
                if !compact {
                    ui.allocate_ui_with_layout(
                        egui::vec2(110., 21.),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.label(label);
                        },
                    );
                }
                ui.spacing_mut().slider_width = (ui.available_width() - 61.).clamp(54., 510.);
                let s = ui.add(
                    egui::Slider::new(&mut value, c.min..=c.max)
                        .fixed_decimals(2)
                        .show_value(false)
                        .step_by(0.01),
                );
                let v = ui.add(
                    egui::DragValue::new(&mut value)
                        .range(c.min..=c.max)
                        .speed(0.01)
                        .fixed_decimals(2),
                );
                if s.double_clicked() {
                    value = c.default;
                }
                s.union(v)
            })
            .inner
        })
        .inner;
    response.on_hover_text(format!(
        "{}    По умолчанию {:.2}\nДвойной щелчок по шкале для сброса",
        c.label, c.default
    ));
    if o.dial(id) != value {
        o.adjust(id, value);
    }
}

pub(crate) fn color_controls(ui: &mut Ui, o: &mut Options) {
    use Dial::*;
    egui::CollapsingHeader::new(RichText::new("Оптика и эффекты").strong().color(TEXT))
        .id_salt("effects")
        .default_open(true)
        .show_unindented(ui, |ui| {
            slider(ui, o, Sharpness);
            slider(ui, o, Exposure);
            slider(ui, o, Bloom);
            ui.add_enabled_ui(o.bloom > 0., |ui| slider(ui, o, BloomThreshold));
            slider(ui, o, Vignette);
            slider(ui, o, Grain);
            ui.add_enabled_ui(o.ao, |ui| slider(ui, o, Occlusion));
        });
    ui.separator();
    egui::CollapsingHeader::new(RichText::new("Цветокоррекция").strong().color(TEXT))
        .id_salt("grade")
        .default_open(true)
        .show_unindented(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (name, values) in [
                    ("Нейтрально", [1., 1., 0., 0., 0., 0., 1.]),
                    ("Плёнка", [1.08, 0.89, 0.16, 0.03, 0.25, -0.27, 1.04]),
                    ("Прохлада", [1.04, 0.93, -0.37, 0.02, 0.12, -0.09, 1.]),
                    ("Тепло", [1.03, 1.04, 0.43, 0.08, -0.06, -0.11, 1.01]),
                ] {
                    if ui.button(name).clicked() {
                        for (id, v) in [
                            Contrast,
                            Saturation,
                            Temperature,
                            Tint,
                            Shadows,
                            Highlights,
                            Gamma,
                        ]
                        .into_iter()
                        .zip(values)
                        {
                            o.adjust(id, v);
                        }
                    }
                }
            });
            heading(ui, "БАЛАНС БЕЛОГО");
            for id in [Temperature, Tint] {
                slider(ui, o, id);
            }
            heading(ui, "ТОН И ЦВЕТ");
            for id in [Contrast, Shadows, Highlights, Gamma, Saturation] {
                slider(ui, o, id);
            }
        });
    ui.horizontal_wrapped(|ui| {
        if ui.button("Сбросить обработку").clicked() {
            for c in CONTROLS {
                o.adjust(c.id, c.default);
            }
        }
        ui.label(
            RichText::new("Двойной щелчок по шкале сбрасывает параметр")
                .small()
                .color(MUTED),
        );
    });
}
