"""X3 ownership proofs for selected stored replay edges at 087f76485.

A push preserves its parent. Only use these rules for the four terminal
screens below, never for a generic activity or an unknown policy slot.
Paths in comments are relative to rust/crates/xp-ffi/src/app unless qualified.
"""

from hashlib import sha256
from pathlib import Path

from linked import require

ROOT = Path(__file__).resolve().parents[2]
EPUB = "<xp_ffi::app::epub::EpubSession>::"
TEXT = "<xp_ffi::app::epub::children::text::Owner>::render"
TEXT_POPUP = "xp_ffi::app::epub::option_popup::text_settings::popup"
AFTER_JOIN = "xp_ffi::plugin::drain::after_join"
BEFORE_SLEEP = "xp_ffi::plugin::drain::before_sleep"
TERMINAL = {"xp_qr_replay", "xp_text_settings_replay", "xp_message_replay", "xp_crash_replay"}
KNOWN = TERMINAL | {"xp_splash_replay", "xp_sleep_replay"}


def check_sources(root=ROOT):
    # A new exit, push, publication or changed guard needs review before
    # crediting any exclusion. Check whole files, including negative premises.
    manifest = Path(__file__).with_name("replay-owners.sha256")
    lines = manifest.read_text().splitlines()
    require(len(lines) == 48, "Incomplete replay ownership dependencies")
    for line in lines:
        digest, path = line.split()
        require(sha256((root / path).read_bytes()).hexdigest() == digest,
                f"Review stored replay ownership before excluding routes: {path}")


# xp-ui/src/app/mod.rs:161-199,218-257 drops the outgoing owner before
# publishing the parent or entering a replacement. A push only suspends.
# mod.rs:797-816,1011-1042,1262-1305,1775-1822 and frontlight.rs:120-136
# distinguish the global sheet (pop back) from entering another activity.
# QR only cancels (epub/children/activity.rs:453-466), and Drop forgets
# the layout via stable_owner.rs:39-45 and epub/children/qr.rs:274-290.
# Text edits locally or pops and forgets on exit (epub/children/text.rs:
# 237-330, text/view.rs:218-221). Crash only pops and forgets on exit
# (startup.rs:98-121, src/activities/boot_sleep/StartupResources.cpp:50).
# Message has no input and forgets on exit (xp-ui/src/utility/owner/message.rs:
# 93-110, dialog.rs:189-190,401). scene.rs:128-133, src/components/
# MenuPresentation.cpp:173-179 and lib/GfxRenderer/GfxRenderer.h:262-269,
# 303-305 forget even the unwrapped root of an overlay. PopupPresentation.cpp:
# 75-89,196-219 and popup.rs:155-203 reuse that root. Splash has no such exit.
FOREIGN = {
    EPUB + "render": "epub-render",
    EPUB + "load_book": "epub-entry",
    EPUB + "book_popup": "epub-build",
    EPUB + "loan_wifi_result": "epub-loan",
    "<xp_ffi::app::home::Home>::load_covers": "home",
    "<xp_ffi::app::home::Home>::paint_frame": "home",
    "<xp_ffi::app::home_books::Collection>::fill_library": "home-library",
    "<xp_ffi::app::library_list::session::Screen>::rebuild": "library-rebuild",
    "xp_ffi::app::viewer::device::bands::popup": "viewer",
    "<xp_ffi::app::transfer::Run>::restart": "transfer",
    "<xp_ffi::app::transfer::Transfer>::failure": "transfer",
    # Wi-Fi poll, manual sync or transfer. None of the terminal owners
    # launches these. wifi.rs:99, transfer.rs:363, epub/progress_sync.rs:297.
    AFTER_JOIN: "ordinary-join",
}


