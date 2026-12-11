#!/usr/bin/env python3
"""Быстрый безголовый бенчмарк / турнир нескольких реализаций бота Snake3D."""

from __future__ import annotations

import argparse
import importlib.util
import json
import os
import subprocess
import sys
import time
from pathlib import Path
from typing import Any, Callable

ROOT_DIR = Path(__file__).resolve().parent.parent
SNAKE3D_BOT_DIR = ROOT_DIR / "console" / "bots" / "snake3d"
if str(SNAKE3D_BOT_DIR) not in sys.path:
    sys.path.insert(0, str(SNAKE3D_BOT_DIR))

from pathfinder import Vec3, allowed_directions, in_bounds, manhattan, plan_moves  # noqa: E402

StrategyFn = Callable[[dict[str, Any], dict[str, Vec3]], list[dict[str, Any]]]


def _greedy_1step_strategy(
    state: dict[str, Any],
    _prev_targets: dict[str, Vec3],
) -> list[dict[str, Any]]:
    """Простая бейзлайн-стратегия: ближайший безопасный мандарин по прямой."""
    ms = tuple(int(x) for x in (state.get("mapSize") or [180, 180, 60]))
    map_size: Vec3 = (ms[0], ms[1], ms[2])
    blocked: set[Vec3] = {tuple(int(x) for x in f) for f in (state.get("fences") or ())}
    for e in state.get("enemies") or ():
        if e.get("status") != "dead":
            for seg in e.get("geometry") or ():
                blocked.add(tuple(int(x) for x in seg))
    for s in state.get("snakes") or ():
        if s.get("status") != "dead":
            for seg in s.get("geometry") or ():
                blocked.add(tuple(int(x) for x in seg))

    susp = {
        tuple(int(x) for x in c)
        for c in ((state.get("specialFood") or {}).get("suspicious") or ())
    }
    foods = [
        tuple(int(x) for x in item["c"])
        for item in (state.get("food") or ())
        if tuple(int(x) for x in item["c"]) not in susp
    ]

    cmds: list[dict[str, Any]] = []
    for s in state.get("snakes") or ():
        if s.get("status") != "alive" or not s.get("geometry"):
            continue
        head = tuple(int(x) for x in s["geometry"][0])
        dirs = allowed_directions(s)
        valid = [
            d
            for d in dirs
            if in_bounds((head[0] + d[0], head[1] + d[1], head[2] + d[2]), map_size)
            and (head[0] + d[0], head[1] + d[1], head[2] + d[2]) not in blocked
        ]
        if not valid:
            continue
        goal = min(foods, key=lambda f: manhattan(head, f)) if foods else (90, 90, 30)
        best_d = min(
            valid,
            key=lambda d: manhattan((head[0] + d[0], head[1] + d[1], head[2] + d[2]), goal),
        )
        blocked.add((head[0] + best_d[0], head[1] + best_d[1], head[2] + best_d[2]))
        cmds.append({"id": s["id"], "direction": list(best_d)})
    return cmds


def _preset_strategy(preset: str) -> StrategyFn | None:
    if preset == "default":
        return lambda st, prev: plan_moves(st, prev, collect_suspicious_radius=0)
    if preset == "suspicious_r12":
        return lambda st, prev: plan_moves(st, prev, collect_suspicious_radius=12)
    if preset == "suspicious_r20":
        return lambda st, prev: plan_moves(st, prev, collect_suspicious_radius=20)
    if preset == "greedy_1step":
        return _greedy_1step_strategy
    return None


def load_strategy(spec: str) -> tuple[str, StrategyFn]:
    if "=" in spec:
        name, rhs = spec.split("=", 1)
        preset_fn = _preset_strategy(rhs)
        if preset_fn is not None:
            return name, preset_fn
        p = Path(rhs)
        mod_spec = importlib.util.spec_from_file_location(f"strat_{name}", p)
        if mod_spec is None or mod_spec.loader is None:
            raise ValueError(f"Не удалось загрузить модуль {p}")
        mod = importlib.util.module_from_spec(mod_spec)
        mod_spec.loader.exec_module(mod)
        fn = getattr(mod, "plan_moves")
        return name, lambda st, prev: fn(st, prev)

    preset_fn = _preset_strategy(spec)
    if preset_fn is not None:
        return spec, preset_fn
    raise ValueError(f"Неизвестный пресет стратегии: {spec}")


def ensure_headless_binary(target_dir: str | None) -> Path:
    cmd = [
        "cargo",
        "build",
        "--manifest-path",
        str(ROOT_DIR / "lib" / "arena-server" / "Cargo.toml"),
        "--offline",
        "--release",
        "--bin",
        "headless_sim",
    ]
    if target_dir:
        cmd.extend(["--target-dir", target_dir])
    subprocess.run(cmd, check=True)
    base = Path(target_dir) if target_dir else (ROOT_DIR / "lib" / "arena-server" / "target")
    return base / "release" / "headless_sim"


