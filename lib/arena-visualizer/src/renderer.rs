//! Абстрактный слой рендеринга миров в `egui` (`WorldRenderer`) и 2D-камера.

use crate::adapters::WorldAdapterRegistry;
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
        let shift = ui.input(|i| i.modifiers.shift);
        if response.dragged_by(egui::PointerButton::Primary) && !shift {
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

/// Выбирает рендерер из реестра адаптеров по `snap.game`.
pub fn render_world_snapshot(
    ui: &mut egui::Ui,
    painter: &Painter,
    rect: Rect,
    cam: &Camera2D,
    snap: &SnapshotEnvelope,
) {
    WorldAdapterRegistry::with_defaults().render(ui, painter, rect, cam, snap);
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
