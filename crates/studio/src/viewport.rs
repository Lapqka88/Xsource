//! 3D viewport camera controls, ray picking, transform gizmos and overlays.
use crate::{commands::SceneSnapshot, editor::StudioApp, theme};
use eframe::egui::{
    self, Align2, Color32, FontId, Key, Painter, Pos2, Rect, Stroke, Ui, Vec2 as EguiVec2,
};
use std::f32::consts::TAU;
use xsource::{Camera, Kind, Mat4, Scene, Vec2, Vec3, rotation};

const AXIS_X: Color32 = Color32::from_rgb(0xe0, 0x4f, 0x4f);
const AXIS_Y: Color32 = Color32::from_rgb(0x4f, 0xc1, 0x6e);
const AXIS_Z: Color32 = Color32::from_rgb(0x4d, 0x8f, 0xe0);
const AXIS_HOT: Color32 = Color32::from_rgb(0xff, 0xd1, 0x66);
const AXIS_COLORS: [Color32; 3] = [AXIS_X, AXIS_Y, AXIS_Z];
const AXIS_DIRS: [Vec3; 3] = [Vec3::X, Vec3::Y, Vec3::Z];

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Tool {
    Select,
    #[default]
    Move,
    Rotate,
    Scale,
}

impl Tool {
    pub fn title(self) -> &'static str {
        match self {
            Self::Select => "Выбор",
            Self::Move => "Перемещение",
            Self::Rotate => "Вращение",
            Self::Scale => "Масштаб",
        }
    }
}

#[derive(Default)]
pub struct GizmoState {
    pub active_axis: Option<usize>,
    pub hovered_axis: Option<usize>,
    pub tool: Tool,
    pub start_pos: Vec3,
    pub start_angles: Vec3,
    pub start_scale: Vec3,
    pub start_param: f32,
    pub start_pointer: Pos2,
    pub start_snap: Option<SceneSnapshot>,
    pub delta_label: Option<String>,
    pub was_dragging: bool,
}

pub fn project(vp: Mat4, rect: Rect, world: Vec3) -> Option<Pos2> {
    let clip = vp * world.extend(1.0);
    if clip.w <= 0.01 {
        return None;
    }
    let ndc = clip.truncate() / clip.w;
    if !ndc.is_finite() {
        return None;
    }
    Some(Pos2::new(
        rect.left() + (ndc.x * 0.5 + 0.5) * rect.width(),
        rect.top() + (0.5 - ndc.y * 0.5) * rect.height(),
    ))
}

pub fn screen_ray(camera: &Camera, rect: Rect, pos: Pos2) -> (Vec3, Vec3) {
    let nx = (pos.x - rect.left()) / rect.width().max(1.0) * 2.0 - 1.0;
    let ny = 1.0 - (pos.y - rect.top()) / rect.height().max(1.0) * 2.0;
    let aspect = rect.width().max(1.0) / rect.height().max(1.0);
    (camera.pos, camera.ray(Vec2::new(nx, ny), aspect))
}

fn axis_param(origin: Vec3, axis_dir: Vec3, ray_origin: Vec3, ray_dir: Vec3) -> Option<f32> {
    let w0 = origin - ray_origin;
    let b = axis_dir.dot(ray_dir);
    let d = axis_dir.dot(w0);
    let e = ray_dir.dot(w0);
    let denom = 1.0 - b * b;
    if denom.abs() < 1e-4 {
        return None;
    }
    Some((b * e - d) / denom)
}

