---
id: FE-002
title: "Ядро жизненного цикла арены: Lobby/Running/Finished, тиковый цикл и буфер команд"
module: "lib/arena-server::engine"
author: "DatsEscape team"
created_at: "2026-12-09"
updated_at: "2026-12-09"
status: "draft"
version: 1.0
tags:
  - rust
  - tokio
  - game-loop
  - state-machine
  - command-buffer
related_domain_records:
  - DR-001
  - DR-002
---

# FE-002: Ядро жизненного цикла арены: `Lobby`/`Running`/`Finished`, тиковый цикл и буфер команд

## 1. Контекст и цель

Извлечь и обобщить ядро из `../open-datsmagic/lib/arena-server/src/engine/` (`loop_runner.rs`, `command_buffer.rs`, `state.rs`), убрав привязку к DatsMagic (`Desert`, `Carpet`), и добавить конечный автомат хакатона `Lobby → Running → Finished` с поддержкой ручного старта/сброса раунда.

Основано на [`DR-001`](../domain/DR-001-arena-lifecycle-and-world-contract.md) и [`DR-002`](../domain/DR-002-tick-loop-and-command-buffer.md).

---

## 2. Архитектурное решение

- `ArenaPhase`: `Lobby`, `Running`, `Finished`.
- `InputCommandBuffer`: потокобезопасное хранилище команд за тик (`HashMap<PlayerId, serde_json::Value>`), политика дубликатов за тик (`RejectDuplicate` / `OverwriteLast`).
- `SharedArenaState`: `Arc<RwLock<ArenaSnapshotEnvelope>>` + `tokio::sync::watch::Sender<u64>` для уведомления WS-подписчиков о новом тике или смене фазы.
- `GameEngine`: владеет `Box<dyn DynWorld>`, управляет переходом фаз (`start_round()`, `finish_round()`, `reset_round(new_seed)`), запускает `tokio::time::interval(tick_ms)` только в фазе `Running` и детектирует `tick overrun`.

---

## 3. План реализации (детерминированные задачи)

- [x] **FE-002.1:** Перенести и обобщить `InputCommandBuffer` под произвольный `serde_json::Value` с настраиваемой политикой повторных команд в одном тике.
- [x] **FE-002.2:** Реализовать `ArenaPhase` (`Lobby`, `Running`, `Finished`) и `ArenaSnapshotEnvelope` (`phase`, `game`, `seed`, `tick`, `round_elapsed_ms`, `world_state`, `summary`).
- [x] **FE-002.3:** Реализовать `GameEngine` с асинхронным циклом тиков (`tokio::time::interval`), поддержкой `--auto-start` и завершением раунда по `--round-seconds` или `DynWorld::is_round_finished()`.
- [x] **FE-002.4:** Добавить методы управления фазами (`start_round`, `stop_round`, `reset_round(seed)`) и канал `watch` для реактивной рассылки обновлений.
- [x] **FE-002.5:** Добавить поддержку детерминированного пошагового режима `step_once()` для быстрых unit/integration-тестов без реального ожидания таймера.
- [x] **FE-002.6:** Написать unit-тесты на переходы `Lobby → Running → Finished`, атомарность `InputCommandBuffer` и детектирование `tick overrun`.

---

## 4. Тестирование

- Юнит-тесты в `lib/arena-server/tests/engine_tests.rs` (по аналогии с `open-datsmagic`).
