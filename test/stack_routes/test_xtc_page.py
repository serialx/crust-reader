"""Guard the XTC reader page below the shared action labels."""

from collections import defaultdict
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from linked import ConfigError
import replay_owners as owners
import xtc_page as page

ROWS = page.ROWS


def routes():
    r = page.Routes.__new__(page.Routes)
    r.edges = defaultdict(set)
    r.lend, r.list = ROWS + "lend", page.LIST + "replay"
    r.plan, r.measure = {"valid", "record"}, "measure"
    return r


class XtcPage(unittest.TestCase):
    def test_a_visit_and_a_copy_take_different_arms(self):
        out = routes().outgoing
        body, error, lend, rows = page.PAGE + "replay", ROWS + "error", ROWS + "lend", page.LIST + "replay"
        adopt = "xp_native_splash_adopt"
        # A visit opens the page and lends rows. A copy gives its operands away.
        self.assertEqual(out(body, {error, lend, adopt}, "visit"), {error, lend})
        self.assertEqual(out(body, {error, lend, adopt}, None), {error, adopt})
        self.assertEqual(out(lend, {"strip"}, "visit"), {"strip", "visit"})
        self.assertEqual(out(lend, {"strip"}, None), {"strip"})
        self.assertEqual(out(rows, {"prepare", adopt}, "visit"), {"prepare", "visit"})
        self.assertEqual(out(rows, {"prepare", adopt}, None), {"prepare", adopt})
        # A stored replay never shows the error page. Its one label has its own recorder.
        self.assertEqual(out(error, {page.SHOW, rows}, None), {rows})
        self.assertEqual(out("xp_ui_plan_scene", {"other"}, None), {"valid", "record"})
        self.assertEqual(out("measure", {"text"}, None), {"text", error + "::{closure#0}"})
        self.assertEqual(out("other", {"x"}, "visit"), {"x"})

    def test_an_unbound_call_stops_the_audit(self):
        r = routes()
        reader = "xp_xtc_owner_open"
        direct = {page.PAGE + "replay": {reader, page.SHOW}, reader: {"OUTLINED_FUNCTION_1", "other"}}
        at = lambda pc, line: (pc, ["f"], [line])
        traces = {reader: [at("10", "src/xtc_owner/mod.rs:60")], "other": [at("20", "src/font.rs:1")],
                  "OUTLINED_FUNCTION_1": [at("30", "src/xtc_owner/text.rs:?")],
                  page.SHOW: [at("40", "app/epub/xtc/rows.rs:1")]}
        blocks = {"OUTLINED_FUNCTION_1": "30:\t8282 jr\tt0", reader: "10:\t9782 jalr\ta5"}
        bound = defaultdict(set)
        with self.assertRaisesRegex(ConfigError, "Unbound call.*xp_xtc_owner_open"):
            r.check_calls(direct, traces, blocks, bound)
        bound[reader].add("10")
        r.check_calls(direct, traces, blocks, bound)
        blocks["OUTLINED_FUNCTION_1"] = "30:\t8782 jr\ta5"
        with self.assertRaisesRegex(ConfigError, "Unbound call.*OUTLINED"):
            r.check_calls(direct, traces, blocks, bound)

    def test_one_writer_and_one_table(self):
        names = [page.ROOT, *page.OPERATIONS.values()]
        functions = {n: dict(address=f"{0x42000000 + 16 * i:x}") for i, n in enumerate(names)}
        address = [int(functions[n]["address"], 16) for n in page.OPERATIONS.values()]
        root = f'addi # {functions[page.ROOT]["address"]} <{page.ROOT}>\n'
        blocks = {"<xp_ffi::app::epub::xtc::Session>::publish": root, page.ROOT: root,
                  page.PAGE + "replay": f"addi # 3c000000 <{ROWS}PAGE>\n"}
        words = address + [0, 0, 0]
        with patch.object(page, "_elf_words", lambda elf, at, count: words):
            self.assertEqual(page.evidence(functions, blocks, b"")["words"], words)
            for i in range(7):
                original, words[i] = words[i], 1
                with self.subTest(word=i), self.assertRaisesRegex(ConfigError, "Changed XTC page table"):
                    page.evidence(functions, blocks, b"")
                words[i] = original
            with self.assertRaisesRegex(ConfigError, "Review XTC page writers"):
                page.evidence(functions, dict(blocks, other=root), b"")
            with self.assertRaisesRegex(ConfigError, "Missing XTC page table"):
                page.evidence(functions, {**blocks, page.PAGE + "replay": ""}, b"")

    def test_every_premise_is_pinned(self):
        manifest = Path(page.__file__).with_name("xtc-page.sha256")
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            files = [root / line.split()[1] for line in manifest.read_text().splitlines()]
            for file in files:
                file.parent.mkdir(parents=True, exist_ok=True)
                file.write_bytes((owners.ROOT / file.relative_to(root)).read_bytes())
            page.check_sources(root)
            for file in files:
                original = file.read_bytes()
                file.write_bytes(original + b"// changed\n")
                with self.subTest(file=file.name), self.assertRaisesRegex(ConfigError, "Review XTC page replay"):
                    page.check_sources(root)
                file.write_bytes(original)


if __name__ == "__main__":
    unittest.main()
