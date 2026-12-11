//! Public DatsEscape contract on the separately named StadEscape world (FE-016).
use arena_server::api::{create_api_router, ApiConfig};
use arena_server::engine::{ArenaPhase, EngineConfig, GameEngine};
use arena_server::registry::WorldRegistry;
use axum::{
    body::Body,
    http::{HeaderMap, Request, StatusCode},
    Router,
};
use flate2::read::GzDecoder;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use std::io::Read;
use std::time::Duration;
use tower::ServiceExt;

fn engine() -> GameEngine {
    let mut world = WorldRegistry::with_builtin_worlds()
        .create("stadescape")
        .unwrap();
    world
        .init_json(Some(json!({"size":61,"spawn_count":4})), "fe016")
        .unwrap();
    let engine = GameEngine::new(
        world,
        "fe016",
        None,
        EngineConfig {
            auto_start: true,
            ..Default::default()
        },
    )
    .unwrap();
    engine.configure_round_clock(900, 1_200_000);
    engine
}
async fn request(
    app: &Router,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: Option<Value>,
    gzip: bool,
) -> (StatusCode, HeaderMap, Value) {
    let mut req = Request::builder().method(method).uri(path);
    if let Some(t) = token {
        req = req.header("X-Auth-Token", t);
    }
    if gzip {
        req = req.header("Accept-Encoding", "gzip");
    }
    if body.is_some() {
        req = req.header("Content-Type", "application/json");
    }
    let resp = app
        .clone()
        .oneshot(
            req.body(
                body.map(|b| Body::from(b.to_string()))
                    .unwrap_or(Body::empty()),
            )
            .unwrap(),
        )
        .await
        .unwrap();
    let status = resp.status();
    let headers = resp.headers().clone();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let value = if headers.get("content-encoding").is_some_and(|h| h == "gzip") {
        let mut text = String::new();
        GzDecoder::new(bytes.as_ref())
            .read_to_string(&mut text)
            .unwrap();
        serde_json::from_str(&text).unwrap()
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    (status, headers, value)
}

#[tokio::test(start_paused = true)]
async fn arena_matches_required_fields_and_numeric_equipment() {
    let e = engine();
    let app = create_api_router(e.clone(), ApiConfig::default());
    let (status, headers, s) =
        request(&app, "GET", "/api/arena", Some("private-token"), None, true).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["x-ratelimit-limit"], "3");
    assert_eq!(headers["content-encoding"], "gzip");
    assert_eq!(e.game_id(), "stadescape");
    assert_eq!(s["size"], json!([61, 61]));
    assert!(s["roundId"].as_str().unwrap().starts_with("stadescape-"));
    assert!(s["nextTurnIn"].as_f64().unwrap() <= 4.0 / 3.0);
    let mice = s["mice"].as_array().unwrap();
    assert_eq!(mice.len(), 5);
    let positions: std::collections::BTreeSet<_> =
        mice.iter().map(|m| m["position"].to_string()).collect();
    assert_eq!(positions.len(), 5);
    for m in mice {
        for key in [
            "id",
            "position",
            "facing",
            "hp",
            "speed",
            "dashCooldown",
            "immunityTurns",
            "pocket",
            "equipment",
        ] {
            assert!(!m[key].is_null(), "{key}");
        }
        for key in ["boots", "belt", "armor", "cap"] {
            assert!(m["equipment"][key].is_u64());
        }
    }
    assert!(s.get("_checkpoint").is_none());
    assert!(s.get("points").is_none());
    assert!(s.get("boots").is_none());
    assert!(!e
        .snapshot()
        .world_state
        .to_string()
        .contains("private-token"));
}
#[tokio::test(start_paused = true)]
async fn semantic_errors_do_not_fill_queue_duplicate_has_observed_envelope() {
    let e = engine();
    let app = create_api_router(e.clone(), ApiConfig::default());
    let (_, _, s) = request(&app, "GET", "/api/arena", Some("a"), None, false).await;
    let command = json!({"roundId":s["roundId"],"turnNo":s["turnNo"],"mice":[{"id":s["mice"][0]["id"],"facing":"right"}]});
    let mut stale = command.clone();
    stale["turnNo"] = json!(99);
    let (status, _, bad) = request(&app, "POST", "/api/move", Some("a"), Some(stale), false).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        bad["errors"][0],
        "command is for turn 99, the current turn is 0"
    );
    let (_, _, accepted) = request(
        &app,
        "POST",
        "/api/move",
        Some("a"),
        Some(command.clone()),
        false,
    )
    .await;
    assert_eq!(accepted, json!({"code":0,"errors":[]}));
    tokio::time::advance(Duration::from_secs(1)).await;
    let (_, _, duplicate) =
        request(&app, "POST", "/api/move", Some("a"), Some(command), false).await;
    assert_eq!(
        duplicate,
        json!({"code":0,"errors":["command already submitted this turn"]})
    );
    e.step_once().unwrap();
    let (_, _, next) = request(&app, "GET", "/api/arena", Some("a"), None, false).await;
    let mv = &next["moves"][0];
    for key in [
        "mouseId",
        "action",
        "requested",
        "steps",
        "completed",
        "alive",
        "position",
        "facing",
    ] {
        assert!(!mv[key].is_null());
    }
    assert_eq!(mv["action"], "turn");
    assert!(mv.get("reason").is_none());
}
#[tokio::test(start_paused = true)]
async fn rate_limit_is_three_shared_requests_per_token_in_a_sliding_window() {
    let app = create_api_router(
        engine(),
        ApiConfig {
            rate_limit_per_sec: 999,
            ..Default::default()
        },
    );
    for path in ["/api/arena", "/api/logs", "/api/rounds"] {
        assert_eq!(
            request(&app, "GET", path, Some("a"), None, false).await.0,
            StatusCode::OK
        );
    }
    let (status, h, v) =
        request(&app, "POST", "/api/move", Some("a"), Some(json!({})), false).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert!(v["error"].is_string());
    assert_eq!(h["retry-after"], "1");
    assert_eq!(
        request(&app, "GET", "/api/arena", Some("b"), None, false)
            .await
            .0,
        StatusCode::OK
    );
    tokio::time::advance(Duration::from_millis(999)).await;
    assert_eq!(
        request(&app, "GET", "/api/logs", Some("a"), None, false)
            .await
            .0,
        StatusCode::TOO_MANY_REQUESTS
    );
    tokio::time::advance(Duration::from_millis(1)).await;
    assert_eq!(
        request(&app, "GET", "/api/logs", Some("a"), None, false)
            .await
            .0,
        StatusCode::OK
    );
}
#[tokio::test(start_paused = true)]
async fn missing_token_and_wrong_json_types_have_gateway_and_public_error_shapes() {
    let app = create_api_router(engine(), ApiConfig::default());
    let (status, _, v) = request(&app, "GET", "/api/arena", None, None, false).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(v, json!({"error":"token is required","errCode":1}));
    request(&app, "GET", "/api/arena", Some("a"), None, false).await;
    let (status, _, v) = request(
        &app,
        "POST",
        "/api/move",
        Some("a"),
        Some(json!({"mice":[{"id":"m","heal":false}]})),
        false,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(v["errors"].is_array());
    assert!(v.get("mice").is_none());
    let (status, _, v) = request(
        &app,
        "POST",
        "/api/move",
        Some("a"),
        Some(json!({"mice":[{"id":"m","path":[[1.2,3]]}]})),
        false,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(v["errors"].is_array());
}
#[tokio::test(start_paused = true)]
async fn rounds_logs_statistics_and_exact_900_tick_duration() {
    let e = engine();
    let app = create_api_router(e.clone(), ApiConfig::default());
    request(&app, "GET", "/api/arena", Some("a"), None, false).await;
    let (_, _, rounds) = request(&app, "GET", "/api/rounds", Some("a"), None, false).await;
    assert_eq!(rounds["rounds"][0]["duration"], 1200.0);
    assert_eq!(rounds["rounds"][0]["status"], "active");
    assert_ne!(rounds["now"], "2026-01-01T00:00:00Z");
    let (_, _, logs) = request(&app, "GET", "/api/logs", Some("a"), None, false).await;
    assert!(logs[0]["time"].as_str().unwrap().ends_with('Z'));
    assert!(logs[0]["message"].is_string());
    for _ in 0..900 {
        e.step_once().unwrap();
    }
    assert_eq!(e.phase(), ArenaPhase::Finished);
    assert_eq!(e.snapshot().round_elapsed_ms, 1_200_000);
    assert_eq!(e.snapshot().tick, 900);
    tokio::time::advance(Duration::from_secs(1)).await;
    let (_, _, stats) = request(&app, "GET", "/stats", Some("a"), None, false).await;
    assert_eq!(stats["total"]["players"].as_array().unwrap().len(), 1);
    let (_, _, rounds) = request(&app, "GET", "/api/rounds", Some("a"), None, false).await;
    assert_eq!(rounds["rounds"][0]["status"], "finished");
}
#[test]
fn malformed_commands_cannot_stop_simulation_and_rollback_restores_turn() {
    let e = engine();
    e.join_player("p").unwrap();
    let before = e.snapshot_for(Some("p")).unwrap();
    assert!(e
        .submit_command(
            "p".into(),
            json!({"mice":[{"id":"unknown","path":[[0,0]]}]})
        )
        .is_err());
    e.step_once().unwrap();
    e.step_once().unwrap();
    e.rollback_to_tick(1).unwrap();
    assert_eq!(e.snapshot_for(Some("p")).unwrap()["turnNo"], 1);
    assert_eq!(before["mice"], e.snapshot_for(Some("p")).unwrap()["mice"]);
}
