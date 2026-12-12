use super::*;

fn fixture() -> DatsEscapeWorld {
    let mut w = DatsEscapeWorld::default();
    w.init(
        DatsEscapeConfig {
            size: Some(41),
            spawn_count: 4,
            coin_density: 0.0,
            cheese_density: 0.0,
            equipment_density: 0.0,
            pit_density: 0.0,
            teleport_density: 0.0,
            ball_density: 0.0,
            refill_every: 0,
            ..Default::default()
        },
        "fixture",
    )
    .unwrap();
    let mut floor = vec![false; 41 * 41];
    for y in 1..40 {
        for x in 1..40 {
            floor[y * 41 + x] = true;
        }
    }
    w.map = Arc::new(Map {
        size: 41,
        floor,
        spawn_at: vec![None; 41 * 41],
        spawn_protected: vec![false; 41 * 41],
        spawns: vec![],
        exits: BTreeSet::from([[20, 20]]),
        loot: BTreeMap::new(),
        traps: BTreeMap::new(),
    });
    w
}
fn mouse(w: &mut DatsEscapeWorld, id: &str, team: &str, p: Cell, head: &str) {
    w.players.entry(team.into()).or_insert_with(|| Player {
        team_id: format!("team-{team}"),
        ..Default::default()
    });
    w.mice.insert(
        id.into(),
        Mouse {
            id: id.into(),
            team: team.into(),
            position: p,
            facing: head.into(),
            hp: 100,
            loot: Loot::default(),
            dash_ready: 0,
            immune_until: 0,
            spawn_age: 0,
            left_spawn: true,
            walked: vec![],
        },
    );
}
fn step(w: &mut DatsEscapeWorld, cmds: Value) {
    let mut commands = HashMap::new();
    for (pid, c) in cmds.as_object().unwrap() {
        commands.insert(pid.clone(), serde_json::from_value(c.clone()).unwrap());
    }
    w.step(w.turn + 1, &commands, 1.0).unwrap();
}
fn wall(w: &mut DatsEscapeWorld, p: Cell) {
    let i = w.map.index(p).unwrap();
    Arc::make_mut(&mut w.map).floor[i] = false;
}

#[test]
fn generation_is_connected_deterministic_and_has_distinct_spawns() {
    for seed in ["one", "two", "three"] {
        let cfg = DatsEscapeConfig {
            size: Some(121),
            spawn_count: 8,
            ..Default::default()
        };
        let mut a = DatsEscapeWorld::default();
        a.init(cfg.clone(), seed).unwrap();
        let mut b = DatsEscapeWorld::default();
        b.init(cfg, seed).unwrap();
        assert_eq!(a.map.floor, b.map.floor);
        assert_eq!(a.map.loot, b.map.loot);
        assert_eq!(a.map.traps, b.map.traps);
        let start = *a.map.exits.first().unwrap();
        let mut seen = BTreeSet::from([start]);
        let mut q = VecDeque::from([start]);
        while let Some(p) = q.pop_front() {
            for d in DIRS {
                let n = add(p, d);
                if a.map.open(n) && seen.insert(n) {
                    q.push_back(n);
                }
            }
        }
        assert_eq!(seen.len(), a.map.floor.iter().filter(|v| **v).count());
        for cells in &a.map.spawns {
            assert!(cells.len() >= 5);
            assert!(cells.iter().all(|p| seen.contains(p)));
        }
        a.on_player_join("a").unwrap();
        a.on_player_join("b").unwrap();
        assert_eq!(a.mice.len(), 10);
        assert_eq!(
            a.mice
                .values()
                .map(|m| m.position)
                .collect::<BTreeSet<_>>()
                .len(),
            10
        );
        let mut q = VecDeque::new();
        let mut protected = BTreeMap::new();
        for cells in &a.map.spawns {
            for p in cells {
                q.push_back(*p);
                protected.insert(*p, 0);
            }
        }
        while let Some(p) = q.pop_front() {
            let d = protected[&p];
            if d >= 19 {
                continue;
            }
            for dir in DIRS {
                let n = add(p, dir);
                if a.map.open(n) && !protected.contains_key(&n) {
                    protected.insert(n, d + 1);
                    q.push_back(n);
                }
            }
        }
        assert!(a.map.traps.keys().all(|p| !protected.contains_key(p)));
        assert!(a.balls.iter().all(|b| !protected.contains_key(&b.position)));
        assert!(a.map.loot.keys().all(|p| !protected.contains_key(p)));
    }
}

