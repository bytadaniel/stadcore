//! Референсный непрерывный 2D-мир с векторной физикой и монетками (`datsmagic-lite`).

use crate::primitives::{SeededRng, Vec2};
use crate::world::{PlayerId, WorldError, WorldModule};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct DatsMagicLiteConfig {
    pub width: f64,
    pub height: f64,
    pub coin_count: usize,
    pub max_acceleration: f64,
    pub max_velocity: f64,
    pub friction: f64,
    pub pickup_radius: f64,
    pub max_ticks: Option<u64>,
}

impl Default for DatsMagicLiteConfig {
    fn default() -> Self {
        Self {
            width: 1000.0,
            height: 1000.0,
            coin_count: 20,
            max_acceleration: 120.0,
            max_velocity: 180.0,
            friction: 0.92,
            pickup_radius: 24.0,
            max_ticks: None,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct DatsMagicLiteCommand {
    pub ax: f64,
    pub ay: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CarpetLiteState {
    pub pos: Vec2,
    pub vel: Vec2,
    pub score: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatsMagicLiteSnapshot {
    pub game: String,
    pub seed: String,
    pub tick: u64,
    pub width: f64,
    pub height: f64,
    pub players: BTreeMap<PlayerId, CarpetLiteState>,
    pub coins: Vec<Vec2>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DatsMagicLiteSummary {
    pub game: &'static str,
    pub seed: String,
    pub final_tick: u64,
    pub scores: BTreeMap<PlayerId, u32>,
}

pub struct DatsMagicLiteWorld {
    seed: String,
    tick: u64,
    config: DatsMagicLiteConfig,
    rng: SeededRng,
    players: BTreeMap<PlayerId, CarpetLiteState>,
    coins: Vec<Vec2>,
}

impl Default for DatsMagicLiteWorld {
    fn default() -> Self {
        Self {
            seed: String::new(),
            tick: 0,
            config: DatsMagicLiteConfig::default(),
            rng: SeededRng::from_seed("default"),
            players: BTreeMap::new(),
            coins: Vec::new(),
        }
    }
}

impl DatsMagicLiteWorld {
    fn random_pos(&mut self) -> Vec2 {
        Vec2::new(
            self.rng.gen_range_f64(0.0, self.config.width),
            self.rng.gen_range_f64(0.0, self.config.height),
        )
    }
}

impl WorldModule for DatsMagicLiteWorld {
    type Config = DatsMagicLiteConfig;
    type Command = DatsMagicLiteCommand;
    type StateSnapshot = DatsMagicLiteSnapshot;
    type RoundSummary = DatsMagicLiteSummary;

    fn game_id(&self) -> &'static str {
        "datsmagic-lite"
    }

    fn init(&mut self, config: Self::Config, seed: &str) -> Result<(), WorldError> {
        if config.width <= 0.0 || config.height <= 0.0 {
            return Err(WorldError::InvalidConfig(
                "width и height должны быть больше 0".to_string(),
            ));
        }
        self.seed = seed.to_string();
        self.tick = 0;
        self.config = config;
        self.rng = SeededRng::from_seed(seed);
        self.players.clear();
        self.coins.clear();
        for _ in 0..self.config.coin_count {
            let pos = self.random_pos();
            self.coins.push(pos);
        }
        Ok(())
    }

    fn on_player_join(&mut self, player_id: &str) -> Result<(), WorldError> {
        if !self.players.contains_key(player_id) {
            let pos = self.random_pos();
            self.players.insert(
                player_id.to_string(),
                CarpetLiteState {
                    pos,
                    vel: Vec2::ZERO,
                    score: 0,
                },
            );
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
        dt: f64,
    ) -> Result<(), WorldError> {
        self.tick = tick;
        let max_acc = self.config.max_acceleration;
        let max_vel = self.config.max_velocity;
        let friction = self.config.friction;
        let width = self.config.width;
        let height = self.config.height;

        for (player_id, player) in &mut self.players {
            let acc = commands
                .get(player_id)
                .map(|c| Vec2::new(c.ax, c.ay).clamp_length(max_acc))
                .unwrap_or(Vec2::ZERO);

            player.vel = (player.vel * friction + acc * dt).clamp_length(max_vel);
            player.pos += player.vel * dt;

            if player.pos.x < 0.0 {
                player.pos.x = 0.0;
                player.vel.x = 0.0;
            } else if player.pos.x > width {
                player.pos.x = width;
                player.vel.x = 0.0;
            }
            if player.pos.y < 0.0 {
                player.pos.y = 0.0;
                player.vel.y = 0.0;
            } else if player.pos.y > height {
                player.pos.y = height;
                player.vel.y = 0.0;
            }
        }

        let pickup_sq = self.config.pickup_radius * self.config.pickup_radius;
        let player_ids: Vec<PlayerId> = self.players.keys().cloned().collect();
        for pid in player_ids {
            let pos = self.players[&pid].pos;
            for i in 0..self.coins.len() {
                if (self.coins[i] - pos).length_squared() <= pickup_sq {
                    if let Some(p) = self.players.get_mut(&pid) {
                        p.score += 1;
                    }
                    self.coins[i] = self.random_pos();
                }
            }
        }

        Ok(())
    }

    fn snapshot(&self, _viewer: Option<&str>) -> Self::StateSnapshot {
        DatsMagicLiteSnapshot {
            game: WorldModule::game_id(self).to_string(),
            seed: self.seed.clone(),
            tick: self.tick,
            width: self.config.width,
            height: self.config.height,
            players: self.players.clone(),
            coins: self.coins.clone(),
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
        DatsMagicLiteSummary {
            game: WorldModule::game_id(self),
            seed: self.seed.clone(),
            final_tick: self.tick,
            scores,
        }
    }

    fn restore_snapshot_json(&mut self, snapshot: Value) -> Result<(), WorldError> {
        let snap: DatsMagicLiteSnapshot = serde_json::from_value(snapshot).map_err(|e| {
            WorldError::InvalidConfig(format!("некорректный снимок datsmagic-lite: {e}"))
        })?;
        self.seed = snap.seed;
        self.tick = snap.tick;
        self.config.width = snap.width.max(1.0);
        self.config.height = snap.height.max(1.0);
        self.players = snap.players;
        self.coins = snap.coins;
        self.rng = SeededRng::from_seed(&format!("{}:{}", self.seed, self.tick));
        Ok(())
    }
}
