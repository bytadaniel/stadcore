//! Главный игровой цикл арены и конечный автомат `Lobby -> Running -> Finished`.

use super::command_buffer::{CommandError, CommandPolicy, InputCommandBuffer};
use super::state::{ArenaPhase, ArenaSnapshotEnvelope};
use crate::recorder::SampleRecorder;
use crate::world::{DynWorld, PlayerId, WorldError};
use parking_lot::{Mutex, RwLock};
use serde_json::Value;
use std::collections::VecDeque;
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

    #[error("чекпоинт для тика {0} не найден")]
    CheckpointNotFound(u64),

    #[error("ошибка мира: {0}")]
    World(#[from] WorldError),
}

const MAX_CHECKPOINTS: usize = 2000;

struct EngineInner {
    world: Mutex<Box<dyn DynWorld>>,
    world_config: RwLock<Option<Value>>,
    seed: RwLock<String>,
    config: EngineConfig,
    buffer: Mutex<InputCommandBuffer>,
    state: RwLock<ArenaSnapshotEnvelope>,
    checkpoints: Mutex<VecDeque<(u64, Value)>>,
    recorder: RwLock<Option<SampleRecorder>>,
    notify_tx: watch::Sender<u64>,
    last_step_at: RwLock<tokio::time::Instant>,
    round_clock: RwLock<Option<(u64, u64)>>,
    started_unix: RwLock<u64>,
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
        let mut checkpoints = VecDeque::new();
        checkpoints.push_back((0, envelope.world_state.clone()));

