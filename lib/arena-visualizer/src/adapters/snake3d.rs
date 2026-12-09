//! Изолированный 3D-адаптер для `Snake3D API` (`DatsNewWay`) с воксельной 3D-графикой и камерой наблюдателя.

use super::{HttpPollMethod, HttpPollSpec, WorldAdapter};
use crate::renderer::Camera2D;
use crate::source::SnapshotEnvelope;
use eframe::egui::{self, Color32, Painter, Pos2, Rect, Shape, Stroke, Vec2 as EguiVec2};
use serde_json::Value;
use std::collections::HashSet;

const OWN_SNAKE_COLOR: Color32 = Color32::from_rgb(65, 235, 135);
const ENEMY_ALIVE_COLOR: Color32 = Color32::from_rgb(235, 85, 95);
const ENEMY_DEAD_COLOR: Color32 = Color32::from_rgb(120, 70, 75);
const FENCE_COLOR: Color32 = Color32::from_rgb(105, 145, 175);

#[derive(Debug, Clone, Copy)]
struct Observer3DState {
    initialized: bool,
    target: [f32; 3],
    yaw: f32,
    pitch: f32,
    zoom: f32,
    follow_snake: Option<usize>,
    show_fences: bool,
    fog_enabled: bool,
    hud_expanded: bool,
    hud_rect: Option<Rect>,
}

impl Default for Observer3DState {
    fn default() -> Self {
        Self {
            initialized: false,
            target: [90.0, 90.0, 30.0],
            yaw: std::f32::consts::FRAC_PI_4,
            pitch: std::f32::consts::FRAC_PI_6,
            zoom: 14.0,
            follow_snake: None,
            show_fences: true,
            fog_enabled: true,
            hud_expanded: true,
            hud_rect: None,
        }
    }
}

impl Observer3DState {
    fn focus_overview(&mut self, map_size: [f32; 3]) {
        self.target = [map_size[0] * 0.5, map_size[1] * 0.5, map_size[2] * 0.5];
        self.yaw = std::f32::consts::FRAC_PI_4;
        self.pitch = std::f32::consts::FRAC_PI_6;
        self.zoom = (460.0 / (map_size[0] + map_size[1]).max(1.0) * 1.4).clamp(1.5, 16.0);
        self.follow_snake = None;
    }

    fn init_smart(&mut self, map_size: [f32; 3], snakes: &[Value]) {
        self.yaw = std::f32::consts::FRAC_PI_4;
        self.pitch = std::f32::consts::FRAC_PI_6;
        for (idx, s) in snakes.iter().enumerate() {
            if s["status"].as_str() != Some("dead")
                && let Some(pos) = Snake3DAdapter::snake_head_pos(s)
            {
                self.target = pos;
                self.zoom = 14.0;
                self.follow_snake = Some(idx);
                self.initialized = true;
                return;
            }
        }
        self.focus_overview(map_size);
        self.initialized = true;
    }
}

/// Предвычисленный базис единичного 3D-куба на экране для быстрого рисования вокселей.
struct VoxelBasis {
    half_x: EguiVec2,
    half_y: EguiVec2,
    half_z: EguiVec2,
    vis_x: f32,
    vis_y: f32,
    vis_z: f32,
}

impl VoxelBasis {
    fn new(state: &Observer3DState) -> Self {
        let (syaw, cyaw) = state.yaw.sin_cos();
        let (spitch, cpitch) = state.pitch.sin_cos();
        let z = state.zoom;

        let project_vec = |vx: f32, vy: f32, vz: f32| -> (EguiVec2, f32) {
            let rx = vx * cyaw - vy * syaw;
            let ry = vx * syaw + vy * cyaw;
            let sx = rx * z;
            let sy = -(-ry * spitch + vz * cpitch) * z;
            // Больший depth = дальше от камеры вглубь экрана (-ry вглубь, +dz ближе к камере)
            let depth = -ry * cpitch - vz * spitch;
            (EguiVec2::new(sx, sy), depth)
        };

        let (ex, dx) = project_vec(1.0, 0.0, 0.0);
        let (ey, dy) = project_vec(0.0, 1.0, 0.0);
        let (ez, dz) = project_vec(0.0, 0.0, 1.0);

        Self {
            half_x: ex * 0.5,
            half_y: ey * 0.5,
            half_z: ez * 0.5,
            vis_x: if dx < 0.0 { 1.0 } else { -1.0 },
            vis_y: if dy < 0.0 { 1.0 } else { -1.0 },
            vis_z: if dz < 0.0 { 1.0 } else { -1.0 },
        }
    }

    fn emit_quad(painter: &Painter, mut pts: Vec<Pos2>, fill: Color32, stroke: Stroke) {
        if pts.len() != 4 {
            return;
        }
        // Проверяем знаковую площадь на экране (в egui Y вниз):
        // вырожденные грани (< 0.5 px^2) пропускаем, обратные (CCW) разворачиваем в CW,
        // чтобы feathering у egui::Shape::convex_polygon никогда не улетал в бесконечность.
        let area2 = (pts[1].x - pts[0].x) * (pts[2].y - pts[0].y)
            - (pts[1].y - pts[0].y) * (pts[2].x - pts[0].x);
        if area2.abs() < 0.5 {
            return;
        }
        if area2 < 0.0 {
            pts.reverse();
        }
        painter.add(Shape::convex_polygon(pts, fill, stroke));
    }

