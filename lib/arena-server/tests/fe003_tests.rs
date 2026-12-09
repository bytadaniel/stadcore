use arena_server::api::{create_api_router, ApiConfig, AUTH_HEADER_NAME};
use arena_server::engine::{ArenaPhase, ArenaSnapshotEnvelope, EngineConfig, GameEngine};
use arena_server::registry::WorldRegistry;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use flate2::read::GzDecoder;
use futures_util::StreamExt;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use std::io::Read;
use tokio::net::TcpListener;
use tower::ServiceExt;

fn make_engine(engine_cfg: EngineConfig) -> GameEngine {
    let registry = WorldRegistry::with_builtin_worlds();
    let mut world = registry.create("echo").unwrap();
    world.init_json(None, "api-seed").unwrap();
    GameEngine::new(world, "api-seed", None, engine_cfg).unwrap()
}

#[tokio::test]
async fn auth_and_lifecycle_endpoints_work_end_to_end() {
    let engine = make_engine(EngineConfig::default());
    let app = create_api_router(engine.clone(), ApiConfig::default());

    // 1. /health доступен без токена
    let health_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/health")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(health_resp.status(), StatusCode::OK);

    // 2. /api/v1/move без токена -> 401
    let unauth_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/move")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"dx":1}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauth_resp.status(), StatusCode::UNAUTHORIZED);

    // 3. Join в лобби
    let join_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/lobby/join")
                .header(AUTH_HEADER_NAME, "team-1")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(join_resp.status(), StatusCode::OK);

    // 4. Move в Lobby -> 409 Conflict
    let lobby_move = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/move")
                .header(AUTH_HEADER_NAME, "team-1")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"dx":1}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(lobby_move.status(), StatusCode::CONFLICT);

    // 5. Admin start -> Running
    let start_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/admin/start")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(start_resp.status(), StatusCode::OK);
    assert_eq!(engine.phase(), ArenaPhase::Running);

    // 6. Move в Running -> 200 OK
    let move_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/move")
                .header(AUTH_HEADER_NAME, "team-1")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"dx":7}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(move_resp.status(), StatusCode::OK);

    engine.step_once().unwrap();

    // 7. GET /api/v1/state отражает применённую команду
    let state_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/state")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(state_resp.status(), StatusCode::OK);
    let body = state_resp.into_body().collect().await.unwrap().to_bytes();
    let env: ArenaSnapshotEnvelope = serde_json::from_slice(&body).unwrap();
    assert_eq!(env.tick, 1);
    assert_eq!(env.world_state["players"]["team-1"], json!({ "dx": 7 }));

    // 8. Admin stop & reset с новым seed
    let stop_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/admin/stop")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(stop_resp.status(), StatusCode::OK);
    assert_eq!(engine.phase(), ArenaPhase::Finished);

    let reset_resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/admin/reset")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"seed":"new-seed"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(reset_resp.status(), StatusCode::OK);
    assert_eq!(engine.phase(), ArenaPhase::Lobby);
    assert_eq!(engine.snapshot().seed, "new-seed");
}

#[tokio::test]
async fn gzip_negotiation_and_per_token_rate_limit_work() {
    let engine = make_engine(EngineConfig {
        auto_start: true,
        ..Default::default()
    });
    let app = create_api_router(
        engine,
        ApiConfig {
            rate_limit_per_sec: 2,
            custom_move_path: Some("/play/datsescape/move".to_string()),
        },
    );

    // Gzip negotiation на /api/v1/state
    let gz_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/state")
                .header(header::ACCEPT_ENCODING, "deflate, gzip")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(gz_resp.status(), StatusCode::OK);
    assert_eq!(
        gz_resp.headers().get(header::CONTENT_ENCODING).unwrap(),
        "gzip"
    );
    let compressed = gz_resp.into_body().collect().await.unwrap().to_bytes();
    let mut decoder = GzDecoder::new(&compressed[..]);
    let mut json_str = String::new();
    decoder.read_to_string(&mut json_str).unwrap();
    let parsed: Value = serde_json::from_str(&json_str).unwrap();
    assert_eq!(parsed["game"], "echo");

    // Rate limit = 2 req/s на токен (используем кастомный маршрут + join)
    let r1 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/lobby/join")
                .header(AUTH_HEADER_NAME, "t-limit")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r1.status(), StatusCode::OK);

    let r2 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/play/datsescape/move")
                .header(AUTH_HEADER_NAME, "t-limit")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"a":1}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r2.status(), StatusCode::OK);

    // 3-й запрос за секунду тем же токеном -> 429
    let r3 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/lobby/join")
                .header(AUTH_HEADER_NAME, "t-limit")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r3.status(), StatusCode::TOO_MANY_REQUESTS);

    // Другой токен не заблокирован
    let other = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/lobby/join")
                .header(AUTH_HEADER_NAME, "t-other")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(other.status(), StatusCode::OK);
}

#[tokio::test]
async fn websocket_visualizer_streams_initial_and_stepped_snapshots() {
    let engine = make_engine(EngineConfig {
        auto_start: true,
        ..Default::default()
    });
    let app = create_api_router(engine.clone(), ApiConfig::default());

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server_handle = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    let url = format!("ws://{addr}/stream/visualizer");
    let (mut ws, _) = tokio_tungstenite::connect_async(&url).await.unwrap();

    // Первое сообщение — начальный снапшот (tick 0)
    let first_msg = ws.next().await.unwrap().unwrap();
    let first_env: ArenaSnapshotEnvelope =
        serde_json::from_str(first_msg.to_text().unwrap()).unwrap();
    assert_eq!(first_env.tick, 0);

    // Делаем шаг симуляции -> получаем tick 1
    engine.step_once().unwrap();
    let second_msg = ws.next().await.unwrap().unwrap();
    let second_env: ArenaSnapshotEnvelope =
        serde_json::from_str(second_msg.to_text().unwrap()).unwrap();
    assert_eq!(second_env.tick, 1);

    server_handle.abort();
}
