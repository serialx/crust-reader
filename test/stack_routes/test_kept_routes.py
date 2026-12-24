"""Guard the stack route of a kept list: its owners, its tables and both halves of a replay."""

import ast
from pathlib import Path
import struct
import unittest

import kept_routes as kept
from linked import ConfigError

POPUP = kept.ANON + "PopupPresentation::rows" + kept.SIGNATURE
GROUPS = kept.RUST
DESTROY = {n: n.removesuffix("rows") + "destroy" for n in kept.RUST}
PORTS = {kept.PORT: set(kept.RUST), kept.RELEASE: set(DESTROY.values())}

VISIT = kept.ReaderLists.VISIT + ", XpUiScene const&)"


def image(rust=DESTROY, extra=()):
    """One loaded segment with a {rows, destroy} table for each owner."""
    names = [POPUP, *DESTROY, *DESTROY.values(), "other", *extra]
    functions = {n: dict(address=f"{0x42000000 + 16 * i:x}") for i, n in enumerate(names)}
    at = lambda n: int(functions[n]["address"], 16)
    data = b"".join(struct.pack("<II", at(rows), at(destroy)) for rows, destroy in rust.items())
    head = bytearray(84)
    struct.pack_into("<I", head, 28, 52)
    struct.pack_into("<HH", head, 42, 32, 1)
    struct.pack_into("<IIIII", head, 52, 1, 84, 0x3C000000, 0, len(data))
    return functions, bytes(head) + data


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
        with self.assertRaisesRegex(ConfigError, "Review kept screen owners"):
            kept.owners(*image(extra=["NavigationList::rows" + kept.SIGNATURE]), PORTS)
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

    def test_an_omitted_group_is_refused(self):
        with self.assertRaisesRegex(ConfigError, "Unmeasured kept lists"):
            self.rows(dict(list(GROUPS.items())[1:]))

    def readers(self, extra=()):
        lists = kept.ReaderLists
        direct = {lists.ROOT: set().union(*lists.ENTRY.values(), extra), lists.DRAWING: set(), "label": set(),
                  VISIT: {"record", "ListBandPresentation::deliver(x)"}}
        return lists(direct, "prepare", "combined", "label", lambda caller, target, source: target)

    def test_each_kind_of_reader_list_keeps_its_own_rebuild_and_label(self):
        lists = self.readers()
        for kind, entry in lists.ENTRY.items():
            self.assertEqual(lists.outgoing(lists.ROOT, kind), entry)
            self.assertEqual(lists.outgoing("label", kind), {lists.LABEL[kind]})
            self.assertEqual(lists.outgoing("prepare", kind), {"combined"})
            # The popups of the receipt are recorded after this route.
            self.assertEqual(lists.outgoing(VISIT, kind), {"record"})
        with self.assertRaisesRegex(ConfigError, "Review the kinds"):
            self.readers({"another list"})

    def test_a_kept_list_paints_the_saved_popup(self):
        record, live, saved = kept.RECORD + "x)", kept.LIVE + "x)", kept.SAVED + "x)"
        content = "void OptionPopup::paintContent<true, %s, 1u>()"
        dialog = "void option_dialog::paint<1u, OptionPopup::paintContent<true, %s, 1u>()>()"
        old, new = ([text % kind for text in (content, dialog)] for kind in ("OptionPopup", "SavedOptionDialog"))
        direct = {record: {live, saved}, live: {old[0]}, saved: {new[0]}, old[0]: {old[1]}, new[0]: {new[1]},
                  old[1]: {"lines"}, new[1]: {"lines"}}
        replace = kept.saved_popup(direct)
        self.assertEqual(replace(("restore", record, live, *old, "lines", "glyph")),
                         ("restore", record, saved, *new, "lines", "glyph"))
        # The text target is an indirect call, so no call list names it.
        self.assertEqual(replace((record, live, *old, "target")), (record, saved, *new, "target"))
        self.assertEqual(replace((record, "message")), (record, "message"))
        for wrong in ({record: {live}}, {saved: set()}, {new[0]: set()}, {new[1]: set()}):
            with self.assertRaisesRegex(ConfigError, "Changed saved popup"):
                kept.saved_popup({**direct, **wrong})((record, live, *old, "lines"))
        with self.assertRaisesRegex(ConfigError, "Review the caller"):
            replace(("another", live, *old))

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
    KNOWN = {"arms", "clean", "file_edges", "operands", "page", "slots", "startup", "transfer"}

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
        seeded = source.replace("physical_calls", "leaf")
        self.assertNotEqual(seeded, source)
        self.assertEqual(self.rebound(seeded), self.KNOWN | {"leaf"})


if __name__ == "__main__":
    unittest.main()
