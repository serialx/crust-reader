"""Guard the picture decode below a dictionary page and the font scan of a page."""

import tempfile
import unittest
from pathlib import Path
from unittest import mock

from linked import ConfigError
import page_scan
import resident_decode as decode
import viewer_replay as viewer


def flat(root, premises):
    return {path: " ".join((root / path).read_text().split()) for path, _ in premises}


class Premises(unittest.TestCase):
    def test_sources_match_the_tree(self):
        decode.check_sources()
        page_scan.check_sources()

    def test_a_changed_decoder_stops_the_audit(self):
        texts = flat(decode.SOURCES, decode.PREMISES)
        for path, text in decode.PREMISES:
            with self.subTest(text=text), self.assertRaisesRegex(ConfigError, "Review the picture decode"):
                decode.check_sources({**texts, path: texts[path].replace(text, "")})
        path = "page_render/images/decode.rs"
        for name, start in decode.CLOCK.items():
            changed = texts[path].replace(start, start + " this.physical.scalar(FileOp::Close, 0);")
            self.assertNotEqual(changed, texts[path])
            with self.subTest(name=name), self.assertRaisesRegex(ConfigError, f"file operations of Decode::{name}"):
                decode.check_sources({**texts, path: changed})

    def test_a_scan_that_draws_a_picture_stops_the_audit(self):
        texts = flat(page_scan.RUST, page_scan.PREMISES)
        path = "xp-core/src/assets/image.rs"
        changed = texts[path].replace("if c.scanning { return 0; }", "s.diagnostic(6, 0, 0); if c.scanning { return 0; }")
        with self.assertRaisesRegex(ConfigError, "Review the page font scan"):
            page_scan.check_sources({**texts, path: changed})


class PageScan(unittest.TestCase):
    def setUp(self):
        self.pictures = {page_scan.SERVICES + "decode", page_scan.STATE + "cache"}
        self.direct = {page_scan.BODY: {page_scan.PAINT}, page_scan.PAINT: {page_scan.PAGE},
                       page_scan.PAGE: {"text"} | self.pictures}

    def test_only_the_scan_loses_the_pictures(self):
        seen = {}

        def longest(start, outgoing):
            seen.update({n: outgoing(n) for n in self.direct})
            return (start, "text"), 0

        self.assertEqual(page_scan.edge(self.direct, longest),
                         {(page_scan.BODY, page_scan.PAINT): ((page_scan.PAINT, "text"), 0)})
        self.assertEqual(seen[page_scan.PAGE], {"text"})
        self.assertEqual(self.direct[page_scan.PAGE], {"text"} | self.pictures)

    def test_a_missing_edge_stops_the_audit(self):
        for change, text in (({page_scan.BODY: set()}, "Missing page paint"),
                             ({page_scan.PAGE: {"text", page_scan.STATE + "cache"}}, "Missing picture painter"),
                             ({page_scan.PAGE: {"text", page_scan.SERVICES + "decode"}}, "Missing picture painter")):
            with self.subTest(text=text), self.assertRaisesRegex(ConfigError, text):
                page_scan.edge({**self.direct, **change}, None)


