"""Guard the stack route of a kept list: its owners, its tables and both halves of a replay."""

import ast
from pathlib import Path
import struct
import tempfile
import unittest

import kept_routes as kept
from linked import ConfigError

GROUPS = kept.RUST
DESTROY = {n: n.removesuffix("rows") + "destroy" for n in kept.RUST}
PORTS = {kept.PORT: set(kept.RUST), kept.RELEASE: set(DESTROY.values())}


def image(rust=DESTROY, extra=()):
    """One loaded segment with a {rows, destroy} table for each owner."""
    names = [*DESTROY, *DESTROY.values(), "other", *extra]
    functions = {n: dict(address=f"{0x42000000 + 16 * i:x}") for i, n in enumerate(names)}
    at = lambda n: int(functions[n]["address"], 16)
    data = b"".join(struct.pack("<II", at(rows), at(destroy)) for rows, destroy in rust.items())
    head = bytearray(84)
    struct.pack_into("<I", head, 28, 52)
    struct.pack_into("<HH", head, 42, 32, 1)
    struct.pack_into("<IIIII", head, 52, 1, 84, 0x3C000000, 0, len(data))
    return functions, bytes(head) + data


class DistrictTable(unittest.TestCase):
    # The two matches in the district ELF. The second is inside the Ukrainian trie.
    home = "xp_home_kept_rows"
    address, rows, destroy = 0x3C4BA8CC, 0x421E8134, 0x421E8164
    trie = 0x3C4F3D54
    symbols = ["3c4f3d54 0000393c r xp_layout::hyphen::data::UK"]

    def audit(self, *tables):
        functions, elf = image()
        functions[self.home]["address"] = f"{self.rows:x}"
        functions[DESTROY[self.home]]["address"] = f"{self.destroy:x}"
        data = bytearray(elf[84:])
        data[:8] = b"".join(struct.pack("<II", self.rows, end) for end in tables)
        data.extend(bytes(self.trie - self.address - len(data)))
        data.extend((kept.ROOT / "rust/crates/xp-layout/data/hyph/uk.bin").read_bytes())
        self.assertEqual(struct.unpack_from("<II", data, 0x3C4F6248 - self.address), (self.rows, 0x4FC4CD22))
        head = bytearray(elf[:84])
        struct.pack_into("<III", head, 60, self.address, 0, len(data))
        return kept.owners(functions, bytes(head + data), PORTS, self.symbols)

    def test_only_the_data_word_is_ignored(self):
        _, evidence = self.audit(self.destroy)
        self.assertEqual(evidence[self.home], dict(address="3c4ba8cc", words=[self.rows, self.destroy]))

    def test_a_symbol_without_the_trie_bytes_is_not_proof(self):
        self.symbols = ["3c4ba8d4 00000008 r xp_layout::hyphen::data::UK", *self.symbols]
        with self.assertRaisesRegex(ConfigError, "Changed kept screen table of " + self.home):
            self.audit(self.destroy, self.destroy)

    def test_wrong_destroy_duplicate_and_missing_tables_are_refused(self):
        for tables in [(0x4FC4CD22,), (self.destroy, self.destroy), (self.destroy, 0x4FC4CD22), ()]:
            with self.subTest(tables=tables), self.assertRaisesRegex(ConfigError, "Changed kept screen table of " + self.home):
                self.audit(*tables)


