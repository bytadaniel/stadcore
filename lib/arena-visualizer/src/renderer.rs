//! Абстрактный слой рендеринга миров в `egui` (`WorldRenderer`) и 2D-камера.

use crate::source::SnapshotEnvelope;
use eframe::egui::{self, Color32, Painter, Pos2, Rect, Stroke, Vec2 as EguiVec2};

/// 2D-камера с поддержкой панорамирования и масштабирования.
#[derive(Debug, Clone)]
pub struct Camera2D {
    pub center: EguiVec2,
    pub zoom: f32,
}

impl Default for Camera2D {
    fn default() -> Self {
        Self {
            center: EguiVec2::new(8.0, 8.0),
            zoom: 24.0,
        }
    }
}

impl Camera2D {
    pub fn world_to_screen(&self, rect: Rect, world_x: f32, world_y: f32) -> Pos2 {
        let screen_center = rect.center();
        Pos2::new(
            screen_center.x + (world_x - self.center.x) * self.zoom,
            screen_center.y - (world_y - self.center.y) * self.zoom,
        )
    }

    pub fn handle_input(&mut self, ui: &egui::Ui, response: &egui::Response) {
        if response.dragged() {
            let delta = response.drag_delta();
            self.center.x -= delta.x / self.zoom;
            self.center.y += delta.y / self.zoom;
        }
        if response.hovered() {
            let scroll: f32 = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll.abs() > 0.1 {
                let factor = (1.0 + scroll * 0.002).clamp(0.5, 2.0);
                self.zoom = (self.zoom * factor).clamp(0.1, 200.0);
            }
        }
    }
}

/// Абстрактный рендерер конкретного мира.
pub trait WorldRenderer {
    fn render(
        &self,
        ui: &mut egui::Ui,
        painter: &Painter,
        rect: Rect,
        cam: &Camera2D,
        snap: &SnapshotEnvelope,
    );
}

/// Рендерер для дискретного мира `grid-demo`.
pub struct GridDemoRenderer;

impl WorldRenderer for GridDemoRenderer {
    fn render(
        &self,
        _ui: &mut egui::Ui,
        painter: &Painter,
        rect: Rect,
        cam: &Camera2D,
        snap: &SnapshotEnvelope,
    ) {
        let width = snap.world_state["width"].as_i64().unwrap_or(16) as f32;
        let height = snap.world_state["height"].as_i64().unwrap_or(16) as f32;

        let p0 = cam.world_to_screen(rect, 0.0, 0.0);
        let p1 = cam.world_to_screen(rect, width, height);
        let bounds = Rect::from_two_pos(p0, p1);
        painter.rect_stroke(
            bounds,
            0.0,
            Stroke::new(1.5, Color32::from_rgb(80, 120, 180)),
            egui::StrokeKind::Outside,
        );

        if let Some(targets) = snap.world_state["targets"].as_array() {
            for t in targets {
                let x = t["x"].as_f64().unwrap_or(0.0) as f32 + 0.5;
                let y = t["y"].as_f64().unwrap_or(0.0) as f32 + 0.5;
                let pos = cam.world_to_screen(rect, x, y);
                painter.circle_filled(pos, (cam.zoom * 0.25).max(3.0), Color32::GOLD);
            }
        }

        if let Some(players) = snap.world_state["players"].as_object() {
            for (name, p) in players {
                let x = p["pos"]["x"].as_f64().unwrap_or(0.0) as f32 + 0.5;
                let y = p["pos"]["y"].as_f64().unwrap_or(0.0) as f32 + 0.5;
                let pos = cam.world_to_screen(rect, x, y);
                painter.circle_filled(pos, (cam.zoom * 0.35).max(4.0), Color32::LIGHT_BLUE);
                painter.text(
                    pos + EguiVec2::new(0.0, -14.0),
                    egui::Align2::CENTER_BOTTOM,
                    name,
                    egui::FontId::proportional(11.0),
                    Color32::WHITE,
                );
            }
        }
    }
}

/// Рендерер для непрерывного 2D-мира `datsmagic-lite`.
pub struct DatsMagicLiteRenderer;

