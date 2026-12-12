//! Ordered turn phases. HTTP validation never mutates the world.
use super::*;

#[derive(Clone)]
struct Outcome {
    action: String,
    requested: usize,
    steps: usize,
    reason: Option<String>,
}
impl Outcome {
    fn stop(&mut self, reason: &str) {
        self.reason = Some(reason.into());
    }
    fn dto(&self, m: &Mouse) -> Value {
        let mut v = json!({"mouseId":m.id,"action":self.action,"requested":self.requested,"steps":self.steps,"completed":self.reason.is_none(),"alive":m.hp>0,"position":m.position,"facing":m.facing});
        if let Some(r) = &self.reason {
            v["reason"] = json!(r);
        }
        v
    }
}
fn normalized_path(m: &Mouse, a: &MouseAction) -> Vec<Cell> {
    let mut p = a.path.clone();
    if p.first() == Some(&m.position) {
        p.remove(0);
    }
    p
}

fn spawn_center(cells: &[Cell]) -> Cell {
    // Spawn pads are built in row-major order over a 3×3 square.
    cells[4]
}

struct MovementPhase<'a> {
    actions: &'a BTreeMap<String, MouseAction>,
    outcomes: &'a mut BTreeMap<String, Outcome>,
    interrupted: &'a BTreeSet<String>,
    recall: &'a BTreeSet<String>,
    traces: &'a mut BTreeMap<String, Vec<Cell>>,
}

