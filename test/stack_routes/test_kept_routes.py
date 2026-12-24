"""Guard the stack route of a kept list: its owners, its tables and both halves of a replay."""

import struct
import unittest

import kept_routes as kept
from linked import ConfigError

ROWS = kept.ROWS[:-1] + kept.SIGNATURE
POPUP = kept.ANON + "PopupPresentation::rows" + kept.SIGNATURE
REBUILDS = [start + "NavigationList&, DetachedRows&)" for start in kept.REBUILDS]
GROUPS = dict(zip(REBUILDS, kept.REBUILDS.values())) | kept.RUST
DESTROY = {n: n.removesuffix("rows") + "destroy" for n in kept.RUST}
PORTS = {kept.PORT: set(kept.RUST), kept.RELEASE: set(DESTROY.values())}

VISIT = kept.ReaderLists.VISIT + ", XpUiScene const&)"


def image(rebuilds=REBUILDS, extra=(), rust=DESTROY):
    """One loaded segment with a {rows, destroy, rebuild} table for each C++ list and {rows, destroy} for Rust."""
    names = [ROWS, POPUP, "destroy", *REBUILDS, *DESTROY, *DESTROY.values(), "other", *extra]
    functions = {n: dict(address=f"{0x42000000 + 16 * i:x}") for i, n in enumerate(names)}
    at = lambda n: int(functions[n]["address"], 16)
    data = b"".join(struct.pack("<III", at(ROWS), at("destroy"), at(n)) for n in rebuilds)
    data += b"".join(struct.pack("<II", at(rows), at(destroy)) for rows, destroy in rust.items())
    head = bytearray(84)
    struct.pack_into("<I", head, 28, 52)
    struct.pack_into("<HH", head, 42, 32, 1)
    struct.pack_into("<IIIII", head, 52, 1, 84, 0x3C000000, 0, len(data))
    return functions, bytes(head) + data


class KeptRoutes(unittest.TestCase):
    def test_each_linked_table_gives_one_measured_group(self):
        groups, evidence = kept.owners(*image(), PORTS)
        self.assertEqual(groups, GROUPS)
        size = 12 * len(REBUILDS)
        self.assertEqual({row["address"] for row in evidence.values()},
                         {f"{0x3C000000 + at:x}" for at in (*range(0, size, 12), size, size + 8)})

    def test_a_missing_or_unknown_kept_list_is_refused(self):
        for n in range(len(REBUILDS)):
            with self.assertRaisesRegex(ConfigError, "Missing kept list route"):
                kept.owners(*image(REBUILDS[:n] + REBUILDS[n + 1:]), PORTS)
        with self.assertRaisesRegex(ConfigError, "Unmeasured kept lists"):
            kept.owners(*image([*REBUILDS, "other"]), PORTS)

    def test_a_new_kind_of_owner_is_refused(self):
        with self.assertRaisesRegex(ConfigError, "Review kept screen owners"):
            kept.owners(*image(extra=["Later::rows" + kept.SIGNATURE]), PORTS)
        with self.assertRaisesRegex(ConfigError, "Rust kept screen"):
            kept.owners(*image(), {**PORTS, kept.PORT: {*kept.RUST, "xp_later_kept_rows"}})
        with self.assertRaisesRegex(ConfigError, "Missing release"):
            kept.owners(*image(), {**PORTS, kept.RELEASE: set()})
        for wrong in ({}, dict.fromkeys(DESTROY, "other")):
            with self.assertRaisesRegex(ConfigError, "Changed kept screen table"):
                kept.owners(*image(rust=wrong), PORTS)

    def rows(self, groups=None):
        groups = groups or GROUPS
        paths = {"capture": [("loop", ("main", "capture"))], "visit": [("render", ("task", "visit"))],
                 kept.NEVER[0]: [("render", ("task", kept.NEVER[0]))]}
        return list(kept.measure(paths, paths, {"visit": "visitor"}, groups, ("owned", "kept"),
                                 lambda name, group: [(group, (name, group), 16)],
                                 lambda visitor: [(("kept", "deliver", visitor, "pixels"), 0)], len))

    def test_the_rebuild_returns_before_the_visitor_runs(self):
        rows = self.rows()
        self.assertEqual([r["kind"] for r in rows if r["prefix"][-1] == "capture"], [GROUPS[n] for n in sorted(GROUPS)])
        for row in rows:
            rust = row["kind"] in kept.RUST.values()
            self.assertEqual(row["tail"][:2], ("owned", next(n for n in kept.RUST if kept.RUST[n] == row["kind"]) if rust else "kept"))
            self.assertEqual("deliver" in row["tail"], row["kind"] == "visitor")
            self.assertFalse("deliver" in row["tail"] and any(n in row["tail"] for n in GROUPS))
            self.assertEqual(row["total"], len(row["prefix"]) + len(row["tail"]) + row["extra"])
        self.assertEqual({r["prefix"][-1] for r in rows if r["kind"] == "visitor"}, {"visit"})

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


if __name__ == "__main__":
    unittest.main()
