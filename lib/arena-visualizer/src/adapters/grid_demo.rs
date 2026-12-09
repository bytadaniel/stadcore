//! Адаптер референсного дискретного мира `grid-demo`.

use super::WorldAdapter;
use crate::renderer::Camera2D;
use crate::source::SnapshotEnvelope;
use eframe::egui::{self, Color32, Painter, Rect, Stroke, Vec2 as EguiVec2};

pub struct GridDemoAdapter;

impl WorldAdapter for GridDemoAdapter {
    fn id(&self) -> &'static str {
        "grid-demo"
    }

    fn initial_camera(&self, snap: &SnapshotEnvelope) -> Option<(egui::Vec2, f32)> {
        let w = snap.world_state["width"].as_f64().unwrap_or(16.0) as f32;
        let h = snap.world_state["height"].as_f64().unwrap_or(16.0) as f32;
        Some((EguiVec2::new(w * 0.5, h * 0.5), 28.0))
    }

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
