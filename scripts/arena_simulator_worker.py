#!/usr/bin/env python3
"""Console-image adapter: list DatsEscape profiles or keep one planner warm."""
from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import shlex
import sqlite3
import sys
import time


def list_images(db: Path, world: str) -> None:
    uri = f"file:{db.resolve()}?mode=ro"
    with sqlite3.connect(uri, uri=True) as conn:
        conn.row_factory = sqlite3.Row
        rows = conn.execute(
            """SELECT i.id, i.name AS image_name, i.entrypoint, i.extra_args,
                      w.slug AS world_slug, w.script_path, t.name AS team_name
               FROM images i JOIN worlds w ON w.id=i.world_id
               JOIN teams t ON t.id=i.team_id
               WHERE w.slug=? AND i.kind='bot' ORDER BY i.created_at, i.id""",
            (world,),
        ).fetchall()
    print(json.dumps([dict(row) for row in rows], ensure_ascii=False))


def flags_from_extra_args(extra: str) -> str:
    args = shlex.split(extra or "")
    for i, arg in enumerate(args):
        if arg == "--flags" and i + 1 < len(args):
            return args[i + 1]
        if arg.startswith("--flags="):
            return arg.split("=", 1)[1]
    return ""


def worker(entrypoint: Path, extra_args: str) -> None:
    script = entrypoint.resolve()
    if not script.is_file():
        raise SystemExit(f"bot entrypoint not found: {script}")
    os.environ["DATS_FLAGS"] = flags_from_extra_args(extra_args)
    sys.path.insert(0, str(script.parent))
    try:
        try:
            from bot import CHECKPOINT

            from importlib import import_module

            planner = import_module(f"{CHECKPOINT}.planner")
        except (ImportError, AttributeError):
            from planner import MapMemory, plan_moves_with_paths
        else:
            MapMemory = planner.MapMemory
            plan_moves_with_paths = planner.plan_moves_with_paths
    except Exception as exc:
        raise SystemExit(
            f"{script} must resolve a checkpoint planner exporting MapMemory and plan_moves_with_paths: {exc}"
        ) from exc

    memories: dict[str, MapMemory] = {}
    for line in sys.stdin:
        try:
            request = json.loads(line)
            player_id = str(request["player_id"])
            state = request["state"]
            if request.get("reset"):
                memories.pop(player_id, None)
            memory = memories.get(player_id)
            if memory is None:
                memory = MapMemory()
                memories[player_id] = memory
            started = time.perf_counter()
            command, paths = plan_moves_with_paths(state, memory)
            planner_ms = (time.perf_counter() - started) * 1000.0
            response = {
                "player_id": player_id,
                "command": command,
                "planner_ms": planner_ms,
            }
            if request.get("include_paths"):
                response["paths"] = paths
            print(
                json.dumps(response, ensure_ascii=False),
                flush=True,
            )
        except Exception as exc:  # Fail this replica visibly; never send a silent wait.
            print(json.dumps({"player_id": request.get("player_id", "") if "request" in locals() else "", "error": f"{type(exc).__name__}: {exc}"}), flush=True)


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--list-images", action="store_true")
    parser.add_argument("--db", type=Path)
    parser.add_argument("--world", default="stadescape")
    parser.add_argument("--entrypoint", type=Path)
    parser.add_argument("--extra-args", default="")
    args = parser.parse_args()
    if args.list_images:
        if not args.db or not args.db.is_file():
            raise SystemExit(f"console database not found: {args.db}")
        list_images(args.db, args.world)
    elif args.entrypoint:
        worker(args.entrypoint, args.extra_args)
    else:
        parser.error("--list-images or --entrypoint is required")


if __name__ == "__main__":
    main()
