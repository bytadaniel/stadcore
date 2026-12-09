use arena_server::api::{create_api_router, ApiConfig};
use arena_server::engine::{EngineConfig, GameEngine};
use arena_server::registry::WorldRegistry;
use arena_server::world::WorldModule;
use arena_server::worlds::snake3d::{Snake3DCommand, Snake3DConfig, Snake3DWorld, SnakeMoveInput};
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use std::collections::HashMap;
use tower::ServiceExt;

#[test]
fn snake3d_world_spawns_3_snakes_and_enforces_180_reverse_and_growth() {
    let mut world = Snake3DWorld::default();
    let cfg = Snake3DConfig {
        map_size: [60, 60, 30],
        fence_clusters: 0,
        ordinary_food_target: 0,
        golden_food_initial: 0,
        suspicious_food_target: 0,
        ..Default::default()
    };
    world.init(cfg, "seed-1").expect("init");
    world.on_player_join("p1").expect("join");

    let snap0 = world.snapshot(Some("p1"));
    assert_eq!(snap0.snakes.len(), 3);
    assert_eq!(snap0.snakes[0].geometry.len(), 1);
    assert_eq!(snap0.snakes[0].direction, [0, 0, 0]);

    let s1_id = snap0.snakes[0].id.clone();
    let p0 = snap0.snakes[0].geometry[0];

    // Первый шаг в +X (или -X, если на правом краю)
    let dir1 = if p0[0] + 2 < 60 {
        [1, 0, 0]
    } else {
        [-1, 0, 0]
    };
    let mut cmds = HashMap::new();
    cmds.insert(
        "p1".to_string(),
        Snake3DCommand {
            snakes: vec![SnakeMoveInput {
                id: s1_id.clone(),
                direction: dir1,
            }],
        },
    );
    world.step(1, &cmds, 1.0).expect("step 1");
    let snap1 = world.snapshot(Some("p1"));
    assert_eq!(snap1.snakes[0].geometry[0], [p0[0] + dir1[0], p0[1], p0[2]]);

    // Попытка разворота на 180° должна игнорироваться и записаться в errors
    let mut rev_cmds = HashMap::new();
    rev_cmds.insert(
        "p1".to_string(),
        Snake3DCommand {
            snakes: vec![SnakeMoveInput {
                id: s1_id,
                direction: [-dir1[0], 0, 0],
            }],
        },
    );
    world.step(2, &rev_cmds, 1.0).expect("step 2");
    let snap2 = world.snapshot(Some("p1"));
    assert!(!snap2.errors.is_empty());
    // Змейка продолжила движение по прежнему направлению dir1
    assert_eq!(
        snap2.snakes[0].geometry[0],
        [p0[0] + dir1[0] * 2, p0[1], p0[2]]
    );
}

#[test]
fn snake3d_world_handles_bounds_collision_penalty_and_revive() {
    let mut world = Snake3DWorld::default();
    let cfg = Snake3DConfig {
        map_size: [10, 10, 10],
        revive_timeout_sec: 2,
        fence_clusters: 0,
        ordinary_food_target: 0,
        golden_food_initial: 0,
        suspicious_food_target: 0,
        ..Default::default()
    };
    world.init(cfg, "bounds-seed").expect("init");

    // Восстанавливаем предсказуемое состояние с 100 очками у края [0, 5, 5]
    world
        .restore_snapshot_json(json!({
            "mapSize": [10, 10, 10],
            "name": "p1",
            "points": 100,
            "fences": [],
            "snakes": [{
                "id": "s1",
                "direction": [-1, 0, 0],
                "oldDirection": [-1, 0, 0],
                "geometry": [[0, 5, 5]],
                "deathCount": 0,
                "status": "alive",
                "reviveRemainMs": 0
            }],
            "enemies": [],
            "food": [],
            "specialFood": {"golden": [], "suspicious": []},
            "turn": 1,
            "reviveTimeoutSec": 2,
            "tickRemainMs": 1000,
            "errors": []
        }))
        .expect("restore");

    // Шаг в x = -1 -> смерть, штраф -10% (100 -> 90), reviveRemainMs = 2000
    world.step(2, &HashMap::new(), 1.0).expect("step crash");
    let snap_dead = world.snapshot(Some("p1"));
    assert_eq!(snap_dead.snakes[0].status, "dead");
    assert_eq!(snap_dead.snakes[0].death_count, 1);
    assert_eq!(snap_dead.snakes[0].revive_remain_ms, 2000);
    assert_eq!(snap_dead.points, 90);

    // Через 2 секунды (2 тика по 1.0s) змейка возрождается с длиной 1 и скоростью 0
    world.step(3, &HashMap::new(), 1.0).expect("revive wait 1");
    world.step(4, &HashMap::new(), 1.0).expect("revive wait 2");
    let snap_alive = world.snapshot(Some("p1"));
    assert_eq!(snap_alive.snakes[0].status, "alive");
    assert_eq!(snap_alive.snakes[0].geometry.len(), 1);
    assert_eq!(snap_alive.snakes[0].direction, [0, 0, 0]);
}

