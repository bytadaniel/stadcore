//! Seeded, connected circular maze. Statistical model, not the private generator.
use super::*;

pub(super) fn generate(config: &DatsEscapeConfig, rng: &mut Rng) -> (Map, Vec<Ball>) {
    let size = config.width();
    let n = (size * size) as usize;
    let center = [size / 2, size / 2];
    let half_size = size as f64 / 2.0;
    let outer_highway_radius = half_size * 0.955;
    let maze_radius = outer_highway_radius - 4.0;
    let mid_highway_radius = half_size / 2.0;
    let mut map = Map {
        size,
        floor: vec![false; n],
        spawn_at: vec![None; n],
        spawn_protected: vec![false; n],
        spawns: vec![],
        exits: BTreeSet::new(),
        loot: BTreeMap::new(),
        traps: BTreeMap::new(),
    };
    // Rooms three cells wide, one-cell walls. DFS gives a spanning tree and dead ends.
    let side = (size - 4) / 4;
    let mut nodes = vec![false; (side * side) as usize];
    let node_pos =
        |i: usize| -> [i32; 2] { [2 + (i as i32 % side) * 4, 2 + (i as i32 / side) * 4] };
    let inside = |p: Cell| -> bool {
        (p[0] as f64 - center[0] as f64).hypot(p[1] as f64 - center[1] as f64) < maze_radius
    };
    for (i, node) in nodes.iter_mut().enumerate() {
        *node = inside(node_pos(i));
    }
    let start = (0..nodes.len())
        .filter(|&i| nodes[i])
        .min_by_key(|&i| distance(node_pos(i), center))
        .expect("maze has a center");
    let mut visited = vec![false; nodes.len()];
    visited[start] = true;
    let mut stack = vec![start];
    let carve_room = |map: &mut Map, p: Cell| {
        for y in -1..=1 {
            for x in -1..=1 {
                map.carve(add(p, [x, y]));
            }
        }
    };
    carve_room(&mut map, node_pos(start));
    while let Some(&cur) = stack.last() {
        let x = cur as i32 % side;
        let y = cur as i32 / side;
        let mut next = Vec::new();
        for [dx, dy] in DIRS {
            let nx = x + dx;
            let ny = y + dy;
            if nx >= 0 && ny >= 0 && nx < side && ny < side {
                let j = (ny * side + nx) as usize;
                if nodes[j] && !visited[j] {
                    next.push(j);
                }
            }
        }
        if next.is_empty() {
            stack.pop();
            continue;
        }
        let j = next[rng.range(next.len())];
        visited[j] = true;
        let a = node_pos(cur);
        let b = node_pos(j);
        carve_room(&mut map, b);
        carve_room(&mut map, [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2]);
        stack.push(j);
    }
    // Keep most DFS branches blind; the two annular corridors provide the
    // main alternate routes while occasional doors prevent a pure tree.
    for (i, seen) in visited.iter().enumerate() {
        if !seen {
            continue;
        }
        let a = node_pos(i);
        for d in [[4, 0], [0, 4]] {
            let b = add(a, d);
            if inside(b) && rng.unit() < config.extra_connection_density {
                carve_room(&mut map, [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2]);
            }
        }
    }
    for y in 1..size - 1 {
        for x in 1..size - 1 {
            let r = (x as f64 - center[0] as f64).hypot(y as f64 - center[1] as f64);
            if (r - outer_highway_radius).abs() <= 1.5 || (r - mid_highway_radius).abs() <= 1.0 {
                map.carve([x, y]);
            }
        }
    }
    for y in -2..=2 {
        for x in -2..=2 {
            let p = add(center, [x, y]);
            map.carve(p);
            map.exits.insert(p);
        }
    }
    // Connect the central exit to its nearest room.
    corridor(&mut map, center, node_pos(start));
    let spawn_positions = spawn_positions(
        size,
        center,
        outer_highway_radius,
        config.spawn_count,
        config.cluster_spawns,
    );
    for p in spawn_positions {
        // Real-game samples place squad centers at 95.9–97.6% of the
        // arena half-width (median 96.9%), near the outer ring. Keep the
        // 3x3 spawn footprint inside the generated floor.
        let anchor = (0..nodes.len())
            .filter(|&j| visited[j])
            .min_by_key(|&j| distance(p, node_pos(j)))
            .map(node_pos)
            .unwrap();
        corridor(&mut map, p, anchor);
        let mut cells = Vec::new();
        // The spawn chamber is 5x5; the squad starts on its compact inner 3x3
        // pad, matching the observed initial mouse formation.
        for dy in -2..=2 {
            for dx in -2..=2 {
                let q = add(p, [dx, dy]);
                map.carve(q);
                if map.open(q) {
                    let j = map.index(q).unwrap();
                    if map.spawn_at[j].is_none() {
                        map.spawn_at[j] = Some(map.spawns.len());
                        if dx.abs() <= 1 && dy.abs() <= 1 {
                            cells.push(q);
                        }
                    }
                }
            }
        }
        if cells.len() >= SQUAD_SIZE {
            map.spawns.push(cells);
        } else {
            for q in cells {
                let j = map.index(q).unwrap();
                map.spawn_at[j] = None;
            }
        }
    }
    // Clipping a circular mask can leave isolated scraps: remove them deterministically.
    let mut reached = vec![false; n];
    let mut queue = VecDeque::from([center]);
    reached[map.index(center).unwrap()] = true;
    while let Some(p) = queue.pop_front() {
        for d in DIRS {
            let q = add(p, d);
            if let Some(j) = map.index(q) {
                if map.floor[j] && !reached[j] {
                    reached[j] = true;
                    queue.push_back(q);
                }
            }
        }
    }
    for (i, seen) in reached.iter().enumerate() {
        if !seen {
            map.floor[i] = false;
        }
    }
    // Multi-source walk distance protects the first 19 cells outside every spawn.
    let mut spawn_dist = vec![u16::MAX; n];
    let mut queue = VecDeque::new();
    for cells in &map.spawns {
        for p in cells {
            let j = map.index(*p).unwrap();
            spawn_dist[j] = 0;
            queue.push_back(*p);
        }
    }
    while let Some(p) = queue.pop_front() {
        let dist = spawn_dist[map.index(p).unwrap()];
        if dist >= 19 {
            continue;
        }
        for d in DIRS {
            let q = add(p, d);
            if let Some(j) = map.index(q) {
                if map.floor[j] && spawn_dist[j] > dist + 1 {
                    spawn_dist[j] = dist + 1;
                    queue.push_back(q);
                }
            }
        }
    }
    map.spawn_protected = spawn_dist.iter().map(|d| *d <= 19).collect();
    let mut balls = Vec::new();
    let mut ball_lanes = vec![false; n];
    for y in 1..size - 1 {
        for x in 1..size - 1 {
            let p = [x, y];
            let j = map.index(p).unwrap();
            if !map.floor[j] || map.spawn_at[j].is_some() || map.exits.contains(&p) {
                continue;
            }
            // Keep the first 19 cells from every spawn clear of random content.
            if map.spawn_protected[j] {
                continue;
            }
            let mut loot = Loot::default();
            let v = rng.unit();
            if v < config.coin_density {
                loot.coins = 1;
            } else if v < config.coin_density + config.cheese_density {
                loot.cheese = 1;
            } else if v < config.coin_density + config.cheese_density + config.equipment_density {
                match rng.range(4) {
                    0 => loot.boots = 1,
                    1 => loot.belt = 1,
                    2 => loot.armor = 1,
                    _ => loot.cap = 1,
                }
            } else if v < config.coin_density
                + config.cheese_density
                + config.equipment_density
                + config.bag_density
            {
                loot.coins = 1 + rng.range(3) as u32;
                loot.cheese = 1;
                if rng.range(4) == 0 {
                    match rng.range(4) {
                        0 => loot.boots = 1,
                        1 => loot.belt = 1,
                        2 => loot.armor = 1,
                        _ => loot.cap = 1,
                    }
                }
            }
            if !loot.empty() {
                map.loot.insert(p, loot);
            }
            // The outer annular highway stays open for fast travel. Real logs
            // show no stationary trap or ball spawns on this ring, while loot
            // remains present there.
            let r = (x as f64 - center[0] as f64).hypot(y as f64 - center[1] as f64);
            if (r - outer_highway_radius).abs() <= 1.5 {
                continue;
            }
            let t = rng.unit();
            if ball_lanes[j] {
                continue;
            }
            if t < config.pit_density {
                map.traps.insert(p, Trap::Pit);
            } else if t < config.pit_density + config.teleport_density {
                map.traps.insert(p, Trap::Teleport);
            } else if t < config.pit_density + config.teleport_density + config.ball_density {
                let valid: Vec<_> = DIRS.into_iter().filter(|d| map.open(add(p, *d))).collect();
                if !valid.is_empty() {
                    let mut directions = valid;
                    while !directions.is_empty() {
                        let k = rng.range(directions.len());
                        let direction = directions.swap_remove(k);
                        let lane = ball_lane(&map, p, direction);
                        if lane.iter().all(|q| {
                            let index = map.index(*q).unwrap();
                            !ball_lanes[index]
                                && !map.spawn_protected[index]
                                && !map.traps.contains_key(q)
                        }) {
                            for q in lane {
                                ball_lanes[map.index(q).unwrap()] = true;
                            }
                            balls.push(Ball {
                                position: p,
                                direction,
                            });
                            break;
                        }
                    }
                }
            }
        }
    }
    (map, balls)
}

