---
id: FE-007
title: "Визуализатор «Операционка»: Fullscreen, выбор хоста/мира, NO SIGNAL и Live/Rewind таймлайн"
module: "lib/arena-visualizer"
author: "StadCore team"
created_at: "2026-12-09"
updated_at: "2026-12-09"
status: "draft"
version: 1.0
tags:
  - visualizer
  - egui
  - fullscreen
  - rewind
  - http-polling
  - websocket
related_domain_records:
  - DR-004
  - DR-003
---

# FE-007: Визуализатор «Операционка»: Fullscreen, выбор хоста/мира, `NO SIGNAL` и `Live`/`Rewind` таймлайн

## 1. Контекст и цель

Превратить базовый каркас `arena-visualizer` (`FE-006`) в полноценную консоль наблюдателя («операционку»), позволяющую:
1. Открываться сразу во весь экран (с переключением `F11`).
2. Переключать источник данных между окружениями:
   - `Local` — живой WebSocket-стрим `/stream/visualizer`;
   - `Test` / `Prod` — HTTP polling (т.к. боевой и тестовый серверы не предоставляют WS-стрим) с `X-Auth-Token` и `Accept-Encoding: gzip`, либо чтение статического файла;
   - `Sample File` — чтение `.jsonl` из `samples/`.
3. Выбирать целевой мир (`Auto` или конкретный ID мира), явно отображая **`NO SIGNAL`** при отсутствии данных или при поступлении снимков от другого мира, и автоматически оживать при появлении сигнала.
4. Записывать входящие тики в буфер истории в памяти, ставить на **Pause** и переходить в режим **Rewind** (перемотка по таймлайну $\pm \Delta t$ по тикам, даже во время работы `Local` / `Test` / `Prod`), а также сохранять накопленный буфер в `.jsonl`.

Основано на [`ADR-003`](../adr/ADR-003-visualizer-mission-control-and-checkpoints.md), [`DR-004`](../domain/DR-004-visualization-and-telemetry.md) и [`DR-005`](../domain/DR-005-state-injection-and-checkpoints.md).

---

## 2. Архитектурное решение

- **Профили хостов (`HostProfile`):**
  - `Local { ws_url, rest_url }` (по умолчанию `ws://127.0.0.1:8080/stream/visualizer`)
  - `Test { url, token, poll_ms }`
  - `Prod { url, token, poll_ms }`
  - `File { path }`
  - Поддержка как формата `ArenaSnapshotEnvelope` (наш локальный сервер), так и сырого JSON-ответа внешнего API (оборачивается в `SnapshotEnvelope` с выбранным `game` и монотонно растущим локальным тиком, если поля `tick` нет).
- **Буфер таймлайна (`TimelineBuffer`):**
  - Хранит историю снимков `Vec<SnapshotEnvelope>` (с настраиваемым лимитом, например до 20 000 тиков в RAM) и текущий курсор.
  - Режимы времени: `Live` (автоматически следует за последним тиком), `Paused` (замораживает текущий кадр, новые тики продолжают копиться в фоне), `Rewind` (ручная навигация по истории `-10`, `-1`, `+1`, `+10`, слайдер).
  - Кнопка **«Save JSONL»** сохраняет накопленный `TimelineBuffer` в `samples/recordings/`.
- **Выбор мира и экран `NO SIGNAL`:**
  - Селектор `WorldFilter`: `Auto` | `grid-demo` | `datsmagic-lite` | `echo` | `datsescape` (и кастомный ID).
  - Если снимков нет, соединение потеряно без буфера или `snap.game != selected_world` — центральная панель отображает информативный экран **`NO SIGNAL`** (причина, хост, выбранный мир).

---

## 3. План реализации (детерминированные задачи)

- [x] **FE-007.1:** Добавить запуск окна в `maximized` / fullscreen-режиме (`ViewportBuilder::with_maximized(true)`) и горячую клавишу `F11` для переключения fullscreen.
- [x] **FE-007.2:** Реализовать `HttpPollSource` (HTTP GET/POST polling с `X-Auth-Token`, `gzip` и нормализацией внешнего JSON в `SnapshotEnvelope`) для профилей `Test` и `Prod`.
- [x] **FE-007.3:** Реализовать `TimelineBuffer` и режимы `Live` / `Pause` / `Rewind` (`-10`, `-1`, `+1`, `+10`, слайдер, кнопка `Go Live` и экспорт в `.jsonl`).
- [x] **FE-007.4:** Добавить панель переключения хостов (`Local` / `Test` / `Prod` / `File`) с редактируемыми `URL`, `Token`, `poll_ms` и кнопкой `Connect / Reconnect`.
- [x] **FE-007.5:** Добавить селектор мира (`Auto` / конкретный мир) и экран **`NO SIGNAL`** при отсутствии данных или несовпадении мира, с автоматическим подхватом при появлении сигнала.
- [x] **FE-007.6:** Написать unit-тесты на `TimelineBuffer` (Live/Pause/Rewind, лимит буфера, экспорт JSONL) и нормализацию `HttpPollSource`.

---

## 4. Тестирование

- `cargo test --manifest-path lib/arena-visualizer/Cargo.toml`
- Ручная проверка: переключение `Local` ↔ `Test` ↔ `File`, смена мира с показом `NO SIGNAL`, пауза и перемотка таймлайна в живой сессии.