        Ok(Self {
            inner: Arc::new(EngineInner {
                world: Mutex::new(world),
                world_config: RwLock::new(world_config),
                seed: RwLock::new(seed),
                config,
                buffer: Mutex::new(buffer),
                state: RwLock::new(envelope),
                checkpoints: Mutex::new(checkpoints),
                recorder: RwLock::new(None),
                notify_tx,
                last_step_at: RwLock::new(tokio::time::Instant::now()),
                round_clock: RwLock::new(None),
                started_unix: RwLock::new(crate::primitives::time::unix_now()),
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
    pub fn game_id(&self) -> String {
        self.inner.state.read().game.clone()
    }

    /// Возвращает конфигурацию движка.
    pub fn config(&self) -> &EngineConfig {
        &self.inner.config
    }

    /// Возвращает последний опубликованный снимок арены.
    pub fn snapshot(&self) -> ArenaSnapshotEnvelope {
        self.inner.state.read().clone()
    }

    /// Возвращает оставшееся время текущего тика (мс).
    pub fn tick_remain_ms(&self) -> u64 {
        let elapsed = self.inner.last_step_at.read().elapsed().as_millis() as u64;
        ((self.tick_seconds() * 1000.0).ceil() as u64).saturating_sub(elapsed)
    }

    pub fn configure_round_clock(&self, ticks: u64, duration_ms: u64) {
        assert!(ticks > 0 && duration_ms > 0);
        *self.inner.round_clock.write() = Some((ticks, duration_ms));
    }

    pub fn tick_seconds(&self) -> f64 {
        self.inner
            .round_clock
            .read()
            .map(|(ticks, ms)| ms as f64 / ticks as f64 / 1000.0)
            .unwrap_or(self.inner.config.tick_ms as f64 / 1000.0)
    }

    fn elapsed_at_tick(&self, tick: u64) -> u64 {
        self.inner
            .round_clock
            .read()
            .map(|(ticks, ms)| (tick as u128 * ms as u128 / ticks as u128) as u64)
            .unwrap_or_else(|| tick.saturating_mul(self.inner.config.tick_ms))
    }

    pub fn round_started_unix(&self) -> u64 {
        *self.inner.started_unix.read()
    }
    pub fn round_duration_ms(&self) -> u64 {
        self.inner
            .round_clock
            .read()
            .map(|(_, ms)| ms)
            .unwrap_or(self.inner.config.round_seconds.unwrap_or(3600) * 1000)
    }
    pub fn player_logs(&self, player_id: &str) -> Value {
        self.inner.world.lock().player_logs(player_id)
    }
    pub fn world_summary(&self) -> Result<Value, EngineError> {
        Ok(self.inner.world.lock().summary_json()?)
    }

    /// Возвращает персонализированный снимок мира для конкретного `viewer` (с подстановкой `tickRemainMs`).
    pub fn snapshot_for(&self, viewer: Option<&str>) -> Result<Value, EngineError> {
        let mut val = self.inner.world.lock().snapshot_json(viewer)?;
        if let Some(obj) = val.as_object_mut() {
            if obj.contains_key("tickRemainMs") {
                obj.insert(
                    "tickRemainMs".to_string(),
                    Value::from(self.tick_remain_ms()),
                );
            }
            if obj.contains_key("nextTurnIn") {
                let remain = (self.tick_seconds()
                    - self.inner.last_step_at.read().elapsed().as_secs_f64())
                .max(0.0);
                obj.insert(
                    "nextTurnIn".into(),
                    Value::from(if self.phase() == ArenaPhase::Finished {
                        0.0
                    } else {
                        remain
                    }),
                );
            }
        }
        Ok(val)
    }

    /// Возвращает подписку на уведомления об обновлении тика/фазы.
    pub fn subscribe(&self) -> watch::Receiver<u64> {
        self.inner.notify_tx.subscribe()
    }

    /// Регистрирует игрока в мире и обновляет снимок состояния.
    pub fn join_player(&self, player_id: &str) -> Result<(), EngineError> {
        let mut world = self.inner.world.lock();
        world.on_player_join(player_id)?;
        let world_state = world.snapshot_json(None)?;
        let mut state = self.inner.state.write();
        state.world_state = world_state;
        let version = state.tick;
        drop(state);
        let _ = self.inner.notify_tx.send(version);
        Ok(())
    }

    /// Удаляет игрока из мира и обновляет снимок состояния.
    pub fn leave_player(&self, player_id: &str) -> Result<(), EngineError> {
        let mut world = self.inner.world.lock();
        world.on_player_leave(player_id)?;
        let world_state = world.snapshot_json(None)?;
        let mut state = self.inner.state.write();
        state.world_state = world_state;
        let version = state.tick;
        drop(state);
        let _ = self.inner.notify_tx.send(version);
        Ok(())
    }

    /// Регистрирует команду игрока в буфер текущего тика (только в фазе `Running`).
    pub fn submit_command(&self, player_id: PlayerId, command: Value) -> Result<(), CommandError> {
        let world = self.inner.world.lock();
        if self.phase() != ArenaPhase::Running {
            return Err(CommandError::RoundNotRunning);
        }
        world
            .validate_command_json(&player_id, &command)
            .map_err(|e| {
                CommandError::InvalidCommand(match e {
                    WorldError::InvalidCommand(s) => s,
                    other => other.to_string(),
                })
            })?;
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
        *self.inner.last_step_at.write() = tokio::time::Instant::now();
        *self.inner.started_unix.write() = crate::primitives::time::unix_now();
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
        *self.inner.last_step_at.write() = tokio::time::Instant::now();
        *self.inner.started_unix.write() = crate::primitives::time::unix_now();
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
        state.world_state = world_state.clone();
        state.summary = None;
        drop(state);

        let mut cps = self.inner.checkpoints.lock();
        cps.clear();
        cps.push_back((0, world_state));
        drop(cps);

        let _ = self.inner.notify_tx.send(0);
        info!(phase = ?next_phase, "Раунд сброшен");
        Ok(())
    }

    /// Восстанавливает состояние мира из внешнего снимка (например, с Test/Prod).
    pub fn restore_state(
        &self,
        world_state: Value,
        tick: Option<u64>,
        seed: Option<String>,
        auto_start: Option<bool>,
    ) -> Result<ArenaSnapshotEnvelope, EngineError> {
        if let Some(ref s) = seed {
            *self.inner.seed.write() = s.clone();
        }
        self.inner.buffer.lock().clear();

        let restored_snapshot = {
            let mut world = self.inner.world.lock();
            world.restore_snapshot_json(world_state)?;
            world.snapshot_json(None)?
        };

        let target_tick = tick.unwrap_or(0);
        let start_immediately = auto_start.unwrap_or(self.inner.config.auto_start);
        let next_phase = if start_immediately {
            ArenaPhase::Running
        } else {
            ArenaPhase::Lobby
        };

        let mut state = self.inner.state.write();
        state.phase = next_phase;
        if let Some(s) = seed {
            state.seed = s;
        }
        state.tick = target_tick;
        state.round_elapsed_ms = self.elapsed_at_tick(target_tick);
        state.world_state = restored_snapshot.clone();
        state.summary = None;
        let envelope = state.clone();
        drop(state);

        let mut cps = self.inner.checkpoints.lock();
        cps.clear();
        cps.push_back((target_tick, restored_snapshot));
        drop(cps);

        let _ = self.inner.notify_tx.send(target_tick);
        info!(tick = target_tick, phase = ?next_phase, "Состояние мира восстановлено из снимка");
        Ok(envelope)
    }

    /// Откатывает локальную симуляцию к сохранённому чекпоинту тика `target_tick`.
    pub fn rollback_to_tick(&self, target_tick: u64) -> Result<ArenaSnapshotEnvelope, EngineError> {
        let cp_state = {
            let cps = self.inner.checkpoints.lock();
            cps.iter()
                .find(|(t, _)| *t == target_tick)
                .map(|(_, v)| v.clone())
                .ok_or(EngineError::CheckpointNotFound(target_tick))?
        };

        self.inner.buffer.lock().clear();

        let restored_snapshot = {
            let mut world = self.inner.world.lock();
            world.restore_snapshot_json(cp_state)?;
            world.snapshot_json(None)?
        };

        {
            let mut cps = self.inner.checkpoints.lock();
            while let Some((last_t, _)) = cps.back() {
                if *last_t > target_tick {
                    cps.pop_back();
                } else {
                    break;
                }
            }
        }

        let mut state = self.inner.state.write();
        if state.phase == ArenaPhase::Finished {
            state.phase = ArenaPhase::Running;
        }
        state.tick = target_tick;
        state.round_elapsed_ms = self.elapsed_at_tick(target_tick);
        state.world_state = restored_snapshot;
        state.summary = None;
        let envelope = state.clone();
        drop(state);

        let _ = self.inner.notify_tx.send(target_tick);
        info!(tick = target_tick, "Выполнен откат к чекпоинту");
        Ok(envelope)
    }

    /// Выполняет ровно один детерминированный шаг симуляции.
    ///
    /// Используется как тактовым генератором, так и в быстрых unit/integration-тестах.
    pub fn step_once(&self) -> Result<ArenaSnapshotEnvelope, EngineError> {
        let mut world = self.inner.world.lock();
        if self.phase() != ArenaPhase::Running {
            return Ok(self.snapshot());
        }

        let next_tick = self.inner.state.read().tick + 1;
        let dt = self.tick_seconds();
        let commands = self.inner.buffer.lock().drain();
        let recorder_guard = self.inner.recorder.read().clone();
        let recorded_commands = if recorder_guard.is_some() {
            Some(commands.clone())
        } else {
            None
        };

        let (world_state, world_finished, summary) = {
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

        let elapsed_ms = self.elapsed_at_tick(next_tick);
        let time_finished = self
            .inner
            .config
            .round_seconds
            .is_some_and(|secs| elapsed_ms >= secs.saturating_mul(1000));

        let mut final_summary = summary;
        let finished = world_finished || time_finished;
        if finished && final_summary.is_none() {
            final_summary = Some(world.summary_json()?);
        }

        let mut state = self.inner.state.write();
        state.tick = next_tick;
        state.round_elapsed_ms = elapsed_ms;
        state.world_state = world_state.clone();
        if finished {
            state.phase = ArenaPhase::Finished;
            state.summary = final_summary.clone();
        }
        let envelope = state.clone();
        drop(state);
        *self.inner.last_step_at.write() = tokio::time::Instant::now();

        {
            let mut cps = self.inner.checkpoints.lock();
            if cps.len() >= MAX_CHECKPOINTS {
                cps.pop_front();
            }
            cps.push_back((next_tick, world_state));
        }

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
        let tick_duration = Duration::from_secs_f64(engine.tick_seconds());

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
