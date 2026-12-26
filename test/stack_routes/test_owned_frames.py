"""Small reductions of the retained image controls. No toolchain or ELF needed."""

import json
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest

import owned_frames as tool
from owned_inventory import bodies, classify, sources
from owned_routes import Bounds, charged
from owned_types import describe


def site(paths, **extra):
    return dict(files=paths, layouts={"Rect": ["8-byte"]}, abi=["pointer"], **extra)


class Ownership(unittest.TestCase):
    def test_linked_controls(self):
        controls = json.loads(Path(__file__).with_name("owned_controls.json").read_bytes())
        self.assertEqual([item["unit"] for item in controls], ["SYNC1", "FILES1", "PERF2"])
        self.assertEqual([len(item["frames"]) for item in controls], [4, 2, 1])
        for control in controls:
            for name, row in control["frames"].items():
                with self.subTest(unit=control["unit"], frame=name):
                    result, _ = classify(row["base"], row["tip"], control["files"])
                    self.assertEqual(result, row["verdict"])
                    if result == "layout":
                        # Plant a diff naming the frame's actual definition.
                        files = control["files"] + [row["definition"]]
                        self.assertEqual(classify(row["base"], row["tip"], files)[0], "unit")
                    if control["unit"] == "PERF2":
                        self.assertEqual((row["before"], row["after"]), (144, 128))
                    else:
                        self.assertEqual(row["after"] - row["before"], 16)

    def test_removed_inline_frame_still_counts(self):
        before = site(["./crates/x/src/a.rs", "/tmp/base/src/shared.h"])
        after = site(["./crates/x/src/a.rs"])
        for files in (["src/shared.h"], ["rust/crates/x/src/a.rs"]):
            self.assertEqual(classify(before, after, files)[0], "unit")
        self.assertEqual(classify(before, after, ["src/not_shared.h"])[0], "layout")

    def test_held_value_and_abi(self):
        base = site(["holder.rs"])
        for key, changed, expected in (
            ("layouts", {"Rect": ["16-byte"]}, "unit"),
            ("abi", ["value"], "unit"),
            ("layouts", {"Unknown": ["16-byte"]}, "review"),
            ("issue", "incomplete DWARF", "review"),
            ("issue", "folded or missing symbol", "review"),
        ):
            self.assertEqual(classify(base, {**base, key: changed}, ["other.rs"])[0], expected)
        self.assertEqual(classify(None, base, ["other.rs"])[0], "review")

    def test_field_offset_is_part_of_layout_but_pointee_is_not(self):
        def die(tag, fields, nested=(), target=None):
            return SimpleNamespace(
                tag="DW_TAG_" + tag,
                attributes={"DW_AT_" + key: SimpleNamespace(value=value) for key, value in fields.items()},
                iter_children=lambda: iter(nested),
                get_DIE_from_attribute=lambda _: target,
            )

        def packet(offset):
            field = die("member", dict(name="item", data_member_location=offset))
            return die("structure_type", dict(byte_size=8), [field])

        first, second = packet(0), packet(4)
        self.assertNotEqual(describe(first), describe(second))
        pointers = [die("pointer_type", dict(type=1, byte_size=4), target=p) for p in (first, second)]
        self.assertEqual(describe(pointers[0]), describe(pointers[1]))

    def test_outlined_helper_and_missing_pc(self):
        with tempfile.TemporaryDirectory() as folder:
            work = Path(folder)
            (work / "symbols.txt").write_text(
                "42000000 00000004 T caller\n42000004 00000002 t OUTLINED_FUNCTION_7\n")
            (work / "all-disassembly.txt").write_text(
                "42000000: 004002ef jal t0,42000004 <OUTLINED_FUNCTION_7>\n"
                "42000004: 8082 jr t0\n")
            (_, group, issue), = bodies(work, {"42000000"})
            self.assertFalse(issue)
            lines = {"42000000": [("caller", "root.rs:1")],
                     "42000004": [("nested", "helper.rs:4"), ("outer", "outer.rs:8")]}
            paths, issue = sources(group, lines)
            self.assertFalse(issue)
            self.assertEqual(classify(site(paths), site([]), ["helper.rs"])[0], "unit")
            lines["42000000"] = [("??", "??:0")]
            self.assertIn("missing source", sources(group, lines)[1])

    def test_ties_and_thin_boundary(self):
        base, tip = Bounds(), Bounds()
        base.add("recorded", 100, 915, ("first",))
        for key in ("first", "second"):
            tip.add("recorded", 116, 915, (key,))
        rows = list(tool.rises(base.rows, tip.rows, dict(first=16, second=16), dict(first=32, second=32)))
        self.assertEqual([row["frames"] for row in rows], [["first"], ["second"]])
        decisions = {"first": dict(verdict="layout"), "second": dict(verdict="unit")}
        self.assertFalse(tool.verdict(rows[0], decisions))
        self.assertTrue(tool.verdict(rows[1], decisions))
        self.assertFalse(tool.verdict(dict(rows[1], left=800), decisions))
        decisions["second"]["verdict"] = "review"
        self.assertTrue(tool.verdict(rows[1], decisions))

    def test_extra_frame_and_fixed_charge_need_review(self):
        self.assertEqual(charged(["a", "b", "c"], {("b", "c")}), ("a", "c"))
        base = {"n": (100, 180, [("a",)])}
        for path in [("a",), ("a", "a")]:
            row, = tool.rises(base, {"n": (116, 180, [path])}, {"a": 16}, {"a": 16})
            self.assertEqual(row["frames"], ["[route or charge changed]"])


if __name__ == "__main__":
    unittest.main()