#[test]
fn snake3d_world_filters_by_30x30x30_sectors_and_hides_suspicious_points() {
    let mut world = Snake3DWorld::default();
    let cfg = Snake3DConfig {
        map_size: [180, 180, 60],
        fence_clusters: 0,
        ordinary_food_target: 0,
        golden_food_initial: 0,
        suspicious_food_target: 0,
        ..Default::default()
    };
    world.init(cfg, "vis-seed").expect("init");
    world
        .restore_snapshot_json(json!({
            "mapSize": [180, 180, 60],
            "name": "p1",
            "points": 0,
            "fences": [[10, 10, 10], [150, 150, 50]],
            "snakes": [{
                "id": "s1",
                "direction": [0, 0, 0],
                "oldDirection": [0, 0, 0],
                "geometry": [[5, 5, 5]],
                "deathCount": 0,
                "status": "alive",
                "reviveRemainMs": 0
            }],
            "enemies": [],
            "food": [
                {"c": [8, 8, 8], "points": 25, "type": 0},
                {"c": [12, 12, 12], "points": 99, "type": 2},
                {"c": [140, 140, 40], "points": 200, "type": 0}
            ],
            "specialFood": {"golden": [], "suspicious": [[12, 12, 12]]},
            "turn": 1,
            "reviveTimeoutSec": 60,
            "tickRemainMs": 1000,
            "errors": []
        }))
        .expect("restore");

    let snap = world.snapshot(Some("p1"));
    // Ближняя стена [10,10,10] видна, дальняя [150,150,50] вне сектора видимости
    assert_eq!(snap.fences, vec![[10, 10, 10]]);
    // Дальний мандарин [140,140,40] скрыт; у suspicious [12,12,12] points скрыт как 0
    assert_eq!(snap.food.len(), 2);
    let susp = snap
        .food
        .iter()
        .find(|f| f.c == [12, 12, 12])
        .expect("suspicious visible");
    assert_eq!(susp.points, 0);
}

#[test]
fn cli_parses_round_minutes_into_round_seconds() {
    let cfg = arena_server::cli::ServerCliConfig::from_args_and_env(
        [
            "arena-server".to_string(),
            "--game".to_string(),
            "snake3d".to_string(),
            "--round-minutes".to_string(),
            "20".to_string(),
        ],
        |_| None,
    )
    .expect("cli parse");
    assert_eq!(cfg.round_seconds, Some(1200));
}

#[tokio::test]
async fn snake3d_http_api_move_and_rounds_work_end_to_end() {
    let reg = WorldRegistry::with_builtin_worlds();
    let world = reg.create("snake3d").expect("create snake3d");
    let engine = GameEngine::new(
        world,
        "local-test",
        None,
        EngineConfig {
            tick_ms: 1000,
            auto_start: true,
            ..Default::default()
        },
    )
    .expect("engine");
    let app = create_api_router(engine.clone(), ApiConfig::default());

    // 1. POST /api/move с пустыми snakes автоматически регистрирует игрока и отдаёт 3 змейки
    let req = Request::builder()
        .method("POST")
        .uri("/api/move")
        .header("X-Auth-Token", "tok-1")
        .header("Content-Type", "application/json")
        .body(Body::from(r#"{"snakes":[]}"#))
        .expect("req");
    let resp = app.clone().oneshot(req).await.expect("resp");
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = resp.into_body().collect().await.expect("body").to_bytes();
    let body: Value = serde_json::from_slice(&bytes).expect("json");
    assert_eq!(body["name"], "tok-1");
    assert_eq!(body["snakes"].as_array().map(Vec::len), Some(3));
    assert_eq!(body["mapSize"], json!([180, 180, 60]));

    // 2. GET /api/rounds возвращает активный раунд
    let req_rounds = Request::builder()
        .method("GET")
        .uri("/api/rounds")
        .header("X-Auth-Token", "tok-1")
        .body(Body::empty())
        .expect("req");
    let resp_rounds = app.oneshot(req_rounds).await.expect("resp");
    assert_eq!(resp_rounds.status(), StatusCode::OK);
    let rbytes = resp_rounds
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    let rbody: Value = serde_json::from_slice(&rbytes).expect("json");
    assert_eq!(rbody["rounds"][0]["status"], "active");
}