impl DatsEscapeWorld {
    pub(super) fn spawn_player(&mut self, pid: &str) {
        let occupied: BTreeSet<_> = self
            .mice
            .values()
            .filter(|m| m.hp > 0)
            .map(|m| m.position)
            .collect();
        let free: Vec<_> = self
            .map
            .spawns
            .iter()
            .enumerate()
            .filter(|(_, s)| s.len() >= SQUAD_SIZE && s.iter().all(|p| !occupied.contains(p)))
            .map(|(i, _)| i)
            .collect();
        if free.is_empty() {
            self.players.get_mut(pid).unwrap().respawn_at = Some(self.turn + 1);
            return;
        }
        let (home_spawn, current_spawn) = self
            .players
            .get(pid)
            .map(|p| (p.home_spawn, p.current_spawn))
            .unwrap_or_default();
        let selected = if let Some(home) = home_spawn {
            let home_center = spawn_center(&self.map.spawns[home]);
            let nearby: Vec<_> = free
                .iter()
                .filter(|&&index| {
                    distance(spawn_center(&self.map.spawns[index]), home_center) <= 48
                        && Some(index) != current_spawn
                })
                .collect();
            let candidates = if nearby.is_empty() {
                // Reusing the current site is preferable to moving the team far away.
                free.iter()
                    .filter(|&&index| {
                        distance(spawn_center(&self.map.spawns[index]), home_center) <= 48
                            && Some(index) == current_spawn
                    })
                    .collect::<Vec<_>>()
            } else {
                nearby
            };
            if candidates.is_empty() {
                self.players.get_mut(pid).unwrap().respawn_at = Some(self.turn + 1);
                return;
            }
            let best_distance = candidates
                .iter()
                .map(|&&index| distance(spawn_center(&self.map.spawns[index]), home_center))
                .min()
                .unwrap();
            let nearest: Vec<_> = candidates
                .into_iter()
                .filter(|&&index| {
                    distance(spawn_center(&self.map.spawns[index]), home_center) == best_distance
                })
                .collect();
            *nearest[self.rng.range(nearest.len())]
        } else {
            free[self.rng.range(free.len())]
        };
        let spawn = self.map.spawns[selected].clone();
        let player = self.players.get_mut(pid).unwrap();
        player.generation += 1;
        player.respawn_at = None;
        player.expedition_lost = 0;
        player.home_spawn.get_or_insert(selected);
        player.current_spawn = Some(selected);
        let mut positions = spawn.clone();
        for i in (1..positions.len()).rev() {
            let j = self.rng.range(i + 1);
            positions.swap(i, j);
        }
        for p in positions.into_iter().take(SQUAD_SIZE) {
            let a = self.rng.next();
            let b = self.rng.next();
            let id = format!(
                "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
                a >> 32,
                (a >> 16) & 65535,
                a & 65535,
                b >> 48,
                b & 0xffffffffffff
            );
            self.mice.insert(
                id.clone(),
                Mouse {
                    id,
                    team: pid.into(),
                    position: p,
                    facing: "up".into(),
                    hp: 100,
                    loot: Loot::default(),
                    dash_ready: 0,
                    immune_until: 0,
                    spawn_age: 0,
                    left_spawn: false,
                    walked: vec![],
                },
            );
        }
        self.log(pid, format!("squad spawned: {SQUAD_SIZE} mice"));
    }
    pub(super) fn validate(&self, pid: &str, cmd: &DatsEscapeCommand) -> Result<(), WorldError> {
        let err = |s: String| WorldError::InvalidCommand(s);
        if !self.players.contains_key(pid) {
            return Err(WorldError::PlayerNotFound(pid.into()));
        }
        if let Some(r) = &cmd.round_id {
            if r != &self.round_id() {
                return Err(err(format!(
                    "command is for round {r}, the current round is {}",
                    self.round_id()
                )));
            }
        }
        if let Some(t) = cmd.turn_no {
            if t != self.turn {
                return Err(err(format!(
                    "command is for turn {t}, the current turn is {}",
                    self.turn
                )));
            }
        }
        if cmd.mice.is_empty() && !cmd.recall {
            return Err(err("empty command: no mouse moves provided".into()));
        }
        let count = self
            .mice
            .values()
            .filter(|m| m.team == pid && m.hp > 0)
            .count();
        if cmd.recall && (count == 0 || count > RECALL_LIMIT) {
            return Err(err(format!(
                "recall is allowed only with 1 to {RECALL_LIMIT} active mice"
            )));
        }
        let mut ids = BTreeSet::new();
        let view = self.visibility(Some(pid));
        for a in &cmd.mice {
            if !ids.insert(&a.id) {
                return Err(err(format!("mouse {}: duplicate command", a.id)));
            }
            let m = self
                .mice
                .get(&a.id)
                .filter(|m| m.team == pid && m.hp > 0)
                .ok_or_else(|| err(format!("unknown mouse id: {}", a.id)))?;
            if let Some(f) = &a.facing {
                if direction(f).is_none() {
                    return Err(err(format!("mouse {}: invalid facing", a.id)));
                }
            }
            if a.heal.is_some()
                && (!a.path.is_empty() || a.facing.is_some() || a.target.is_some() || a.boost)
            {
                return Err(err(format!(
                    "mouse {}: heal cannot be combined with movement or facing",
                    a.id
                )));
            }
            if let Some(n) = a.heal {
                if n == 0 || n > m.loot.cheese {
                    return Err(err(format!("mouse {}: invalid cheese count", a.id)));
                }
            }
            if a.boost && a.target.is_none() {
                return Err(err(format!("mouse {}: boost requires a target", a.id)));
            }
            let path = normalized_path(m, a);
            let mut prev = m.position;
            for p in &path {
                if distance(prev, *p) != 1 {
                    return Err(err(format!("mouse {}: path cells must be adjacent", a.id)));
                }
                prev = *p;
            }
            if let Some(target) = &a.target {
                let enemy = self
                    .mice
                    .get(target)
                    .filter(|e| e.team != pid && e.hp > 0)
                    .ok_or_else(|| err(format!("mouse {}: unknown target", a.id)))?;
                if m.dash_ready > self.turn + 1 {
                    return Err(err(format!("mouse {}: dash is on cooldown", a.id)));
                }
                if !view.sees(&a.id, enemy.position) {
                    return Err(err(format!("mouse {}: target is not visible", a.id)));
                }
                if path.last() != Some(&enemy.position) {
                    return Err(err(format!("mouse {}: dash path must end on target", a.id)));
                }
                let stop = if path.len() >= 2 {
                    path[path.len() - 2]
                } else {
                    m.position
                };
                if add(stop, direction(&m.facing).unwrap()) != enemy.position {
                    return Err(err(format!("mouse {}: the target must be right in front of the head at [{} {}], the head keeps facing {} during a dash",a.id,stop[0],stop[1],m.facing)));
                }
                let range = 8 + (m.speed() - 5) + if a.boost { 3 } else { 0 };
                if path.len().saturating_sub(1) > range {
                    return Err(err(format!("mouse {}: dash path is too long", a.id)));
                }
                if a.boost && m.loot.cheese == 0 {
                    return Err(err(format!("mouse {}: no cheese for boost", a.id)));
                }
            } else if path.len() > m.speed() {
                return Err(err(format!("mouse {}: path is longer than speed", a.id)));
            }
        }
        Ok(())
    }
    fn fire_trap(&mut self, m: &mut Mouse, occupied: &mut BTreeSet<Cell>) -> Option<&'static str> {
        let pos = m.position;
        let kind = self.map.traps.get(&pos).copied()?;
        if self.turn < self.trap_ready.get(&pos).copied().unwrap_or(0) {
            return None;
        }
        self.trap_ready.insert(pos, self.turn + 6);
        match kind {
            Trap::Pit => {
                self.players.get_mut(&m.team).unwrap().trap_count += 1;
                if m.loot.cap > 0 {
                    m.loot.cap -= 1;
                } else {
                    m.hp -= 50;
                }
                self.log(
                    &m.team,
                    format!("mouse {} hatch fired at [{} {}]", m.id, pos[0], pos[1]),
                );
                Some("trap")
            }
            Trap::Teleport => {
                self.players.get_mut(&m.team).unwrap().trap_count += 1;
                let mut candidates = Vec::new();
                for dy in -10i32..=10 {
                    for dx in -10i32..=10 {
                        if dx * dx + dy * dy > 100 {
                            continue;
                        }
                        let p = add(pos, [dx, dy]);
                        if self.map.open(p) && self.map.spawn(p).is_none() && !occupied.contains(&p)
                        {
                            candidates.push(p);
                        }
                    }
                }
                if !candidates.is_empty() {
                    occupied.remove(&pos);
                    m.position = candidates[self.rng.range(candidates.len())];
                    occupied.insert(m.position);
                }
                self.log(
                    &m.team,
                    format!(
                        "mouse {} teleported from [{} {}] to [{} {}]",
                        m.id, pos[0], pos[1], m.position[0], m.position[1]
                    ),
                );
                Some("teleport")
            }
        }
    }
    fn pickup(&mut self, m: &mut Mouse) {
        let Some(mut loot) = self.loot_at(m.position) else {
            return;
        };
        for (worn, ground) in [
            (&mut m.loot.boots, &mut loot.boots),
            (&mut m.loot.belt, &mut loot.belt),
            (&mut m.loot.armor, &mut loot.armor),
            (&mut m.loot.cap, &mut loot.cap),
        ] {
            if *worn == 0 && *ground > 0 {
                *worn = 1;
                *ground -= 1;
            }
        }
        let coin_cap: u32 = if m.loot.belt > 0 { 7 } else { 5 };
        let cheese_cap: u32 = if m.loot.belt > 0 { 4 } else { 2 };
        let coins = loot.coins.min(coin_cap.saturating_sub(m.loot.coins));
        let cheese = loot.cheese.min(cheese_cap.saturating_sub(m.loot.cheese));
        loot.coins -= coins;
        loot.cheese -= cheese;
        m.loot.coins += coins;
        m.loot.cheese += cheese;
        self.set_loot(m.position, loot);
    }
    fn phase_paths(
        &mut self,
        mice: &mut BTreeMap<String, Mouse>,
        phase: MovementPhase<'_>,
        dash: bool,
    ) {
        let MovementPhase {
            actions,
            outcomes,
            interrupted,
            recall,
            traces,
        } = phase;
        let mut paths: BTreeMap<String, Vec<Cell>> = BTreeMap::new();
        for (id, m) in mice.iter() {
            if m.hp <= 0 {
                continue;
            }
            let mut path = vec![];
            if let Some(a) = actions.get(id) {
                if a.target.is_some() == dash
                    && !interrupted.contains(id)
                    && !recall.contains(&m.team)
                    && a.heal.is_none()
                {
                    let mut wanted = normalized_path(m, a);
                    if dash {
                        wanted.pop();
                    }
                    let mut prev = m.position;
                    for p in wanted {
                        let reason = if self.map.index(p).is_none() {
                            Some("border")
                        } else if !self.map.open(p) {
                            Some("wall")
                        } else if self.map.spawn(p).is_some()
                            && self.map.spawn(prev) != self.map.spawn(p)
                        {
                            Some("spawn")
                        } else {
                            None
                        };
                        if let Some(r) = reason {
                            outcomes.get_mut(id).unwrap().stop(r);
                            break;
                        }
                        path.push(p);
                        prev = p;
                        if self.map.traps.contains_key(&p)
                            && self.turn >= self.trap_ready.get(&p).copied().unwrap_or(0)
                        {
                            break;
                        }
                    }
                }
            }
            paths.insert(id.clone(), path);
        }
        // Resolve all final-cell conflicts together; each iteration only shortens paths.
        loop {
            let mut ends: BTreeMap<Cell, Vec<String>> = BTreeMap::new();
            for (id, path) in &paths {
                ends.entry(path.last().copied().unwrap_or(mice[id].position))
                    .or_default()
                    .push(id.clone());
            }
            let mut shorten = Vec::new();
            for group in ends.values().filter(|g| g.len() > 1) {
                let shortest = group.iter().map(|id| paths[id].len()).min().unwrap();
                let ties = group
                    .iter()
                    .filter(|id| paths[*id].len() == shortest)
                    .count();
                for id in group {
                    if !paths[id].is_empty() && (paths[id].len() > shortest || ties > 1) {
                        shorten.push(id.clone());
                    }
                }
            }
            if shorten.is_empty() {
                break;
            }
            for id in shorten {
                paths.get_mut(&id).unwrap().pop();
                if let Some(o) = outcomes.get_mut(&id) {
                    o.stop("collision");
                }
            }
        }
        let mut occupied: BTreeSet<_> = mice
            .values()
            .filter(|m| m.hp > 0)
            .map(|m| m.position)
            .collect();
        occupied.extend(
            paths
                .iter()
                .map(|(id, path)| path.last().copied().unwrap_or(mice[id].position)),
        );
        for (id, path) in paths {
            let m = mice.get_mut(&id).unwrap();
            let Some(a) = actions.get(&id) else {
                continue;
            };
            if a.target.is_some() != dash
                || interrupted.contains(&id)
                || recall.contains(&m.team)
                || a.heal.is_some()
            {
                continue;
            }
            for p in &path {
                if !dash {
                    m.facing = facing([p[0] - m.position[0], p[1] - m.position[1]]).into();
                }
                m.position = *p;
                m.walked.push(*p);
                traces.get_mut(&id).unwrap().push(*p);
            }
            if m.walked.len() > 4 {
                m.walked = m.walked[m.walked.len() - 4..].to_vec();
            }
            self.players.get_mut(&m.team).unwrap().distance += path.len() as u64;
            outcomes.get_mut(&id).unwrap().steps = path.len();
            occupied.insert(m.position);
            if let Some(reason) = self.fire_trap(m, &mut occupied) {
                outcomes.get_mut(&id).unwrap().stop(reason);
            }
            if !m.left_spawn && self.map.spawn(m.position).is_none() {
                m.left_spawn = true;
                m.immune_until = if dash { 0 } else { self.turn + 5 };
            }
        }
    }
    pub(super) fn advance(&mut self, tick: u64, commands: &HashMap<PlayerId, DatsEscapeCommand>) {
        if self.is_round_finished() {
            return;
        }
        let mut actions = BTreeMap::new();
        let mut recall = BTreeSet::new();
        for (pid, c) in commands {
            match self.validate(pid, c) {
                Ok(()) => {
                    if c.recall {
                        recall.insert(pid.clone());
                    }
                    for a in &c.mice {
                        actions.insert(a.id.clone(), a.clone());
                    }
                }
                Err(e) => {
                    self.players.get_mut(pid).unwrap().rejected_commands += 1;
                    self.log(pid, e.to_string());
                }
            }
        }
        self.turn = tick;
        for player in self.players.values_mut() {
            player.last_moves.clear();
            player.trap_events.clear();
        }
        let mut mice = std::mem::take(&mut self.mice);
        for m in mice.values_mut() {
            m.walked.clear();
        }
        let mut outcomes: BTreeMap<_, _> = actions
            .iter()
            .filter_map(|(id, a)| {
                mice.get(id).map(|m| {
                    let requested = normalized_path(m, a)
                        .len()
                        .saturating_sub(usize::from(a.target.is_some()));
                    let action = if recall.contains(&m.team) {
                        "recall"
                    } else if a.target.is_some() {
                        "dash"
                    } else if a.heal.is_some() {
                        "heal"
                    } else if !a.path.is_empty() {
                        "move"
                    } else if a.facing.is_some() {
                        "turn"
                    } else {
                        "wait"
                    };
                    (
                        id.clone(),
                        Outcome {
                            action: action.into(),
                            requested,
                            steps: 0,
                            reason: None,
                        },
                    )
                })
            })
            .collect();
        let mut occupied: BTreeSet<_> = mice.values().map(|m| m.position).collect();
        let mut interrupted = BTreeSet::new();
        let mut traces: BTreeMap<_, _> = mice
            .iter()
            .map(|(id, m)| (id.clone(), vec![m.position]))
            .collect();
        // 1. Stationary traps; 2. spawn timeout; 3. turns and heals.
        for (id, m) in mice.iter_mut() {
            if let Some(r) = self.fire_trap(m, &mut occupied) {
                if r == "teleport" {
                    traces.get_mut(id).unwrap().push(m.position);
                }
                interrupted.insert(id.clone());
                if let Some(o) = outcomes.get_mut(id) {
                    o.stop(r);
                }
            }
            if !m.left_spawn && self.map.spawn(m.position).is_some() {
                m.spawn_age += 1;
                if m.spawn_age > 10 {
                    m.hp -= 10;
                    self.log(&m.team, format!("mouse {} spawn damage 10", m.id));
                }
            }
            if m.hp <= 0 {
                if let Some(o) = outcomes.get_mut(id) {
                    o.stop("dead");
                }
                continue;
            }
            if recall.contains(&m.team) || interrupted.contains(id) {
                continue;
            }
            if let Some(a) = actions.get(id) {
                if let Some(n) = a.heal {
                    if m.hp < 100 && n <= m.loot.cheese {
                        m.loot.cheese -= n;
                        m.hp = (m.hp + n as i32 * 50).min(100);
                    }
                } else if a.path.is_empty() {
                    if let Some(f) = &a.facing {
                        m.facing = f.clone();
                    }
                }
            }
        }
        // 4. Every started dash pays its cost and cooldown, even if a trap interrupts it.
        for (id, a) in &actions {
            if a.target.is_none() {
                continue;
            }
            let m = mice.get_mut(id).unwrap();
            if m.hp <= 0 || recall.contains(&m.team) {
                continue;
            }
            m.dash_ready = tick + 4;
            m.immune_until = 0;
            if a.boost {
                if m.loot.cheese == 0 {
                    interrupted.insert(id.clone());
                    outcomes.get_mut(id).unwrap().stop("noCheese");
                } else {
                    m.loot.cheese -= 1;
                }
            }
        }
        self.phase_paths(
            &mut mice,
            MovementPhase {
                actions: &actions,
                outcomes: &mut outcomes,
                interrupted: &interrupted,
                recall: &recall,
                traces: &mut traces,
            },
            true,
        );
        // 5. Gather all strikes before applying any damage: mutual kills are possible.
        let mut hits: BTreeMap<String, Vec<(String, i32)>> = BTreeMap::new();
        for (id, a) in &actions {
            let Some(target) = &a.target else {
                continue;
            };
            let m = &mice[id];
            let Some(enemy) = mice.get(target) else {
                continue;
            };
            if m.hp <= 0
                || enemy.hp <= 0
                || recall.contains(&m.team)
                || interrupted.contains(id)
                || outcomes[id].reason.is_some()
            {
                continue;
            }
            if add(m.position, direction(&m.facing).unwrap()) != enemy.position {
                continue;
            }
            let d = direction(&enemy.facing).unwrap();
            let delta = [
                enemy.position[0] - m.position[0],
                enemy.position[1] - m.position[1],
            ];
            let dot = d[0] * delta[0] + d[1] * delta[1];
            let damage = if dot > 0 {
                50
            } else if dot < 0 {
                20
            } else {
                30
            };
            hits.entry(target.clone())
                .or_default()
                .push((m.team.clone(), damage));
        }
        for (target, mut strikes) in hits {
            strikes.sort_by_key(|(_, d)| *d);
            let enemy = mice.get_mut(&target).unwrap();
            if tick < enemy.immune_until {
                continue;
            }
            let mut contributions: BTreeMap<String, i32> = BTreeMap::new();
            for (team, damage) in strikes {
                if enemy.loot.armor > 0 {
                    enemy.loot.armor -= 1;
                    continue;
                }
                enemy.hp -= damage;
                *contributions.entry(team).or_default() += damage;
            }
            if enemy.hp <= 0 {
                let best = contributions.values().max().copied().unwrap_or(0);
                let winners: Vec<_> = contributions
                    .iter()
                    .filter(|(_, d)| **d == best)
                    .map(|(id, _)| id.clone())
                    .collect();
                if winners.len() == 1 {
                    let p = self.players.get_mut(&winners[0]).unwrap();
                    p.points += 1;
                    p.kills += 1;
                }
            }
        }
        // 6. Recall removes living mice without dropping their loot.
        let recalled: BTreeSet<_> = mice
            .iter()
            .filter(|(_, m)| m.hp > 0 && recall.contains(&m.team))
            .map(|(id, _)| id.clone())
            .collect();
        for id in &recalled {
            let m = mice.get_mut(id).unwrap();
            m.hp = 0;
            if let Some(o) = outcomes.get_mut(id) {
                o.stop("recalled");
            }
            self.log(&m.team, format!("mouse {id} recalled"));
        }
        // 7. Ordinary movement and rolling balls.
        self.phase_paths(
            &mut mice,
            MovementPhase {
                actions: &actions,
                outcomes: &mut outcomes,
                interrupted: &interrupted,
                recall: &recall,
                traces: &mut traces,
            },
            false,
        );
        let mut impacts = Vec::new();
        for ball in &mut self.balls {
            let mut cells = BTreeSet::from([ball.position]);
            for _ in 0..6 {
                let mut p = add(ball.position, ball.direction);
                if !self.map.open(p) || self.map.spawn(p).is_some() {
                    ball.direction = [-ball.direction[0], -ball.direction[1]];
                    p = add(ball.position, ball.direction);
                }
                if self.map.open(p) && self.map.spawn(p).is_none() {
                    ball.position = p;
                    cells.insert(p);
                }
            }
            impacts.push(cells);
        }
        for cells in impacts {
            for (id, m) in mice.iter_mut() {
                if m.hp <= 0 {
                    continue;
                }
                if let Some((step, impact)) = traces[id]
                    .iter()
                    .enumerate()
                    .find(|(_, p)| cells.contains(*p))
                {
                    self.players.get_mut(&m.team).unwrap().trap_count += 1;
                    let absorbed = m.loot.cap > 0;
                    if absorbed {
                        m.loot.cap -= 1;
                    } else {
                        m.hp -= 75;
                    }
                    self.players
                        .get_mut(&m.team)
                        .unwrap()
                        .trap_events
                        .push(json!({"mouseId":id,"position":impact,"type":"ball"}));
                    self.log(
                        &m.team,
                        format!(
                            "mouse {id} rolling ball hit at [{} {}]{}",
                            impact[0],
                            impact[1],
                            if absorbed { " absorbed by cap" } else { "" }
                        ),
                    );
                    if m.hp <= 0 {
                        m.position = *impact;
                        if let Some(o) = outcomes.get_mut(id) {
                            o.steps = step.min(o.requested);
                            o.stop("trap");
                        }
                    }
                }
            }
        }
        // 8. Pickup, evacuation, death drops, expedition accounting.
        let mut remove = BTreeSet::new();
        // All drops exist before anyone picks up: mouse-ID ordering cannot affect loot.
        for (id, m) in mice.iter().filter(|(_, m)| m.hp <= 0) {
            let p = self.players.get_mut(&m.team).unwrap();
            p.losses += 1;
            p.expedition_lost += 1;
            if !recalled.contains(id) {
                let mut loot = self.loot_at(m.position).unwrap_or_default();
                loot.merge(&m.loot);
                self.set_loot(m.position, loot);
            }
            remove.insert(id.clone());
        }
        for (id, m) in mice.iter_mut() {
            if m.hp > 0 {
                self.pickup(m);
            }
            if let Some(o) = outcomes.get_mut(id) {
                if m.hp <= 0 && o.reason.is_none() {
                    o.stop("dead");
                }
                self.players
                    .get_mut(&m.team)
                    .unwrap()
                    .last_moves
                    .push(o.dto(m));
            }
            if m.hp > 0 && self.map.exits.contains(&m.position) {
                let points = 1 + 15 * m.loot.coins as u64;
                let player = self.players.get_mut(&m.team).unwrap();
                player.points += points;
                player.coins_delivered += u64::from(m.loot.coins);
                player.mice_evacuated += 1;
                self.log(&m.team, format!("mouse {id} evacuated: +{points} points"));
                remove.insert(id.clone());
            }
        }
        mice.retain(|id, _| !remove.contains(id));
        self.mice = mice;
        let pids: Vec<_> = self.players.keys().cloned().collect();
        for pid in pids {
            let active = self.mice.values().any(|m| m.team == pid);
            let player = self.players.get_mut(&pid).unwrap();
            if !active && player.respawn_at.is_none() {
                let penalty = (player.points * player.expedition_lost).div_ceil(200);
                player.points = player.points.saturating_sub(penalty);
                player.expedition_lost = 0;
                player.respawn_at = Some(tick + 6);
            }
            if tick >= self.config.ticks() {
                let penalty = (player.points * player.expedition_lost).div_ceil(200);
                player.points = player.points.saturating_sub(penalty);
                player.expedition_lost = 0;
            } else if player.respawn_at.is_some_and(|t| tick >= t) {
                self.spawn_player(&pid);
            }
        }
        if self.config.refill_every > 0
            && tick.is_multiple_of(self.config.refill_every)
            && tick < self.config.ticks()
        {
            self.refill();
        }
    }
    fn refill(&mut self) {
        // A bounded local replenishment model. Private production rates are unknown.
        for _ in 0..(self.map.size * self.map.size / 10000).max(1) {
            let p = [
                self.rng.range(self.map.size as usize) as i32,
                self.rng.range(self.map.size as usize) as i32,
            ];
            let Some(index) = self.map.index(p) else {
                continue;
            };
            if !self.map.open(p)
                || self.map.spawn(p).is_some()
                || self.map.spawn_protected[index]
                || self.map.exits.contains(&p)
                || self.loot_at(p).is_some()
            {
                continue;
            }
            let mut loot = Loot::default();
            if self.rng.unit() < 0.5 {
                loot.coins = 1
            } else {
                loot.cheese = 1
            };
            self.set_loot(p, loot);
        }
    }
}
