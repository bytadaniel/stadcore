use arena_visualizer::source::{SampleFileSource, SnapshotEnvelope, normalize_json_to_envelope};
use arena_visualizer::timeline::{TimeMode, TimelineBuffer};
use serde_json::json;
use std::time::{SystemTime, UNIX_EPOCH};

fn make_snap(tick: u64, game: &str) -> SnapshotEnvelope {
    SnapshotEnvelope {
        phase: "running".to_string(),
        game: game.to_string(),
        seed: "s1".to_string(),
        tick,
        round_elapsed_ms: tick * 200,
        world_state: json!({ "tick": tick }),
        summary: None,
    }
}

#[test]
fn timeline_buffer_handles_live_pause_rewind_and_capacity() {
    let mut tl = TimelineBuffer::new(5);
    assert!(tl.is_empty());

    for t in 1..=3 {
        tl.push(make_snap(t, "grid-demo"));
    }
    assert_eq!(tl.mode(), TimeMode::Live);
    assert_eq!(tl.cursor(), 2);
    assert_eq!(tl.current().unwrap().tick, 3);

    // Pause удерживает курсор на месте при поступлении новых тиков
    tl.set_mode(TimeMode::Paused);
    tl.push(make_snap(4, "grid-demo"));
    tl.push(make_snap(5, "grid-demo"));
    assert_eq!(tl.len(), 5);
    assert_eq!(tl.current().unwrap().tick, 3);

    // Перемотка ±Δt переводит в Rewind
    tl.step_delta(-10);
    assert_eq!(tl.mode(), TimeMode::Rewind);
    assert_eq!(tl.current().unwrap().tick, 1);

    tl.step_delta(2);
    assert_eq!(tl.current().unwrap().tick, 3);

    // Переполнение capacity сдвигает окно, сохраняя max_capacity
    tl.push(make_snap(6, "grid-demo"));
    assert_eq!(tl.len(), 5);
    assert_eq!(tl.current().unwrap().tick, 3);

    // Возврат в Live прыгает на последний тик
    tl.set_mode(TimeMode::Live);
    assert_eq!(tl.current().unwrap().tick, 6);
}

#[test]
fn timeline_buffer_exports_valid_jsonl_readable_by_sample_source() {
    let mut tl = TimelineBuffer::default();
    tl.push(make_snap(1, "datsmagic-lite"));
    tl.push(make_snap(2, "datsmagic-lite"));

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!("stad_core_fe007_{nanos}.jsonl"));

    let count = tl.export_jsonl(&path).unwrap();
    assert_eq!(count, 2);

    let sample = SampleFileSource::from_file(&path).unwrap();
    assert_eq!(sample.len(), 2);
    assert_eq!(sample.snapshots()[0].tick, 1);
    assert_eq!(sample.snapshots()[1].tick, 2);

    let _ = std::fs::remove_file(&path);
}

#[test]
fn normalize_json_handles_envelope_and_raw_remote_world_state() {
    let raw_remote = json!({
        "width": 1000,
        "coins": [{"x": 10, "y": 20}]
    });
    let env = normalize_json_to_envelope(raw_remote, "datsescape", 7).unwrap();
    assert_eq!(env.game, "datsescape");
    assert_eq!(env.tick, 7);
    assert_eq!(env.phase, "running");
    assert_eq!(env.world_state["width"], 1000);

    let full_env = json!({
        "phase": "finished",
        "game": "grid-demo",
        "seed": "abc",
        "tick": 42,
        "round_elapsed_ms": 8400,
        "world_state": {"width": 16}
    });
    let parsed = normalize_json_to_envelope(full_env, "ignored", 1).unwrap();
    assert_eq!(parsed.game, "grid-demo");
    assert_eq!(parsed.tick, 42);
    assert_eq!(parsed.phase, "finished");
}
