import tempfile
import unittest
from pathlib import Path
from unittest import mock

import budgets
from linked import ConfigError
import text_logs as logs

SOURCE = "rust/crates/xp-core/src/textm/native.rs"
DRAW = "xp_ffi::app::text_paint::draw"


class TextLogs(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.write("unbound(self.context, event)")
        self.headroom = self.root / logs.HEADROOM
        self.headroom.parent.mkdir(parents=True)
        self.headroom.write_text((logs.ROOT / logs.HEADROOM).read_text())
        # The premises read the real sources in test_premises_match_the_tree.
        patch = mock.patch.object(logs, "PREMISES", ())
        patch.start()
        self.addCleanup(patch.stop)

    def write(self, line):
        path = self.root / SOURCE
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(line + "\n")

    def walk(self, calls, traces=(), text=None, blocks=None, physical=()):
        frames = {n: size for n, (size, _) in calls.items()}
        functions = {n: dict(frame=size) for n, size in frames.items()}
        functions[logs.LOG] = dict(frame=96)
        functions[logs.OPEN_LINE] = dict(frame=48)
        direct = {n: set(children) for n, (_, children) in calls.items()}
        direct[logs.LOG] = direct[logs.OPEN_LINE] = set()
        roots = {logs.LOG: dict(returning=dict(bytes=2464)), logs.OPEN: dict(returning=dict(bytes=2600))}
        logger = {logs.LOG: (96, [logs.FINISH, "format", logs.ANON + "immediateLog(x)"]), "format": (180, []),
                  logs.FINISH: (32, ["commit", *logs.WRITERS]), "commit": (80, []),
                  logs.WRITERS[0]: (1100, []), logs.WRITERS[1]: (500, []), logs.ANON + "immediateLog(x)": (900, []),
                  logs.OPEN_LINE: (48, [logs.FINISH, "format", logs.ANON + "immediateReadOpenFailure(x)"]),
                  logs.ANON + "immediateReadOpenFailure(x)": (900, []), "volume": (150, []),
                  logs.OPEN: (64, ["volume", logs.OPEN_LINE])}
        physical = [*physical, *(dict(name=n, frame=f, callees=c, shared_capsule=None)
                                 for n, (f, c) in logger.items())]
        return logs.Walk(functions, direct, blocks or dict.fromkeys(functions, ""), dict(traces),
                         dict(functions=list(physical), roots=roots), 1232, text, self.root)

    def site(self, name):
        return {name: [(0x10, (name,), (f"./crates/xp-core/src/textm/native.rs:1",))]}

    def test_follows_the_deeper_of_two_logs(self):
        walk = self.walk({DRAW: (100, ["small", "large"]), "small": (10, [logs.LOG]), "large": (50, [logs.LOG])})
        self.assertEqual(walk.tail(DRAW), ((DRAW, "large", logs.LOG), 276 - 96))
        self.assertEqual(walk.total(DRAW), 100 + 50 + 276)

    def test_an_unknown_format_uses_the_legacy_logger(self):
        calls = {DRAW: (100, [logs.LOG])}
        blocks = {DRAW: "addi a0,a0,1 # 3c000010 <x>", logs.LOG: ""}
        for line, cost in (("Face %d: %s\n", 276), ("%5.1f ms\n", 2464), (None, 2464)):
            with self.subTest(line=line):
                self.assertEqual(self.walk(calls, text=lambda _: line, blocks=blocks).total(DRAW), 100 + cost)

    def test_a_recorded_route_ends_at_a_known_line(self):
        calls = {DRAW: (100, [logs.LOG])}
        blocks = {DRAW: "addi a0,a0,1 # 3c000010 <x>", logs.LOG: ""}
        old = ("x", DRAW, logs.LOG, "_svfprintf_r", "calloc"), 40
        for line, settled in (("Face %d: %s\n", (("x", DRAW, logs.LOG), 276 - 96)), ("%5.1f ms\n", old)):
            with self.subTest(line=line):
                self.assertEqual(self.walk(calls, text=lambda _: line, blocks=blocks).settled(*old), settled)
        self.assertEqual(self.walk(calls).settled(("x", "y"), 8), (("x", "y"), 8))

    def test_a_failed_font_open_stores_its_line(self):
        walk = self.walk({DRAW: (100, [logs.OPEN]), logs.OPEN: (64, [])})
        self.assertEqual(walk.total(DRAW), 100 + 64 + 48 + 180)

    def test_a_direct_line_needs_the_headroom_rule(self):
        calls = {DRAW: (100, [logs.LOG])}
        text = self.headroom.read_text()
        for old, new in (("DrainReserve = 4096", "DrainReserve = 2048"), ("sp - base >= ", "sp - base > "),
                         ("RenderReserve", "Reserve")):
            with self.subTest(old=old):
                self.headroom.write_text(text.replace(old, new))
                with self.assertRaisesRegex(ConfigError, "headroom|Direct log line"):
                    self.walk(calls)

    def test_binds_a_callback_by_its_statement(self):
        calls = {DRAW: (100, []), logs.REGISTRY + "diagnostic": (30, [logs.LOG])}
        with self.assertRaisesRegex(ConfigError, "Unbound text callback"):
            self.walk(calls, self.site(DRAW)).tail(DRAW)
        self.write("diagnostic(self.context, event, a, b)")
        self.assertEqual(self.walk(calls, self.site(DRAW)).total(DRAW), 130 + 276)
        del calls[logs.REGISTRY + "diagnostic"]
        with self.assertRaisesRegex(ConfigError, "Unlinked text callback"):
            self.walk(calls, self.site(DRAW)).tail(DRAW)

    def test_kerning_needs_the_prewarm_argument(self):
        kern = logs.RESIDENT + "build_kern"
        calls = {DRAW: (100, [logs.STYLE]), logs.SD + "prewarm": (8, [logs.STYLE]),
                 logs.STYLE: (16, [kern]), kern: (400, []), logs.RESIDENT + "load_ligatures": (4, [])}
        walk = self.walk(calls)
        walk.never = set(logs.KERNING)
        self.assertEqual(walk.total(DRAW), 116)
        self.assertEqual(walk.total(logs.SD + "prewarm"), 424)
        # A chain that starts in the prewarm keeps that argument.
        self.assertEqual(walk.deepen((logs.SD + "prewarm", logs.STYLE), 0)[0][-1], kern)

    def test_a_frozen_page_record_has_no_font_miss(self):
        miss = logs.RUNTIME + "miss"
        calls = {"screen": (10, [DRAW, logs.GRAY]), logs.GRAY: (8, [DRAW]), DRAW: (100, [miss, "shape"]),
                 miss: (700, []), "shape": (300, [])}
        walk = self.walk(calls)
        walk.never = set(logs.GRAY_EDGES)
        self.assertEqual(walk.total(DRAW), 800)
        self.assertEqual(walk.total(logs.GRAY), 408)
        # The caller still pays for the paint that scans.
        self.assertEqual(walk.total("screen"), 810)
        self.assertEqual(walk.deepen((logs.GRAY, DRAW), 0)[0], (logs.GRAY, DRAW, "shape"))
        self.assertEqual(walk.deepen(("screen", DRAW), 0)[0], ("screen", DRAW, miss))

    def test_the_in_memory_run_leaves_out_font_files_and_shaping(self):
        calls = {DRAW: (100, ["glyph", logs.SHAPER, "xp_native_sd_file_open"]), "glyph": (30, []),
                 logs.SHAPER: (600, []), "xp_native_sd_file_open": (900, [])}
        self.assertEqual(self.walk(calls).total(DRAW), 1000)
        walk = self.walk(calls)
        walk.resident = True
        self.assertEqual(walk.total(DRAW), 130)
        for ending in (logs.SHAPER, "HalFile::read(void*, unsigned int)"):
            self.assertEqual(walk.deepen(("screen", DRAW, ending), 5000), (("screen", DRAW, "glyph"), 0))
        # A picture file is no font file, and a screen can open its own file.
        for chain in ((DRAW, "xp_ffi::page_render::images::decode", logs.OPEN), ("screen", logs.OPEN)):
            self.assertEqual(walk.in_memory(chain, 5000), (chain, 5000))

    def test_a_recorded_log_below_the_shaper_is_a_queued_line(self):
        calls = {DRAW: (100, [logs.SHAPER]), logs.SHAPER: (60, [logs.LOG])}
        blocks = {logs.SHAPER: "# 3c000000 <x>"}
        recorded = (DRAW, logs.SHAPER, logs.LOG, "snprintf"), 900
        for line, ending in (("%u bytes\n", ((DRAW, logs.SHAPER, logs.LOG), 276 - 96)), ("%5.1f ms\n", recorded)):
            with self.subTest(line=line):
                walk = self.walk({**calls, "snprintf": (2000, [])}, text=lambda _: line, blocks={**dict.fromkeys(
                    [DRAW, logs.LOG, logs.OPEN_LINE, "snprintf"], ""), **blocks})
                self.assertEqual(walk.deepen(*recorded), ending)

    def test_recursion_needs_a_level_count(self):
        calls = {DRAW: (100, ["loop"]), "loop": (32, ["loop"])}
        with self.assertRaisesRegex(ConfigError, "Unbounded text recursion"):
            self.walk(calls).tail(DRAW)
        with mock.patch.dict(logs.REPEATS, {"loop": 3}):
            self.assertEqual(self.walk(calls).total(DRAW), 100 + 4 * 32)
        calls = {DRAW: (100, ["a"]), "a": (1, ["b"]), "b": (1, ["a"])}
        with self.assertRaisesRegex(ConfigError, "Recursive text route"):
            self.walk(calls).tail(DRAW)

    def test_the_shaper_neither_recurses_nor_panics(self):
        rule = "xp_shape::lookup::context::apply"
        calls = {logs.SHAPER: (100, [logs.LOOKUP]), logs.LOOKUP: (50, [rule, "memcpy"]), rule: (30, []),
                 "memcpy": (0, []), "other": (8, ["core::panicking::panic"]), "core::panicking::panic": (16, [])}
        self.assertEqual(self.walk(calls).shaper(), {logs.SHAPER: 100, logs.LOOKUP: 50, rule: 30})
        for callee, error in ((rule, "Recursion"), (logs.LOOKUP, "Recursion"), ("core::panicking::panic", "panic")):
            with self.subTest(callee=callee), self.assertRaisesRegex(ConfigError, error):
                self.walk({**calls, rule: (30, [callee])}).shaper()
        # A shared body can hold the call.
        shared = {**calls, rule: (30, ["OUTLINED_FUNCTION_1"]), "OUTLINED_FUNCTION_1": (0, ["core::panicking::panic"])}
        with self.assertRaisesRegex(ConfigError, "panic"):
            self.walk(shared).shaper()

    def test_deepen_never_shortens_a_recorded_route(self):
        walk = self.walk({"screen": (10, [DRAW]), DRAW: (100, [logs.LOG])})
        self.assertEqual(walk.deepen(("screen", DRAW), 5000), (("screen", DRAW), 5000))
        self.assertEqual(walk.deepen(("screen", DRAW), 50), (("screen", DRAW, logs.LOG), 180))

    def test_budget_keeps_named_and_ordinary_limits_apart(self):
        row = lambda total: dict(task="render", recorded=5000, total=total, chain=["xp_ffi::app::x::render"])
        routes = dict(low=row(5856), high=row(5857), named=row(6577))
        groups, failures = budgets.text_budgets(routes, dict(render=5856), dict(named=6576))
        self.assertEqual(failures, [("text/high", 5000, 5857, 5856), ("text/named", 5000, 6577, 6576)])
        self.assertEqual({k[0]: v["over"] for k, v in groups.items()},
                         {"xp_ffi::app::x::render": 1, "xp_ffi::app::x::render [named]": 1})

    def test_supported_formats(self):
        for line in ("Font %d not found\n", "%08x %-5s 100%%\n", "%.*s %zu %lu\n"):
            self.assertTrue(logs.supported(line), line)
        for line in ("%f\n", "%5.1f\n", "%lld\n"):
            self.assertFalse(logs.supported(line), line)


class Tree(unittest.TestCase):
    def test_premises_match_the_tree(self):
        def read():
            walk = object.__new__(logs.Walk)
            walk.root = logs.ROOT
            edges = {(a, b) for *_, rows in logs.PREMISES for a, b in rows}
            walk.frames = {n: 0 for pair in edges for n in pair if n}
            walk.direct = {a: {b for x, b in edges if x == a} for a, _ in edges if a}
            return walk.premises()

        self.assertIn(logs.KERNING[0], read())
        # No other premise removes the edges of a frozen page record.
        edges = [edge for *_, rows in logs.PREMISES for edge in rows]
        for edge in logs.GRAY_EDGES:
            self.assertEqual(edges.count(edge), 1, edge)
        original = Path.read_text
        for path, *_ in logs.PREMISES:
            changed = lambda file, *a, **k: "" if str(file).endswith(path) else original(file, *a, **k)
            with self.subTest(path=path), mock.patch.object(Path, "read_text", changed):
                with self.assertRaisesRegex(ConfigError, "Review text paint premise"):
                    read()


if __name__ == "__main__":
    unittest.main()
