# StadCore

Переиспользуемое ядро игрового сервера и визуализатора на Rust для быстрой интеграции с геймтонами (включая **DatsEscape**), записи сэмплов состояния мира и локальных ночных прогонов.

## Структура

```text
lib/arena-server/       Абстрактный сервер арены на Rust (Tokio + Axum) с подключаемыми мирами
lib/arena-visualizer/   Независимый нативный визуализатор (Rust / egui) для WS и сэмплов
docs/                   Спецификации (SDD): ADR, DR-*, FE-*
scripts/                Скрипты локального запуска
console/                Консоль и боты (отдельный подмодуль)
samples/                Сэмплы состояния мира (.jsonl)
docker-compose.yaml     Запуск arena-server в контейнере
```

## Быстрый старт (локально)

### StadEscape — локальная версия DatsEscape

Профиль `stadescape`: карта 900×900, 900 ходов за 20 минут, лабиринт,
спавны, ловушки, ресурсы, бой и обзор. [Контракт и ограничения](docs/features/FE-016-datsescape-compatible-local-server.md),
[сохранённая OpenAPI-схема](docs/contracts/datsescape-openapi.yml).

Запусти сервер и в другом терминале бота:

```bash
bash scripts/run_stadescape_game.sh
bash scripts/run_stadescape_bot.sh
```

Адрес сервера — `http://127.0.0.1:8081`. Новый раунд запускается перезапуском
или `POST /api/v1/admin/reset`. Seed: `STADESCAPE_SEED`; ускорение:
`ARENA_TICK_MS`. Оставь `ARENA_TICK_MS` пустым для 900 ходов / 1200 секунд.
Серверные сэмплы и записи бота разделены: `logs/stadescape/server/`
и `logs/stadescape/bot/`. Оригинальные логи DatsEscape не затрагиваются.

