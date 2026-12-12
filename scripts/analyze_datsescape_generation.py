#!/usr/bin/env python3
"""Stream real-game samples and summarize visible maze/spawn geometry.

Only one bounded aggregate is emitted. JSONL frames are decoded one at a time;
no raw frames, coordinates, or identifiers are written to the report.
"""
from __future__ import annotations

import argparse
from collections import Counter
import json
import math
from pathlib import Path


def analyze(paths: list[Path]) -> dict:
    spawn_rows = []
    radial = [Counter() for _ in range(100)]
    ball_frames = [0 for _ in range(100)]
    loot_radial = [0 for _ in range(100)]
    loot_types = Counter()
    unique_loot_positions = 0
    files = 0
    frames = 0
    invalid = 0
    for path in paths:
        files += 1
        first = None
        floors: set[tuple[int, int]] = set()
        walls: set[tuple[int, int]] = set()
        loot: set[tuple[int, int]] = set()
        typed_loot: dict[str, set[tuple[int, int]]] = {
            key: set() for key in ("coins", "cheese", "bags", "equipment")
        }
        with path.open(encoding="utf-8", errors="replace") as stream:
            for line in stream:
                try:
                    state = json.loads(line)
                except ValueError:
                    invalid += 1
                    continue
                if not isinstance(state, dict) or "turnNo" not in state:
                    continue
                frames += 1
                if first is None and state.get("size"):
                    first = state
                floors.update(tuple(p[:2]) for p in state.get("cells", []) if len(p) >= 2)
                walls.update(tuple(p[:2]) for p in state.get("walls", []) if len(p) >= 2)
                if state.get("size"):
                    sx, sy = state["size"]
                    cx, cy = sx / 2, sy / 2
                    radius = min(sx, sy) / 2
                    for trap in state.get("traps", []):
                        if trap.get("type") == "ball" and trap.get("position"):
                            p = trap["position"]
                            band = min(99, max(0, int(math.hypot(p[0] - cx, p[1] - cy) / radius * 100)))
                            ball_frames[band] += 1
                for key in ("coins", "cheese", "boots", "belts", "armors", "caps"):
                    for item in state.get(key, []):
                        p = item.get("position") if isinstance(item, dict) else item
                        if isinstance(p, (list, tuple)) and len(p) >= 2:
                            loot.add((p[0], p[1]))
                            kind = key if key in ("coins", "cheese") else "equipment"
                            typed_loot[kind].add((p[0], p[1]))
                for item in state.get("bags", []):
                    p = item.get("position") if isinstance(item, dict) else None
                    if isinstance(p, (list, tuple)) and len(p) >= 2:
                        position = (p[0], p[1])
                        loot.add(position)
                        typed_loot["bags"].add(position)
        if first is None:
            continue
        sx, sy = first["size"]
        cx, cy = sx / 2, sy / 2
        radius = min(sx, sy) / 2
        mice = first.get("mice", [])
        points = [m.get("position") for m in mice if m.get("position")]
        norm_radii = [math.hypot(p[0] - cx, p[1] - cy) / radius for p in points]
        if points:
            group_x = sum(p[0] for p in points) / len(points)
            group_y = sum(p[1] for p in points) / len(points)
            spawn_rows.append({
                "file": path.name,
                "size": [sx, sy],
                "mice": len(points),
                "unique_positions": len({tuple(p) for p in points}),
                "radius_ratio_min": min(norm_radii),
                "radius_ratio_max": max(norm_radii),
                "center_radius_ratio": math.hypot(group_x - cx, group_y - cy) / radius,
                "bbox_width": max(p[0] for p in points) - min(p[0] for p in points) + 1,
                "bbox_height": max(p[1] for p in points) - min(p[1] for p in points) + 1,
            })
        unique_loot_positions += len(loot)
        for kind, positions in typed_loot.items():
            loot_types[kind] += len(positions)
        for x, y in loot:
            ratio = math.hypot(x - cx, y - cy) / radius
            loot_radial[min(99, max(0, int(ratio * 100)))] += 1
        for point, kind in [(p, "floor") for p in floors] + [(p, "wall") for p in walls]:
            ratio = math.hypot(point[0] - cx, point[1] - cy) / radius
            bucket = min(99, max(0, int(ratio * 100)))
            radial[bucket][kind] += 1

    ratios = sorted(row["center_radius_ratio"] for row in spawn_rows)
    median = ratios[len(ratios) // 2] if ratios else None
    return {
        "files": files,
        "frames": frames,
        "invalid_lines": invalid,
        "spawn_samples": len(spawn_rows),
        "spawn_groups": spawn_rows,
        "spawn_center_radius_ratio_median": median,
        "unique_visible_loot_positions": unique_loot_positions,
        "unique_visible_loot_by_type": dict(sorted(loot_types.items())),
        "radial_observed_cells": [
            {
                "radius_band": f"{i:02d}-{i + 1:02d}%",
                "floor": cell["floor"],
                "wall": cell["wall"],
                "wall_fraction": cell["wall"] / (cell["floor"] + cell["wall"]),
                "ball_frames": ball_frames[i],
                "loot_positions": loot_radial[i],
            }
            for i, cell in enumerate(radial)
            if cell["floor"] + cell["wall"]
        ],
        "caveat": "Visible cells are partial and path-biased; samples across files may overlap. This is not a reconstruction of the hidden full map.",
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", nargs="?", type=Path, default=Path("logs/datsescape/datsescape-bot"))
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    paths = sorted(args.root.rglob("*.jsonl")) if args.root.is_dir() else [args.root]
    output = json.dumps(analyze(paths), ensure_ascii=False, indent=2)
    if args.output:
        args.output.write_text(output + "\n", encoding="utf-8")
    else:
        print(output)


if __name__ == "__main__":
    main()
