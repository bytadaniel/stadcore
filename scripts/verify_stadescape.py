#!/usr/bin/env python3
"""Exercise the real console bot against StadEscape, without dumping samples to stdout."""
from __future__ import annotations

import argparse
from collections import Counter
import gzip
import http.client
import json
from pathlib import Path
import socket
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
BIN = ROOT / "lib/arena-server/target/debug"


def headless(args):
    sys.path.insert(0, str(ROOT / "console/bots"))
    from datsescape.planner import MapMemory, plan_moves_with_paths
    players = [f"bot{i}" for i in range(args.players)]
    memories = {p: MapMemory() for p in players}
    reasons = Counter()
    generations = Counter()
    commands_sent = 0
    with tempfile.TemporaryDirectory(prefix="stadescape-headless-") as tmp:
        record = Path(tmp) / "record.jsonl"
        error_log = Path(tmp) / "stderr.log"
        with error_log.open("w+") as errors:
            proc = subprocess.Popen(
                [str(BIN / "headless_sim"), "--game", "stadescape", "--seed", args.seed,
                 "--ticks", str(args.ticks), "--players", ",".join(players),
                 "--record-jsonl", str(record)],
                stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=errors, text=True,
            )
            summary = None
            try:
                for line in proc.stdout:
                    msg = json.loads(line)
                    if msg["type"] == "summary":
                        summary = msg
                        break
                    commands = {}
                    for pid, state in msg["views"].items():
                        assert len(state.get("mice", [])) <= 5, "Squad exceeds current rules"
                        if msg["tick"] == 0:
                            assert len(state.get("mice", [])) == 5
                        payload, _ = plan_moves_with_paths(state, memories[pid])
                        # The HTTP bot sends nothing while its squad waits to respawn.
                        if payload.get("mice") or payload.get("recall"):
                            commands[pid] = payload
                        commands_sent += len(payload["mice"])
                        reasons.update(m.get("reason", "complete") for m in state.get("moves", []))
                        generations[pid] = memories[pid].generation
                    proc.stdin.write(json.dumps({"commands": commands}) + "\n")
                    proc.stdin.flush()
                    if msg["tick"] % 100 == 0:
                        print(f"headless tick={msg['tick']} commands={commands_sent}", flush=True)
                proc.stdin.close()
                proc.wait(timeout=10)
                errors.seek(0)
                assert proc.returncode == 0, errors.read()[-1000:]
                assert summary and summary["ticks"] == args.ticks, summary
            finally:
                if proc.poll() is None:
                    proc.terminate()
                    proc.wait(timeout=5)
            # Inspect the checkpoint journals in a streaming pass; do not retain frames.
            rejected = set()
            for line in record.open():
                frame = json.loads(line)
                cp = frame.get("snapshot", {}).get("world_state", {}).get("_checkpoint", {})
                for player in cp.get("players", {}).values():
                    for entry in player.get("logs", []):
                        if "некорректная команда" in entry["message"]:
                            rejected.add(entry["message"])
            assert not rejected, f"Rejected planner commands: {len(rejected)}, example={next(iter(rejected), '')}"
            print(json.dumps({"mode": "headless", "ticks": summary["ticks"],
                              "commands": commands_sent, "move_reasons": reasons,
                              "generations": generations, "summary": summary["summary"],
                              "rejected_commands": len(rejected)}, ensure_ascii=False))


