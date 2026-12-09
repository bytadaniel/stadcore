use arena_server::cli::{CliError, ServerCliConfig};
use arena_server::registry::{RegistryError, WorldRegistry};
use arena_server::world::{PlayerId, WorldError, WorldModule};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;

#[derive(Debug, Default, Deserialize)]
struct DummyConfig {
    target_score: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct DummyCommand {
    delta: u32,
}

#[derive(Debug, Clone, Serialize)]
struct DummySnapshot {
    seed: String,
    tick: u64,
    scores: HashMap<PlayerId, u32>,
}

#[derive(Debug, Clone, Serialize)]
struct DummySummary {
    finished: bool,
}

#[derive(Default)]
struct DummyWorld {
    seed: String,
    tick: u64,
    target_score: u32,
    scores: HashMap<PlayerId, u32>,
}

impl WorldModule for DummyWorld {
    type Config = DummyConfig;
    type Command = DummyCommand;
    type StateSnapshot = DummySnapshot;
    type RoundSummary = DummySummary;

    fn game_id(&self) -> &'static str {
        "dummy"
    }

    fn init(&mut self, config: Self::Config, seed: &str) -> Result<(), WorldError> {
        self.seed = seed.to_string();
        self.tick = 0;
        self.target_score = config.target_score;
        self.scores.clear();
        Ok(())
    }

    fn on_player_join(&mut self, player_id: &str) -> Result<(), WorldError> {
        self.scores.insert(player_id.to_string(), 0);
        Ok(())
    }

    fn on_player_leave(&mut self, player_id: &str) -> Result<(), WorldError> {
        self.scores.remove(player_id);
        Ok(())
    }

    fn step(
        &mut self,
        tick: u64,
        commands: &HashMap<PlayerId, Self::Command>,
        _dt: f64,
    ) -> Result<(), WorldError> {
        self.tick = tick;
        for (player, cmd) in commands {
            let entry = self.scores.entry(player.clone()).or_insert(0);
            *entry += cmd.delta;
        }
        Ok(())
    }

    fn snapshot(&self, _viewer: Option<&str>) -> Self::StateSnapshot {
        DummySnapshot {
            seed: self.seed.clone(),
            tick: self.tick,
            scores: self.scores.clone(),
        }
    }

    fn is_round_finished(&self) -> bool {
        self.target_score > 0 && self.scores.values().any(|&s| s >= self.target_score)
    }

    fn summary(&self) -> Self::RoundSummary {
        DummySummary {
            finished: self.is_round_finished(),
        }
    }
}

#[test]
fn registry_registers_and_rejects_unknown_or_duplicate_games() {
    let mut registry = WorldRegistry::with_builtin_worlds();
    assert!(registry.list_ids().contains(&"echo".to_string()));

    registry
        .register("dummy", || Box::new(DummyWorld::default()))
        .expect("dummy world must register");

    let dup_err = registry
        .register("dummy", || Box::new(DummyWorld::default()))
        .expect_err("duplicate registration must fail");
    assert!(matches!(dup_err, RegistryError::DuplicateGame { .. }));

    let unknown_err = match registry.create("missing-game") {
        Err(err) => err,
        Ok(_) => panic!("unknown game must fail"),
    };
    assert!(matches!(unknown_err, RegistryError::UnknownGame { .. }));
}

#[test]
fn dyn_world_executes_typed_lifecycle_through_json() {
    let mut registry = WorldRegistry::with_builtin_worlds();
    registry
        .register("dummy", || Box::new(DummyWorld::default()))
        .unwrap();

    let mut world = registry.create("dummy").unwrap();
    world
        .init_json(Some(json!({ "target_score": 10 })), "seed-42")
        .unwrap();
    world.on_player_join("team-a").unwrap();

    let mut cmds = HashMap::new();
    cmds.insert("team-a".to_string(), json!({ "delta": 10 }));
    world.step_json(1, &cmds, 0.2).unwrap();

    assert!(world.is_round_finished());
    let snap = world.snapshot_json(None).unwrap();
    assert_eq!(snap["seed"], "seed-42");
    assert_eq!(snap["tick"], 1);
    assert_eq!(snap["scores"]["team-a"], 10);
}

#[test]
fn cli_parses_args_and_falls_back_to_env() {
    let env_map = HashMap::from([
        ("ARENA_GAME", "datsescape"),
        ("ARENA_SEED", "env-seed"),
        ("ARENA_TICK_MS", "100"),
        ("ARENA_AUTO_START", "true"),
    ]);

    let cfg = ServerCliConfig::from_args_and_env(
        vec![
            "arena-server".to_string(),
            "--seed".to_string(),
            "cli-seed".to_string(),
            "--round-seconds".to_string(),
            "600".to_string(),
        ],
        |key| env_map.get(key).map(|s| (*s).to_string()),
    )
    .expect("valid cli+env config");

    assert_eq!(cfg.game, "datsescape");
    assert_eq!(cfg.seed, "cli-seed");
    assert_eq!(cfg.tick_ms, 100);
    assert_eq!(cfg.round_seconds, Some(600));
    assert!(cfg.auto_start);
}

#[test]
fn cli_rejects_invalid_tick_ms_and_unknown_flag() {
    let zero_tick = ServerCliConfig::from_args_and_env(
        vec![
            "arena-server".to_string(),
            "--tick-ms".to_string(),
            "0".to_string(),
        ],
        |_| None,
    );
    assert!(matches!(zero_tick, Err(CliError::InvalidArgument(_))));

    let unknown = ServerCliConfig::from_args_and_env(
        vec!["arena-server".to_string(), "--wat".to_string()],
        |_| None,
    );
    assert!(matches!(unknown, Err(CliError::InvalidArgument(_))));
}
