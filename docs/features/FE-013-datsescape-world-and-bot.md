# FE-013: Интеграция мира `datsescape` (каркас и чеклист дня геймтона)

## Контекст
Предварительная SDD-заготовка для быстрого развёртывания игры **DatsEscape** в день геймтона по инструкции из [`../../DATSESCAPE_PLAYBOOK.md`](../../DATSESCAPE_PLAYBOOK.md).

## Задачи (чеклист)
- [ ] **FE-013.1:** Зафиксировать правила мира и OpenAPI-контракт `DatsEscape` в `docs/domain/` и обновить эту спецификацию.
- [ ] **FE-013.2:** Заполнить `DatsEscapeAdapter` (`lib/arena-visualizer/src/adapters/datsescape.rs`): `HttpPollSpec`, `try_normalize`, `initial_camera`, `render` и внутренний HUD.
- [ ] **FE-013.3:** Реализовать стратегию и планировщик в `bots/datsescape/planner.py` и адаптировать `bots/datsescape/bot.py` под эндпоинты и rate-limit `DatsEscape`.
- [ ] **FE-013.4:** Реализовать точный локальный клон правил в `lib/arena-server/src/worlds/datsescape.rs` и совместимые маршруты в `lib/arena-server/src/api/`.
- [ ] **FE-013.5:** Покрыть тестами адаптер, бота и локальный сервер.
