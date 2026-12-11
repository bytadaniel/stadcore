# FE-013: Интеграция мира `datsescape`

- **Статус:** Готово
- **Связи:** [`DR-006`](../domain/DR-006-datsescape-rules.md), [`DATSESCAPE_PLAYBOOK.md`](../../DATSESCAPE_PLAYBOOK.md)

## Задачи (чеклист)
- [x] **FE-013.1:** Зафиксировать правила мира и API-контракт `DatsEscape` в [`DR-006`](../domain/DR-006-datsescape-rules.md).
- [x] **FE-013.2:** Реализовать бота и планировщик в `console/bots/datsescape/` (`GET /api/arena` + `POST /api/move`, память карты, эвакуация, подбор лута, уклонение от шаров, рывки) и тесты `test_bot.py`.
- [x] **FE-013.3:** Добавить `console/round_runners/datsescape/`, `console/dashboards/datsescape/` и `console/visualizers/datsescape/`.
- [x] **FE-013.4:** Заполнить `DatsEscapeAdapter` (`lib/arena-visualizer/src/adapters/datsescape.rs`) для 2D-визуализации и JSONL-реплеев.
- [x] **FE-013.5:** Реализовать локальный сервер-клон `DatsEscapeWorld` (`lib/arena-server/src/worlds/datsescape.rs`) с маршрутами `GET /api/arena` и `POST /api/move` и тестами `fe013_tests.rs`.