def run_match(
    bin_path: Path,
    seed: str,
    ticks: int,
    strategies: list[tuple[str, StrategyFn]],
    record_jsonl: Path | None,
) -> dict[str, Any]:
    players_arg = ",".join(name for name, _ in strategies)
    cmd = [
        str(bin_path),
        "--game",
        "snake3d",
        "--seed",
        seed,
        "--ticks",
        str(ticks),
        "--dt-ms",
        "1000",
        "--players",
        players_arg,
    ]
    if record_jsonl is not None:
        record_jsonl.parent.mkdir(parents=True, exist_ok=True)
        cmd.extend(["--record-jsonl", str(record_jsonl)])

    proc = subprocess.Popen(
        cmd,
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        text=True,
        bufsize=1,
    )
    assert proc.stdin is not None and proc.stdout is not None

    prev_targets: dict[str, dict[str, Vec3]] = {name: {} for name, _ in strategies}
    calc_totals_ms: dict[str, float] = {name: 0.0 for name, _ in strategies}
    calc_counts: dict[str, int] = {name: 0 for name, _ in strategies}
    summary_msg: dict[str, Any] = {}

    for line in proc.stdout:
        msg = json.loads(line)
        if msg.get("type") == "tick":
            views = msg["views"]
            cmds_out: dict[str, Any] = {}
            for name, fn in strategies:
                t0 = time.monotonic()
                snakes_cmds = fn(views[name], prev_targets[name])
                calc_totals_ms[name] += (time.monotonic() - t0) * 1000.0
                calc_counts[name] += 1
                cmds_out[name] = {"snakes": snakes_cmds}
            proc.stdin.write(json.dumps({"commands": cmds_out}) + "\n")
            proc.stdin.flush()
        elif msg.get("type") == "summary":
            summary_msg = msg
            break

    proc.wait()
    if proc.returncode != 0:
        raise RuntimeError(f"headless_sim exited with code {proc.returncode}")

    return {
        "summary": summary_msg,
        "avg_calc_ms": {
            name: calc_totals_ms[name] / max(1, calc_counts[name]) for name, _ in strategies
        },
    }


def main() -> None:
    parser = argparse.ArgumentParser(description="Безголовый бенчмарк стратегий Snake3D")
    parser.add_argument(
        "--strategies",
        default="greedy_1step,default,suspicious_r12,suspicious_r20",
        help="Список стратегий через запятую (пресеты или name=path/to/planner.py)",
    )
    parser.add_argument("--mode", choices=("solo", "arena"), default="arena")
    parser.add_argument("--seeds", default="bench-1,bench-2", help="Сиды через запятую")
    parser.add_argument("--ticks", type=int, default=400, help="Тиков на прогон")
    parser.add_argument("--record-dir", default="", help="Папка для сохранения JSONL-реплеев")
    parser.add_argument("--target-dir", default="", help="Кастомный cargo --target-dir")
    parser.add_argument("--background", action="store_true", help="Запустить в фоне с логом в tmp/")
    args = parser.parse_args()

    if args.background:
        ts = time.strftime("%Y%m%d_%H%M%S")
        log_path = ROOT_DIR / "tmp" / f"headless_bench_{ts}.log"
        log_path.parent.mkdir(parents=True, exist_ok=True)
        child_args = [sys.executable, __file__] + [a for a in sys.argv[1:] if a != "--background"]
        with log_path.open("w", encoding="utf-8") as lf:
            p = subprocess.Popen(
                child_args,
                stdout=lf,
                stderr=subprocess.STDOUT,
                start_new_session=True,
            )
        print(f"Started background benchmark PID={p.pid} -> {log_path}")
        return

    strategies = [load_strategy(s.strip()) for s in args.strategies.split(",") if s.strip()]
    seeds = [s.strip() for s in args.seeds.split(",") if s.strip()]
    bin_path = ensure_headless_binary(args.target_dir or None)
    record_dir = Path(args.record_dir) if args.record_dir else None

    agg_scores: dict[str, list[int]] = {name: [] for name, _ in strategies}
    agg_deaths: dict[str, list[int]] = {name: [] for name, _ in strategies}
    agg_calc: dict[str, list[float]] = {name: [] for name, _ in strategies}
    tps_list: list[float] = []

    for seed in seeds:
        if args.mode == "arena":
            rec = (record_dir / f"arena_{seed}.jsonl") if record_dir else None
            res = run_match(bin_path, seed, args.ticks, strategies, rec)
            s = res["summary"]
            tps_list.append(float(s.get("ticks_per_sec", 0.0)))
            scores = s["summary"]["scores"]
            deaths = s["summary"]["deaths"]
            for name, _ in strategies:
                agg_scores[name].append(int(scores.get(name, 0)))
                agg_deaths[name].append(int(deaths.get(name, 0)))
                agg_calc[name].append(res["avg_calc_ms"][name])
        else:
            for name, fn in strategies:
                rec = (record_dir / f"solo_{seed}_{name}.jsonl") if record_dir else None
                res = run_match(bin_path, seed, args.ticks, [(name, fn)], rec)
                s = res["summary"]
                tps_list.append(float(s.get("ticks_per_sec", 0.0)))
                agg_scores[name].append(int(s["summary"]["scores"].get(name, 0)))
                agg_deaths[name].append(int(s["summary"]["deaths"].get(name, 0)))
                agg_calc[name].append(res["avg_calc_ms"][name])

    avg_tps = sum(tps_list) / max(1, len(tps_list))
    print(f"\n=== Headless Benchmark ({args.mode}, ticks={args.ticks}, seeds={len(seeds)}, speed={avg_tps:.1f} ticks/s) ===")
    print(f"{'Strategy':<20} | {'Avg Pts':>10} | {'Min..Max Pts':>15} | {'Avg Deaths':>10} | {'Calc ms':>8}")
    print("-" * 74)
    ranked = sorted(
        strategies,
        key=lambda item: sum(agg_scores[item[0]]) / max(1, len(agg_scores[item[0]])),
        reverse=True,
    )
    for name, _ in ranked:
        sc = agg_scores[name]
        dt = agg_deaths[name]
        cl = agg_calc[name]
        avg_sc = sum(sc) / len(sc)
        avg_dt = sum(dt) / len(dt)
        avg_cl = sum(cl) / len(cl)
        print(
            f"{name:<20} | {avg_sc:10.1f} | {f'{min(sc)}..{max(sc)}':>15} | {avg_dt:10.2f} | {avg_cl:8.2f}"
        )


if __name__ == "__main__":
    main()
