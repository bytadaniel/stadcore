//! Состояние арены и конверт полного снимка мира (`ArenaSnapshotEnvelope`).

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Фаза жизненного цикла арены.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArenaPhase {
    #[default]
    Lobby,
    Running,
    Finished,
}

/// Полный снимок состояния арены, публикуемый клиентам и наблюдателям.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArenaSnapshotEnvelope {
    pub phase: ArenaPhase,
    pub game: String,
    pub seed: String,
    pub tick: u64,
    pub round_elapsed_ms: u64,
    pub world_state: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<Value>,
}