#[test]
fn periodic_refill_never_places_loot_in_spawn_protection() {
    let mut w = fixture();
    w.map = Arc::new(Map {
        size: 2,
        floor: vec![true; 4],
        spawn_at: vec![None; 4],
        spawn_protected: vec![true, false, false, false],
        spawns: vec![],
        exits: BTreeSet::new(),
        loot: BTreeMap::new(),
        traps: BTreeMap::new(),
    });
    w.config.refill_every = 1;
    for _ in 0..100 {
        step(&mut w, json!({}));
    }
    assert!(w.loot_changes.keys().any(|p| *p != [0, 0]));
    assert!(w.loot_at([0, 0]).is_none());
    assert!(w.loot_changes.keys().all(|p| *p != [0, 0]));
}

#[test]
fn maze_keeps_dead_end_branches_near_center_and_on_both_sides_of_mid_ring() {
    let mut w = DatsEscapeWorld::default();
    w.init(
        DatsEscapeConfig {
            extra_connection_density: 0.02,
            ..Default::default()
        },
        "dead-end-profile",
    )
    .unwrap();
    let size = w.map.size;
    let side = (size - 4) / 4;
    let center = [size / 2, size / 2];
    let radius = size as f64 / 2.0;
    let node_position =
        |i: usize| -> Cell { [2 + (i as i32 % side) * 4, 2 + (i as i32 / side) * 4] };
    let inside = |p: Cell| {
        (f64::from(p[0] - center[0])).hypot(f64::from(p[1] - center[1])) < size as f64 / 2.0 - 5.0
    };
    let mut near_center_leaves = 0;
    let mut mid_radius_leaves = 0;
    for i in 0..(side * side) as usize {
        let p = node_position(i);
        if !inside(p) || !w.map.open(p) {
            continue;
        }
        let r = f64::from(p[0] - center[0]).hypot(f64::from(p[1] - center[1]));
        let degree = DIRS
            .iter()
            .filter(|d| {
                let neighbor = add(p, [d[0] * 4, d[1] * 4]);
                inside(neighbor) && w.map.open(add(p, [d[0] * 2, d[1] * 2]))
            })
            .count();
        if degree == 1 && (4.0..24.0).contains(&r) {
            near_center_leaves += 1;
        }
        if degree == 1
            && ((radius * 0.35..radius * 0.45).contains(&r)
                || (radius * 0.55..radius * 0.65).contains(&r))
        {
            mid_radius_leaves += 1;
        }
    }
    assert!(
        near_center_leaves >= 5,
        "too few dead-end branches near the exit: {near_center_leaves}"
    );
    assert!(
        mid_radius_leaves > 100,
        "too few dead-end branches around the middle: {mid_radius_leaves}"
    );
}