    fn draw_cube(
        &self,
        painter: &Painter,
        center: Pos2,
        scale: f32,
        base_color: Color32,
        edge_color: Option<Color32>,
    ) {
        let hx = self.half_x * scale;
        let hy = self.half_y * scale;
        let hz = self.half_z * scale;

        let c_z = center + hz * self.vis_z;
        let face_z = vec![c_z - hx - hy, c_z + hx - hy, c_z + hx + hy, c_z - hx + hy];

        let c_x = center + hx * self.vis_x;
        let face_x = vec![c_x - hy - hz, c_x + hy - hz, c_x + hy + hz, c_x - hy + hz];

        let c_y = center + hy * self.vis_y;
        let face_y = vec![c_y - hx - hz, c_y + hx - hz, c_y + hx + hz, c_y - hx + hz];

        let stroke = edge_color.map_or(Stroke::NONE, |c| Stroke::new(0.8, c));
        Self::emit_quad(
            painter,
            face_y,
            Snake3DAdapter::scale_color(base_color, 0.62),
            stroke,
        );
        Self::emit_quad(
            painter,
            face_x,
            Snake3DAdapter::scale_color(base_color, 0.80),
            stroke,
        );
        Self::emit_quad(painter, face_z, base_color, stroke);
    }
}

enum DrawPrimitive {
    Cube {
        depth: f32,
        pos: Pos2,
        scale: f32,
        color: Color32,
        edge: Option<Color32>,
        drop_floor: Option<(Pos2, Color32)>,
        label: Option<(String, Color32)>,
    },
    SnakeHead {
        depth: f32,
        pos: Pos2,
        floor_pos: Pos2,
        color: Color32,
        is_own: bool,
        label: Option<String>,
        dir_tip: Option<Pos2>,
    },
}

impl DrawPrimitive {
    fn depth(&self) -> f32 {
        match self {
            DrawPrimitive::Cube { depth, .. } | DrawPrimitive::SnakeHead { depth, .. } => *depth,
        }
    }
}

pub struct Snake3DAdapter;

impl Snake3DAdapter {
    fn parse_vec3(val: &Value) -> Option<[f32; 3]> {
        let arr = val.as_array()?;
        if arr.len() < 3 {
            return None;
        }
        Some([
            arr[0].as_f64()? as f32,
            arr[1].as_f64()? as f32,
            arr[2].as_f64()? as f32,
        ])
    }

    fn parse_ivec3(val: &Value) -> Option<[i64; 3]> {
        let arr = val.as_array()?;
        if arr.len() < 3 {
            return None;
        }
        Some([arr[0].as_i64()?, arr[1].as_i64()?, arr[2].as_i64()?])
    }

    fn z_factor(z: f32, depth: f32) -> f32 {
        let ratio = if depth > 1.0 {
            (z / depth).clamp(0.0, 1.0)
        } else {
            0.5
        };
        0.55 + 0.45 * ratio
    }

    fn scale_color(base: Color32, factor: f32) -> Color32 {
        Color32::from_rgba_unmultiplied(
            (base.r() as f32 * factor).clamp(0.0, 255.0) as u8,
            (base.g() as f32 * factor).clamp(0.0, 255.0) as u8,
            (base.b() as f32 * factor).clamp(0.0, 255.0) as u8,
            base.a(),
        )
    }

    /// Применяет 3D-туман по расстоянию: близкие мандарины ярче, дальние затухают в туман.
    fn apply_distance_fog(base: Color32, dist_3d: f32) -> (Color32, f32) {
        if dist_3d < 16.0 {
            let boost = ((16.0 - dist_3d) / 16.0).clamp(0.0, 1.0) * 0.38;
            let r = (base.r() as f32 + (255.0 - base.r() as f32) * boost).clamp(0.0, 255.0) as u8;
            let g = (base.g() as f32 + (255.0 - base.g() as f32) * boost).clamp(0.0, 255.0) as u8;
            let b = (base.b() as f32 + (255.0 - base.b() as f32) * boost).clamp(0.0, 255.0) as u8;
            return (Color32::from_rgba_unmultiplied(r, g, b, 255), 0.0);
        }
        let t = ((dist_3d - 16.0) / 44.0).clamp(0.0, 1.0);
        let bg = [16.0_f32, 20.0, 28.0];
        let blend = t * 0.78;
        let alpha = 1.0 - t * 0.80;
        let r = (base.r() as f32 * (1.0 - blend) + bg[0] * blend).clamp(0.0, 255.0) as u8;
        let g = (base.g() as f32 * (1.0 - blend) + bg[1] * blend).clamp(0.0, 255.0) as u8;
        let b = (base.b() as f32 * (1.0 - blend) + bg[2] * blend).clamp(0.0, 255.0) as u8;
        let a = (base.a() as f32 * alpha).clamp(22.0, 255.0) as u8;
        (Color32::from_rgba_unmultiplied(r, g, b, a), t)
    }

    /// Проецирует 3D-точку `[x, y, z]` относительно точки наблюдения `state.target`.
    fn project_3d(rect: Rect, state: &Observer3DState, p: [f32; 3]) -> (Pos2, f32) {
        let dx = p[0] - state.target[0];
        let dy = p[1] - state.target[1];
        let dz = p[2] - state.target[2];

        let (syaw, cyaw) = state.yaw.sin_cos();
        let (spitch, cpitch) = state.pitch.sin_cos();

        let rx = dx * cyaw - dy * syaw;
        let ry = dx * syaw + dy * cyaw;

        let screen_x = rect.center().x + rx * state.zoom;
        let screen_y = rect.center().y - (-ry * spitch + dz * cpitch) * state.zoom;
        let depth = -ry * cpitch - dz * spitch;

        (Pos2::new(screen_x, screen_y), depth)
    }

    fn snake_head_pos(snake: &Value) -> Option<[f32; 3]> {
        snake["geometry"]
            .as_array()?
            .first()
            .and_then(Self::parse_vec3)
            .map(|[x, y, z]| [x + 0.5, y + 0.5, z + 0.5])
    }

