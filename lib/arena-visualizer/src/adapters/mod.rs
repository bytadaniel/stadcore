//! Абстрактный реестр адаптеров миров (`WorldAdapter` и `WorldAdapterRegistry`).

pub mod datsescape;
pub mod datsmagic_lite;
pub mod grid_demo;
pub mod snake3d;
pub mod stadescape;

use crate::renderer::{Camera2D, RawJsonRenderer, WorldRenderer};
use crate::source::SnapshotEnvelope;
use eframe::egui::{self, Painter, Rect};
use serde_json::Value;
use std::collections::VecDeque;

/// HTTP-метод и тело запроса для опроса удалённого источника.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HttpPollMethod {
    Get,
    PostJson(String),
}

/// Спецификация HTTP-опроса, специфичная для адаптера мира.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpPollSpec {
    pub method: HttpPollMethod,
    pub default_url: &'static str,
    pub default_poll_ms: u64,
}

impl Default for HttpPollSpec {
    fn default() -> Self {
        Self {
            method: HttpPollMethod::Get,
            default_url: "http://127.0.0.1:8080/api/v1/state",
            default_poll_ms: 250,
        }
    }
}

/// Абстрактный адаптер конкретного мира для визуализатора.
pub trait WorldAdapter: Send + Sync {
    /// Уникальный идентификатор мира (`game`).
    fn id(&self) -> &'static str;

    /// Возвращает `true`, если адаптер сам обрабатывает навигацию/камеру и HUD внутри сцены.
    fn handles_navigation(&self) -> bool {
        false
    }

    /// Параметры HTTP-опроса для данного мира (если используется Test/Prod HTTP).
    fn http_poll_spec(&self) -> HttpPollSpec {
        HttpPollSpec::default()
    }

    /// Пытается распознать сырой JSON внешнего API и привести его к `SnapshotEnvelope`.
    fn try_normalize(&self, _raw: &Value, _fallback_tick: u64) -> Option<SnapshotEnvelope> {
        None
    }

    /// Начальная позиция центра и зум камеры при первом появлении мира.
    fn initial_camera(&self, _snap: &SnapshotEnvelope) -> Option<(egui::Vec2, f32)> {
        None
    }

    /// Получает ленту кадров до `cursor` для построения истории (туман, хвосты, смерти).
    fn observe_timeline(&self, _frames: &VecDeque<SnapshotEnvelope>, _cursor: usize) {}

    /// Возвращает запрошенную позицию камеры (например, при слежении за выбранной мышью).
    fn take_camera_override(&self) -> Option<egui::Vec2> {
        None
    }

    /// Отрисовывает кадр мира на холсте `egui`.
    fn render(
        &self,
        ui: &mut egui::Ui,
        painter: &Painter,
        rect: Rect,
        cam: &Camera2D,
        snap: &SnapshotEnvelope,
    );
}

/// Реестр всех поддерживаемых адаптеров миров.
pub struct WorldAdapterRegistry {
    adapters: Vec<Box<dyn WorldAdapter>>,
}

impl Default for WorldAdapterRegistry {
    fn default() -> Self {
        Self::with_defaults()
    }
}

impl WorldAdapterRegistry {
    pub fn empty() -> Self {
        Self {
            adapters: Vec::new(),
        }
    }

    pub fn with_defaults() -> Self {
        let mut reg = Self::empty();
        reg.register(Box::new(stadescape::StadEscapeAdapter::default()));
        reg.register(Box::new(datsescape::DatsEscapeAdapter::default()));
        reg.register(Box::new(snake3d::Snake3DAdapter));
        reg.register(Box::new(datsmagic_lite::DatsMagicLiteAdapter));
        reg.register(Box::new(grid_demo::GridDemoAdapter));
        reg
    }

    pub fn register(&mut self, adapter: Box<dyn WorldAdapter>) {
        self.adapters.push(adapter);
    }

    pub fn ids(&self) -> Vec<&'static str> {
        self.adapters.iter().map(|a| a.id()).collect()
    }

    pub fn find(&self, id: &str) -> Option<&dyn WorldAdapter> {
        self.adapters
            .iter()
            .find(|a| a.id() == id)
            .map(|a| a.as_ref())
    }

    pub fn http_poll_spec_for(&self, world_id: &str) -> HttpPollSpec {
        self.find(world_id)
            .map_or_else(HttpPollSpec::default, WorldAdapter::http_poll_spec)
    }

    /// Нормализует `ArenaSnapshotEnvelope` или сырой JSON через зарегистрированные адаптеры.
    pub fn normalize_json(
        &self,
        raw: Value,
        fallback_game: &str,
        fallback_tick: u64,
    ) -> Result<SnapshotEnvelope, String> {
        if raw.get("world_state").is_some() && raw.get("game").is_some() {
            return serde_json::from_value::<SnapshotEnvelope>(raw)
                .map_err(|e| format!("некорректный ArenaSnapshotEnvelope: {e}"));
        }

        if !raw.is_object() {
            return Err("ожидался JSON-объект состояния мира".to_string());
        }

        for adapter in &self.adapters {
            if let Some(env) = adapter.try_normalize(&raw, fallback_tick) {
                return Ok(env);
            }
        }

        let tick = raw
            .get("tick")
            .and_then(Value::as_u64)
            .unwrap_or(fallback_tick);
        let game = raw
            .get("game")
            .and_then(Value::as_str)
            .unwrap_or(fallback_game)
            .to_string();
        let phase = raw
            .get("phase")
            .and_then(Value::as_str)
            .unwrap_or("running")
            .to_string();
        let seed = raw
            .get("seed")
            .and_then(Value::as_str)
            .unwrap_or("remote")
            .to_string();

        Ok(SnapshotEnvelope {
            phase,
            game,
            seed,
            tick,
            round_elapsed_ms: 0,
            world_state: raw,
            summary: None,
        })
    }

    pub fn initial_camera(&self, snap: &SnapshotEnvelope) -> Option<(egui::Vec2, f32)> {
        self.find(&snap.game).and_then(|a| a.initial_camera(snap))
    }

    pub fn handles_navigation(&self, game: &str) -> bool {
        self.find(game)
            .is_some_and(WorldAdapter::handles_navigation)
    }

    pub fn observe_timeline(&self, game: &str, frames: &VecDeque<SnapshotEnvelope>, cursor: usize) {
        if let Some(adapter) = self.find(game) {
            adapter.observe_timeline(frames, cursor);
        }
    }

    pub fn take_camera_override(&self, game: &str) -> Option<egui::Vec2> {
        self.find(game).and_then(WorldAdapter::take_camera_override)
    }

    pub fn render(
        &self,
        ui: &mut egui::Ui,
        painter: &Painter,
        rect: Rect,
        cam: &Camera2D,
        snap: &SnapshotEnvelope,
    ) {
        if let Some(adapter) = self.find(&snap.game) {
            adapter.render(ui, painter, rect, cam, snap);
        } else {
            RawJsonRenderer.render(ui, painter, rect, cam, snap);
        }
    }
}