#[test]
fn interior_hazard_density_matches_observed_profile_across_seeds() {
    // Measure a large interior sample, outside spawn protection, against the
    // ranges justified by log observations rather than the configured values.
    for seed in ["hazards-one", "hazards-two", "hazards-three"] {
        let mut w = DatsEscapeWorld::default();
        w.init(Default::default(), seed).unwrap();
        let interior = |p: Cell| {
            let dx = i64::from(p[0] - 450);
            let dy = i64::from(p[1] - 450);
            dx * dx + dy * dy < 360 * 360 && !w.map.exits.contains(&p)
        };
        let cells = (0..900)
            .flat_map(|y| (0..900).map(move |x| [x, y]))
            .filter(|&p| w.map.open(p) && interior(p))
            .count() as f64;
        let pits = w
            .map
            .traps
            .iter()
            .filter(|(p, t)| interior(**p) && **t == Trap::Pit)
            .count() as f64
            / cells;
        let teleports = w
            .map
            .traps
            .iter()
            .filter(|(p, t)| interior(**p) && **t == Trap::Teleport)
            .count() as f64
            / cells;
        let balls = w.balls.iter().filter(|b| interior(b.position)).count() as f64 / cells;
        assert!((0.012..0.016).contains(&pits), "{seed}: pit density {pits}");
        assert!(
            (0.005..0.009).contains(&teleports),
            "{seed}: teleport density {teleports}"
        );
        assert!(
            (0.0015..0.0025).contains(&balls),
            "{seed}: ball density {balls}"
        );
    }
}
#[test]
fn default_profile_is_900_by_900_and_finishes_after_900_turns() {
    let mut w = DatsEscapeWorld::default();
    w.init(Default::default(), "full-size").unwrap();
    assert_eq!(w.map.size, 900);
    assert_eq!(w.map.exits.len(), 25);
    assert_eq!(w.round_clock(), Some((900, 1_200_000)));
    assert!(!w.map.traps.is_empty());
    assert!(!w.balls.is_empty());
    w.turn = 899;
    assert!(!w.is_round_finished());
    w.step(900, &HashMap::new(), 4.0 / 3.0).unwrap();
    assert!(w.is_round_finished());
}
#[test]
fn walls_truncate_but_invalid_path_is_rejected_as_a_whole() {
    let mut w = fixture();
    mouse(&mut w, "m", "a", [4, 5], "right");
    wall(&mut w, [6, 5]);
    let c: DatsEscapeCommand =
        serde_json::from_value(json!({"mice":[{"id":"m","path":[[5,5],[7,5]]}]})).unwrap();
    assert!(w.validate("a", &c).is_err());
    step(
        &mut w,
        json!({"a":{"mice":[{"id":"m","path":[[5,5],[6,5],[7,5]]}]}}),
    );
    assert_eq!(w.mice["m"].position, [5, 5]);
    assert_eq!(w.players["a"].last_moves[0]["reason"], "wall");
    assert_eq!(w.players["a"].last_moves[0]["steps"], 1);
}
#[test]
fn collisions_are_simultaneous_and_allow_intermediate_crossing() {
    let mut w = fixture();
    mouse(&mut w, "a", "p", [4, 5], "right");
    mouse(&mut w, "b", "p", [8, 5], "left");
    step(
        &mut w,
        json!({"p":{"mice":[{"id":"a","path":[[5,5],[6,5]]},{"id":"b","path":[[7,5],[6,5]]}]}}),
    );
    assert_eq!(w.mice["a"].position, [5, 5]);
    assert_eq!(w.mice["b"].position, [7, 5]);
    let mut w = fixture();
    mouse(&mut w, "a", "p", [4, 5], "right");
    mouse(&mut w, "b", "p", [5, 5], "right");
    step(
        &mut w,
        json!({"p":{"mice":[{"id":"a","path":[[5,5],[6,5]]}]}}),
    );
    assert_eq!(w.mice["a"].position, [6, 5]);
    assert_eq!(w.mice["b"].position, [5, 5]);
}
#[test]
fn shortest_path_wins_and_waiting_mouse_keeps_its_cell() {
    let mut w = fixture();
    mouse(&mut w, "a", "p", [5, 5], "right");
    mouse(&mut w, "b", "p", [9, 5], "left");
    step(
        &mut w,
        json!({"p":{"mice":[{"id":"a","path":[[6,5]]},{"id":"b","path":[[8,5],[7,5],[6,5]]}]}}),
    );
    assert_eq!(w.mice["a"].position, [6, 5]);
    assert_eq!(w.mice["b"].position, [7, 5]);
    step(&mut w, json!({"p":{"mice":[{"id":"b","path":[[6,5]]}]}}));
    assert_eq!(w.mice["b"].position, [7, 5]);
}
#[test]
fn heal_turn_and_numeric_equipment_match_the_api() {
    let mut w = fixture();
    mouse(&mut w, "m", "p", [5, 5], "up");
    let m = w.mice.get_mut("m").unwrap();
    m.hp = 40;
    m.loot.cheese = 2;
    m.loot.cap = 1;
    step(&mut w, json!({"p":{"mice":[{"id":"m","heal":2}]}}));
    assert_eq!(w.mice["m"].hp, 100);
    assert_eq!(w.mice["m"].loot.cheese, 0);
    assert_eq!(w.players["p"].last_moves[0]["action"], "heal");
    let snap = w.snapshot(Some("p"));
    assert_eq!(snap["mice"][0]["equipment"]["cap"], 1);
    step(&mut w, json!({"p":{"mice":[{"id":"m","facing":"left"}]}}));
    assert_eq!(w.mice["m"].facing, "left");
}
#[test]
fn dash_facing_range_cooldown_and_mutual_hits() {
    let mut w = fixture();
    mouse(&mut w, "a", "p", [5, 5], "right");
    mouse(&mut w, "b", "q", [6, 5], "left");
    w.mice.get_mut("a").unwrap().hp = 20;
    w.mice.get_mut("b").unwrap().hp = 20;
    step(
        &mut w,
        json!({"p":{"mice":[{"id":"a","target":"b","path":[[6,5]]}]},"q":{"mice":[{"id":"b","target":"a","path":[[5,5]]}]}}),
    );
    assert!(w.mice.is_empty());
    assert_eq!(w.players["p"].kills, 1);
    assert_eq!(w.players["q"].kills, 1);
    let mut w = fixture();
    mouse(&mut w, "a", "p", [5, 5], "right");
    mouse(&mut w, "b", "q", [8, 5], "right");
    step(
        &mut w,
        json!({"p":{"mice":[{"id":"a","target":"b","path":[[6,5],[7,5],[8,5]]}]}}),
    );
    assert_eq!(w.mice["a"].position, [7, 5]);
    assert_eq!(w.mice["a"].facing, "right");
    assert_eq!(w.mice["b"].hp, 50);
    assert_eq!(w.mice["a"].dto(1)["dashCooldown"], 3);
    assert_eq!(w.players["p"].last_moves[0]["requested"], 2);
    let c =
        serde_json::from_value(json!({"mice":[{"id":"a","target":"b","path":[[8,5]]}]})).unwrap();
    assert!(w.validate("p", &c).is_err());
    w.turn = 4;
    assert!(w.validate("p", &c).is_ok());
}
#[test]
fn armor_absorbs_one_hit_and_immunity_blocks_strikes() {
    let mut w = fixture();
    mouse(&mut w, "a", "p", [5, 5], "right");
    mouse(&mut w, "b", "q", [6, 5], "right");
    w.mice.get_mut("b").unwrap().loot.armor = 1;
    step(
        &mut w,
        json!({"p":{"mice":[{"id":"a","target":"b","path":[[6,5]]}]}}),
    );
    assert_eq!(w.mice["b"].hp, 100);
    assert_eq!(w.mice["b"].loot.armor, 0);
    w.mice.get_mut("a").unwrap().dash_ready = 0;
    w.mice.get_mut("b").unwrap().immune_until = 10;
    step(
        &mut w,
        json!({"p":{"mice":[{"id":"a","target":"b","path":[[6,5]]}]}}),
    );
    assert_eq!(w.mice["b"].hp, 100);
}
#[test]
fn stationary_trap_reactivates_at_n_plus_6_and_cap_absorbs() {
    let mut w = fixture();
    mouse(&mut w, "m", "p", [5, 5], "up");
    Arc::make_mut(&mut w.map).traps.insert([5, 5], Trap::Pit);
    w.mice.get_mut("m").unwrap().loot.cap = 1;
    step(&mut w, json!({}));
    assert_eq!(w.mice["m"].hp, 100);
    assert_eq!(w.mice["m"].loot.cap, 0);
    assert_eq!(w.trap_ready[&[5, 5]], 7);
    for _ in 0..5 {
        step(&mut w, json!({}));
    }
    assert_eq!(w.mice["m"].hp, 100);
    step(&mut w, json!({}));
    assert_eq!(w.mice["m"].hp, 50);
}
#[test]
fn teleport_stops_path_preserves_cap_and_avoids_occupied_and_spawn_cells() {
    let mut w = fixture();
    mouse(&mut w, "m", "p", [5, 5], "right");
    mouse(&mut w, "occupied", "q", [9, 5], "left");
    w.mice.get_mut("m").unwrap().loot.cap = 1;
    {
        let map = Arc::make_mut(&mut w.map);
        map.floor.fill(false);
        for x in 5..=9 {
            let i = map.index([x, 5]).unwrap();
            map.floor[i] = true;
        }
        let i = map.index([8, 5]).unwrap();
        map.spawn_at[i] = Some(0);
    }
    Arc::make_mut(&mut w.map)
        .traps
        .insert([6, 5], Trap::Teleport);
    step(
        &mut w,
        json!({"p":{"mice":[{"id":"m","path":[[6,5],[7,5]]}]}}),
    );
    let p = w.mice["m"].position;
    assert!((p[0] - 6).pow(2) + (p[1] - 5).pow(2) <= 100);
    assert_eq!(p, [7, 5]);
    assert_ne!(p, w.mice["occupied"].position);
    assert!(w.map.spawn(p).is_none());
    assert_eq!(w.mice["m"].loot.cap, 1);
    assert_eq!(w.players["p"].last_moves[0]["reason"], "teleport");
    assert_eq!(w.players["p"].last_moves[0]["steps"], 1);
}
#[test]
fn rolling_ball_moves_six_reflects_and_hits_each_mouse_once() {
    let mut w = fixture();
    mouse(&mut w, "m", "p", [7, 5], "right");
    w.balls = vec![Ball {
        position: [4, 5],
        direction: [1, 0],
    }];
    wall(&mut w, [9, 5]);
    step(&mut w, json!({}));
    assert_eq!(w.balls[0].position, [6, 5]);
    assert_eq!(w.mice["m"].hp, 25);
    assert_eq!(w.players["p"].trap_events.len(), 1);
}
#[test]
fn loot_is_only_picked_at_final_cell_belt_changes_capacity_and_remainder_survives() {
    let mut w = fixture();
    mouse(&mut w, "m", "p", [5, 5], "right");
    w.set_loot(
        [6, 5],
        Loot {
            coins: 1,
            ..Default::default()
        },
    );
    w.set_loot(
        [7, 5],
        Loot {
            coins: 9,
            cheese: 6,
            belt: 1,
            ..Default::default()
        },
    );
    step(
        &mut w,
        json!({"p":{"mice":[{"id":"m","path":[[6,5],[7,5]]}]}}),
    );
    assert_eq!(w.mice["m"].loot.coins, 7);
    assert_eq!(w.mice["m"].loot.cheese, 4);
    assert_eq!(w.loot_at([6, 5]).unwrap().coins, 1);
    assert_eq!(w.loot_at([7, 5]).unwrap().coins, 2);
}
#[test]
fn evacuation_requires_ending_on_exit_and_recall_never_drops_loot() {
    let mut w = fixture();
    mouse(&mut w, "m", "p", [19, 20], "right");
    w.mice.get_mut("m").unwrap().loot.coins = 2;
    step(
        &mut w,
        json!({"p":{"mice":[{"id":"m","path":[[20,20],[21,20]]}]}}),
    );
    assert!(w.mice.contains_key("m"));
    assert_eq!(w.players["p"].points, 0);
    step(&mut w, json!({"p":{"mice":[{"id":"m","path":[[20,20]]}]}}));
    assert!(!w.mice.contains_key("m"));
    assert_eq!(w.players["p"].points, 31);
    let mut w = fixture();
    mouse(&mut w, "m", "p", [5, 5], "up");
    w.mice.get_mut("m").unwrap().loot.coins = 3;
    w.players.get_mut("p").unwrap().points = 105;
    step(&mut w, json!({"p":{"recall":true,"mice":[]}}));
    assert!(w.mice.is_empty());
    assert!(w.loot_at([5, 5]).is_none());
    assert_eq!(w.players["p"].points, 104);
}

