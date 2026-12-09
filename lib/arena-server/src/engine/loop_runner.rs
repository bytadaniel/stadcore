//! Главный игровой цикл арены и конечный автомат `Lobby -> Running -> Finished`.

use super::command_buffer::{CommandError, CommandPolicy, InputCommandBuffer};
use super::state::{ArenaPhase, ArenaSnapshotEnvelope};
use crate::recorder::SampleRecorder;
use crate::world::{DynWorld, PlayerId, WorldError};
use parking_lot::{Mutex, RwLock};
use serde_json::Value;
use std::sync::Arc;
use std::time::{Duration, Instant};
use thiserror::Error;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::MissedTickBehavior;
use tracing::{debug, info, warn};

/// Конфигурация тактового генератора и правил жизненного цикла арены.
#[derive(Debug, Clone)]
pub struct EngineConfig {
    pub tick_ms: u64,
    pub round_seconds: Option<u64>,
    pub auto_start: bool,
    pub command_policy: CommandPolicy,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            tick_ms: 200,
            round_seconds: None,
            auto_start: false,
            command_policy: CommandPolicy::RejectDuplicate,
        }
    }
}

/// Ошибки управления жизненным циклом арены.
#[derive(Debug, Error)]
pub enum EngineError {
    #[error("недопустимый переход фазы из {from:?} в {to:?}")]
    InvalidPhaseTransition { from: ArenaPhase, to: ArenaPhase },

    #[error("ошибка мира: {0}")]
    World(#[from] WorldError),
}

struct EngineInner {
    world: Mutex<Box<dyn DynWorld>>,
    world_config: RwLock<Option<Value>>,
    seed: RwLock<String>,
    config: EngineConfig,
    buffer: Mutex<InputCommandBuffer>,
    state: RwLock<ArenaSnapshotEnvelope>,
    recorder: RwLock<Option<SampleRecorder>>,
    notify_tx: watch::Sender<u64>,
}

/// Потокобезопасное ядро арены, управляющее фазами раунда, буфером команд и тиками.
#[derive(Clone)]
pub struct GameEngine {
    inner: Arc<EngineInner>,
}

impl GameEngine {
    /// Создаёт `GameEngine` для уже проинициализированного мира.
    pub fn new(
        world: Box<dyn DynWorld>,
        seed: impl Into<String>,
        world_config: Option<Value>,
        config: EngineConfig,
    ) -> Result<Self, EngineError> {
        let seed = seed.into();
        let initial_phase = if config.auto_start {
            ArenaPhase::Running
        } else {
            ArenaPhase::Lobby
        };
        let world_state = world.snapshot_json(None)?;
        let game = world.game_id().to_string();

        let envelope = ArenaSnapshotEnvelope {
            phase: initial_phase,
            game,
            seed: seed.clone(),
            tick: 0,
            round_elapsed_ms: 0,
            world_state,
            summary: None,
        };

        let (notify_tx, _rx) = watch::channel(0_u64);
        let buffer = InputCommandBuffer::new(config.command_policy);

        Ok(Self {
            inner: Arc::new(EngineInner {
                world: Mutex::new(world),
                world_config: RwLock::new(world_config),
                seed: RwLock::new(seed),
                config,
                buffer: Mutex::new(buffer),
                state: RwLock::new(envelope),
                recorder: RwLock::new(None),
                notify_tx,
            }),
        })
    }

    /// Подключает или отключает асинхронный писатель сэмплов.
    pub fn set_recorder(&self, recorder: Option<SampleRecorder>) {
        *self.inner.recorder.write() = recorder;
    }

    /// Публикует готовый снимок (используется в режиме `--replay`).
    pub fn publish_replay_snapshot(&self, envelope: ArenaSnapshotEnvelope) {
        let tick = envelope.tick;
        *self.inner.state.write() = envelope;
        let _ = self.inner.notify_tx.send(tick);
    }

    /// Возвращает текущую фазу арены.
    pub fn phase(&self) -> ArenaPhase {
        self.inner.state.read().phase
    }