def http_smoke(args):
    probe = socket.socket()
    probe.bind(("127.0.0.1", 0))
    port = probe.getsockname()[1]
    probe.close()

    def request(method, path, token="diagnostics", body=None):
        conn = http.client.HTTPConnection("127.0.0.1", port, timeout=5)
        headers = {"X-Auth-Token": token, "Accept-Encoding": "gzip"}
        if body is not None:
            headers["Content-Type"] = "application/json"
        conn.request(method, path, json.dumps(body) if body is not None else None, headers)
        response = conn.getresponse()
        raw = response.read()
        if response.getheader("Content-Encoding") == "gzip":
            raw = gzip.decompress(raw)
        result = response.status, dict(response.getheaders()), json.loads(raw)
        conn.close()
        return result

    with tempfile.TemporaryDirectory(prefix="stadescape-http-") as tmp:
        tmp = Path(tmp)
        with (tmp / "server.log").open("w+") as server_log, (tmp / "bot.log").open("w+") as bot_log:
            server = subprocess.Popen(
                [str(BIN / "arena-server"), "--game", "stadescape", "--seed", args.seed,
                 "--bind", f"127.0.0.1:{port}", "--record-samples", str(tmp / "server"), "--auto-start"],
                stdout=server_log, stderr=subprocess.STDOUT,
            )
            bot = None
            try:
                deadline = time.monotonic() + 15
                while True:
                    try:
                        status, _, health = request("GET", "/health")
                        assert status == 200 and health["game"] == "stadescape"
                        break
                    except (OSError, http.client.HTTPException):
                        if server.poll() is not None or time.monotonic() > deadline:
                            server_log.seek(0)
                            raise AssertionError(server_log.read()[-1000:])
                        time.sleep(0.05)
                _, _, rounds = request("GET", "/api/rounds")
                assert rounds["rounds"][0]["duration"] == 1200
                sample = next((tmp / "server").glob("*.jsonl"))
                with sample.open() as stream:
                    meta = json.loads(stream.readline())
                assert meta["game"] == "stadescape" and meta["tick_ms"] == 1333, meta
                for _ in range(3):
                    assert request("GET", "/api/rounds", "rate-probe")[0] == 200
                assert request("GET", "/api/rounds", "rate-probe")[0] == 429
                bot = subprocess.Popen(
                    [sys.executable, str(ROOT / "console/bots/datsescape/bot.py"),
                     "--host", f"http://127.0.0.1:{port}", "--token", "smoke-bot",
                     "--output", str(tmp / "bot/record.jsonl")],
                    stdout=bot_log, stderr=subprocess.STDOUT,
                )
                time.sleep(args.seconds)
                bot.terminate()
                bot.wait(timeout=5)
                bot_log.seek(0)
                text = bot_log.read()
                failures = [line for line in text.splitlines() if "[Error]" in line or "errs=[" in line and "errs=[]" not in line]
                frames = 0
                turns = set()
                starts = {}
                moved = set()
                for path in (tmp / "bot").glob("*.jsonl"):
                    for line in path.open():
                        state = json.loads(line)
                        assert state["size"] == [900, 900]
                        assert state["roundId"].startswith("stadescape-")
                        assert len(state.get("mice", [])) <= 5
                        if frames == 0:
                            assert len(state.get("mice", [])) == 5
                        assert {"bot_paths", "bot_roles", "bot_generation"} <= state.keys()
                        turns.add(state["turnNo"])
                        frames += 1
                        for mouse in state.get("mice", []):
                            pos = tuple(mouse["position"])
                            starts.setdefault(mouse["id"], pos)
                            if starts[mouse["id"]] != pos:
                                moved.add(mouse["id"])
                assert frames >= 5 and moved, {"frames": frames, "moved": len(moved), "bot_log": text[-1000:]}
                assert not failures, failures[:3]
                _, _, stats = request("GET", "/stats")
                print(json.dumps({"mode": "http", "seconds": args.seconds, "frames": frames,
                                  "unique_turns": len(turns), "moved_mice": len(moved),
                                  "api_errors": len(failures), "players": stats["total"]["players"]}, ensure_ascii=False))
            finally:
                for process in (bot, server):
                    if process is not None and process.poll() is None:
                        process.terminate()
                        process.wait(timeout=5)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=("headless", "http"))
    parser.add_argument("--ticks", type=int, default=900)
    parser.add_argument("--players", type=int, default=2)
    parser.add_argument("--seconds", type=float, default=30)
    parser.add_argument("--seed", default="stadescape-compatibility")
    args = parser.parse_args()
    if args.mode == "headless":
        headless(args)
    else:
        http_smoke(args)


if __name__ == "__main__":
    main()