#[test]
fn ball_damage_is_applied_before_evacuation_on_the_same_tick() {
    let mut w = fixture();
    mouse(&mut w, "m", "p", [19, 19], "right");
    w.mice.get_mut("m").unwrap().hp = 50;
    w.balls.push(Ball {
        position: [14, 20],
        direction: [1, 0],
    });
    step(
        &mut w,
        json!({"p":{"mice":[{"id":"m","path":[[20,19],[20,20]]}]}}),
    );
    assert!(!w.mice.contains_key("m"));
    assert_eq!(w.players["p"].mice_evacuated, 0);
    assert_eq!(w.players["p"].points, 0);
    assert_eq!(w.players["p"].losses, 1);

    let mut w = fixture();
    mouse(&mut w, "m", "p", [19, 19], "right");
    w.balls.push(Ball {
        position: [14, 20],
        direction: [1, 0],
    });
    step(
        &mut w,
        json!({"p":{"mice":[{"id":"m","path":[[20,19],[20,20]]}]}}),
    );
    assert!(!w.mice.contains_key("m"));
    assert_eq!(w.players["p"].mice_evacuated, 1);
    assert_eq!(w.players["p"].points, 1);
    assert_eq!(w.players["p"].losses, 0);
}
#[test]
fn spawn_damage_exit_immunity_and_forbidden_entry() {
    let mut w = fixture();
    mouse(&mut w, "m", "p", [5, 5], "right");
    w.mice.get_mut("m").unwrap().left_spawn = false;
    let i = w.map.index([5, 5]).unwrap();
    Arc::make_mut(&mut w.map).spawn_at[i] = Some(0);
    for _ in 0..10 {
        step(&mut w, json!({}));
    }
    assert_eq!(w.mice["m"].hp, 100);
    step(&mut w, json!({}));
    assert_eq!(w.mice["m"].hp, 90);
    step(&mut w, json!({"p":{"mice":[{"id":"m","path":[[6,5]]}]}}));
    assert_eq!(w.mice["m"].dto(w.turn)["immunityTurns"], 4);
    step(&mut w, json!({"p":{"mice":[{"id":"m","path":[[5,5]]}]}}));
    assert_eq!(w.mice["m"].position, [6, 5]);
    assert_eq!(w.players["p"].last_moves[0]["reason"], "spawn");
}
#[test]
fn personal_half_plane_wall_and_mouse_occlusion_hide_resources() {
    let mut w = fixture();
    mouse(&mut w, "m", "p", [5, 5], "right");
    for y in 1..40 {
        wall(&mut w, [7, y]);
    }
    mouse(&mut w, "e", "q", [8, 5], "left");
    w.set_loot(
        [8, 5],
        Loot {
            boots: 1,
            ..Default::default()
        },
    );
    w.balls.push(Ball {
        position: [8, 5],
        direction: [1, 0],
    });
    let s = w.snapshot(Some("p"));
    assert!(s.get("enemy").is_none());
    assert!(s.get("bags").is_none());
    assert!(s.get("traps").is_none());
    let view = w.visibility(Some("p"));
    assert!(view.contains([7, 5]));
    assert!(!view.contains([8, 5]));
    assert!(!view.contains([4, 5]));
    let mut w = fixture();
    mouse(&mut w, "a", "p", [5, 5], "right");
    mouse(&mut w, "b", "p", [6, 5], "right");
    let v = w.visibility(Some("p"));
    assert!(v.sees("a", [6, 5]));
    assert!(!v.sees("a", [7, 5]));
    assert!(v.sees("b", [7, 5]));
}
#[test]
fn bag_contents_hidden_until_own_mouse_stands_on_bag() {
    let mut w = fixture();
    mouse(&mut w, "m", "p", [5, 5], "right");
    w.set_loot(
        [6, 5],
        Loot {
            coins: 4,
            cap: 1,
            ..Default::default()
        },
    );
    let s = w.snapshot(Some("p"));
    assert_eq!(s["bags"][0]["coins"], 0);
    w.mice.get_mut("m").unwrap().position = [6, 5];
    let s = w.snapshot(Some("p"));
    assert_eq!(s["bags"][0]["coins"], 4);
    assert_eq!(s["bags"][0]["cap"], 1);
}
#[test]
fn checkpoint_restores_rng_loot_players_and_exact_continuation() {
    let mut w = DatsEscapeWorld::default();
    w.init(
        DatsEscapeConfig {
            size: Some(81),
            ..Default::default()
        },
        "rollback",
    )
    .unwrap();
    w.on_player_join("p").unwrap();
    step(&mut w, json!({}));
    let cp = w.snapshot(None);
    let mut restored = DatsEscapeWorld::default();
    restored.restore_snapshot_json(cp.clone()).unwrap();
    assert_eq!(restored.snapshot(None), cp);
    for _ in 0..20 {
        step(&mut w, json!({}));
        step(&mut restored, json!({}));
        assert_eq!(w.snapshot(None), restored.snapshot(None));
    }
}

