//! Каркас мира `datsescape` (подлежит заполнению правилами в день геймтона по FE-013).

use crate::world::{PlayerId, WorldError, WorldModule};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DatsEscapeConfig {
    pub round_ticks: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DatsEscapeCommand {
    #[serde(flatten)]
    pub raw: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatsEscapeSnapshot {
    pub turn: u64,
    pub seed: String,
    pub players: BTreeMap<PlayerId, Value>,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatsEscapeSummary {
    pub turn: u64,
    pub players: usize,
}

#[derive(Debug, Clone, Default)]
pub struct DatsEscapeWorld {
    config: DatsEscapeConfig,
    seed: String,
    turn: u64,
    players: BTreeMap<PlayerId, Value>,
}

impl WorldModule for DatsEscapeWorld {
    type Config = DatsEscapeConfig;
    type Command = DatsEscapeCommand;
    type StateSnapshot = DatsEscapeSnapshot;
    type RoundSummary = DatsEscapeSummary;

    fn game_id(&self) -> &'static str {
        "datsescape"
    }

    fn init(&mut self, config: Self::Config, seed: &str) -> Result<(), WorldError> {
        self.config = config;
        self.seed = seed.to_string();
        self.turn = 0;
        self.players.clear();
        Ok(())
    }

    fn on_player_join(&mut self, player_id: &str) -> Result<(), WorldError> {
        self.players
            .entry(player_id.to_string())
            .or_insert_with(|| serde_json::json!({ "name": player_id, "points": 0 }));
        Ok(())
    }

    fn on_player_leave(&mut self, player_id: &str) -> Result<(), WorldError> {
        self.players.remove(player_id);
        Ok(())
    }

    fn step(
        &mut self,
        tick: u64,
        _commands: &HashMap<PlayerId, Self::Command>,
        _dt: f64,
    ) -> Result<(), WorldError> {
        self.turn = tick;
        Ok(())
    }

    fn snapshot(&self, _viewer: Option<&str>) -> Self::StateSnapshot {
        DatsEscapeSnapshot {
            turn: self.turn,
            seed: self.seed.clone(),
            players: self.players.clone(),
            errors: Vec::new(),
        }
    }

    fn is_round_finished(&self) -> bool {
        self.config.round_ticks.is_some_and(|max| self.turn >= max)
    }

    fn summary(&self) -> Self::RoundSummary {
        DatsEscapeSummary {
            turn: self.turn,
            players: self.players.len(),
        }
    }
}
