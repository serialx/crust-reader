"""Guard the dictionary page tables, the dialog above them and the edges between them."""

from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from linked import ConfigError
import popup_layer as popups
import replay
import replay_dictionary as dictionary
import replay_owners as owners
import replay_reader as reader

PAGE, DIALOG = dictionary.PAGE, dictionary.DIALOG


class Labels:
    visit, list_action = "xp_reader_action_visit", "list_action"

    @staticmethod
    def outgoing(n, children, visitor, root, sites):
        return {("labels", n, root)}


def pages():
    shown = dictionary.Dictionary.__new__(dictionary.Dictionary)
    shown.labels, shown.operation, shown.resource = Labels, "operation", "resource"
    shown.fixed = {dictionary.WRAP: {PAGE["prepare"], PAGE["release"]}, "operation": {"begin", "end"}}
    return shown


class DictionaryReplay(unittest.TestCase):
    def test_every_premise_is_pinned(self):
        manifest = Path(dictionary.__file__).with_name("dictionary-replay.sha256")
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            files = []
            for line in manifest.read_text().splitlines():
                name = line.split()[1]
                file = root / name
                file.parent.mkdir(parents=True, exist_ok=True)
                file.write_bytes((owners.ROOT / name).read_bytes())
                files.append(file)
            dictionary.check_sources(root)
            for file in files:
                with self.subTest(file=file):
                    original = file.read_bytes()
                    file.write_bytes(original + b"// changed\n")
                    with self.assertRaisesRegex(ConfigError, "Review dictionary page replay"):
                        dictionary.check_sources(root)
                    file.write_bytes(original)

    def test_missing_swapped_and_new_slots(self):
        lines = replay.POLICY.read_text().splitlines()
        slots = replay.bindings(lines, {line.split()[2] for line in lines if line.startswith("rustslot ")})
        dictionary.check_slots(slots)
        for group in slots.values():
            for slot in list(group):
                if slot not in dictionary.SLOTS:
                    continue
                original = group.pop(slot)
                with self.assertRaisesRegex(ConfigError, "Review dictionary page bindings"):
                    dictionary.check_slots(slots)
                group[slot] = "other"
                with self.assertRaisesRegex(ConfigError, "Review dictionary page bindings"):
                    dictionary.check_slots(slots)
                group[slot] = original
        slots["band"]["OptionPage.DetachedRows.scratch"] = DIALOG["band"]
        with self.assertRaisesRegex(ConfigError, "Review dictionary page bindings"):
            dictionary.check_slots(slots)

    def test_linked_tables_and_owners(self):
        captures = dictionary.CAPTURES | dictionary.NOTICE
        names = sorted(dictionary.DETACHED | set(captures) |
                       {dictionary.ROOT, dictionary.LOOKUP, dictionary.FEED, dictionary.PAINT})
        functions = {name: dict(address=f"{0x42000000 + 16 * i:x}") for i, name in enumerate(names)}
        address = lambda name: int(functions[name]["address"], 16) if name else 0
        mention = lambda name: f'addi # {functions[name]["address"]} <{name}>\n'
        publish = dictionary.OWNER + "publish"
        blocks = {publish: mention(dictionary.ROOT) + mention(dictionary.LOOKUP),
                  dictionary.LOOKUP: mention(dictionary.ROOT) + mention(dictionary.LOOKUP),
                  dictionary.PRESENT: mention(dictionary.FEED), dictionary.ROOT: mention(dictionary.PAINT),
                  dictionary.ROWS: "", **{caller: mention(name) for name, caller in captures.items()}}
        words = {}
        for i, (table, row) in enumerate(dictionary.TABLES.items()):
            at = 0x3c000000 + 64 * i
            words[at] = [address(n) for n in row] + [0]
            blocks[dictionary.ROWS] += f"lui # {at:x} <{table}>\n"
        with patch.object(dictionary, "_elf_words", lambda elf, at, count: words[at]):
            dictionary.tables(functions, blocks, b"")
            for at, row in words.items():
                for i in range(7):
                    original, row[i] = row[i], 1
                    with self.subTest(table=at, word=i), self.assertRaisesRegex(ConfigError, "Changed dictionary page"):
                        dictionary.tables(functions, blocks, b"")
                    row[i] = original
            with self.assertRaisesRegex(ConfigError, "Missing dictionary page table"):
                dictionary.tables(functions, {**blocks, dictionary.ROWS: ""}, b"")
            for name in (*captures, dictionary.ROOT, dictionary.LOOKUP, dictionary.FEED, dictionary.PAINT):
                with self.subTest(name), self.assertRaisesRegex(ConfigError, "Review the owner"):
                    dictionary.tables(functions, {**blocks, "another": mention(name)}, b"")

    def test_table_on_a_page_start(self):
        named = "421d7204:\tlui\ts3,0x3c53a\n421d7208:\taddi\ts3,s3,28 # 3c53a01c <page::REPEAT>\n421d720c:\tj\t421d7228\n"
        page = "421d7246:\tlui\ts3,0x3c53a\n421d724a:\tmv\ts3,s3\n421d724e:\tj\t421d7228\n"
        self.assertEqual({"3c53a01c"}, dictionary.table_addresses(named + page, "page::REPEAT"))
        self.assertEqual({"3c53a000"}, dictionary.table_addresses(named + page, "page::ONCE"))
        self.assertEqual(set(), dictionary.table_addresses(named, "page::ONCE"))
        self.assertEqual(set(), dictionary.table_addresses(page.replace("mv\ts3,s3", "mv\ts3,s4"), "page::ONCE"))

    def test_every_stored_call_is_bound(self):
        names = (dictionary.ROOT, dictionary.ROWS, dictionary.COPY, dictionary.WRAP, dictionary.DIALOG_DROP,
                 *dictionary.DETACHED)
        traces = {name: [("a", [], []), ("b", [], [])] for name in names}
        bound = {name: {"a", "b"} for name in names}
        dictionary.Dictionary.check_calls(traces, bound)
        for name in names:
            with self.subTest(name), self.assertRaisesRegex(ConfigError, "Unbound call in the dictionary pages"):
                dictionary.Dictionary.check_calls(traces, {**bound, name: {"a"}})

    def test_edges(self):
        out = pages().outgoing
        root, lookup, rows = dictionary.ROOT, dictionary.LOOKUP, dictionary.ROWS
        direct = {dictionary.WRAP, dictionary.DIALOG_DROP, "prepare"}
        # A notice has its own capture and never holds a dialog.
        self.assertEqual(out(rows, direct, "Dictionary", None, root, ()), direct | set(dictionary.CAPTURES))
        self.assertEqual(out(rows, direct, "Lookup", None, lookup, ()), {"prepare"} | set(dictionary.NOTICE))
        self.assertEqual(out(dictionary.COPY, (), "Dictionary", None, root, ()), {PAGE["band"], DIALOG["band"]})
        for group in ("OptionPage", "DictionaryPage", "Lookup"):
            self.assertEqual(out(dictionary.COPY, (), group, None, "", ()), {PAGE["band"]})
        # Labels visit the page of a notice. Any other page meets its visitor.
        self.assertEqual(out(root, (), "Dictionary", "visitor", root, ()), {PAGE["release"], DIALOG["release"], "visitor"})
        self.assertEqual(out(root, (), "Lookup", "visitor", lookup, ()), {PAGE["release"], Labels.visit})
        self.assertEqual(out(root, (), "Lookup", None, lookup, ()), {PAGE["release"]})
        self.assertEqual(out("strip", (), "Lookup", None, lookup, ()), {("labels", "strip", lookup)})
        # Only a strip is requested from the renderer, only a notice prints text.
        self.assertEqual(out("operation", {"display"}, "Dictionary", None, root, ()), {"begin", "end"})
        self.assertEqual(out("xp_ui_plan_scene", {"list"}, "Dictionary", None, root, ()), {"resource"})
        self.assertEqual(out("visitor", {"list_action"}, "Dictionary", "visitor", root, [dict(kind=reader.PAINT)]),
                         {dictionary.PAINT})

    def test_only_a_later_picture_turns_the_screen(self):
        out = pages().outgoing
        first = f"<{dictionary.REDRAW}Rows>::prepare"
        turned = dictionary.REDRAW + "prepare_in_original_orientation"
        # The linker can inline either half of the call.
        self.assertEqual(dictionary.PREPARE, (dictionary.PHYSICAL + "prepare", dictionary.REDRAW + "rows_prepare"))
        for prepare in dictionary.PREPARE:
            for root in (dictionary.ROOT, dictionary.LOOKUP):
                self.assertEqual(out(prepare, {first, turned}, "Dictionary", None, root, ()), {first})
            self.assertIn(turned, out(prepare, {first, turned}, "DictionaryPage", None, PAGE["prepare"], ()))
        title = f"<{dictionary.BANDS}definition_bands::Header>::freeze_title"
        self.assertEqual(out(first, {title, "glyphs"}, "Lookup", None, dictionary.LOOKUP, ()), {"glyphs"})
        self.assertIn(title, out(first, {title}, "Dictionary", None, dictionary.ROOT, ()))

    def test_title_uses_the_list_header_painter(self):
        class Walk:
            deepen = staticmethod(lambda chain, extra: (chain, extra))

        title, image = "xp_ffi::app::text_paint::paint", dictionary.ENDINGS[1]
        routes = {"dialog": dict(chain=["a", dictionary.ENDINGS[0], "b"]), "page": dict(chain=[image, "decode"]),
                  "list": dict(chain=["x", title, "text", "font"], terminal_extra=32)}
        found = dictionary.endings(dict(routes=routes), Walk, len)
        self.assertEqual(found[title], {None: ((title, "text", "font"), 32)})
        self.assertEqual(found[image], {None: ((image, "decode"), 0)})
        # The SDK header of an older image does not measure the title.
        routes["list"]["chain"][1] = "void freeink::ui::header<1u>(x)"
        with self.assertRaisesRegex(ConfigError, "No selected route reaches xp_ffi::app::text_paint::paint"):
            dictionary.endings(dict(routes=routes), Walk, len)

    def test_no_owner_is_excluded(self):
        popup = popups.CAPTURE
        for target in (dictionary.ROOT, dictionary.LOOKUP):
            for caller in (owners.AFTER_JOIN, owners.BEFORE_SLEEP, "xp_native_sleep_capture", "unknown"):
                for mode in ("visit", "capture"):
                    self.assertIsNone(owners.exclusion((caller, popup), mode, target), caller)
        # Only sleep asks for a capture that can be prepared again.
        for target in sorted(dictionary.DETACHED):
            for caller, reason in (("SerialScreenshotState writeSerialScreenshot(...)", "single-screenshot"),
                                   (popups.SHOW, "single-popup"), ("xp_native_sleep_capture", None)):
                expected = reason if target in dictionary.REPEATABLE else None
                self.assertEqual(owners.exclusion((caller, "x"), "detached", target), expected)


if __name__ == "__main__":
    unittest.main()
