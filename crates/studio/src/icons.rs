//! Vector tools in an 18 pt design grid. No system emoji or icon fonts.
use crate::theme;
use eframe::egui::{
    self, Align2, Color32, FontId, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, Ui, pos2,
    vec2,
};
use xsource::Kind;

#[derive(Clone, Copy)]
pub enum Mark {
    Pick,
    Move,
    Rotate,
    Scale,
    Grid,
    Snap,
    Camera,
    Play,
    Stop,
    Left,
    Right,
    Footer,
    Settings,
    Map,
    Undo,
    Redo,
    Save,
    Eye,
    Hidden,
    Box,
    Solid,
    Light,
    Pin,
    Door,
    Flag,
    Trigger,
    Globe,
    Search,
    Project,
    Chart,
    Terminal,
    Library,
    Lens,
}

pub fn object(kind: Kind) -> Mark {
    match kind {
        Kind::World => Mark::Globe,
        Kind::Brush => Mark::Box,
        Kind::Prop => Mark::Solid,
        Kind::Door => Mark::Door,
        Kind::Light => Mark::Light,
        Kind::Spawn => Mark::Flag,
        Kind::Trigger => Mark::Trigger,
        Kind::Point => Mark::Pin,
    }
}

pub fn paint(p: &Painter, c: Pos2, m: Mark, color: Color32) {
    let pen = Stroke::new(1.35, color);
    let at = |x: f32, y: f32| c + vec2(x, y);
    let line = |x: f32, y: f32, u: f32, v: f32| {
        p.line_segment([at(x, y), at(u, v)], pen);
    };
    let path = |pts: &[(f32, f32)]| {
        p.add(Shape::line(
            pts.iter().map(|(x, y)| at(*x, *y)).collect(),
            pen,
        ));
    };
    let ring = |r| {
        p.circle_stroke(c, r, pen);
    };
    let frame = |w: f32, h: f32| {
        p.rect_stroke(
            Rect::from_center_size(c, vec2(w, h)),
            2.,
            pen,
            egui::StrokeKind::Middle,
        );
    };
    use Mark::*;
    match m {
        Pick => path(&[
            (-5., -7.),
            (6., 0.),
            (1., 1.),
            (4., 6.),
            (1., 7.),
            (-2., 2.),
            (-5., 6.),
            (-5., -7.),
        ]),
        Move => {
            line(-7., 0., 7., 0.);
            line(0., -7., 0., 7.);
            for d in [-1., 1.] {
                path(&[(-2.6, 4.4 * d), (0., 7. * d), (2.6, 4.4 * d)]);
                path(&[(4.4 * d, -2.6), (7. * d, 0.), (4.4 * d, 2.6)]);
            }
        }
        Rotate => {
            p.add(Shape::line(
                (0..=20)
                    .map(|i| c + egui::Vec2::angled(-2.52 + i as f32 * 0.26) * 6.3)
                    .collect(),
                pen,
            ));
            path(&[(-6., -7.5), (-5.3, -3.), (-1., -4.)]);
        }
        Scale => {
            frame(10., 10.);
            for (x, y) in [(-5., -5.), (5., -5.), (-5., 5.), (5., 5.)] {
                p.rect_filled(Rect::from_center_size(at(x, y), vec2(4., 4.)), 1., color);
            }
        }
        Grid => {
            frame(14., 14.);
            for d in [-2.4, 2.4] {
                line(d, 7., d, -7.);
                line(7., d, -7., d);
            }
        }
        Snap => {
            path(&[
                (-6., -6.),
                (-6., 2.),
                (-4., 5.),
                (0., 6.),
                (4., 5.),
                (6., 2.),
                (6., -6.),
                (2.5, -6.),
                (2.5, 1.5),
                (0., 3.),
                (-2.5, 1.5),
                (-2.5, -6.),
                (-6., -6.),
            ]);
        }
        Camera => {
            path(&[
                (-7., -4.),
                (-3., -4.),
                (-2., -6.),
                (2., -6.),
                (3., -4.),
                (7., -4.),
                (7., 5.5),
                (-7., 5.5),
                (-7., -4.),
            ]);
            p.circle_stroke(at(0., 0.7), 3., pen);
        }
        Play => {
            p.add(Shape::convex_polygon(
                vec![at(-4.5, -6.), at(6., 0.), at(-4.5, 6.)],
                color,
                Stroke::NONE,
            ));
        }
        Stop => {
            p.rect_filled(Rect::from_center_size(c, vec2(11., 11.)), 2., color);
        }
        Left | Right | Footer => {
            frame(15., 13.);
            if matches!(m, Footer) {
                line(-7., 2., 7., 2.);
            } else {
                let x = if matches!(m, Left) { -2. } else { 2. };
                line(x, -6., x, 6.);
            }
        }
        Settings => {
            for (y, x) in [(-5., 3.), (0., -3.), (5., 1.)] {
                line(-7., y, x - 2., y);
                line(x + 2., y, 7., y);
                p.circle_stroke(at(x, y), 1.8, pen);
            }
        }
        Map => {
            path(&[
                (-7., -5.),
                (-2., -7.),
                (3., -5.),
                (7., -7.),
                (7., 5.),
                (3., 7.),
                (-2., 5.),
                (-7., 7.),
                (-7., -5.),
            ]);
            line(-2., -7., -2., 5.);
            line(3., -5., 3., 7.);
        }
        Undo | Redo => {
            let s = if matches!(m, Undo) { 1. } else { -1. };
            path(&[(-3. * s, -7.), (-7. * s, -3.), (-3. * s, 1.)]);
            path(&[
                (-7. * s, -3.),
                (2. * s, -3.),
                (5. * s, -2.),
                (6. * s, 1.),
                (5. * s, 4.),
                (2. * s, 5.),
                (-2. * s, 5.),
            ]);
        }
        Save => {
            path(&[
                (-6., -6.),
                (3., -6.),
                (6., -3.),
                (6., 6.),
                (-6., 6.),
                (-6., -6.),
            ]);
            path(&[(-3., 6.), (-3., 1.), (3., 1.), (3., 6.)]);
            line(-2., -6., -2., -2.5);
        }
        Eye | Hidden => {
            path(&[
                (-7., 0.),
                (-3.5, -3.3),
                (0., -4.),
                (3.5, -3.3),
                (7., 0.),
                (3.5, 3.3),
                (0., 4.),
                (-3.5, 3.3),
                (-7., 0.),
            ]);
            ring(1.85);
            if matches!(m, Hidden) {
                line(-6., -6., 6., 6.);
            }
        }
        Box | Solid => {
            let shape = vec![
                at(0., -7.),
                at(6., -3.5),
                at(6., 3.5),
                at(0., 7.),
                at(-6., 3.5),
                at(-6., -3.5),
            ];
            p.add(Shape::convex_polygon(
                shape,
                if matches!(m, Solid) {
                    color.gamma_multiply(0.35)
                } else {
                    Color32::TRANSPARENT
                },
                pen,
            ));
            path(&[(-6., -3.5), (0., 0.), (6., -3.5)]);
            line(0., 0., 0., 6.5);
        }
        Globe => {
            ring(6.7);
            line(-6., 0., 6., 0.);
            path(&[
                (0., -6.),
                (-2., -2.),
                (-2., 2.),
                (0., 6.),
                (2., 2.),
                (2., -2.),
                (0., -6.),
            ]);
        }
        Door => {
            frame(10., 14.);
            p.circle_filled(at(2., 1.), 1., color);
        }
        Light => {
            ring(3.5);
            for i in 0..8 {
                let d = egui::Vec2::angled(i as f32 * std::f32::consts::FRAC_PI_4);
                p.line_segment([c + d * 5.5, c + d * 7.], pen);
            }
        }
        Flag => path(&[(-4., 7.), (-4., -7.), (6., -4.), (-4., 0.)]),
        Pin => {
            p.circle_stroke(at(0., -2.), 4., pen);
            line(0., 2., 0., 7.);
        }
        Trigger => path(&[(0., -7.), (6., 0.), (0., 7.), (-6., 0.), (0., -7.)]),
        Search => {
            p.circle_stroke(at(-1.5, -1.5), 4.8, pen);
            line(2., 2., 6., 6.);
        }
        Project => path(&[
            (-7., 5.),
            (-7., -6.),
            (-2., -6.),
            (0., -4.),
            (7., -4.),
            (7., 5.),
            (-7., 5.),
            (-7., -2.),
            (7., -2.),
        ]),
        Library => {
            frame(14., 14.);
            line(-7., 0., 7., 0.);
            line(0., -7., 0., 7.);
        }
        Chart => {
            line(-5., 1., -5., 6.);
            line(0., -6., 0., 6.);
            line(5., -2., 5., 6.);
        }
        Terminal => {
            path(&[(-6., -5.), (-1., 0.), (-6., 5.)]);
            line(0., 5., 6., 5.);
        }
        Lens => {
            ring(7.);
            ring(3.);
        }
    }
}

