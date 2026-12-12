# Playbook для AI-агента: День геймтона `DatsEscape`

> Этот документ — пошаговый чеклист действий, который агент должен выполнить сразу после получения документации (PDF/Markdown), ссылки на Swagger/OpenAPI и токена от пользователя.

## 0. Правила и ограничения
- **Spec-Driven Design (`AGENTS.md`):** до правки кода зафиксировать правила мира и контракты API в `docs/domain/` и обновить [`docs/features/FE-013-datsescape-world-and-bot.md`](docs/features/FE-013-datsescape-world-and-bot.md).
- **Секреты:** никогда не коммитить токены и `.env`. Токен пользователя хранится в `.env` (`DATS_TOKEN=...`) или `tmp/`.
- **Сетевые особенности (VPN/Happ на macOS):** если `curl` висит на TLS `Client hello`, проверить `route -n get <server_ip>`; при `utun*` подсказать пользователю пробросить прямой маршрут `sudo route -n add -host <ip> 192.168.0.1` (или временно отключить VPN).

---

## Шаг 1. Изучить документацию и OpenAPI
1. Прочитать переданную документацию (`tmp/` или корень) и выписать:
   - Базовый URL сервера (`Test` / `Prod`) и Swagger/OpenAPI YAML/JSON.
   - Заголовок авторизации (`X-Auth-Token`), сжатие (`Accept-Encoding: gzip, deflate`), лимит запросов (`x-ratelimit-limit`).
   - Эндпоинты: ход/состояние (`POST ...`), расписание раундов (`GET ...`), логи/статистика.
   - Систему координат (2D/3D, границы, размер тика `tickRemainMs`), сущности игрока, врагов, препятствий, ресурсов и штрафы за смерть/столкновения.
   - Порядок обработки действий внутри тика и правила запрещённых команд.
2. Сделать **1–2 аккуратных тестовых запроса** (не спамя rate-limit) с токеном из `.env` / `tmp/`, сохранить сырой ответ в `tmp/probe_datsescape.json` и сверить реальные поля с документацией (в `Snake3D` реальный ответ уточнял PDF: `food.type`, `specialFood` как объект, распределение цен).

---

## Шаг 2. Зафиксировать спецификацию (SDD)
1. Создать/обновить доменную запись в `docs/domain/` (правила мира `DatsEscape`, формулы очков, тиковый цикл, видимость).
2. Обновить чеклист в [`docs/features/FE-013-datsescape-world-and-bot.md`](docs/features/FE-013-datsescape-world-and-bot.md).

---

## Шаг 3. Адаптер визуализатора (`lib/arena-visualizer/src/adapters/datsescape.rs`)
1. Заполнить [`DatsEscapeAdapter`](lib/arena-visualizer/src/adapters/datsescape.rs) (он уже зарегистрирован в `WorldAdapterRegistry`):
   - `http_poll_spec()`: метод (`Get` или `PostJson` с пустым опросом), дефолтный URL и `default_poll_ms` под rate-limit.
   - `try_normalize()`: распознавание сырого JSON ответа внешнего API -> `SnapshotEnvelope { game: "datsescape", tick, seed, world_state }`.
   - `handles_navigation()` + собственная камера наблюдателя (если нужна 3D-камера, переиспользовать подход с `VoxelBasis` + 3 передними гранями с проверкой знаковой площади `emit_quad` и 3D-туманом из [`adapters/snake3d.rs`](lib/arena-visualizer/src/adapters/snake3d.rs)).
   - Внутренний HUD (`egui::Area`): команда, очки, тик, `tickRemainMs`, список наших юнитов с фокусом, текущая цель, цена и `Nк/Mп`, ошибки `errors`.
   - Визуализация путей `bot_paths` (если присутствуют в локальном JSONL-логе бота) поверх сцены.
2. Визуализатор подключается к боту через **`Test` → `Source: JSONL`** (live tail), чтобы не расходовать HTTP rate-limit!

---

## Шаг 4. Реализовать бота (`bots/datsescape/`)
Корневой [`bot.py`](bots/datsescape/bot.py) — исполняемый entrypoint и переключатель `CHECKPOINT`. Код стратегии, planner и тесты лежат вместе в `bots/datsescape/bytadaniel_cp_N/`:
1. Проверить в [`bot.py`](bots/datsescape/bot.py):
   - `KeepAliveClient` (`http.client.HTTPSConnection`, `timeout=2.0s`) — не тратить время на новый TLS handshake в каждом тике.
   - `RateLimiter` — автоподстройка под `x-ratelimit-limit`, скользящее окно `1.02s`.
   - Упреждающий конвейер тиков: отправка заранее просчитанного хода в самом начале тика + уточнение при смене обстановки и запасе `tickRemainMs`.
   - `RoundManager` — автодетект конца/старта нового раунда и ротация выходного файла с префиксом `r<N>_<ts>_...`.
   - Потоковая запись в `--output` с сохранением `bot_paths` для визуализатора (не отправлять `bot_paths` на сервер!).
2. Реализовать planner выбранной версии, например [`bytadaniel_cp_1/planner.py`](bots/datsescape/bytadaniel_cp_1/planner.py):
   - Построить скрипт анализа по образцу [`scripts/analyze_snake3d_sample.py`](scripts/analyze_snake3d_sample.py) после первого записанного раунда и проверить реальное распределение очков и ресурсов.
   - Алгоритм планирования:
     - жёсткий бюджет времени на тик (например `< 50 ms`),
     - учёт всех препятствий, запретов разворота, краёв карты и запаса на 1 шаг до стены (от сетевых лагов),
     - многошаговый lookahead по цепочкам целей (`avg_points_per_step`) + привлекательность секторов,
     - оценка гонки с соперниками с учётом их вектора движения,
     - координация своих юнитов (очередь приоритетов по ценности/длине, уступка ближайшему, защита коридора маршрута).
3. Покрыть логику юнит-тестами рядом с checkpoint (`bots/datsescape/bytadaniel_cp_N/test_bot.py`) и прогнать бенчмарк скорости на реальном сэмпле.

---

## Шаг 5. Локальный клон сервера (`lib/arena-server/src/worlds/datsescape.rs`)
1. Заполнить [`DatsEscapeWorld`](lib/arena-server/src/worlds/datsescape.rs) точными правилами мира из документации (включая `restore_snapshot_json` для `Fork to Local`, `viewer`-фильтрацию видимости и сводку раунда).
2. Добавить/проверить API-маршруты в [`lib/arena-server/src/api/`](lib/arena-server/src/api/mod.rs), чтобы `bots/datsescape/bot.py` работал с локальным сервером 1-в-1 как с боевым.
3. Покрыть тестами в `lib/arena-server/tests/fe013_tests.rs`.

---

## Шаг 6. Быстрые команды запуска
- Локальный сервер `datsescape` (20 мин по умолчанию): `bash scripts/run_datsescape_game.sh`
- Бот `datsescape` (токен из `.env`): `bash scripts/run_datsescape_bot.sh` (или `local` для локального сервера)
- Визуализатор: `bash scripts/run_visualizer.sh`