class KeptRoutes(unittest.TestCase):
    def test_each_linked_table_gives_one_measured_group(self):
        groups, evidence = kept.owners(*image(), PORTS)
        self.assertEqual(groups, GROUPS)
        self.assertEqual({row["address"] for row in evidence.values()},
                         {f"{0x3C000000 + 8 * i:x}" for i in range(len(DESTROY))})

    def test_a_missing_or_doubled_table_is_refused(self):
        for name in DESTROY:
            with self.assertRaisesRegex(ConfigError, "Changed kept screen table"):
                kept.owners(*image({n: d for n, d in DESTROY.items() if n != name}), PORTS)
            with self.assertRaisesRegex(ConfigError, "Rust kept screen"):
                kept.owners(*image(), {**PORTS, kept.PORT: PORTS[kept.PORT] - {name}})

    def test_a_new_kind_of_owner_is_refused(self):
        with self.assertRaisesRegex(ConfigError, "Review native owners"):
            kept.owners(*image(extra=["OtherList::rows" + kept.SIGNATURE]), PORTS)
        with self.assertRaisesRegex(ConfigError, "Rust kept screen"):
            kept.owners(*image(), {**PORTS, kept.PORT: {*kept.RUST, "xp_later_kept_rows"}})
        with self.assertRaisesRegex(ConfigError, "Missing release"):
            kept.owners(*image(), {**PORTS, kept.RELEASE: set()})
        with self.assertRaisesRegex(ConfigError, "Changed kept screen table"):
            kept.owners(*image(dict.fromkeys(DESTROY, "other")), PORTS)

    def rows(self, groups=None):
        groups = groups or GROUPS
        paths = {"capture": [("loop", ("main", "capture"))], "visit": [("render", ("task", "visit"))],
                 kept.NEVER[0]: [("render", ("task", kept.NEVER[0]))]}
        return list(kept.measure(paths, paths, {"visit": "visitor"}, groups, ("owned",),
                                 lambda name, group: [(group, (name, group), 16)],
                                 lambda visitor: [((name, "deliver", visitor, "pixels"), 0) for name in GROUPS], len))

    def test_the_rebuild_returns_before_the_visitor_runs(self):
        rows = self.rows()
        self.assertEqual([r["kind"] for r in rows if r["prefix"][-1] == "capture"], [GROUPS[n] for n in sorted(GROUPS)])
        for row in rows:
            self.assertEqual(row["tail"][0], "owned")
            self.assertIn(row["tail"][1], kept.RUST)
            self.assertEqual("deliver" in row["tail"], row["kind"] == "visitor")
            self.assertEqual(row["total"], len(row["prefix"]) + len(row["tail"]) + row["extra"])
        self.assertEqual({r["prefix"][-1] for r in rows if r["kind"] == "visitor"}, {"visit"})
        self.assertEqual({r["tail"][1] for r in rows if r["kind"] == "visitor"}, set(GROUPS))

    def test_a_recorded_list_is_rebuilt_below_the_shared_lender(self):
        for name, (closure, rebuild) in kept.RECORDED.items():
            deliver = kept.DELIVERY[name][0]
            self.assertEqual(kept.lending(name), (name, kept.LEND))
            # The rebuild returns before the rows are delivered.
            self.assertEqual(kept.recording(name, kept.LEND, {deliver, "drop"}), {closure, "drop"})
            self.assertEqual(kept.recording(name, closure, set()), {rebuild} if rebuild else None)
            self.assertIsNone(kept.recording(name, rebuild, {"question"}))
        # Every owner records its list again. A list without a record stops the audit.
        self.assertEqual(set(kept.RECORDED), set(kept.RUST))
        with self.assertRaisesRegex(ConfigError, "without a record"):
            kept.lending("xp_new_kept_rows")

    def test_the_closures_can_share_one_outlined_body(self):
        memos = [memo for memo, rebuild in kept.RECORDED.values() if rebuild]
        shared = "OUTLINED_FUNCTION_802"
        direct = {**{memo: {shared} for memo in memos}, shared: set()}
        body = "10:\t4110\tlw\ta2,0(a0)\n12:\t4148\tlw\ta0,4(a0)\n14:\t421c\tlw\ta5,0(a2)\n16:\t8782\tjr\ta5\n"
        found = lambda graph=direct, text=body, frame=0: kept.outlined(memos[0], graph, {shared: text}, {shared: frame})
        self.assertEqual(found(), shared)
        self.assertIsNone(found({**direct, memos[0]: set()}))
        for change in (dict(graph={**direct, "other": {shared}}), dict(frame=16), dict(graph={**direct, memos[0]: {shared, "more"}}),
                       dict(text=body.replace("lw\ta5,0", "lw\ta5,4")), dict(text=body + "18:\t8082\tret\n")):
            with self.subTest(change), self.assertRaisesRegex(ConfigError, "closure of a kept list"):
                found(**change)

    def test_a_recorded_list_is_never_kept_with_options(self):
        kept.check_options()
        with tempfile.TemporaryDirectory() as folder:
            place = Path(folder) / "rust/crates/xp-ffi/src/app/scene/list"
            place.mkdir(parents=True)
            for name in ("memo.rs", "layers.rs"):
                text = (kept.ROOT / "rust/crates/xp-ffi/src/app/scene/list" / name).read_text()
                (place / name).write_text(text.replace("memo.receipt.has_options()", "false"))
            with self.assertRaisesRegex(ConfigError, "options above a kept list"):
                kept.check_options(Path(folder))

    def test_an_omitted_group_is_refused(self):
        with self.assertRaisesRegex(ConfigError, "Unmeasured kept lists"):
            self.rows(dict(list(GROUPS.items())[1:]))

    def readers(self, extra=(), cut=None):
        lists = kept.ReaderLists
        source = (kept.ROOT / "rust/crates/xp-ffi/src/app/epub/children/displayed.rs").read_text().splitlines()
        line, = (i for i, text in enumerate(source, 1) if lists.CALL in text)
        direct = {lists.ROOT: set().union(*lists.ENTRY.values(), extra), lists.REPLAY: {lists.ROWS, "percent"},
                  lists.RESOURCE: {lists.HEADER, "icon"}, lists.TEXT: {"base", *lists.RECORDED.values()},
                  "base": set(), lists.DRAWING: set(), lists.HEADER: {"font"}, kept.list_frame.DRAW: {"rect"}}
        direct.get(cut, set()).clear()
        place = f"src/app/epub/children/displayed.rs:{line} (discriminator 1)"
        traces = {lists.HEADER: [("10", "a5", [place])], "other": [("20", "a5", ["src/app/files.rs:1"])]}
        return lists(direct, traces, lambda caller, target, source: target)

    def test_each_kind_of_reader_list_keeps_its_own_rebuild_and_label(self):
        lists = self.readers()
        for kind, entry in lists.ENTRY.items():
            self.assertEqual(lists.outgoing(lists.ROOT, kind, True), entry)
            self.assertEqual(lists.outgoing(lists.HEADER, kind, True), {"font", lists.LABEL[kind]})
        for refused in lists.REFUSED:
            self.assertIn(refused, self.readers({refused}).outgoing(lists.ROOT, "files", True))
        with self.assertRaisesRegex(ConfigError, "Review the kinds"):
            self.readers({"another list"})
        for cut in (lists.REPLAY, lists.RESOURCE, lists.TEXT):
            with self.assertRaisesRegex(ConfigError, "Review the replay"):
                self.readers(cut=cut)

    def test_a_shown_reader_list_follows_its_own_leaves(self):
        lists, draw = self.readers(), kept.list_frame.DRAW
        for kind in ("files", "library", "end", "list"):
            self.assertEqual(lists.outgoing(lists.REPLAY, kind, False), {lists.ROWS})
            self.assertEqual(lists.outgoing(lists.HEADER, kind, False), {"font", lists.TEXT})
            self.assertEqual(lists.outgoing(lists.TEXT, kind, False),
                             {"base"} | ({lists.RECORDED[kind]} if kind in lists.RECORDED else set()))
            # Only Library draws its own header. None keeps every linked call.
            self.assertEqual(lists.outgoing(lists.RESOURCE, kind, False), None if kind == "library" else {"icon"})
            self.assertEqual(lists.outgoing(draw, kind, False),
                             {"rect"} | ({lists.CUSTOM[kind]} if kind in lists.CUSTOM else set()))
        # Only the percent dialog has rows below it.
        self.assertIsNone(lists.outgoing(lists.REPLAY, "reader", False))
        self.assertEqual(lists.outgoing(lists.HEADER, "reader", False), {"font", lists.TEXT, lists.LAYERS})
        self.assertIsNone(lists.outgoing("base", "reader", False))

    def test_an_unknown_kind_follows_every_leaf(self):
        lists, draw = self.readers(), kept.list_frame.DRAW
        self.assertEqual(lists.outgoing(draw, None, False), {"rect", *lists.CUSTOM.values()})
        self.assertEqual(lists.outgoing(lists.HEADER, None, False), {"font", lists.TEXT, lists.LAYERS})
        self.assertEqual(lists.outgoing(lists.DRAWING, None, False), set().union(*lists.rows.values()))
        for name in (lists.REPLAY, lists.TEXT, lists.RESOURCE):
            self.assertIsNone(lists.outgoing(name, None, False))  # Every linked call.
        with self.assertRaisesRegex(ConfigError, "one kind of a kept"):
            lists.outgoing(draw, None, True)

    def test_the_folder_rewind_may_not_call_more_than_a_seek(self):
        seek, rewind, base = "HalFile::seek(unsigned int)", "HalFile::rewindDirectory()", "FsBaseFile::seekSet(unsigned long long)"
        roots = {seek: dict(returning=dict(bytes=1408)), "HalFile::close()": dict(returning=dict(bytes=1504))}
        direct = {seek: {base}, base: {"set"}, rewind: {"set"}}
        ends = kept.card(direct, roots, {seek: 32, rewind: 16})
        self.assertEqual([v[None][1] for v in ends.values()], [1504, 1392])
        with self.assertRaisesRegex(ConfigError, "Changed rewind"):
            kept.card({**direct, rewind: {"set", "write"}}, roots, {seek: 32, rewind: 16})