fn dist_to_segment(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let len_sq = ab.length_sq();
    if len_sq < 1e-4 {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / len_sq).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

fn snap_value(value: f32, step: Option<f32>) -> f32 {
    match step {
        Some(s) if s > 0.0 => (value / s).round() * s,
        _ => value,
    }
}

pub fn show(app: &mut StudioApp, ui: &mut Ui, dt: f32) {
    let avail = ui.available_size();
    let size_pt = egui::vec2(avail.x.max(64.0), avail.y.max(64.0));
    let (rect, response) = ui.allocate_exact_size(size_pt, egui::Sense::click_and_drag());

    let ctx = ui.ctx().clone();
    let ppp = ctx.pixels_per_point();
    let px_w = (rect.width() * ppp).round().clamp(64.0, 8192.0) as u32;
    let px_h = (rect.height() * ppp).round().clamp(64.0, 8192.0) as u32;
    if app
        .renderer
        .resize_scaled([px_w, px_h], app.options.upscale)
    {
        app.render_state
            .renderer
            .write()
            .update_egui_texture_from_wgpu_texture(
                &app.render_state.device,
                app.renderer.view(),
                wgpu::FilterMode::Linear,
                app.tex_id,
            );
    }

    let aspect = rect.width().max(1.0) / rect.height().max(1.0);
    if !app.playing {
        handle_camera_and_gizmo(app, ui, rect, &response, dt);
    }

    app.ensure_gpu_upload();
    let active_cam = app.active_camera();
    app.options.time = app.start_time.elapsed().as_secs_f32();
    app.stats = app.renderer.draw(&app.scene, &active_cam, app.options);

    let painter = ui.painter_at(rect);
    painter.image(
        app.tex_id,
        rect,
        Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
        Color32::WHITE,
    );

    let vp = active_cam.matrix(aspect);
    if !app.playing {
        draw_entity_markers(&painter, vp, rect, &app.scene, app.options.selected);
        if let Some(sel) = app.options.selected
            && sel < app.scene.entities.len()
            && app.gizmo.tool != Tool::Select
        {
            draw_gizmo(&painter, vp, rect, &active_cam, &app.scene, sel, &app.gizmo);
        }
        draw_axis_compass(&painter, rect, &active_cam);
        if let Some(label) = &app.gizmo.delta_label
            && let Some(pos) = ctx.pointer_hover_pos()
        {
            draw_badge(&painter, pos + egui::vec2(16.0, -24.0), label);
        }
    } else {
        draw_play_overlay(&painter, rect, app.sim.as_ref());
    }

    draw_telemetry(app, &painter, rect);
}

fn handle_camera_and_gizmo(
    app: &mut StudioApp,
    ui: &Ui,
    rect: Rect,
    response: &egui::Response,
    dt: f32,
) {
    let ctx = ui.ctx();
    let hovered = response.hovered();
    let pointer_pos = ctx.pointer_hover_pos();
    let rmb_down = ctx.input(|i| i.pointer.secondary_down());
    let mmb_down = ctx.input(|i| i.pointer.middle_down());
    let lmb_down = ctx.input(|i| i.pointer.primary_down());
    let lmb_pressed = ctx.input(|i| i.pointer.primary_pressed());
    let lmb_released = ctx.input(|i| i.pointer.primary_released());
    let alt_down = ctx.input(|i| i.modifiers.alt);
    let shift_down = ctx.input(|i| i.modifiers.shift);
    let scroll = ctx.input(|i| i.smooth_scroll_delta.y);
    let drag_delta = ctx.input(|i| i.pointer.delta());

    // RMB fly camera
    let flying = rmb_down && (hovered || response.dragged_by(egui::PointerButton::Secondary));
    if flying {
        app.scene.camera.yaw -= drag_delta.x * 0.22;
        app.scene.camera.pitch = (app.scene.camera.pitch + drag_delta.y * 0.22).clamp(-89.5, 89.5);
        if scroll.abs() > 0.01 {
            app.fly_speed = (app.fly_speed * (1.0 + scroll * 0.002)).clamp(40.0, 4000.0);
        }
        let move_dt = dt.min(0.05);
        let speed = app.fly_speed * if shift_down { 3.0 } else { 1.0 };
        let fwd = app.scene.camera.forward();
        let right = app.scene.camera.right();
        let mut vel = Vec3::ZERO;
        ctx.input(|i| {
            if i.key_down(Key::W) {
                vel += fwd;
            }
            if i.key_down(Key::S) {
                vel -= fwd;
            }
            if i.key_down(Key::D) {
                vel += right;
            }
            if i.key_down(Key::A) {
                vel -= right;
            }
            if i.key_down(Key::E) || i.key_down(Key::Space) {
                vel += Vec3::Z;
            }
            if i.key_down(Key::Q) || i.modifiers.ctrl {
                vel -= Vec3::Z;
            }
        });
        if vel.length_squared() > 0.0 {
            app.scene.camera.pos += vel.normalize() * (speed * move_dt);
        }
        ctx.request_repaint();
    } else if (mmb_down || (alt_down && lmb_down))
        && (hovered
            || response.dragged_by(egui::PointerButton::Middle)
            || response.dragged_by(egui::PointerButton::Primary))
    {
        let right = app.scene.camera.right();
        let up = right.cross(app.scene.camera.forward()).normalize_or_zero();
        let pan_scale = (app.fly_speed * 0.003).max(0.4);
        app.scene.camera.pos -= right * (drag_delta.x * pan_scale);
        app.scene.camera.pos += up * (drag_delta.y * pan_scale);
        ctx.request_repaint();
    } else if hovered && scroll.abs() > 0.01 {
        let step = scroll * (app.fly_speed * 0.004).max(0.8);
        app.scene.camera.pos += app.scene.camera.forward() * step;
        ctx.request_repaint();
    }

    let vp = app
        .scene
        .camera
        .matrix(rect.width().max(1.0) / rect.height().max(1.0));

    // Update gizmo hover and dragging
    app.gizmo.hovered_axis = None;
    if app.gizmo.active_axis.is_none()
        && !flying
        && app.gizmo.tool != Tool::Select
        && let Some(sel) = app.options.selected
        && let Some(p) = pointer_pos
        && rect.contains(p)
    {
        app.gizmo.hovered_axis = hit_test_gizmo(
            vp,
            rect,
            &app.scene.camera,
            &app.scene,
            sel,
            app.gizmo.tool,
            p,
        );
    }

    if lmb_pressed
        && hovered
        && !alt_down
        && !rmb_down
        && app.gizmo.hovered_axis.is_some()
        && let (Some(axis), Some(sel), Some(p)) =
            (app.gizmo.hovered_axis, app.options.selected, pointer_pos)
    {
        let e = &app.scene.entities[sel];
        let (ro, rd) = screen_ray(&app.scene.camera, rect, p);
        let param = axis_param(e.pos, AXIS_DIRS[axis], ro, rd).unwrap_or(0.0);
        let snap = SceneSnapshot::capture(&app.scene, app.options.selected);
        app.gizmo.active_axis = Some(axis);
        app.gizmo.start_pos = e.pos;
        app.gizmo.start_angles = e.angles;
        app.gizmo.start_scale = e.scale;
        app.gizmo.start_param = param;
        app.gizmo.start_pointer = p;
        app.gizmo.start_snap = Some(snap);
        app.gizmo.was_dragging = true;
    }

    if let (Some(axis), Some(sel)) = (app.gizmo.active_axis, app.options.selected)
        && sel < app.scene.entities.len()
        && lmb_down
        && let Some(p) = pointer_pos
    {
        let (ro, rd) = screen_ray(&app.scene.camera, rect, p);
        match app.gizmo.tool {
            Tool::Move => {
                if let Some(cur) = axis_param(app.gizmo.start_pos, AXIS_DIRS[axis], ro, rd) {
                    let raw = cur - app.gizmo.start_param;
                    let delta = snap_value(raw, app.snap_step);
                    app.scene.entities[sel].pos = app.gizmo.start_pos + AXIS_DIRS[axis] * delta;
                    let name = ["X", "Y", "Z"][axis];
                    app.gizmo.delta_label = Some(format!("d{name}: {delta:+.1}"));
                }
            }
            Tool::Rotate => {
                let raw_deg = (p.x - app.gizmo.start_pointer.x) * 0.45;
                let step = app.snap_step.map(|_| app.angle_snap);
                let delta_deg = snap_value(raw_deg, step);
                let mut angles = app.gizmo.start_angles;
                // Hammer angles: (pitch=Y, yaw=Z, roll=X).
                let idx = match axis {
                    0 => 2, // X axis -> roll
                    1 => 0, // Y axis -> pitch
                    _ => 1, // Z axis -> yaw
                };
                angles[idx] += delta_deg;
                app.scene.entities[sel].angles = angles;
                let name = ["Roll (X)", "Pitch (Y)", "Yaw (Z)"][axis];
                app.gizmo.delta_label = Some(format!("{name}: {delta_deg:+.1} deg"));
            }
            Tool::Scale => {
                if let Some(cur) = axis_param(app.gizmo.start_pos, AXIS_DIRS[axis], ro, rd) {
                    let dist = app.scene.camera.pos.distance(app.gizmo.start_pos).max(16.0);
                    let delta = (cur - app.gizmo.start_param) / (dist * 0.14);
                    let mut scale = app.gizmo.start_scale;
                    scale[axis] = (scale[axis] + delta * scale[axis].abs().max(1.0)).max(0.05);
                    app.scene.entities[sel].scale = scale;
                    let name = ["X", "Y", "Z"][axis];
                    app.gizmo.delta_label = Some(format!("S{name}: {:.2}", scale[axis]));
                }
            }
            Tool::Select => {}
        }
        ctx.request_repaint();
    }

    if lmb_released && app.gizmo.active_axis.is_some() {
        let axis = app.gizmo.active_axis.take().unwrap();
        let changed = app.options.selected.is_some_and(|sel| {
            let e = &app.scene.entities[sel];
            e.pos != app.gizmo.start_pos
                || e.angles != app.gizmo.start_angles
                || e.scale != app.gizmo.start_scale
        });
        if changed && let Some(before) = app.gizmo.start_snap.take() {
            let label = format!("{} ({})", app.gizmo.tool.title(), ["X", "Y", "Z"][axis]);
            app.history.push(label, before);
        } else {
            app.gizmo.start_snap = None;
        }
        app.gizmo.delta_label = None;
    }

    if response.clicked_by(egui::PointerButton::Primary) && !alt_down && !rmb_down {
        if app.gizmo.was_dragging {
            app.gizmo.was_dragging = false;
        } else if let Some(p) = response.interact_pointer_pos() {
            let (origin, dir) = screen_ray(&app.scene.camera, rect, p);
            app.selected = app.scene.pick(origin, dir).map(|(id, _)| id);
            app.options.selected = app.selected;
            ctx.request_repaint();
        }
    } else if lmb_released && app.gizmo.active_axis.is_none() {
        app.gizmo.was_dragging = false;
    }
}

fn hit_test_gizmo(
    vp: Mat4,
    rect: Rect,
    camera: &Camera,
    scene: &Scene,
    sel: usize,
    tool: Tool,
    pointer: Pos2,
) -> Option<usize> {
    let e = scene.entities.get(sel)?;
    let origin = project(vp, rect, e.pos)?;
    let len = (camera.pos.distance(e.pos) * 0.14).max(16.0);
    let mut best = (10.0_f32, None);

    match tool {
        Tool::Move | Tool::Scale => {
            for (i, dir) in AXIS_DIRS.into_iter().enumerate() {
                if let Some(tip) = project(vp, rect, e.pos + dir * len) {
                    let d = dist_to_segment(pointer, origin, tip);
                    if d < best.0 {
                        best = (d, Some(i));
                    }
                }
            }
        }
        Tool::Rotate => {
            let radius = len * 0.85;
            for (i, normal) in AXIS_DIRS.into_iter().enumerate() {
                let u = normal.any_orthonormal_vector();
                let v = normal.cross(u);
                let mut prev = None;
                for step in 0..=36 {
                    let ang = step as f32 / 36.0 * TAU;
                    let wp = e.pos + (u * ang.cos() + v * ang.sin()) * radius;
                    let cur = project(vp, rect, wp);
                    if let (Some(a), Some(b)) = (prev, cur) {
                        let d = dist_to_segment(pointer, a, b);
                        if d < best.0 {
                            best = (d, Some(i));
                        }
                    }
                    prev = cur;
                }
            }
        }
        Tool::Select => {}
    }
    best.1
}

fn draw_entity_markers(
    painter: &Painter,
    vp: Mat4,
    rect: Rect,
    scene: &Scene,
    selected: Option<usize>,
) {
    for (id, e) in scene.entities.iter().enumerate() {
        if e.hidden && Some(id) != selected {
            continue;
        }
        let is_sel = Some(id) == selected;
        match e.kind {
            Kind::Light => {
                if let Some(p) = project(vp, rect, e.pos)
                    && rect.contains(p)
                {
                    let c = Color32::from_rgb(
                        (e.tint.x * 255.0).clamp(0.0, 255.0) as u8,
                        (e.tint.y * 255.0).clamp(0.0, 255.0) as u8,
                        (e.tint.z * 255.0).clamp(0.0, 255.0) as u8,
                    );
                    let r = if is_sel { 8.0 } else { 5.5 };
                    painter.circle_filled(p, r * 0.55, c);
                    painter.circle_stroke(
                        p,
                        r,
                        Stroke::new(
                            if is_sel { 2.0 } else { 1.2 },
                            if is_sel { AXIS_HOT } else { c },
                        ),
                    );
                    for i in 0..8 {
                        let a = i as f32 * TAU / 8.0;
                        let dir = EguiVec2::new(a.cos(), a.sin());
                        painter.line_segment(
                            [p + dir * (r + 2.0), p + dir * (r + 6.0)],
                            Stroke::new(1.0, c),
                        );
                    }
                }
                if is_sel {
                    draw_wire_sphere(
                        painter,
                        vp,
                        rect,
                        e.pos,
                        e.power.clamp(32.0, 1024.0),
                        Color32::from_rgba_unmultiplied(246, 198, 69, 95),
                    );
                }
            }
            Kind::Spawn => {
                if let Some(p) = project(vp, rect, e.pos + Vec3::Z * 16.0)
                    && rect.contains(p)
                {
                    let color = if is_sel {
                        AXIS_HOT
                    } else {
                        theme::kind_color(Kind::Spawn)
                    };
                    let s = if is_sel { 9.0 } else { 7.0 };
                    let pts = vec![
                        p + egui::vec2(0.0, -s),
                        p + egui::vec2(s, 0.0),
                        p + egui::vec2(0.0, s),
                        p + egui::vec2(-s, 0.0),
                    ];
                    painter.add(egui::Shape::closed_line(pts, Stroke::new(1.8, color)));
                    let fwd = rotation(e.angles) * Vec3::X;
                    if let Some(q) = project(vp, rect, e.pos + Vec3::Z * 16.0 + fwd * 48.0) {
                        painter.line_segment([p, q], Stroke::new(2.0, color));
                    }
                }
            }
            Kind::Trigger => {
                let b = scene.bounds(e);
                let color = if is_sel {
                    AXIS_HOT
                } else {
                    Color32::from_rgba_unmultiplied(0xd9, 0x82, 0x2b, 120)
                };
                draw_wire_box(
                    painter,
                    vp,
                    rect,
                    b.min,
                    b.max,
                    Stroke::new(if is_sel { 2.0 } else { 1.0 }, color),
                );
            }
            Kind::Point if e.mesh.is_none() => {
                if let Some(p) = project(vp, rect, e.pos)
                    && rect.contains(p)
                {
                    let color = if is_sel {
                        AXIS_HOT
                    } else {
                        theme::kind_color(Kind::Point)
                    };
                    let r = if is_sel { 6.5 } else { 4.0 };
                    painter.line_segment(
                        [p - egui::vec2(r, 0.0), p + egui::vec2(r, 0.0)],
                        Stroke::new(1.4, color),
                    );
                    painter.line_segment(
                        [p - egui::vec2(0.0, r), p + egui::vec2(0.0, r)],
                        Stroke::new(1.4, color),
                    );
                }
            }
            _ => {}
        }
    }
}

fn draw_wire_box(painter: &Painter, vp: Mat4, rect: Rect, min: Vec3, max: Vec3, stroke: Stroke) {
    let corners = [
        Vec3::new(min.x, min.y, min.z),
        Vec3::new(max.x, min.y, min.z),
        Vec3::new(max.x, max.y, min.z),
        Vec3::new(min.x, max.y, min.z),
        Vec3::new(min.x, min.y, max.z),
        Vec3::new(max.x, min.y, max.z),
        Vec3::new(max.x, max.y, max.z),
        Vec3::new(min.x, max.y, max.z),
    ];
    let edges = [
        (0, 1),
        (1, 2),
        (2, 3),
        (3, 0),
        (4, 5),
        (5, 6),
        (6, 7),
        (7, 4),
        (0, 4),
        (1, 5),
        (2, 6),
        (3, 7),
    ];
    for (a, b) in edges {
        if let (Some(p), Some(q)) = (project(vp, rect, corners[a]), project(vp, rect, corners[b])) {
            painter.line_segment([p, q], stroke);
        }
    }
}

fn draw_wire_sphere(
    painter: &Painter,
    vp: Mat4,
    rect: Rect,
    center: Vec3,
    radius: f32,
    color: Color32,
) {
    let stroke = Stroke::new(1.0, color);
    for normal in AXIS_DIRS {
        let u = normal.any_orthonormal_vector();
        let v = normal.cross(u);
        let mut prev = None;
        for step in 0..=32 {
            let ang = step as f32 / 32.0 * TAU;
            let cur = project(vp, rect, center + (u * ang.cos() + v * ang.sin()) * radius);
            if let (Some(a), Some(b)) = (prev, cur) {
                painter.line_segment([a, b], stroke);
            }
            prev = cur;
        }
    }
}

fn draw_gizmo(
    painter: &Painter,
    vp: Mat4,
    rect: Rect,
    camera: &Camera,
    scene: &Scene,
    sel: usize,
    gizmo: &GizmoState,
) {
    let Some(e) = scene.entities.get(sel) else {
        return;
    };
    let Some(origin) = project(vp, rect, e.pos) else {
        return;
    };
    let len = (camera.pos.distance(e.pos) * 0.14).max(16.0);
    let active = gizmo.active_axis.or(gizmo.hovered_axis);

    match gizmo.tool {
        Tool::Move => {
            for (i, dir) in AXIS_DIRS.into_iter().enumerate() {
                let Some(tip) = project(vp, rect, e.pos + dir * len) else {
                    continue;
                };
                let color = if active == Some(i) {
                    AXIS_HOT
                } else {
                    AXIS_COLORS[i]
                };
                let width = if active == Some(i) { 3.2 } else { 2.4 };
                painter.line_segment([origin, tip], Stroke::new(width, color));
                let v = (tip - origin).normalized();
                if v.is_finite() {
                    let perp = EguiVec2::new(-v.y, v.x);
                    let arrow = vec![
                        tip + v * 6.0,
                        tip - v * 6.0 + perp * 4.5,
                        tip - v * 6.0 - perp * 4.5,
                    ];
                    painter.add(egui::Shape::convex_polygon(arrow, color, Stroke::NONE));
                }
            }
            painter.circle_filled(origin, 4.0, Color32::WHITE);
        }
        Tool::Rotate => {
            let radius = len * 0.85;
            for (i, normal) in AXIS_DIRS.into_iter().enumerate() {
                let u = normal.any_orthonormal_vector();
                let v = normal.cross(u);
                let color = if active == Some(i) {
                    AXIS_HOT
                } else {
                    AXIS_COLORS[i]
                };
                let stroke = Stroke::new(if active == Some(i) { 3.0 } else { 1.8 }, color);
                let mut prev = None;
                for step in 0..=40 {
                    let ang = step as f32 / 40.0 * TAU;
                    let cur = project(vp, rect, e.pos + (u * ang.cos() + v * ang.sin()) * radius);
                    if let (Some(a), Some(b)) = (prev, cur) {
                        painter.line_segment([a, b], stroke);
                    }
                    prev = cur;
                }
            }
        }
        Tool::Scale => {
            for (i, dir) in AXIS_DIRS.into_iter().enumerate() {
                let Some(tip) = project(vp, rect, e.pos + dir * len) else {
                    continue;
                };
                let color = if active == Some(i) {
                    AXIS_HOT
                } else {
                    AXIS_COLORS[i]
                };
                let width = if active == Some(i) { 3.2 } else { 2.4 };
                painter.line_segment([origin, tip], Stroke::new(width, color));
                let box_rect = Rect::from_center_size(tip, EguiVec2::splat(8.0));
                painter.rect_filled(box_rect, 1.0, color);
            }
            painter.rect_filled(
                Rect::from_center_size(origin, EguiVec2::splat(7.0)),
                1.0,
                Color32::WHITE,
            );
        }
        Tool::Select => {}
    }
}

fn draw_axis_compass(painter: &Painter, rect: Rect, camera: &Camera) {
    let center = Pos2::new(rect.right() - 48.0, rect.top() + 48.0);
    painter.circle_filled(
        center,
        34.0,
        Color32::from_rgba_unmultiplied(18, 22, 27, 190),
    );
    painter.circle_stroke(center, 34.0, Stroke::new(1.0, theme::BORDER));

    let fwd = camera.forward();
    let right = camera.right();
    let up = right.cross(fwd).normalize_or_zero();
    let labels = ["+X", "+Y", "+Z"];
    let mut axes: [(f32, usize); 3] = [
        (AXIS_DIRS[0].dot(fwd), 0),
        (AXIS_DIRS[1].dot(fwd), 1),
        (AXIS_DIRS[2].dot(fwd), 2),
    ];
    axes.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, i) in axes {
        let dir = AXIS_DIRS[i];
        let end = center + EguiVec2::new(dir.dot(right) * 23.0, -dir.dot(up) * 23.0);
        painter.line_segment([center, end], Stroke::new(2.0, AXIS_COLORS[i]));
        painter.text(
            center + EguiVec2::new(dir.dot(right) * 29.0, -dir.dot(up) * 29.0),
            Align2::CENTER_CENTER,
            labels[i],
            FontId::proportional(10.0),
            AXIS_COLORS[i],
        );
    }
}

