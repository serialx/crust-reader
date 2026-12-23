"""Guard the reader pages, their action labels and the owners excluded around them."""

from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from linked import ConfigError
import replay
import replay_owners as owners
import replay_reader as reader
import xtc_page as xtc

EPUB = "<xp_ffi::app::epub::EpubSession>::"


def labels():
    page = reader.Reader.__new__(reader.Reader)
    for name in ("popup", "strip", "prepare", "reset", "raster", "list_action", "capture", "strip_ready"):
        setattr(page, name, name)
    page.detach = reader.ACTION + "detach"
    page.visit, page.paint, page.feed = "xp_reader_action_visit", "xp_reader_action_paint", "xp_reader_action_feed"
    page.request, page.release_pixels = "xp_reader_action_popup", "xp_reader_action_release_pixels"
    page.fixed = {"popup": {"refresh", "flash", "remember"}}
    page.xtc = xtc.Routes.__new__(xtc.Routes)
    page.xtc.lend, page.xtc.list, page.xtc.storage = "lend", "list", "storage"
    page.xtc.plan, page.xtc.measure = {"valid", "record"}, "measure"
    page.published = {"store"}
    return page


class ReaderReplay(unittest.TestCase):
    def test_every_premise_is_pinned(self):
        manifest = Path(reader.__file__).with_name("reader-replay.sha256")
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            files = []
            for line in manifest.read_text().splitlines():
                name = line.split()[1]
                file = root / name
                file.parent.mkdir(parents=True, exist_ok=True)
                file.write_bytes((owners.ROOT / name).read_bytes())
                files.append(file)
            reader.check_sources(root)
            for file in files:
                with self.subTest(file=file):
                    original = file.read_bytes()
                    file.write_bytes(original + b"// changed\n")
                    with self.assertRaisesRegex(ConfigError, "Review EPUB page replay"):
                        reader.check_sources(root)
                    file.write_bytes(original)

    def test_missing_swapped_and_new_slots(self):
        lines = replay.POLICY.read_text().splitlines()
        slots = replay.bindings(lines, {line.split()[2] for line in lines if line.startswith("rustslot ")})
        reader.check_slots(slots)
        for group in slots.values():
            for slot in list(group):
                if slot not in reader.SLOTS:
                    continue
                original = group.pop(slot)
                with self.assertRaisesRegex(ConfigError, "Review EPUB page bindings"):
                    reader.check_slots(slots)
                group[slot] = "other"
                with self.assertRaisesRegex(ConfigError, "Review EPUB page bindings"):
                    reader.check_slots(slots)
                group[slot] = original
        slots["band"]["EpubThird.DetachedRows.band"] = "xp_epub_rows_band"
        reader.check_slots(slots)  # Another group belongs to its own row.
        slots["band"]["EpubOnce.DetachedRows.scratch"] = "xp_epub_rows_band"
        with self.assertRaisesRegex(ConfigError, "Review EPUB page bindings"):
            reader.check_slots(slots)

    def test_linked_tables(self):
        names = sorted(reader.DETACHED | {"xp_epub_page_replay", reader.ROOT})
        functions = {name: dict(address=f"{0x42000000 + 16 * i:x}") for i, name in enumerate(names)}
        address = lambda name: int(functions[name]["address"], 16) if name else 0
        mention = lambda name: f'addi # {functions[name]["address"]} <{name}>\n'
        pages = "xp_ffi::app::epub::render::pages::"
        tables = [(module + "detach", module + table, row) for module, group in
                  ((pages, reader.TABLES), (reader.ACTION, reader.LABELS)) for table, row in group.items()]
        words = {0x3c000000 + 64 * i: [address(n) for n in row] + [0] * (7 - len(row))
                 for i, (_, _, row) in enumerate(tables)}
        blocks = {pages + "publish": mention(reader.ROOT), reader.ROOT: mention(reader.ROOT),
                  "xp_epub_page_actions": mention("xp_epub_page_replay") + mention(reader.ROOT),
                  "xp_native_reader_source": "jal <GfxRenderer::publishPresentation>"}
        for (caller, table, _), at in zip(tables, words):
            blocks[caller] = blocks.get(caller, "") + f"lui # {at:x} <{table}>\n"
        with patch.object(reader, "_elf_words", lambda elf, at, count: words[at]):
            self.assertEqual(set(reader.tables(functions, blocks, b"")),
                             {"ONCE", "SHARED", "REPEATED", "label ONCE", "label REPEATED",
                              "xp_epub_page_replay", "root"})
            for at, row in words.items():
                for i in range(7):
                    original, row[i] = row[i], 1
                    with self.subTest(table=at, word=i), self.assertRaisesRegex(ConfigError, "Changed EPUB page table"):
                        reader.tables(functions, blocks, b"")
                    row[i] = original
            for name, error in ((pages + "detach", "Missing EPUB page table"),
                                (reader.ACTION + "detach", "Missing EPUB page table label"),
                                ("xp_epub_page_actions", "Missing EPUB page callback"),
                                (pages + "publish", "Missing EPUB page root writer"),
                                ("xp_native_reader_source", "Missing EPUB page root writer")):
                with self.subTest(missing=name), self.assertRaisesRegex(ConfigError, error):
                    reader.tables(functions, dict(blocks, **{name: ""}), b"")
            # A new writer must state which owner it publishes.
            with self.assertRaisesRegex(ConfigError, "Missing EPUB page root writer"):
                reader.tables(functions, dict(blocks, other=mention(reader.ROOT)), b"")

    def test_font_identity_uses_the_date_bound(self):
        date, size = "HalFile::modificationTime()", "FsBaseFile::fileSize() const"
        direct = {date: {"lock", "date"}, reader.IDENTITY: {"lock", "date", size}, size: set()}
        frames = {date: 48, size: 0}
        physical = dict(roots={date: dict(returning=dict(bytes=1472))})
        self.assertEqual(reader.identity_tail(direct, physical, frames), 1424)
        for change in ({reader.IDENTITY: {"lock", "date", size, "open"}}, {size: {"read"}}):
            with self.assertRaisesRegex(ConfigError, "Changed font identity read"):
                reader.identity_tail({**direct, **change}, physical, frames)

    def test_every_stored_call_of_the_labels_is_bound(self):
        traces = {name: [("a", [], []), ("b", [], [])] for name in
                  (reader.ROOT, xtc.ROOT, reader.NOTICE, reader.BODY, reader.ACTION + "facts", f"<{reader.ACTION}Live>::popup", "xp_reader_action_feed")}
        traces["other"] = [("c", [], [])]  # Another module keeps its own proof.
        bound = {name: {"a", "b"} for name in traces if name != "other"}
        bound["other"] = set()
        reader.Reader.check_calls(traces, bound)
        for name in list(traces):
            if name == "other":
                continue
            with self.subTest(name), self.assertRaisesRegex(ConfigError, "Unbound call in the reader action labels"):
                reader.Reader.check_calls(traces, {**bound, name: {"a"}})

    def test_label_edges(self):
        page = labels()
        out = page.outgoing
        # A live visit returns before the capture starts.
        for root, target in ((reader.ROOT, "xp_epub_page_replay"), (xtc.ROOT, xtc.PAGE + "replay"),
                             (reader.NOTICE, "xp_dictionary_replay")):
            self.assertEqual(out(reader.BODY, {page.detach, "actions"}, "visitor", root, ()), {"actions", target})
            self.assertEqual(out(reader.BODY, {page.detach}, None, root, ()), {page.detach, target})
            self.assertEqual(out(page.detach, {page.prepare}, None, root, ()), {page.prepare, target})
        self.assertEqual(out("xp_epub_page_replay", {"freeze"}, "visitor", reader.ROOT, ()), {"freeze", page.visit})
        self.assertEqual(out("xp_epub_page_replay", {"freeze"}, None, reader.ROOT, ()), {"freeze"})
        self.assertEqual(out(page.visit, (), "visitor", reader.ROOT, ()), {"visitor"})
        self.assertEqual(out(page.popup, (), "visitor", reader.ROOT, ()), {"refresh", "flash", "remember"})
        # The strip reads the visited page or the band of a capture.
        epub, page_xtc, notice = {"xp_epub_page_paint"}, xtc.PAINT, {"xp_dictionary_paint"}
        # A label table alone does not say which page it covers.
        every = epub | page_xtc | notice
        for visitor, root, rows in (("visitor", reader.ROOT, epub), ("visitor", xtc.ROOT, page_xtc),
                                    ("visitor", reader.NOTICE, notice),
                                    (None, page.paint, every), (None, page.feed, every)):
            self.assertEqual(out(page.strip, (), visitor, root, ()), rows)
            self.assertEqual(out(page.paint, (), visitor, root, ()), rows)
        epub = {"xp_epub_rows_band", "xp_epub_repeat_band"}
        for root, rows in ((reader.ROOT, epub), (xtc.ROOT, xtc.BAND), (reader.NOTICE, {"xp_dictionary_page_band"}),
                           (reader.OPERATIONS["band"], epub | xtc.BAND | {"xp_dictionary_page_band"})):
            self.assertEqual(out(page.strip, (), None, root, ()), rows)
        # The first EPUB capture owns pixels. A later sleep picture rebuilds them.
        # The first XTC capture opens its file for the labels.
        self.assertEqual(out(page.strip_ready, (), None, reader.ROOT, ()), set())
        opened = {"xp_xtc_prepare", "xp_list_frozen_bytes"}
        self.assertEqual(out(page.strip_ready, (), None, xtc.ROOT, ()), opened)
        # The page of the lookup notice always holds its strip (publication.rs: rows).
        self.assertEqual(out(page.strip_ready, (), None, reader.NOTICE, ()), set())
        self.assertEqual(out(page.reset, (), None, reader.NOTICE, ()), {"xp_dictionary_page_release"})
        self.assertEqual(out(page.release_pixels, (), None, reader.NOTICE, ()), {"xp_dictionary_page_release_pixels"})
        # It never enters the XTC list or its parser.
        self.assertEqual(out("list", {"kept"}, "visitor", reader.NOTICE, ()), {"kept"})
        self.assertEqual(out(page.strip_ready, (), None, reader.OPERATIONS["prepare"], ()),
                         {"xp_epub_rows_prepare", "xp_epub_repeat_prepare", "xp_dictionary_page_prepare"} | opened)
        self.assertEqual(out(page.reset, (), None, xtc.ROOT, ()), xtc.RELEASE)
        self.assertEqual(out(page.release_pixels, (), None, xtc.ROOT, ()), {"xp_xtc_release_pixels"})
        self.assertEqual(out(page.reset, (), None, reader.ROOT, ()), {"xp_epub_rows_release", "xp_epub_repeat_release"})
        self.assertEqual(out("adopt", (), None, reader.ROOT, [dict(kind="release")]),
                         {"xp_epub_rows_release", "xp_epub_repeat_release"})
        self.assertEqual(out("reader", (), "visitor", reader.ROOT, [dict(kind=reader.PAINT)]), {page.paint})
        # The page copy of a percent dialog starts above the root, but it is an EPUB page too.
        self.assertEqual(out(page.detach, {page.prepare}, None, page.capture, ()), {page.prepare, "xp_epub_page_replay"})
        self.assertEqual(out(page.strip_ready, (), None, page.capture, ()), set())
        self.assertEqual(out(xtc.PAGE + "replay", {"kept"}, None, page.capture, ()), {"kept"})
        with self.assertRaisesRegex(ConfigError, "Unresolved list raster"):
            out(page.raster, (), "visitor", reader.ROOT, ())

    def test_a_label_update_only_stores_the_root(self):
        source, publish, store = "xp_native_reader_source", reader.ACTION + "publish", "GfxRenderer::publishPresentation(x)"
        direct = {"popup": {publish}, publish: {source}, source: {store, "viewer::source(x)"}, "viewer": {source}}
        blocks = {publish: f"1: x li a1,1\n2: x jalr -1(ra) # 9 <{source}>\n"}
        self.assertEqual(reader.published(direct, blocks, {"popup"}), {store})
        self.assertEqual(labels().outgoing(source, direct[source], "visitor", reader.ROOT, ()), {"store"})
        with self.assertRaisesRegex(ConfigError, "Review the reader source operations"):
            reader.published(direct, blocks, {"popup", "viewer"})
        for change in (("a1,1", "a1,7"), ("jalr", "jr"), ("2:", "3: x jalr a5\n2:")):
            with self.subTest(change), self.assertRaisesRegex(ConfigError, "Changed reader root publication"):
                reader.published(direct, {publish: blocks[publish].replace(*change)}, {"popup"})

    def test_only_a_notice_reaches_the_label_popup(self):
        page = labels()
        option = reader.OPTION_VISIT
        notice = reader.ANON + "drawSourcePopup(GfxRenderer const&)::_FUN(void*, PresentationRows&)"
        for visitor in (option, notice):
            self.assertEqual(page.outgoing(visitor, {page.list_action}, visitor, reader.ROOT, ()), {page.request})
        self.assertEqual(page.outgoing("ScreenshotUtil::f", {page.list_action}, "ScreenshotUtil::f", reader.ROOT, ()), set())
        # The label update refuses an option dialog before it allocates.
        self.assertEqual(page.outgoing(page.request, {page.popup}, option, reader.ROOT, ()), set())
        self.assertEqual(page.outgoing(page.request, {page.popup}, notice, reader.ROOT, ()), {page.popup})

    def test_only_reader_overlays_and_sleep_can_cover_a_page(self):
        def reason(*chain, target=reader.ROOT):
            return owners.exclusion(chain, "capture", target)

        for name in reader.REPLACED:
            self.assertEqual(reason(name + "render"), "epub-replaced")
        self.assertEqual(reason(EPUB + "load_book"), "epub-before-page")
        for name in (EPUB + "render", EPUB + "book_popup", EPUB + "loan_wifi_result", owners.AFTER_JOIN,
                     owners.BEFORE_SLEEP, "xp_native_sleep_capture", "unknown"):
            self.assertIsNone(reason(name))
        # Nothing is excluded for the XTC page.
        for name in (*reader.REPLACED, EPUB + "load_book", owners.AFTER_JOIN):
            self.assertIsNone(reason(name, target=xtc.ROOT))
        for name in ("SerialScreenshotState writeSerialScreenshot(...)", "presentTransientPopup(...)"):
            self.assertIsNone(reason(name, target="xp_xtc_prepare"))
        # Only sleep asks for an EPUB capture that can be prepared again.
        for target in sorted(reader.REPEATABLE):
            self.assertEqual(reason("SerialScreenshotState writeSerialScreenshot(...)", target=target),
                             "single-screenshot")
            self.assertEqual(reason("presentTransientPopup(...)", target=target), "single-popup")
            self.assertIsNone(reason("xp_native_sleep_capture", target=target))
        self.assertLessEqual({"xp_reader_action_prepare", "xp_reader_action_release_pixels"}, reader.REPEATABLE)
        for target in reader.DETACHED - reader.REPEATABLE:
            self.assertIsNone(reason("presentTransientPopup(...)", target=target))


if __name__ == "__main__":
    unittest.main()
