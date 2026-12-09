# FE-010: Выбор источника (`HTTP` / `JSONL Tail`) для сред `Test` и `Prod`

## Контекст
Внешние среды (`Test`, `Prod`) имеют жёсткий rate-limit (например, `3 req/s` в `Snake3D API`). Когда основной бот игрока уже опрашивает/управляет игрой и расходует лимит, визуализатору не нужно тратить квоту на дополнительный HTTP-поллинг — достаточно читать в реальном времени `.jsonl`-поток, куда бот дописывает ответы сервера.

## Задачи (чеклист)
- [x] **FE-010.1:** В `lib/arena-visualizer/src/source.rs` добавить `RemoteSourceMode` (`Http`, `JsonlTail`) в `HostProfile` и обновить подписи хостов (`Local`, `Test`, `Prod`, `File`).
- [x] **FE-010.2:** Реализовать `SampleTailSource` (`StateSource`), который отслеживает `.jsonl`-файл в реальном времени (tail по offset завершённых строк, переоткрытие при truncation/ротации) и принимает как `{"type":"tick","snapshot":...}`, так и сырые JSON-ответы API (через `WorldAdapterRegistry::normalize_json`).
- [x] **FE-010.3:** Пересмотреть верхний HUD в `lib/arena-visualizer/src/main.rs`:
  - Для `Test` и `Prod` добавить переключатель `Source: HTTP | JSONL`.
  - В режиме `HTTP` показывать `URL`, `Token`, `Poll(ms)`.
  - В режиме `JSONL` показывать путь к файлу (`Файл`) и быстрый выбор доступных `.jsonl`-файлов из `samples/recordings/` и `tmp/`.
- [x] **FE-010.4:** Покрыть `SampleTailSource` (дописывание строк в реальном времени, сырой JSON и `SampleLine::Tick`, truncation) тестами в `lib/arena-visualizer/tests/fe010_tests.rs`.

## Критерии приёмки
- В режиме `Test` / `Prod` → `JSONL` визуализатор не делает HTTP-запросов, а плавно получает новые тики по мере дописывания файла ботом, сохраняя поддержку `Live` / `Pause` / `Rewind ±Δt`.
- `cargo fmt -- --check`, `cargo clippy --offline --all-targets -- -D warnings` и `cargo test --offline` проходят без ошибок.