fn draw_play_overlay(painter: &Painter, rect: Rect, sim: Option<&xsource::sim::Simulation>) {
    let c = rect.center();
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

    let in_cutscene = sim.is_some_and(xsource::sim::Simulation::in_cutscene_camera);
    if !in_cutscene {
        let stroke = Stroke::new(1.6, Color32::from_rgba_unmultiplied(245, 248, 250, 210));
        painter.line_segment([c - egui::vec2(7.0, 0.0), c - egui::vec2(2.0, 0.0)], stroke);
        painter.line_segment([c + egui::vec2(2.0, 0.0), c + egui::vec2(7.0, 0.0)], stroke);
        painter.line_segment([c - egui::vec2(0.0, 7.0), c - egui::vec2(0.0, 2.0)], stroke);
        painter.line_segment([c + egui::vec2(0.0, 2.0), c + egui::vec2(0.0, 7.0)], stroke);
    }

    if let Some(sim) = sim {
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
            let bg =
                Rect::from_center_size(Pos2::new(mx, my), galley.size() + egui::vec2(24.0, 14.0));
            painter.rect_filled(bg, 6.0, Color32::from_rgba_unmultiplied(12, 15, 20, 200));
            painter.rect_stroke(
                bg,
                6.0,
                Stroke::new(1.0, theme::BORDER),
                egui::StrokeKind::Inside,
            );
            painter.galley(bg.min + egui::vec2(12.0, 7.0), galley, fg);
        }

        if !sim.subtitles.is_empty() {
            let mut y = rect.bottom() - if sim.prompt.is_some() { 94.0 } else { 62.0 };
            for sub in sim.subtitles.iter().rev() {
                let text = if let Some(sp) = &sub.speaker {
                    format!("{sp}: {}", sub.text)
                } else {
                    sub.text.clone()
                };
                let galley = painter.layout(
                    text,
                    FontId::proportional(13.0),
                    theme::TEXT_PRIMARY,
                    (rect.width() * 0.72).max(240.0),
                );
                let size = galley.size() + egui::vec2(20.0, 10.0);
                let bg = Rect::from_center_size(Pos2::new(c.x, y - size.y * 0.5), size);
                painter.rect_filled(bg, 5.0, Color32::from_rgba_unmultiplied(12, 15, 20, 210));
                painter.rect_stroke(
                    bg,
                    5.0,
                    Stroke::new(1.0, theme::BORDER),
                    egui::StrokeKind::Inside,
                );
                painter.galley(bg.min + egui::vec2(10.0, 5.0), galley, theme::TEXT_PRIMARY);
                y -= size.y + 6.0;
            }
        }

        if let Some(prompt) = &sim.prompt
            && !in_cutscene
        {
            draw_badge_centered(
                painter,
                Pos2::new(c.x, rect.bottom() - 56.0),
                prompt,
                theme::ACCENT,
            );
        }
        let status = if in_cutscene {
            "Камера сцены  •  Esc — выход"
        } else if sim.noclip {
            "WASD — полёт  •  Пробел/Ctrl — вверх/вниз  •  Shift — быстро  •  E — действие  •  ЛКМ — бросить  •  V — ходьба  •  Esc — выход"
        } else {
            "WASD — ход  •  Пробел — прыжок  •  Shift — бег  •  Ctrl — присед  •  E — действие  •  ЛКМ — бросить  •  V — полёт  •  Esc — выход"
        };
        draw_badge_centered(
            painter,
            Pos2::new(c.x, rect.bottom() - 24.0),
            status,
            theme::BORDER,
        );
    }
}

