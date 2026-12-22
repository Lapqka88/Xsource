//! Real-time performance profiler, frame-time sparkline graph and Entity I/O live log viewer.
use crate::{editor::StudioApp, theme};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, RichText, ScrollArea, Stroke, Ui};
use std::collections::VecDeque;
use xsource::Kind;

pub const MAX_FRAME_SAMPLES: usize = 120;

#[derive(Clone, Copy, Debug, Default)]
pub struct FrameSummary {
    pub cur_ms: f32,
    pub avg_ms: f32,
    pub min_ms: f32,
    pub max_ms: f32,
    pub fps: f32,
}

#[derive(Default)]
pub struct ProfilerState {
    pub samples_ms: VecDeque<f32>,
    pub io_log: Vec<String>,
    pub io_fired_count: u64,
    pub io_pending_count: usize,
    pub io_filter: String,
    pub audio_voices: usize,
    pub audio_played: u64,
}

impl ProfilerState {
    pub fn push_frame(&mut self, dt_secs: f32) {
        if !dt_secs.is_finite() || dt_secs <= 0.00001 {
            return;
        }
        let ms = (dt_secs * 1000.0).clamp(0.05, 500.0);
        if self.samples_ms.len() >= MAX_FRAME_SAMPLES {
            self.samples_ms.pop_front();
        }
        self.samples_ms.push_back(ms);
    }

    pub fn summary(&self) -> FrameSummary {
        if self.samples_ms.is_empty() {
            return FrameSummary::default();
        }
        let mut min_ms = f32::MAX;
        let mut max_ms = 0.0f32;
        let mut sum = 0.0f32;
        for &ms in &self.samples_ms {
            min_ms = min_ms.min(ms);
            max_ms = max_ms.max(ms);
            sum += ms;
        }
        let avg_ms = sum / self.samples_ms.len() as f32;
        let cur_ms = *self.samples_ms.back().unwrap_or(&avg_ms);
        FrameSummary {
            cur_ms,
            avg_ms,
            min_ms,
            max_ms,
            fps: 1000.0 / avg_ms.max(0.01),
        }
    }

    pub fn sync_from_sim(&mut self, sim: &xsource::sim::Simulation) {
        self.io_fired_count = sim.io.fired_count;
        self.io_pending_count = sim.io.pending.len();
        self.io_log = sim.io.event_log.clone();
        self.audio_voices = sim.audio.voices.len();
        self.audio_played = sim.audio.played_count;
    }

    pub fn clear_io_log(&mut self) {
        self.io_log.clear();
        self.io_fired_count = 0;
        self.io_pending_count = 0;
    }
}

