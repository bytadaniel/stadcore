#!/usr/bin/env python3
"""Stream JSONL logs; print bounded aggregates, never dump complete frames or tokens."""
from __future__ import annotations
import argparse
from collections import Counter, defaultdict
import json
from pathlib import Path
import re


def analyze(paths):
    fields, reasons, actions, traps, equipment_types = (Counter() for _ in range(5))
    shapes = defaultdict(Counter)
    files = []
    for path in paths:
        floor, walls, loot, seen_turns = set(), set(), set(), set()
        frames, invalid = 0, 0
        squad_sizes = Counter()
        size = None
        for line in path.open(encoding="utf-8", errors="replace"):
            try:
                state = json.loads(line)
            except ValueError:
                invalid += 1
                continue
            if not isinstance(state, dict) or "turnNo" not in state:
                continue
            frames += 1
            squad_sizes[len(state.get("mice", []))] += 1
            seen_turns.add(state["turnNo"])
            fields.update(k for k in state if not k.startswith("bot_"))
            size = state.get("size", size)
            floor.update(tuple(c[:2]) for c in state.get("cells", []))
            walls.update(tuple(c[:2]) for c in state.get("walls", []))
            for key in ("coins", "cheese"):
                loot.update(tuple(c[:2]) for c in state.get(key, []))
            for key in ("mice", "enemy", "moves", "bags", "traps", "trapEvents"):
                for item in state.get(key, []):
                    if not isinstance(item, dict):
                        continue
                    shapes[key].update(item.keys())
                    if key == "moves":
                        reasons.update([item.get("reason", "complete")])
                        actions.update([item.get("action", "unknown")])
                    if key == "trapEvents":
                        traps.update([item.get("type", "unknown")])
                    if key == "mice":
                        equipment_types.update(type(v).__name__ for v in item.get("equipment", {}).values())
        files.append({"file": str(path), "frames": frames, "invalid_lines": invalid,
                      "turn_range": [min(seen_turns), max(seen_turns)] if seen_turns else [],
                      "unique_turns": len(seen_turns), "size": size,
                      "squad_sizes": dict(sorted(squad_sizes.items())),
                      "observed_floor": len(floor), "observed_wall": len(walls),
                      "observed_loot_positions": len(loot)})
    runtime_errors = Counter()
    for directory in sorted({p.parent for p in paths}):
        for path in directory.glob("*.log"):
            for line in path.open(encoding="utf-8", errors="replace"):
                if "HTTP " in line or "errs=[" in line and "errs=[]" not in line:
                    msg = re.sub(r"[0-9a-f]{8}-[0-9a-f-]{20,}", "<id>", line.strip())
                    msg = re.sub(r"\d+", "#", msg)
                    runtime_errors[msg[:200]] += 1
    return {"files": files, "frames": sum(f["frames"] for f in files), "fields": fields,
            "shapes": dict(shapes), "move_reasons": reasons, "move_actions": actions,
            "trap_events": traps, "equipment_types": equipment_types,
            "runtime_error_patterns": runtime_errors.most_common(12),
            "limits": "Only observed cells. Partial vision cannot identify the private generator or unseen trap density."}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", nargs="?", type=Path, default=Path("logs/datsescape"))
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    paths = sorted(args.root.rglob("*.jsonl")) if args.root.is_dir() else [args.root]
    result = analyze(paths)
    text = json.dumps(result, ensure_ascii=False, indent=2)
    if args.output:
        args.output.write_text(text + "\n", encoding="utf-8")
    else:
        print(text)


if __name__ == "__main__":
    main()
