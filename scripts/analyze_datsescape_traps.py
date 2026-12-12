#!/usr/bin/env python3
"""Stream partial arena logs and measure hazards on reconstructed walked cells."""
from __future__ import annotations

import argparse
from collections import Counter, defaultdict
import json
import math
from pathlib import Path


def point(value):
    return tuple(value) if isinstance(value, (list, tuple)) and len(value) == 2 else None


def trace(previous, state, move):
    """Return executed path only when consecutive frames and telemetry agree."""
    if not previous or previous.get("roundId") != state.get("roundId"):
        return None
    if state["turnNo"] != previous["turnNo"] + 1:
        return None
    mid = move.get("mouseId")
    start = next((point(m["position"]) for m in previous.get("mice", []) if m["id"] == mid), None)
    path = [point(p) for p in previous.get("bot_paths", {}).get(mid, [])]
    if not start or not path or any(p is None for p in path):
        return None
    if path[0] == start:
        path = path[1:]
    # Dash telemetry contains the target marker; requested excludes that marker.
    requested, steps = move.get("requested", 0), move.get("steps", 0)
    if requested != len(path) - (move.get("action") == "dash") or not 0 <= steps <= requested:
        return None
    walked = path[:steps]
    if any(abs(a[0] - b[0]) + abs(a[1] - b[1]) != 1 for a, b in zip([start] + walked, walked)):
        return None
    # Teleport's reported position is the DESTINATION, not the trap cell.
    if move.get("reason") != "teleport" and point(move.get("position")) != (walked[-1] if walked else start):
        return None
    return start, walked


def analyze(paths):
    worlds = defaultdict(lambda: {"visited": set(), "pit": set(), "teleport": set(),
                                  "floor": set(), "walls": set(), "size": None,
                                  "events": Counter(), "steps": 0, "matched": 0})
    seen = set()
    counts = Counter()
    ball_frames = Counter()
    for path in paths:
        previous = None
        with path.open(encoding="utf-8", errors="replace") as stream:
            for line in stream:
                try:
                    state = json.loads(line)
                except ValueError:
                    counts["invalid_lines"] += 1
                    continue
                if not isinstance(state, dict) or "turnNo" not in state:
                    continue
                counts["frames"] += 1
                rid = state["roundId"]
                w = worlds[rid]
                w["size"] = state.get("size", w["size"])
                w["floor"].update(map(tuple, state.get("cells", [])))
                w["walls"].update(map(tuple, state.get("walls", [])))
                # Deduplicate snapshots across files/round polling.
                key = (rid, state["turnNo"], tuple(sorted(m["id"] for m in state.get("mice", []))))
                if key not in seen:
                    seen.add(key)
                    ball_frames["visible_floor_cell_frames"] += len(state.get("cells", []))
                    ball_frames["visible_ball_frames"] += sum(t.get("type") == "ball" for t in state.get("traps", []))
                    for move in state.get("moves", []):
                        reason = move.get("reason")
                        if reason in ("trap", "teleport"):
                            counts[reason + "_events"] += 1
                        if move.get("action") not in ("move", "dash"):
                            continue
                        reconstructed = trace(previous, state, move)
                        if reconstructed is None:
                            counts["unmatched_moves"] += 1
                            continue
                        start, walked = reconstructed
                        w["matched"] += 1
                        w["steps"] += len(walked)
                        w["visited"].update([start] + walked)
                        if reason in ("trap", "teleport"):
                            kind = "pit" if reason == "trap" else "teleport"
                            w[kind].add(walked[-1] if walked else start)
                            w["events"][kind] += 1
                previous = state
    results = []
    total = Counter()
    bands = defaultdict(Counter)
    for rid, w in sorted(worlds.items()):
        visited = w["visited"]
        hazards = w["pit"] | w["teleport"]
        row = {"round": rid, "size": w["size"], "unique_walked_cells": len(visited),
               "unique_pits": len(w["pit"]), "unique_teleports": len(w["teleport"]),
               "matched_moves": w["matched"], "walked_steps": w["steps"],
               "matched_events": dict(w["events"]), "observed_floor": len(w["floor"]),
               "hazards_per_walked_cell": len(hazards) / len(visited) if visited else None}
        results.append(row)
        total.update({k: row[k] for k in ("unique_walked_cells", "unique_pits", "unique_teleports", "matched_moves", "walked_steps")})
        if w["size"]:
            sx, sy = w["size"]
            center = [sx / 2, sy / 2]
            for p in visited:
                r = math.hypot(p[0] - center[0], p[1] - center[1]) / (min(sx, sy) / 2)
                band = min(99, int(r * 100))
                b = bands[f"{band / 100:.2f}-{(band + 1) / 100:.2f}R"]
                b["walked_cells"] += 1
                b["pits"] += p in w["pit"]
                b["teleports"] += p in w["teleport"]
    return {"counts": counts, "totals": total, "radial_bands": dict(sorted(bands.items())),
            "balls": ball_frames, "rounds": results,
            "limits": "Stationary hazards are a lower bound among walked cells, not visible cells. Cooldown, unseen enemy triggers, deaths and missing telemetry hide hazards. Ball counts are cell-frame density, never distinct trajectory positions. Unknown-size rounds excluded from radial bands."}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", nargs="?", type=Path, default=Path("logs/datsescape"))
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    paths = sorted(args.root.rglob("*.jsonl")) if args.root.is_dir() else [args.root]
    result = json.dumps(analyze(paths), ensure_ascii=False, indent=2)
    if args.output:
        args.output.write_text(result + "\n")
    else:
        print(result)


if __name__ == "__main__":
    main()