В консоли вручную создай world со slug `stadescape` и `script_path`
`console/bots/datsescape/bot.py`, затем отдельный host локального сервера.
Для ботов в Docker host — `http://host.docker.internal:8081`, для процессов
на хосте — `http://127.0.0.1:8081`. При необходимости разрешить доступ
контейнеров к нативному серверу задай `STADESCAPE_BIND=0.0.0.0:8081`.
Ядро консоли не создаёт этот мир и не подменяет его slug.
Текущий алгоритм хранится в `console/bots/datsescape/bytadaniel_cp_1/`
(entrypoint, planner и тесты). Чтобы выбрать другой checkpoint, поменяй
`CHECKPOINT` в корневом `console/bots/datsescape/bot.py`; headless-симулятор
загрузит planner из того же каталога. В корне каталога бота находится только
исполняемый `bot.py`.
У Image визуализатора укажи Entrypoint
`console/visualizers/datsescape/visualizer.py` и Extra Arguments
`--logs-dir logs/stadescape`. Для dashboard и scheduler также нужен явный
Entrypoint существующей реализации DatsEscape —
[настройка сервисов для нового мира](console/README.md#сервисы-для-мира-с-произвольным-slug).

Каждый новый токен регистрирует отдельную команду при первом `GET /api/arena`.
Противники появляются при подключении других клиентов. Второй бот с
отдельными токеном и каталогом логов:

```bash
STADESCAPE_TOKEN=opponent \
STADESCAPE_BOT_OUTPUT=logs/stadescape/opponent/record.jsonl \
  bash scripts/run_stadescape_bot.sh
```

Проверки совместимости запускают два планировщика на полный раунд или
настоящий `bot.py` через временный HTTP-сервер:

```bash
cargo build --offline --manifest-path lib/arena-server/Cargo.toml --bins
python3 scripts/verify_stadescape.py headless
python3 scripts/verify_stadescape.py http
```

### 1. Запуск `arena-server`

Посмотреть доступные встроенные миры:

```bash
cargo run --manifest-path lib/arena-server/Cargo.toml -- --list-games
# echo, grid-demo, datsmagic-lite
```

Запустить сервер с выбранным миром (`datsmagic-lite` или `grid-demo`), фиксированным `seed`, авто-стартом и записью сэмплов:

```bash
cargo run --manifest-path lib/arena-server/Cargo.toml -- \
  --game datsmagic-lite \
  --seed my-seed-42 \
  --tick-ms 200 \
  --auto-start \
  --record-samples ./samples/recordings
```

> Если запустить без `--auto-start`, сервер стартует в фазе `Lobby` и ждёт `POST /api/v1/admin/start`.

### 2. Проверка HTTP API

```bash
# Статус сервера, игры и фазы
curl http://127.0.0.1:8080/health

# Войти игроком
curl -X POST http://127.0.0.1:8080/api/v1/lobby/join \
  -H "X-Auth-Token: bot-1"

# Отправить команду (datsmagic-lite: {"ax": 100.0, "ay": 40.0}; grid-demo: {"dx": 1, "dy": 0})
curl -X POST http://127.0.0.1:8080/api/v1/move \
  -H "X-Auth-Token: bot-1" \
  -H "Content-Type: application/json" \
  -d '{"ax": 100.0, "ay": 40.0}'

# Получить полное состояние (поддерживается gzip при Accept-Encoding: gzip)
curl --compressed http://127.0.0.1:8080/api/v1/state
```

Управление жизненным циклом раунда:

```bash
curl -X POST http://127.0.0.1:8080/api/v1/admin/start
curl -X POST http://127.0.0.1:8080/api/v1/admin/stop
curl -X POST http://127.0.0.1:8080/api/v1/admin/reset \
  -H "Content-Type: application/json" \
  -d '{"seed": "new-seed"}'
```

### 3. Запуск визуализатора

**Живое подключение к серверу (`ws://127.0.0.1:8080/stream/visualizer`):**

```bash
./scripts/run_visualizer.sh
```

**Оффлайн-воспроизведение сэмпла (с паузой, шагами и перемоткой):**

```bash
./scripts/run_visualizer.sh --sample ./samples/recordings/<имя_файла>.jsonl
```

**Проигрывание сэмпла через сервер по WebSocket:**

```bash
cargo run --manifest-path lib/arena-server/Cargo.toml -- \
  --replay ./samples/recordings/<имя_файла>.jsonl \
  --tick-ms 200
```

## Запуск через Docker Compose

```bash
cp .env.example .env
ARENA_GAME=grid-demo ARENA_SEED=docker-seed ARENA_AUTO_START=true docker compose up --build
```

API будет доступно на `http://127.0.0.1:8081`. Каталоги `./samples` и `./logs`
монтируются в контейнер. По умолчанию Compose запускает `stadescape`;
`ARENA_GAME` позволяет выбрать другой встроенный мир.
В существующем `.env` для локального профиля укажи `ARENA_GAME=stadescape`,
`ARENA_ROUND_SECONDS=1200` и очисти `ARENA_TICK_MS`, если там осталось
старое значение `1000` или `200`.

## Проверки

```bash
cargo fmt --manifest-path lib/arena-server/Cargo.toml --check
cargo clippy --manifest-path lib/arena-server/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path lib/arena-server/Cargo.toml

cargo fmt --manifest-path lib/arena-visualizer/Cargo.toml --check
cargo clippy --manifest-path lib/arena-visualizer/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path lib/arena-visualizer/Cargo.toml
```

## Документация

- [`AGENTS.md`](AGENTS.md) — правила работы и SDD-процесс.
- [`docs/README.md`](docs/README.md) — индекс `ADR`, `DR-*` и `FE-*`.

## Сравнение образов ботов

```bash
cargo run --manifest-path lib/arena-server/Cargo.toml --bin arena-simulator -- \
  --world stadescape --bot console/bots/datsescape=10 \
  --epochs 10 --seed eval-01
```

`--bot` принимает путь к каталогу бота (или к `bot.py`) и число копий. Для
нескольких реализаций повторите параметр с путём к каждому каталогу. Также
поддерживается `--image ID=COUNT` для запуска профилей из базы консоли. Число после `=` —
количество инстансов в каждом лобби. Итоги и распределение по образам
сохраняются в Markdown-отчёт под `reports/`; для каждого игрока каждой эпохи
пишется отдельный replay JSONL из общего сжатого архива серверных тиков в
`samples/recordings/arena-simulator/`. Там же сохраняется архив лучшей эпохи.
В терминал пишутся длительности этапов для каждого игрового тика.
Планировщики работают в ограниченном пуле; для настройки параллелизма можно
добавить `--workers 16`.
