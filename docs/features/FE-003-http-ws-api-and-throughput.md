---
id: FE-003
title: "Сетевой слой Axum: игровой REST API, WS-поток, gzip, rate-limit и управление раундом"
module: "lib/arena-server::api"
author: "DatsEscape team"
created_at: "2026-12-09"
updated_at: "2026-12-09"
status: "draft"
version: 1.0
tags:
  - axum
  - rest
  - websocket
  - gzip
  - rate-limit
related_domain_records:
  - DR-001
  - DR-002
---

# FE-003: Сетевой слой Axum: игровой REST API, WS-поток, `gzip`, rate-limit и управление раундом

## 1. Контекст и цель

Извлечь и обобщить HTTP/WebSocket слой из `../open-datsmagic/lib/arena-server/src/api/` (`mod.rs`, `handlers.rs`, `errors.rs`), сохранив проверенные решения по пропускной способности (`gzip` negotiation, per-token rate limit `FE-027`, WebSocket `/stream/visualizer`) и добавив эндпоинты лобби/управления раундом.

---

## 2. Архитектурное решение

- **Игровой API:**
  - `POST /api/v1/move` (и возможность маппинга кастомного пути под конкретный геймтон, например `/play/...`) — принимает JSON-команду, кладёт в `InputCommandBuffer`, возвращает полный `StateSnapshot` (с поддержкой `Accept-Encoding: gzip`).
  - `GET /api/v1/state` — чтение текущего состояния без отправки команды.
- **Лобби и управление (опционально защищаемые admin-токеном):**
  - `GET /health` — статус сервера, текущая игра и фаза.
  - `POST /api/v1/lobby/join` — регистрация игрока в лобби.
  - `POST /api/v1/admin/start`, `POST /api/v1/admin/stop`, `POST /api/v1/admin/reset` — управление раундом и `seed` в дополнение к CLI.
- **Наблюдение:**
  - `GET /stream/visualizer` (WebSocket) — трансляция `ArenaSnapshotEnvelope` при каждом тике / смене фазы.
- **Middleware:**
  - `X-Auth-Token` (и/или конфигурируемый заголовок), per-token sliding-window rate limiter, `tower-http` / `flate2` `gzip` compression при `Accept-Encoding: gzip`.

---

## 3. План реализации (детерминированные задачи)

- [x] **FE-003.1:** Перенести `ApiError` и унифицированную обработку ошибок HTTP (`400`, `401`, `409`, `429`).
- [x] **FE-003.2:** Реализовать `auth_middleware` (`X-Auth-Token`) и per-token rate limiter (переиспользуя подход `FE-027` из `open-datsmagic`).
- [x] **FE-003.3:** Реализовать `gzip` negotiation (`Accept-Encoding: gzip` → `Content-Encoding: gzip`) для JSON-ответов.
- [x] **FE-003.4:** Реализовать игровые маршруты (`POST /api/v1/move`, `GET /api/v1/state`) и поддержку кастомного маршрута/префикса из конфига.
- [x] **FE-003.5:** Реализовать маршруты лобби и управления раундом (`/health`, `/api/v1/lobby/join`, `/api/v1/admin/*`).
- [x] **FE-003.6:** Реализовать WebSocket `/stream/visualizer`, подписанный на `watch`-канал `GameEngine`.
- [x] **FE-003.7:** Написать интеграционные тесты API (авторизация, rate-limit `429`, `gzip`, старт/стоп раунда, WS-подписка).

---

## 4. Тестирование

- Интеграционные тесты в `lib/arena-server/tests/api_tests.rs`.
