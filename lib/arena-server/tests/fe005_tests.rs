use arena_server::engine::{CommandPolicy, EngineConfig, GameEngine};
use arena_server::primitives::Vec2;
use arena_server::registry::WorldRegistry;
use serde_json::json;

#[test]
fn vec2_math_and_clamping_work() {
    let v = Vec2::new(3.0, 4.0);
    assert!((v.length() - 5.0).abs() < 1e-9);
    let clamped = v.clamp_length(2.5);
    assert!((clamped.length() - 2.5).abs() < 1e-9);
    assert_eq!(Vec2::ZERO.normalize_or_zero(), Vec2::ZERO);
    assert!((Vec2::ZERO.distance_to(v) - 5.0).abs() < 1e-9);
}

#[test]
fn registry_switches_between_grid_demo_and_datsmagic_lite() {
    let registry = WorldRegistry::with_builtin_worlds();
    let ids = registry.list_ids();
    assert!(ids.contains(&"echo".to_string()));
    assert!(ids.contains(&"grid-demo".to_string()));
    assert!(ids.contains(&"datsmagic-lite".to_string()));

    let mut grid = registry.create("grid-demo").unwrap();
    grid.init_json(None, "s1").unwrap();
    assert_eq!(grid.game_id(), "grid-demo");

    let mut magic = registry.create("datsmagic-lite").unwrap();
    magic.init_json(None, "s1").unwrap();
    assert_eq!(magic.game_id(), "datsmagic-lite");
}

#[test]
fn grid_demo_is_deterministic_for_identical_seed_and_commands() {
    let run_once = |seed: &str| {
        let registry = WorldRegistry::with_builtin_worlds();
        let mut world = registry.create("grid-demo").unwrap();
        world.init_json(None, seed).unwrap();
        let engine = GameEngine::new(
            world,
            seed,
            None,
            EngineConfig {
                auto_start: true,
                command_policy: CommandPolicy::RejectDuplicate,
                ..Default::default()
            },
        )
        .unwrap();
        engine.join_player("p1").unwrap();
        for _ in 0..5 {
            engine
                .submit_command("p1".into(), json!({ "dx": 1, "dy": 0 }))
                .unwrap();
            engine.step_once().unwrap();
        }
        engine.snapshot()
    };

    let s1 = run_once("det-grid-42");
    let s2 = run_once("det-grid-42");
    let s3 = run_once("det-grid-99");

    assert_eq!(s1.world_state, s2.world_state);
    assert_ne!(s1.world_state, s3.world_state);
}

#[test]
fn datsmagic_lite_is_deterministic_for_identical_seed_and_commands() {
    let run_once = |seed: &str| {
        let registry = WorldRegistry::with_builtin_worlds();
        let mut world = registry.create("datsmagic-lite").unwrap();
        world.init_json(None, seed).unwrap();
        let engine = GameEngine::new(
            world,
            seed,
            None,
            EngineConfig {
                auto_start: true,
                command_policy: CommandPolicy::RejectDuplicate,
                ..Default::default()
            },
        )
        .unwrap();
        engine.join_player("p1").unwrap();
        for _ in 0..5 {
            engine
                .submit_command("p1".into(), json!({ "ax": 50.0, "ay": -25.0 }))
                .unwrap();
            engine.step_once().unwrap();
        }
        engine.snapshot()
    };

    let s1 = run_once("det-magic-42");
    let s2 = run_once("det-magic-42");
    let s3 = run_once("det-magic-99");

    assert_eq!(s1.world_state, s2.world_state);
    assert_ne!(s1.world_state, s3.world_state);
}
