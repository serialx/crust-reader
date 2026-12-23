"""Guard the joined X3 replay tables, ownership and repeat boundary."""

from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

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
                if slot.split(".")[0] in owners.JOINED | owners.KO:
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
            self.assertEqual(bool(owners.exclusion(wifi, "capture", target)),
                             target in ("xp_keyboard_replay", "xp_details_replay", "xp_home_replay"))

    def test_details_repeat_ownership(self):
        for target in owners.COVER_SLOTS:
            for path in [("SerialScreenshotState writeSerialScreenshot...",),
                         ("presentTransientPopup(...)", "DetachedRows::reset()")]:
                self.assertTrue(owners.exclusion(path, "detached", target))
            for path in [("xp_native_sleep_capture",), ("post-exit", "Snapshot::prepare"),
                         (owners.BEFORE_SLEEP,), ("unknown",)]:
                self.assertIsNone(owners.exclusion(path, "sleep", target))
        for n in (*owners.DETAILS_PARENTS, owners.SECTION_RESULT):
            self.assertTrue(owners.exclusion((n,), "capture", "xp_details_replay"))
            self.assertIsNone(owners.exclusion((n,), "capture", "xp_new_owner"))
            self.assertIsNone(owners.exclusion((n,), "sleep", "xp_details_prepare"))
        popup = "(anonymous namespace)::PopupPresentation::"
        prepare = popup + "Snapshot::prepare(void*)"
        self.assertTrue(owners.pixels_ready((popup + "capture(...)", prepare), "xp_details_prepare"))
        self.assertFalse(owners.pixels_ready(("sleep", "rebuild", prepare), "xp_details_prepare"))
        self.assertIsNone(owners.exclusion((owners.AFTER_JOIN,), "capture", "xp_details_replay"))
        self.assertIsNone(owners.exclusion(("presentTransientPopup(...)",), "capture", "xp_details_replay"))

    def test_nested_cover_keeps_both_the_caller_and_native_tail(self):
        frames = dict(sleep=48, paint=16, cover=32, pixels=112)
        size = replay.costs(frames, set())
        inner = replay.continuations("cover", {"cover": ["pixels"], "pixels": []}.get,
                                     lambda n: None, size, {"cover"})
        outer = replay.continuations("sleep", {"sleep": ["paint"], "paint": ["cover"]}.get,
                                     lambda n: None, size, {"sleep", "cover"}, nested={"cover": inner})
        for name in ("sleep", "cover"):
            self.assertEqual(outer[name], (("sleep", "paint", "cover", "pixels"), 0))

    def test_wifi_can_be_below_an_overlay_until_exit(self):
        target = "xp_wifi_replay"
        self.assertIn("Wifi", replay.LIST_DELIVERY)
        popup = "(anonymous namespace)::PopupPresentation::capture(...)"
        for prefix in ("xp_native_sleep_capture", "ScreenshotUtil::withSource(...)",
                       "SerialScreenshotState writeSerialScreenshot(...)", owners.AFTER_JOIN):
            self.assertIsNone(owners.exclusion((prefix, popup), "capture", target))
        self.assertEqual(owners.exclusion(("xp_native_restore_navigation", popup), "capture", target),
                         "navigation-origin")
        self.assertEqual(owners.exclusion((owners.EPUB + "loan_wifi_result", popup), "capture", target),
                         "epub-loan")
        row = dict(task="loop", prefix=[owners.AFTER_JOIN, popup], targets={target: dict(total=7408)})
        self.assertEqual(budgets.replay_budgets([row], replay.LIMITS)[1],
                         [("replay/loop/" + target, 7408, 7392)])
    def test_transfer_can_be_under_its_own_toast(self):
        target = "xp_transfer_replay"
        for path in [
            ("<xp_ffi::app::transfer::Run>::restart",),
            ("<xp_ffi::app::transfer::Transfer>::failure",),
            ("<xp_ffi::app::transfer::Transfer as xp_ffi::app::Session>::exit",),
            (owners.AFTER_JOIN,), (owners.BEFORE_SLEEP,), ("SleepNetwork::join(bool)",),
            ("xp_ffi::app::wifi::poll", owners.AFTER_JOIN),
        ]:
            self.assertIsNone(owners.exclusion(path, "capture", target))
        self.assertEqual(owners.exclusion(("xp_native_restore_navigation",), "visit", target),
                         "navigation-origin")
        self.assertIsNone(owners.exclusion(("xp_native_sleep_capture",), "capture", target))

    def test_transfer_effect_dispatch(self):
        def reason(*chain):
            return owners.exclusion(chain, "capture", "xp_transfer_replay")

        restart = owners.TRANSFER_RUN + "restart"
        for paint in owners.TRANSFER_PAINT:
            for call in (owners.AFTER_JOIN, owners.TRANSFER_FAILURE, restart):
                self.assertEqual(reason(paint, call), "transfer-paint-only")
            self.assertIsNone(reason(paint, "unknown"))
        for event in ("enter", "input", "exit"):
            self.assertEqual(reason(owners.TRANSFER + event, owners.AFTER_JOIN), "transfer-not-joining")
        self.assertEqual(reason(owners.TRANSFER + "exit", owners.TRANSFER_FAILURE), "transfer-exit")
        self.assertIsNone(reason(owners.TRANSFER + "exit", restart))
        for call in (owners.TRANSFER_FAILURE, owners.AFTER_JOIN, restart):
            self.assertIsNone(reason(owners.TRANSFER + "returned", call))
            self.assertIsNone(reason("unknown", call))

    def test_ko_options_progress_and_overlays(self):
        for caller, receipt in owners.KO_OPTIONS.items():
            path = [caller, owners.TEXT_POPUP, "ReaderOptionAccess::request(...)"]
            for target in owners.KNOWN:
                self.assertEqual(bool(owners.exclusion(path, "visit", target)), target != receipt)
            self.assertIsNone(owners.exclusion(path, "visit", "future"))
        for target in owners.KO.values():
            for caller in owners.SYNC_PROGRESS:
                self.assertEqual(bool(owners.exclusion((caller,), "capture", target)),
                                 target != owners.KO["ManualSync"])
            for caller in (owners.BEFORE_SLEEP, "xp_native_sleep_capture", owners.AFTER_JOIN, "future"):
                self.assertIsNone(owners.exclusion((caller,), "capture", target))
            for caller in owners.FOREIGN.keys() - {owners.AFTER_JOIN}:
                self.assertTrue(owners.exclusion((caller,), "capture", target))

    def test_catalog_exit_and_progress_dispatch(self):
        for target in owners.KO.values():
            for name, caller in owners.SHELL_EXIT.items():
                retained = name == "Hub" and target == owners.KO["PluginCatalog"]
                self.assertIsNone(owners.exclusion((caller,), "capture", target))
                path = (caller, owners.POPUP_DRAW)
                self.assertEqual(bool(owners.exclusion(path, "capture", target)), not retained)
        target = owners.KO["ManualSync"]
        drain = ("xp_ui_koreader_sync", owners.AFTER_JOIN)
        self.assertIsNone(owners.exclusion(drain, "capture", target))
        self.assertIsNone(owners.exclusion((owners.SYNC_RUN,), "capture", target))
        self.assertTrue(owners.exclusion((owners.SYNC_RUN, *drain), "capture", target))

    def test_home_survives_cover_recovery_and_sleep_but_not_navigation(self):
        target = "xp_home_replay"
        for caller in ("xp_native_home_restore_cover_underlay", "<xp_ffi::app::home::Home>::load_covers",
                       "ScreenshotUtil::withSource(...)", "xp_native_sleep_capture", owners.BEFORE_SLEEP):
            for mode in ("visit", "capture"):
                self.assertIsNone(owners.exclusion((caller,), mode, target))
                self.assertIsNone(owners.exclusion((caller, "OwnedPresentation::visit(...)",
                                                    "PopupPresentation::capture(...)"), mode, target))
        for caller in (owners.EPUB + "render", "xp_native_restore_navigation",
                       "<xp_ffi::app::library_list::session::Screen>::rebuild"):
            self.assertTrue(owners.exclusion((caller,), "capture", target))
        self.assertIsNone(owners.exclusion(("new-owner",), "visit", target))
        home = "<xp_ffi::app::home::Home>::"
        fill = "<xp_ffi::app::home_books::Collection>::fill_library"
        popup = "xp_native_popup_band"
        self.assertEqual(owners.exclusion((home + "enter", fill, popup), "capture", target), "home-before-entry")
        self.assertEqual(owners.exclusion((home + "paint_frame", popup), "visit", target), "home-before-publish")
        for caller in (home + "load_covers", fill, "new-owner"):
            self.assertIsNone(owners.exclusion((caller, popup), "capture", target))

    def test_home_icon_target_is_loaded_from_the_reviewed_table_word(self):
        block = "10: 1234 lw a3,80(s8)\n14: 2345 lbu a0,4(s1)\n18: 9682 jalr a3\n"
        sites = [("18", [], [])]
        self.assertEqual(replay.home_icon_site(block, sites), ["18"])
        for other in (block.replace("80(", "84("), block.replace("jalr a3", "jalr a2"),
                      block.replace("lbu a0", "lbu a3"), block + block):
            with self.assertRaisesRegex(ConfigError, "Home icon"):
                replay.home_icon_site(other, sites)

    def test_home_art_switch_stays_in_the_recorder(self):
        block = """10: 11 lbu a1,8(a1)
12: 11 slli a1,a1,0x2
14: 11 lui a2,0x1
16: 11 addi a2,a2,32 # 1020 <table>
18: 11 add a1,a1,a2
1a: 11 lw s8,0(s1)
1c: 11 lw a1,0(a1)
1e: 11 lw s7,256(sp)
20: 11 slli s6,a6,0x10
22: 11 jr a1
24: 11 ret
26: 11 ret
28: 11 ret
2a: 11 ret
2c: 11 ret"""
        with patch.object(replay, "_elf_words", return_value=list(range(0x24, 0x2e, 2))) as read:
            self.assertEqual(replay.home_kind_site(block, b""), "22")
            read.assert_called_once_with(b"", 0x1020, 5)
            with self.assertRaisesRegex(ConfigError, "Nonlocal Home"):
                replay.home_kind_site(block.replace("2c:", "30:"), b"")
            with self.assertRaisesRegex(ConfigError, "Missing Home"):
                replay.home_kind_site(block.replace("8(a1)", "4(a1)"), b"")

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
