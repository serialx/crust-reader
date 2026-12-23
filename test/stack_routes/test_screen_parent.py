"""Parent identity, pass-specific growth and cache-guard controls for the screen audit."""

import argparse
from pathlib import Path
import sys
import unittest
from types import SimpleNamespace

import screen_stack as stack


class ParentBudget(unittest.TestCase):
    def setUp(self):
        self.band = "crash/band/" + stack.HEADER_PAINT
        self.replay = "crash/band/sealed/" + stack.HEADER_PAINT
        self.boot = stack.BOOT_SPELLINGS[1]
        self.parent = dict(mode="compare", elf="parent", routes={})
        self.tip = dict(mode="compare", elf="tip", routes={}, failures=[])
        for report in (self.parent, self.tip):
            for owner in ("settings", "crash"):
                key = owner + "/band/" + ("sealed/" if report is self.tip else "") + stack.HEADER_PAINT
                report["routes"][key] = dict(total=5504 if report is self.tip else 5984, task="render")
                report["routes"][owner + "/buffered/" + stack.HEADER_PAINT] = dict(total=5984, task="render")
            report["routes"][stack.SETTINGS_HEADER] = dict(total=6112, task="render")
        self.parent["routes"][self.boot] = dict(total=3376, task="loop")
        self.tip["routes"][stack.BOOT_BANDS] = dict(total=3392, task="loop")

    def test_semantic_totals(self):
        stack.check_parent(self.tip, self.parent)
        result = self.tip["parent"]
        self.assertEqual(result["dispositions"][self.boot], {stack.BOOT_BANDS: [3376, 3392]})
        self.assertEqual(result["protected"][self.replay], [5984, 5504])
        self.assertEqual(result["matched"], len(self.parent["routes"]))
        self.assertEqual(result["growing"], 1)

    def test_prepared_only_growth(self):
        self.tip["routes"][self.replay]["total"] = 6016
        stack.check_parent(self.tip, self.parent)
        self.assertEqual(self.tip["failures"], [self.replay])

    def test_renamed_boot_growth(self):
        self.tip["routes"][stack.BOOT_BANDS]["total"] = 7408
        stack.check_parent(self.tip, self.parent)
        self.assertEqual(self.tip["failures"], [stack.BOOT_BANDS])

    def test_missing_prepared_row_even_with_buffered_duplicate(self):
        self.tip["routes"][self.band] = self.tip["routes"].pop(self.replay)
        with self.assertRaisesRegex(ValueError, "parent routes missing"):
            stack.check_parent(self.tip, self.parent)

    def test_undisposed_parent_key(self):
        self.parent["routes"]["unexpected"] = dict(task="loop", total=32)
        with self.assertRaisesRegex(ValueError, "unexpected"):
            stack.check_parent(self.tip, self.parent)

    def test_ambiguous_boot_alias(self):
        self.tip["routes"][stack.BOOT_SPELLINGS[2]] = self.tip["routes"][stack.BOOT_BANDS]
        with self.assertRaisesRegex(ValueError, "exactly one"):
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
    for key, excess in (("crash/band/sealed/" + stack.HEADER_PAINT, 6016), (stack.BOOT_BANDS, 7408)):
        report = stack.read(report_path)
        report["routes"][key]["total"] = excess
        stack.check_parent(report, parent)
        assert report["failures"] == [key], report["failures"]
        print(f"Rejected {key} at {excess} bytes")
    im = stack.Image(audit_path / "stack/candidate/default")
    assert im.digest == report["elf"]
    header = stack.prepared_header(im)
    key, predicate, select = [im.one(prefix) for prefix in (
        "KeyboardEntryActivity::paintKey(",
        "PreparedScreenText::preparingOrReplaying(", "PreparedScreenText::keyboardTarget(")]
    # Invert the header predicate and the keyboard allocation guard in the linked
    # selectors. Also corrupt the consumer independently of the selector return.
    for caller, pattern, old, new, expected in (
        (predicate, r"snez\s+a0,a0$", "snez", "seqz", "buffered"),
        (select, r"\sbne\s+", "bne", "beq", "preparation"),
        (header, r"bnez\s+a0,", "bnez", "beqz", "buffered"),
        (key, r"mv\s+s7,a0$", "mv\ts7,a0", "addi\ts7,sp,120", "preparation"),
    ):
        (site,) = im.lines(caller, pattern)
        original = im.blocks[caller]
        assert old in site, site
        im.blocks[caller] = original.replace(site, site.replace(old, new, 1), 1)
        try:
            with unittest.TestCase().assertRaisesRegex(AssertionError, "widget selector target.*" + expected):
                stack.prove_widget_selectors(im, header, key, predicate, select, stack.SDK_TARGET, stack.PREPARED_TARGET)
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
