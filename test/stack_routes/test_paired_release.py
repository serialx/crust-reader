"""Ordered controls on the parsed stack model. No firmware writes."""

from collections import defaultdict
from copy import deepcopy
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest

import linked
import release_inventory
from paired_release import (
    BOX_DROP, IMAGE_DROP, OWNED_DROP, Change, HEADER, MASK, Model, Pair, Row, VALUE, VISITOR, WRAPPER,
    maximum, price, visitor,
)


def parsed(frames, edges):
    model = Model.__new__(Model)
    model.frame = dict(frames)
    model.edges = {name: set(edges.get(name, ())) for name in frames}
    model.alias = {}
    model.spellings = {}
    model.seeds = defaultdict(set)
    model.indirect = defaultdict(set)
    model.image = SimpleNamespace(digest="default")
    return model


class ReleaseInventory(unittest.TestCase):
    def test_route_ceiling_even_with_physical_spare(self):
        for task in ("loop", "render"):
            with self.subTest(task=task):
                good = Row(task, "draw", 240, 240, 240, Change())
                release_inventory.check_bounds([good], [])
                over = Row(task, "paint", 256, 256, 240, Change())
                with self.assertRaisesRegex(ValueError, f"{task}/paint: 256 B exceeds 240 B"):
                    release_inventory.check_bounds([good, over], [])

    def test_task_prefix_counts_toward_reserve(self):
        for task, limit in (("loop", 14336), ("render", 8704)):
            with self.subTest(task=task):
                row = Row(task, "paint", limit, limit, limit, Change(), (16, 16))
                with self.assertRaisesRegex(ValueError, f"{task}/paint: .* B left"):
                    release_inventory.check_bounds([row], [])

    def test_missing_call_names_both_ends_and_route(self):
        with TemporaryDirectory() as tmp:
            work = Path(tmp)
            source = work / "routes.json"
            label = "d1-transfer-pages-release"
            linked.save_json(source, {"routes": {label: {"segments": ["clear", "resize"]}}})
            cfg = SimpleNamespace(raw={"linked.routes_source": source}.get)
            (work / "symbols.txt").write_text("")
            (work / "all-disassembly.txt").write_text("")
            image = dict(elf_sha256="release", frames=[dict(name="clear", address="100", fixed_frame=0),
                                                       dict(name="resize", address="200", fixed_frame=16)])
            calls = [dict(name="clear", calls=[dict(target="200")])]
            routes, _ = linked.routes(cfg, work, image, [], calls)
            self.assertEqual(routes[label]["total"], 16)
            with self.assertRaisesRegex(linked.ConfigError, "clear.*resize.*" + label):
                linked.routes(cfg, work, image, [], [])
            edges = linked.load_json(work / "selected-edge-audit.json")
            with self.assertRaisesRegex(ValueError, "clear.*resize.*" + label):
                release_inventory.check_bounds([], edges["unresolved"])


