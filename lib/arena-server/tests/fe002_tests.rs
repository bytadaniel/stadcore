use arena_server::engine::{
    ArenaPhase, CommandError, CommandPolicy, EngineConfig, EngineError, GameEngine,
    InputCommandBuffer,
};
use arena_server::registry::WorldRegistry;
use serde_json::json;

fn make_echo_engine(
    seed: &str,
    config: Option<serde_json::Value>,
    engine_cfg: EngineConfig,
) -> GameEngine {
    let registry = WorldRegistry::with_builtin_worlds();
    let mut world = registry.create("echo").unwrap();
    world.init_json(config.clone(), seed).unwrap();
    GameEngine::new(world, seed, config, engine_cfg).unwrap()
}

#[test]
fn command_buffer_respects_reject_and_overwrite_policies() {
    let mut reject_buf = InputCommandBuffer::new(CommandPolicy::RejectDuplicate);
    reject_buf
        .register("p1".into(), json!({ "dx": 1 }))
        .unwrap();
    let dup = reject_buf.register("p1".into(), json!({ "dx": 2 }));
    assert_eq!(dup, Err(CommandError::AlreadySubmitted("p1".into())));

    let null_err = reject_buf.register("p2".into(), serde_json::Value::Null);
    assert!(matches!(null_err, Err(CommandError::InvalidCommand(_))));

    let mut overwrite_buf = InputCommandBuffer::new(CommandPolicy::OverwriteLast);
    overwrite_buf
        .register("p1".into(), json!({ "dx": 1 }))
        .unwrap();
    overwrite_buf
        .register("p1".into(), json!({ "dx": 5 }))
        .unwrap();
    let drained = overwrite_buf.drain();
    assert_eq!(drained.get("p1"), Some(&json!({ "dx": 5 })));
    assert!(overwrite_buf.is_empty());
}

#[test]
fn lifecycle_lobby_running_finished_and_reset() {
    let engine = make_echo_engine(
        "seed-1",
        Some(json!({ "max_ticks": 2 })),
        EngineConfig::default(),
    );

    assert_eq!(engine.phase(), ArenaPhase::Lobby);
    // В фазе Lobby команды отклоняются
    assert_eq!(
        engine.submit_command("p1".into(), json!({ "move": "up" })),
        Err(CommandError::RoundNotRunning)
    );

    engine.join_player("p1").unwrap();
    engine.start_round().unwrap();
    assert_eq!(engine.phase(), ArenaPhase::Running);

    // Повторный старт из Running запрещён
    assert!(matches!(
        engine.start_round(),
        Err(EngineError::InvalidPhaseTransition { .. })
    ));

    // Тик 1
    engine
        .submit_command("p1".into(), json!({ "move": "up" }))
        .unwrap();
    let s1 = engine.step_once().unwrap();
    assert_eq!(s1.tick, 1);
    assert_eq!(s1.phase, ArenaPhase::Running);
    assert_eq!(s1.world_state["players"]["p1"], json!({ "move": "up" }));

    // Тик 2 -> world max_ticks достигнут -> Finished
    let s2 = engine.step_once().unwrap();
    assert_eq!(s2.tick, 2);
    assert_eq!(s2.phase, ArenaPhase::Finished);
    assert!(s2.summary.is_some());

    // Сброс раунда с новым seed возвращает в Lobby
    engine.reset_round(Some("seed-2".into()), None).unwrap();
    let reset_snap = engine.snapshot();
    assert_eq!(reset_snap.phase, ArenaPhase::Lobby);
    assert_eq!(reset_snap.seed, "seed-2");
    assert_eq!(reset_snap.tick, 0);
    assert!(reset_snap.summary.is_none());
}

#[test]
fn round_finishes_by_round_seconds_and_manual_stop() {
    let engine = make_echo_engine(
        "seed-time",
        None,
        EngineConfig {
            tick_ms: 500,
            round_seconds: Some(1),
            auto_start: true,
            command_policy: CommandPolicy::RejectDuplicate,
        },
    );
    assert_eq!(engine.phase(), ArenaPhase::Running);

    let s1 = engine.step_once().unwrap();
    assert_eq!(s1.phase, ArenaPhase::Running);
    assert_eq!(s1.round_elapsed_ms, 500);

    let s2 = engine.step_once().unwrap();
    assert_eq!(s2.phase, ArenaPhase::Finished);
    assert_eq!(s2.round_elapsed_ms, 1000);
    assert!(s2.summary.is_some());

    // Проверка ручного stop_round
    let manual = make_echo_engine(
        "seed-manual",
        None,
        EngineConfig {
            auto_start: true,
            ..Default::default()
        },
    );
    manual.stop_round().unwrap();
    assert_eq!(manual.phase(), ArenaPhase::Finished);
    assert!(manual.snapshot().summary.is_some());
}

#[tokio::test]
async fn spawn_loop_advances_ticks_and_notifies_subscribers() {
    let engine = make_echo_engine(
        "seed-async",
        Some(json!({ "max_ticks": 3 })),
        EngineConfig {
            tick_ms: 15,
            round_seconds: None,
            auto_start: true,
            command_policy: CommandPolicy::RejectDuplicate,
        },
    );

    let mut rx = engine.subscribe();
    let handle = engine.spawn_loop();

    while *rx.borrow() < 3 {
        rx.changed().await.unwrap();
    }
    handle.abort();

    let snap = engine.snapshot();
    assert_eq!(snap.tick, 3);
    assert_eq!(snap.phase, ArenaPhase::Finished);
}