pub fn logo(ui: &mut Ui, title: bool) {
    let (r, _) = ui.allocate_exact_size(vec2(if title { 100. } else { 27. }, 27.), Sense::hover());
    let p = ui.painter();
    let c = pos2(r.left() + 11., r.center().y);
    for s in [1., -1.] {
        let q = |x: f32, y: f32| c + vec2(x * s, y * s);
        p.add(Shape::convex_polygon(
            vec![q(-11., -8.), q(-5., -8.), q(0.5, 0.), q(-5., 0.)],
            theme::ACCENT,
            Stroke::NONE,
        ));
        p.add(Shape::convex_polygon(
            vec![q(-5., 0.), q(0.5, 0.), q(-5., 8.), q(-11., 8.)],
            theme::ACCENT.gamma_multiply(0.72),
            Stroke::NONE,
        ));
    }
    if title {
        p.text(
            r.left_center() + vec2(31., 0.),
            Align2::LEFT_CENTER,
            "XSOURCE",
            FontId::proportional(14.5),
            theme::TEXT_PRIMARY,
        );
    }
}

pub fn action(ui: &mut Ui, icon: Mark, text: &str, on: bool, hint: &str) -> Response {
    let extra = if text.is_empty() {
        0.
    } else {
        ui.painter()
            .layout_no_wrap(text.into(), FontId::proportional(13.), theme::TEXT_PRIMARY)
            .size()
            .x
            + 6.
    };
    let (r, resp) = ui.allocate_exact_size(vec2(31. + extra, 28.), Sense::click());
    let theme_color = if on {
        theme::ACCENT
    } else if resp.hovered() {
        Color32::WHITE
    } else {
        theme::TEXT_PRIMARY
    };
    let color = if ui.is_enabled() {
        theme_color
    } else {
        theme::TEXT_MUTED.gamma_multiply(0.45)
    };
    if on || resp.hovered() {
        ui.painter().rect_filled(
            r,
            4.,
            if on {
                theme::SELECTED
            } else {
                crate::glass::HOVER
            },
        );
    }
    paint(ui.painter(), r.left_center() + vec2(15.5, 0.), icon, color);
    if !text.is_empty() {
        ui.painter().text(
            r.left_center() + vec2(29., 0.),
            Align2::LEFT_CENTER,
            text,
            FontId::proportional(13.),
            color,
        );
    }
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), hint));
    resp.on_hover_text(hint)
}

pub fn tab<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, choice: T, text: &str) {
    let on = *value == choice;
    let resp = ui.selectable_label(on, text);
    if on {
        let r = resp.rect;
        ui.painter()
            .hline(r.x_range(), r.bottom() + 3., Stroke::new(2., theme::ACCENT));
    }
    if resp.clicked() {
        *value = choice;
    }
}
