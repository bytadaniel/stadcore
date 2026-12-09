# StadCore

Переиспользуемое ядро игрового сервера и визуализатора на Rust для быстрой интеграции с геймтонами (включая **DatsEscape**), записи сэмплов состояния мира и локальных ночных прогонов.

## Структура

```text
lib/arena-server/       Абстрактный сервер арены на Rust (Tokio + Axum) с подключаемыми мирами
lib/arena-visualizer/   Независимый нативный визуализатор (Rust / egui) для WS и сэмплов
docs/                   Спецификации (SDD): ADR, DR-*, FE-*
scripts/                Скрипты локального запуска
samples/                Сэмплы состояния мира (.jsonl)
docker-compose.yaml     Запуск arena-server в контейнере
```

## Быстрый старт (локально)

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

API будет доступно на `http://127.0.0.1:8080`, а каталог `./samples` монтируется в `/app/samples`.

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
