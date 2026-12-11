//! Seeded, connected circular maze. Statistical model, not the private generator.
use super::*;

pub(super) fn generate(config: &DatsEscapeConfig, rng: &mut Rng) -> (Map, Vec<Ball>) {
    let size = config.width();
    let n = (size * size) as usize;
    let center = [size / 2, size / 2];
    let radius = size as f64 / 2.0 - 2.0;
    let mut map = Map {
        size,
        floor: vec![false; n],
        spawn_at: vec![None; n],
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
        (p[0] as f64 - center[0] as f64).hypot(p[1] as f64 - center[1] as f64) < radius - 3.0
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
    // Extra doors create alternative routes while leaving many dead ends intact.
    for (i, seen) in visited.iter().enumerate() {
        if !seen {
            continue;
        }
        let a = node_pos(i);
        for d in [[4, 0], [0, 4]] {
            let b = add(a, d);
            if inside(b) && rng.unit() < 0.06 {
                carve_room(&mut map, [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2]);
            }
        }
    }
    for y in 1..size - 1 {
        for x in 1..size - 1 {
            let r = (x as f64 - center[0] as f64).hypot(y as f64 - center[1] as f64);
            if (r - (radius - 9.0)).abs() <= 1.5 || (r - radius / 2.0).abs() <= 1.5 {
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
    let count = config
        .spawn_count
        .min(((size as f64 / 8.0) as usize).max(4));
    for i in 0..count {
        let angle = std::f64::consts::TAU * i as f64 / count as f64;
        let r = radius - 5.0;
        let p = [
            center[0] + (r * angle.cos()).round() as i32,
            center[1] + (r * angle.sin()).round() as i32,
        ];
        let anchor = (0..nodes.len())
            .filter(|&j| visited[j])
            .min_by_key(|&j| distance(p, node_pos(j)))
            .map(node_pos)
            .unwrap();
        corridor(&mut map, p, anchor);
        let mut cells = Vec::new();
        for dy in -2..=2 {
            for dx in -2..=2 {
                let q = add(p, [dx, dy]);
                map.carve(q);
                if map.open(q) {
                    let j = map.index(q).unwrap();
                    if map.spawn_at[j].is_none() {
                        map.spawn_at[j] = Some(map.spawns.len());
                        cells.push(q);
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
    let mut balls = Vec::new();
    for y in 1..size - 1 {
        for x in 1..size - 1 {
            let p = [x, y];
            let j = map.index(p).unwrap();
            if !map.floor[j] || map.spawn_at[j].is_some() || map.exits.contains(&p) {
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
            }
            if !loot.empty() {
                map.loot.insert(p, loot);
            }
            if spawn_dist[j] <= 19 {
                continue;
            }
            let t = rng.unit();
            if t < config.pit_density {
                map.traps.insert(p, Trap::Pit);
            } else if t < config.pit_density + config.teleport_density {
                map.traps.insert(p, Trap::Teleport);
            } else if t < config.pit_density + config.teleport_density + config.ball_density {
                let valid: Vec<_> = DIRS.into_iter().filter(|d| map.open(add(p, *d))).collect();
                if !valid.is_empty() {
                    balls.push(Ball {
                        position: p,
                        direction: valid[rng.range(valid.len())],
                    });
                }
            }
        }
    }
    (map, balls)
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