#[test]
fn death_drops_every_item_and_respawn_waits_five_complete_turns() {
    let mut w = DatsEscapeWorld::default();
    w.init(
        DatsEscapeConfig {
            size: Some(81),
            ..Default::default()
        },
        "respawn",
    )
    .unwrap();
    w.on_player_join("p").unwrap();
    let id = w.mice.keys().next().unwrap().clone();
    let pos = w.mice[&id].position;
    w.mice.get_mut(&id).unwrap().loot = Loot {
        coins: 3,
        cheese: 2,
        boots: 1,
        belt: 1,
        armor: 1,
        cap: 1,
    };
    for m in w.mice.values_mut() {
        m.hp = 0;
    }
    step(&mut w, json!({}));
    assert!(w.mice.is_empty());
    let dropped = w.loot_at(pos).unwrap();
    assert_eq!(dropped.coins, 3);
    assert_eq!(dropped.boots, 1);
    assert_eq!(dropped.belt, 1);
    assert_eq!(dropped.armor, 1);
    assert_eq!(dropped.cap, 1);
    for _ in 0..5 {
        step(&mut w, json!({}));
        assert!(w.mice.is_empty());
    }
    step(&mut w, json!({}));
    assert_eq!(w.mice.len(), 5);
    assert!(w.mice.values().all(|m| m.hp == 100 && m.spawn_age == 0));
}

