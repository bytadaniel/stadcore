use arena_server::api::{create_api_router, ApiConfig};
use arena_server::cli::{CliError, ServerCliConfig};
use arena_server::engine::{CommandPolicy, EngineConfig, GameEngine};
use arena_server::registry::WorldRegistry;
use serde_json::Value;
use std::path::Path;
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

    let engine = GameEngine::new(
        world,
        cli.seed.clone(),
        config_json,
        EngineConfig {
            tick_ms: cli.tick_ms,
            round_seconds: cli.round_seconds,
            auto_start: cli.auto_start,
            command_policy: CommandPolicy::RejectDuplicate,
        },
    )?;

    let loop_handle = engine.spawn_loop();
    let router = create_api_router(engine.clone(), ApiConfig::default());
    let listener = TcpListener::bind(cli.bind).await?;

    info!(
        game = %engine.snapshot().game,
        phase = ?engine.phase(),
        seed = %cli.seed,
        tick_ms = cli.tick_ms,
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
