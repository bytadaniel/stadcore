//! CLI и env-конфигурация запуска `arena-server`.

use std::net::SocketAddr;
use std::path::PathBuf;
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerCliConfig {
    pub game: String,
    pub seed: String,
    pub world_config: Option<PathBuf>,
    pub tick_ms: u64,
    pub round_seconds: Option<u64>,
    pub auto_start: bool,
    pub bind: SocketAddr,
    pub record_samples: Option<PathBuf>,
    pub replay: Option<PathBuf>,
    pub list_games: bool,
}

#[derive(Debug, Error)]
pub enum CliError {
    #[error("{0}")]
    HelpRequested(String),

    #[error("некорректный аргумент CLI ({0})")]
    InvalidArgument(String),
}

impl Default for ServerCliConfig {
    fn default() -> Self {
        Self {
            game: "echo".to_string(),
            seed: "default-seed".to_string(),
            world_config: None,
            tick_ms: 200,
            round_seconds: None,
            auto_start: false,
            bind: "0.0.0.0:8080".parse().expect("valid default socket addr"),
            record_samples: None,
            replay: None,
            list_games: false,
        }
    }
}

impl ServerCliConfig {
    /// Загружает конфигурацию из аргументов командной строки с fallback на env `ARENA_*`.
    pub fn from_args_and_env<I, F>(args: I, get_env: F) -> Result<Self, CliError>
    where
        I: IntoIterator<Item = String>,
        F: Fn(&str) -> Option<String>,
    {
        let mut cfg = Self::default();
        if let Some(v) = non_empty_env(&get_env, "ARENA_GAME") {
            cfg.game = v;
        }
        if let Some(v) = non_empty_env(&get_env, "ARENA_SEED") {
            cfg.seed = v;
        }
        if let Some(v) = non_empty_env(&get_env, "ARENA_WORLD_CONFIG") {
            cfg.world_config = Some(PathBuf::from(v));
        }
        if let Some(v) = non_empty_env(&get_env, "ARENA_TICK_MS") {
            cfg.tick_ms = parse_positive_u64("ARENA_TICK_MS", &v)?;
        }
        if let Some(v) = non_empty_env(&get_env, "ARENA_ROUND_MINUTES") {
            let mins = parse_positive_u64("ARENA_ROUND_MINUTES", &v)?;
            cfg.round_seconds = Some(mins.saturating_mul(60));
        }
        if let Some(v) = non_empty_env(&get_env, "ARENA_ROUND_SECONDS") {
            cfg.round_seconds = Some(parse_positive_u64("ARENA_ROUND_SECONDS", &v)?);
        }
        if let Some(v) = non_empty_env(&get_env, "ARENA_AUTO_START") {
            cfg.auto_start = parse_bool("ARENA_AUTO_START", &v)?;
        }
        if let Some(v) = non_empty_env(&get_env, "ARENA_BIND") {
            cfg.bind = v
                .parse()
                .map_err(|_| CliError::InvalidArgument(format!("ARENA_BIND={v}")))?;
        }
        if let Some(v) = non_empty_env(&get_env, "ARENA_RECORD_SAMPLES") {
            cfg.record_samples = Some(PathBuf::from(v));
        }
        if let Some(v) = non_empty_env(&get_env, "ARENA_REPLAY") {
            cfg.replay = Some(PathBuf::from(v));
        }

        let mut iter = args.into_iter();
        let _bin = iter.next();
        while let Some(arg) = iter.next() {
            match arg.as_str() {
                "-h" | "--help" => return Err(CliError::HelpRequested(usage_text())),
                "--list-games" => cfg.list_games = true,
                "--auto-start" => cfg.auto_start = true,
                "--game" => {
                    cfg.game = next_value(&mut iter, "--game")?;
                }
                "--seed" => {
                    cfg.seed = next_value(&mut iter, "--seed")?;
                }
                "--world-config" => {
                    cfg.world_config =
                        Some(PathBuf::from(next_value(&mut iter, "--world-config")?));
                }
                "--tick-ms" => {
                    let raw = next_value(&mut iter, "--tick-ms")?;
                    cfg.tick_ms = parse_positive_u64("--tick-ms", &raw)?;
                }
                "--round-seconds" => {
                    let raw = next_value(&mut iter, "--round-seconds")?;
                    cfg.round_seconds = Some(parse_positive_u64("--round-seconds", &raw)?);
                }
                "--round-minutes" => {
                    let raw = next_value(&mut iter, "--round-minutes")?;
                    let mins = parse_positive_u64("--round-minutes", &raw)?;
                    cfg.round_seconds = Some(mins.saturating_mul(60));
                }
                "--bind" => {
                    let raw = next_value(&mut iter, "--bind")?;
                    cfg.bind = raw
                        .parse()
                        .map_err(|_| CliError::InvalidArgument(format!("--bind {raw}")))?;
                }
                "--record-samples" => {
                    cfg.record_samples =
                        Some(PathBuf::from(next_value(&mut iter, "--record-samples")?));
                }
                "--replay" => {
                    cfg.replay = Some(PathBuf::from(next_value(&mut iter, "--replay")?));
                }
                other => {
                    return Err(CliError::InvalidArgument(format!(
                        "неизвестный флаг {other}"
                    )));
                }
            }
        }

        if cfg.game.trim().is_empty() {
            return Err(CliError::InvalidArgument(
                "--game не может быть пустым".to_string(),
            ));
        }

        Ok(cfg)
    }
}

