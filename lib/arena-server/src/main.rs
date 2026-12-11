use arena_server::api::{create_api_router, ApiConfig};
use arena_server::cli::{CliError, ServerCliConfig};
use arena_server::engine::{CommandPolicy, EngineConfig, GameEngine};
use arena_server::recorder::{SampleReader, SampleRecorder};
use arena_server::registry::WorldRegistry;
use arena_server::world::EchoWorld;
use serde_json::Value;
use std::path::Path;
use std::time::Duration;
use tokio::net::TcpListener;
use tracing::{error, info, Level};
use tracing_subscriber::FmtSubscriber;

fn load_world_config(path: &Path) -> Result<Value, String> {
    let raw = std::fs::read_to_string(path)
        .map_err(|err| format!("не удалось прочитать конфиг {}: {err}", path.display()))?;
    serde_json::from_str::<Value>(&raw)
        .map_err(|err| format!("некорректный JSON в {}: {err}", path.display()))
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = match ServerCliConfig::from_args_and_env(std::env::args(), |k| std::env::var(k).ok())
    {
        Ok(cfg) => cfg,
        Err(CliError::HelpRequested(text)) => {
            println!("{text}");
            return Ok(());
        }
        Err(err) => {
            eprintln!("Ошибка параметров запуска: {err}");
            std::process::exit(2);
        }
    };

    let registry = WorldRegistry::with_builtin_worlds();
    if cli.list_games {
        for id in registry.list_ids() {
            println!("{id}");
        }
        return Ok(());
    }

    let subscriber = FmtSubscriber::builder()
        .with_max_level(Level::INFO)
        .finish();
    let _ = tracing::subscriber::set_global_default(subscriber);

    if let Some(replay_path) = cli.replay.as_deref() {
        return run_replay_server(&cli, &registry, replay_path).await;
    }

    let config_json = match cli.world_config.as_deref() {
        Some(path) => Some(load_world_config(path)?),
        None => None,
    };

    let mut world = match registry.create(&cli.game) {
        Ok(world) => world,
        Err(err) => {
            error!("{err}");
            std::process::exit(2);
        }
    };

    world.init_json(config_json.clone(), &cli.seed)?;
    let world_clock = world.round_clock();
    let explicit_tick = std::env::var("ARENA_TICK_MS").is_ok_and(|s| !s.trim().is_empty())
        || std::env::args().any(|arg| arg == "--tick-ms");

    let engine = GameEngine::new(
        world,
        cli.seed.clone(),
        config_json.clone(),
        EngineConfig {
            tick_ms: cli.tick_ms,
            round_seconds: cli.round_seconds,
            auto_start: cli.auto_start,
            command_policy: CommandPolicy::RejectDuplicate,
        },
    )?;
    if let Some((ticks, duration_ms)) = world_clock {
        engine.configure_round_clock(
            ticks,
            if explicit_tick {
                ticks * cli.tick_ms
            } else {
                cli.round_seconds.map(|s| s * 1000).unwrap_or(duration_ms)
            },
        );
    }

    if let Some(samples_dir) = cli.record_samples.as_deref() {
        let recorder = SampleRecorder::start(
            samples_dir,
            &engine.snapshot().game,
            &cli.seed,
            (engine.tick_seconds() * 1000.0).round() as u64,
            config_json,
        )?;
        engine.set_recorder(Some(recorder));
    }

    let loop_handle = engine.spawn_loop();
    let router = create_api_router(engine.clone(), ApiConfig::default());
    let listener = TcpListener::bind(cli.bind).await?;

    info!(
        game = %engine.snapshot().game,
        phase = ?engine.phase(),
        seed = %cli.seed,
        tick_seconds = engine.tick_seconds(),
        round_seconds = ?cli.round_seconds,
        auto_start = cli.auto_start,
        bind = %cli.bind,
        "arena-server HTTP/WS API запущен"
    );

    axum::serve(listener, router)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;

    info!("Получен сигнал завершения, остановка arena-server");
    loop_handle.abort();
    Ok(())
}

async fn run_replay_server(
    cli: &ServerCliConfig,
    registry: &WorldRegistry,
    replay_path: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let reader = SampleReader::from_file(replay_path)?;
    let meta = reader.meta().clone();
    let dummy_world = registry
        .create(&meta.game)
        .unwrap_or_else(|_| Box::new(EchoWorld::default()));

    let engine = GameEngine::new(
        dummy_world,
        meta.seed.clone(),
        meta.config.clone(),
        EngineConfig {
            tick_ms: cli.tick_ms,
            round_seconds: None,
            auto_start: false,
            command_policy: CommandPolicy::RejectDuplicate,
        },
    )?;

    let ticks = reader.ticks().to_vec();
    if let Some(first) = ticks.first() {
        engine.publish_replay_snapshot(first.snapshot.clone());
    }

    let replay_engine = engine.clone();
    let step_ms = cli.tick_ms.max(10);
    let replay_handle = tokio::spawn(async move {
        if ticks.is_empty() {
            return;
        }
        let mut interval = tokio::time::interval(Duration::from_millis(step_ms));
        interval.tick().await;
        let mut idx = 0usize;
        loop {
            interval.tick().await;
            idx = (idx + 1) % ticks.len();
            replay_engine.publish_replay_snapshot(ticks[idx].snapshot.clone());
        }
    });

    let router = create_api_router(engine, ApiConfig::default());
    let listener = TcpListener::bind(cli.bind).await?;

    info!(
        replay = %replay_path.display(),
        game = %meta.game,
        seed = %meta.seed,
        ticks = reader.ticks().len(),
        bind = %cli.bind,
        "Режим воспроизведения сэмпла (--replay) запущен"
    );

    axum::serve(listener, router)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;

    replay_handle.abort();
    Ok(())
}
