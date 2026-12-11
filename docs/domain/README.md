# Доменные спецификации (`docs/domain/`)

Здесь размещаются Domain Records (`DR-NNN-<slug>.md`) по шаблону [`../DOMAIN_RECORD_TEMPLATE.md`](../DOMAIN_RECORD_TEMPLATE.md).

## Список спецификаций

- [`DR-001`](DR-001-arena-lifecycle-and-world-contract.md) — Жизненный цикл арены (`Lobby → Running → Finished`) и абстрактный контракт мира.
- [`DR-002`](DR-002-tick-loop-and-command-buffer.md) — Тиковый цикл и буферизация команд.
- [`DR-003`](DR-003-world-state-sampling-and-replay.md) — Сэмплирование и воспроизведение состояния мира (`samples/`).
- [`DR-004`](DR-004-visualization-and-telemetry.md) — Наблюдение и визуализация состояния мира.
- [`DR-005`](DR-005-state-injection-and-checkpoints.md) — Инъекция состояния (`Test`/`Prod` → `Local`) и чекпоинты с откатом.
- [`DR-006`](DR-006-datsescape-rules.md) — Правила и API DatsEscape.
- [`DR-007`](DR-007-stadescape-observations.md) — Наблюдения из логов и границы достоверности локального StadEscape.
