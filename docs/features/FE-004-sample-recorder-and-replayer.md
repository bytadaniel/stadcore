---
id: FE-004
title: "Подсистема записи и воспроизведения сэмплов состояния мира (samples/)"
module: "lib/arena-server::recorder, tools::replay"
author: "DatsEscape team"
created_at: "2026-12-09"
updated_at: "2026-12-09"
status: "draft"
version: 1.0
tags:
  - samples
  - jsonl
  - replay
  - regression
related_domain_records:
  - DR-003
---

# FE-004: Подсистема записи и воспроизведения сэмплов состояния мира (`samples/`)

## 1. Контекст и цель

Обеспечить запись тиков и полных снапшотов мира в формат JSONL (`samples/`), а также режим воспроизведения (`--replay <file>`) для оффлайн-отладки визуализатора, парсеров и ночных регрессионных тестов.

Основано на [`DR-003`](../domain/DR-003-world-state-sampling-and-replay.md).

---

## 2. Архитектурное решение

- Формат файла `<timestamp>_<game>_<seed>.jsonl`:
  - Первая строка (`type: "meta"`): `game`, `seed`, `tick_ms`, `config`, `started_at`.
  - Последующие строки (`type: "tick"`): `tick`, `commands` (карта `player_id -> command`), `snapshot` (полное состояние мира).
  - Финальная строка (`type: "summary"`, опционально): `summary`.
- Неблокирующий writer в отдельной `tokio`-задаче через `mpsc`-канал, чтобы дисковый I/O не вызывал `tick overrun`.
- Replay-источник: умеет читать JSONL-файл и отдавать снапшоты по тикам (через тот же WebSocket `/stream/visualizer` или напрямую в визуализатор/тесты).

---

## 3. План реализации (детерминированные задачи)

- [ ] **FE-004.1:** Определить структуры формата сэмпла (`SampleRecord::{Meta, Tick, Summary}`) с сериализацией в JSONL.
- [ ] **FE-004.2:** Реализовать асинхронный `SampleRecorder` на `tokio::sync::mpsc`, подключаемый к `GameEngine` при передаче `--record-samples <dir>`.
- [ ] **FE-004.3:** Реализовать `SampleReader` для чтения и валидации JSONL-сэмплов (итерация по тикам, доступ по индексу тика).
- [ ] **FE-004.4:** Добавить режим `--replay <file.jsonl>` в `arena-server` (или отдельную утилиту), проигрывающий сэмпл в `/stream/visualizer` с поддержкой паузы/скорости.
- [ ] **FE-004.5:** Написать тесты: запись 10 тиков → чтение `SampleReader` → проверка совпадения `seed`, команд и снапшотов.

---

## 4. Тестирование

- Unit/integration тесты записи и чтения сэмплов в `tmp`/тестовой директории.