    /// Возвращает конфигурацию движка.
    pub fn config(&self) -> &EngineConfig {
        &self.inner.config
    }

    /// Возвращает последний опубликованный снимок арены.
    pub fn snapshot(&self) -> ArenaSnapshotEnvelope {
        self.inner.state.read().clone()
    }

    /// Возвращает подписку на уведомления об обновлении тика/фазы.
    pub fn subscribe(&self) -> watch::Receiver<u64> {
        self.inner.notify_tx.subscribe()
    }

    /// Регистрирует игрока в мире и обновляет снимок состояния.
    pub fn join_player(&self, player_id: &str) -> Result<(), EngineError> {
        let world_state = {
            let mut world = self.inner.world.lock();
            world.on_player_join(player_id)?;
            world.snapshot_json(None)?
        };
        let mut state = self.inner.state.write();
        state.world_state = world_state;
        let version = state.tick;
        drop(state);
        let _ = self.inner.notify_tx.send(version);
        Ok(())
    }

    /// Удаляет игрока из мира и обновляет снимок состояния.
    pub fn leave_player(&self, player_id: &str) -> Result<(), EngineError> {
        let world_state = {
            let mut world = self.inner.world.lock();
            world.on_player_leave(player_id)?;
            world.snapshot_json(None)?
        };
        let mut state = self.inner.state.write();
        state.world_state = world_state;
        let version = state.tick;
        drop(state);
        let _ = self.inner.notify_tx.send(version);
        Ok(())
    }

    /// Регистрирует команду игрока в буфер текущего тика (только в фазе `Running`).
    pub fn submit_command(&self, player_id: PlayerId, command: Value) -> Result<(), CommandError> {
        if self.phase() != ArenaPhase::Running {
            return Err(CommandError::RoundNotRunning);
        }
        self.inner.buffer.lock().register(player_id, command)
    }

    /// Переводит арену из `Lobby` в `Running`.
    pub fn start_round(&self) -> Result<(), EngineError> {
        let mut state = self.inner.state.write();
        if state.phase != ArenaPhase::Lobby {
            return Err(EngineError::InvalidPhaseTransition {
                from: state.phase,
                to: ArenaPhase::Running,
            });
        }
        state.phase = ArenaPhase::Running;
        let version = state.tick;
        drop(state);
        let _ = self.inner.notify_tx.send(version);
        info!("Раунд переведён в фазу Running");
        Ok(())
    }

    /// Принудительно завершает раунд (`Running -> Finished`) и фиксирует `summary`.
    pub fn stop_round(&self) -> Result<(), EngineError> {
        let current = self.phase();
        if current != ArenaPhase::Running {
            return Err(EngineError::InvalidPhaseTransition {
                from: current,
                to: ArenaPhase::Finished,
            });
        }

        let (world_state, summary) = {
            let world = self.inner.world.lock();
            (world.snapshot_json(None)?, world.summary_json()?)
        };

        let mut state = self.inner.state.write();
        state.phase = ArenaPhase::Finished;
        state.world_state = world_state;
        state.summary = Some(summary.clone());
        let version = state.tick;
        drop(state);
        if let Some(rec) = self.inner.recorder.read().as_ref() {
            rec.record_summary(version, summary);
        }
        let _ = self.inner.notify_tx.send(version);
        info!(tick = version, "Раунд завершён (Finished)");
        Ok(())
    }

    /// Сбрасывает раунд в `Lobby` (или `Running` при `auto_start`), опционально меняя `seed` и конфиг.
    pub fn reset_round(
        &self,
        new_seed: Option<String>,
        new_config: Option<Value>,
    ) -> Result<(), EngineError> {
        if let Some(seed) = new_seed {
            *self.inner.seed.write() = seed;
        }
        if new_config.is_some() {
            *self.inner.world_config.write() = new_config;
        }

        let seed = self.inner.seed.read().clone();
        let config_json = self.inner.world_config.read().clone();

        self.inner.buffer.lock().clear();

        let world_state = {
            let mut world = self.inner.world.lock();
            world.init_json(config_json, &seed)?;
            world.snapshot_json(None)?
        };

        let next_phase = if self.inner.config.auto_start {
            ArenaPhase::Running
        } else {
            ArenaPhase::Lobby
        };

        let mut state = self.inner.state.write();
        state.phase = next_phase;
        state.seed = seed;
        state.tick = 0;
        state.round_elapsed_ms = 0;
        state.world_state = world_state;
        state.summary = None;
        drop(state);

        let _ = self.inner.notify_tx.send(0);
        info!(phase = ?next_phase, "Раунд сброшен");
        Ok(())
    }

