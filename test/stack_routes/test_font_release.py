import unittest

import dictionary_rebind as rebind

PREPARE = "<xp_ffi::app::epub::children::definition_owned::DefinitionSession>::prepare"
RESERVE = "DefinitionPayload::reserveLines(unsigned int)"
STORAGE = ["XP_DEFINITION_STORAGE::begin", "XP_DEFINITION_STORAGE::append"]
CLEAR = "<xp_core::font::runtime::FontCacheOwner>::clear"


class FontRelease(unittest.TestCase):
    """The route from a plain definition to the font cache follows the linked jumps."""

    def rebind(self, wrapper=(rebind.FONT_WRAPPER,), **links):
        names = {rebind.PLAIN_PREPARE: [], RESERVE: [], **{name: [RESERVE] for name in STORAGE}}
        by_name = {a: dict(frame=16, calls=[dict(name=b) for b in bs]) for a, bs in names.items()}
        blocks = {name: "".join(f"j 1 <{target}>\n" for target in targets) for name, targets in links["links"].items()}
        self.edges = []

        def edge(caller, callee):
            self.assertIn(f"<{callee}>", {**blocks, **{n: f"<{RESERVE}>" for n in STORAGE}}[caller])
            self.edges.append((caller, callee))

        steps = [PREPARE, "between", "parent", "DefinitionPayload::convertHtmlToPlain(char const*)",
                 "xp_font_cache_release", *wrapper, CLEAR]
        spec = dict(routes=dict(route=dict(segments=steps)))
        rebind.rebind_plain(spec, by_name, dict(edges=[]), edge, blocks)
        self.edges = self.edges[len(STORAGE):]
        return spec["routes"]["route"]["segments"]

    def test_follows_the_jump_past_a_folded_wrapper(self):
        """The comparison image jumps past the wrapper, which stays linked for other callers."""
        path = [rebind.FONT_RELEASE, rebind.FONT_PRESENTATION, rebind.FONT_RELEASE_NOW, CLEAR]
        links = {a: [b] for a, b in zip(path, path[1:])}
        links[rebind.FONT_WRAPPER] = [rebind.FONT_PRESENTATION]
        self.assertEqual(self.rebind(links=links), [PREPARE, rebind.PLAIN_PREPARE, *path])
        self.assertEqual(self.edges, list(zip(path, path[1:])))

    def test_keeps_a_linked_wrapper(self):
        links = {rebind.FONT_RELEASE: [rebind.FONT_WRAPPER]}
        self.assertEqual(self.rebind(links=links),
                         [PREPARE, rebind.PLAIN_PREPARE, rebind.FONT_RELEASE, rebind.FONT_WRAPPER, CLEAR])
        self.assertEqual(self.edges, [])

    def test_rejects_a_missing_jump(self):
        """No frame is dropped when the image has another shape."""
        links = {rebind.FONT_RELEASE: [rebind.FONT_PRESENTATION], rebind.FONT_PRESENTATION: ["other"],
                 rebind.FONT_RELEASE_NOW: [CLEAR]}
        with self.assertRaises(AssertionError):
            self.rebind(links=links)


if __name__ == "__main__":
    unittest.main()