class ResidentDecode(unittest.TestCase):
    def test_the_decoder_reads_and_writes_through_the_readback(self):
        output = {n: decode.OUTPUT + n for n in ("read", "write")}
        lent = {f"{decode.NATIVE_JPEG}::{{lambda(jpeg_file_tag*, {n})}}" for n in ("read", "seek")}
        parsers = {"JPEGGetMoreData(x)", "JPEGParseInfo(x)"}
        own = {viewer.ANON + "jpegOpen(x)", viewer.ANON + "pageJpegOpen(x)"}
        names = {*output.values(), *lent, *parsers, *own, *(viewer.ANON + n + "x)" for n in decode.VIEWER_JPEG)}
        rows = [(viewer.UNDERLAY, viewer.READ, "file", ""), (viewer.UNDERLAY, "open", viewer.ANON + "jpegOpen(x)", ""),
                (viewer.UNDERLAY, "open", viewer.ANON + "pageJpegOpen(x)", ""), (None, "paint", "rows", "")]
        with mock.patch.object(viewer, "bindings", lambda *_: rows):
            edges = decode.bindings(names, {})
            self.assertEqual(edges[viewer.READ], {output["read"]})
            self.assertEqual(edges[viewer.WRITE], {output["write"]})
            self.assertEqual(edges["open"], {viewer.ANON + "pageJpegOpen(x)"})
            self.assertEqual(edges["JPEGParseInfo(x)"], lent)
            self.assertNotIn("paint", edges)
            with self.assertRaisesRegex(ConfigError, "lent JPEG stream"):
                decode.bindings(names - {min(lent)}, {})
            with self.assertRaisesRegex(ConfigError, "Expected one picture leaf"):
                decode.bindings(names - {output["read"]}, {})

    def test_the_picture_stream_opens_the_book(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        root = Path(temporary.name)
        source = root / "zip.rs"
        source.write_text("(leaves.file_open_read)(path)\n(leaves.file_read)(bytes)\n(leaves.log)(line)\n")
        archive = decode.ARCHIVE + "open"
        direct = {decode.IMAGE_STREAM: {archive}, archive: set()}
        traces = {archive: [(str(i), [archive], [f"zip.rs:{i}"]) for i in (1, 2, 3)]}
        leaves = dict(file_open_read="open leaf", file_read="read leaf", log="log leaf")
        with mock.patch.object(decode, "RUST", root), \
                mock.patch.object(viewer, "source_line", lambda at: source.read_text().splitlines()[int(at.split(":")[1]) - 1]):
            self.assertEqual(decode.book(direct, direct, traces, leaves), {archive: set(leaves.values())})
            with self.assertRaisesRegex(ConfigError, "does not reach the book file"):
                decode.book(direct, direct, {archive: traces[archive][:2]}, leaves)
            with self.assertRaisesRegex(ConfigError, "Unknown book service"):
                decode.book(direct, direct, traces, {k: v for k, v in leaves.items() if k != "log"})

    def test_recorded_workspace_can_be_gone(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            file = root / "rust/crates/xp-ffi/src/app/epub/logging.rs"
            file.parent.mkdir(parents=True)
            file.write_text("(self.log)(severity, origin, text)\n")
            file.with_name("zip.rs").write_text("(leaves.file_open_read)(path)\n(leaves.file_read)(bytes)\n")
            name = decode.IMAGE_STREAM
            folder = f"/old build/{file.parent.relative_to(root)}"
            traces = {name: [(str(i), [name], ["/library/core/src/iter.rs:1", f"{folder}/{loc}"])
                             for i, loc in enumerate(("logging.rs:1", "zip.rs:1", "zip.rs:2"))]}
            leaves = dict(file_open_read="open", file_read="read", log="log")
            self.assertEqual(decode.book({name}, {name: set()}, traces, leaves, root), {name: set(leaves.values())})
            with self.assertRaisesRegex(ConfigError, "app/epub/logging.rs"):
                decode.book({name}, {name: set()}, traces, leaves, root / "missing")

    def test_only_the_epub_logger_supplies_the_inlined_book_callbacks(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            path = "src/app/epub/logging.rs"
            (root / path).parent.mkdir(parents=True)
            source = "(self.log_enabled)(severity)\n(self.log)(severity, origin, text)\n"
            (root / path).write_text(source)
            (root / "other.rs").write_text(source)
            (root / "zip.rs").write_text("(leaves.file_open_read)(path)\n(leaves.file_read)(bytes)\n")
            name = decode.IMAGE_STREAM
            direct = {name: set()}
            leaves = {k: k for k in ("file_open_read", "file_read", "log_enabled", "log")}

            def linked(logger):
                locations = [f"{p}:{i}" for p in ("zip.rs", logger) for i in (1, 2)]
                traces = {name: [(str(i), [name], [loc]) for i, loc in enumerate(locations)]}
                return decode.book(direct, direct, traces, leaves)

            def line(location):
                file, number = location.split(":")
                return (root / file).read_text().splitlines()[int(number) - 1]

            with mock.patch.object(decode, "RUST", root), mock.patch.object(viewer, "source_line", line):
                self.assertEqual(linked(path), {name: set(leaves.values())})
                with self.assertRaisesRegex(ConfigError, "does not reach the book file"):
                    linked("other.rs")

    def test_recorded_endings_need_a_route(self):
        rows = dict(a=dict(chain=["x", "start", "y"], terminal_extra=8), b=dict(chain=["z"]))
        self.assertEqual(decode.recorded(rows, "start"), {(("start", "y"), 8)})
        with self.assertRaisesRegex(ConfigError, "No selected route reaches start"):
            decode.recorded(dict(b=rows["b"]), "start")


if __name__ == "__main__":
    unittest.main()
