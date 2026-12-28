"""Guard the viewer as a stored source: its arms, its rows and the screens beside it."""

import unittest
from unittest.mock import patch

from linked import ConfigError
import popup_layer as popups
import replay
import replay_owners as owners
import replay_reader as reader
from test_replay_reader import NATIVE, labels
import viewer_page as page
import viewer_replay as viewer

TR = viewer.DEVICE + "tr"
ERROR = page.SCENE + "paint"
CAPTURE = popups.CAPTURE


def linked():
    names = (page.ROOT, page.BARE, page.REMEMBER, page.PAINT, page.BAND, page.RELEASE)
    functions = {n: dict(address=f"{0x42000000 + 16 * i:x}") for i, n in enumerate(names)}
    mention = lambda n: f'addi # {functions[n]["address"]} <{n}>\n'
    blocks = {
        page.SCREEN + "publish": mention(page.ROOT) + f"jal <{page.PUBLISH}>\n",
        page.ROOT: "".join(map(mention, (page.ROOT, page.BARE, page.REMEMBER))),
        page.LEND: mention(page.PAINT) + f"addi # 3c000000 <{viewer.DEVICE}rows::IMAGE_ROWS>\n",
        page.HINTS: f"1:\tli\ta0,0\n2:\tjal\t42 <{page.PREPARE}>\n",
    }
    at = lambda n: int(functions[n]["address"], 16)
    return functions, blocks, [at(page.BAND), at(page.RELEASE), 0, 0, 0, 0, 0]


