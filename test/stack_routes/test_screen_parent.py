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


class ComparisonCallbacks(unittest.TestCase):
    def test_default_checks_the_comparison_callback_names(self):
        owner = "<xp_ffi::app::settings::NativeHost as xp_ui::settings::root::Host>::paint::<Rows>"
        linked = {"<xp_ffi::app::scene::painter::Binding>::new::" + op + "::<Rows>" for op in ("paint", "valid")}
        stack.check_owner_callbacks({owner: tuple(linked)}, linked)
        stale = owner.split("::<Rows>")[0] + "::paint::<Rows>"
        with self.assertRaisesRegex(ValueError, "paint::paint::<Rows>"):
            stack.check_owner_callbacks({owner: (stale, None)}, linked)

    def test_comparison_only_callback_must_exist_in_its_module(self):
        owner = "xp_ffi::app::transfer::paint::prepare"
        stack.check_owner_callbacks({owner: (None, "xp_ffi::app::transfer::paint::valid")}, set())
        with self.assertRaisesRegex(ValueError, "transfer::paint::removed"):
            stack.check_owner_callbacks({owner: (None, "xp_ffi::app::transfer::paint::removed")}, set())

    def test_settings_binds_both_callbacks_for_its_own_view(self):
        host = "<xp_ffi::app::settings::NativeHost as xp_ui::settings::root::Host>"
        view = "::<crust_app::settings_widgets::root::rows::Rows<xp_ffi::app::settings::NativeHost>>"
        owner = host + "::paint" + view
        binding = "<xp_ffi::app::scene::painter::Binding>::new"
        callers = [owner, stack.KO_PRESENT, "xp_ffi::app::startup::present", "xp_ffi::app::transfer::paint::prepare",
                   "<xp_ffi::app::dialog::NativeHost as Host>::paint::<View>",
                   "<xp_ffi::app::dialog::NativeHost as Host>::paint::<Empty>",
                   "<xp_ffi::app::keyboard::NativeHost as Host>::paint::<Keys>",
                   "<xp_ffi::app::network_modes::NativeHost as Host>::paint"]
        image = stack.Image.__new__(stack.Image)
        image.blocks = dict.fromkeys(callers, f"entry:\n  jal 80 <{stack.SIMPLE}>")
        image.frame = {stack.SIMPLE: 0}
        paint, valid = stack.simple_owners(image)[owner]
        for callback, name in ((paint, "paint"), (valid, "valid")):
            with self.subTest(name=name):
                load = "entry:\n  addi a5,a5,-12 # 80 "
                image.blocks[owner] = load + f"<{binding}::{name}{view}>"
                self.assertTrue(image.initializer(owner, callback))
                image.blocks[owner] = load + f"<{host}::paint::{name}{view}>"
                with self.assertRaises(AssertionError):
                    image.initializer(owner, callback)


class PreparedCalls(unittest.TestCase):
    def prove(self, block=False, cursor=False):
        def body(*ops):
            return "entry:\n" + "\n".join(f"{4*i:x}: 0000 {op}" for i, op in enumerate(ops))

        begin = "PreparedScreenText::beginPreparation()"
        finish = "PreparedScreenText::finishPass()"
        constructor = "(anonymous namespace)::Blocks<PreparedUiLabel>::Block::Block()"
        take = "<xp_ffi::app::text_paint::cursor::Cursor>::take"
        blocks = {
            "PreparedScreenText::PreparedScreenText(": body("sw zero,0(a1)", "sw a1,8(a0)", "ret"),
            "paintPrepared(": body("lw a1,0(a0)", "li a2,24", "bnez a1,10", "li a2,16",
                                   "mv a0,sp", "sw a2,0(a0)", "jal 80 <header_paint::paint(>"),
            begin: body("lw a2,8(a0)", "sw a0,0(a2)",
                        *([f"jal 80 <{constructor}>"] if block else []), "ret"),
            constructor: body("sw zero,16(a0)", "ret"),
            finish: body("li a1,2", "jal 80 <xp_prepared_take>", "addi a0,a0,1", "snez a0,a0", "ret")
                    if cursor else body("li a0,1", "ret"),
            "xp_prepared_take": body("mv s0,ra", f"jal 80 <{take}>", "andi a0,a0,1",
                                     "addi a0,a0,-1", "or a0,a0,a1", "mv ra,s0", "ret"),
            take: body("ori a0,a1,1", "li a1,0", "ret"),
            "PreparedScreenText::beginBand()": body("li a0,1", "ret"),
        }
        edges = []
        image = SimpleNamespace(blocks=blocks, tables={"sdk": [8], "prepared": [16]},
                                one=lambda name: name, edge=lambda a, b: edges.append((a, b)))
        stack.prove_widget_selectors(image, "paintPrepared(", "predicate", "sdk", "prepared")
        expected = [(begin, constructor)] if block else [(finish, "xp_prepared_take"), ("xp_prepared_take", take)]
        self.assertEqual(edges, expected)

    def test_label_block_constructor(self):
        self.prove(block=True)

    def test_end_of_prepared_streams(self):
        self.prove(cursor=True)


class MetricPhase(unittest.TestCase):
    def prove(self, condition="seqz a5,a5", offset=4):
        def body(*ops):
            return "\n".join(f"{4*i:x}: 0000 {op}" for i, op in enumerate(ops))

        edges = []
        image = SimpleNamespace(edge=lambda a, b: edges.append((a, b)), blocks={
            "PreparedScreenText::beginPreparation()": body("li a5,1", "mv s0,a0", "sw a5,4(a0)"),
            "PreparedScreenText::beginBand()": body("li a5,3", "sw a5,4(a0)"),
            "lookup": body("lw s3,0(a0)", "sw ra,28(sp)", "mv s0,a2", "beqz s3,34 <lookup+0x34>",
                           f"lw a5,{offset}(s3)", "mv s4,a1", "mv a0,s3", "addi a5,a5,-1", condition,
                           "sb a5,0(a2)", "li a1,1", "auipc ra,0x1a9", "jalr 914(ra) # 80 <xp_prepared_take>",
                           "sb zero,0(a2)"),
        })
        self.assertEqual(stack.metric_phase(image, "lookup")["false_site"], "34")
        self.assertEqual(edges, [("lookup", "xp_prepared_take")])

    def test_metric_cursor(self):
        self.prove()

    def test_fails_on_inverted_flag_or_different_member(self):
        with self.assertRaises(AssertionError):
            self.prove(condition="snez a5,a5")
        with self.assertRaises(AssertionError):
            self.prove(offset=8)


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