fn non_empty_env<F: Fn(&str) -> Option<String>>(get_env: &F, key: &str) -> Option<String> {
    get_env(key).and_then(|v| {
        let trimmed = v.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    })
}

fn next_value(iter: &mut impl Iterator<Item = String>, flag: &str) -> Result<String, CliError> {
    iter.next()
        .ok_or_else(|| CliError::InvalidArgument(format!("для {flag} требуется значение")))
}

fn parse_positive_u64(name: &str, raw: &str) -> Result<u64, CliError> {
    let val: u64 = raw
        .parse()
        .map_err(|_| CliError::InvalidArgument(format!("{name}={raw}")))?;
    if val == 0 {
        return Err(CliError::InvalidArgument(format!(
            "{name} должен быть больше 0"
        )));
    }
    Ok(val)
}

fn parse_bool(name: &str, raw: &str) -> Result<bool, CliError> {
    match raw.to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Ok(true),
        "0" | "false" | "no" | "off" => Ok(false),
        _ => Err(CliError::InvalidArgument(format!("{name}={raw}"))),
    }
}

pub fn usage_text() -> String {
    "\
arena-server — абстрактный сервер арены DatsEscape

Использование:
  arena-server [OPTIONS]

Опции:
  --game <id>              Идентификатор мира (env: ARENA_GAME, по умолчанию: echo)
  --seed <value>           Зерно генерации мира (env: ARENA_SEED, по умолчанию: default-seed)
  --world-config <path>    Путь к JSON-конфигу мира (env: ARENA_WORLD_CONFIG)
  --tick-ms <ms>           Длительность тика в мс (env: ARENA_TICK_MS, по умолчанию: 200)
  --round-seconds <sec>    Длительность раунда в сек (env: ARENA_ROUND_SECONDS)
  --round-minutes <min>    Длительность раунда в мин (env: ARENA_ROUND_MINUTES)
  --auto-start             Запустить раунд сразу без ожидания в лобби (env: ARENA_AUTO_START)
  --bind <addr:port>       Адрес прослушивания HTTP/WS (env: ARENA_BIND, по умолчанию: 0.0.0.0:8080)
  --record-samples <dir>   Каталог записи сэмплов JSONL (env: ARENA_RECORD_SAMPLES)
  --replay <file.jsonl>    Воспроизвести сэмпл в /stream/visualizer (env: ARENA_REPLAY)
  --list-games             Вывести список зарегистрированных миров и выйти
  -h, --help               Показать справку"
        .to_string()
}