pub fn profiler_tab(app: &mut StudioApp, ui: &mut Ui) {
    let summary = app.profiler.summary();
    let light_count = app
        .scene
        .entities
        .iter()
        .filter(|e| e.kind == Kind::Light && !e.hidden)
        .count();
    let rt_avail = app.renderer.capabilities().ray_tracing;
    let rtx_active = rt_avail && app.options.rtx_enabled();
    let in_sz = app.renderer.internal_size();
    let out_sz = app.renderer.output_size();

    ui.columns(2, |cols| {
        // Left column: Frame-time sparkline & rendering counters
        let ui = &mut cols[0];
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("{:.0} FPS", summary.fps));
            ui.label(
                RichText::new(format!(
                    "Кадр: {:.1} мс  •  Сред: {:.1}  •  Мин: {:.1}  •  Макс: {:.1} мс",
                    summary.cur_ms, summary.avg_ms, summary.min_ms, summary.max_ms
                ))
                .small()
                .color(theme::TEXT_MUTED),
            );
        });

        draw_sparkline(ui, &app.profiler.samples_ms);

        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            metric_chip(
                ui,
                "Объекты",
                &format!("{}/{}", app.stats.visible, app.scene.entities.len()),
                theme::ACCENT_BLUE,
            );
            metric_chip(
                ui,
                "Меши",
                &format!("{}", app.scene.meshes.len()),
                theme::TEXT_PRIMARY,
            );
            metric_chip(
                ui,
                "Треуг.",
                &format!("{}/{}", app.stats.triangles, app.scene.triangles()),
                theme::TEXT_PRIMARY,
            );
            metric_chip(
                ui,
                "Вызовы",
                &format!("{}", app.stats.draws),
                theme::TEXT_PRIMARY,
            );
            metric_chip(ui, "Свет", &format!("{light_count}"), theme::ACCENT);
            metric_chip(
                ui,
                "Аудио",
                &format!(
                    "{} акт. / {}",
                    app.profiler.audio_voices, app.profiler.audio_played
                ),
                theme::PLAY_GREEN,
            );
            metric_chip(
                ui,
                "I/O",
                &format!(
                    "{} вып. / {} ож.",
                    app.profiler.io_fired_count, app.profiler.io_pending_count
                ),
                theme::ACCENT,
            );
        });

        let rtx_str = if rtx_active {
            let mut flags = Vec::new();
            if app.options.rtx_shadows {
                flags.push("Тени");
            }
            if app.options.rtx_reflections {
                flags.push("Отраж.");
            }
            if app.options.rtx_gi {
                flags.push("GI");
            }
            if app.options.rtx_relight {
                flags.push("Релайт");
            }
            format!("RTX ВКЛ ({})", flags.join("+"))
        } else if rt_avail {
            "RTX ВЫКЛ (доступен)".into()
        } else {
            "RTX недоступен".into()
        };
        ui.label(
            RichText::new(format!(
                "{rtx_str}  •  Апскейл: {} ({}x{} -> {}x{})  •  {}",
                app.options.upscale.short_label(),
                in_sz[0],
                in_sz[1],
                out_sz[0],
                out_sz[1],
                app.renderer.capabilities().dlss.summary
            ))
            .small()
            .color(theme::TEXT_MUTED),
        );

        // Right column: Entity I/O live event log
        let ui = &mut cols[1];
        ui.horizontal(|ui| {
            ui.strong("Журнал Entity I/O");
            let state_tag = if app.playing {
                RichText::new("•  Симуляция").small().color(theme::PLAY_GREEN)
            } else {
                RichText::new("•  Последний запуск")
                    .small()
                    .color(theme::TEXT_MUTED)
            };
            ui.label(state_tag);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("Очистить").clicked() {
                    app.profiler.clear_io_log();
                }
                ui.add(
                    egui::TextEdit::singleline(&mut app.profiler.io_filter)
                        .hint_text("Фильтр событий…")
                        .desired_width(130.0),
                );
            });
        });

        let q = app.profiler.io_filter.to_ascii_lowercase();
        ScrollArea::vertical()
            .id_salt("profiler_io_log_scroll")
            .auto_shrink([false, false])
            .stick_to_bottom(true)
            .show(ui, |ui| {
                if app.profiler.io_log.is_empty() {
                    ui.label(
                        RichText::new(
                            "События Entity I/O появятся здесь во время и после запуска игры (F5 / Shift+F5).",
                        )
                        .small()
                        .color(theme::TEXT_MUTED),
                    );
                    return;
                }
                let mut shown = 0usize;
                for line in &app.profiler.io_log {
                    if !q.is_empty() && !line.to_ascii_lowercase().contains(&q) {
                        continue;
                    }
                    shown += 1;
                    ui.monospace(RichText::new(line).small());
                }
                if shown == 0 {
                    ui.label(
                        RichText::new("Нет совпадений по фильтру.")
                            .small()
                            .color(theme::TEXT_MUTED),
                    );
                }
            });
    });
}

fn metric_chip(ui: &mut Ui, label: &str, value: &str, color: Color32) {
    egui::Frame::NONE
        .fill(theme::BG_INPUT)
        .stroke(Stroke::new(1.0, theme::BORDER))
        .corner_radius(3.0)
        .inner_margin(egui::Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.label(RichText::new(label).small().color(theme::TEXT_MUTED));
                ui.label(RichText::new(value).small().strong().color(color));
            });
        });
}