impl WorldRenderer for DatsMagicLiteRenderer {
    fn render(
        &self,
        _ui: &mut egui::Ui,
        painter: &Painter,
        rect: Rect,
        cam: &Camera2D,
        snap: &SnapshotEnvelope,
    ) {
        let width = snap.world_state["width"].as_f64().unwrap_or(1000.0) as f32;
        let height = snap.world_state["height"].as_f64().unwrap_or(1000.0) as f32;

        let p0 = cam.world_to_screen(rect, 0.0, 0.0);
        let p1 = cam.world_to_screen(rect, width, height);
        painter.rect_stroke(
            Rect::from_two_pos(p0, p1),
            0.0,
            Stroke::new(1.5, Color32::from_rgb(190, 140, 70)),
            egui::StrokeKind::Outside,
        );

        if let Some(coins) = snap.world_state["coins"].as_array() {
            for c in coins {
                let x = c["x"].as_f64().unwrap_or(0.0) as f32;
                let y = c["y"].as_f64().unwrap_or(0.0) as f32;
                let pos = cam.world_to_screen(rect, x, y);
                painter.circle_filled(pos, (cam.zoom * 6.0).max(3.0), Color32::GOLD);
            }
        }

        if let Some(players) = snap.world_state["players"].as_object() {
            for (name, p) in players {
                let x = p["pos"]["x"].as_f64().unwrap_or(0.0) as f32;
                let y = p["pos"]["y"].as_f64().unwrap_or(0.0) as f32;
                let vx = p["vel"]["x"].as_f64().unwrap_or(0.0) as f32;
                let vy = p["vel"]["y"].as_f64().unwrap_or(0.0) as f32;
                let pos = cam.world_to_screen(rect, x, y);
                let tip = cam.world_to_screen(rect, x + vx * 0.25, y + vy * 0.25);
                painter.line_segment([pos, tip], Stroke::new(1.5, Color32::GREEN));
                painter.circle_filled(pos, (cam.zoom * 8.0).max(4.0), Color32::LIGHT_BLUE);
                painter.text(
                    pos + EguiVec2::new(0.0, -14.0),
                    egui::Align2::CENTER_BOTTOM,
                    name,
                    egui::FontId::proportional(11.0),
                    Color32::WHITE,
                );
            }
        }
    }
}

/// Fallback-рендерер для неизвестных или новых миров (JSON-инспектор).
pub struct RawJsonRenderer;

impl WorldRenderer for RawJsonRenderer {
    fn render(
        &self,
        ui: &mut egui::Ui,
        _painter: &Painter,
        _rect: Rect,
        _cam: &Camera2D,
        snap: &SnapshotEnvelope,
    ) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            let pretty = serde_json::to_string_pretty(&snap.world_state)
                .unwrap_or_else(|_| "{}".to_string());
            ui.monospace(pretty);
        });
    }
}

/// Выбирает рендерер по `game`.
pub fn render_world_snapshot(
    ui: &mut egui::Ui,
    painter: &Painter,
    rect: Rect,
    cam: &Camera2D,
    snap: &SnapshotEnvelope,
) {
    match snap.game.as_str() {
        "grid-demo" => GridDemoRenderer.render(ui, painter, rect, cam, snap),
        "datsmagic-lite" => DatsMagicLiteRenderer.render(ui, painter, rect, cam, snap),
        _ => RawJsonRenderer.render(ui, painter, rect, cam, snap),
    }
}

/// Экран отсутствия сигнала (`NO SIGNAL`) при потере связи, пустом буфере или несовпадении мира.
pub fn render_no_signal(
    painter: &Painter,
    rect: Rect,
    host_label: &str,
    selected_world: &str,
    reason: &str,
) {
    let center = rect.center();
    painter.rect_stroke(
        rect.shrink(24.0),
        8.0,
        Stroke::new(2.0, Color32::from_rgb(160, 60, 60)),
        egui::StrokeKind::Inside,
    );
    painter.text(
        center + EguiVec2::new(0.0, -28.0),
        egui::Align2::CENTER_CENTER,
        "NO SIGNAL",
        egui::FontId::monospace(36.0),
        Color32::from_rgb(235, 90, 90),
    );
    painter.text(
        center + EguiVec2::new(0.0, 12.0),
        egui::Align2::CENTER_CENTER,
        format!("Хост: {host_label}  |  Мир: {selected_world}"),
        egui::FontId::proportional(15.0),
        Color32::LIGHT_GRAY,
    );
    painter.text(
        center + EguiVec2::new(0.0, 38.0),
        egui::Align2::CENTER_CENTER,
        reason,
        egui::FontId::proportional(13.0),
        Color32::GRAY,
    );
}
