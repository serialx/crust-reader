"""The route list of the comparison image rejects stale and new entries."""

import json
from pathlib import Path
import tempfile
import unittest

import compare_routes as compare

CALLER = "painter"
OLD, NEW = compare.DIALOG
OWNER = compare.HOST + "::<" + compare.VIEW + ">"


def painter(*targets):
    return "\n".join(f"4200: 0000 jal 4300 <{name}>" for name in targets)


class CompareRoutes(unittest.TestCase):
    def setUp(self):
        self.blocks = {CALLER: painter(compare.TRY, compare.PAINT), compare.TRANSFER: painter(compare.TRY, compare.PAINT)}
        self.routes = {name: dict(segments=["task", compare.POPUP]) for name in compare.POPUPS}
        self.routes.update({name: dict(segments=["task", CALLER, compare.BAND]) for name in compare.BANDS})
        self.routes["kept"] = dict(segments=["task", "other", compare.BAND])

    def retire(self):
        return compare.retire(self.routes, {}, self.blocks)

    def test_listed_routes_leave_with_evidence(self):
        proof = self.retire()
        self.assertEqual(list(self.routes), ["kept"])
        self.assertEqual(proof.keys(), compare.RETIRED)
        self.assertEqual(len(proof["rust-keyboardentry-header"]["sites"]), 2)

    def test_linked_popup(self):
        with self.assertRaisesRegex(ValueError, "is linked"):
            compare.retire(self.routes, {compare.POPUP: {}}, self.blocks)

    def test_new_missing_route(self):
        self.routes["new"] = dict(segments=["task", CALLER, compare.BAND])
        with self.assertRaisesRegex(ValueError, r"band routes: new \['new'\]"):
            self.retire()

    def test_stale_entry(self):
        del self.routes["owned-menu-popup-theme"]
        with self.assertRaisesRegex(ValueError, "popup routes.*gone.*owned-menu-popup-theme"):
            self.retire()

    def test_painter_that_records_bands(self):
        self.blocks[CALLER] += "\n" + painter(compare.BAND)
        with self.assertRaisesRegex(ValueError, "records bands"):
            self.retire()
        self.blocks[compare.TRANSFER] = painter(compare.TRY)
        with self.assertRaisesRegex(ValueError, "does not call"):
            compare.web_bands(self.blocks)

    def test_dialog_callback(self):
        blocks = {OWNER: f"4200: 0000 addi a1,a1,4 # 4300 <{NEW}>", NEW: ""}
        routes = {"text": dict(segments=[OWNER, OLD, "text"]), "other": dict(segments=["x"])}
        edges = [dict(caller="raster", callee=OLD), dict(caller=OLD, callee="text"), dict(caller="a", callee="b")]
        self.assertEqual(compare.rebind_dialog(routes, edges, blocks)["routes"], ["text"])
        self.assertEqual(routes["text"]["segments"], [OWNER, NEW, "text"])
        self.assertEqual(edges[3:], [dict(caller="raster", callee=NEW), dict(caller=NEW, callee="text")])
        with self.assertRaisesRegex(ValueError, "unexpected dialog callback"):
            compare.rebind_dialog(routes, edges, dict(blocks, **{OLD: ""}))

    def test_summary_rejects_mixed_reports(self):
        with tempfile.TemporaryDirectory() as folder:
            out = Path(folder)
            work = out / "stack/candidate/default"
            work.mkdir(parents=True)
            screen = dict(elf="a", mode="compare", routes={}, maxima={}, failures=["deep"])
            (out / "simple-screen-stack.json").write_text(json.dumps(screen))
            (work / "selected-production-chains.json").write_text(json.dumps(dict(elf_sha256="a", routes={})))
            (out / "sleep-continuations.json").write_text(json.dumps(dict(elf="a", rows={})))
            self.assertEqual(compare.summarize(out)["failures"], ["deep"])
            (out / "sleep-continuations.json").write_text(json.dumps(dict(elf="b", rows={})))
            with self.assertRaisesRegex(ValueError, "mixed"):
                compare.summarize(out)


if __name__ == "__main__":
    unittest.main()