class ViewerPage(unittest.TestCase):
    def test_missing_frame_table(self):
        slots = {"all": page.SLOTS}
        page.check_slots(slots, composed=False)
        with self.assertRaisesRegex(ConfigError, "Review viewer page bindings"):
            page.check_slots(slots)

    def test_missing_swapped_and_new_slots(self):
        lines = replay.POLICY.read_text().splitlines()
        slots = replay.bindings(lines, {line.split()[2] for line in lines if line.startswith("rustslot ")})
        page.check_slots(slots)
        for group in slots.values():
            for slot in set(group) & (page.SLOTS.keys() | page.FRAME_SLOTS.keys()):
                original = group.pop(slot)
                with self.assertRaisesRegex(ConfigError, "Review viewer page bindings"):
                    page.check_slots(slots)
                group[slot] = "other"
                with self.assertRaisesRegex(ConfigError, "Review viewer page bindings"):
                    page.check_slots(slots)
                group[slot] = original
        # A second preparation of an image would open the decoder below a sleep picture.
        slots["prepare"]["ViewerImage.DetachedRows.prepare"] = "xp_viewer_image_prepare"
        with self.assertRaisesRegex(ConfigError, "Review viewer page bindings"):
            page.check_slots(slots)

    def test_recorded_viewer_requires_both_sides_of_the_font_loan(self):
        functions, blocks, words = linked()
        functions["xp_viewer_paint"] = {}
        capture = viewer.DEVICE + "pages::capture"
        plane = viewer.DEVICE + "pages::paint_plane"
        edges = {page.HINTS: capture, capture: plane, plane: viewer.DEVICE + "pages::hint_strip"}
        blocks.update({src: f"jal <{dst}>\n" for src, dst in edges.items()})
        with patch.object(page, "_elf_words", lambda elf, at, count: words):
            page.evidence(functions, blocks, b"")
            for caller in edges:
                with self.subTest(caller=caller), self.assertRaisesRegex(ConfigError, "Changed viewer hint capture"):
                    page.evidence(functions, {**blocks, caller: "jal <other>\n"}, b"")

    def test_linked_writers_table_and_request(self):
        functions, blocks, words = linked()
        with patch.object(page, "_elf_words", lambda elf, at, count: words):
            self.assertEqual(set(page.evidence(functions, blocks, b"")),
                             {page.ROOT, page.BARE, page.REMEMBER, page.PAINT, "IMAGE_ROWS"})

            def fails(text, **change):
                with self.assertRaisesRegex(ConfigError, text):
                    page.evidence(functions, {**blocks, **change}, b"")

            for name in (page.ROOT, page.BARE, page.REMEMBER, page.PAINT):
                ref = f'addi # {functions[name]["address"]} <{name}>\n'
                fails("Review users of", other=ref)
                fails("Review users of", **{n: b.replace(ref, "") for n, b in blocks.items()})
            fails("Changed viewer publication", **{
                page.SCREEN + "publish": blocks[page.SCREEN + "publish"].replace(page.PUBLISH, "other")})
            fails("Missing viewer image table", **{page.LEND: blocks[page.LEND].replace("IMAGE_ROWS", "OTHER")})
            hints = blocks[page.HINTS]
            for changed in (hints.replace("a0,0", "a0,2"), hints + hints, hints.replace(page.PREPARE, "other")):
                fails("Changed viewer hint capture", **{page.HINTS: changed})
            for i in range(7):
                original, words[i] = words[i], 1
                fails("Changed viewer image table")
                words[i] = original

    def test_page_aligned_image_table(self):
        functions, blocks, words = linked()
        table = f"{viewer.DEVICE}rows::IMAGE_ROWS"
        body = (blocks[page.LEND].splitlines()[0] + "\n"
                "1: lui a2,0x3c4b8\n2: mv a2,a2\n3: mv a0,s4\n4: mv a1,s0\n"
                "5: auipc ra,0xffe9f\n6: jalr 334(ra) # 42076cc4 <xp_native_splash_adopt>\n")
        from unittest.mock import Mock
        symbols = Mock()
        symbols.read_text.return_value = f"3c4b8000 0000001c r {table}\n"
        with patch.object(page, "_elf_words", return_value=words) as load:
            def check(code):
                page.evidence(functions, {**blocks, page.LEND: code}, b"", symbols)

            check(body)
            load.assert_called_once_with(b"", 0x3c4b8000, 7)
            for bad in ("0x3c4b8", "a2,a2", "xp_native_splash_adopt"):
                with self.assertRaisesRegex(ConfigError, "Missing viewer image table"):
                    check(body.replace(bad, "other"))
            with self.assertRaisesRegex(ConfigError, "Missing viewer image table"):
                check(body + body[body.index("1: lui"):])
            words[1] += 4
            with self.assertRaisesRegex(ConfigError, "Changed viewer image table"):
                check(body)

    def test_inlined_hint_wrapper(self):
        functions, blocks, words = linked()
        body = blocks.pop(page.HINTS)
        with patch.object(page, "_elf_words", return_value=words):
            with self.assertRaisesRegex(ConfigError, "Review viewer hint bodies"):
                page.evidence(functions, blocks, b"")
            blocks[page.PAGE_HINTS] = body
            page.evidence(functions, blocks, b"")
            with self.assertRaisesRegex(ConfigError, "Changed viewer hint capture"):
                page.evidence(functions, {**blocks, page.PAGE_HINTS: body.replace("a0,0", "a0,1")}, b"")
            with self.assertRaisesRegex(ConfigError, "Review viewer hint bodies"):
                page.evidence(functions, {**blocks, page.HINTS: body}, b"")

    def test_callback_on_a_page_start(self):
        functions, blocks, words = linked()
        old, new = functions[page.BARE]["address"], "421c1000"
        functions[page.BARE]["address"] = new
        pair = "1:\t421c1337\tlui\tt1,0x421c1\n2:\t00030313\tmv\tt1,t1\n"
        blocks[page.ROOT] = blocks[page.ROOT].replace(f"addi # {old} <{page.BARE}>\n", pair)
        with patch.object(page, "_elf_words", lambda elf, at, count: words):
            self.assertEqual(len(page.evidence(functions, blocks, b"")[page.BARE][page.ROOT]), 1)
            root = blocks[page.ROOT]
            for change in ({page.ROOT: root.replace("mv\tt1,t1", "mv\tt1,t2")},
                           {page.ROOT: root.replace("0x421c1", "0x421c2")}, {"other": pair}):
                with self.assertRaisesRegex(ConfigError, "Review users of"):
                    page.evidence(functions, {**blocks, **change}, b"")

    def test_each_base_keeps_its_own_calls(self):
        out = lambda n, children, arm, visit=None: page.outgoing(n, set(children), arm, NATIVE, visit, "bridge")
        root = {reader.BODY, page.DELIVER, TR}
        self.assertEqual(out(page.ROOT, root, page.FRAME), {page.DELIVER, TR})
        self.assertEqual(out(page.ROOT, root, page.IMAGE), {reader.BODY})
        self.assertEqual(out(page.ROOT, root, page.ERROR), {reader.BODY})
        # A dialog or a white page never decodes. The popup base of viewer_replay.py does.
        self.assertEqual(out(page.DELIVER, {viewer.LOAD, page.HINTS, "confirmation"}, page.FRAME), {"confirmation"})
        bare = {ERROR, viewer.LOAD, page.HINTS, page.LEND, "drop"}
        self.assertEqual(out(page.BARE, bare, page.IMAGE), bare - {ERROR})
        self.assertEqual(out(page.BARE, bare, page.ERROR), {ERROR, "drop"})
        direct = bare - {page.HINTS} | {page.PAGE_HINTS}
        self.assertEqual(out(page.BARE, direct, page.IMAGE), direct - {ERROR})
        self.assertEqual(out(page.BARE, direct, page.ERROR), {ERROR, "drop"})
        self.assertEqual(out(page.DELIVER, {viewer.LOAD, page.PAGE_HINTS}, page.FRAME), set())
        with self.assertRaisesRegex(ConfigError, "Changed viewer image page"):
            out(page.BARE, direct | bare, page.IMAGE)
        for missing in bare - {"drop"}:
            with self.assertRaisesRegex(ConfigError, "Changed viewer (error|image) page"):
                out(page.BARE, bare - {missing}, page.IMAGE)
        requests = {NATIVE.capture, NATIVE.scene, NATIVE.list, "lend"}
        self.assertEqual(out("bridge", requests, page.IMAGE), {NATIVE.capture})
        self.assertEqual(out("bridge", requests, page.ERROR), {NATIVE.scene, "lend"})
        self.assertEqual(out("bridge", requests, page.FRAME), requests)
        # A visit runs below the image or the frame. A copy adopts rows there.
        adopt = "xp_native_splash_adopt"
        self.assertEqual(out(page.LEND, {adopt, "free"}, page.IMAGE, "visit"), {"free", "visit"})
        self.assertEqual(out(page.LEND, {adopt, "free"}, page.IMAGE), {adopt, "free"})
        frame = {NATIVE.restore, NATIVE.detach, "kept"}
        self.assertEqual(out(NATIVE.deliver, frame, page.ERROR, "visit"), {"kept", "visit"})
        # The error page has no layers. Only the page of FRAME can hold saved popups.
        self.assertEqual(out(NATIVE.deliver, frame, page.ERROR), {NATIVE.detach, "kept"})
        self.assertEqual(out(NATIVE.paint, frame, page.ERROR, "visit"), {NATIVE.detach, "kept"})
        for visitor in (None, "visit"):
            self.assertEqual(out(NATIVE.deliver, frame, page.FRAME, visitor), frame)
            self.assertEqual(out(NATIVE.paint, frame, page.FRAME, visitor), frame)

    def test_labels_cover_each_kind_of_page(self):
        labelled = labels()
        out = lambda n, arm, visitor=None: labelled.outgoing(n, set(), visitor, page.ROOT, (), arm)
        for arm, paint, band, release in ((page.IMAGE, page.PAINT, page.BAND, page.RELEASE),
                                          (page.ERROR, NATIVE.paint, NATIVE.band, NATIVE.release)):
            self.assertEqual(out(reader.BODY, arm), {page.BARE})
            self.assertEqual(out(labelled.paint, arm, "visitor"), {paint})
            self.assertEqual(out(labelled.strip, arm), {band})
            self.assertEqual(out(labelled.reset, arm), {release})
            # Neither page can be prepared a second time.
            self.assertEqual(out(labelled.strip_ready, arm), set())
            self.assertEqual(out(labelled.release_pixels, arm), set())
        self.assertEqual(out(labelled.raster, page.ERROR, "visitor"), set())
        with self.assertRaisesRegex(ConfigError, "Unresolved list raster"):
            out(labelled.raster, page.IMAGE, "visitor")

    def test_paint_clears_the_image_before_its_popup(self):
        self.assertEqual(page.arms(("home", CAPTURE)), page.ARMS)
        self.assertEqual(page.arms((page.SCREEN + "paint", CAPTURE)), (page.FRAME, page.ERROR))
        # The source order is the premise. bands.rs is pinned in replay-owners.sha256.
        body = (viewer.RUST / "crates/xp-ffi/src/app/viewer/device/bands.rs").read_text()
        body = body[body.index("pub(super) fn paint(&self, v: &mut Visit"):]
        self.assertLess(body.index("r.base = Base::Uncommitted;"), body.index("popup(&mut out"))

    def test_only_the_viewer_its_dialog_and_sleep_can_cover_it(self):
        def reason(*chain, mode="capture"):
            return owners.exclusion(chain, mode, page.ROOT)

        for name in owners.BESIDE_VIEWER:
            self.assertEqual(reason(name + "x", CAPTURE), "viewer-replaced")
        self.assertIn("<xp_ffi::app::home::Home>::", owners.BESIDE_VIEWER)
        self.assertEqual(reason(owners.AFTER_JOIN, CAPTURE), "viewer-replaced")
        self.assertEqual(reason(viewer.POPUP, CAPTURE), "viewer-private-source")
        for chain in ((page.SCREEN + "paint", CAPTURE), (owners.BEFORE_SLEEP, CAPTURE), ("unknown", CAPTURE),
                      ("xp_native_sleep_capture",), ("SerialScreenshotState writeSerialScreenshot(...)",),
                      ("<xp_ffi::app::frontlight::Panel>::render", CAPTURE)):
            self.assertIsNone(reason(*chain), chain)


if __name__ == "__main__":
    unittest.main()
