"""Guard the stored calls and the private source of the image viewer."""

import unittest

from linked import ConfigError
import replay_owners as owners
import viewer_replay as viewer


def linked():
    """The smallest image that has every viewer leaf and stored call."""
    tables = viewer.PAINTERS + viewer.LOADERS
    names = {n for caller, targets, _ in tables for n in (caller, *targets)}
    pipeline = "<xp_core::image::Pipeline>::row::<xp_ffi::png::Services>"
    direct = {n: set() for n in names | {pipeline, viewer.LOAD}}
    direct[viewer.LOAD] = {caller for caller, _, _ in viewer.LOADERS} | {pipeline}
    traces = {caller: [("1", [caller], [source + "1"])] for caller, _, source in tables}
    traces[pipeline] = [("2", [pipeline], ["image.rs:1"])]
    return direct, traces, pipeline


def edges(direct, traces):
    found = {}
    for _, caller, target, source in viewer.bindings(set(direct), traces):
        assert any(source in loc for _, _, locs in traces[caller] for loc in locs)
        found.setdefault(caller, set()).add(target)
    return found


class ViewerReplay(unittest.TestCase):
    def test_load_reaches_every_decoder(self):
        direct, traces, pipeline = linked()
        found = edges(direct, traces)
        viewer.check(direct, traces, found)
        self.assertEqual(found[pipeline], set(viewer.SERVICES))
        self.assertEqual(found[viewer.WRITE], {viewer.STREAM})
        # Painting is shared by three owners. Loading belongs to the popup base.
        groups = {caller: group for group, caller, _, _ in viewer.bindings(set(direct), traces)}
        self.assertIsNone(groups[viewer.PAINTERS[0][0]])
        self.assertEqual(groups[viewer.WRITE], viewer.UNDERLAY)

    def test_inlined_pipeline_keeps_its_services(self):
        direct, traces, pipeline = linked()
        closure = "xp_ffi::png::render::<xp_ffi::png::Services>::{closure#0}"
        # A thunk makes no stored call and gets no binding.
        self.assertNotIn(closure, edges(direct, traces))
        del direct[pipeline], traces[pipeline]
        direct[viewer.LOAD].discard(pipeline)
        traces[closure] = [("2", [closure], ["image.rs:1"])]
        found = edges(direct, traces)
        self.assertEqual(found[closure], set(viewer.SERVICES))
        viewer.check(direct, traces, found)
        del found[closure]
        with self.assertRaisesRegex(ConfigError, "Unbound viewer call in xp_ffi::png::render"):
            viewer.check(direct, traces, found)

    def test_missing_or_new_call_stops_the_audit(self):
        direct, traces, pipeline = linked()
        found = edges(direct, traces)
        with self.assertRaisesRegex(ConfigError, "Unbound viewer call in xp_gif::decode"):
            viewer.check(direct, traces, {k: v for k, v in found.items() if k != "xp_gif::decode"})
        with self.assertRaisesRegex(ConfigError, "does not reach its decoder"):
            viewer.check({viewer.LOAD: set()}, traces, found)
        added = "xp_gif::added"
        direct[pipeline] = {added}
        traces[added] = [("3", [added], ["lib.rs:1"])]
        with self.assertRaisesRegex(ConfigError, "Unbound viewer call in xp_gif::added"):
            viewer.check(direct, traces, found)
        with self.assertRaisesRegex(ConfigError, "Expected one viewer leaf"):
            list(viewer.bindings(set(direct) - {viewer.STREAM}, traces))

    def test_only_the_popup_lends_its_base(self):
        body = f"auipc a0 # 42 <{viewer.REPLAY}>"
        blocks = {viewer.POPUP: body, viewer.REPLAY: f"42 <{viewer.REPLAY}>:", "other": ""}
        viewer.private(blocks)
        with self.assertRaisesRegex(ConfigError, "Review users"):
            viewer.private({**blocks, "other": body})
        with self.assertRaisesRegex(ConfigError, "Review users"):
            viewer.private({viewer.REPLAY: ""})
        capture = "(anonymous namespace)::PopupPresentation::capture("
        self.assertIsNone(owners.exclusion((viewer.POPUP, capture), "capture", viewer.REPLAY))
        self.assertEqual(owners.exclusion(("home", capture), "capture", viewer.REPLAY), "viewer-local-source")
        # The blank page stays published after the viewer. It has no exclusion.
        for chain in (("home", capture), (viewer.POPUP, capture)):
            self.assertIsNone(owners.exclusion(chain, "capture", "xp_viewer_white_replay"))


if __name__ == "__main__":
    unittest.main()
