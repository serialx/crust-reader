"""The splash proof removes only wrapping. SD recording remains chargeable."""

import contextlib
import io
import tempfile
import unittest
from pathlib import Path

from linked import ConfigError
import replay
import splash_text as splash


class SplashText(unittest.TestCase):
    def setUp(self):
        self.blocks = {splash.PORTRAIT: f"addi a0,a0,42 # 1234 <{splash.RECORD}>"}
        self.paths = {key: ((splash.DRAW, key), 0) for key in ("wrapped", "styled", "file_metrics")}
        self.frames = {splash.DRAW: 400, "wrapped": 2288, "styled": 1472, "file_metrics": 2480}
        self.size = replay.costs(self.frames, set())

    def test_zero_lines_still_charge_file_metrics_and_bitmap_errors(self):
        result, proof = splash.choose(self.paths, self.size, self.blocks)
        self.assertIsNone(proof["disabled"])
        self.assertNotIn("wrapped", proof["alternatives"])
        self.assertEqual(result, self.paths["file_metrics"])
        self.frames["file_metrics"] = 100
        self.assertEqual(splash.choose(self.paths, self.size, self.blocks)[0], self.paths["styled"])

    def check_drift(self, **options):
        with contextlib.redirect_stderr(io.StringIO()) as warnings:
            result, proof = splash.choose(self.paths, self.size, self.blocks, **options)
            self.assertEqual(result, self.paths["file_metrics"])
            self.assertIn("wrapped", proof["alternatives"])
            self.assertTrue(proof["disabled"])
            self.frames["wrapped"] = 2600
            self.assertEqual(splash.choose(self.paths, self.size, self.blocks, **options)[0],
                             self.paths["wrapped"])
            self.frames["wrapped"] = 2288
        self.assertIn("narrowing disabled", warnings.getvalue())

    def test_changed_linked_recorder(self):
        self.blocks[splash.PORTRAIT] = "addi a0,a0,42 # 1234 <other>"
        self.check_drift()

    def test_changed_command_recorder_and_digest(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            for line in splash.MANIFEST.read_text().splitlines():
                _, path = line.split()
                (root / path).parent.mkdir(parents=True, exist_ok=True)
                (root / path).write_bytes((splash.ROOT / path).read_bytes())
            splash.check_sources(root)
            for path, old, new in (
                ("xp-ui/src/boot/view.rs", "font,\n            style,", "font,\n            style, max_lines: 2,"),
                ("xp-ffi/src/app/startup/splash.rs", "resource: Some(record)", "resource: Some(other)"),
                ("xp-ffi/src/app/scene/list.rs", "for retry in [false, true]", "for retry in [true]"),
            ):
                file = root / "rust/crates" / path
                original = file.read_text()
                self.assertIn(old, original)
                file.write_text(original.replace(old, new))
                self.check_drift(root=root)
                file.write_text(original)
            manifest = root / "changed.sha256"
            manifest.write_text("0" * 64 + splash.MANIFEST.read_text()[64:])
            self.check_drift(root=root, manifest=manifest)
            manifest.write_text("")
            self.check_drift(root=root, manifest=manifest)

    def test_visitor_draw_keeps_full_terminal(self):
        root = "xp_splash_replay"
        graph = {root: [splash.RECORD, "visitor"], splash.RECORD: [splash.DRAW], "visitor": [splash.DRAW]}
        self.frames.update({root: 112, splash.RECORD: 128, "visitor": 16})
        self.frames["file_metrics"] = 100
        chosen, _ = splash.choose(self.paths, self.size, self.blocks)
        tails = replay.continuations(root, graph.get, lambda n: self.paths["wrapped"] if n == splash.DRAW else None,
                                     self.size, {root, splash.RECORD},
                                     edge_tails={(splash.RECORD, splash.DRAW): chosen})
        self.assertEqual(tails[splash.RECORD][0][-1], "styled")
        self.assertEqual(tails[root][0][-1], "wrapped")

    def test_plan_walk_charges_provider_and_placement(self):
        shape = "xp_core::textm::native::with_shaping::plan"
        walk = "xp_core::textm::draw::walk::plan"
        emit = "xp_core::textm::draw::walk_glyphs::plan"
        data = "xp_ffi::font_registry::glyph_data"
        graph = {
            splash.RECORD: {splash.DRAW},
            splash.DRAW: {splash.RUN, "<xp_ffi::text_run::Run>::new"},
            splash.RUN: {splash.PLAN, "<xp_ffi::text_run::Run>::place"},
            splash.PLAN: {shape}, shape: {walk}, walk: {splash.FACE, emit},
            emit: {splash.SLOT, "<xp_ffi::ui_plan::Plan>::place"},
            splash.GLYPH: {data, "xp_font_lookup"}, data: {splash.SLOT},
            splash.SLOT: {splash.METRIC}, splash.METRIC: {"heap_caps_malloc", "xp_native_sd_file_read"},
        }
        blocks = {splash.RUN: f"<{splash.GLYPH}> <xp_font_glyph_miss> <xp_ffi::text_run::prepare>",
                  splash.FACE: "lw a5,12(a2)\njalr a5"}
        traces = {splash.FACE: [1], emit: [2], shape: [3]}

        def tail(n):
            return ((n, "xp_native_sd_file_open"), 16) if n == splash.METRIC else ((n,), 0)

        paths = splash.paint_paths(graph, blocks, traces, tail, tail)
        common = (splash.DRAW, splash.RUN, splash.PLAN, shape, walk)
        end = (splash.SLOT, splash.METRIC, "xp_native_sd_file_open")
        self.assertEqual(paths["file_metrics"], ((*common, splash.FACE, splash.GLYPH, data, *end), 16))
        self.assertEqual(paths["placement_metrics"], ((*common, emit, *end), 16))
        self.assertEqual(paths["metric_allocation"][0][-1], "heap_caps_malloc")
        self.assertEqual(paths["bitmap"][0][-1], "xp_font_glyph_miss")
        blocks[splash.FACE] = "lw a5,16(a2)\njalr a5"
        with self.assertRaisesRegex(ConfigError, "glyph dispatch"):
            splash.paint_paths(graph, blocks, traces, tail, tail)

    def test_missing_recording_edge_stops_qualification(self):
        with self.assertRaisesRegex(ConfigError, "splash edge"):
            splash.paint_paths({splash.PLAN: set()}, {}, {}, None, None)


if __name__ == "__main__":
    unittest.main()
