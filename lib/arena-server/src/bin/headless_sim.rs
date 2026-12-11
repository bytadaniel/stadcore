//! Быстрая безголовая симуляция мира поверх `WorldRegistry` (NDJSON через stdin/stdout).

use arena_server::registry::WorldRegistry;
use arena_server::world::PlayerId;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, BufRead, BufWriter, Write};
use std::path::PathBuf;
use std::time::Instant;

struct HeadlessConfig {
    game: String,
    seed: String,
    ticks: u64,
    dt_ms: u64,
    explicit_dt: bool,
    players: Vec<String>,
    record_jsonl: Option<PathBuf>,
}

fn parse_args() -> Result<HeadlessConfig, String> {
    let mut cfg = HeadlessConfig {
        game: "snake3d".to_string(),
        seed: "bench-seed-1".to_string(),
        ticks: 500,
        dt_ms: 1000,
        explicit_dt: false,
        players: vec!["bot1".to_string()],
        record_jsonl: None,
    };

    let mut iter = std::env::args().skip(1);
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--game" => cfg.game = iter.next().ok_or("требуется значение для --game")?,
            "--seed" => cfg.seed = iter.next().ok_or("требуется значение для --seed")?,
            "--ticks" => {
                let v = iter.next().ok_or("требуется значение для --ticks")?;
                cfg.ticks = v
                    .parse()
                    .map_err(|_| format!("некорректный --ticks: {v}"))?;
            }
            "--dt-ms" => {
                cfg.explicit_dt = true;
                let v = iter.next().ok_or("требуется значение для --dt-ms")?;
                cfg.dt_ms = v
                    .parse()
                    .map_err(|_| format!("некорректный --dt-ms: {v}"))?;
            }
            "--players" => {
                let v = iter.next().ok_or("требуется значение для --players")?;
                cfg.players = v
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from)
                    .collect();
            }
            "--record-jsonl" => {
                let v = iter.next().ok_or("требуется значение для --record-jsonl")?;
                cfg.record_jsonl = Some(PathBuf::from(v));
            }
            "-h" | "--help" => {
                return Err("Usage: headless_sim [--game snake3d] [--seed S] [--ticks N] [--dt-ms 1000] [--players p1,p2] [--record-jsonl path.jsonl]".to_string());
            }
            other => return Err(format!("неизвестный флаг: {other}")),
        }
    }
    if cfg.players.is_empty() {
        return Err("список --players не может быть пустым".to_string());
    }
    Ok(cfg)
}

fn main() {
    let cfg = match parse_args() {
        Ok(c) => c,
        Err(msg) => {
            eprintln!("{msg}");
            std::process::exit(2);
        }
    };

    let registry = WorldRegistry::with_builtin_worlds();
    let mut world = registry.create(&cfg.game).expect("create world");

    // Для snake3d подгоняем round_ticks под --ticks, чтобы рост уровней цен работал пропорционально
    let world_cfg = if cfg.game == "snake3d" {
        Some(json!({ "round_ticks": cfg.ticks.max(10) }))
    } else {
        None
    };
    world.init_json(world_cfg, &cfg.seed).expect("init world");
    let clock = world.round_clock().filter(|_| !cfg.explicit_dt);
    let dt = clock
        .map(|(ticks, ms)| ms as f64 / ticks as f64 / 1000.0)
        .unwrap_or(cfg.dt_ms as f64 / 1000.0);

    for pid in &cfg.players {
        world.on_player_join(pid).expect("join player");
    }

    let mut recorder = cfg.record_jsonl.as_ref().map(|path| {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let file = File::create(path).expect("create record file");
        let mut w = BufWriter::new(file);
        let meta = json!({
            "type": "meta",
            "game": cfg.game,
            "seed": cfg.seed,
            "tick_ms": (dt*1000.0).round() as u64,
        });
        let _ = writeln!(w, "{meta}");
        w
    });

    let stdin = io::stdin();
    let mut stdin_lines = stdin.lock().lines();
    let stdout = io::stdout();
    let mut out = BufWriter::new(stdout.lock());

    let started = Instant::now();
    let mut executed_ticks = 0_u64;

    for tick in 1..=cfg.ticks {
        let mut views = serde_json::Map::new();
        for pid in &cfg.players {
            let v = world.snapshot_json(Some(pid)).expect("snapshot");
            views.insert(pid.clone(), v);
        }

        let tick_msg = json!({
            "type": "tick",
            "tick": tick,
            "views": views,
        });
        writeln!(out, "{tick_msg}").expect("write tick");
        out.flush().expect("flush tick");

        let mut cmds: HashMap<PlayerId, Value> = HashMap::new();
        if let Some(Ok(line)) = stdin_lines.next() {
            let trimmed = line.trim();
            if !trimmed.is_empty() {
                if let Ok(parsed) = serde_json::from_str::<Value>(trimmed) {
                    if let Some(obj) = parsed.get("commands").and_then(Value::as_object) {
                        for (pid, cmd_val) in obj {
                            cmds.insert(pid.clone(), cmd_val.clone());
                        }
                    }
                }
            }
        } else {
            break;
        }

        world.step_json(tick, &cmds, dt).expect("step world");
        executed_ticks = tick;

        if let Some(rec) = recorder.as_mut() {
            let global_snap = world.snapshot_json(None).expect("global snapshot");
            let line = json!({
                "type": "tick",
                "snapshot": {
                    "phase": "running",
                    "game": cfg.game,
                    "seed": cfg.seed,
                    "tick": tick,
                    "round_elapsed_ms": clock.map(|(ticks,ms)|tick*ms/ticks).unwrap_or(tick*cfg.dt_ms),
                    "world_state": global_snap,
                }
            });
            let _ = writeln!(rec, "{line}");
        }

        if world.is_round_finished() {
            break;
        }
    }

    if let Some(rec) = recorder.as_mut() {
        let _ = rec.flush();
    }

    let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
    let tps = if elapsed_ms > 0.0 {
        executed_ticks as f64 / (elapsed_ms / 1000.0)
    } else {
        0.0
    };
    let summary = world.summary_json().expect("summary");
    let end_msg = json!({
        "type": "summary",
        "ticks": executed_ticks,
        "elapsed_ms": elapsed_ms,
        "ticks_per_sec": tps,
        "summary": summary,
    });
    writeln!(out, "{end_msg}").expect("write summary");
    out.flush().expect("flush summary");
}
