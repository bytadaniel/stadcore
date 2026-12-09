# FE-009: Абстракция `WorldAdapter` и адаптер под Snake3D API (`DatsNewWay`)

## Контекст
Ядро визуализатора (`source.rs`, `renderer.rs`, `timeline.rs`, `main.rs`) должно оставаться полностью независимым от конкретных игр (по аналогии с `WorldModule` / `WorldRegistry` в `arena-server`).

Чтобы подключить `Snake3D API` (`https://games.datsteam.dev`, `POST /api/move`) — а в дальнейшем и `DatsEscape` — без зашивания правил или URL в общее ядро визуализатора, вводится трейт `WorldAdapter` и реестр `WorldAdapterRegistry` (`lib/arena-visualizer/src/adapters/`).

## Задачи (чеклист)
- [x] **FE-009.1:** Ввести `WorldAdapter`, `HttpPollSpec` и `WorldAdapterRegistry` в `lib/arena-visualizer/src/adapters/mod.rs` (методы: `id`, `http_poll_spec`, `try_normalize`, `initial_camera`, `render`).
- [x] **FE-009.2:** Вынести референсные адаптеры `grid-demo` (`adapters/grid_demo.rs`) и `datsmagic-lite` (`adapters/datsmagic_lite.rs`) из `renderer.rs` и `main.rs` в `adapters/`.
- [x] **FE-009.3:** Реализовать изолированный адаптер `Snake3DAdapter` (`adapters/snake3d.rs`):
  - `http_poll_spec`: `POST` с телом `{"snakes":[]}`, `Content-Type: application/json`, `Accept-Encoding: gzip, deflate`, `X-Auth-Token`.
  - `try_normalize`: детект сырого `dto.MoveResponse` (`mapSize` + `snakes` + `turn`) → `SnapshotEnvelope` (`game = "snake3d"`, `tick = turn`, `seed = name`).
  - `initial_camera`: центрирование по `mapSize[0..2]`.
  - `render`: проекция XY + высота Z, сектора `30×30`, `fences`, `food`/`specialFood`, `enemies`, `snakes`, HUD.
- [x] **FE-009.4:** Очистить `source.rs`, `renderer.rs` и `main.rs` от упоминаний конкретных игр: `ComboBox` миров строится из `WorldAdapterRegistry`, `HttpPollSource` получает `HttpPollSpec` параметром, `TestHttp`/`ProdHttp` берут URL из `ARENA_TEST_URL`/`ARENA_PROD_URL` или дефолтного `HttpPollSpec`.
- [x] **FE-009.5:** Покрыть `WorldAdapterRegistry`, `Snake3DAdapter` и `HttpPollSource` (`HttpPollSpec::PostJson`) тестами в `lib/arena-visualizer/tests/fe009_tests.rs`.

## Критерии приёмки
- В `source.rs`, `renderer.rs` и `main.rs` нет хардкода логики `snake3d`, `grid-demo` или `datsmagic-lite`.
- Добавление новой игры в визуализатор сводится к созданию одного файла в `src/adapters/` и регистрации его в `WorldAdapterRegistry::with_defaults()`.
- `cargo fmt -- --check`, `cargo clippy --offline --all-targets -- -D warnings` и `cargo test --offline` проходят без ошибок.
