use arena_server::api::{create_api_router, ApiConfig};
use arena_server::engine::{
    ArenaPhase, ArenaSnapshotEnvelope, CommandPolicy, EngineConfig, GameEngine,
};
use arena_server::registry::WorldRegistry;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::json;
use tower::ServiceExt;

fn make_world_engine(game: &str, seed: &str, auto_start: bool) -> GameEngine {
    let registry = WorldRegistry::with_builtin_worlds();
    let mut world = registry.create(game).unwrap();
    world.init_json(None, seed).unwrap();
    GameEngine::new(
        world,
        seed,
        None,
        EngineConfig {
            auto_start,
            command_policy: CommandPolicy::RejectDuplicate,
            ..Default::default()
        },
    )
    .unwrap()
}

#[test]
fn grid_demo_rollback_restores_exact_checkpoint_and_diverges_with_new_commands() {
    let engine = make_world_engine("grid-demo", "cp-seed", true);
    engine.join_player("p1").unwrap();

    // Прогоняем 5 тиков вправо (dx=1)
    let mut tick2_snapshot = None;
    for t in 1..=5_u64 {
        engine
            .submit_command("p1".into(), json!({ "dx": 1, "dy": 0 }))
            .unwrap();
        let snap = engine.step_once().unwrap();
        if t == 2 {
            tick2_snapshot = Some(snap);
        }
    }
    let tick5_pos = engine.snapshot().world_state["players"]["p1"]["pos"].clone();

    // Откатываемся к тику 2
    let rolled = engine.rollback_to_tick(2).unwrap();
    assert_eq!(rolled.tick, 2);
    assert_eq!(
        rolled.world_state,
        tick2_snapshot.as_ref().unwrap().world_state
    );

    // Продолжаем с тика 2 с другой командой (dx=0, dy=1)
    engine
        .submit_command("p1".into(), json!({ "dx": 0, "dy": 1 }))
        .unwrap();
    let diverged = engine.step_once().unwrap();
    assert_eq!(diverged.tick, 3);
    assert_ne!(diverged.world_state["players"]["p1"]["pos"], tick5_pos);
}

#[tokio::test]
async fn http_admin_restore_and_rollback_work_end_to_end() {
    // Имитация "внешнего" мира (Test/Prod), откуда снимаем снапшот на тике 3
    let remote = make_world_engine("datsmagic-lite", "prod-seed", true);
    remote.join_player("bot-prod").unwrap();
    for _ in 0..3 {
        remote
            .submit_command("bot-prod".into(), json!({ "ax": 80.0, "ay": 20.0 }))
            .unwrap();
        remote.step_once().unwrap();
    }
    let remote_snap = remote.snapshot();

    // Локальный сервер с другим начальным сидом
    let local = make_world_engine("datsmagic-lite", "local-init", false);
    let app = create_api_router(local.clone(), ApiConfig::default());

    // 1. Инъекция снимка через POST /api/v1/admin/restore
    let restore_body = json!({
        "world_state": remote_snap.world_state,
        "tick": remote_snap.tick,
        "seed": remote_snap.seed,
        "auto_start": true
    });
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/admin/restore")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(restore_body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let restored: ArenaSnapshotEnvelope = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(restored.tick, 3);
    assert_eq!(restored.phase, ArenaPhase::Running);
    assert_eq!(
        restored.world_state["players"]["bot-prod"],
        remote_snap.world_state["players"]["bot-prod"]
    );

    // Делаем шаг 4 локально
    local
        .submit_command("bot-prod".into(), json!({ "ax": -50.0, "ay": 0.0 }))
        .unwrap();
    let tick4 = local.step_once().unwrap();
    assert_eq!(tick4.tick, 4);

    // 2. Откатываемся назад на чекпоинт тика 3 через POST /api/v1/admin/rollback
    let rb_resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/admin/rollback")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"tick":3}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(rb_resp.status(), StatusCode::OK);
    let rb_bytes = rb_resp.into_body().collect().await.unwrap().to_bytes();
    let rolled_back: ArenaSnapshotEnvelope = serde_json::from_slice(&rb_bytes).unwrap();
    assert_eq!(rolled_back.tick, 3);
    assert_eq!(
        rolled_back.world_state["players"]["bot-prod"],
        remote_snap.world_state["players"]["bot-prod"]
    );
}
