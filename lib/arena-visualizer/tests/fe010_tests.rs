use arena_visualizer::adapters::WorldAdapterRegistry;
use arena_visualizer::source::{
    JsonlAppendWriter, SampleFileSource, SampleTailSource, SnapshotEnvelope, SourceStatus,
    StateSource,
};
use serde_json::json;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

fn wait_for_snapshot(src: &mut SampleTailSource) -> arena_visualizer::source::SnapshotEnvelope {
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if let Some(snap) = src.poll_snapshot() {
            return snap;
        }
        thread::sleep(Duration::from_millis(25));
    }
    panic!("timed out waiting for snapshot, status={:?}", src.status());
}

#[test]
fn sample_tail_source_streams_appended_raw_and_envelope_lines() {
    let mut path = std::env::temp_dir();
    path.push(format!("fe010_tail_{}.jsonl", std::process::id()));
    let _ = std::fs::remove_file(&path);

    let mut source = SampleTailSource::connect(
        path.display().to_string(),
        "snake3d",
        Arc::new(WorldAdapterRegistry::with_defaults()),
    );

    // Пока файла нет — статус Connecting
    assert_eq!(source.status(), SourceStatus::Connecting);

    // Бот создаёт файл и пишет сырой ответ Snake3D API
    {
        let mut f = File::create(&path).expect("create tail file");
        let raw_line = json!({
            "mapSize": [180, 180, 60],
            "name": "StadTeam",
            "points": 15,
            "fences": [],
            "snakes": [{"id": "s1", "direction": [1,0,0], "oldDirection": [0,0,0], "geometry": [[5,5,5]], "deathCount": 0, "status": "alive", "reviveRemainMs": 0}],
            "enemies": [],
            "food": [],
            "specialFood": {"golden": [], "suspicious": []},
            "turn": 101,
            "reviveTimeoutSec": 60,
            "tickRemainMs": 800,
            "errors": []
        });
        writeln!(f, "{raw_line}").expect("write first line");
        f.flush().expect("flush");
    }

    let snap1 = wait_for_snapshot(&mut source);
    assert_eq!(snap1.game, "snake3d");
    assert_eq!(snap1.tick, 101);
    assert_eq!(snap1.world_state["points"], 15);
    assert_eq!(source.status(), SourceStatus::Connected);

    // Бот дописывает второй тик в формате SampleLine::Tick
    {
        let mut f = OpenOptions::new().append(true).open(&path).expect("append");
        let tick_line = json!({
            "type": "tick",
            "snapshot": {
                "phase": "running",
                "game": "snake3d",
                "seed": "StadTeam",
                "tick": 102,
                "round_elapsed_ms": 1000,
                "world_state": {
                    "mapSize": [180, 180, 60],
                    "name": "StadTeam",
                    "points": 25,
                    "snakes": [],
                    "turn": 102
                }
            }
        });
        writeln!(f, "{tick_line}").expect("write second line");
        f.flush().expect("flush");
    }

    let snap2 = wait_for_snapshot(&mut source);
    assert_eq!(snap2.tick, 102);
    assert_eq!(snap2.world_state["points"], 25);

    drop(source);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn jsonl_append_writer_writes_valid_sample_file_in_dir() {
    let mut dir = std::env::temp_dir();
    dir.push(format!("fe010_rec_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);

    let mut writer = JsonlAppendWriter::prepare(&dir, "", "Test", 400);
    assert!(writer.path().is_none());

    let snap = SnapshotEnvelope {
        phase: "running".to_string(),
        game: "snake3d".to_string(),
        seed: "StadTeam".to_string(),
        tick: 12,
        round_elapsed_ms: 400,
        world_state: json!({"turn": 12, "points": 7}),
        summary: None,
    };
    writer.write_tick(&snap).expect("write tick");
    let file_path = writer.path().expect("resolved path").to_path_buf();
    let file_name = file_path
        .file_name()
        .and_then(|n| n.to_str())
        .expect("file name");
    assert!(file_name.ends_with("_snake3d_StadTeam_test.jsonl"));
    drop(writer);

    let sample = SampleFileSource::from_file(&file_path).expect("read recorded sample");
    assert_eq!(sample.len(), 1);
    assert_eq!(sample.snapshots()[0].tick, 12);
    assert_eq!(sample.snapshots()[0].game, "snake3d");

    // Кастомное имя файла
    let mut custom_writer = JsonlAppendWriter::prepare(&dir, "my_match", "Test", 400);
    custom_writer.write_tick(&snap).expect("write custom");
    assert_eq!(
        custom_writer
            .path()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str()),
        Some("my_match.jsonl")
    );

    let _ = std::fs::remove_dir_all(&dir);
}