def exclusion(chain, mode, target):
    if target not in KNOWN:
        return None
    # src/main.cpp:416 calls join(false), so the callback at 403-404 is null.
    if "joinForSleepSync(SleepNetwork&)" in chain:
        return "silent-sync-join"
    if "xp_ffi::plugin::drain::replay" in chain and mode == "visit":
        # PluginEvents.cpp:382,440-441 passes a mutable std::string, never
        # DROM. BaseTheme.cpp:615-618 takes the transient branch directly.
        return "ram-toast"
    if "<xp_ffi::app::viewer::device::bands::Underlay>::popup" in chain:
        # viewer/device/bands.rs:452-467 passes its own local source.
        # BaseTheme.cpp:615-630,649-651 forbids fallback when provided.
        return "viewer-private-source"
    if "xp_native_home_restore_cover_underlay" in chain:
        return "home-receipt"  # ListBandChrome.cpp:166-174 checks replayHome.
    if "xp_native_restore_navigation" in chain and target != "xp_splash_replay":
        # popup.rs:56-69, PopupPresentation.cpp:258-264, GfxRenderer.h:271-301.
        # Only OwnedPresentation::visit or the exact renderer splash.
        return "navigation-origin"
    # epub/children/owned.rs:129-141, files/device/paint.rs:514-521,
    # library_list/session/paint.rs:535-547 and epub/option_popup.rs:370-394,
    # 414-424 require the exact menu/list slot. Selection passes its own
    # dictionary source (epub/children/selection_render.rs:106-114,
    # src/activities/reader/{SelectionIo.cpp:67,DictionaryPresentation.cpp:82-85}).
    if chain[-1].startswith("ReaderOptionAccess::request(") and chain[-2] in (
        EPUB + "present_list_popup",
        "<xp_ffi::app::files::device::Screen as xp_ffi::app::Session>::render",
        "<xp_ffi::app::library_list::session::Screen as xp_ffi::app::Session>::render",
        "xp_ffi::app::epub::option_popup::selection::present",
    ):
        return "private-option-receipt"
    if TEXT in chain and TEXT_POPUP in chain and target != "xp_text_settings_replay":
        # epub/children/text/view.rs:225-232 and option_popup/text_settings.rs:12-21.
        return "text-option-receipt"
    if BEFORE_SLEEP in chain or "SleepNetwork::join(bool)" in chain:
        # driver.rs:72-105 and main.cpp:490-505 deliver BEFORE exit.
        # Only the SD error returns before subscription discovery (main.cpp:
        # 982-986,1019, ActivityManager.cpp:171-176). PluginEvents.cpp:48,
        # plugin.rs:508-533 and plugin/drain.rs:69-83 require a subscriber.
        if target == "xp_message_replay":
            return "sd-error-before-subscriptions"
        return None
    if target in TERMINAL:
        return next((FOREIGN[n] for n in chain if n in FOREIGN), None)
    return None


def check_message_callers(direct):
    # Additional linked launchers could publish Message with a working SD.
    # All four dialog descriptors default to kind zero (confirmation):
    # updates/mod.rs:236-241, library_list/session.rs:259-269,
    # viewer/mod.rs:28-38, files/mod.rs:63-68. Message is kind 2
    # (dialog.rs:480-500). The separate native launch is setup's SD error.
    dialogs = {n for n, calls in direct.items() if "xp_app_dialog_push" in calls}
    require(dialogs == {
        "<xp_ffi::app::updates::Screen>::confirm",
        "<xp_ffi::app::library_list::session::Screen>::confirm",
        "<xp_ffi::app::viewer::device::Screen as xp_ffi::app::Session>::input",
        "<xp_ffi::app::files::Session<u32>>::choose::<&xp_ffi::app::files::device::card::Card>::{closure#0}",
    }, f"Review dialog launchers: {dialogs}")
    messages = {n for n, calls in direct.items()
                if any(c.startswith("ActivityManager::goToFullScreenMessage(") for c in calls)}
    require(messages == {"setup()"}, f"Review full-screen message launchers: {messages}")