class PairedRelease(unittest.TestCase):
    def setUp(self):
        self.path = [WRAPPER, "paint", "open"]
        self.default = parsed({WRAPPER: 16, "paint": 48, "open": 96},
                              {WRAPPER: ["paint"], "paint": ["open"]})
        self.release = deepcopy(self.default)
        self.release.image.digest = "release"
        self.pair = Pair(self.default, self.release)

    def row(self):
        return price(self.pair, "render", "draw", 160, 240, self.path)

    def test_planted_frame_exceeds_ratchet_only(self):
        self.assertEqual(self.row().diff, Change())
        self.release.frame["paint"] += 160
        row = self.row()
        self.assertEqual(row.diff.changes, ("paint +160",))
        fields = dict(zip(HEADER, row.fields()))
        self.assertEqual([fields[k] for k in ("default", "release", "release_left", "physical",
                                             "default_spare", "release_spare", "ratchet")],
                         [160, 320, 9920, "within", 80, -80, "over"])

    def test_alias_in_either_direction(self):
        self.release.frame["draw"] = self.release.frame.pop("paint")
        self.release.edges = {WRAPPER: {"draw"}, "draw": {"open"}, "open": set()}
        self.default.spellings["paint"] = {"draw"}
        self.assertEqual(self.row().diff, Change())
        self.assertEqual(self.pair.mapping, {("alias", WRAPPER, "paint", "draw")})

    def test_only_a_linked_shortcut_can_remove_a_charge(self):
        del self.release.frame["paint"]
        self.release.edges[WRAPPER] = set()
        self.assertEqual(self.row().diff, Change(gaps=("paint",)))
        self.release.edges[WRAPPER] = {"open"}
        self.assertEqual(self.row().diff, Change(-48, ("paint -48",)))

    def test_new_intermediate_frames(self):
        self.release.edges.update(paint={"resize"}, resize={"delete"}, delete={"open"})
        self.release.frame.update(resize=16, delete=32)
        self.assertEqual(self.row().diff, Change(48, ("resize +16", "delete +32")))

    def test_viewer_drop_needs_identical_single_jump_thunks(self):
        outline = "OUTLINED_FUNCTION_494"
        frames = {IMAGE_DROP: 16, BOX_DROP: 0, OWNED_DROP: 0, outline: 16}
        default = parsed(frames, {IMAGE_DROP: [BOX_DROP], BOX_DROP: [outline]})
        release = parsed(frames, {IMAGE_DROP: [OWNED_DROP], BOX_DROP: [outline], OWNED_DROP: [outline]})
        release.image.digest = "release"
        release.frame[outline] = 32
        jump = "100 <drop>:\n100: 1111 j 200 <OUTLINED_FUNCTION_494>"
        release.image.blocks = {BOX_DROP: jump, OWNED_DROP: jump}
        path = [IMAGE_DROP, BOX_DROP, outline]
        self.assertEqual(Pair(default, release).walk("loop", path), Change(16, (outline + " +16",)))
        for changed in [jump.replace("200", "204"), jump.replace(" j ", " jal "), jump + "\n104: 8082 ret"]:
            release.image.blocks[OWNED_DROP] = changed
            self.assertEqual(Pair(default, release).walk("loop", path).gaps, (IMAGE_DROP + " -> " + BOX_DROP,))
        release.image.blocks[OWNED_DROP] = jump
        release.frame[OWNED_DROP] = 16
        self.assertTrue(Pair(default, release).walk("loop", path).gaps)

    def test_tail_with_no_release_restore_proof_keeps_caller(self):
        self.pair.restored.add(("paint", "open"))
        self.release.restored = lambda a, b: False
        self.assertEqual(self.pair.walk("render", self.path, True), Change(48, ("paint live at tail +48",)))
        self.release.restored = lambda a, b: True
        self.assertEqual(self.pair.walk("render", self.path, True), Change())

    def test_peak_before_tail_can_win(self):
        self.pair.restored.add(("paint", "open"))
        self.release.restored = lambda a, b: True
        self.release.frame["paint"] = 192
        self.assertEqual(self.pair.walk("render", self.path, True).delta, 96)

    def test_losing_gap_cannot_disappear_at_maximum(self):
        gap = Row("render", "draw", 140, 144, 240, Change(gaps=("visitor",)))
        peak = maximum([self.row(), gap])
        self.assertEqual((peak.release, peak.diff.gaps), (160, ("visitor",)))

    def test_indirect_sites_follow_task_reachability(self):
        self.release.indirect["open"].add(("4200", "jalr"))
        self.release.indirect["unrelated"].add(("4300", "jr a5"))
        self.row()
        self.assertEqual(list(self.release.sites("render")), [("4200", "jalr", "open")])
        self.assertEqual(list(self.release.sites("loop")), [])


class PluginReturns(unittest.TestCase):
    def setUp(self):
        self.edges = {
            MASK: [VISITOR],
            VISITOR: [VALUE + "next_distinct", VALUE + "decoded", VALUE + "integer",
                      "xp_ffi::plugin::meta_key_hash_of"],
            VALUE + "next_distinct": [VALUE + "read_pair", VALUE + "same_key"],
            VALUE + "read_pair": [VALUE + "take_value"],
            VALUE + "same_key": [],
            VALUE + "take_value": [],
            VALUE + "decoded": [],
            VALUE + "integer": [],
            "xp_ffi::plugin::meta_key_hash_of": [],
        }
        self.model = parsed({n: 16 for n in self.edges}, self.edges)
        self.model.metadata = dict(functions=[
            dict(name=n, callees=children, frame=16, shared_capsule=None)
            for n, children in self.edges.items()
        ])

    def test_source_classified_callback_returns_before_sibling(self):
        size, path, events = visitor(self.model)
        self.assertEqual((size, path), (64, (VISITOR, VALUE + "next_distinct",
                                           VALUE + "read_pair", VALUE + "take_value")))
        self.assertEqual(events, [
            ("call", VISITOR, VALUE + "next_distinct"),
            ("call", VALUE + "next_distinct", VALUE + "read_pair"),
            ("call", VALUE + "read_pair", VALUE + "take_value"),
            ("return", VALUE + "read_pair", VALUE + "take_value"),
            ("return", VALUE + "next_distinct", VALUE + "read_pair"),
            ("call", VALUE + "next_distinct", VALUE + "same_key"),
            ("return", VALUE + "next_distinct", VALUE + "same_key"),
            ("return", VISITOR, VALUE + "next_distinct"),
            ("call", VISITOR, VALUE + "decoded"),
            ("return", VISITOR, VALUE + "decoded"),
            ("call", VISITOR, VALUE + "integer"),
            ("return", VISITOR, VALUE + "integer"),
            ("call", VISITOR, "xp_ffi::plugin::meta_key_hash_of"),
            ("return", VISITOR, "xp_ffi::plugin::meta_key_hash_of"),
        ])

    def test_omission_from_walk_even_with_symbol_present(self):
        self.edges[MASK].clear()
        with self.assertRaisesRegex(ValueError, "Missing visitor edge"):
            visitor(self.model)

    def test_omission_from_linked_edges_even_with_walk_present(self):
        self.model.edges[VISITOR].remove(VALUE + "next_distinct")
        with self.assertRaisesRegex(ValueError, "Missing visitor edge"):
            visitor(self.model)


if __name__ == "__main__":
    unittest.main()