#[test]
fn interrupted_boost_still_costs_cheese_and_cooldown() {
    let mut w = fixture();
    mouse(&mut w, "a", "p", [5, 5], "right");
    mouse(&mut w, "b", "q", [7, 5], "left");
    w.mice.get_mut("a").unwrap().loot.cheese = 1;
    w.mice.get_mut("a").unwrap().loot.cap = 1;
    Arc::make_mut(&mut w.map).traps.insert([5, 5], Trap::Pit);
    step(
        &mut w,
        json!({"p":{"mice":[{"id":"a","target":"b","boost":true,"path":[[6,5],[7,5]]}]}}),
    );
    assert_eq!(w.mice["a"].position, [5, 5]);
    assert_eq!(w.mice["a"].hp, 100);
    assert_eq!(w.mice["a"].loot.cheese, 0);
    assert_eq!(w.mice["a"].dto(1)["dashCooldown"], 3);
    assert_eq!(w.mice["b"].hp, 100);
}

#[test]
fn enemy_seen_by_is_personal_and_wall_edge_adds_forward_view() {
    let mut w = fixture();
    mouse(&mut w, "a", "p", [5, 5], "right");
    mouse(&mut w, "b", "p", [6, 5], "right");
    mouse(&mut w, "e", "q", [7, 5], "left");
    w.mice.get_mut("e").unwrap().walked = vec![[8, 5], [7, 5]];
    let state = w.snapshot(Some("p"));
    assert_eq!(state["enemy"][0]["seenBy"], json!(["b"]));
    for key in [
        "speed",
        "immunityTurns",
        "dashCooldown",
        "equipment",
        "pocket",
        "teamId",
        "walked",
    ] {
        assert!(!state["enemy"][0][key].is_null(), "{key}");
    }
    let mut w = fixture();
    mouse(&mut w, "m", "p", [5, 5], "right");
    wall(&mut w, [5, 4]);
    assert!(w.visibility(Some("p")).sees("m", [6, 3]));
}