    fn handle_observer_input(
        ui: &egui::Ui,
        rect: Rect,
        map_size: [f32; 3],
        snakes: &[Value],
        state: &mut Observer3DState,
    ) {
        if !state.initialized {
            state.init_smart(map_size, snakes);
        }

        let (hover_pos, pri_down, sec_down, mid_down, delta, scroll) = ui.input(|i| {
            (
                i.pointer.hover_pos(),
                i.pointer.primary_down(),
                i.pointer.secondary_down(),
                i.pointer.middle_down(),
                i.pointer.delta(),
                i.smooth_scroll_delta.y,
            )
        });

        let wants_kb = ui.ctx().egui_wants_keyboard_input();
        let hovered = hover_pos.is_some_and(|pos| rect.contains(pos));
        let pointer_over_hud = hover_pos
            .zip(state.hud_rect)
            .is_some_and(|(pos, hud)| hud.contains(pos));

        if hovered && !pointer_over_hud {
            if scroll.abs() > 0.1 {
                let factor = (1.0_f32 + scroll * 0.0025).clamp(0.5, 2.0);
                state.zoom = (state.zoom * factor).clamp(0.5, 80.0);
            }

            if delta.length_sq() > 0.0 {
                let shift = ui.input(|i| i.modifiers.shift);
                if sec_down || (pri_down && shift) {
                    state.yaw += delta.x * 0.01;
                    state.pitch = (state.pitch + delta.y * 0.01).clamp(-1.48, 1.48);
                } else if pri_down || mid_down {
                    state.follow_snake = None;
                    let (syaw, cyaw) = state.yaw.sin_cos();
                    let pan_x = -delta.x / state.zoom;
                    let pan_y = delta.y / state.zoom;
                    state.target[0] += pan_x * cyaw + pan_y * syaw;
                    state.target[1] += -pan_x * syaw + pan_y * cyaw;
                }
            }
        }

        if !wants_kb {
            ui.input(|i| {
                let speed = if i.modifiers.shift { 3.5 } else { 1.2 };
                let (syaw, cyaw) = state.yaw.sin_cos();

                let mut moved = false;
                if i.key_down(egui::Key::W) {
                    state.target[0] -= syaw * speed;
                    state.target[1] -= cyaw * speed;
                    moved = true;
                }
                if i.key_down(egui::Key::S) {
                    state.target[0] += syaw * speed;
                    state.target[1] += cyaw * speed;
                    moved = true;
                }
                if i.key_down(egui::Key::D) {
                    state.target[0] += cyaw * speed;
                    state.target[1] -= syaw * speed;
                    moved = true;
                }
                if i.key_down(egui::Key::A) {
                    state.target[0] -= cyaw * speed;
                    state.target[1] += syaw * speed;
                    moved = true;
                }
                if i.key_down(egui::Key::Space) || i.key_down(egui::Key::R) {
                    state.target[2] += speed * 0.7;
                    moved = true;
                }
                if i.key_down(egui::Key::C) || i.key_down(egui::Key::F) {
                    state.target[2] -= speed * 0.7;
                    moved = true;
                }
                if moved {
                    state.follow_snake = None;
                }

                if i.key_down(egui::Key::ArrowLeft) || i.key_down(egui::Key::Q) {
                    state.yaw -= 0.035;
                }
                if i.key_down(egui::Key::ArrowRight) || i.key_down(egui::Key::E) {
                    state.yaw += 0.035;
                }
                if i.key_down(egui::Key::ArrowUp) {
                    state.pitch = (state.pitch + 0.03).clamp(-1.48, 1.48);
                }
                if i.key_down(egui::Key::ArrowDown) {
                    state.pitch = (state.pitch - 0.03).clamp(-1.48, 1.48);
                }

                if i.key_down(egui::Key::Plus) || i.key_down(egui::Key::Equals) {
                    state.zoom = (state.zoom * 1.04).clamp(0.5, 80.0);
                }
                if i.key_down(egui::Key::Minus) {
                    state.zoom = (state.zoom / 1.04).clamp(0.5, 80.0);
                }

                for (idx, key) in [egui::Key::Num1, egui::Key::Num2, egui::Key::Num3]
                    .into_iter()
                    .enumerate()
                {
                    if i.key_pressed(key) && idx < snakes.len() {
                        state.follow_snake = Some(idx);
                        if let Some(pos) = Self::snake_head_pos(&snakes[idx]) {
                            state.target = pos;
                        }
                    }
                }
                if i.key_pressed(egui::Key::Num0) {
                    state.focus_overview(map_size);
                }
            });
        }

        if let Some(idx) = state.follow_snake
            && let Some(snake) = snakes.get(idx)
            && let Some(pos) = Self::snake_head_pos(snake)
        {
            state.target = pos;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn push_snake_primitives(
        primitives: &mut Vec<DrawPrimitive>,
        rect: Rect,
        state: &Observer3DState,
        geometry: &[Value],
        depth_max: f32,
        base_color: Color32,
        is_own: bool,
        label: Option<String>,
        dir_vec: Option<[f32; 3]>,
    ) {
        let mut head_xyz = None;
        let mut head_screen = None;
        let edge_col = if state.zoom >= 6.0 {
            Some(Color32::from_rgba_unmultiplied(15, 22, 30, 180))
        } else {
            None
        };

        for (i, node) in geometry.iter().enumerate() {
            if let Some([x, y, z]) = Self::parse_vec3(node) {
                let p = [x + 0.5, y + 0.5, z + 0.5];
                let (pos, d) = Self::project_3d(rect, state, p);
                if i == 0 {
                    head_xyz = Some(p);
                    head_screen = Some((pos, d));
                }
                let seg_col = Self::scale_color(base_color, Self::z_factor(z, depth_max));
                if rect.expand(state.zoom * 2.0).contains(pos) {
                    primitives.push(DrawPrimitive::Cube {
                        depth: d,
                        pos,
                        scale: if i == 0 { 0.98 } else { 0.88 },
                        color: seg_col,
                        edge: if i == 0 {
                            Some(Color32::WHITE)
                        } else {
                            edge_col
                        },
                        drop_floor: None,
                        label: None,
                    });
                }
            }
        }

        if let (Some(head_p), Some((head_pos, head_d))) = (head_xyz, head_screen) {
            let (floor_pos, _) = Self::project_3d(rect, state, [head_p[0], head_p[1], 0.0]);
            let dir_tip = dir_vec.and_then(|dv| {
                if dv[0] == 0.0 && dv[1] == 0.0 && dv[2] == 0.0 {
                    None
                } else {
                    let tip_p = [
                        head_p[0] + dv[0] * 2.4,
                        head_p[1] + dv[1] * 2.4,
                        head_p[2] + dv[2] * 2.4,
                    ];
                    Some(Self::project_3d(rect, state, tip_p).0)
                }
            });
            primitives.push(DrawPrimitive::SnakeHead {
                depth: head_d - 0.15,
                pos: head_pos,
                floor_pos,
                color: base_color,
                is_own,
                label,
                dir_tip,
            });
        }
    }

    fn resolve_snake_target_info(
        snap: &SnapshotEnvelope,
        snake: &Value,
        golden_set: &HashSet<[i64; 3]>,
        suspicious_set: &HashSet<[i64; 3]>,
    ) -> Option<([i64; 3], i64, &'static str, usize, usize)> {
        let sid = snake["id"].as_str().unwrap_or("");
        let head = snake["geometry"]
            .as_array()?
            .first()
            .and_then(Self::parse_ivec3)?;
        let cur_dir = Self::parse_ivec3(&snake["direction"])
            .filter(|&d| d != [0, 0, 0])
            .or_else(|| Self::parse_ivec3(&snake["oldDirection"]).filter(|&d| d != [0, 0, 0]));

        let (target_ci, steps, turns) = if let Some(bot_path) =
            snap.world_state["bot_paths"][sid].as_array()
            && !bot_path.is_empty()
        {
            let pts: Vec<[i64; 3]> = bot_path.iter().filter_map(Self::parse_ivec3).collect();
            let last = *pts.last()?;
            let mut prev = head;
            let mut prev_dir = cur_dir;
            let mut turns = 0_usize;
            for &p in &pts {
                let d = [p[0] - prev[0], p[1] - prev[1], p[2] - prev[2]];
                if let Some(pd) = prev_dir
                    && d != [0, 0, 0]
                    && d != pd
                {
                    turns += 1;
                }
                if d != [0, 0, 0] {
                    prev_dir = Some(d);
                }
                prev = p;
            }
            (last, pts.len(), turns)
        } else {
            let food_arr = snap.world_state["food"].as_array()?;
            let mut best: Option<([i64; 3], i64)> = None;
            for item in food_arr {
                if let Some(ci) = Self::parse_ivec3(&item["c"])
                    && !suspicious_set.contains(&ci)
                {
                    let dist =
                        (ci[0] - head[0]).abs() + (ci[1] - head[1]).abs() + (ci[2] - head[2]).abs();
                    if best.is_none_or(|(_, bd)| dist < bd) {
                        best = Some((ci, dist));
                    }
                }
            }
            let (ci, dist) = best?;
            let axes = usize::from(ci[0] != head[0])
                + usize::from(ci[1] != head[1])
                + usize::from(ci[2] != head[2]);
            (ci, dist as usize, axes.saturating_sub(1))
        };

        let pts = snap.world_state["food"]
            .as_array()
            .and_then(|arr| {
                arr.iter().find_map(|item| {
                    (Self::parse_ivec3(&item["c"]) == Some(target_ci))
                        .then(|| item["points"].as_i64().unwrap_or(0))
                })
            })
            .unwrap_or(0);

        let kind = if golden_set.contains(&target_ci) {
            "G"
        } else if suspicious_set.contains(&target_ci) {
            "?"
        } else {
            ""
        };
        Some((target_ci, pts, kind, steps, turns))
    }

    #[allow(clippy::too_many_arguments)]
    fn render_inner_hud(
        ui: &egui::Ui,
        rect: Rect,
        map_size: [f32; 3],
        snap: &SnapshotEnvelope,
        snakes: &[Value],
        enemy_count: usize,
        food_count: usize,
        golden_set: &HashSet<[i64; 3]>,
        suspicious_set: &HashSet<[i64; 3]>,
        state: &mut Observer3DState,
    ) {
        let team = snap.world_state["name"].as_str().unwrap_or(&snap.seed);
        let points = snap.world_state["points"].as_i64().unwrap_or(0);
        let turn = snap.world_state["turn"].as_u64().unwrap_or(snap.tick);
        let remain = snap.world_state["tickRemainMs"].as_u64().unwrap_or(0);

        let area_resp = egui::Area::new(egui::Id::new("snake3d_inner_hud"))
            .fixed_pos(rect.min + EguiVec2::new(10.0, 10.0))
            .constrain_to(rect)
            .show(ui.ctx(), |ui| {
                egui::Frame::window(ui.style())
                    .fill(Color32::from_rgba_unmultiplied(18, 24, 34, 215))
                    .stroke(Stroke::new(1.0, Color32::from_rgb(70, 110, 150)))
                    .show(ui, |ui| {
                        ui.set_max_width(590.0);
                        ui.horizontal(|ui| {
                            ui.strong(format!("Snake3D | {team}"));
                            ui.label(format!("Pts: {points} | T:{turn} ({remain}ms)"));
                            let toggle = if state.hud_expanded { "−" } else { "+" };
                            if ui.small_button(toggle).clicked() {
                                state.hud_expanded = !state.hud_expanded;
                            }
                        });

                        if !state.hud_expanded {
                            return;
                        }

                        ui.label(format!(
                            "Карта: {}×{}×{} | Враги: {enemy_count} | Мандарины: {food_count} | Зум: {:.1}px/тайл",
                            map_size[0] as i64,
                            map_size[1] as i64,
                            map_size[2] as i64,
                            state.zoom
                        ));

                        ui.horizontal_wrapped(|ui| {
                            if ui.small_button("Изо").clicked() {
                                state.yaw = std::f32::consts::FRAC_PI_4;
                                state.pitch = std::f32::consts::FRAC_PI_6;
                            }
                            if ui.small_button("Сверх").clicked() {
                                state.yaw = 0.0;
                                state.pitch = 1.48;
                            }
                            if ui.small_button("Сбоку").clicked() {
                                state.yaw = 0.0;
                                state.pitch = 0.05;
                            }
                            if ui.small_button("+").clicked() {
                                state.zoom = (state.zoom * 1.3).clamp(0.5, 80.0);
                            }
                            if ui.small_button("-").clicked() {
                                state.zoom = (state.zoom / 1.3).clamp(0.5, 80.0);
                            }
                            if ui.small_button("Вся карта (0)").clicked() {
                                state.focus_overview(map_size);
                            }
                            ui.checkbox(&mut state.show_fences, "Стены");
                            ui.checkbox(&mut state.fog_enabled, "Туман");
                        });

                        ui.separator();
                        ui.strong(format!("Мои змейки ({}):", snakes.len()));
                        for (idx, s) in snakes.iter().enumerate() {
                            let alive = s["status"].as_str() != Some("dead");
                            let color = if alive {
                                OWN_SNAKE_COLOR
                            } else {
                                Color32::GRAY
                            };
                            let len = s["geometry"].as_array().map_or(0, Vec::len);
                            let coords = Self::snake_head_pos(s).map_or_else(
                                || "-".to_string(),
                                |p| format!("[{},{},{}]", p[0] as i64, p[1] as i64, p[2] as i64),
                            );
                            let status_txt = if alive {
                                format!("L={len} {coords}")
                            } else {
                                let rem = s["reviveRemainMs"].as_u64().unwrap_or(0) / 1000;
                                format!("DEAD({rem}s)")
                            };

                            ui.horizontal(|ui| {
                                ui.colored_label(color, format!("● #{}", idx + 1));
                                ui.monospace(status_txt);
                                if alive
                                    && let Some((tc, pts, kind, steps, turns)) =
                                        Self::resolve_snake_target_info(
                                            snap,
                                            s,
                                            golden_set,
                                            suspicious_set,
                                        )
                                {
                                    let (tgt_txt, tgt_col) = match kind {
                                        "G" => (
                                            format!(
                                                "→ [{},{},{}] (G:{pts}) {steps}к/{turns}п",
                                                tc[0], tc[1], tc[2]
                                            ),
                                            Color32::GOLD,
                                        ),
                                        "?" => (
                                            format!(
                                                "→ [{},{},{}] (?) {steps}к/{turns}п",
                                                tc[0], tc[1], tc[2]
                                            ),
                                            Color32::from_rgb(200, 90, 230),
                                        ),
                                        _ if pts > 0 => (
                                            format!(
                                                "→ [{},{},{}] ({pts}) {steps}к/{turns}п",
                                                tc[0], tc[1], tc[2]
                                            ),
                                            Color32::from_rgb(255, 185, 70),
                                        ),
                                        _ => (
                                            format!(
                                                "→ [{},{},{}] {steps}к/{turns}п",
                                                tc[0], tc[1], tc[2]
                                            ),
                                            Color32::LIGHT_GRAY,
                                        ),
                                    };
                                    ui.colored_label(tgt_col, tgt_txt);
                                }
                                let following = state.follow_snake == Some(idx);
                                let btn_lbl = if following { "Following" } else { "Фокус" };
                                if ui.selectable_label(following, btn_lbl).clicked() {
                                    if following {
                                        state.follow_snake = None;
                                    } else {
                                        state.follow_snake = Some(idx);
                                        if state.zoom < 8.0 {
                                            state.zoom = 14.0;
                                        }
                                        if let Some(pos) = Self::snake_head_pos(s) {
                                            state.target = pos;
                                        }
                                    }
                                }
                            });
                        }

                        if let Some(errs) = snap.world_state["errors"].as_array()
                            && !errs.is_empty()
                        {
                            ui.colored_label(
                                Color32::from_rgb(255, 110, 110),
                                format!("Errors: {:?}", errs),
                            );
                        }

                        ui.small(
                            "WASD/Space/C: полёт | ПКМ/Стрелки: 3D вращение | Колесо: зум | ЛКМ: сдвиг | 1-3: змейка | 0: вся карта",
                        );
                    });
            });
        state.hud_rect = Some(area_resp.response.rect);
    }
}

impl WorldAdapter for Snake3DAdapter {
    fn id(&self) -> &'static str {
        "snake3d"
    }

    fn handles_navigation(&self) -> bool {
        true
    }

    fn http_poll_spec(&self) -> HttpPollSpec {
        HttpPollSpec {
            method: HttpPollMethod::PostJson(r#"{"snakes":[]}"#.to_string()),
            default_url: "https://games.datsteam.dev/api/move",
            default_poll_ms: 400,
        }
    }

    fn try_normalize(&self, raw: &Value, fallback_tick: u64) -> Option<SnapshotEnvelope> {
        let is_snake3d = raw.get("mapSize").is_some_and(Value::is_array)
            && raw.get("snakes").is_some_and(Value::is_array)
            && raw.get("turn").is_some_and(Value::is_u64);
        if !is_snake3d {
            return None;
        }

        let tick = raw
            .get("turn")
            .and_then(Value::as_u64)
            .unwrap_or(fallback_tick);
        let seed = raw
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("snake3d")
            .to_string();

        Some(SnapshotEnvelope {
            phase: "running".to_string(),
            game: self.id().to_string(),
            seed,
            tick,
            round_elapsed_ms: 0,
            world_state: raw.clone(),
            summary: None,
        })
    }

    fn initial_camera(&self, snap: &SnapshotEnvelope) -> Option<(egui::Vec2, f32)> {
        let w = snap.world_state["mapSize"][0].as_f64().unwrap_or(180.0) as f32;
        let h = snap.world_state["mapSize"][1].as_f64().unwrap_or(180.0) as f32;
        let zoom = (460.0 / (w + h).max(1.0) * 1.4).clamp(1.5, 16.0);
        Some((EguiVec2::new(w * 0.5, h * 0.5), zoom))
    }

    fn render(
        &self,
        ui: &mut egui::Ui,
        painter: &Painter,
        rect: Rect,
        _cam: &Camera2D,
        snap: &SnapshotEnvelope,
    ) {
        let map_size =
            Self::parse_vec3(&snap.world_state["mapSize"]).unwrap_or([180.0, 180.0, 60.0]);
        let (w, h, d) = (
            map_size[0].max(1.0),
            map_size[1].max(1.0),
            map_size[2].max(1.0),
        );
        let snakes = snap.world_state["snakes"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(&[]);

        let state_id = egui::Id::new("snake3d_observer_state");
        let mut state: Observer3DState = ui
            .ctx()
            .data_mut(|data| data.get_temp(state_id).unwrap_or_default());

        Self::handle_observer_input(ui, rect, [w, h, d], snakes, &mut state);
        let basis = VoxelBasis::new(&state);

        // 1. Каркас 3D-арены [0..W] x [0..H] x [0..D]
        let box_edges: [([f32; 3], [f32; 3]); 12] = [
            ([0.0, 0.0, 0.0], [w, 0.0, 0.0]),
            ([w, 0.0, 0.0], [w, h, 0.0]),
            ([w, h, 0.0], [0.0, h, 0.0]),
            ([0.0, h, 0.0], [0.0, 0.0, 0.0]),
            ([0.0, 0.0, d], [w, 0.0, d]),
            ([w, 0.0, d], [w, h, d]),
            ([w, h, d], [0.0, h, d]),
            ([0.0, h, d], [0.0, 0.0, d]),
            ([0.0, 0.0, 0.0], [0.0, 0.0, d]),
            ([w, 0.0, 0.0], [w, 0.0, d]),
            ([w, h, 0.0], [w, h, d]),
            ([0.0, h, 0.0], [0.0, h, d]),
        ];
        let box_stroke = Stroke::new(1.0, Color32::from_rgba_unmultiplied(80, 150, 200, 110));
        for (a3, b3) in box_edges {
            let (a, _) = Self::project_3d(rect, &state, a3);
            let (b, _) = Self::project_3d(rect, &state, b3);
            painter.line_segment([a, b], box_stroke);
        }

        // Сетка секторов 30x30 на полу z=0
        let sector = 30.0_f32;
        let grid_stroke = Stroke::new(0.6, Color32::from_rgba_unmultiplied(90, 120, 150, 55));
        let mut sx = sector;
        while sx < w {
            let (a, _) = Self::project_3d(rect, &state, [sx, 0.0, 0.0]);
            let (b, _) = Self::project_3d(rect, &state, [sx, h, 0.0]);
            painter.line_segment([a, b], grid_stroke);
            sx += sector;
        }
        let mut sy = sector;
        while sy < h {
            let (a, _) = Self::project_3d(rect, &state, [0.0, sy, 0.0]);
            let (b, _) = Self::project_3d(rect, &state, [w, sy, 0.0]);
            painter.line_segment([a, b], grid_stroke);
            sy += sector;
        }

        // Оси X, Y, Z из [0, 0, 0]
        let (o_pos, _) = Self::project_3d(rect, &state, [0.0, 0.0, 0.0]);
        let axis_len = (w.min(h) * 0.15).max(15.0);
        for (end, col, lbl) in [
            ([axis_len, 0.0, 0.0], Color32::from_rgb(235, 190, 140), "X"),
            ([0.0, axis_len, 0.0], Color32::from_rgb(90, 225, 235), "Y"),
            (
                [0.0, 0.0, axis_len.min(d)],
                Color32::from_rgb(70, 130, 255),
                "Z",
            ),
        ] {
            let (e_pos, _) = Self::project_3d(rect, &state, end);
            painter.line_segment([o_pos, e_pos], Stroke::new(2.2, col));
            painter.text(
                e_pos,
                egui::Align2::LEFT_BOTTOM,
                lbl,
                egui::FontId::monospace(11.0),
                col,
            );
        }

        // 2. Собираем 3D-примитивы
        let mut primitives = Vec::new();
        let fence_edge = if state.zoom >= 7.0 {
            Some(Color32::from_rgba_unmultiplied(30, 45, 60, 160))
        } else {
            None
        };

        if state.show_fences
            && let Some(fences) = snap.world_state["fences"].as_array()
        {
            for f in fences {
                if let Some([x, y, z]) = Self::parse_vec3(f) {
                    let (pos, depth) = Self::project_3d(rect, &state, [x + 0.5, y + 0.5, z + 0.5]);
                    if rect.expand(state.zoom * 1.5).contains(pos) {
                        primitives.push(DrawPrimitive::Cube {
                            depth,
                            pos,
                            scale: 0.96,
                            color: Self::scale_color(FENCE_COLOR, Self::z_factor(z, d)),
                            edge: fence_edge,
                            drop_floor: None,
                            label: None,
                        });
                    }
                }
            }
        }

        let mut golden_set = HashSet::new();
        if let Some(arr) = snap.world_state["specialFood"]["golden"].as_array() {
            for item in arr {
                if let Some(c) = Self::parse_ivec3(item) {
                    golden_set.insert(c);
                }
            }
        }
        let mut suspicious_set = HashSet::new();
        if let Some(arr) = snap.world_state["specialFood"]["suspicious"].as_array() {
            for item in arr {
                if let Some(c) = Self::parse_ivec3(item) {
                    suspicious_set.insert(c);
                }
            }
        }

        let own_heads: Vec<[f32; 3]> = snakes
            .iter()
            .filter(|s| s["status"].as_str() != Some("dead"))
            .filter_map(Self::snake_head_pos)
            .collect();

        let food_count = snap.world_state["food"].as_array().map_or(0, |food| {
            for item in food {
                if let Some(ci) = Self::parse_ivec3(&item["c"]) {
                    let p3 = [ci[0] as f32 + 0.5, ci[1] as f32 + 0.5, ci[2] as f32 + 0.5];
                    let (pos, depth) = Self::project_3d(rect, &state, p3);
                    if !rect.expand(state.zoom * 1.5).contains(pos) {
                        continue;
                    }
                    let z_fac = Self::z_factor(ci[2] as f32, d);
                    let fog_t = if state.fog_enabled && !own_heads.is_empty() {
                        own_heads
                            .iter()
                            .map(|h| {
                                let dx = p3[0] - h[0];
                                let dy = p3[1] - h[1];
                                let dz = p3[2] - h[2];
                                (dx * dx + dy * dy + dz * dz).sqrt()
                            })
                            .fold(f32::MAX, f32::min)
                    } else {
                        0.0
                    };

                    let apply_food_color = |raw_col: Color32| -> (Color32, f32) {
                        if state.fog_enabled && !own_heads.is_empty() {
                            let c = Self::scale_color(raw_col, 0.75 + 0.25 * z_fac);
                            Self::apply_distance_fog(c, fog_t)
                        } else {
                            (Self::scale_color(raw_col, z_fac), 0.0)
                        }
                    };

                    let pts = item["points"].as_i64().unwrap_or(0);
                    if golden_set.contains(&ci) {
                        let (color, t) = apply_food_color(Color32::GOLD);
                        let (floor_pos, _) = Self::project_3d(rect, &state, [p3[0], p3[1], 0.0]);
                        let edge = (t < 0.7).then_some(Color32::from_rgba_unmultiplied(
                            255,
                            255,
                            255,
                            ((1.0 - t) * 230.0) as u8,
                        ));
                        let label = (state.zoom >= 4.5 && t < 0.85 && pts > 0)
                            .then(|| (pts.to_string(), color));
                        primitives.push(DrawPrimitive::Cube {
                            depth,
                            pos,
                            scale: 0.92,
                            color,
                            edge,
                            drop_floor: Some((
                                floor_pos,
                                Color32::from_rgba_unmultiplied(
                                    255,
                                    215,
                                    0,
                                    ((1.0 - t * 0.8) * 95.0) as u8,
                                ),
                            )),
                            label,
                        });
                    } else if suspicious_set.contains(&ci) {
                        let (color, t) = apply_food_color(Color32::from_rgb(200, 90, 230));
                        let edge = (state.zoom >= 5.0 && t < 0.65)
                            .then_some(Color32::from_rgba_unmultiplied(20, 20, 20, 140));
                        let label =
                            (state.zoom >= 6.5 && t < 0.78).then(|| ("?".to_string(), color));
                        primitives.push(DrawPrimitive::Cube {
                            depth,
                            pos,
                            scale: 0.78,
                            color,
                            edge,
                            drop_floor: None,
                            label,
                        });
                    } else {
                        let (color, t) = apply_food_color(Color32::from_rgb(255, 165, 30));
                        let edge = (state.zoom >= 5.0 && t < 0.65)
                            .then_some(Color32::from_rgba_unmultiplied(20, 20, 20, 140));
                        let label = (state.zoom >= 6.5 && t < 0.78 && pts > 0)
                            .then(|| (pts.to_string(), color));
                        primitives.push(DrawPrimitive::Cube {
                            depth,
                            pos,
                            scale: 0.76,
                            color,
                            edge,
                            drop_floor: None,
                            label,
                        });
                    }
                }
            }
            food.len()
        });

        let enemy_count = snap.world_state["enemies"].as_array().map_or(0, |enemies| {
            for enemy in enemies {
                let alive = enemy["status"].as_str() != Some("dead");
                let color = if alive {
                    ENEMY_ALIVE_COLOR
                } else {
                    ENEMY_DEAD_COLOR
                };
                if let Some(geom) = enemy["geometry"].as_array() {
                    let kills = enemy["kills"].as_u64().unwrap_or(0);
                    let label = (kills > 0).then(|| format!("E(k:{kills})"));
                    Self::push_snake_primitives(
                        &mut primitives,
                        rect,
                        &state,
                        geom,
                        d,
                        color,
                        false,
                        label,
                        None,
                    );
                }
            }
            enemies.len()
        });

        let mut snake_paths: Vec<(Vec<Pos2>, bool)> = Vec::new();
        for (idx, s) in snakes.iter().enumerate() {
            let alive = s["status"].as_str() != Some("dead");
            let color = if alive {
                OWN_SNAKE_COLOR
            } else {
                Color32::from_rgb(140, 140, 140)
            };
            if let Some(geom) = s["geometry"].as_array() {
                let head_z = geom
                    .first()
                    .and_then(Self::parse_vec3)
                    .map_or(0, |c| c[2] as i64);
                let label = if alive {
                    format!("#{} (z={head_z})", idx + 1)
                } else {
                    let rem = s["reviveRemainMs"].as_u64().unwrap_or(0) / 1000;
                    format!("#{} DEAD({rem}s)", idx + 1)
                };
                let dir_vec = alive.then(|| Self::parse_vec3(&s["direction"])).flatten();
                Self::push_snake_primitives(
                    &mut primitives,
                    rect,
                    &state,
                    geom,
                    d,
                    color,
                    true,
                    Some(label),
                    dir_vec,
                );

                // Визуализация 3D-пути змейки (из bot_paths или прогноз по direction/oldDirection)
                if alive && let Some(head) = geom.first().and_then(Self::parse_vec3) {
                    let sid = s["id"].as_str().unwrap_or("");
                    let mut path_pts: Vec<Pos2> = Vec::new();
                    if let Some(bot_path) = snap.world_state["bot_paths"][sid].as_array()
                        && !bot_path.is_empty()
                    {
                        path_pts.push(
                            Self::project_3d(
                                rect,
                                &state,
                                [head[0] + 0.5, head[1] + 0.5, head[2] + 0.5],
                            )
                            .0,
                        );
                        for node in bot_path {
                            if let Some([px, py, pz]) = Self::parse_vec3(node) {
                                path_pts.push(
                                    Self::project_3d(rect, &state, [px + 0.5, py + 0.5, pz + 0.5])
                                        .0,
                                );
                            }
                        }
                    } else if let Some(food_arr) = snap.world_state["food"].as_array() {
                        // Fallback: если bot_paths нет (старый файл или HTTP), строим 3D-маршрут к ближайшему безопасному мандарину
                        let mut best_goal: Option<[f32; 3]> = None;
                        let mut best_dist = f32::MAX;
                        for item in food_arr {
                            if let Some(ci) = Self::parse_ivec3(&item["c"])
                                && !suspicious_set.contains(&ci)
                            {
                                let dist = (ci[0] as f32 - head[0]).abs()
                                    + (ci[1] as f32 - head[1]).abs()
                                    + (ci[2] as f32 - head[2]).abs();
                                if dist < best_dist {
                                    best_dist = dist;
                                    best_goal = Some([
                                        ci[0] as f32 + 0.5,
                                        ci[1] as f32 + 0.5,
                                        ci[2] as f32 + 0.5,
                                    ]);
                                }
                            }
                        }
                        if let Some(g) = best_goal {
                            let h0 = [head[0] + 0.5, head[1] + 0.5, head[2] + 0.5];
                            let p1 = [g[0], h0[1], h0[2]];
                            let p2 = [g[0], g[1], h0[2]];
                            for p in [h0, p1, p2, g] {
                                path_pts.push(Self::project_3d(rect, &state, p).0);
                            }
                        }
                    }

                    if path_pts.len() >= 2 {
                        let is_exact = snap.world_state["bot_paths"][sid]
                            .as_array()
                            .is_some_and(|a| !a.is_empty());
                        snake_paths.push((path_pts, is_exact));
                    }
                }
            }
        }

        // 3. Z-сортировка от дальних к ближним
        primitives.sort_by(|a, b| b.depth().total_cmp(&a.depth()));

        for prim in primitives {
            match prim {
                DrawPrimitive::Cube {
                    pos,
                    scale,
                    color,
                    edge,
                    drop_floor,
                    label,
                    ..
                } => {
                    if let Some((floor, floor_col)) = drop_floor {
                        painter.line_segment([pos, floor], Stroke::new(0.8, floor_col));
                    }
                    if state.zoom >= 3.2 {
                        basis.draw_cube(painter, pos, scale, color, edge);
                    } else {
                        let sz = (state.zoom * scale).max(2.0);
                        painter.rect_filled(
                            Rect::from_center_size(pos, EguiVec2::splat(sz)),
                            0.0,
                            color,
                        );
                    }
                    if let Some((text, text_col)) = label {
                        let offset = (state.zoom * 0.65).max(8.0);
                        painter.text(
                            pos + EguiVec2::new(0.0, -offset),
                            egui::Align2::CENTER_BOTTOM,
                            text,
                            egui::FontId::monospace(10.0),
                            text_col,
                        );
                    }
                }
                DrawPrimitive::SnakeHead {
                    pos,
                    floor_pos,
                    color,
                    is_own,
                    label,
                    dir_tip,
                    ..
                } => {
                    painter.line_segment(
                        [pos, floor_pos],
                        Stroke::new(
                            if is_own { 1.2 } else { 0.8 },
                            Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 110),
                        ),
                    );
                    if let Some(tip) = dir_tip {
                        painter.line_segment([pos, tip], Stroke::new(2.2, Color32::YELLOW));
                    }
                    if is_own {
                        let ring_r = (state.zoom * 0.75).max(6.0);
                        painter.circle_stroke(
                            pos,
                            ring_r,
                            Stroke::new(1.5, Color32::from_rgba_unmultiplied(255, 255, 255, 200)),
                        );
                    }
                    if let Some(text) = label {
                        let offset = (state.zoom * 0.85).max(10.0);
                        painter.text(
                            pos + EguiVec2::new(0.0, -offset),
                            egui::Align2::CENTER_BOTTOM,
                            text,
                            egui::FontId::monospace(if is_own { 11.5 } else { 10.0 }),
                            if is_own { color } else { Color32::LIGHT_GRAY },
                        );
                    }
                }
            }
        }

        // 4. Маршруты змеек до целевых мандаринов (поверх сцены)
        for (path_pts, is_exact) in snake_paths {
            let stroke = if is_exact {
                Stroke::new(2.2, Color32::from_rgba_unmultiplied(90, 255, 220, 210))
            } else {
                Stroke::new(1.5, Color32::from_rgba_unmultiplied(255, 220, 100, 150))
            };
            for seg in path_pts.windows(2) {
                painter.line_segment([seg[0], seg[1]], stroke);
            }
            if let Some(&goal_pos) = path_pts.last() {
                painter.circle_stroke(
                    goal_pos,
                    (state.zoom * 0.45).max(5.0),
                    Stroke::new(1.8, Color32::YELLOW),
                );
            }
        }

        // 5. Внутреннее HUD-окно наблюдателя
        Self::render_inner_hud(
            ui,
            rect,
            [w, h, d],
            snap,
            snakes,
            enemy_count,
            food_count,
            &golden_set,
            &suspicious_set,
            &mut state,
        );

        ui.ctx().data_mut(|data| data.insert_temp(state_id, state));
    }
}
