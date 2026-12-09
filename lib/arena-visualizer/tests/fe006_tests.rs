use arena_visualizer::source::{SampleFileSource, SourceStatus, StateSource};
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_sample_path(label: &str) -> std::path::PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("stad_core_fe006_{label}_{nanos}.jsonl"))
}

#[test]
fn sample_file_source_parses_and_navigates_ticks() {
    let path = temp_sample_path("nav");
    let content = [
        r#"{"type":"meta","game":"grid-demo","seed":"s1","tick_ms":200,"started_at_unix_ms":1}"#,
        r#"{"type":"tick","tick":1,"commands":{},"snapshot":{"phase":"running","game":"grid-demo","seed":"s1","tick":1,"round_elapsed_ms":200,"world_state":{"width":16,"height":16}}}"#,
        r#"{"type":"tick","tick":2,"commands":{},"snapshot":{"phase":"running","game":"grid-demo","seed":"s1","tick":2,"round_elapsed_ms":400,"world_state":{"width":16,"height":16}}}"#,
        r#"{"type":"tick","tick":3,"commands":{},"snapshot":{"phase":"finished","game":"grid-demo","seed":"s1","tick":3,"round_elapsed_ms":600,"world_state":{"width":16,"height":16}}}"#,
    ]
    .join("\n");
    std::fs::write(&path, content).unwrap();

    let mut src = SampleFileSource::from_file(&path).unwrap();
    src.set_playing(false);

    assert_eq!(src.len(), 3);
    assert_eq!(src.current_index(), 0);
    assert_eq!(src.poll_snapshot().unwrap().tick, 1);

    src.step_forward();
    assert_eq!(src.current_index(), 1);
    assert_eq!(src.poll_snapshot().unwrap().tick, 2);

    src.seek(2);
    assert_eq!(src.poll_snapshot().unwrap().tick, 3);
    assert_eq!(src.status(), SourceStatus::Playback { index: 2, total: 3 });

    src.step_backward();
    assert_eq!(src.current_index(), 1);

    let _ = std::fs::remove_file(&path);
}

#[test]
fn sample_file_source_rejects_empty_sample() {
    let path = temp_sample_path("empty");
    let content =
        r#"{"type":"meta","game":"echo","seed":"s","tick_ms":200,"started_at_unix_ms":1}"#;
    std::fs::write(&path, content).unwrap();

    assert!(SampleFileSource::from_file(&path).is_err());

    let _ = std::fs::remove_file(&path);
}
