//! Каркас адаптера визуализатора для мира `datsescape` (заполняется в день геймтона по FE-013).

use super::{HttpPollSpec, WorldAdapter};
use crate::renderer::{Camera2D, RawJsonRenderer, WorldRenderer};
use crate::source::SnapshotEnvelope;
use eframe::egui::{self, Painter, Rect};

pub struct DatsEscapeAdapter;

impl WorldAdapter for DatsEscapeAdapter {
    fn id(&self) -> &'static str {
        "datsescape"
    }

    fn http_poll_spec(&self) -> HttpPollSpec {
        HttpPollSpec::default()
    }

    fn render(
        &self,
        ui: &mut egui::Ui,
        painter: &Painter,
        rect: Rect,
        cam: &Camera2D,
        snap: &SnapshotEnvelope,
    ) {
        RawJsonRenderer.render(ui, painter, rect, cam, snap);
    }
}
