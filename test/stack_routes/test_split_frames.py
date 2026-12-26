import unittest

import split_frames as split


class SplitFrames(unittest.TestCase):
    def setUp(self):
        self.edges = []

    def edge(self, a, b):
        self.assertTrue(any(c["name"] == b for c in self.calls[a]["calls"]), (a, b))
        self.edges.append((a, b))
        return dict(caller=a, callee=b)

    def rebind(self, chain, **calls):
        self.calls = {a: dict(calls=[dict(name=b) for b in bs]) for a, bs in calls["calls"].items()}
        routes = dict(route=dict(segments=list(chain)))
        self.proof = {}
        split.rebind(routes, self.calls, self.edge, self.proof)
        return routes["route"]["segments"]

    def test_inserts_the_linked_helper_path(self):
        render, initial, opened = (split.EPUB + n for n in ("render", "book_initial_section", "book_open_section"))
        calls = {render: [initial], initial: [opened], opened: ["read"], "read": []}
        self.assertEqual(self.rebind([render, "read"], calls=calls), [render, initial, opened, "read"])
        self.assertEqual(self.edges, [(render, initial), (initial, opened), (opened, "read")])
        self.assertEqual(len(self.proof["split frames"]["route"]), 3)

    def test_keeps_a_direct_call_and_an_unknown_one(self):
        initial, opened = split.EPUB + "book_initial_section", split.EPUB + "book_open_section"
        for calls in ({initial: ["read", opened], opened: ["read"], "read": []},
                      {initial: [opened], opened: [], "read": []}):
            with self.subTest(calls=calls):
                self.assertEqual(self.rebind([initial, "read"], calls=calls), [initial, "read"])
                self.assertEqual((self.edges, self.proof), ([], {}))

    def test_replaces_only_a_parent_that_returned(self):
        start, image, element = (split.STATE + n for n in ("start", "call_image", "image_element"))
        calls = {"feed": [start, element], start: [], element: [image], image: []}
        self.assertEqual(self.rebind(["feed", start, image], calls=calls), ["feed", element, image])
        self.assertEqual(self.edges, [("feed", element), (element, image)])
        self.edges.clear()
        calls[start] = [image]
        self.assertEqual(self.rebind(["feed", start, image], calls=calls), ["feed", start, image])
        self.assertEqual(self.edges, [])

    def test_section_popup_runs_from_begin(self):
        start, begin, fail, release = (split.SECTION + n for n in ("start", "begin", "fail_build", "release_build"))
        calls = {"open": [start, begin], start: [], begin: [fail], fail: [release], release: []}
        self.assertEqual(self.rebind(["open", start, release], calls=calls), ["open", begin, fail, release])
        self.assertEqual(self.edges, [("open", begin), (begin, fail), (fail, release)])

    def test_a_failed_image_logs_through_tail_jumps(self):
        extract, message, loaned = (split.EXTRACT, split.LOG + "message", split.LOG + "with_bytes")
        formatted = split.LOG + "formatted"
        # Neither jump is in the call list, so edge() must find it in the disassembly.
        calls = {extract: [message], message: [], loaned: [], formatted: []}
        jumps = []

        def edge(a, b):
            jumps.append((a, b))
            return dict(caller=a, callee=b)

        self.edge = edge
        self.assertEqual(self.rebind([extract, formatted], calls=calls), [extract, message, loaned, formatted])
        self.assertEqual(jumps, [(extract, message), (message, loaned), (loaned, formatted)])
        self.assertEqual(split.TAILS, set(jumps[1:]))

    def test_font_read_requires_every_link(self):
        recorded = [split.LOAD_FACE, split.READ_CALLBACK, split.READ_FILE]
        linked = [split.LOAD_FACE, split.PARSE, split.EXACT, split.READ_FILE]
        expected = list(zip(linked, linked[1:]))
        calls = {a: [b] for a, b in expected}
        calls[split.READ_FILE] = []
        self.assertEqual(self.rebind(recorded, calls=calls), linked)
        self.assertEqual(self.edges, expected)
        for caller, _ in expected:
            self.edges.clear()
            self.assertEqual(self.rebind(recorded, calls={**calls, caller: []}), recorded)
            self.assertEqual(self.edges, [])

    def test_inlined_progress_save_requires_a_direct_call(self):
        save, core, reverse = split.SAVE_POSITION, split.SAVE_CORE, split.REVERSE_NEW
        recorded = [save, core, reverse]
        for calls in ({save: [], reverse: []}, {save: [core, reverse], core: [reverse], reverse: []}):
            self.assertEqual(self.rebind(recorded, calls=calls), recorded)
            self.assertEqual(self.edges, [])
        self.assertEqual(self.rebind(recorded, calls={save: [reverse], reverse: []}), [save, reverse])
        self.assertEqual(self.edges, [(save, reverse)])

    def test_font_open_leaves_the_sdk_wrapper(self):
        recorded = [split.FONT_FILE, *split.WRAPPED, "volume"]
        calls = {split.FONT_FILE: [split.FONT_OPEN], split.FONT_OPEN: ["volume"], "volume": []}
        self.assertEqual(self.rebind(recorded, calls=calls), [split.FONT_FILE, split.FONT_OPEN, "volume"])
        self.assertEqual(self.edges, [(split.FONT_FILE, split.FONT_OPEN), (split.FONT_OPEN, "volume")])
        self.assertEqual(self.rebind(recorded[:2], calls=calls), [split.FONT_FILE, split.FONT_OPEN])
        # Other callers of the wrapper keep their route.
        self.edges.clear()
        calls = {split.FONT_FILE: [split.WRAPPED[0]], split.WRAPPED[0]: [split.WRAPPED[1]], split.WRAPPED[1]: ["volume"],
                 "volume": []}
        self.assertEqual(self.rebind(recorded, calls=calls), recorded)
        self.assertEqual(self.edges, [])

    def test_page_text_names_its_painting_step(self):
        glyphs, visual, text = split.GLYPHS, split.VISUAL, split.TEXT
        closure, = split.HELPERS[text]
        calls = {text: [closure], closure: [glyphs], glyphs: ["glyph"], "glyph": []}
        self.assertEqual(self.rebind([text, visual, "glyph"], calls=calls), [text, closure, glyphs, "glyph"])
        self.edges.clear()
        calls = {text: [visual], visual: ["glyph"], "glyph": []}
        self.assertEqual(self.rebind([text, visual, "glyph"], calls=calls), [text, visual, "glyph"])
        self.assertEqual(self.edges, [])


if __name__ == "__main__":
    unittest.main()
