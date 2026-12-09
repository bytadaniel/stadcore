---
id: FE-006
title: "Каркас нативного Rust/egui-визуализатора с поддержкой WS и сэмплов"
module: "lib/arena-visualizer"
author: "DatsEscape team"
created_at: "2026-12-09"
updated_at: "2026-12-09"
status: "draft"
version: 1.0
tags:
  - visualizer
  - egui
  - websocket
  - samples
related_domain_records:
  - DR-004
  - DR-003
---

# FE-006: Каркас нативного Rust/egui-визуализатора с поддержкой WS и сэмплов

## 1. Контекст и цель

Извлечь из `../open-datsmagic/lib/arena-visualizer/` базовый каркас `egui`-приложения: подключение к `/stream/visualizer`, зум/пан камеры, панель HUD/телеметрии, плюс добавить чтение JSONL-сэмплов из `samples/` с паузой и перемоткой по тикам.

Основано на [`DR-004`](../domain/DR-004-visualization-and-telemetry.md) и [`DR-003`](../domain/DR-003-world-state-sampling-and-replay.md).

---

## 2. План реализации (детерминированные задачи)

- [x] **FE-006.1:** Инициализировать `lib/arena-visualizer/Cargo.toml` (независимый пакет, без зависимостей на `arena-server`).
- [x] **FE-006.2:** Выделить источник данных `StateSource` с двумя реализациями: `WebSocketSource` (живой сервер) и `SampleFileSource` (JSONL из `samples/`).
- [x] **FE-006.3:** Реализовать базовую `egui`-сцену: 2D-камера (pan/zoom), HUD (тик, фаза `Lobby`/`Running`/`Finished`, FPS/статус соединения), управление воспроизведением сэмпла (play/pause/scrub).
- [x] **FE-006.4:** Добавить абстрактный рендерер `WorldRenderer` (по умолчанию отображает `grid-demo` и `datsmagic-lite` или сырой JSON-инспектор, если игра неизвестна).
- [x] **FE-006.5:** Добавить скрипт `./scripts/run_visualizer.sh` и unit-тесты на парсинг/перемотку `SampleFileSource`.

---

## 3. Тестирование

- `cargo test --manifest-path lib/arena-visualizer/Cargo.toml`
- Ручной запуск с `--sample samples/...` и с живым `arena-server`.