    /// Выполняет ровно один детерминированный шаг симуляции.
    ///
    /// Используется как тактовым генератором, так и в быстрых unit/integration-тестах.
    pub fn step_once(&self) -> Result<ArenaSnapshotEnvelope, EngineError> {
        if self.phase() != ArenaPhase::Running {
            return Ok(self.snapshot());
        }

        let next_tick = self.inner.state.read().tick + 1;
        let dt = self.inner.config.tick_ms as f64 / 1000.0;
        let commands = self.inner.buffer.lock().drain();
        let recorder_guard = self.inner.recorder.read().clone();
        let recorded_commands = if recorder_guard.is_some() {
            Some(commands.clone())
        } else {
            None
        };

        let (world_state, world_finished, summary) = {
            let mut world = self.inner.world.lock();
            world.step_json(next_tick, &commands, dt)?;
            let world_finished = world.is_round_finished();
            let snapshot = world.snapshot_json(None)?;
            let summary = if world_finished {
                Some(world.summary_json()?)
            } else {
                None
            };
            (snapshot, world_finished, summary)
        };

        let elapsed_ms = next_tick.saturating_mul(self.inner.config.tick_ms);
        let time_finished = self
            .inner
            .config
            .round_seconds
            .is_some_and(|secs| elapsed_ms >= secs.saturating_mul(1000));

        let mut final_summary = summary;
        let finished = world_finished || time_finished;
        if finished && final_summary.is_none() {
            final_summary = Some(self.inner.world.lock().summary_json()?);
        }

        let mut state = self.inner.state.write();
        state.tick = next_tick;
        state.round_elapsed_ms = elapsed_ms;
        state.world_state = world_state;
        if finished {
            state.phase = ArenaPhase::Finished;
            state.summary = final_summary.clone();
        }
        let envelope = state.clone();
        drop(state);

        if let Some(rec) = recorder_guard {
            rec.record_tick(
                next_tick,
                recorded_commands.unwrap_or_default(),
                envelope.clone(),
            );
            if let (true, Some(summary)) = (finished, final_summary) {
                rec.record_summary(next_tick, summary);
            }
        }

        let _ = self.inner.notify_tx.send(next_tick);
        debug!(tick = next_tick, finished, "Шаг симуляции выполнен");
        Ok(envelope)
    }

    /// Запускает фоновую задачу тактового генератора тиков.
    pub fn spawn_loop(&self) -> JoinHandle<()> {
        let engine = self.clone();
        let tick_duration = Duration::from_millis(engine.inner.config.tick_ms);

        tokio::spawn(async move {
            let mut interval = tokio::time::interval(tick_duration);
            interval.set_missed_tick_behavior(MissedTickBehavior::Skip);
            // Первый тик interval.tick() срабатывает мгновенно — пропускаем его,
            // чтобы первый шаг симуляции произошёл через `tick_ms`.
            interval.tick().await;

            loop {
                interval.tick().await;
                if engine.phase() != ArenaPhase::Running {
                    continue;
                }

                let started = Instant::now();
                if let Err(err) = engine.step_once() {
                    warn!(error = %err, "Ошибка выполнения шага симуляции");
                }
                let took = started.elapsed();
                if took > tick_duration {
                    warn!(
                        tick_ms = engine.inner.config.tick_ms,
                        took_ms = took.as_millis() as u64,
                        "Tick overrun: шаг симуляции превысил длительность тика"
                    );
                }
            }
        })
    }
}
