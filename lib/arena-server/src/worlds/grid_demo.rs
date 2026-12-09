//! Референсный дискретный мир на 2D-сетке (`grid-demo`).

use crate::primitives::SeededRng;
use crate::world::{PlayerId, WorldError, WorldModule};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct GridDemoConfig {
    pub width: i32,
    pub height: i32,
    pub target_count: usize,
    pub max_ticks: Option<u64>,
}

impl Default for GridDemoConfig {
    fn default() -> Self {
        Self {
            width: 16,
            height: 16,
            target_count: 8,
            max_ticks: None,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct GridDemoCommand {
    pub dx: i32,
    pub dy: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct GridPoint {
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GridPlayerState {
    pub pos: GridPoint,
    pub score: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GridDemoSnapshot {
    pub game: String,
    pub seed: String,
    pub tick: u64,
    pub width: i32,
    pub height: i32,
    pub players: BTreeMap<PlayerId, GridPlayerState>,
    pub targets: Vec<GridPoint>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GridDemoSummary {
    pub game: &'static str,
    pub seed: String,
    pub final_tick: u64,
    pub scores: BTreeMap<PlayerId, u32>,
}

pub struct GridDemoWorld {
    seed: String,
    tick: u64,
    config: GridDemoConfig,
    rng: SeededRng,
    players: BTreeMap<PlayerId, GridPlayerState>,
    targets: Vec<GridPoint>,
}

impl Default for GridDemoWorld {
    fn default() -> Self {
        Self {
            seed: String::new(),
            tick: 0,
            config: GridDemoConfig::default(),
            rng: SeededRng::from_seed("default"),
            players: BTreeMap::new(),
            targets: Vec::new(),
        }
    }
}

impl GridDemoWorld {
    fn random_point(&mut self) -> GridPoint {
        let w = self.config.width.max(1) as u64;
        let h = self.config.height.max(1) as u64;
        GridPoint {
            x: self.rng.gen_range_u64(0, w) as i32,
            y: self.rng.gen_range_u64(0, h) as i32,
        }
    }
}

impl WorldModule for GridDemoWorld {
    type Config = GridDemoConfig;
    type Command = GridDemoCommand;
    type StateSnapshot = GridDemoSnapshot;
    type RoundSummary = GridDemoSummary;

    fn game_id(&self) -> &'static str {
        "grid-demo"
    }

    fn init(&mut self, config: Self::Config, seed: &str) -> Result<(), WorldError> {
        if config.width <= 0 || config.height <= 0 {
            return Err(WorldError::InvalidConfig(
                "width и height должны быть положительными".to_string(),
            ));
        }
        self.seed = seed.to_string();
        self.tick = 0;
        self.config = config;
        self.rng = SeededRng::from_seed(seed);
        self.players.clear();
        self.targets.clear();
        for _ in 0..self.config.target_count {
            let pt = self.random_point();
            self.targets.push(pt);
        }
        Ok(())
    }

    fn on_player_join(&mut self, player_id: &str) -> Result<(), WorldError> {
        if !self.players.contains_key(player_id) {
            let pos = self.random_point();
            self.players
                .insert(player_id.to_string(), GridPlayerState { pos, score: 0 });
        }
        Ok(())
    }

    fn on_player_leave(&mut self, player_id: &str) -> Result<(), WorldError> {
        self.players.remove(player_id);
        Ok(())
    }

    fn step(
        &mut self,
        tick: u64,
        commands: &HashMap<PlayerId, Self::Command>,
        _dt: f64,
    ) -> Result<(), WorldError> {
        self.tick = tick;
        let max_x = self.config.width - 1;
        let max_y = self.config.height - 1;

        for (player_id, player) in &mut self.players {
            if let Some(cmd) = commands.get(player_id) {
                let dx = cmd.dx.clamp(-1, 1);
                let dy = cmd.dy.clamp(-1, 1);
                player.pos.x = (player.pos.x + dx).clamp(0, max_x);
                player.pos.y = (player.pos.y + dy).clamp(0, max_y);
            }
        }

        let player_ids: Vec<PlayerId> = self.players.keys().cloned().collect();
        for pid in player_ids {
            let pos = self.players[&pid].pos;
            for i in 0..self.targets.len() {
                if self.targets[i] == pos {
                    if let Some(p) = self.players.get_mut(&pid) {
                        p.score += 1;
                    }
                    self.targets[i] = self.random_point();
                }
            }
        }
        Ok(())
    }

    fn snapshot(&self, _viewer: Option<&str>) -> Self::StateSnapshot {
        GridDemoSnapshot {
            game: WorldModule::game_id(self).to_string(),
            seed: self.seed.clone(),
            tick: self.tick,
            width: self.config.width,
            height: self.config.height,
            players: self.players.clone(),
            targets: self.targets.clone(),
        }
    }

    fn is_round_finished(&self) -> bool {
        self.config
            .max_ticks
            .is_some_and(|limit| self.tick >= limit)
    }

    fn summary(&self) -> Self::RoundSummary {
        let scores = self
            .players
            .iter()
            .map(|(k, v)| (k.clone(), v.score))
            .collect();
        GridDemoSummary {
            game: WorldModule::game_id(self),
            seed: self.seed.clone(),
            final_tick: self.tick,
            scores,
        }
    }

    fn restore_snapshot_json(&mut self, snapshot: Value) -> Result<(), WorldError> {
        let snap: GridDemoSnapshot = serde_json::from_value(snapshot).map_err(|e| {
            WorldError::InvalidConfig(format!("некорректный снимок grid-demo: {e}"))
        })?;
        self.seed = snap.seed;
        self.tick = snap.tick;
        self.config.width = snap.width.max(1);
        self.config.height = snap.height.max(1);
        self.players = snap.players;
        self.targets = snap.targets;
        self.rng = SeededRng::from_seed(&format!("{}:{}", self.seed, self.tick));
        Ok(())
    }
}
