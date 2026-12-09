//! Буфер команд игроков на один игровой тик.

use crate::world::PlayerId;
use serde_json::Value;
use std::collections::HashMap;
use thiserror::Error;

/// Политика обработки повторной команды от одного игрока в рамках одного тика.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CommandPolicy {
    /// Отклонять повторную команду в том же тике с ошибкой `AlreadySubmitted`.
    #[default]
    RejectDuplicate,
    /// Перезаписывать предыдущую команду в текущем тике последней присланной.
    OverwriteLast,
}

/// Ошибки регистрации команды в буфере тика.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum CommandError {
    #[error("команда от игрока {0} уже зарегистрирована в текущем тике")]
    AlreadySubmitted(PlayerId),

    #[error("арена не в активной фазе раунда (Running)")]
    RoundNotRunning,

    #[error("некорректная команда: {0}")]
    InvalidCommand(String),
}

/// Потокобезопасный (под внешним Mutex) буфер команд текущего тика.
#[derive(Debug, Default)]
pub struct InputCommandBuffer {
    policy: CommandPolicy,
    pending: HashMap<PlayerId, Value>,
}

impl InputCommandBuffer {
    pub fn new(policy: CommandPolicy) -> Self {
        Self {
            policy,
            pending: HashMap::new(),
        }
    }

    /// Регистрирует команду игрока для следующего шага симуляции.
    pub fn register(&mut self, player_id: PlayerId, command: Value) -> Result<(), CommandError> {
        if command.is_null() {
            return Err(CommandError::InvalidCommand(
                "команда не может быть null".to_string(),
            ));
        }
        if self.policy == CommandPolicy::RejectDuplicate && self.pending.contains_key(&player_id) {
            return Err(CommandError::AlreadySubmitted(player_id));
        }
        self.pending.insert(player_id, command);
        Ok(())
    }

    /// Атомарно забирает все накопленные команды и очищает буфер для следующего тика.
    pub fn drain(&mut self) -> HashMap<PlayerId, Value> {
        std::mem::take(&mut self.pending)
    }

    /// Очищает буфер без применения (например, при сбросе раунда).
    pub fn clear(&mut self) {
        self.pending.clear();
    }

    /// Количество команд, ожидающих применения в текущем тике.
    pub fn len(&self) -> usize {
        self.pending.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }
}
