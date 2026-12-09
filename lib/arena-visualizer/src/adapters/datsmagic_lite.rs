//! Адаптер референсного непрерывного 2D-мира `datsmagic-lite`.

use super::WorldAdapter;
use crate::renderer::Camera2D;
use crate::source::SnapshotEnvelope;
use eframe::egui::{self, Color32, Painter, Rect, Stroke, Vec2 as EguiVec2};

pub struct DatsMagicLiteAdapter;

impl WorldAdapter for DatsMagicLiteAdapter {
    fn id(&self) -> &'static str {
        "datsmagic-lite"
    }

    fn initial_camera(&self, snap: &SnapshotEnvelope) -> Option<(egui::Vec2, f32)> {
        let w = snap.world_state["width"].as_f64().unwrap_or(1000.0) as f32;
        let h = snap.world_state["height"].as_f64().unwrap_or(1000.0) as f32;
        Some((EguiVec2::new(w * 0.5, h * 0.5), 0.65))
    }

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
