"""Exercise the cost meter without firmware builds or devices."""
import contextlib
import io
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

SCRIPTS = Path(__file__).resolve().parents[1] / "scripts"
sys.path.insert(0, str(SCRIPTS))
import cost


class CostTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.log = self.root / "history.jsonl"

    def invoke(self, *args, status=0):
        result = subprocess.run([sys.executable, SCRIPTS / "cost.py", *args],
                                cwd=self.root, text=True, capture_output=True)
        self.assertEqual(result.returncode, status, result.stderr)
        return result

    def test_command_includes_grandchild_and_resets_peak(self):
        # The direct child does very little work and prints its own child CPU time.
        work = "import resource, subprocess, sys; subprocess.run([sys.executable, '-c', " \
               "'sum(bytearray(48000000))'], check=True); print(resource.getrusage(-1).ru_utime)"
        result = self.invoke("--log", self.log, "--", sys.executable, "-c", work)
        self.invoke("--log", self.log, "--", sys.executable, "-c", "raise SystemExit(17)", status=17)
        large, small = map(json.loads, self.log.read_text().splitlines())
        self.assertGreaterEqual(large["user_seconds"], float(result.stdout))
        self.assertGreater(large["seconds"], 0)
        self.assertGreater(large["peak_rss_bytes"], 48000000)
        self.assertGreater(large["peak_rss_bytes"], small["peak_rss_bytes"])
        self.assertAlmostEqual(large["cpu_seconds"], large["user_seconds"] + large["sys_seconds"], places=5)
        self.assertEqual(small["exit_status"], 17)
        self.assertEqual(small["argv"][0], sys.executable)

    def test_spawn_failure_and_signal(self):
        self.invoke("--", "./missing", status=127)
        self.invoke("--", sys.executable, "-c", "import os;os.kill(os.getpid(),15)", status=143)
        missing, killed = map(json.loads, (self.root / "cost.jsonl").read_text().splitlines())
        self.assertIn("error", missing)
        self.assertNotIn("cpu_seconds", missing)
        self.assertEqual(killed["exit_status"], -signal.SIGTERM)
        self.assertIn("cpu_seconds", killed)
        self.invoke("--", status=2)

    def test_ccache_counts_only_final_results_for_this_command(self):
        program = (
            "import os, pathlib; log = pathlib.Path(os.environ['CCACHE_STATSLOG']); "
            "print(log); log.open('a').write('# source.c\\ndirect_cache_hit\\nlocal_storage_hit\\n'"
            " 'direct_cache_miss\\npreprocessed_cache_hit\\ncache_miss\\npreprocessed_cache_miss\\n'); "
            "raise SystemExit(7)"
        )
        stats = self.root / "stats"
        stats.write_text("cache_miss\n")
        with patch.dict(os.environ):
            os.environ.pop("CCACHE_STATSLOG", None)
            first = self.invoke("--", sys.executable, "-c", program, status=7)
            self.assertFalse(Path(first.stdout.strip()).exists())
            os.environ["CCACHE_STATSLOG"] = str(stats)
            second = self.invoke("--", sys.executable, "-c", program, status=7)
            self.assertEqual(second.stdout.strip(), str(stats))
        for row in map(json.loads, (self.root / "cost.jsonl").read_text().splitlines()):
            self.assertEqual((row["ccache_hits"], row["ccache_misses"]), (2, 1))
        self.assertIn("2 hits 1 misses", second.stderr)

    def sample(self, path, cpu, extra):
        def stage(*values):
            return dict(seconds=sum(values), result="passed",
                        commands=[dict(cpu_seconds=v, peak_rss_bytes=v * 2**20) for v in values])

        data = dict(revision="abcd", result="passed", stages={
            extra: stage(1), "default": dict(stage(cpu, 2), after=dict(image=42)),
            "ports": stage(3)})
        with contextlib.redirect_stdout(io.StringIO()) as output:
            cost.finish(data)
        self.assertEqual(output.getvalue().splitlines()[1].split()[0], "default")
        self.assertEqual([r["stage"] for r in data["cost"]["stages"]], ["default", "ports", extra])
        self.assertEqual(data["cost"]["peak_rss_bytes"], cpu * 2**20)
        self.assertEqual(data["cost"]["cpu_seconds"], cpu + 6)
        path.mkdir()
        (path / "summary.json").write_text(json.dumps(data))

    def test_compare_and_history(self):
        self.sample(self.root / "old", 6, "rust")
        self.sample(self.root / "new", 4, "idiom")
        output = self.invoke("compare", "old", "new/summary.json").stdout
        self.assertRegex(output, r"default\s+8.000\s+6.000\s+-2.000\s+-2.000\s+-2.0")
        self.assertRegex(output, r"rust\s+1.000\s+0.000\s+-1.000.*removed")
        self.assertRegex(output, r"idiom\s+0.000\s+1.000\s+\+1.000.*added")
        for name in ("old", "new"):
            self.invoke("--log", self.log, "record", name)
        old, new = map(json.loads, self.log.read_text().splitlines())
        self.assertEqual(old["image_bytes"], 42)
        self.assertEqual(new["revision"], "abcd")
        self.assertEqual(new["cpu_seconds"], 10)

    def test_no_fabricated_history_for_unmeasured_runs(self):
        for content in ("oops", '{"result":"passed","stages":{}}', '{"result":"running"}',
                        '{"result":"passed","stages":{},"cost":{"stages":[]}}'):
            (self.root / "bad").write_text(content)
            self.invoke("compare", "bad", "bad", status=1)
            self.invoke("--log", self.log, "record", "bad", status=1)
            self.assertFalse(self.log.exists())
