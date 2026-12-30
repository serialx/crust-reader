"""Lifetime checks for the linked X3 replay analysis."""

import tempfile
import unittest
from pathlib import Path

from linked import ConfigError
import replay
import replay_owners as owners


class ReplayOwnership(unittest.TestCase):
    def test_checked_sources_and_mutated_premise(self):
        owners.check_sources()
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            for line in Path(owners.__file__).with_name("replay-owners.sha256").read_text().splitlines():
                _, path = line.split()
                (root / path).parent.mkdir(parents=True, exist_ok=True)
                (root / path).write_bytes((owners.ROOT / path).read_bytes())
            home = root / "rust/crates/xp-ffi/src/app/home/bands.rs"
            original = home.read_text()
            mutated = original.replace("(shown.as_ptr().cast() == (*owner).receipt.get()).then(", "true.then(")
            self.assertNotEqual(mutated, original)
            home.write_text(mutated)
            with self.assertRaisesRegex(ConfigError, "home/bands.rs"):
                owners.check_sources(root)
            home.write_text(original)
            qr = root / "rust/crates/xp-ffi/src/app/epub/children/qr.rs"
            original = qr.read_text()
            start = original.index("Self::forget_layout(", original.index("impl Drop for Qr"))
            end = original.index(");", start) + 2
            self.assertIn("&self.frame.get_mut().layout", original[start:end])
            self.assertIn("&self.frame.get_mut().shown", original[start:end])
            qr.write_text(original[:start] + original[end:])
            self.assertNotEqual(qr.read_text(), original)
            with self.assertRaisesRegex(ConfigError, "children/qr.rs"):
                owners.check_sources(root)

    def test_epub_and_regular_join_cannot_keep_terminal_screens(self):
        for caller, reason in owners.FOREIGN.items():
            for target in owners.TERMINAL:
                self.assertEqual(owners.exclusion((caller,), "capture", target), reason)
            self.assertIsNone(owners.exclusion((caller,), "capture", "xp_splash_replay"))
            self.assertIsNone(owners.exclusion((caller,), "capture", "xp_future_replay"))
        self.assertIsNone(owners.exclusion(("new-caller",), "capture", "xp_qr_replay"))

    def test_sleep_join_and_delivery_precede_exit(self):
        for caller in ("SleepNetwork::join(bool)", owners.BEFORE_SLEEP):
            for target in ("xp_qr_replay", "xp_crash_replay", "xp_text_settings_replay"):
                self.assertIsNone(owners.exclusion((caller,), "capture", target))
            self.assertEqual(owners.exclusion((caller,), "capture", "xp_message_replay"),
                             "sd-error-before-subscriptions")
        self.assertEqual(owners.exclusion(("joinForSleepSync(SleepNetwork&)",), "capture", "xp_qr_replay"),
                         "silent-sync-join")

    def test_only_detached_toast_counts_and_keeps_nested_work(self):
        # Two different replay owners share a nested callback. Excluding
        # one must also remove its cost from the nested callback maximum.
        toast = owners.TOAST
        paths = {toast: [("loop", (owners.AFTER_JOIN, toast)), ("loop", (owners.BEFORE_SLEEP, toast))]}
        sites = {toast: [dict(kind=replay.REPLAY, mode=m, pc=m) for m in ("visit", "capture")]}
        slots = {replay.REPLAY: {"reader": "xp_qr_replay", "boot": "xp_splash_replay"}}

        def behind(slot, visitor, repeat, *late):
            n = slots[replay.REPLAY][slot]
            return {k: ((n, "nested"), 500 if slot == "reader" else 0) for k in (n, "nested")}

        result = replay.measure(paths, sites, slots, {toast: "visitor"}, {}, behind, len, owners.exclusion)
        self.assertEqual(len(result["routes"]), 2)
        self.assertEqual(result["maxima"]["loop/nested"]["prefix"][0], owners.BEFORE_SLEEP)
        self.assertEqual({r["prefix"][0]: r["total"] for r in result["routes"]},
                         {owners.AFTER_JOIN: 4, owners.BEFORE_SLEEP: 504})
        self.assertTrue(all(r["pc"] == "capture" for r in result["routes"]))

    def test_specific_sources(self):
        for n, reason in [
            (owners.HOME_RESTORE, "home-receipt"),
            ("<xp_ffi::app::viewer::device::bands::Underlay>::popup", "viewer-private-source"),
            ("xp_native_restore_navigation", "navigation-origin"),
        ]:
            self.assertEqual(owners.exclusion((n,), "visit", "xp_qr_replay"), reason)
        self.assertIsNone(owners.exclusion(("xp_native_restore_navigation",), "visit", "xp_splash_replay"))
        option = owners.OPTION
        text = (owners.TEXT, owners.TEXT_POPUP, option)
        self.assertIsNone(owners.exclusion(text, "visit", "xp_text_settings_replay"))
        self.assertEqual(owners.exclusion(text, "visit", "xp_qr_replay"), "text-option-receipt")
        menu = (owners.EPUB + "present_list_popup", option)
        self.assertEqual(owners.exclusion(menu, "visit", "xp_text_settings_replay"), "private-option-receipt")
        files = (owners.FILE_OPTIONS, option)
        self.assertEqual(owners.exclusion(files, "visit", "xp_qr_replay"), "private-option-receipt")
        self.assertIsNone(owners.exclusion(("new", option), "visit", "xp_qr_replay"))

    def test_new_option_caller_invalidates_private_receipts(self):
        deliver = "xp_ffi::app::epub::option_popup::rows::deliver"
        graph = {"<xp_ffi::app::files::device::Screen as xp_ffi::app::Session>::render": {owners.FILE_OPTIONS},
                 "<xp_ffi::app::library_list::session::Screen as xp_ffi::app::Session>::render": {owners.FILE_OPTIONS},
                 "xp_ffi::app::epub::option_popup::white::replay": {deliver}}
        owners.check_option_callers(graph)
        for target in (owners.FILE_OPTIONS, deliver):
            with self.assertRaisesRegex(ConfigError, "Review callers"):
                owners.check_option_callers({**graph, "new": {target}})
        with self.assertRaisesRegex(ConfigError, "Review callers"):
            owners.check_option_callers({})

    def test_new_dialog_launcher_invalidates_sd_error_proof(self):
        with self.assertRaisesRegex(ConfigError, "Review dialog launchers"):
            owners.check_message_callers({"new": {"xp_app_dialog_push"}})

    def test_only_viewer_input_can_reach_outlined_confirmation(self):
        viewer = "<xp_ffi::app::viewer::device::Screen as xp_ffi::app::Session>::input"
        confirm = "xp_ffi::app::viewer::confirm::<" + viewer + "::{closure#1}>"
        launchers = (confirm, "<xp_ffi::app::updates::Screen>::confirm",
                     "<xp_ffi::app::library_list::session::Screen>::confirm",
                     "<xp_ffi::app::files::Session<u32>>::choose::<&xp_ffi::library::card::FilesPool>::{closure#0}")
        direct = {name: {"xp_app_dialog_push"} for name in launchers}
        direct["setup()"] = {"ActivityManager::goToFullScreenMessage()"}
        direct[viewer] = {confirm}
        owners.check_message_callers(direct)
        direct["new"] = {confirm}
        with self.assertRaisesRegex(ConfigError, "Review viewer confirmation callers"):
            owners.check_message_callers(direct)

    def test_symbol_without_initializer_is_insufficient(self):
        symbol = "(anonymous namespace)::CrashRecord::replay(void*, void (*)(void*, PresentationRows&), void*, DetachedRows*, bool)"
        functions = {symbol: {"address": "420c1ade"}}
        with self.assertRaisesRegex(ConfigError, "No linked receipt for Crash"):
            replay.native_bindings(functions, {"unrelated": f"addi a4,a4,-1314 # 420c1ade <{symbol}>"})


if __name__ == "__main__":
    unittest.main()
