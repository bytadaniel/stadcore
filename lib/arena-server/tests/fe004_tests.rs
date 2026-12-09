use arena_server::engine::{ArenaPhase, CommandPolicy, EngineConfig, GameEngine};
use arena_server::recorder::{SampleError, SampleReader, SampleRecorder};
use arena_server::registry::WorldRegistry;
use serde_json::json;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn temp_test_dir(label: &str) -> std::path::PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("stad_core_fe004_{label}_{nanos}"));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[tokio::test]
async fn recorder_writes_10_ticks_and_reader_restores_exact_snapshots() {
    let dir = temp_test_dir("10ticks");
    let cfg_json = Some(json!({ "max_ticks": 10 }));

    let registry = WorldRegistry::with_builtin_worlds();
    let mut world = registry.create("echo").unwrap();
    world.init_json(cfg_json.clone(), "sample-seed").unwrap();

    let engine = GameEngine::new(
        world,
        "sample-seed",
        cfg_json.clone(),
        EngineConfig {
            tick_ms: 200,
            round_seconds: None,
            auto_start: true,
            command_policy: CommandPolicy::RejectDuplicate,
        },
    )
    .unwrap();

    let recorder = SampleRecorder::start(&dir, "echo", "sample-seed", 200, cfg_json).unwrap();
    let sample_path = recorder.file_path().to_path_buf();
    engine.set_recorder(Some(recorder));
    engine.join_player("bot-1").unwrap();

    for t in 1..=10_u64 {
        engine
            .submit_command("bot-1".into(), json!({ "step": t }))
            .unwrap();
        let snap = engine.step_once().unwrap();
        assert_eq!(snap.tick, t);
    }
    assert_eq!(engine.phase(), ArenaPhase::Finished);

    // Даём фоновой задаче записи время дописать буфер на диск
    engine.set_recorder(None);
    tokio::time::sleep(Duration::from_millis(50)).await;

    let reader = SampleReader::from_file(&sample_path).unwrap();
    assert_eq!(reader.meta().game, "echo");
    assert_eq!(reader.meta().seed, "sample-seed");
    assert_eq!(reader.meta().tick_ms, 200);
    assert_eq!(reader.ticks().len(), 10);

    for idx in 0..10 {
        let rec = reader.get_tick(idx).unwrap();
        let expected_tick = (idx + 1) as u64;
        assert_eq!(rec.tick, expected_tick);
        assert_eq!(
            rec.commands.get("bot-1"),
            Some(&json!({ "step": expected_tick }))
        );
        assert_eq!(
            rec.snapshot.world_state["players"]["bot-1"],
            json!({ "step": expected_tick })
        );
    }

    assert!(reader.summary().is_some());
    assert_eq!(reader.summary().unwrap()["final_tick"], 10);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn reader_rejects_missing_meta_and_corrupt_jsonl() {
    let dir = temp_test_dir("invalid");
    let no_meta = dir.join("no_meta.jsonl");
    std::fs::write(&no_meta, "\n").unwrap();
    assert!(matches!(
        SampleReader::from_file(&no_meta),
        Err(SampleError::MissingMeta)
    ));

    let corrupt = dir.join("corrupt.jsonl");
    std::fs::write(&corrupt, "{bad json}\n").unwrap();
    assert!(matches!(
        SampleReader::from_file(&corrupt),
        Err(SampleError::InvalidLine { line: 1, .. })
    ));

    let _ = std::fs::remove_dir_all(&dir);
}
