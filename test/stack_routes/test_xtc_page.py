"""Guard the stored replay of the XTC reader page."""

from collections import defaultdict
from pathlib import Path
import tempfile
import unittest

from linked import ConfigError
from replay_reader import PAINT
import xtc_page as page

ROWS = "::_FUN(void*, unsigned char*, int, int)"


def routes():
    """A page with short names. Only outgoing() and check_calls() read them."""
    r = page.Routes.__new__(page.Routes)
    names = ("labels", "page", "error", "show", "pixels", "prepare", "popup", "visit", "paint", "request", "live",
             "copied", "lent", "list", "list_paint", "list_popup", "raster", "freeze")
    for name in names:
        setattr(r, name, name)
    r.labels, r.live, r.copied = page.ACTION + "replay(", page.ACTION + "live", page.ACTION + "copied"
    r.page, r.restore = page.PAGE + "replay", "ListBandPresentation::restorePopups()"
    r.edges, r.bound, r.direct = defaultdict(set), defaultdict(set), defaultdict(set)
    return r


class XtcPage(unittest.TestCase):
    def test_a_visit_and_a_copy_take_different_arms(self):
        r = routes()
        r.edges[r.labels] = {r.page}
        self.assertEqual(r.outgoing(r.labels, {r.pixels}, "visitor", ()), {r.page})
        self.assertEqual(r.outgoing(r.labels, {r.pixels}, None, ()), {r.page, r.pixels})
        release = "ListBandPresentation::releaseDetachedRows(x)"
        self.assertEqual(r.outgoing(r.list, {r.restore, release}, "visitor", ()), {r.visit})
        self.assertEqual(r.outgoing(r.list, {r.restore, release}, None, ()), {release})
        self.assertEqual(r.outgoing(r.visit, {"x"}, "visitor", ()), {"x", "visitor"})
        self.assertEqual(r.outgoing(r.error, {r.show, r.list}, None, ()), {r.list})

    def test_only_two_operations_of_the_shared_source(self):
        r = routes()
        raster = "ListBandPresentation::prepareRaster(x)"
        children = {raster, "DetachedRows::reset()", "viewer::source(x)", "GfxRenderer::publishPresentation(x)"}
        self.assertEqual(r.outgoing(page.SOURCE, children, "visitor", ()), {raster, "DetachedRows::reset()", r.visit})
        self.assertEqual(r.outgoing(page.SOURCE, children, None, ()), {raster, "DetachedRows::reset()"})

    def test_stored_rows_and_copies(self):
        r = routes()
        paint, prepare = dict(kind=PAINT, mode="paint"), dict(kind="prepare", mode="detached")
        self.assertEqual(r.outgoing("visitor", {r.list_popup}, "visitor", (paint,)), {r.request, r.paint})
        self.assertEqual(r.outgoing(r.live, set(), "visitor", (paint,)), {r.lent, r.list_paint})
        self.assertEqual(r.outgoing(page.ACTION + "pixels", set(), None, (prepare,)), {page.DETACHED + "prepare"})
        self.assertEqual(r.outgoing("other", set(), None, (prepare,)), set())
        # The labels read the page from inside their own frame. Each level has its own paint.
        inner = f"<{page.PAGE}Raster>::paint"
        r.edges[r.raster] = {r.live, r.copied, inner}
        self.assertEqual(r.outgoing(r.raster, set(), None, ()), {r.live, r.copied})
        nested = r.nested(lambda n, outgoing: outgoing(r.raster))
        self.assertEqual(nested, {r.lent: {inner}, r.list_paint: {inner}})

    def test_an_unbound_call_stops_the_audit(self):
        r = routes()
        reader = "xp_xtc_owner_open"
        r.direct.update({r.page: {reader}, reader: {"OUTLINED_FUNCTION_1", "other"}})
        at = lambda pc, line: (pc, ["f"], [line])
        traces = {reader: [at("10", "src/xtc_owner/mod.rs:60")], "other": [at("20", "src/font.rs:1")],
                  "OUTLINED_FUNCTION_1": [at("30", "src/xtc_owner/text.rs:?")]}
        blocks = {"OUTLINED_FUNCTION_1": "30:\t8282 jr\tt0", reader: "10:\t9782 jalr\ta5"}
        with self.assertRaisesRegex(ConfigError, "Unbound call.*xp_xtc_owner_open"):
            r.check_calls(traces, blocks)
        r.bound[reader].add("10")
        r.check_calls(traces, blocks)
        blocks["OUTLINED_FUNCTION_1"] = "30:\t8782 jr\ta5"
        with self.assertRaisesRegex(ConfigError, "Unbound call.*OUTLINED"):
            r.check_calls(traces, blocks)

    def test_one_native_writer(self):
        root = page.ANON + "XtcSource::replay(void*)"
        functions = {root: dict(address="42")}
        blocks = {root: f"# 42 <{root}>", page.SOURCE: f"# 42 <{root}>"}
        self.assertEqual(page.native_root(functions, blocks)[0], root)
        blocks["other"] = blocks[root]
        with self.assertRaisesRegex(ConfigError, "Review XTC page writers"):
            page.native_root(functions, blocks)

    def test_sources_are_pinned(self):
        page.check_sources()
        with tempfile.TemporaryDirectory() as empty, self.assertRaises(OSError):
            page.check_sources(Path(empty))

    def test_limits(self):
        report = dict(slots={"replay": {page.SLOT: "root"}}, maxima={"loop/root": dict(total=8513)})
        lines, bad = page.budgets(report, dict(loop=8512))
        self.assertEqual((lines, bad), ([("xtc-page/loop/" + page.SLOT, 8513, 8512)],) * 2)
        report["maxima"]["loop/root"]["total"] = 8512
        self.assertEqual(page.budgets(report, dict(loop=8512))[1], [])
        report["maxima"] = {}
        with self.assertRaisesRegex(ConfigError, "No task route"):
            page.budgets(report, dict(loop=8512))


if __name__ == "__main__":
    unittest.main()
