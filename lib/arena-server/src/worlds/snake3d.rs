//! Локальная реализация правил мира `snake3d` (`DatsNewWay` / `Snake3D API v1.0`).

use crate::world::{PlayerId, WorldError, WorldModule};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};

const SECTOR_SIZE: i32 = 30;
const ORTHO_DIRS: [[i32; 3]; 6] = [
    [1, 0, 0],
    [-1, 0, 0],
    [0, 1, 0],
    [0, -1, 0],
    [0, 0, 1],
    [0, 0, -1],
];

/// Простой детерминированный PRNG (`SplitMix64`) без внешних зависимостей.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    fn from_seed_str(seed: &str) -> Self {
        let mut h = 0xcbf2_9ce4_8422_2325_u64;
        for b in seed.as_bytes() {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        Self {
            state: h ^ 0x9e37_79b9_7f4a_7c15,
        }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn gen_range_i32(&mut self, low: i32, high_exclusive: i32) -> i32 {
        if high_exclusive <= low {
            return low;
        }
        let span = (high_exclusive - low) as u64;
        low + (self.next_u64() % span) as i32
    }
}

/// Конфигурация мира `snake3d`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Snake3DConfig {
    pub map_size: [i32; 3],
    pub revive_timeout_sec: u64,
    pub round_ticks: u64,
    pub fence_clusters: usize,
    pub ordinary_food_target: usize,
    pub golden_food_initial: usize,
    pub suspicious_food_target: usize,
}

impl Default for Snake3DConfig {
    fn default() -> Self {
        Self {
            map_size: [180, 180, 60],
            revive_timeout_sec: 60,
            round_ticks: 3600,
            fence_clusters: 45,
            ordinary_food_target: 180,
            golden_food_initial: 12,
            suspicious_food_target: 25,
        }
    }
}

