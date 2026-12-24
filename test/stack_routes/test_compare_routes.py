"""The route list of the comparison image rejects stale and new entries."""

import json
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest import mock

import compare_routes as compare
from linked import ConfigError
import list_frame

HEADER = "BaseTheme::drawHeader(GfxRenderer const&, Rect)"
CHROME = compare.CHROME_CPP + "GfxRenderer&)"
DIRECT = compare.KEYBOARD + "::<" + compare.KEYS + ">"


def painter(*targets):
    return "\n".join(f"4200: 0000 jal 4300 <{name}>" for name in targets)


def theme(*slots):
    return "\n".join(f"4200:\tlw\ta5,0(a0)\n4204:\tlw\ta6,{slot}(a5)\n4208:\tjr\ta6" for slot in slots)


class CompareRoutes(unittest.TestCase):
    def setUp(self):
        simple = painter(compare.TRY, compare.PAINT)
        self.blocks = {compare.MODES: simple, compare.TRANSFER: simple,
                       DIRECT: simple + "\n" + painter(compare.KEYBOARD_PAINT),
                       compare.KEYBOARD_PAINT: painter(*compare.KEYBOARD_CALLS), CHROME: theme(16, 20)}
        self.linked = {name: {} for name in (*self.blocks, compare.TRY)}
        self.routes = {name: dict(segments=["task", compare.POPUP]) for name in compare.POPUPS}
        self.routes["mode-chrome-f3c6a597-0"] = dict(segments=[compare.MODES, compare.MODES_CPP, HEADER])
        self.routes["rust-keyboardentry-header"] = dict(segments=[DIRECT, CHROME, HEADER, "tokens"])
        self.routes["kept"] = dict(segments=["task", compare.MODES_CPP, "text"])

    def retire(self):
        return compare.retire(self.routes, self.linked, self.blocks)

    def test_listed_routes_leave_with_evidence(self):
        proof = self.retire()
        self.assertEqual(list(self.routes), ["kept"])
        self.assertEqual(proof.keys(), compare.RETIRED)
        self.assertEqual(len(proof["mode-chrome-f3c6a597-0"]["sites"]), 2)
        self.assertEqual(proof["rust-keyboardentry-header"]["chrome"].keys(), set(compare.CHROME_SLOTS.values()))

    def test_linked_code(self):
        for name in (compare.POPUP, compare.MODES_CPP, compare.MODES_RECORDER):
            with self.subTest(name), self.assertRaisesRegex(ValueError, "is linked"):
                compare.retire(self.routes, {**self.linked, name: {}}, self.blocks)

    def test_new_missing_route(self):
        self.routes["new"] = dict(segments=["task", compare.MODES_CPP, HEADER])
        with self.assertRaisesRegex(ValueError, r"band routes: new \['new'\]"):
            self.retire()

    def test_stale_entry(self):
        del self.routes["owned-menu-popup-theme"]
        with self.assertRaisesRegex(ValueError, "popup routes.*gone.*owned-menu-popup-theme"):
            self.retire()

    def test_header_routes_stay_in_the_release_image(self):
        chain = self.routes["rust-keyboardentry-header"]["segments"]
        self.assertTrue(compare.absent_header(chain, self.linked))
        self.assertFalse(compare.absent_header(chain, {}))

    def test_painter_that_records_bands(self):
        for name in (compare.BAND, compare.MODES_RECORDER, compare.RECORDER + "show"):
            self.blocks[compare.MODES] = painter(compare.TRY, compare.PAINT, name)
            with self.subTest(name), self.assertRaisesRegex(ValueError, "records bands"):
                self.retire()
        self.blocks[compare.TRANSFER] = painter(compare.TRY)
        with self.assertRaisesRegex(ValueError, "does not call"):
            compare.web_bands(self.blocks)

    def test_keyboard_chrome_with_a_header(self):
        for body, error in ((theme(16, 20, 24), "other theme calls"), (theme(16), "other theme calls"),
                            (theme(16, 20) + "\n" + painter(HEADER), "calls a header")):
            self.blocks[CHROME] = body
            with self.assertRaisesRegex(ValueError, error):
                self.retire()

    def test_keyboard_painter(self):
        with self.assertRaisesRegex(ValueError, "keyboard recorder"):
            compare.direct_keyboard({compare.RECORDER + "show": {}}, self.blocks)
        for target in compare.KEYBOARD_CALLS:
            rest = [name for name in compare.KEYBOARD_CALLS if name != target]
            with self.subTest(target), self.assertRaisesRegex(ValueError, "does not call"):
                compare.direct_keyboard({}, {**self.blocks, compare.KEYBOARD_PAINT: painter(*rest)})
        with self.assertRaisesRegex(ValueError, "does not bind"):
            compare.direct_keyboard({}, {**self.blocks, DIRECT: painter(compare.TRY, compare.PAINT)})

    def test_screens_without_a_recorder(self):
        resources = {resource for name, (resource, _) in list_frame.SCREENS.items() if name not in compare.UNRECORDED}
        frame = dict.fromkeys(resources | {"screen"}, 0)
        self.assertLessEqual(compare.UNRECORDED, list_frame.SCREENS.keys())
        for name, error in ((next(iter(resources)), r"new \['"), (None, "Missing the recorder of Hub")):
            image = SimpleNamespace(frame={n: 0 for n in frame if n != name}, blocks={}, outgoing=lambda n: ())
            with mock.patch.object(list_frame, "linked", return_value=True), \
                    self.assertRaisesRegex(ConfigError, error):
                list_frame.headers(image, ["render"], compare.UNRECORDED)
        image.frame[list_frame.SCREENS["Wifi"][0]] = 0
        with mock.patch.object(list_frame, "linked", return_value=True), \
                self.assertRaisesRegex(ConfigError, r"gone \['Wifi'\]"):
            list_frame.headers(image, ["render"], compare.UNRECORDED)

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