#[test]
fn random_multiplayer_moves_preserve_position_and_inventory_invariants() {
    let mut w = DatsEscapeWorld::default();
    w.init(
        DatsEscapeConfig {
            size: Some(121),
            spawn_count: 8,
            ..Default::default()
        },
        "invariants",
    )
    .unwrap();
    for p in ["a", "b", "c"] {
        w.on_player_join(p).unwrap();
    }
    let mut rng = Rng::seed("inputs");
    for tick in 1..=250 {
        let mut commands: HashMap<String, DatsEscapeCommand> = HashMap::new();
        for m in w.mice.values() {
            let mut pos = m.position;
            let mut path = vec![];
            for _ in 0..m.speed() {
                pos = add(pos, DIRS[rng.range(4)]);
                path.push(pos);
            }
            commands
                .entry(m.team.clone())
                .or_default()
                .mice
                .push(MouseAction {
                    id: m.id.clone(),
                    path,
                    ..Default::default()
                });
        }
        w.step(tick, &commands, 1.0).unwrap();
        let positions: BTreeSet<_> = w.mice.values().map(|m| m.position).collect();
        assert_eq!(positions.len(), w.mice.len(), "tick={tick}");
        for m in w.mice.values() {
            assert!(w.map.open(m.position));
            assert!((1..=100).contains(&m.hp));
            assert!(m.loot.coins <= if m.loot.belt > 0 { 7 } else { 5 });
            assert!(m.loot.cheese <= if m.loot.belt > 0 { 4 } else { 2 });
        }
    }
}

#[test]
fn extreme_coordinates_are_rejected_without_overflow() {
    let mut w = fixture();
    mouse(&mut w, "m", "p", [5, 5], "up");
    let cmd =
        serde_json::from_value(json!({"mice":[{"id":"m","path":[[i32::MIN,i32::MAX]]}]})).unwrap();
    assert!(w.validate("p", &cmd).is_err());
    assert!(w.map.index([i32::MAX, i32::MAX]).is_none());
    step(&mut w, json!({}));
}

#[test]
fn death_drop_is_available_before_pickup_regardless_of_mouse_id() {
    let mut w = fixture();
    mouse(&mut w, "a-survivor", "p", [4, 5], "right");
    mouse(&mut w, "z-victim", "p", [6, 5], "up");
    w.mice.get_mut("z-victim").unwrap().hp = 50;
    w.mice.get_mut("z-victim").unwrap().loot.coins = 3;
    Arc::make_mut(&mut w.map).traps.insert([6, 5], Trap::Pit);
    step(
        &mut w,
        json!({"p":{"mice":[{"id":"a-survivor","path":[[5,5],[6,5]]}]}}),
    );
    assert!(!w.mice.contains_key("z-victim"));
    assert_eq!(w.mice["a-survivor"].loot.coins, 3);
    assert!(w.loot_at([6, 5]).is_none());
}

