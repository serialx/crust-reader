"""Guard the joined X3 replay tables, ownership and repeat boundary."""

from pathlib import Path
import tempfile
import unittest

import budgets
from linked import ConfigError
import replay
import replay_owners as owners


class JoinedReplay(unittest.TestCase):
    def test_every_premise_is_pinned(self):
        manifest = Path(owners.__file__).with_name("joined-replay.sha256")
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            files = []
            for line in manifest.read_text().splitlines():
                _, name = line.split()
                file = root / name
                file.parent.mkdir(parents=True, exist_ok=True)
                file.write_bytes((owners.ROOT / name).read_bytes())
                files.append(file)
            owners.check_joined_sources(root)
            for file in files:
                with self.subTest(file=file):
                    original = file.read_bytes()
                    file.write_bytes(original + b"// changed\n")
                    with self.assertRaisesRegex(ConfigError, "Review joined replay"):
                        owners.check_joined_sources(root)
                    file.write_bytes(original)

    def test_missing_and_swapped_slots(self):
        lines = replay.POLICY.read_text().splitlines()
        frames = {line.split()[2] for line in lines if line.startswith("rustslot ")}
        slots = replay.bindings(lines, frames)
        owners.check_joined_slots(slots)
        for group in slots.values():
            for slot in list(group):
                if slot.split(".")[0] in owners.JOINED:
                    original = group.pop(slot)
                    with self.assertRaisesRegex(ConfigError, slot):
                        owners.check_joined_slots(slots)
                    group[slot] = "other"
                    with self.assertRaisesRegex(ConfigError, slot):
                        owners.check_joined_slots(slots)
                    group[slot] = original

    def test_unknown_operations_are_not_truncated(self):
        for op in ("DetachedRows.unknown", "DetachedRows.band.more", "Prepared.prepare", "Basic.band.extra"):
            with self.assertRaisesRegex(ConfigError, "Unknown replay slot"):
                replay.bindings(["rustslot Keyboard." + op + " fn"], {"fn": 16})

    def test_linked_operations(self):
        detached = "<xp_ffi::app::sleep_device::rows::Detached as Recipe>::"
        for method, slot in (("prepare_existing::{closure#0}", "prepare"),
                             ("release_pixels", "releasePixels"), ("band", "band")):
            self.assertEqual(replay.classify(detached + method), (slot, "sleep"))
            self.assertEqual(replay.classify("DetachedRows::" + slot + "()"), (slot, "detached"))
        self.assertEqual(replay.classify("xp_keyboard_band"), ("band", "keyboard"))
        with self.assertRaisesRegex(ConfigError, "Missing joined dispatch"):
            owners.check_joined_sites({"other": [dict(mode="detached", kind="band")]})

    def test_only_current_or_suspended_owners(self):
        for target in owners.JOINED.values():
            for caller in (owners.EPUB + "render", owners.EPUB + "load_book", *owners.SYNC_PROGRESS):
                self.assertTrue(owners.exclusion((caller,), "capture", target))
            for caller in (owners.BEFORE_SLEEP, "xp_native_sleep_capture", "unknown"):
                self.assertIsNone(owners.exclusion((caller,), "capture", target))
            wifi = ("xp_ffi::app::wifi::poll", owners.AFTER_JOIN)
            self.assertEqual(bool(owners.exclusion(wifi, "capture", target)), target == "xp_keyboard_replay")

    def test_shared_submit_does_not_share_receipt_or_budget(self):
        path = [owners.SECTION, owners.TEXT_POPUP, "ReaderOptionAccess::request(...)"]
        target = "xp_recorded_list_replay"
        self.assertIsNone(owners.exclusion(path, "visit", target))
        self.assertTrue(owners.exclusion(path, "visit", "xp_text_settings_replay"))
        self.assertTrue(owners.exclusion([owners.TEXT, *path[1:]], "visit", target))
        row = dict(task="render", prefix=path, targets={target: dict(total=5872)})
        self.assertEqual(budgets.replay_budgets([row], replay.LIMITS)[1],
                         [("replay/render/" + target, 5872, 5856)])

    def test_rebuild_is_charged_after_release(self):
        popup = "(anonymous namespace)::PopupPresentation::"
        prepare = popup + "Snapshot::prepare(void*)"
        target = "xp_keyboard_prepare"
        self.assertTrue(owners.pixels_ready((popup + "capture(...)", prepare), target))
        self.assertTrue(owners.pixels_ready(("visit",), "xp_sleep_replay"))
        self.assertFalse(owners.pixels_ready(("unknown", prepare), target))
        self.assertFalse(owners.pixels_ready(("sleep", "rebuild", prepare), target))
        self.assertFalse(owners.pixels_ready(("xp_native_sleep_capture",), "xp_keyboard_replay"))
        self.assertEqual(owners.exclusion(("(anonymous namespace)::DialogRows::prepare(...)",),
                                          "detached", target), "dictionary-page")
        self.assertIsNone(owners.exclusion(("future",), "detached", target))


if __name__ == "__main__":
    unittest.main()
