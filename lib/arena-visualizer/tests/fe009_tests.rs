use arena_visualizer::adapters::{WorldAdapter, WorldAdapterRegistry, snake3d::Snake3DAdapter};
use arena_visualizer::source::{HttpPollSource, StateSource, normalize_json_to_envelope};
use flate2::Compression;
use flate2::write::GzEncoder;
use serde_json::json;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

#[test]
fn registry_contains_default_adapters() {
    let reg = WorldAdapterRegistry::with_defaults();
    let ids = reg.ids();
    assert!(ids.contains(&"snake3d"));
    assert!(ids.contains(&"datsmagic-lite"));
    assert!(ids.contains(&"grid-demo"));
}

#[test]
fn normalize_snake3d_move_response_sets_game_and_tick() {
    let raw = json!({
        "mapSize": [180, 180, 60],
        "name": "StadTeam",
        "points": 42,
        "fences": [[10, 20, 30]],
        "snakes": [
            {
                "id": "6e7c5aca-2415-42fc-940a-017c90c5313d",
                "direction": [1, 0, 0],
                "oldDirection": [0, 0, 0],
                "geometry": [[8, 38, 54]],
                "deathCount": 0,
                "status": "alive",
                "reviveRemainMs": 0
            }
        ],
        "enemies": [
            {
                "geometry": [[17, 37, 3], [17, 38, 3]],
                "status": "alive",
                "kills": 1
            }
        ],
        "food": [{"c": [75, 120, 59], "points": 7, "type": 0}],
        "specialFood": {"golden": [[2, 41, 0]], "suspicious": [[33, 35, 32]]},
        "turn": 295,
        "reviveTimeoutSec": 60,
        "tickRemainMs": 119,
        "errors": []
    });

    let env = normalize_json_to_envelope(raw, "auto", 1).expect("normalize snake3d");
    assert_eq!(env.game, "snake3d");
    assert_eq!(env.tick, 295);
    assert_eq!(env.seed, "StadTeam");
    assert_eq!(env.phase, "running");
    assert_eq!(env.world_state["points"], 42);
}

#[test]
fn http_poll_source_posts_empty_snakes_to_api_move_with_gzip() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock server");
    let addr = listener.local_addr().expect("local addr");

    let payload = json!({
        "mapSize": [180, 180, 60],
        "name": "StadTeam",
        "points": 10,
        "fences": [],
        "snakes": [{"id": "s1", "direction": [0,0,0], "oldDirection": [0,0,0], "geometry": [[1,2,3]], "deathCount": 0, "status": "alive", "reviveRemainMs": 0}],
        "enemies": [],
        "food": [],
        "specialFood": {"golden": [], "suspicious": []},
        "turn": 295,
        "reviveTimeoutSec": 60,
        "tickRemainMs": 500,
        "errors": []
    });
    let payload_bytes = serde_json::to_vec(&payload).expect("serialize");
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(&payload_bytes).expect("gzip write");
    let gz_body = encoder.finish().expect("gzip finish");

    let handle = thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .expect("timeout");
        let mut buf = [0_u8; 4096];
        let n = stream.read(&mut buf).expect("read request");
        let req_str = String::from_utf8_lossy(&buf[..n]).to_string();

        assert!(
            req_str.starts_with("POST /api/move "),
            "expected POST /api/move, got: {req_str}"
        );
        assert!(
            req_str
                .to_ascii_lowercase()
                .contains("x-auth-token: secret-123"),
            "missing X-Auth-Token header: {req_str}"
        );
        assert!(
            req_str.contains(r#"{"snakes":[]}"#),
            "missing empty snakes body: {req_str}"
        );

        let header = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Encoding: gzip\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            gz_body.len()
        );
        stream.write_all(header.as_bytes()).expect("write header");
        stream.write_all(&gz_body).expect("write body");
    });

    let mut source = HttpPollSource::connect_with_spec(
        format!("http://{addr}/api/move"),
        "secret-123",
        50,
        "auto",
        Snake3DAdapter.http_poll_spec(),
        Arc::new(WorldAdapterRegistry::with_defaults()),
    );

    let deadline = Instant::now() + Duration::from_secs(3);
    let mut received = None;
    while Instant::now() < deadline {
        if let Some(snap) = source.poll_snapshot() {
            received = Some(snap);
            break;
        }
        thread::sleep(Duration::from_millis(25));
    }

    drop(source);
    handle.join().expect("server thread");

    let snap = received.expect("expected snapshot from HttpPollSource");
    assert_eq!(snap.game, "snake3d");
    assert_eq!(snap.tick, 295);
    assert_eq!(snap.seed, "StadTeam");
}
