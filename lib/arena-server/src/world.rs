//! Абстрактный контракт мира (`WorldModule`) и его object-safe обёртка (`DynWorld`).
//!
//! Любая игра (DatsMagic, DatsEscape, DatsSnake и др.) реализует типизированный
//! трейт [`WorldModule`], не зная про HTTP, WebSocket, таймеры или Docker.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use thiserror::Error;

/// Идентификатор игрока / команды.
pub type PlayerId = String;

/// Ошибки уровня мира и контракта команд/конфигурации.
#[derive(Debug, Error)]
pub enum WorldError {
    #[error("некорректная конфигурация мира: {0}")]
    InvalidConfig(String),

    #[error("некорректная команда игрока: {0}")]
    InvalidCommand(String),

    #[error("игрок не найден: {0}")]
    PlayerNotFound(String),

    #[error("ошибка сериализации JSON: {0}")]
    Serialization(#[from] serde_json::Error),

    #[error("внутренняя ошибка мира: {0}")]
    Internal(String),
}

/// Типизированный контракт механик мира.
///
/// Принцип работы: дельта/команда на вход -> полное состояние мира на выход.
pub trait WorldModule: Send + Sync {
    /// Параметры мира, загружаемые при инициализации.
    type Config: DeserializeOwned + Default + Send + Sync;
    /// Команда игрока за один тик/ход.
    type Command: DeserializeOwned + Serialize + Send + Sync;
    /// Полный снимок состояния мира для клиентов и визуализатора.
    type StateSnapshot: Serialize + Clone + Send + Sync;
    /// Итоговая сводка завершённого раунда.
    type RoundSummary: Serialize + Clone + Send + Sync;

    /// Уникальный строковый идентификатор игры (например, `"datsescape"`).
    fn game_id(&self) -> &'static str;

    /// Детерминированная инициализация мира по конфигу и `seed`.
    fn init(&mut self, config: Self::Config, seed: &str) -> Result<(), WorldError>;

    /// Регистрация игрока при входе в лобби/мир.
    fn on_player_join(&mut self, player_id: &str) -> Result<(), WorldError>;

    /// Обработка выхода игрока.
    fn on_player_leave(&mut self, player_id: &str) -> Result<(), WorldError>;

    /// Продвижение мира на один шаг/тик с пакетом команд игроков.
    fn step(
        &mut self,
        tick: u64,
        commands: &HashMap<PlayerId, Self::Command>,
        dt: f64,
    ) -> Result<(), WorldError>;

    /// Формирование полного снимка состояния (для конкретного игрока или observer'а).
    fn snapshot(&self, viewer: Option<&str>) -> Self::StateSnapshot;

    /// Compact opaque checkpoint for deterministic replay journals.
    /// Worlds may override this to avoid building a client/observer snapshot.
    fn checkpoint_json(&self) -> Result<Value, WorldError> {
        Ok(serde_json::to_value(self.snapshot(None))?)
    }

    /// Возвращает `true`, если мир сам завершил раунд по внутренним правилам.
    fn is_round_finished(&self) -> bool;

    /// Итоговые метрики раунда.
    fn summary(&self) -> Self::RoundSummary;

    /// Validate before queueing, while holding the same world lock as a step.
    fn validate_command(
        &self,
        _player_id: &str,
        _command: &Self::Command,
    ) -> Result<(), WorldError> {
        Ok(())
    }

    /// Optional recommended (tick count, round duration in milliseconds).
    fn round_clock(&self) -> Option<(u64, u64)> {
        None
    }

    fn player_logs(&self, _player_id: &str) -> Value {
        serde_json::json!([])
    }

    /// Опциональное восстановление состояния мира из JSON-снимка (для `restore`/`rollback`).
    fn restore_snapshot_json(&mut self, _snapshot: Value) -> Result<(), WorldError> {
        Err(WorldError::Internal(
            "restore_from_snapshot не поддерживается этим миром".to_string(),
        ))
    }
}

/// Object-safe интерфейс мира для ядра сервера и сетевого слоя.
pub trait DynWorld: Send + Sync {
    fn game_id(&self) -> &'static str;

    fn init_json(&mut self, config: Option<Value>, seed: &str) -> Result<(), WorldError>;

    fn on_player_join(&mut self, player_id: &str) -> Result<(), WorldError>;

    fn on_player_leave(&mut self, player_id: &str) -> Result<(), WorldError>;

    fn step_json(
        &mut self,
        tick: u64,
        commands: &HashMap<PlayerId, Value>,
        dt: f64,
    ) -> Result<(), WorldError>;

    fn snapshot_json(&self, viewer: Option<&str>) -> Result<Value, WorldError>;

    fn checkpoint_json(&self) -> Result<Value, WorldError>;

    fn is_round_finished(&self) -> bool;

    fn summary_json(&self) -> Result<Value, WorldError>;

    fn validate_command_json(&self, player_id: &str, command: &Value) -> Result<(), WorldError>;
    fn round_clock(&self) -> Option<(u64, u64)>;
    fn player_logs(&self, player_id: &str) -> Value;

