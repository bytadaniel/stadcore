---
id: FE-008
title: "Инъекция состояния (Test/Prod → Local) и чекпоинты с откатом (Rollback)"
module: "lib/arena-server::engine, api, world и lib/arena-visualizer"
author: "StadCore team"
created_at: "2026-12-09"
updated_at: "2026-12-09"
status: "draft"
version: 1.0
tags:
  - checkpoint
  - rollback
  - state-injection
  - debugging
  - jsonl
related_domain_records:
  - DR-005
  - DR-001
  - DR-002
  - DR-003
---

# FE-008: Инъекция состояния (`Test`/`Prod` → `Local`) и чекпоинты с откатом (`Rollback`)

## 1. Контекст и цель

При отладке бота на геймтоне часто возникает ситуация, когда ошибка воспроизводится только в середине раунда на `Test`/`Prod` или после серии ходов. Вместо того чтобы прогонять раунд с 0-го тика, нужно:
1. Взять конкретный снимок состояния с `Test`/`Prod` (или из сэмпла/таймлайна визуализатора) и **инъектировать его в локальный `arena-server`** как стартовую точку симуляции.
2. На локальном `arena-server` хранить чекпоинты последних $K$ тиков (в RAM + в JSONL-сэмпле) и уметь **откатиться на любой тик $N$** (`rollback`), чтобы продолжить симуляцию с другой стратегией бота.

В качестве хранилища логов/чекпоинтов используется **JSONL + in-memory буфер** (без Kafka/ClickHouse), что обеспечивает нулевую инфраструктурную нагрузку и мгновенный доступ к тикам. Основано на [`ADR-003`](../adr/ADR-003-visualizer-mission-control-and-checkpoints.md) и [`DR-005`](../domain/DR-005-state-injection-and-checkpoints.md).

---

## 2. Архитектурное решение

- **Контракт мира (`WorldModule` / `DynWorld`):**
  - Добавляется опциональный метод восстановления мира из снапшота:
    ```rust
    fn restore_from_snapshot(&mut self, _snapshot: Self::StateSnapshot) -> Result<(), WorldError> {
        Err(WorldError::Internal("restore_from_snapshot не поддерживается этим миром".into()))
    }
    ```
  - В `DynWorld`: `restore_snapshot_json(&mut self, snapshot: Value) -> Result<(), WorldError>`.
  - Референсные миры (`grid-demo`, `datsmagic-lite`) реализуют `restore_from_snapshot` для проверки сквозного сценария.
- **Чекпоинты в `GameEngine`:**
  - `GameEngine` хранит кольцевой буфер последних $K$ чекпоинтов (например, `VecDeque<(u64, Value)>` — `tick` и сериализованный `world_state`, по умолчанию $K = 2000$).
  - При `rollback(tick)` движок находит чекпоинт тика $N$, вызывает `world.restore_snapshot_json(...)`, сбрасывает буфер команд и выставляет текущий тик = $N$ (оставляя арену в `Lobby` или `Running` по параметру).
- **HTTP API локального сервера:**
  - `POST /api/v1/admin/restore` — принимает `{ "world_state": <Value>, "tick": <u64?>, "seed": <string?>, "auto_start": <bool?> }`, инициализирует локальный мир из переданного снапшота (например, с `Test`/`Prod`).
  - `POST /api/v1/admin/rollback` — принимает `{ "tick": <u64> }`, откатывает локальную симуляцию к сохранённому чекпоинту.
- **Интеграция с визуализатором (`FE-007`):**
  - В режиме `Rewind` / `Pause` кнопка **«Fork to Local»** отправляет текущий выбранный кадр на `POST <local_url>/api/v1/admin/restore`.

---

## 3. План реализации (детерминированные задачи)

- [ ] **FE-008.1:** Добавить `restore_from_snapshot` в `WorldModule` и `restore_snapshot_json` в `DynWorld` (с дефолтной ошибкой «не поддерживается»).
- [ ] **FE-008.2:** Реализовать `restore_from_snapshot` в `grid-demo` и `datsmagic-lite`.
- [ ] **FE-008.3:** Добавить в `GameEngine` кольцевой буфер чекпоинтов, методы `restore_state(...)` и `rollback_to_tick(tick)`.
- [ ] **FE-008.4:** Добавить эндпоинты `POST /api/v1/admin/restore` и `POST /api/v1/admin/rollback` в `arena-server::api`.
- [ ] **FE-008.5:** Написать интеграционные тесты: прогон 5 тиков → rollback на тик 2 → другой набор команд; и restore снапшота из внешнего JSON.
- [ ] **FE-008.6:** Добавить в `arena-visualizer` кнопку «Fork to Local» (отправка выбранного кадра с таймлайна в локальный сервер).

---

## 4. Тестирование

- Интеграционные тесты в `lib/arena-server/tests/fe008_tests.rs`.
- Сквозной сценарий: запись сэмпла → перемотка в визуализаторе → «Fork to Local» → продолжение локальной симуляции с выбранного тика.