/// Команда управления змейками игрока (`command.Player`).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Snake3DCommand {
    #[serde(default)]
    pub snakes: Vec<SnakeMoveInput>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnakeMoveInput {
    pub id: String,
    pub direction: [i32; 3],
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnakeState {
    pub id: String,
    pub direction: [i32; 3],
    pub old_direction: [i32; 3],
    pub geometry: Vec<[i32; 3]>,
    pub death_count: u64,
    pub status: String,
    pub revive_remain_ms: u64,
    pub kills: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerState {
    pub name: String,
    pub points: i64,
    pub snakes: Vec<SnakeState>,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FoodItem {
    pub c: [i32; 3],
    pub base_points: i64,
    pub points: i64,
    /// `0` = обычный, `1` = золотой (`x10`), `2` = сомнительный (`rand(-5, 5)`).
    pub food_type: u8,
    pub multiplier: i64,
}

/// Ответ `dto.MoveResponse`, совместимый с `Snake3D API v1.0`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveResponseSnapshot {
    pub map_size: [i32; 3],
    pub name: String,
    pub points: i64,
    pub fences: Vec<[i32; 3]>,
    pub snakes: Vec<ViewSnake>,
    pub enemies: Vec<ViewEnemy>,
    pub food: Vec<ViewFood>,
    pub special_food: ViewSpecialFood,
    pub turn: u64,
    pub revive_timeout_sec: u64,
    pub tick_remain_ms: u64,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewSnake {
    pub id: String,
    pub direction: [i32; 3],
    pub old_direction: [i32; 3],
    pub geometry: Vec<[i32; 3]>,
    pub death_count: u64,
    pub status: String,
    pub revive_remain_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewEnemy {
    pub geometry: Vec<[i32; 3]>,
    pub status: String,
    pub kills: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ViewFood {
    pub c: [i32; 3],
    pub points: i64,
    #[serde(rename = "type")]
    pub food_type: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ViewSpecialFood {
    pub golden: Vec<[i32; 3]>,
    pub suspicious: Vec<[i32; 3]>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Snake3DSummary {
    pub turn: u64,
    pub scores: BTreeMap<String, i64>,
    pub deaths: BTreeMap<String, u64>,
}

/// Мир `snake3d` (`WorldModule`).
#[derive(Debug, Clone)]
pub struct Snake3DWorld {
    config: Snake3DConfig,
    rng: SplitMix64,
    turn: u64,
    fences: HashSet<[i32; 3]>,
    foods: HashMap<[i32; 3], FoodItem>,
    players: BTreeMap<PlayerId, PlayerState>,
    last_level: u64,
}

impl Default for Snake3DWorld {
    fn default() -> Self {
        let mut world = Self {
            config: Snake3DConfig::default(),
            rng: SplitMix64::from_seed_str("snake3d-default"),
            turn: 0,
            fences: HashSet::new(),
            foods: HashMap::new(),
            players: BTreeMap::new(),
            last_level: 1,
        };
        let _ = world.init(Snake3DConfig::default(), "snake3d-default");
        world
    }
}

impl Snake3DWorld {
    fn price_level(&self) -> u64 {
        let total = self.config.round_ticks.max(10);
        let lvl = 1 + (self.turn.saturating_mul(10)) / total;
        lvl.min(10)
    }

    fn in_bounds(&self, p: [i32; 3]) -> bool {
        p[0] >= 0
            && p[1] >= 0
            && p[2] >= 0
            && p[0] < self.config.map_size[0]
            && p[1] < self.config.map_size[1]
            && p[2] < self.config.map_size[2]
    }

    fn base_cell_price(&self, p: [i32; 3]) -> i64 {
        let cx = self.config.map_size[0] as f64 * 0.5;
        let cy = self.config.map_size[1] as f64 * 0.5;
        let cz = self.config.map_size[2] as f64 * 0.5;
        let max_d = (cx * cx + cy * cy + cz * cz).sqrt().max(1.0);
        let dx = p[0] as f64 - cx;
        let dy = p[1] as f64 - cy;
        let dz = p[2] as f64 - cz;
        let dist = (dx * dx + dy * dy + dz * dz).sqrt();
        let center_ratio = (1.0 - dist / max_d).clamp(0.0, 1.0);
        (1.0 + 47.0 * center_ratio.powf(1.8)).round().max(1.0) as i64
    }

    fn is_occupied(&self, p: [i32; 3]) -> bool {
        if self.fences.contains(&p) || self.foods.contains_key(&p) {
            return true;
        }
        for pl in self.players.values() {
            for s in &pl.snakes {
                if s.status == "alive" && s.geometry.contains(&p) {
                    return true;
                }
            }
        }
        false
    }

    fn random_free_cell(&mut self) -> [i32; 3] {
        for _ in 0..500 {
            let p = [
                self.rng.gen_range_i32(0, self.config.map_size[0]),
                self.rng.gen_range_i32(0, self.config.map_size[1]),
                self.rng.gen_range_i32(0, self.config.map_size[2]),
            ];
            if !self.is_occupied(p) {
                return p;
            }
        }
        [0, 0, 0]
    }

    fn spawn_food(&mut self, food_type: u8, level: u64) {
        let c = self.random_free_cell();
        let base_points = self.base_cell_price(c);
        let multiplier = match food_type {
            1 => 10,
            2 => {
                const CHOICES: [i64; 8] = [-5, -4, -3, -2, 2, 3, 4, 5];
                CHOICES[(self.rng.next_u64() as usize) % CHOICES.len()]
            }
            _ => 1,
        };
        let points = base_points * (level as i64) * multiplier;
        self.foods.insert(
            c,
            FoodItem {
                c,
                base_points,
                points,
                food_type,
                multiplier,
            },
        );
    }

    fn replenish_food(&mut self) {
        let level = self.price_level();
        if level != self.last_level {
            self.last_level = level;
            // По доке: цена оставшихся золотых и сомнительных растёт при каждом повышении уровня
            for item in self.foods.values_mut() {
                if item.food_type == 1 || item.food_type == 2 {
                    item.points = item.base_points * (level as i64) * item.multiplier;
                }
            }
        }

        let ordinary_cnt = self.foods.values().filter(|f| f.food_type == 0).count();
        for _ in ordinary_cnt..self.config.ordinary_food_target {
            self.spawn_food(0, level);
        }
        let suspicious_cnt = self.foods.values().filter(|f| f.food_type == 2).count();
        for _ in suspicious_cnt..self.config.suspicious_food_target {
            self.spawn_food(2, level);
        }
    }

    fn sector_of(p: [i32; 3]) -> [i32; 3] {
        [
            p[0].div_euclid(SECTOR_SIZE),
            p[1].div_euclid(SECTOR_SIZE),
            p[2].div_euclid(SECTOR_SIZE),
        ]
    }

    fn in_visible_sectors(p: [i32; 3], viewer_sectors: &[[i32; 3]]) -> bool {
        let s = Self::sector_of(p);
        viewer_sectors.iter().any(|vs| {
            (s[0] - vs[0]).abs() <= 1 && (s[1] - vs[1]).abs() <= 1 && (s[2] - vs[2]).abs() <= 1
        })
    }

    fn is_valid_ortho_dir(d: [i32; 3]) -> bool {
        d[0].abs() + d[1].abs() + d[2].abs() == 1
    }

    fn make_snake_id(&mut self, player_id: &str, idx: usize) -> String {
        let r = self.rng.next_u64();
        format!(
            "{:08x}-{:04x}-4{:03x}-8{:03x}-{:012x}",
            (r >> 32) as u32,
            ((r >> 16) & 0xffff) as u16,
            (r & 0x0fff) as u16,
            ((idx as u64 ^ player_id.len() as u64) & 0x0fff) as u16,
            self.rng.next_u64() & 0xffff_ffff_ffff
        )
    }

    /// Возвращает снимок с явным `tick_remain_ms`.
    pub fn snapshot_with_remain(
        &self,
        viewer: Option<&str>,
        tick_remain_ms: u64,
    ) -> MoveResponseSnapshot {
        let viewer_id = viewer.or_else(|| self.players.keys().next().map(String::as_str));

        let (name, points, own_snakes, errors, viewer_sectors) =
            if let Some(pl) = viewer_id.and_then(|vid| self.players.get(vid)) {
                let sectors = if viewer.is_some() {
                    let mut secs = Vec::new();
                    for s in &pl.snakes {
                        if s.status == "alive" {
                            if let Some(&head) = s.geometry.first() {
                                secs.push(Self::sector_of(head));
                            }
                        }
                    }
                    Some(secs)
                } else {
                    None
                };
                let vs = pl
                    .snakes
                    .iter()
                    .map(|s| ViewSnake {
                        id: s.id.clone(),
                        direction: s.direction,
                        old_direction: s.old_direction,
                        geometry: s.geometry.clone(),
                        death_count: s.death_count,
                        status: s.status.clone(),
                        revive_remain_ms: s.revive_remain_ms,
                    })
                    .collect();
                (pl.name.clone(), pl.points, vs, pl.errors.clone(), sectors)
            } else {
                ("observer".to_string(), 0, Vec::new(), Vec::new(), None)
            };

        let is_vis = |p: [i32; 3]| -> bool {
            match &viewer_sectors {
                Some(secs) => Self::in_visible_sectors(p, secs),
                None => true,
            }
        };

        let fences: Vec<[i32; 3]> = self.fences.iter().copied().filter(|&p| is_vis(p)).collect();

        let mut enemies = Vec::new();
        for (pid, pl) in &self.players {
            if viewer_id == Some(pid.as_str()) {
                continue;
            }
            for s in &pl.snakes {
                if s.status == "alive" && s.geometry.iter().any(|&p| is_vis(p)) {
                    enemies.push(ViewEnemy {
                        geometry: s.geometry.clone(),
                        status: s.status.clone(),
                        kills: s.kills,
                    });
                }
            }
        }

        let mut food = Vec::new();
        let mut special_food = ViewSpecialFood::default();
        for item in self.foods.values() {
            if !is_vis(item.c) {
                continue;
            }
            let visible_pts = if item.food_type == 2 { 0 } else { item.points };
            food.push(ViewFood {
                c: item.c,
                points: visible_pts,
                food_type: item.food_type,
            });
            if item.food_type == 1 {
                special_food.golden.push(item.c);
            } else if item.food_type == 2 {
                special_food.suspicious.push(item.c);
            }
        }

        MoveResponseSnapshot {
            map_size: self.config.map_size,
            name,
            points,
            fences,
            snakes: own_snakes,
            enemies,
            food,
            special_food,
            turn: self.turn,
            revive_timeout_sec: self.config.revive_timeout_sec,
            tick_remain_ms,
            errors,
        }
    }
}

impl WorldModule for Snake3DWorld {
    type Config = Snake3DConfig;
    type Command = Snake3DCommand;
    type StateSnapshot = MoveResponseSnapshot;
    type RoundSummary = Snake3DSummary;

    fn game_id(&self) -> &'static str {
        "snake3d"
    }

    fn init(&mut self, config: Self::Config, seed: &str) -> Result<(), WorldError> {
        if config.map_size.iter().any(|&v| v < 5) {
            return Err(WorldError::InvalidConfig(
                "map_size должен быть >= 5 по каждой оси".to_string(),
            ));
        }
        self.config = config;
        self.rng = SplitMix64::from_seed_str(seed);
        self.turn = 0;
        self.last_level = 1;
        self.fences.clear();
        self.foods.clear();
        self.players.clear();

        // Генерация связных 3D-препятствий (кластеров стен)
        for _ in 0..self.config.fence_clusters {
            let mut cur = [
                self.rng.gen_range_i32(2, self.config.map_size[0] - 2),
                self.rng.gen_range_i32(2, self.config.map_size[1] - 2),
                self.rng.gen_range_i32(1, self.config.map_size[2] - 1),
            ];
            let cluster_len = self.rng.gen_range_i32(8, 28);
            for _ in 0..cluster_len {
                if self.in_bounds(cur) {
                    self.fences.insert(cur);
                }
                let dir = ORTHO_DIRS[(self.rng.next_u64() as usize) % ORTHO_DIRS.len()];
                cur = [cur[0] + dir[0], cur[1] + dir[1], cur[2] + dir[2]];
            }
        }

        // Генерация золотых мандаринов (только в начале раунда), обычных и сомнительных
        for _ in 0..self.config.golden_food_initial {
            self.spawn_food(1, 1);
        }
        self.replenish_food();
        Ok(())
    }

    fn on_player_join(&mut self, player_id: &str) -> Result<(), WorldError> {
        if self.players.contains_key(player_id) {
            return Ok(());
        }
        let mut snakes = Vec::with_capacity(3);
        for i in 0..3 {
            let spawn = self.random_free_cell();
            let id = self.make_snake_id(player_id, i);
            snakes.push(SnakeState {
                id,
                direction: [0, 0, 0],
                old_direction: [0, 0, 0],
                geometry: vec![spawn],
                death_count: 0,
                status: "alive".to_string(),
                revive_remain_ms: 0,
                kills: 0,
            });
        }
        self.players.insert(
            player_id.to_string(),
            PlayerState {
                name: player_id.to_string(),
                points: 0,
                snakes,
                errors: Vec::new(),
            },
        );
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
        self.turn = tick;
        let dt_ms = (dt * 1000.0).round().max(1.0) as u64;

        // 0. Очищаем ошибки и обрабатываем таймеры возрождения мёртвых змеек
        let mut to_revive: Vec<(String, usize)> = Vec::new();
        for (pid, pl) in &mut self.players {
            pl.errors.clear();
            for (idx, s) in pl.snakes.iter_mut().enumerate() {
                if s.status == "dead" {
                    s.revive_remain_ms = s.revive_remain_ms.saturating_sub(dt_ms);
                    if s.revive_remain_ms == 0 {
                        to_revive.push((pid.clone(), idx));
                    }
                }
            }
        }
        for (pid, idx) in to_revive {
            let spawn = self.random_free_cell();
            if let Some(pl) = self.players.get_mut(&pid) {
                if let Some(s) = pl.snakes.get_mut(idx) {
                    s.status = "alive".to_string();
                    s.geometry = vec![spawn];
                    s.direction = [0, 0, 0];
                    s.old_direction = [0, 0, 0];
                }
            }
        }

        // 1. Применяем корректные команды и двигаем все живые змейки
        for (pid, pl) in &mut self.players {
            let cmd_map: HashMap<&str, [i32; 3]> = commands
                .get(pid)
                .map(|c| {
                    c.snakes
                        .iter()
                        .map(|m| (m.id.as_str(), m.direction))
                        .collect()
                })
                .unwrap_or_default();

            for sid_str in cmd_map.keys() {
                if !pl.snakes.iter().any(|s| s.id == *sid_str) {
                    pl.errors.push(format!("unknown snake id: {sid_str}"));
                }
            }

            for s in &mut pl.snakes {
                if s.status != "alive" {
                    if cmd_map.contains_key(s.id.as_str()) {
                        pl.errors.push(format!("snake {} is dead", s.id));
                    }
                    continue;
                }

                if let Some(&new_dir) = cmd_map.get(s.id.as_str()) {
                    let cur_dir = if s.direction != [0, 0, 0] {
                        s.direction
                    } else {
                        s.old_direction
                    };
                    let is_reverse =
                        cur_dir != [0, 0, 0] && new_dir == [-cur_dir[0], -cur_dir[1], -cur_dir[2]];
                    if !Self::is_valid_ortho_dir(new_dir) || is_reverse {
                        pl.errors.push(format!(
                            "invalid direction {:?} for snake {}",
                            new_dir, s.id
                        ));
                    } else {
                        s.direction = new_dir;
                    }
                }

                if s.direction != [0, 0, 0] {
                    if let Some(&head) = s.geometry.first() {
                        let new_head = [
                            head[0] + s.direction[0],
                            head[1] + s.direction[1],
                            head[2] + s.direction[2],
                        ];
                        let eats = self.foods.contains_key(&new_head);
                        s.geometry.insert(0, new_head);
                        if !eats {
                            s.geometry.pop();
                        }
                        s.old_direction = s.direction;
                    }
                }
            }
        }

        // 2. Определяем пересечения голов всех живых змеек
        let mut occupied_segments: HashMap<[i32; 3], Vec<(String, usize, usize)>> = HashMap::new();
        for (pid, pl) in &self.players {
            for (sidx, s) in pl.snakes.iter().enumerate() {
                if s.status != "alive" {
                    continue;
                }
                for (seg_idx, &cell) in s.geometry.iter().enumerate() {
                    occupied_segments
                        .entry(cell)
                        .or_default()
                        .push((pid.clone(), sidx, seg_idx));
                }
            }
        }

        let mut destroyed: Vec<(String, usize)> = Vec::new();
        let mut kill_credits: Vec<(String, usize)> = Vec::new();
        let mut fences_to_destroy: Vec<[i32; 3]> = Vec::new();

        for (pid, pl) in &self.players {
            for (sidx, s) in pl.snakes.iter().enumerate() {
                if s.status != "alive" {
                    continue;
                }
                let Some(&head) = s.geometry.first() else {
                    continue;
                };
                if !self.in_bounds(head) {
                    destroyed.push((pid.clone(), sidx));
                    continue;
                }
                if self.fences.contains(&head) {
                    destroyed.push((pid.clone(), sidx));
                    fences_to_destroy.push(head);
                    continue;
                }
                if let Some(occupants) = occupied_segments.get(&head) {
                    let hit_other = occupants
                        .iter()
                        .any(|(opid, osidx, oseg)| !(opid == pid && *osidx == sidx && *oseg == 0));
                    if hit_other {
                        destroyed.push((pid.clone(), sidx));
                        for (opid, osidx, _) in occupants {
                            if !(opid == pid && *osidx == sidx) {
                                kill_credits.push((opid.clone(), *osidx));
                            }
                        }
                    }
                }
            }
        }

        // 3. Обработка столкновений (уничтожение змейки, разрушение пикселя стены, kills, -10% очков)
        for fence_cell in fences_to_destroy {
            self.fences.remove(&fence_cell);
        }
        for (kpid, ksidx) in kill_credits {
            if let Some(pl) = self.players.get_mut(&kpid) {
                if let Some(s) = pl.snakes.get_mut(ksidx) {
                    s.kills += 1;
                }
            }
        }
        for (dpid, dsidx) in destroyed {
            if let Some(pl) = self.players.get_mut(&dpid) {
                if let Some(s) = pl.snakes.get_mut(dsidx) {
                    if s.status == "alive" {
                        s.status = "dead".to_string();
                        s.geometry.clear();
                        s.death_count += 1;
                        s.direction = [0, 0, 0];
                        s.old_direction = [0, 0, 0];
                        s.revive_remain_ms = self.config.revive_timeout_sec * 1000;
                    }
                }
                if pl.points > 0 {
                    let penalty = (pl.points as f64 * 0.10).round() as i64;
                    pl.points -= penalty;
                }
            }
        }

        // 4. Поедание мандаринов выжившими змейками (деление очков поровну)
        let mut eaters_by_food: HashMap<[i32; 3], Vec<String>> = HashMap::new();
        for (pid, pl) in &self.players {
            for s in &pl.snakes {
                if s.status == "alive" {
                    if let Some(&head) = s.geometry.first() {
                        if self.foods.contains_key(&head) {
                            eaters_by_food.entry(head).or_default().push(pid.clone());
                        }
                    }
                }
            }
        }
        for (food_pos, eaters) in eaters_by_food {
            if let Some(item) = self.foods.remove(&food_pos) {
                let share = item.points / (eaters.len() as i64).max(1);
                for pid in eaters {
                    if let Some(pl) = self.players.get_mut(&pid) {
                        pl.points += share;
                    }
                }
            }
        }

        self.replenish_food();
        Ok(())
    }

    fn snapshot(&self, viewer: Option<&str>) -> Self::StateSnapshot {
        self.snapshot_with_remain(viewer, 1000)
    }

    fn is_round_finished(&self) -> bool {
        self.config.round_ticks > 0 && self.turn >= self.config.round_ticks
    }

    fn summary(&self) -> Self::RoundSummary {
        let mut scores = BTreeMap::new();
        let mut deaths = BTreeMap::new();
        for (pid, pl) in &self.players {
            scores.insert(pid.clone(), pl.points);
            let d: u64 = pl.snakes.iter().map(|s| s.death_count).sum();
            deaths.insert(pid.clone(), d);
        }
        Snake3DSummary {
            turn: self.turn,
            scores,
            deaths,
        }
    }

    fn restore_snapshot_json(&mut self, snapshot: Value) -> Result<(), WorldError> {
        let parsed: MoveResponseSnapshot = serde_json::from_value(snapshot)
            .map_err(|e| WorldError::InvalidConfig(e.to_string()))?;

        self.config.map_size = parsed.map_size;
        self.config.revive_timeout_sec = parsed.revive_timeout_sec;
        self.turn = parsed.turn;
        self.fences = parsed.fences.into_iter().collect();
        self.foods.clear();

        let golden_set: HashSet<[i32; 3]> = parsed.special_food.golden.into_iter().collect();
        let susp_set: HashSet<[i32; 3]> = parsed.special_food.suspicious.into_iter().collect();
        for f in parsed.food {
            let ftype = if golden_set.contains(&f.c) {
                1
            } else if susp_set.contains(&f.c) {
                2
            } else {
                f.food_type
            };
            self.foods.insert(
                f.c,
                FoodItem {
                    c: f.c,
                    base_points: f.points.max(1),
                    points: f.points,
                    food_type: ftype,
                    multiplier: 1,
                },
            );
        }

        self.players.clear();
        let own_snakes = parsed
            .snakes
            .into_iter()
            .map(|s| SnakeState {
                id: s.id,
                direction: s.direction,
                old_direction: s.old_direction,
                geometry: s.geometry,
                death_count: s.death_count,
                status: s.status,
                revive_remain_ms: s.revive_remain_ms,
                kills: 0,
            })
            .collect();
        self.players.insert(
            parsed.name.clone(),
            PlayerState {
                name: parsed.name,
                points: parsed.points,
                snakes: own_snakes,
                errors: parsed.errors,
            },
        );
        Ok(())
    }
}
