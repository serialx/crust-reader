"""Small ordered transcripts. No emulator or firmware required."""

import json
import tempfile
import unittest
from pathlib import Path

import compare


class ScoreTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.case = self.root / "sample"
        self.case.mkdir()
        self.config = json.loads(compare.WINDOWS.read_text())
        for key, name in (("prefix", "prefix.bin"), ("emulator", "emulator-identity.json")):
            path = self.root / name
            path.write_bytes(b"fixture")
            self.config[key] = compare.digest(path)
        steps = ["shot:home", "mark:page", "press:right:150", "shot:page", "mark:end"]
        (self.case / "sd.gz").write_bytes(b"card")
        (self.case / "meta.json").write_text(json.dumps(
            dict(card="sd", file_sha="file", steps=steps, penalty_ns=2200)))
        self.config["cases"] = dict(sample=dict(
            actions=["page"], sd_sha256="sd", sha256="file", steps=steps,
            sd_gz_sha256=compare.digest(self.case / "sd.gz")))
        for run, role in compare.RUNS.items():
            self.record(run, role, steps)

    def record(self, run, role, steps):
        folder = self.case / run
        shots = folder / "run/shots"
        shots.mkdir(parents=True)
        for name in ("home", "page"):
            (shots / (name + ".png")).write_bytes(name.encode())
        (folder / "run/log.txt").write_text("")
        (folder / "run/console.jsonl").write_text("")
        events = [dict(type="start", machine="x3", timing="accurate", ghosting=False,
                       card=dict(in_place=False, source="sample.img", size_mib=2050),
                       flash=dict(sha256=self.config["images"][role]["flash"]),
                       qemu=["sleep=off", "base=2026-01-01T09:00:00,clock=vm", "spy,pen=2200"])]
        for i, text in enumerate(steps):
            step, name = text.split(":")[:2]
            events.append(dict(type="step", step=step, text=text, ok=True, name=name,
                               t=i, guest_ms=1000 * i, key="right", hold_ms=150,
                               size=[528, 792], pixels_sha256="a" * 64,
                               panel_refreshes=int(i == 4), panel_refresh_ms=100 * int(i == 4)))
        events.append(dict(type="end", ok=True))
        (folder / "stdout.jsonl").write_text("\n".join(map(json.dumps, events)))
        end = 1800000000 if role == "cp" else 1600000000
        spy = ("K 1 1 0\nK 500000001 3 1\nC 1100000000 0 10 0 0\nA 1100000000 10 1 5\nA 1250000000 20 1 4095\n"
               "P 1300000000 1300000000 0 0 30 30 0 1 1 0 12\n"
               f"B 1400000000 0 40 0\nB {end} 0 100 1\n")
        if run.startswith("symbol-"):
            for raw, count in [(10, 0), (100, 1)]:
                spy += f"W {raw}" + f" {count}/0" * len(self.config["waits"]) + "\n"
        (folder / "spy.txt").write_text(spy)

    def action(self):
        report = compare.score(self.root, self.config)
        return report["actions"]["page"]

    def three_sides(self):
        steps = self.config["cases"]["sample"]["steps"]
        for side in ("cp", "local", "crust"):
            self.config["images"][side]["elf"] = None
            for i in (1, 2):
                self.record(f"{side}-{i}", side, steps)

    def test_three_sides(self):
        self.three_sides()
        row = compare.score(self.root, self.config, ["cp", "local", "crust"])["actions"]["page"]
        self.assertEqual(row["paired"], 2)
        self.assertEqual([p["lower_wall"] for p in row["pairs"]], ["local", "crust", "unknown"])

    def test_bad_third_side_invalidates_row(self):
        self.three_sides()
        path = self.case / "local-2/spy.txt"
        path.write_text(path.read_text().replace("1250000000", "1140000000"))
        row = compare.score(self.root, self.config, ["cp", "crust", "local"])["actions"]["page"]
        self.assertEqual(row["unknown"], "misaligned press or release")
        self.assertEqual(row["paired"], 0)
        self.assertNotIn("pairs", row)

    def test_short_extra_repeats(self):
        case = json.loads(compare.WINDOWS.read_text())["cases"]["epub"]
        extra = compare.schedule(case, 3)
        self.assertEqual(extra["steps"][-2:], ["shot:files", "mark:end"])
        self.assertEqual(extra["actions"], ["home", "files"])
        samples = [dict(issues=[], pictures=dict(home=["a"], files=["b"], cold=["c"])),
                   dict(issues=[], pictures=dict(home=["a"], files=["b"]))]
        self.assertIsNone(compare.verdict("files", samples))

    def test_local_is_diagnostic_only(self):
        (self.case / "symbol-local/run/log.txt").write_text("out of memory")
        self.assertEqual(self.action()["lower_wall"], "crust")
        self.assertEqual(self.action()["paired"], 2)

    def test_wrong_sampled_edge_despite_correct_script(self):
        path = self.case / "cp/spy.txt"
        path.write_text(path.read_text().replace("10 1 5", "10 1 2694"))
        self.assertEqual(self.action()["unknown"], "wrong sampled key")

    def test_release_too_early(self):
        path = self.case / "repeat-cp/spy.txt"
        path.write_text(path.read_text().replace("1250000000", "1140000000"))
        self.assertEqual(self.action()["unknown"], "misaligned press or release")

    def test_missing_picture(self):
        (self.case / "crust/run/shots/page.png").unlink()
        self.assertEqual(self.action()["unknown"], "missing picture page")

    def test_different_initial_picture(self):
        (self.case / "symbol-crust/run/shots/home.png").write_bytes(b"other")
        self.assertEqual(self.action()["unknown"], "different settled picture home")

    def test_either_side_or_log_vetoes_pair(self):
        for run in ("cp", "crust"):
            for name, line in [("log.txt", "Failed to allocate PNG decoder"),
                               ("console.jsonl", '{"line":"Sleep picture left out"}')]:
                with self.subTest(run=run, name=name):
                    path = self.case / run / "run" / name
                    path.write_text(line)
                    self.assertEqual(self.action()["paired"], 0)
                    self.assertNotIn("lower_wall", self.action())
                    path.write_text("")

    def test_only_off_panel_clips_are_allowed(self):
        self.assertEqual(compare.check_logs("Outside range (479, 799)", []), [])
        self.assertTrue(compare.check_logs("", [{"line": "Outside range (479, 791)"}]))

    def test_only_first_fifteen_are_removed(self):
        report = compare.score(self.root, self.config)
        values = report["cases"]["sample"]["symbol-crust"]["values"]["page"]
        self.assertEqual(values["symbols"]["without_waits"], 90 - 15)
        self.assertIsNone(values["memory"])


if __name__ == "__main__":
    unittest.main()
