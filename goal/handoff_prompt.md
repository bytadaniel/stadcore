# Handoff Prompt: DatsEscape `bytadaniel_cp_2` Optimization

Ты продолжаешь работу над экспериментальным ботом `console/bots/datsescape/bytadaniel_cp_2` в репозитории `stad_core` (`/Users/d.byta/Documents/Code/dats/stad_core`).

## Цель

Создать и итеративно прокачать `console/bots/datsescape/bytadaniel_cp_2` (с нуля, независимо от `cp_1`), чтобы он уверенно побеждал `bytadaniel_cp_1` и `ivlvv_cp_1` по метрикам:

1. Скорость дохода до выхода (`5x5` эвакуация в центре карты, например `(450, 450)`).
2. Минимум смертей по пути к выходу.
3. Минимум попаданий в ловушки (`pit`, `teleport`, `ball`).
4. Максимум выживаемости при столкновениях с врагами.
5. Грамотное использование лута (`cheese` для хила, экипировка).
6. Больше золота (`coins`) на эвакуации.
7. Выше итоговый `Счёт` и место (`150` при `0` эвакуаций — плохо).

## Окружение и команды

- Сборка симулятора (уже с новым флагом `--cluster-spawns`):
  ```bash
  cargo build --manifest-path lib/arena-server/Cargo.toml --offline --target-dir /tmp/stad_target --bin arena-simulator
  ```
- Запуск бенчмарка (3 эпохи параллельно, плотные спавны для конкуренции):
  ```bash
  /tmp/stad_target/debug/arena-simulator \
    --world stadescape \
    --bot console/bots/datsescape/bytadaniel_cp_1=1 \
    --bot console/bots/datsescape/ivlvv_cp_1=1 \
    --bot console/bots/datsescape/bytadaniel_cp_2=1 \
    --epochs 3 --workers 3 --seed 12345 --cluster-spawns
  ```
- Анализ логов (НЕ читать `.jsonl` в контекст, только через скрипт):
  - Скрипт: `/tmp/analyze_sim.py`
  - После анализа обязательно удалять `samples/recordings/arena-simulator/*.jsonl` и `*.jsonl.gz`.
- Отчёты симулятора пишутся в `reports/arena-simulator-*.md`.
- Лог экспериментов (таблицы + диффы): `goal/cp2_experiments.md`.

## Правила

- **НЕ коммитить и НЕ пушить** (`git commit` / `git push` запрещены).
- Формат ответа бота из `plan_moves_with_paths(state, memory)`: `({"mice": commands}, paths_out)`.
- Поля `state` в API: `turnNo`, `mapSize`, `cells`, `walls`, `mice` (`id`, `position`, `hp`, `cheese`, `coins`, `speed`), `enemy`, `traps`, `balls`, `coins`, `cheese`, `evacuation`.

## Текущее состояние

- `bytadaniel_cp_2/bot.py` скопирован из `bytadaniel_cp_1/bot.py`.
- `bytadaniel_cp_2/planner.py` — Iter 2 (исправлены ключи API `position`/`mapSize`/`cells`/`enemy`, A* по известным+неизвестным клеткам, избегание шаров/врагов/ям, ограничение шага до первой неизвестной клетки).
- Следующий шаг: проверить результаты Iter 2 в `reports/`, пересобрать `arena-simulator` с `--cluster-spawns`, и продолжать итерации до явного лидерства `bytadaniel_cp_2` по эвакуациям, золоту, выживаемости и счёту.
