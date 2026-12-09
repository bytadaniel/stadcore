#!/usr/bin/env python3
"""Анализ распределения мандаринов, цен и конкуренции по JSONL-сэмплу Snake3D."""

from __future__ import annotations

import argparse
import json
from collections import defaultdict
from pathlib import Path


def manhattan(a: list[int], b: list[int]) -> int:
    return abs(a[0] - b[0]) + abs(a[1] - b[1]) + abs(a[2] - b[2])


def analyze(path: Path) -> None:
    ticks = 0
    turns: list[int] = []
    points_hist: list[int] = []
    food_pts: list[int] = []
    golden_count = 0
    suspicious_count = 0
    total_food_seen = 0
    map_size = [180, 180, 60]

    # Статистика по дистанции до центра (в бакетах по 20 ед.) и по секторам 30x30
    dist_buckets: dict[int, list[int]] = defaultdict(list)
    sector_stats: dict[tuple[int, int], dict[str, float]] = defaultdict(
        lambda: {"points": 0.0, "count": 0.0, "enemies": 0.0}
    )

    with path.open("r", encoding="utf-8") as f:
        for line in f:
            line = line.strip()
            if not line:
                continue
            obj = json.loads(line)
            if obj.get("type") == "tick" and "snapshot" in obj:
                snap = obj["snapshot"]
                state = snap.get("world_state", {})
            elif "mapSize" in obj and "snakes" in obj:
                state = obj
            else:
                continue

            ticks += 1
            map_size = state.get("mapSize", map_size)
            center = [map_size[0] // 2, map_size[1] // 2, map_size[2] // 2]
            turns.append(int(state.get("turn", ticks)))
            points_hist.append(int(state.get("points", 0)))

            special = state.get("specialFood") or {}
            golden_set = {tuple(c) for c in (special.get("golden") or ())}
            susp_set = {tuple(c) for c in (special.get("suspicious") or ())}

            for enemy in state.get("enemies") or ():
                if enemy.get("status") == "dead":
                    continue
                geom = enemy.get("geometry") or ()
                if geom:
                    eh = geom[0]
                    sec = (eh[0] // 30, eh[1] // 30)
                    sector_stats[sec]["enemies"] += 1.0

            for item in state.get("food") or ():
                c = item["c"]
                tc = tuple(c)
                pts = int(item.get("points", 0))
                total_food_seen += 1
                if tc in golden_set:
                    golden_count += 1
                if tc in susp_set:
                    suspicious_count += 1
                    continue
                if pts > 0:
                    food_pts.append(pts)
                    d_center = manhattan(c, center)
                    dist_buckets[(d_center // 25) * 25].append(pts)
                    sec = (c[0] // 30, c[1] // 30)
                    sector_stats[sec]["points"] += pts
                    sector_stats[sec]["count"] += 1.0

    if not ticks:
        print("В файле нет тиков Snake3D.")
        return

    print(f"=== Анализ {path.name} ===")
    print(
        f"Тиков: {ticks}, ходы: {min(turns)}..{max(turns)}, "
        f"mapSize={map_size}, очки: {points_hist[0]} -> {points_hist[-1]}"
    )
    if food_pts:
        sorted_pts = sorted(food_pts)
        avg_pts = sum(food_pts) / len(food_pts)
        med_pts = sorted_pts[len(sorted_pts) // 2]
        p90_pts = sorted_pts[int(len(sorted_pts) * 0.9)]
        print(
            f"Мандарины (обычные+золотые): наблюдений={len(food_pts)}, "
            f"golden={golden_count}, suspicious={suspicious_count} | "
            f"avg={avg_pts:.1f}, median={med_pts}, p90={p90_pts}, max={sorted_pts[-1]}"
        )

    print("\nЦена мандарина в зависимости от расстояния до центра:")
    for b in sorted(dist_buckets):
        vals = dist_buckets[b]
        print(f"  dist [{b:3d}..{b+24:3d}]: n={len(vals):6d}, avg_pts={sum(vals)/len(vals):6.2f}, max={max(vals)}")

    print("\nТоп-8 секторов 30x30 по среднему количеству очков за тик (учёт конкуренции):")
    ranked = []
    for sec, st in sector_stats.items():
        avg_sec_pts = st["points"] / ticks
        avg_cnt = st["count"] / ticks
        avg_en = st["enemies"] / ticks
        attract = avg_sec_pts / (1.0 + 0.6 * avg_en)
        ranked.append((attract, sec, avg_sec_pts, avg_cnt, avg_en))
    ranked.sort(reverse=True)
    for attract, sec, avg_sec_pts, avg_cnt, avg_en in ranked[:8]:
        print(
            f"  сектор {sec} (xy ~ [{sec[0]*30}..{sec[0]*30+29}, {sec[1]*30}..{sec[1]*30+29}]): "
            f"attract={attract:6.1f} | pts/tick={avg_sec_pts:6.1f}, food/tick={avg_cnt:4.1f}, enemies/tick={avg_en:4.2f}"
        )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description="Анализ сэмпла Snake3D")
    parser.add_argument(
        "sample",
        nargs="?",
        default="samples/recordings/snake3d_pybot.jsonl",
        help="Путь к .jsonl сэмплу",
    )
    analyze(Path(parser.parse_args().sample))