fn draw_sparkline(ui: &mut Ui, samples: &VecDeque<f32>) {
    let width = ui.available_width().max(180.0);
    let height = 74.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    let painter = ui.painter_at(rect);

    painter.rect_filled(rect, 4.0, theme::BG_INPUT);
    painter.rect_stroke(
        rect,
        4.0,
        Stroke::new(1.0, theme::BORDER),
        egui::StrokeKind::Inside,
    );

    let max_sample = samples.iter().copied().fold(33.3f32, f32::max);
    let scale_max = (max_sample * 1.15).clamp(25.0, 120.0);

    let y_for = |ms: f32| -> f32 {
        let t = (ms / scale_max).clamp(0.0, 1.0);
        rect.bottom() - 3.0 - t * (rect.height() - 6.0)
    };

    // Guide lines: 16.6 ms (60 FPS) and 33.3 ms (30 FPS)
    for (ms, label, color) in [
        (
            16.67,
            "16.6 мс (60 FPS)",
            Color32::from_rgba_unmultiplied(0x39, 0x9e, 0x5a, 120),
        ),
        (
            33.33,
            "33.3 мс (30 FPS)",
            Color32::from_rgba_unmultiplied(0xe4, 0x7a, 0x2e, 120),
        ),
    ] {
        if ms <= scale_max {
            let y = y_for(ms);
            painter.line_segment(
                [
                    Pos2::new(rect.left() + 2.0, y),
                    Pos2::new(rect.right() - 2.0, y),
                ],
                Stroke::new(1.0, color),
            );
            painter.text(
                Pos2::new(rect.right() - 4.0, y - 2.0),
                Align2::RIGHT_BOTTOM,
                label,
                FontId::proportional(9.5),
                color,
            );
        }
    }

    if samples.len() < 2 {
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            "Сбор данных кадров…",
            FontId::proportional(11.0),
            theme::TEXT_MUTED,
        );
        return;
    }

    let inner_w = (rect.width() - 6.0).max(1.0);
    let step_x = inner_w / (MAX_FRAME_SAMPLES.saturating_sub(1) as f32);
    let start_slot = MAX_FRAME_SAMPLES.saturating_sub(samples.len());

    let mut prev: Option<(Pos2, f32)> = None;
    for (i, &ms) in samples.iter().enumerate() {
        let x = rect.left() + 3.0 + (start_slot + i) as f32 * step_x;
        let y = y_for(ms);
        let cur = Pos2::new(x, y);

        let bar_color = if ms <= 16.8 {
            Color32::from_rgba_unmultiplied(0x39, 0x9e, 0x5a, 55)
        } else if ms <= 33.5 {
            Color32::from_rgba_unmultiplied(0xe4, 0x7a, 0x2e, 65)
        } else {
            Color32::from_rgba_unmultiplied(0xc9, 0x4b, 0x45, 75)
        };
        painter.line_segment(
            [Pos2::new(x, rect.bottom() - 2.0), cur],
            Stroke::new((step_x * 0.85).max(1.0), bar_color),
        );

        if let Some((p, prev_ms)) = prev {
            let line_ms = ms.max(prev_ms);
            let stroke_color = if line_ms <= 16.8 {
                theme::PLAY_GREEN
            } else if line_ms <= 33.5 {
                theme::ACCENT
            } else {
                theme::STOP_RED
            };
            painter.line_segment([p, cur], Stroke::new(1.6, stroke_color));
        }
        prev = Some((cur, ms));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profiler_tracks_rolling_window_and_summary() {
        let mut p = ProfilerState::default();
        for i in 0..150 {
            let ms = 10.0 + (i % 10) as f32;
            p.push_frame(ms / 1000.0);
        }
        assert_eq!(p.samples_ms.len(), MAX_FRAME_SAMPLES);
        let s = p.summary();
        assert!((s.min_ms - 10.0).abs() < 1e-2);
        assert!((s.max_ms - 19.0).abs() < 1e-2);
        assert!((s.avg_ms - 14.5).abs() < 0.2);
        assert!(s.fps > 60.0 && s.fps < 75.0);
    }
}
