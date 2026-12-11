//! Local StadEscape identity, sharing the DatsEscape renderer and protocol.
use super::{HttpPollMethod, HttpPollSpec, WorldAdapter, datsescape::DatsEscapeAdapter};
use crate::renderer::Camera2D;
use crate::source::SnapshotEnvelope;
use eframe::egui::{self, Painter, Rect};
use serde_json::Value;
use std::collections::VecDeque;

#[derive(Default)]
pub struct StadEscapeAdapter(DatsEscapeAdapter);
impl WorldAdapter for StadEscapeAdapter {
    fn id(&self) -> &'static str {
        "stadescape"
    }
    fn handles_navigation(&self) -> bool {
        self.0.handles_navigation()
    }
    fn http_poll_spec(&self) -> HttpPollSpec {
        HttpPollSpec {
            method: HttpPollMethod::Get,
            default_url: "http://127.0.0.1:8081/api/arena",
            default_poll_ms: 1333,
        }
    }
    fn try_normalize(&self, raw: &Value, fallback_tick: u64) -> Option<SnapshotEnvelope> {
        let round = raw.get("roundId")?.as_str()?;
        if !round.starts_with("stadescape-") {
            return None;
        }
        let tick = raw
            .get("turnNo")
            .and_then(Value::as_u64)
            .unwrap_or(fallback_tick);
        Some(SnapshotEnvelope {
            phase: "running".into(),
            game: "stadescape".into(),
            seed: round.into(),
            tick,
            round_elapsed_ms: tick * 1200000 / 900,
            world_state: raw.clone(),
            summary: None,
        })
    }
    fn initial_camera(&self, snap: &SnapshotEnvelope) -> Option<(egui::Vec2, f32)> {
        self.0.initial_camera(snap)
    }
    fn observe_timeline(&self, frames: &VecDeque<SnapshotEnvelope>, cursor: usize) {
        self.0.observe_timeline(frames, cursor)
    }
    fn take_camera_override(&self) -> Option<egui::Vec2> {
        self.0.take_camera_override()
    }
    fn render(
        &self,
        ui: &mut egui::Ui,
        painter: &Painter,
        rect: Rect,
        cam: &Camera2D,
        snap: &SnapshotEnvelope,
    ) {
        self.0.render(ui, painter, rect, cam, snap)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_identity_does_not_capture_original() {
        let a = StadEscapeAdapter::default();
        assert!(
            a.try_normalize(&serde_json::json!({"roundId":"live-race","turnNo":1}), 0)
                .is_none()
        );
        let s = a
            .try_normalize(
                &serde_json::json!({"roundId":"stadescape-local","turnNo":900,"size":[900,900]}),
                0,
            )
            .unwrap();
        assert_eq!(s.game, "stadescape");
        assert_eq!(s.round_elapsed_ms, 1200000);
    }
}
