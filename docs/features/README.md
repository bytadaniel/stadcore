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
