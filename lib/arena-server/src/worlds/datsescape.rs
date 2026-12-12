//! DatsEscape local rules and API model. See DR-006 and FE-016.
mod generation;
mod simulation;
#[cfg(test)]
mod tests;
mod visibility;

use crate::world::{PlayerId, WorldError, WorldModule};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::{Arc, Mutex};

pub type Cell = [i32; 2];
const SQUAD_SIZE: usize = 5;
const RECALL_LIMIT: usize = 2;
const DIRS: [Cell; 4] = [[0, -1], [0, 1], [-1, 0], [1, 0]];
fn add(a: Cell, b: Cell) -> Cell {
    [a[0] + b[0], a[1] + b[1]]
}
fn distance(a: Cell, b: Cell) -> i64 {
    (i64::from(a[0]) - i64::from(b[0])).abs() + (i64::from(a[1]) - i64::from(b[1])).abs()
}
fn direction(name: &str) -> Option<Cell> {
    match name {
        "up" => Some(DIRS[0]),
        "down" => Some(DIRS[1]),
        "left" => Some(DIRS[2]),
        "right" => Some(DIRS[3]),
        _ => None,
    }
}
fn facing(d: Cell) -> &'static str {
    match d {
        [0, -1] => "up",
        [0, 1] => "down",
        [-1, 0] => "left",
        _ => "right",
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DatsEscapeConfig {
    pub round_ticks: Option<u64>,
    /// Legacy small-world setting; size takes precedence.
    pub radius: Option<i32>,
    pub size: Option<i32>,
    pub round_seconds: u64,
    pub spawn_count: usize,
    pub cluster_spawns: bool,
    pub coin_density: f64,
    pub cheese_density: f64,
    pub equipment_density: f64,
    pub bag_density: f64,
    /// Probability of carving an extra maze connection; lower values retain more dead ends.
    pub extra_connection_density: f64,
    pub pit_density: f64,
    pub teleport_density: f64,
    pub ball_density: f64,
    pub refill_every: u64,
}
impl Default for DatsEscapeConfig {
    fn default() -> Self {
        Self {
            round_ticks: Some(900),
            radius: None,
            size: None,
            round_seconds: 1200,
            spawn_count: 32,
            cluster_spawns: false,
            coin_density: 0.006,
            cheese_density: 0.006,
            equipment_density: 0.002,
            bag_density: 0.002,
            extra_connection_density: 0.02,
            // Calibrated against walked-cell and visible-ball samples; see DR-007.
            pit_density: 0.014,
            teleport_density: 0.007,
            ball_density: 0.002,
            refill_every: 20,
        }
    }
}
impl DatsEscapeConfig {
    fn width(&self) -> i32 {
        self.size.unwrap_or_else(|| {
            self.radius
                .map(|r| r.saturating_mul(2).saturating_add(1))
                .unwrap_or(900)
        })
    }
    fn ticks(&self) -> u64 {
        self.round_ticks.unwrap_or(900)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct MouseAction {
    pub id: String,
    #[serde(default)]
    pub path: Vec<Cell>,
    pub facing: Option<String>,
    pub heal: Option<u32>,
    pub target: Option<String>,
    #[serde(default)]
    pub boost: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DatsEscapeCommand {
    #[serde(rename = "roundId")]
    pub round_id: Option<String>,
    #[serde(rename = "turnNo")]
    pub turn_no: Option<u64>,
    #[serde(default)]
    pub mice: Vec<MouseAction>,
    #[serde(default)]
    pub recall: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
struct Loot {
    coins: u32,
    cheese: u32,
    boots: u32,
    belt: u32,
    armor: u32,
    cap: u32,
}
impl Loot {
    fn empty(&self) -> bool {
        self == &Self::default()
    }
    fn merge(&mut self, other: &Self) {
        self.coins += other.coins;
        self.cheese += other.cheese;
        self.boots += other.boots;
        self.belt += other.belt;
        self.armor += other.armor;
        self.cap += other.cap;
    }
    fn dto(&self, pos: Cell) -> Value {
        json!({"position":pos,"coins":self.coins,"cheese":self.cheese,"boots":self.boots,"belt":self.belt,"armor":self.armor,"cap":self.cap})
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Mouse {
    id: String,
    team: String,
    position: Cell,
    facing: String,
    hp: i32,
    loot: Loot,
    dash_ready: u64,
    immune_until: u64,
    spawn_age: u32,
    left_spawn: bool,
    walked: Vec<Cell>,
}
impl Mouse {
    fn speed(&self) -> usize {
        if self.loot.boots > 0 {
            7
        } else {
            5
        }
    }
    fn dto(&self, turn: u64) -> Value {
        json!({"id":self.id,"position":self.position,"facing":self.facing,
        "hp":self.hp,"speed":self.speed(),"dashCooldown":self.dash_ready.saturating_sub(turn+1),
        "immunityTurns":self.immune_until.saturating_sub(turn+1),
        "pocket":{"coins":self.loot.coins,"cheese":self.loot.cheese},
        "equipment":{"boots":self.loot.boots.min(1),"belt":self.loot.belt.min(1),"armor":self.loot.armor.min(1),"cap":self.loot.cap.min(1)}})
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
struct Player {
    team_id: String,
    points: u64,
    kills: u64,
    losses: u64,
    distance: u64,
    coins_delivered: u64,
    mice_evacuated: u64,
    trap_count: u64,
    rejected_commands: u64,
    expedition_lost: u64,
    respawn_at: Option<u64>,
    generation: u64,
    home_spawn: Option<usize>,
    current_spawn: Option<usize>,
    last_moves: Vec<Value>,
    trap_events: Vec<Value>,
    logs: VecDeque<Value>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Ball {
    position: Cell,
    direction: Cell,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
enum Trap {
    Pit,
    Teleport,
}
#[derive(Debug, Clone)]
struct Map {
    size: i32,
    floor: Vec<bool>,
    spawn_at: Vec<Option<usize>>,
    spawn_protected: Vec<bool>,
    spawns: Vec<Vec<Cell>>,
    exits: BTreeSet<Cell>,
    loot: BTreeMap<Cell, Loot>,
    traps: BTreeMap<Cell, Trap>,
}
impl Map {
    fn index(&self, p: Cell) -> Option<usize> {
        if p[0] >= 0 && p[1] >= 0 && p[0] < self.size && p[1] < self.size {
            Some(p[1] as usize * self.size as usize + p[0] as usize)
        } else {
            None
        }
    }
    fn open(&self, p: Cell) -> bool {
        self.index(p).is_some_and(|i| self.floor[i])
    }
    fn spawn(&self, p: Cell) -> Option<usize> {
        self.index(p).and_then(|i| self.spawn_at[i])
    }
    fn carve(&mut self, p: Cell) {
        if let Some(i) = self.index(p) {
            let r = self.size as f64 / 2.0 - 1.0;
            let c = self.size as f64 / 2.0;
            if (p[0] as f64 - c).hypot(p[1] as f64 - c) <= r {
                self.floor[i] = true;
            }
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Rng(u64);
impl Rng {
    fn seed(seed: &str) -> Self {
        let mut h = 0xcbf29ce484222325u64;
        for b in seed.bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        Self(h)
    }
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }
    fn range(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next() % n as u64) as usize
        }
    }
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Checkpoint {
    version: u32,
    config: DatsEscapeConfig,
    seed: String,
    turn: u64,
    rng: Rng,
    players: BTreeMap<String, Player>,
    mice: BTreeMap<String, Mouse>,
    balls: Vec<Ball>,
    loot_changes: Vec<(Cell, Option<Loot>)>,
    trap_ready: Vec<(Cell, u64)>,
    terrain_changes: Vec<(Cell, bool)>,
}
#[derive(Debug, Clone)]
pub struct DatsEscapeWorld {
    config: DatsEscapeConfig,
    seed: String,
    turn: u64,
    rng: Rng,
    map: Arc<Map>,
    players: BTreeMap<String, Player>,
    mice: BTreeMap<String, Mouse>,
    balls: Vec<Ball>,
    loot_changes: BTreeMap<Cell, Option<Loot>>,
    trap_ready: BTreeMap<Cell, u64>,
    terrain_changes: BTreeMap<Cell, bool>,
    visibility_scratch: Arc<Mutex<visibility::VisibilityScratch>>,
}
impl Default for DatsEscapeWorld {
    fn default() -> Self {
        Self {
            config: DatsEscapeConfig::default(),
            seed: String::new(),
            turn: 0,
            rng: Rng::seed(""),
            map: Arc::new(Map {
                size: 0,
                floor: vec![],
                spawn_at: vec![],
                spawn_protected: vec![],
                spawns: vec![],
                exits: BTreeSet::new(),
                loot: BTreeMap::new(),
                traps: BTreeMap::new(),
            }),
            players: BTreeMap::new(),
            mice: BTreeMap::new(),
            balls: vec![],
            loot_changes: BTreeMap::new(),
            trap_ready: BTreeMap::new(),
            terrain_changes: BTreeMap::new(),
            visibility_scratch: Arc::new(Mutex::new(visibility::VisibilityScratch::default())),
        }
    }
}
impl DatsEscapeWorld {
    fn round_id(&self) -> String {
        format!("stadescape-{}", self.seed)
    }
    fn checkpoint(&self) -> Checkpoint {
        Checkpoint {
            version: 1,
            config: self.config.clone(),
            seed: self.seed.clone(),
            turn: self.turn,
            rng: self.rng.clone(),
            players: self.players.clone(),
            mice: self.mice.clone(),
            balls: self.balls.clone(),
            loot_changes: self
                .loot_changes
                .iter()
                .map(|(p, l)| (*p, l.clone()))
                .collect(),
            trap_ready: self.trap_ready.iter().map(|(p, t)| (*p, *t)).collect(),
            terrain_changes: self.terrain_changes.iter().map(|(p, b)| (*p, *b)).collect(),
        }
    }
    fn loot_at(&self, p: Cell) -> Option<Loot> {
        self.loot_changes
            .get(&p)
            .cloned()
            .unwrap_or_else(|| self.map.loot.get(&p).cloned())
    }
    fn set_loot(&mut self, p: Cell, loot: Loot) {
        self.loot_changes.insert(p, (!loot.empty()).then_some(loot));
    }
    fn log(&mut self, pid: &str, message: String) {
        let turn = self.turn;
        if let Some(p) = self.players.get_mut(pid) {
            if p.logs.len() >= 200 {
                p.logs.pop_front();
            }
            p.logs.push_back(json!({"time":turn*self.config.round_seconds/self.config.ticks(),"message":format!("turn {turn}: {message}")}));
        }
    }
}
impl WorldModule for DatsEscapeWorld {
    type Config = DatsEscapeConfig;
    type Command = DatsEscapeCommand;
    type StateSnapshot = Value;
    type RoundSummary = Value;
    fn game_id(&self) -> &'static str {
        "stadescape"
    }
    fn init(&mut self, config: Self::Config, seed: &str) -> Result<(), WorldError> {
        let size = config.width();
        if !(25..=1200).contains(&size)
            || config.ticks() == 0
            || config.ticks() > 1_000_000
            || config.round_seconds == 0
            || config.round_seconds > 86_400
            || config.spawn_count == 0
            || config.spawn_count > 900
        {
            return Err(WorldError::InvalidConfig(
                "size must be 25..1200, ticks/duration/spawns positive, at most 900 spawns".into(),
            ));
        }
        for p in [
            config.coin_density,
            config.cheese_density,
            config.equipment_density,
            config.bag_density,
            config.extra_connection_density,
            config.pit_density,
            config.teleport_density,
            config.ball_density,
        ] {
            if !p.is_finite() || !(0.0..=0.1).contains(&p) {
                return Err(WorldError::InvalidConfig(
                    "densities must be finite and in 0..0.1".into(),
                ));
            }
        }
        self.config = config;
        self.seed = seed.into();
        self.turn = 0;
        self.rng = Rng::seed(seed);
        self.players.clear();
        self.mice.clear();
        self.loot_changes.clear();
        self.trap_ready.clear();
        self.terrain_changes.clear();
        let (map, balls) = generation::generate(&self.config, &mut self.rng);
        self.map = Arc::new(map);
        self.balls = balls;
        Ok(())
    }
    fn on_player_join(&mut self, pid: &str) -> Result<(), WorldError> {
        if !self.players.contains_key(pid) {
            let mut rng = Rng::seed(pid);
            self.players.insert(
                pid.into(),
                Player {
                    team_id: format!("team-{:016x}", rng.next()),
                    ..Default::default()
                },
            );
            self.spawn_player(pid);
        }
        Ok(())
    }
    fn on_player_leave(&mut self, pid: &str) -> Result<(), WorldError> {
        self.players.remove(pid);
        self.mice.retain(|_, m| m.team != pid);
        Ok(())
    }
    fn validate_command(&self, pid: &str, cmd: &Self::Command) -> Result<(), WorldError> {
        self.validate(pid, cmd)
    }
    fn step(
        &mut self,
        tick: u64,
        commands: &HashMap<PlayerId, Self::Command>,
        _dt: f64,
    ) -> Result<(), WorldError> {
        self.advance(tick, commands);
        Ok(())
    }
    fn snapshot(&self, viewer: Option<&str>) -> Value {
        self.api_snapshot(viewer)
    }
    fn checkpoint_json(&self) -> Result<Value, WorldError> {
        Ok(json!({"_checkpoint": self.checkpoint()}))
    }
    fn is_round_finished(&self) -> bool {
        self.turn >= self.config.ticks()
    }
    fn summary(&self) -> Value {
        let scores: BTreeMap<_, _> = self
            .players
            .iter()
            .map(|(id, p)| (id.clone(), p.points))
            .collect();
        let kills: BTreeMap<_, _> = self
            .players
            .iter()
            .map(|(id, p)| (id.clone(), p.kills))
            .collect();
        let players: Vec<_> = self
            .players
            .iter()
            .map(|(id, p)| {
                json!({
                    "id": id, "player": p.team_id, "score": p.points, "kills": p.kills,
                    "losses": p.losses, "distance": p.distance,
                    "coins": p.coins_delivered, "evacuated": p.mice_evacuated,
                    "traps": p.trap_count, "rejected_commands": p.rejected_commands
                })
            })
            .collect();
        json!({"turn":self.turn,"scores":scores,"kills":kills,"players":players})
    }
    fn round_clock(&self) -> Option<(u64, u64)> {
        Some((self.config.ticks(), self.config.round_seconds * 1000))
    }
    fn player_logs(&self, pid: &str) -> Value {
        json!(self
            .players
            .get(pid)
            .map(|p| p.logs.iter().cloned().collect::<Vec<_>>())
            .unwrap_or_default())
    }
    fn restore_snapshot_json(&mut self, snapshot: Value) -> Result<(), WorldError> {
        if let Some(raw) = snapshot.get("_checkpoint") {
            let cp: Checkpoint = serde_json::from_value(raw.clone())?;
            if cp.version != 1 {
                return Err(WorldError::InvalidConfig(
                    "unsupported checkpoint version".into(),
                ));
            }
            // Regenerate static terrain only when the seed/config changes.
            if self
                .terrain_changes
                .iter()
                .map(|(p, b)| (*p, *b))
                .collect::<Vec<_>>()
                != cp.terrain_changes
                || self.seed != cp.seed
                || serde_json::to_value(&self.config)? != serde_json::to_value(&cp.config)?
            {
                self.init(cp.config.clone(), &cp.seed)?;
            }
            for (p, open) in &cp.terrain_changes {
                if let Some(i) = self.map.index(*p) {
                    Arc::make_mut(&mut self.map).floor[i] = *open;
                }
            }
            self.config = cp.config;
            self.seed = cp.seed;
            self.turn = cp.turn;
            self.rng = cp.rng;
            self.players = cp.players;
            self.mice = cp.mice;
            self.balls = cp.balls;
            self.loot_changes = cp.loot_changes.into_iter().collect();
            self.trap_ready = cp.trap_ready.into_iter().collect();
            self.terrain_changes = cp.terrain_changes.into_iter().collect();
            return Ok(());
        }
        self.restore_external(snapshot)
    }
}
