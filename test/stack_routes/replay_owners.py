"""X3 ownership proofs for selected stored replay edges.

A push preserves its parent. Only use these rules for reviewed owners,
never for a generic activity or an unknown policy slot.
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


# Joined X3 receipt constructors and optional operations. Check even if a
# policy edit removes the last declaration of a kind (inventory alone could
# otherwise mistake this for the earlier native-only image).
JOINED = {
    "RecordedList": "xp_recorded_list_replay",
    "Menu": "xp_menu_replay",
    "Update": "xp_update_replay",
    "Keyboard": "xp_keyboard_replay",
}
KNOWN.update(JOINED.values())
SYNC_PROGRESS = {"<xp_ffi::app::epub::manual_sync::ManualSync>::" + name
                 for name in ("event", "run", "activate")}
SECTION = "<xp_ffi::app::settings::section::Editor>::render_section"
KEYBOARD_SLOTS = {"xp_keyboard_" + suffix for suffix in
                  ("replay", "prepare", "band", "release", "release_pixels", "paint")}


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
    if target in KEYBOARD_SLOTS:
        # Only dictionary pages enter wrapRows (DictionaryPresentation.cpp:
        # 36-53). Its page is adopted with the dictionary operations.
        if chain[-1].startswith("(anonymous namespace)::DialogRows::prepare("):
            return "dictionary-page"
        if target != "xp_keyboard_replay":
            if not any("PopupPresentation::" in n for n in chain):
                return None  # Detached sleep pixels can outlive the activity.
            target = "xp_keyboard_replay"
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
    if SECTION in chain and TEXT_POPUP in chain and target != "xp_recorded_list_replay":
        # settings/section/paint.rs:26-49 accepts only this command arena.
        return "settings-option-receipt"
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
    if target in JOINED.values():
        # app/mod.rs:586-630,656-718,739-788,1519 uses replacement
        # for reader, home, library, bitmap and transfer. The other
        # create calls are the frontlight, sleep and settings section.
        # Transfer's SelectModes push (transfer.rs:328) can suspend
        # Transfer, but the selector pops before the result and forgets
        # even after a handoff (network_modes.rs:374,447-463).
        #
        # xp-ui/app/mod.rs:161-210,236-257 exits current AND parents
        # before entering a replacement. mod.rs:1269-1305 dispatches:
        # settings.rs:337-347 and network_modes.rs:447-463 forget menus.
        # settings/section.rs:307-309, section/buttons.rs:229-240,
        # section/clock.rs:218-221 + clock/paint.rs:52-61 and
        # ble_settings.rs:106-109 forget the recorded command range.
        # updates/mod.rs:306-308 calls UpdateCanvas.cpp:614-617,143-147.
        # keyboard/replay.rs:80-88 independently requires current identity.
        # Never generalize this to pushes. Settings can push Wi-Fi,
        # KO sync or updates, and updates can push Wi-Fi (section.rs:
        # 119-165, ko_settings.rs:302, updates/mod.rs:187-198).
        # Only progress reaches event/run (manual_sync.rs:308-335,
        # paint.rs:234-239). It replaces at manual_sync.rs:141-153.
        # The pushed account form uses Login or SignUp (auth.rs:6-35).
        if any(n in chain for n in SYNC_PROGRESS):
            return "manual-progress"
        for n in chain:
            if n in FOREIGN and n != AFTER_JOIN:
                return FOREIGN[n]
            if n.startswith("<xp_ffi::app::transfer::Transfer as xp_ffi::app::Session>::"):
                return "transfer"
        if target == "xp_keyboard_replay" and AFTER_JOIN in chain and "xp_ffi::app::wifi::poll" in chain:
            # wifi::poll is a different current target (mod.rs:1019-1028).
            # Manual sync and transfer also run only on their own target.
            return "ordinary-join"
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


def check_joined_slots(slots):
    expected = {f"{owner}.PresentationSource.replay": name for owner, name in JOINED.items()}
    expected.update({
        "Keyboard.DetachedRows.prepare": "xp_keyboard_prepare",
        "Keyboard.DetachedRows.releasePixels": "xp_keyboard_release_pixels",
        "Keyboard.DetachedRows.release": "xp_keyboard_release",
        "Keyboard.DetachedRows.band": "xp_keyboard_band",
        "Keyboard.PresentationRows.paint": "xp_keyboard_paint",
    })
    actual = {slot: name for group in slots.values() for slot, name in group.items()}
    for slot, name in expected.items():
        require(actual.get(slot) == name, f"Review joined replay binding {slot} -> {name}")


def check_joined_sources(root=ROOT):
    manifest = Path(__file__).with_name("joined-replay.sha256")
    entries = [line.split() for line in manifest.read_text().splitlines()]
    require(len({path for _, path in entries}) == len(entries) == 37, "Incomplete joined replay proof")
    for digest, path in entries:
        require(sha256((root / path).read_bytes()).hexdigest() == digest,
                f"Review joined replay before narrowing: {path}")


def pixels_ready(chain, target):
    # keyboard/replay.rs:118-133 prepares before adoption, 175-179
    # returns immediately while operations is set. Popup capture prepares
    # synchronously (PopupPresentation.cpp:75-89), serial does not release.
    # A teardown visit precedes unpublish in sleep.rs:175-181 (xp-ui).
    # release_pixels_into is later, in prepare_artwork:243. A background
    # rebuild after that release MUST keep the complete prepare suffix.
    if target == "xp_sleep_replay":
        return True
    if target != "xp_keyboard_prepare":
        return False
    if chain[-1].startswith("SerialScreenshotState writeSerialScreenshot"):
        return True
    return (len(chain) >= 2 and chain[-1].startswith("(anonymous namespace)::PopupPresentation::Snapshot::prepare(")
            and chain[-2].startswith("(anonymous namespace)::PopupPresentation::capture("))


def check_joined_sites(sites):
    # Missing line tables or an unrecognised inline frame must not silently
    # lose an operation just because some other caller uses the same kind.
    for start, mode, kinds in (
        ("(anonymous namespace)::PopupPresentation::Snapshot::prepare(", "detached", {"band", "prepare"}),
        ("(anonymous namespace)::PopupPresentation::rows(", "detached", {"releasePixels"}),
        ("(anonymous namespace)::DialogRows::prepare(", "detached", {"band", "prepare"}),
        ("PresentationSource::deliver(", "detached", {"band"}),
        ("SerialScreenshotState writeSerialScreenshot", "detached", {"prepare", "release", "band"}),
        ("<xp_ui::boot::sleep::rows::Rows<", "sleep", {"prepare", "release", "band"}),
        ("xp_ui::boot::sleep::prepare_artwork", "sleep", {"releasePixels"}),
        ("xp_keyboard_band", "keyboard", {"band"}),
        ("xp_keyboard_release_pixels", "keyboard", {"release"}),
        ("core::ptr::drop_glue::<alloc::boxed::Box<xp_ffi::app::keyboard::replay::Recipe", "keyboard", {"release"}),
    ):
        seen = {s["kind"] for caller, group in sites.items() if caller.startswith(start)
                for s in group if s["mode"] == mode}
        require(kinds <= seen, f"Missing joined dispatch {start}: {kinds - seen}")
    # The compiler inlines prepare_existing in both arms of sleep_rows.rs:
    # 79-99. One surviving site cannot attest the other.
    prepares = {s["pc"] for group in sites.values() for s in group
                if s["mode"] == "sleep" and s["kind"] == "prepare"}
    require(len(prepares) >= 2, "Missing sleep prepare or rebuild dispatch")
