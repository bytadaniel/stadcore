//! Occluded 180 degree personal vision, combined only at final positions.
use super::*;
use std::sync::MutexGuard;

#[derive(Debug, Clone, Default)]
pub(super) struct VisibilityScratch {
    mask: Vec<u64>,
    generation: u64,
}

pub(super) struct Visibility<'a> {
    scratch: MutexGuard<'a, VisibilityScratch>,
    generation: u64,
    ids: Vec<String>,
    visible: Vec<Cell>,
    size: i32,
}
impl Visibility<'_> {
    fn index(&self, p: Cell) -> Option<usize> {
        if p[0] >= 0 && p[1] >= 0 && p[0] < self.size && p[1] < self.size {
            Some(p[1] as usize * self.size as usize + p[0] as usize)
        } else {
            None
        }
    }
    fn mark(&mut self, p: Cell, bit: u8) {
        if let Some(i) = self.index(p) {
            let cell = &mut self.scratch.mask[i];
            if *cell >> 8 != self.generation {
                *cell = (self.generation << 8) | u64::from(bit);
                self.visible.push(p);
            } else {
                *cell |= u64::from(bit);
            }
        }
    }
    pub(super) fn contains(&self, p: Cell) -> bool {
        self.index(p)
            .is_some_and(|i| self.scratch.mask[i] >> 8 == self.generation)
    }
    pub(super) fn sees(&self, id: &str, p: Cell) -> bool {
        self.ids.iter().position(|m| m == id).is_some_and(|n| {
            self.index(p).is_some_and(|i| {
                self.scratch.mask[i] >> 8 == self.generation && self.scratch.mask[i] & (1 << n) != 0
            })
        })
    }
    fn seen_by(&self, p: Cell) -> Vec<String> {
        self.ids
            .iter()
            .filter(|id| self.sees(id, p))
            .cloned()
            .collect()
    }
}
struct Caster<'m, 'v, 's> {
    map: &'m Map,
    occupied: &'m BTreeSet<Cell>,
    origin: Cell,
    head: Cell,
    bit: u8,
    view: &'v mut Visibility<'s>,
}
impl Caster<'_, '_, '_> {
    fn mark(&mut self, p: Cell) {
        let d = [p[0] - self.origin[0], p[1] - self.origin[1]];
        if d[0] * self.head[0] + d[1] * self.head[1] >= 0 {
            self.view.mark(p, self.bit);
        }
    }
    // Recursive shadowcasting, each octant is split at opaque intervals.
    fn cast(&mut self, row: i32, mut start: f64, end: f64, transform: [i32; 4]) {
        if start < end {
            return;
        }
        let [xx, xy, yx, yy] = transform;
        let mut next_start = start;
        for depth in row..=self.map.size {
            let dy = -depth;
            let mut blocked = false;
            for dx in -depth..=0 {
                let left = (dx as f64 - 0.5) / (dy as f64 + 0.5);
                let right = (dx as f64 + 0.5) / (dy as f64 - 0.5);
                if start < right {
                    continue;
                }
                if end > left {
                    break;
                }
                let p = [
                    self.origin[0] + dx * xx + dy * xy,
                    self.origin[1] + dx * yx + dy * yy,
                ];
                let opaque = !self.map.open(p) || (p != self.origin && self.occupied.contains(&p));
                self.mark(p);
                if blocked {
                    if opaque {
                        next_start = right;
                    } else {
                        blocked = false;
                        start = next_start;
                    }
                } else if opaque {
                    blocked = true;
                    self.cast(depth + 1, start, left, transform);
                    next_start = right;
                }
            }
            if blocked {
                break;
            }
        }
    }
}
impl DatsEscapeWorld {
    pub(super) fn visibility(&self, viewer: Option<&str>) -> Visibility<'_> {
        let mut scratch = self
            .visibility_scratch
            .lock()
            .expect("visibility scratch poisoned");
        let cell_count = (self.map.size * self.map.size) as usize;
        if scratch.mask.len() != cell_count {
            scratch.mask.resize(cell_count, 0);
            scratch.generation = 0;
        }
        if scratch.generation >= (u64::MAX >> 8) {
            scratch.mask.fill(0);
            scratch.generation = 1;
        } else {
            scratch.generation += 1;
        }
        let generation = scratch.generation;
        let own: Vec<_> = self
            .mice
            .values()
            .filter(|m| m.hp > 0 && viewer.is_none_or(|pid| m.team == pid))
            .collect();
        let mut view = Visibility {
            scratch,
            generation,
            ids: own.iter().map(|m| m.id.clone()).collect(),
            visible: vec![],
            size: self.map.size,
        };
        let occupied = self
            .mice
            .values()
            .filter(|m| m.hp > 0)
            .map(|m| m.position)
            .collect();
        for (i, m) in own.into_iter().enumerate() {
            let bit = if viewer.is_none() { 1 } else { 1u8 << i };
            let head = direction(&m.facing).unwrap_or([0, -1]);
            let mut origins = vec![m.position];
            // Look around the forward edge of a parallel side wall.
            let front = add(m.position, head);
            let side = [-head[1], head[0]];
            if self.map.open(front)
                && [side, [-side[0], -side[1]]]
                    .into_iter()
                    .any(|d| !self.map.open(add(m.position, d)) && self.map.open(add(front, d)))
            {
                origins.push(front);
            }
            for origin in origins {
                let mut caster = Caster {
                    map: &self.map,
                    occupied: &occupied,
                    origin,
                    head,
                    bit,
                    view: &mut view,
                };
                caster.mark(origin);
                for t in [
                    [1, 0, 0, 1],
                    [0, 1, 1, 0],
                    [0, -1, 1, 0],
                    [-1, 0, 0, 1],
                    [-1, 0, 0, -1],
                    [0, -1, -1, 0],
                    [0, 1, -1, 0],
                    [1, 0, 0, -1],
                ] {
                    caster.cast(1, 1.0, 0.0, t);
                }
            }
        }
        view
    }
    pub(super) fn api_snapshot(&self, viewer: Option<&str>) -> Value {
        let view = self.visibility(viewer);
        let mut state = json!({"roundId":self.round_id(),"turnNo":self.turn,"nextTurnIn":self.config.round_seconds as f64/self.config.ticks()as f64,"size":[self.map.size,self.map.size]});
        let put = |state: &mut Value, key: &str, v: Vec<Value>| {
            if !v.is_empty() {
                state[key] = Value::Array(v);
            }
        };
        put(
            &mut state,
            "mice",
            self.mice
                .values()
                .filter(|m| viewer.is_none_or(|id| id == m.team))
                .map(|m| m.dto(self.turn))
                .collect(),
        );
        if let Some(pid) = viewer {
            let mut enemies = Vec::new();
            for m in self
                .mice
                .values()
                .filter(|m| m.team != pid && view.contains(m.position))
            {
                let mut e = m.dto(self.turn);
                e["seenBy"] = json!(view.seen_by(m.position));
                e["teamId"] = json!(self.players[&m.team].team_id);
                if !m.walked.is_empty() {
                    e["walked"] = json!(m.walked);
                }
                enemies.push(e);
            }
            put(&mut state, "enemy", enemies);
            if let Some(p) = self.players.get(pid) {
                put(&mut state, "moves", p.last_moves.clone());
                put(&mut state, "trapEvents", p.trap_events.clone());
            }
        }
        let mut cells = Vec::new();
        let mut walls = Vec::new();
        for p in &view.visible {
            if self.map.open(*p) {
                cells.push(json!(p));
            } else {
                walls.push(json!(p));
            }
        }
        put(&mut state, "cells", cells);
        put(&mut state, "walls", walls);
        put(
            &mut state,
            "evacuationCells",
            self.map
                .exits
                .iter()
                .filter(|p| view.contains(**p))
                .map(|p| json!(p))
                .collect(),
        );
        let standing: BTreeSet<_> = self
            .mice
            .values()
            .filter(|m| viewer.is_none_or(|id| m.team == id))
            .map(|m| m.position)
            .collect();
        let mut coins = Vec::new();
        let mut cheese = Vec::new();
        let mut bags = Vec::new();
        let positions: BTreeSet<_> = self
            .map
            .loot
            .keys()
            .chain(self.loot_changes.keys())
            .copied()
            .collect();
        for p in positions {
            if !view.contains(p) {
                continue;
            }
            let Some(loot) = self.loot_at(p) else {
                continue;
            };
            if loot
                == (Loot {
                    coins: 1,
                    ..Default::default()
                })
            {
                coins.push(json!(p));
            } else if loot
                == (Loot {
                    cheese: 1,
                    ..Default::default()
                })
            {
                cheese.push(json!(p));
            } else {
                bags.push(if viewer.is_none() || standing.contains(&p) {
                    loot.dto(p)
                } else {
                    Loot::default().dto(p)
                });
            }
        }
        put(&mut state, "coins", coins);
        put(&mut state, "cheese", cheese);
        put(&mut state, "bags", bags);
        put(
            &mut state,
            "traps",
            self.balls
                .iter()
                .filter(|b| view.contains(b.position))
                .map(|b| json!({"position":b.position,"type":"ball","facing":facing(b.direction)}))
                .collect(),
        );
        if viewer.is_none() {
            state["_checkpoint"] = json!(self.checkpoint());
            state["summary"] = self.summary();
        }
        state
    }
    pub(super) fn restore_external(&mut self, snapshot: Value) -> Result<(), WorldError> {
        let size = snapshot
            .get("size")
            .and_then(|v| v.get(0))
            .and_then(Value::as_i64)
            .unwrap_or(self.config.width() as i64) as i32;
        let mut config = self.config.clone();
        config.size = Some(size);
        let seed = self.seed.clone();
        self.init(config, &seed)?;
        self.turn = snapshot["turnNo"].as_u64().unwrap_or(0);
        for (key, open) in [("cells", true), ("walls", false)] {
            if let Some(arr) = snapshot[key].as_array() {
                for p in arr {
                    let p: Cell = serde_json::from_value(p.clone())?;
                    if let Some(i) = self.map.index(p) {
                        Arc::make_mut(&mut self.map).floor[i] = open;
                        self.terrain_changes.insert(p, open);
                    }
                }
            }
        }
        let pid = snapshot["playerId"].as_str().unwrap_or("local-bot");
        self.on_player_join(pid)?;
        self.mice.clear();
        if let Some(ms) = snapshot["mice"].as_array() {
            for v in ms {
                let read = |x: &Value| {
                    x.as_u64()
                        .unwrap_or_else(|| u64::from(x.as_bool().unwrap_or(false)))
                        as u32
                };
                let eq = &v["equipment"];
                let loot = Loot {
                    coins: read(&v["pocket"]["coins"]),
                    cheese: read(&v["pocket"]["cheese"]),
                    boots: read(&eq["boots"]),
                    belt: read(&eq["belt"]),
                    armor: read(&eq["armor"]),
                    cap: read(&eq["cap"]),
                };
                let id = v["id"]
                    .as_str()
                    .ok_or_else(|| WorldError::InvalidConfig("mouse id missing".into()))?
                    .to_string();
                let position: Cell = serde_json::from_value(v["position"].clone())?;
                self.mice.insert(
                    id.clone(),
                    Mouse {
                        id,
                        team: pid.into(),
                        position,
                        facing: v["facing"].as_str().unwrap_or("up").into(),
                        hp: v["hp"].as_i64().unwrap_or(100) as i32,
                        loot,
                        dash_ready: self.turn + v["dashCooldown"].as_u64().unwrap_or(0) + 1,
                        immune_until: self.turn + v["immunityTurns"].as_u64().unwrap_or(0) + 1,
                        spawn_age: 0,
                        left_spawn: true,
                        walked: vec![],
                    },
                );
            }
        }
        for key in ["coins", "cheese"] {
            if let Some(items) = snapshot[key].as_array() {
                for raw in items {
                    let p = [
                        raw[0].as_i64().unwrap_or(0) as i32,
                        raw[1].as_i64().unwrap_or(0) as i32,
                    ];
                    let amt = raw[2].as_u64().unwrap_or(1) as u32;
                    let mut l = self.loot_at(p).unwrap_or_default();
                    if key == "coins" {
                        l.coins = amt
                    } else {
                        l.cheese = amt
                    };
                    self.set_loot(p, l);
                }
            }
        }
        if let Some(items) = snapshot["bags"].as_array() {
            for raw in items {
                let p: Cell = serde_json::from_value(raw["position"].clone())?;
                let l: Loot = serde_json::from_value(raw.clone())?;
                self.set_loot(p, l);
            }
        }
        Ok(())
    }
}