    fn restore_snapshot_json(&mut self, snapshot: Value) -> Result<(), WorldError>;
}

impl<T: WorldModule> DynWorld for T {
    fn validate_command_json(&self, player_id: &str, command: &Value) -> Result<(), WorldError> {
        let typed = serde_json::from_value::<T::Command>(command.clone())
            .map_err(|e| WorldError::InvalidCommand(e.to_string()))?;
        WorldModule::validate_command(self, player_id, &typed)
    }

    fn round_clock(&self) -> Option<(u64, u64)> {
        WorldModule::round_clock(self)
    }
    fn player_logs(&self, player_id: &str) -> Value {
        WorldModule::player_logs(self, player_id)
    }
    fn game_id(&self) -> &'static str {
        WorldModule::game_id(self)
    }

    fn init_json(&mut self, config: Option<Value>, seed: &str) -> Result<(), WorldError> {
        let typed_config = match config {
            Some(value) => serde_json::from_value::<T::Config>(value)
                .map_err(|err| WorldError::InvalidConfig(err.to_string()))?,
            None => T::Config::default(),
        };
        self.init(typed_config, seed)
    }

    fn on_player_join(&mut self, player_id: &str) -> Result<(), WorldError> {
        WorldModule::on_player_join(self, player_id)
    }

    fn on_player_leave(&mut self, player_id: &str) -> Result<(), WorldError> {
        WorldModule::on_player_leave(self, player_id)
    }

    fn step_json(
        &mut self,
        tick: u64,
        commands: &HashMap<PlayerId, Value>,
        dt: f64,
    ) -> Result<(), WorldError> {
        let mut typed = HashMap::with_capacity(commands.len());
        for (player_id, raw_cmd) in commands {
            let cmd = serde_json::from_value::<T::Command>(raw_cmd.clone())
                .map_err(|err| WorldError::InvalidCommand(format!("{player_id}: {err}")))?;
            typed.insert(player_id.clone(), cmd);
        }
        self.step(tick, &typed, dt)
    }

    fn snapshot_json(&self, viewer: Option<&str>) -> Result<Value, WorldError> {
        Ok(serde_json::to_value(self.snapshot(viewer))?)
    }

    fn checkpoint_json(&self) -> Result<Value, WorldError> {
        WorldModule::checkpoint_json(self)
    }

    fn is_round_finished(&self) -> bool {
        WorldModule::is_round_finished(self)
    }

    fn summary_json(&self) -> Result<Value, WorldError> {
        Ok(serde_json::to_value(self.summary())?)
    }

    fn restore_snapshot_json(&mut self, snapshot: Value) -> Result<(), WorldError> {
        WorldModule::restore_snapshot_json(self, snapshot)
    }
}

/// Минимальный встроенный мир-заглушка (`echo`) для smoke-проверок каркаса сервера.
#[derive(Debug, Default)]
pub struct EchoWorld {
    seed: String,
    tick: u64,
    max_ticks: Option<u64>,
    players: HashMap<PlayerId, Option<Value>>,
}

#[derive(Debug, Default, Deserialize)]
pub struct EchoConfig {
    pub max_ticks: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EchoSnapshot {
    pub game: &'static str,
    pub seed: String,
    pub tick: u64,
    pub players: HashMap<PlayerId, Option<Value>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct EchoSummary {
    pub game: &'static str,
    pub seed: String,
    pub final_tick: u64,
    pub player_count: usize,
}

impl WorldModule for EchoWorld {
    type Config = EchoConfig;
    type Command = Value;
    type StateSnapshot = EchoSnapshot;
    type RoundSummary = EchoSummary;

    fn game_id(&self) -> &'static str {
        "echo"
    }

    fn init(&mut self, config: Self::Config, seed: &str) -> Result<(), WorldError> {
        self.seed = seed.to_string();
        self.tick = 0;
        self.max_ticks = config.max_ticks;
        self.players.clear();
        Ok(())
    }

    fn on_player_join(&mut self, player_id: &str) -> Result<(), WorldError> {
        self.players.entry(player_id.to_string()).or_insert(None);
        Ok(())
    }

    fn on_player_leave(&mut self, player_id: &str) -> Result<(), WorldError> {
        self.players.remove(player_id);
        Ok(())
    }

    fn step(
        &mut self,
        tick: u64,
        commands: &HashMap<PlayerId, Self::Command>,
        _dt: f64,
    ) -> Result<(), WorldError> {
        self.tick = tick;
        for (player_id, cmd) in commands {
            self.players.insert(player_id.clone(), Some(cmd.clone()));
        }
        Ok(())
    }

    fn snapshot(&self, _viewer: Option<&str>) -> Self::StateSnapshot {
        EchoSnapshot {
            game: WorldModule::game_id(self),
            seed: self.seed.clone(),
            tick: self.tick,
            players: self.players.clone(),
        }
    }

    fn is_round_finished(&self) -> bool {
        self.max_ticks.is_some_and(|limit| self.tick >= limit)
    }

    fn summary(&self) -> Self::RoundSummary {
        EchoSummary {
            game: WorldModule::game_id(self),
            seed: self.seed.clone(),
            final_tick: self.tick,
            player_count: self.players.len(),
        }
    }
}