fn draw_telemetry(app: &StudioApp, painter: &Painter, rect: Rect) {
    let rtx_tag = if app.options.rtx_enabled() && app.renderer.capabilities().ray_tracing {
        "RTX  •  "
    } else {
        ""
    };
    let text = format!(
        "{rtx_tag}{}  •  {:.0} FPS ({:.1} ms)  •  Объекты {}/{}  •  Треуг. {}  •  Вызовы {}  •  {}",
        app.options.upscale.short_label(),
        app.fps,
        app.frame_ms,
        app.stats.visible,
        app.stats.total,
        app.stats.triangles,
        app.stats.draws,
        app.gpu_name
    );
    draw_badge(painter, rect.left_top() + egui::vec2(10.0, 10.0), &text);
}

fn draw_badge(painter: &Painter, pos: Pos2, text: &str) {
    let galley = painter.layout_no_wrap(
        text.to_owned(),
        FontId::proportional(11.5),
        theme::TEXT_PRIMARY,
    );
    let bg = Rect::from_min_size(pos, galley.size() + egui::vec2(14.0, 8.0));
    painter.rect_filled(bg, 4.0, Color32::from_rgba_unmultiplied(18, 22, 27, 200));
    painter.rect_stroke(
        bg,
        4.0,
        Stroke::new(1.0, theme::BORDER),
        egui::StrokeKind::Inside,
    );
    painter.galley(pos + egui::vec2(7.0, 4.0), galley, theme::TEXT_PRIMARY);
}

fn draw_badge_centered(painter: &Painter, center: Pos2, text: &str, border: Color32) {
    let galley = painter.layout_no_wrap(
        text.to_owned(),
        FontId::proportional(12.5),
        theme::TEXT_PRIMARY,
    );
    let size = galley.size() + egui::vec2(18.0, 10.0);
    let bg = Rect::from_center_size(center, size);
    painter.rect_filled(bg, 5.0, Color32::from_rgba_unmultiplied(18, 22, 27, 215));
    painter.rect_stroke(bg, 5.0, Stroke::new(1.0, border), egui::StrokeKind::Inside);
    painter.galley(bg.min + egui::vec2(9.0, 5.0), galley, theme::TEXT_PRIMARY);
}
