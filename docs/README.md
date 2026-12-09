# Документация DatsEscape

Единый источник правды (SSOT) для архитектуры, доменной модели, технических спецификаций и компонентов проекта.

## Разделы

- [`adr/`](adr/ADR-001-repository-layout.md) — архитектурные решения (ADR):
  - [`ADR-001`](adr/ADR-001-repository-layout.md) — структура репозитория и выделение движка;
  - [`ADR-002`](adr/ADR-002-abstract-arena-server.md) — абстрактный `arena-server` на Rust и подключаемые механики миров;
  - [`ADR-003`](adr/ADR-003-visualizer-mission-control-and-checkpoints.md) — визуализатор «Операционка», JSONL-таймлайн и инъекция состояния с откатом.
- [`domain/`](domain/README.md) — описания предметной области (`DR-NNN-*`).
- [`features/`](features/README.md) — технические спецификации фич (`FE-NNN-*`).
- [`components/`](components/README.md) — документация отдельных компонентов.

## Шаблоны SDD

- [`DOMAIN_RECORD_TEMPLATE.md`](DOMAIN_RECORD_TEMPLATE.md) — шаблон для новых Domain Records.
- [`FEATURE_TEMPLATE.md`](FEATURE_TEMPLATE.md) — шаблон для новых Feature Specifications.
