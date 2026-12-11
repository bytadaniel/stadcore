import json
from pathlib import Path
import tempfile
import unittest

from analyze_datsescape_traps import analyze, trace


class TrapAnalysisTests(unittest.TestCase):
    def setUp(self):
        self.previous = {"roundId": "r", "turnNo": 1,
                         "mice": [{"id": "m", "position": [5, 5]}],
                         "bot_paths": {"m": [[5, 5], [6, 5], [7, 5]]}}
        self.state = {"roundId": "r", "turnNo": 2,
                      "mice": [{"id": "m", "position": [12, 8]}],
                      "moves": [{"mouseId": "m", "action": "move", "requested": 2,
                                 "steps": 1, "reason": "teleport", "position": [12, 8]}]}

    def test_teleport_origin_is_executed_step_not_destination(self):
        self.assertEqual(trace(self.previous, self.state, self.state["moves"][0]),
                         ((5, 5), [(6, 5)]))
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "frames.jsonl"
            path.write_text("\n".join(json.dumps(s) for s in [self.previous, self.state, self.state]))
            report = analyze([path, path])
        self.assertEqual(report["totals"]["unique_teleports"], 1)
        self.assertEqual(report["totals"]["unique_walked_cells"], 2)
        self.assertEqual(report["counts"]["teleport_events"], 1)

    def test_zero_step_teleport_fires_under_starting_cell(self):
        self.state["moves"][0]["steps"] = 0
        self.assertEqual(trace(self.previous, self.state, self.state["moves"][0]), ((5, 5), []))

    def test_gap_and_wrong_round_are_not_reconstructed(self):
        self.state["turnNo"] = 3
        self.assertIsNone(trace(self.previous, self.state, self.state["moves"][0]))
        self.state.update(turnNo=2, roundId="other")
        self.assertIsNone(trace(self.previous, self.state, self.state["moves"][0]))

    def test_dash_target_is_not_a_walked_cell(self):
        move = {"mouseId": "m", "action": "dash", "requested": 1,
                "steps": 1, "position": [6, 5]}
        self.assertEqual(trace(self.previous, self.state, move), ((5, 5), [(6, 5)]))
        # Older telemetry can omit the initial cell.
        self.previous["bot_paths"]["m"] = [[6, 5], [7, 5]]
        self.assertEqual(trace(self.previous, self.state, move), ((5, 5), [(6, 5)]))
        move.update(steps=2, position=[7, 5])
        self.assertIsNone(trace(self.previous, self.state, move))

    def test_mismatched_destination_or_nonadjacent_path_is_excluded(self):
        move = {"mouseId": "m", "action": "move", "requested": 2,
                "steps": 1, "position": [7, 5]}
        self.assertIsNone(trace(self.previous, self.state, move))
        move.update(reason="teleport")
        self.previous["bot_paths"]["m"] = [[5, 5], [8, 5], [9, 5]]
        self.assertIsNone(trace(self.previous, self.state, move))


if __name__ == "__main__":
    unittest.main()