class Closures(unittest.TestCase):
    """The nested functions of replay.qualify read a name when they run, so they see its last value."""

    # Each of these is rebound on purpose, or read only while its value is current.
    KNOWN = {"arms", "clean", "file_edges", "page", "slots"}

    @staticmethod
    def rebound(source):
        """Names that qualify assigns in more than one place and a nested function reads."""
        qualify, = [n for n in ast.parse(source).body if isinstance(n, ast.FunctionDef) and n.name == "qualify"]
        nested, places = [], {}
        scopes = (ast.FunctionDef, ast.Lambda, ast.ListComp, ast.SetComp, ast.DictComp, ast.GeneratorExp)
        pending = list(qualify.body)
        while pending:
            node = pending.pop()
            if isinstance(node, ast.FunctionDef):
                nested.append(node)
            if isinstance(node, scopes):
                continue
            if isinstance(node, ast.Name) and isinstance(node.ctx, ast.Store):
                places.setdefault(node.id, set()).add(node.lineno)
            pending.extend(ast.iter_child_nodes(node))
        read = set()
        for function in nested:
            names = [n for n in ast.walk(function) if isinstance(n, ast.Name)]
            own = {n.id for n in names if isinstance(n.ctx, ast.Store)}
            own |= {n.arg for n in ast.walk(function) if isinstance(n, ast.arg)}
            read |= {n.id for n in names} - own
        return {name for name, lines in places.items() if len(lines) > 1 and name in read}

    def test_no_name_of_a_followed_function_is_reused(self):
        source = (Path(__file__).parent / "replay.py").read_text()
        self.assertEqual(self.rebound(source), self.KNOWN)
        seeded = source.replace("physical_calls", "adapter")
        self.assertNotEqual(seeded, source)
        self.assertEqual(self.rebound(seeded), self.KNOWN | {"adapter"})


if __name__ == "__main__":
    unittest.main()
