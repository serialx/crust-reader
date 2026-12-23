"""Parent identity, pass-specific growth and cache-guard controls for the screen audit."""

import argparse
from pathlib import Path
import sys
import unittest
from types import SimpleNamespace

import screen_stack as stack


class ParentBudget(unittest.TestCase):
    def setUp(self):
        rows = {stack.SEALED_HEADER: 5504, stack.SETTINGS_HEADER: 6112}
        self.parent, self.tip = (
            dict(mode="compare", elf=elf, routes={k: dict(total=v, task="render") for k, v in rows.items()}, failures=[])
            for elf in ("parent", "tip"))

    def test_growth(self):
        self.tip["routes"][stack.SEALED_HEADER]["total"] = 5520
        self.tip["routes"]["new"] = dict(total=16, task="loop")
        stack.check_parent(self.tip, self.parent)
        result = self.tip["parent"]
        self.assertEqual(result["protected"][stack.SEALED_HEADER], [5504, 5520])
        self.assertEqual((result["compared"], result["growing"], result["added"]), (2, 1, ["new"]))
        self.assertEqual(self.tip["failures"], [])

    def test_growth_into_the_reserve(self):
        self.tip["routes"][stack.SEALED_HEADER]["total"] = 6016
        stack.check_parent(self.tip, self.parent)
        self.assertEqual(self.tip["failures"], [stack.SEALED_HEADER])

    def test_missing_parent_route(self):
        self.parent["routes"]["unexpected"] = dict(task="loop", total=32)
        with self.assertRaisesRegex(ValueError, "unexpected"):
            stack.check_parent(self.tip, self.parent)

    def test_missing_protected_route(self):
        for report in (self.parent, self.tip):
            del report["routes"][stack.SEALED_HEADER]
        with self.assertRaisesRegex(ValueError, "missing protected"):
            stack.check_parent(self.tip, self.parent)

    def test_changed_task(self):
        self.tip["routes"][stack.SETTINGS_HEADER]["task"] = "loop"
        with self.assertRaisesRegex(ValueError, "task changed"):
            stack.check_parent(self.tip, self.parent)

    def test_same_image(self):
        self.tip["elf"] = "parent"
        with self.assertRaisesRegex(ValueError, "distinct parent"):
            stack.check_parent(self.tip, self.parent)


class MetricGuard(unittest.TestCase):
    def setUp(self):
        self.block = """100 <metric>:
100: 0000 addi a2,sp,12
104: 0000 jal 300 <lookup>
108: 0000 beqz a0,120 <metric+0x20>
10c: 0000 lbu a4,12(sp)
110: 0000 beqz a4,120 <metric+0x20>
114: 0000 jal 400 <native>
118: 0000 ret
120: 0000 ret
"""
        self.image = SimpleNamespace(blocks={"metric": self.block}, edge=lambda a, b: None)

    def test_guard(self):
        self.assertEqual(stack.metric_guard(self.image, "metric", "lookup", "native")["native_calls"], ["114"])

    def test_early_metric_call(self):
        self.image.blocks["metric"] = self.block.replace("108: 0000 beqz a0,120 <metric+0x20>", "108: 0000 jal 400 <native>")
        with self.assertRaisesRegex(AssertionError, "unguarded"):
            stack.metric_guard(self.image, "metric", "lookup", "native")

    def test_inverted_phase(self):
        self.image.blocks["metric"] = self.block.replace("beqz a4", "bnez a4")
        with self.assertRaisesRegex(AssertionError, "unguarded"):
            stack.metric_guard(self.image, "metric", "lookup", "native")


def check_linked(report_path, parent_path, audit_path):
    parent = stack.read(parent_path)
    for key, excess in ((stack.SEALED_HEADER, 6016), (stack.SETTINGS_HEADER, 6400)):
        report = stack.read(report_path)
        report["routes"][key]["total"] = excess
        stack.check_parent(report, parent)
        assert report["failures"] == [key], report["failures"]
        print(f"Rejected {key} at {excess} bytes")
    im = stack.Image(audit_path / "stack/candidate/default")
    assert im.digest == report["elf"]
    header = stack.prepared_header(im)
    predicate = im.one("PreparedScreenText::preparingOrReplaying(")
    # Invert the header predicate in the linked selector. Also corrupt the
    # consumer independently of the selector return.
    for caller, pattern, old, new, expected in (
        (predicate, r"snez\s+a0,a0$", "snez", "seqz", "buffered"),
        (header, r"bnez\s+a0,", "bnez", "beqz", "buffered"),
    ):
        (site,) = im.lines(caller, pattern)
        original = im.blocks[caller]
        assert old in site, site
        im.blocks[caller] = original.replace(site, site.replace(old, new, 1), 1)
        try:
            with unittest.TestCase().assertRaisesRegex(AssertionError, "widget selector target.*" + expected):
                stack.prove_widget_selectors(im, header, predicate, stack.SDK_TARGET, stack.PREPARED_TARGET)
        finally:
            im.blocks[caller] = original
        print(f"Rejected wrong {expected} widget target at {site}")
    lookup = im.one("PreparedScreenText::widgetMetric(")
    for slot in (16, 20, 24):
        caller, _ = im.slot(stack.PREPARED_TARGET, slot)
        native, _ = im.slot(stack.SDK_TARGET, slot)
        branch, op, _ = stack.metric_guard(im, caller, lookup, native)["branch"]
        # Invert only the comparison selecting the live native measurement.
        original = im.blocks[caller]
        swapped = "bnez" if op == "beqz" else "beqz"
        im.blocks[caller] = "\n".join(l.replace(op, swapped, 1) if l.startswith(branch + ":") else l
                                       for l in original.splitlines())
        try:
            with unittest.TestCase().assertRaisesRegex(AssertionError, "unguarded metric call"):
                stack.metric_guard(im, caller, lookup, native)
        finally:
            im.blocks[caller] = original
        print(f"Rejected swapped replay guard in {caller}")


if __name__ == "__main__":
    if "--audit" in sys.argv:
        parser = argparse.ArgumentParser(description="Mutate the measured parent totals and linked metric guards.")
        for name in ("audit", "report", "parent-report"):
            parser.add_argument("--" + name, required=True, type=Path)
        args = parser.parse_args()
        check_linked(args.report, args.parent_report, args.audit)
    else:
        unittest.main()
