//! Camera controls shared by Studio and Player.
#[path = "video_profile.rs"]
pub(crate) mod profile;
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
    let (digits, step) = if id == Dial::VolumeSteps {
        (0, 1.)
    } else {
        (2, 0.01)
    };
    let response = ui
        .push_id(c.key, |ui| {
            let compact = ui.available_width() < 281.;
            let label = RichText::new(c.label).size(13.).color(TEXT);
            if compact {
                ui.label(label.clone());
            }
            ui.horizontal(|ui| {
                if !compact {
                    let (r, _) =
                        ui.allocate_exact_size(egui::vec2(109., 21.), egui::Sense::hover());
                    ui.painter().text(
                        r.left_center(),
                        egui::Align2::LEFT_CENTER,
                        c.label,
                        egui::FontId::proportional(13.),
                        TEXT,
                    );
                }
                ui.spacing_mut().slider_width = (ui.available_width() - 61.).clamp(54., 510.);
                let s = ui.add(
                    egui::Slider::new(&mut value, c.min..=c.max)
                        .fixed_decimals(digits)
                        .show_value(false)
                        .step_by(step),
                );
                let v = ui.add(
                    egui::DragValue::new(&mut value)
                        .range(c.min..=c.max)
                        .speed(step)
                        .fixed_decimals(digits),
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
            ui.add_enabled_ui(o.ao, |ui| {
                slider(ui, o, Occlusion);
                slider(ui, o, ContactRadius);
            });
            slider(ui, o, AirDensity);
            slider(ui, o, VolumeSteps);
            slider(ui, o, Refraction);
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

/// Applied mode is reported from the completed pass. The requested mode may be
/// unavailable or still warming up after a resize.
pub(crate) fn graphics(ui: &mut Ui, renderer: &xsource_renderer::Renderer, o: &mut Options) {
    use xsource_renderer::{Reconstructor, UpscaleMode};
    let caps = renderer.capabilities();
    let [x, y] = renderer.output_size();
    let [ix, iy] = renderer.internal_size();
    ui.horizontal_wrapped(|ui| {
        ui.strong("Изображение");
        ui.label(RichText::new(&caps.backend).small().color(ACCENT));
    });
    ui.small(&caps.gpu_name);
    ui.add_space(4.);
    let active = renderer.active_upscale();
    ui.horizontal_wrapped(|ui| {
        ui.colored_label(ACCENT, active.short_label());
        ui.label(RichText::new(format!("{ix} × {iy}   /   {x} × {y}")).color(MUTED));
    });
    if let Some(reason) = renderer.upscale_problem() {
        ui.label(
            RichText::new(reason)
                .color(egui::Color32::from_rgb(241, 183, 106))
                .small(),
        );
    }
    heading(ui, "СГЛАЖИВАНИЕ И МАСШТАБ");
    let requested = o.upscale.backend();
    ui.horizontal_wrapped(|ui| {
        for (mode, caption) in [
            (UpscaleMode::Off, "1:1"),
            (UpscaleMode::TaauQuality, "TAAU"),
            (UpscaleMode::FsrQuality, "FSR 3.1"),
            (UpscaleMode::DlssQuality, "DLSS"),
        ] {
            let available = renderer.supports_upscale(mode);
            let reason = if mode.backend() == Reconstructor::Ngx {
                caps.dlss.summary.as_str()
            } else {
                "Недоступно на этом устройстве"
            };
            let response = ui
                .add_enabled(
                    available,
                    egui::Button::selectable(requested == mode.backend(), caption),
                )
                .on_disabled_hover_text(reason);
            if response.clicked() && requested != mode.backend() {
                o.upscale = UpscaleMode::ALL
                    .into_iter()
                    .find(|m| {
                        m.backend() == mode.backend()
                            && o.upscale != UpscaleMode::Off
                            && m.scale() == o.upscale.scale()
                    })
                    .unwrap_or(mode);
            }
        }
    });
    if o.upscale.is_temporal() {
        egui::ComboBox::from_id_salt("video_quality")
            .selected_text(o.upscale.title())
            .width(ui.available_width() - 2.)
            .show_ui(ui, |ui| {
                let method = o.upscale.backend();
                for m in UpscaleMode::ALL
                    .into_iter()
                    .filter(|m| m.backend() == method)
                {
                    ui.add_enabled_ui(renderer.supports_upscale(m), |ui| {
                        ui.selectable_value(&mut o.upscale, m, m.title());
                    });
                }
            });
    }
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(&mut o.shadows, "Тени");
        ui.checkbox(&mut o.ao, "SSAO");
        ui.checkbox(&mut o.normal_maps, "Нормали");
        ui.add_enabled(
            !o.upscale.is_temporal(),
            egui::Checkbox::new(&mut o.aa, "FXAA"),
        )
        .on_disabled_hover_text("FXAA применяется в режиме 1:1");
    });
    ui.separator();
    egui::CollapsingHeader::new(RichText::new("Трассировка лучей").strong())
        .id_salt("video_rt")
        .default_open(caps.ray_tracing)
        .show_unindented(ui, |ui| {
            if !caps.ray_tracing {
                ui.small("Этот адаптер не поддерживает аппаратный Ray Query.");
                return;
            }
            let mut on = o.rtx_enabled();
            if ui.checkbox(&mut on, "Аппаратная трассировка").changed() {
                o.rtx_shadows = on;
                o.rtx_gi = on;
                o.path_tracing=false;
                o.rtx_reflections = on;
                o.rtx_relight = false;
                if on {
                    o.shadows = true;
                    if !o.upscale.is_temporal() {
                        o.upscale = UpscaleMode::TaauNative;
                    }
                }
            }
            if on {
                ui.horizontal_wrapped(|ui| {
                    if ui.checkbox(&mut o.rtx_shadows, "Тени RT").changed() && o.rtx_shadows {
                        o.shadows = true;
                    }
                    ui.checkbox(&mut o.rtx_reflections, "Отражения");
                    ui.add_enabled(!o.path_tracing,egui::Checkbox::new(&mut o.rtx_gi, "Непрямой свет"));
                    if ui.checkbox(&mut o.path_tracing,"Path tracing · 3 отскока").on_hover_text("Рассеянный свет на мешах. Для накопления выберите TAAU или DLSS. Рельеф и листва долины остаются в растровом проходе.").changed() && o.path_tracing {
                        o.rtx_relight=true;
                        if !o.upscale.is_temporal(){o.upscale=UpscaleMode::TaauNative;}
                    }
                });
                if o.path_tracing {o.rtx_relight=true;}
                ui.add_enabled(!o.path_tracing,egui::Checkbox::new(&mut o.rtx_relight, "Заменить запечённый свет"));
            }
        });
    ui.separator();
    color_controls(ui, o);
    ui.separator();
    heading(ui, "ПРОФИЛЬ STUDIO И PLAYER");
    let id = ui.make_persistent_id("video_file");
    ui.horizontal_wrapped(|ui| {
        for (caption, save) in [("Сохранить настройки", true), ("Загрузить", false)]
        {
            if ui.button(caption).clicked() {
                let result = if save {
                    profile::save(o)
                } else {
                    profile::load(o)
                };
                let status = match result {
                    Ok(()) if save => "Профиль сохранён для следующих запусков".to_owned(),
                    Ok(()) => "Профиль применён".to_owned(),
                    Err(e) => format!("Ошибка профиля. {e}"),
                };
                ui.data_mut(|d| d.insert_temp(id, status));
            }
        }
    });
    if let Some(status) = ui.data(|d| d.get_temp::<String>(id)) {
        ui.small(status);
    }
    ui.small("xsource-video.ini рядом с программой. Снимки и замеры используют параметры команды.");
}