fn spawn_positions(
    size: i32,
    center: Cell,
    highway_radius: f64,
    requested: usize,
    clustered: bool,
) -> Vec<Cell> {
    // Keep five-by-five chambers apart while packing additional teams into
    // concentric lanes near the outer highway. Twelve cells leave a useful gap.
    const MIN_CENTER_SPACING: f64 = 12.0;
    if size < 300 {
        let half = size as f64 / 2.0;
        let radius = (highway_radius + 4.0).min(half - 4.0).max(half * 0.65);
        return (0..requested)
            .map(|i| {
                let angle = if clustered && requested <= 128 {
                    std::f64::consts::FRAC_PI_2
                        + (i as f64 - (requested.saturating_sub(1) as f64 / 2.0))
                            * (8.0 / radius).min(std::f64::consts::TAU / requested as f64)
                } else {
                    std::f64::consts::TAU * i as f64 / requested as f64
                };
                [
                    center[0] + (radius * angle.cos()).round() as i32,
                    center[1] + (radius * angle.sin()).round() as i32,
                ]
            })
            .collect();
    }
    let max_radius = size as f64 / 2.0 - 8.0;
    let mut positions = Vec::with_capacity(requested);
    let mut lane = 0usize;
    while positions.len() < requested {
        let radius = highway_radius + 12.0 - lane as f64 * MIN_CENTER_SPACING;
        if radius < (highway_radius - 96.0).max(32.0) {
            break;
        }
        lane += 1;
        if radius > max_radius || radius <= 0.0 {
            continue;
        }
        let circumference = std::f64::consts::TAU * radius;
        let mut capacity = (circumference / MIN_CENTER_SPACING).floor() as usize;
        let arc = if clustered && requested <= 128 {
            std::f64::consts::FRAC_PI_2 * radius
        } else {
            circumference
        };
        if clustered && requested <= 128 {
            capacity = (arc / MIN_CENTER_SPACING).floor() as usize;
        }
        let take = (requested - positions.len()).min(capacity.max(1));
        let phase = if lane.is_multiple_of(2) { 0.0 } else { 0.5 };
        for i in 0..take {
            let angle = if clustered && requested <= 128 {
                std::f64::consts::FRAC_PI_2 - std::f64::consts::FRAC_PI_4
                    + std::f64::consts::FRAC_PI_2 * (i as f64 + phase) / take as f64
            } else {
                std::f64::consts::TAU * (i as f64 + phase) / take as f64
            };
            positions.push([
                center[0] + (radius * angle.cos()).round() as i32,
                center[1] + (radius * angle.sin()).round() as i32,
            ]);
        }
    }
    positions
}

fn ball_lane(map: &Map, position: Cell, direction: Cell) -> Vec<Cell> {
    let mut lane = vec![position];
    for sign in [-1, 1] {
        let step = [direction[0] * sign, direction[1] * sign];
        let mut p = position;
        loop {
            p = add(p, step);
            if !map.open(p) || map.spawn(p).is_some() {
                break;
            }
            lane.push(p);
        }
    }
    lane
}

fn corridor(map: &mut Map, from: Cell, to: Cell) {
    let mut p = from;
    loop {
        for y in -1..=1 {
            for x in -1..=1 {
                map.carve(add(p, [x, y]));
            }
        }
        if p == to {
            break;
        }
        if p[0] != to[0] {
            p[0] += (to[0] - p[0]).signum();
        } else {
            p[1] += (to[1] - p[1]).signum();
        }
    }
}
