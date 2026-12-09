---
id: FE-001
title: "Каркас Rust-пакета, трейт WorldModule, реестр игр и CLI/Docker запуск"
module: "lib/arena-server::core, cli, docker"
author: "DatsEscape team"
created_at: "2026-12-09"
updated_at: "2026-12-09"
status: "draft"
version: 1.0
tags:
  - rust
  - traits
  - registry
  - cli
  - docker-compose
related_domain_records:
  - DR-001
---

# FE-001: Каркас Rust-пакета, трейт `WorldModule`, реестр игр и CLI/Docker запуск

## 1. Контекст и цель

Создать базовый Rust-пакет `lib/arena-server/` с абстрактным контрактом мира (`WorldModule` / `ErasedWorldModule`), реестром подключаемых игр (`WorldRegistry`), CLI-парсером (`clap`) и конфигурацией `docker-compose.yaml`. Это позволит переключаться между мирами (`datsmagic`, `datsescape`, `datssnake`, тестовый мир) одной командой запуска.

Основано на [`ADR-002`](../adr/ADR-002-abstract-arena-server.md) и [`DR-001`](../domain/DR-001-arena-lifecycle-and-world-contract.md).

---

## 2. Архитектурное решение

- Типизированный трейт `WorldModule`:
  - `type Config: DeserializeOwned + Default + Send + Sync;`
  - `type Command: DeserializeOwned + Serialize + Send + Sync;`
  - `type StateSnapshot: Serialize + Clone + Send + Sync;`
  - `type RoundSummary: Serialize + Clone + Send + Sync;`
  - Методы: `game_id()`, `init(config, seed)`, `on_player_join(player_id)`, `on_player_leave(player_id)`, `step(tick, commands, dt)`, `snapshot(player_id: Option<&str>)`, `is_round_finished()`, `summary()`.
- Стирание типов (`DynWorld` / object-safe обёртка) для единообразного хранения в ядре сервера, чтобы `GameEngine` и HTTP/WS-слой работали с `serde_json::Value` или сериализованными байтами без привязки к типам конкретной игры.
- `WorldRegistry`: сопоставляет `--game <id>` (или `ARENA_GAME`) с фабрикой `DynWorld`.
- CLI-параметры (собственный парсер с fallback на env `ARENA_*` без лишних зависимостей):
  - `--game <id>` (`ARENA_GAME`)
  - `--seed <string|u64>` (`ARENA_SEED`)
  - `--world-config <path>` (`ARENA_WORLD_CONFIG`)
  - `--tick-ms <u64>` (`ARENA_TICK_MS`, по умолчанию 200)
  - `--round-seconds <u64>` (`ARENA_ROUND_SECONDS`, опционально)
  - `--auto-start` (`ARENA_AUTO_START`)
  - `--bind <addr:port>` (`ARENA_BIND`, по умолчанию `0.0.0.0:8080`)
  - `--record-samples <dir>` (`ARENA_RECORD_SAMPLES`, опционально)

---

## 3. План реализации (детерминированные задачи)

- [x] **FE-001.1:** Инициализировать `lib/arena-server/Cargo.toml` и базовую структуру модулей (`main.rs`, `lib.rs`, `world.rs`, `registry.rs`, `cli.rs`).
- [x] **FE-001.2:** Определить трейт `WorldModule` и object-safe адаптер `DynWorld` (десериализация `Config`/`Command` из JSON, сериализация `StateSnapshot`/`RoundSummary` в JSON).
- [x] **FE-001.3:** Реализовать `WorldRegistry` с регистрацией миров по строковому `game_id` и понятной ошибкой при неизвестном `--game`.
- [x] **FE-001.4:** Реализовать CLI + env конфигурацию (`ARENA_*`) для `--game`, `--seed`, `--world-config`, `--tick-ms`, `--round-seconds`, `--auto-start`, `--bind`, `--record-samples`.
- [x] **FE-001.5:** Добавить `lib/arena-server/Dockerfile`, `.dockerignore` и корневой `docker-compose.yaml` с пробросом env-переменных и volume для `samples/`.
- [x] **FE-001.6:** Написать unit-тесты на `WorldRegistry` и валидацию CLI/env-конфигурации.

---

## 4. Тестирование

- `cargo test --manifest-path lib/arena-server/Cargo.toml`
- Проверка сборки Docker-образа и запуска контейнера с тестовым `--game`.