#[test]
fn simultaneous_armor_hits_award_unique_damage_leader_and_ties_award_nobody() {
    let mut w = fixture();
    mouse(&mut w, "a", "p", [5, 5], "right");
    mouse(&mut w, "b", "q", [6, 4], "down");
    mouse(&mut w, "c", "r", [7, 5], "left");
    mouse(&mut w, "e", "enemy", [6, 5], "right");
    w.mice.get_mut("e").unwrap().hp = 60;
    w.mice.get_mut("e").unwrap().loot.armor = 1;
    step(
        &mut w,
        json!({
            "p":{"mice":[{"id":"a","target":"e","path":[[6,5]]}]},
            "q":{"mice":[{"id":"b","target":"e","path":[[6,5]]}]},
            "r":{"mice":[{"id":"c","target":"e","path":[[6,5]]}]}
        }),
    );
    assert!(!w.mice.contains_key("e"));
    assert_eq!(w.players["p"].kills, 1);
    assert_eq!(w.players["q"].kills, 0);
    let mut w = fixture();
    mouse(&mut w, "a", "p", [6, 4], "down");
    mouse(&mut w, "b", "q", [6, 6], "up");
    mouse(&mut w, "e", "enemy", [6, 5], "right");
    w.mice.get_mut("e").unwrap().hp = 60;
    step(
        &mut w,
        json!({
            "p":{"mice":[{"id":"a","target":"e","path":[[6,5]]}]},
            "q":{"mice":[{"id":"b","target":"e","path":[[6,5]]}]}
        }),
    );
    assert!(!w.mice.contains_key("e"));
    assert_eq!(w.players["p"].kills + w.players["q"].kills, 0);
}

#[test]
fn turn_happens_before_strikes_and_normal_movement_cannot_dodge_a_dash() {
    let mut w = fixture();
    mouse(&mut w, "a", "p", [5, 5], "right");
    mouse(&mut w, "e", "q", [6, 5], "right");
    step(
        &mut w,
        json!({
            "p":{"mice":[{"id":"a","target":"e","path":[[6,5]]}]},
            "q":{"mice":[{"id":"e","facing":"left"}]}
        }),
    );
    assert_eq!(w.mice["e"].hp, 80);
    let mut w = fixture();
    mouse(&mut w, "a", "p", [5, 5], "right");
    mouse(&mut w, "e", "q", [6, 5], "right");
    step(
        &mut w,
        json!({
            "p":{"mice":[{"id":"a","target":"e","path":[[6,5]]}]},
            "q":{"mice":[{"id":"e","path":[[6,6]]}]}
        }),
    );
    assert_eq!(w.mice["e"].hp, 50);
    assert_eq!(w.mice["e"].position, [6, 6]);
}

#[test]
fn dash_damage_uses_attacker_relative_to_enemy_facing() {
    for (facing, expected) in [("left", 20), ("up", 30), ("right", 50)] {
        let mut w = fixture();
        mouse(&mut w, "a", "p", [5, 5], "right");
        mouse(&mut w, "e", "q", [6, 5], facing);
        step(
            &mut w,
            json!({"p":{"mice":[{"id":"a","target":"e","path":[[6,5]]}]}}),
        );
        assert_eq!(w.mice["e"].hp, 100 - expected, "enemy facing {facing}");
    }

    let mut w = fixture();
    mouse(&mut w, "a", "p", [5, 5], "right");
    mouse(&mut w, "e", "q", [6, 5], "right");
    w.mice.get_mut("e").unwrap().hp = 50;
    step(
        &mut w,
        json!({"p":{"mice":[{"id":"a","target":"e","path":[[6,5]]}]}}),
    );
    assert_eq!(w.players["p"].kills, 1);
    assert_eq!(w.players["p"].points, 1);
}

#[test]
fn lethal_mutual_dashes_resolve_simultaneously_and_credit_both_kills() {
    let mut w = fixture();
    mouse(&mut w, "a", "p", [5, 5], "right");
    mouse(&mut w, "b", "q", [6, 5], "left");
    w.mice.get_mut("a").unwrap().hp = 20;
    w.mice.get_mut("b").unwrap().hp = 20;
    step(
        &mut w,
        json!({
            "p":{"mice":[{"id":"a","target":"b","path":[[6,5]]}]},
            "q":{"mice":[{"id":"b","target":"a","path":[[5,5]]}]}
        }),
    );
    assert!(w.mice.is_empty());
    assert_eq!(w.players["p"].kills, 1);
    assert_eq!(w.players["q"].kills, 1);
    assert_eq!(w.players["p"].losses, 1);
    assert_eq!(w.players["q"].losses, 1);
}

#[test]
fn recall_uses_start_of_turn_limit_of_two() {
    let mut w = fixture();
    mouse(&mut w, "a", "p", [5, 5], "up");
    mouse(&mut w, "b", "p", [6, 5], "up");
    mouse(&mut w, "c", "p", [7, 5], "up");
    let cmd = serde_json::from_value(json!({"recall":true})).unwrap();
    assert!(w.validate("p", &cmd).is_err());
    w.mice.remove("c");
    assert!(w.validate("p", &cmd).is_ok());
    step(&mut w, json!({"p":{"recall":true}}));
    assert!(w.mice.is_empty());
    assert_eq!(w.players["p"].losses, 2);
    assert!(w.validate("p", &cmd).is_err());
}
