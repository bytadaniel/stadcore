# Технические спецификации (`docs/features/`)

Здесь размещаются Feature Specifications (`FE-NNN-<slug>.md`) по шаблону [`../FEATURE_TEMPLATE.md`](../FEATURE_TEMPLATE.md). Каждая спецификация содержит детерминированный чеклист задач для реализации.

## Список спецификаций и задач

- [`FE-001`](FE-001-rust-workspace-and-world-trait.md) — Каркас Rust-пакета, трейт `WorldModule`, реестр игр (`WorldRegistry`), CLI и Docker Compose.
- [`FE-002`](FE-002-engine-loop-and-command-buffer.md) — Ядро жизненного цикла арены (`Lobby`/`Running`/`Finished`), тиковый цикл и `InputCommandBuffer`.
- [`FE-003`](FE-003-http-ws-api-and-throughput.md) — Сетевой слой Axum: игровой REST API, WS `/stream/visualizer`, `gzip`, rate-limit и управление раундом.
- [`FE-004`](FE-004-sample-recorder-and-replayer.md) — Подсистема записи и воспроизведения сэмплов состояния мира (`samples/`).
- [`FE-005`](FE-005-reference-world-datsmagic-extract.md) — Референсные миры (`grid-demo`, `datsmagic-lite`) и переиспользуемые примитивы из `open-datsmagic`.
- [`FE-006`](FE-006-visualizer-core-and-sample-playback.md) — Каркас нативного Rust/egui-визуализатора с поддержкой WS и сэмплов.
- [`FE-007`](FE-007-visualizer-mission-control.md) — Визуализатор «Операционка»: Fullscreen, выбор хоста/мира, `NO SIGNAL` и `Live`/`Rewind` таймлайн.
- [`FE-008`](FE-008-state-injection-and-rollback.md) — Инъекция состояния (`Test`/`Prod` → `Local`) и чекпоинты с откатом (`Rollback`).
- [`FE-009`](FE-009-snake3d-visualizer-adapter.md) — Адаптер визуализатора под Snake3D API (`DatsNewWay`).
- [`FE-010`](FE-010-visualizer-live-jsonl-tail.md) — Выбор источника (`HTTP` / `JSONL Tail`) для сред `Test` и `Prod`.
- [`FE-011`](FE-011-snake3d-bot.md) — Бот для мира `snake3d` (`bots/snake3d/`) с 3D-поиском пути и rate-limiter.
- [`FE-012`](FE-012-snake3d-local-server.md) — Локальный сервер-клон мира `snake3d` (`DatsNewWay`).
- [`FE-013`](FE-013-datsescape-world-and-bot.md) — Интеграция мира `datsescape` (каркас и чеклист дня геймтона).
- [`FE-014`](FE-014-headless-fast-simulation.md) — Быстрая безголовая симуляция (`headless_sim`) и бенчмарк ботов.
- [`FE-015`](FE-015-bot-control-console.md) — Web-консоль управления ботами (`bot-console`) в паре с ботами.
- [`FE-016`](FE-016-datsescape-compatible-local-server.md) — Совместимый локальный сервер DatsEscape: карта 900×900, генерация, фазы хода и API.
- [`FE-017`](FE-017-arena-simulator.md) — Турнирный симулятор образов ботов, повторяемые эпохи и сводный отчёт.
