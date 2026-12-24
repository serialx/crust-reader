"""Guard the stack route of a kept list: its owners, its tables and both halves of a replay."""

import struct
import unittest

import kept_routes as kept
from linked import ConfigError

ROWS = kept.ROWS[:-1] + kept.SIGNATURE
POPUP = kept.ANON + "PopupPresentation::rows" + kept.SIGNATURE
REBUILDS = [start + "NavigationList&, DetachedRows&)" for start in kept.REBUILDS]
GROUPS = dict(zip(REBUILDS, kept.REBUILDS.values()))


def image(rebuilds=REBUILDS, extra=()):
    """One loaded segment with a {rows, destroy, rebuild} table for each kept list."""
    names = [ROWS, POPUP, "destroy", *REBUILDS, "other", *extra]
    functions = {n: dict(address=f"{0x42000000 + 16 * i:x}") for i, n in enumerate(names)}
    at = lambda n: int(functions[n]["address"], 16)
    data = b"".join(struct.pack("<III", at(ROWS), at("destroy"), at(n)) for n in rebuilds)
    head = bytearray(84)
    struct.pack_into("<I", head, 28, 52)
    struct.pack_into("<HH", head, 42, 32, 1)
    struct.pack_into("<IIIII", head, 52, 1, 84, 0x3C000000, 0, len(data))
    return functions, bytes(head) + data


class KeptRoutes(unittest.TestCase):
    def test_each_linked_table_gives_one_measured_group(self):
        groups, evidence = kept.owners(*image())
        self.assertEqual(groups, dict(zip(REBUILDS, kept.REBUILDS.values())))
        self.assertEqual({row["address"] for row in evidence.values()},
                         {f"{0x3C000000 + 12 * i:x}" for i in range(6)})

    def test_a_missing_or_unknown_kept_list_is_refused(self):
        for n in range(len(REBUILDS)):
            with self.assertRaisesRegex(ConfigError, "Missing kept list route"):
                kept.owners(*image(REBUILDS[:n] + REBUILDS[n + 1:]))
        with self.assertRaisesRegex(ConfigError, "Unmeasured kept lists"):
            kept.owners(*image([*REBUILDS, "other"]))

    def test_a_new_kind_of_owner_is_refused(self):
        with self.assertRaisesRegex(ConfigError, "Review kept screen owners"):
            kept.owners(*image(extra=["Later::rows" + kept.SIGNATURE]))
        with self.assertRaisesRegex(ConfigError, "Rust kept screen"):
            kept.owners(*image(extra=["xp_ffi::app::scene::kept::destroy::<Files>"]))

    def rows(self, groups=None):
        groups = groups or GROUPS
        paths = {"capture": [("loop", ("main", "capture"))], "visit": [("render", ("task", "visit"))],
                 kept.NEVER[0]: [("render", ("task", kept.NEVER[0]))]}
        return list(kept.measure(paths, paths, {"visit": "visitor"}, groups, ("owned", "kept"),
                                 lambda name, group: [(group, (name, group), 16)],
                                 lambda visitor: [(("deliver", visitor, "pixels"), 0)], len))

    def test_the_rebuild_returns_before_the_visitor_runs(self):
        rows = self.rows()
        self.assertEqual([r["kind"] for r in rows if r["prefix"][-1] == "capture"], [GROUPS[n] for n in sorted(GROUPS)])
        for row in rows:
            self.assertEqual(row["tail"][:2], ("owned", "kept"))
            self.assertEqual("deliver" in row["tail"], row["kind"] == "visitor")
            self.assertFalse("deliver" in row["tail"] and any(n in row["tail"] for n in REBUILDS))
            self.assertEqual(row["total"], len(row["prefix"]) + len(row["tail"]) + row["extra"])
        self.assertEqual({r["prefix"][-1] for r in rows if r["kind"] == "visitor"}, {"visit"})

    def test_an_omitted_group_is_refused(self):
        with self.assertRaisesRegex(ConfigError, "Unmeasured kept lists"):
            self.rows(dict(list(GROUPS.items())[1:]))

    def readers(self, extra=()):
        lists = kept.ReaderLists
        direct = {lists.ROOT: set().union(*lists.ENTRY.values(), extra), lists.DRAWING: set(), "label": set()}
        return lists(direct, "prepare", "combined", "label", lambda caller, target, source: target)

    def test_each_kind_of_reader_list_keeps_its_own_rebuild_and_label(self):
        lists = self.readers()
        for kind, entry in lists.ENTRY.items():
            self.assertEqual(lists.outgoing(lists.ROOT, kind), entry)
            self.assertEqual(lists.outgoing("label", kind), {lists.LABEL[kind]})
            self.assertEqual(lists.outgoing("prepare", kind), {"combined"})
        with self.assertRaisesRegex(ConfigError, "Review the kinds"):
            self.readers({"another list"})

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
