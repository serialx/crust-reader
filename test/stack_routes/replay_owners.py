"""X3 ownership proofs for selected stored replay edges.

A push preserves its parent. Only use these rules for reviewed owners,
never for a generic activity or an unknown policy slot.
Paths in comments are relative to rust/crates/xp-ffi/src/app unless qualified.
"""

from hashlib import sha256
from pathlib import Path

from linked import require
import popup_layer as popups
import replay_dictionary as dictionary
import replay_reader as reader
import toolbar_replay as toolbar
import viewer_page
import viewer_replay as viewer

ROOT = Path(__file__).resolve().parents[2]
EPUB = "<xp_ffi::app::epub::EpubSession>::"
TEXT = "<xp_ffi::app::epub::children::text::Owner>::render"
TEXT_POPUP = "xp_ffi::app::epub::option_popup::text_settings::popup"
OPTION = "xp_ffi::app::epub::option_popup::rows::submit"
FILE_OPTIONS = "xp_ffi::app::epub::option_popup::file_options"
OPTION_SUBMITTERS = ("<xp_ffi::app::epub::EpubSession>::present_list_popup", FILE_OPTIONS, TEXT_POPUP)
AFTER_JOIN = "xp_ffi::plugin::drain::after_join"
BEFORE_SLEEP = "xp_ffi::plugin::drain::before_sleep"
# Every popup below the drain is a plugin toast.
TOAST = "xp_plugin_drain_all"
TRANSFER = "<xp_ffi::app::transfer::Transfer as xp_ffi::app::Session>::"
TRANSFER_RUN = "<xp_ffi::app::transfer::Run>::"
TRANSFER_FAILURE = "<xp_ffi::app::transfer::Transfer>::failure"
TRANSFER_PAINT = {f"<xp_ui::network::{kind}::State>::paint::<xp_ffi::app::transfer::Run>"
                  for kind in ("web", "calibre")}
TERMINAL = {"xp_qr_replay", "xp_text_settings_replay", "xp_message_replay", "xp_crash_replay"}
KNOWN = TERMINAL | {"xp_splash_replay", "xp_sleep_replay"}


# Joined X3 receipt constructors and optional operations. Check even if a
# policy edit removes the last declaration of a kind (inventory alone could
# otherwise mistake this for the earlier native-only image).
JOINED = {
    "RecordedList": "xp_recorded_list_replay",
    "Transfer": "xp_transfer_replay",
    "Menu": "xp_menu_replay",
    "Home": "xp_home_replay",
    "Update": "xp_update_replay",
    "Keyboard": "xp_keyboard_replay",
    "Wifi": "xp_wifi_replay",
    "Details": "xp_details_replay",
    "ReaderList": "xp_reader_list_replay",
    "XtcChapters": "xp_xtc_chapters_replay",
    "Dialog": "xp_dialog_replay",
}
HOME_RESTORE = "xp_ffi::app::home::bands::restore_cover_underlay"
DIALOG = JOINED["Dialog"]
READER_LIST = "xp_reader_list_replay"
# Files and Library share the reader list record. Their option popup asks for
# exactly the owner's slot (files/device/paint.rs, library_list/session/paint.rs).
SHELF_RENDER = {
    "<xp_ffi::app::files::device::Screen as xp_ffi::app::Session>::render": "files",
    "<xp_ffi::app::library_list::session::Screen as xp_ffi::app::Session>::render": "library",
}
LIBRARY = "<xp_ffi::app::library_list::session::Screen"
LIBRARY_REBUILD = LIBRARY + ">::rebuild"
LIBRARY_ENTER = LIBRARY + " as xp_ffi::app::Session>::enter"
# One function fills the reader list record (epub/children/displayed.rs), and these are the
# only screens that call it. The reader children and the end page use the function between.
READER_RECORD = "<xp_ffi::app::epub::children::displayed::Live>::retain"
READER_BETWEEN = "xp_ffi::app::epub::children::menu_underlay::retain"
READER_WRITERS = (
    "<xp_ffi::app::files::device::paint::",
    "<xp_ffi::app::library_list::session::paint::Target>::prepare",
    "<xp_ffi::app::epub::children::owned::ListFrame>::paint",
    "<xp_ffi::app::epub::children::end::EndRows>::paint",
    "xp_ffi::app::epub::children::menu_underlay::present::<",
)
KO = {
    "KoSettings": "xp_ko_settings_replay",
    "ManualSync": "xp_manual_sync_replay",
    "Catalog": "xp_catalog_replay",
    "Hub": "xp_hub_replay",
    "Opds": "xp_opds_replay",
    "PluginCatalog": "xp_plugin_catalog_replay",
}
KO_OPTIONS = {
    "<xp_ffi::app::ko_settings::Editor>::render": KO["KoSettings"],
    "<xp_ffi::app::catalog::device::Screen as xp_ffi::app::Session>::render": KO["Catalog"],
}
SHELLS = {
    "Hub": "xp_ffi::app::catalog::hub::Hub",
    "Opds": "xp_ffi::app::catalog::opds::Opds",
    "PluginCatalog": "xp_ffi::app::catalog::plugins::binding::screen::Catalog",
}
SHELL_EXIT = {name: f"<xp_ffi::app::catalog::shell::Shell<{ty}> as xp_ffi::app::Session>::exit"
              for name, ty in SHELLS.items()}
POPUP_DRAW = "<xp_ffi::app::abi::Resources>::popup_draw"
SYNC_RUN = "<xp_ffi::app::epub::manual_sync::ManualSync>::run"
KNOWN.update(JOINED.values())
KNOWN.update(KO.values())
CHAPTERS = JOINED["XtcChapters"]
KNOWN.add(reader.ROOT)
KNOWN.update(toolbar.ROOTS)
KNOWN.add(viewer_page.ROOT)
# mod.rs: create launches the viewer with a replacement, and only its delete
# confirmation and the global sheet open above it. Neither starts Wi-Fi. Its
# exit forgets the record (viewer/device/bands.rs: leave) before the next owner
# enters (xp-ui/src/app/mod.rs:161-199,218-257). So these never see the root.
BESIDE_VIEWER = (*(n for n in reader.REPLACED if "::viewer::" not in n), "<xp_ffi::app::epub::")
SYNC_PROGRESS = {"<xp_ffi::app::epub::manual_sync::ManualSync>::" + name
                 for name in ("event", "run", "activate")}
SECTION = "<xp_ffi::app::settings::section::Editor>::render_section"


DETAILS_PARENTS = {
    f"<xp_ffi::app::catalog::shell::Shell<xp_ffi::app::catalog::{owner}> as xp_ffi::app::Session>::exit"
    for owner in ("plugins::binding::screen::Catalog", "opds::Opds")
}
SECTION_RESULT = "<xp_ffi::app::settings::section::Editor as xp_ffi::app::Session>::returned"
COVER_SLOTS = {"xp_details_" + suffix for suffix in ("prepare", "band", "release", "release_pixels")}


def check_sources(root=ROOT):
    # A new exit, push, publication or changed guard needs review before
    # crediting any exclusion. Check whole files, including negative premises.
    manifest = Path(__file__).with_name("replay-owners.sha256")
    lines = manifest.read_text().splitlines()
    require(len(lines) == 63, "Incomplete replay ownership dependencies")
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
# 93-110, dialog.rs:189-190,409). scene.rs:113-118, src/components/
# MenuPresentation.cpp:110-116 and lib/GfxRenderer/GfxRenderer.h:257-264,
# 306-308 forget even the unwrapped root of an overlay. scene/overlay.rs (begin,
# capture) reuses that root. Splash has no such exit.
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
    # launches these. wifi.rs:103, transfer.rs:363, epub/progress_sync.rs:297.
    AFTER_JOIN: "ordinary-join",
}


def exclusion(chain, mode, target):
    if reason := reader.exclusion(chain, target) or dictionary.exclusion(chain, target):
        return reason
    if reason := viewer.exclusion(chain, target):
        return reason
    if target == viewer_page.ROOT and (AFTER_JOIN in chain or any(n.startswith(BESIDE_VIEWER) for n in chain)):
        return "viewer-replaced"
    # The question to a live source has the same owner as the popup that asks.
    asked = popups.asker(chain)
    if target in COVER_SLOTS:
        # page/replay.rs:80-102 adopts COVER only for repeat + output.
        # main.cpp:649 uses the false default. scene/overlay.rs forwards the
        # caller's flag in xp_popup_layer_rows and supplies false in show.
        # Only SleepRows.cpp:12 can request repeat. A captured popup may
        # retain the loan after exit, even on a later rebuild.
        if any(n.startswith("SerialScreenshotState writeSerialScreenshot") for n in chain):
            return "single-screenshot"
        if popups.transient(chain):
            return "single-popup"
        return None
    if target not in KNOWN:
        return None
    # src/main.cpp:397 calls join(false), so the callback at 384-385 is null.
    if "joinForSleepSync(SleepNetwork&)" in chain:
        return "silent-sync-join"
    if TOAST in chain and mode == "visit":
        # PluginEvents.cpp, toast lends a mutable std::string, never
        # DROM. scene/overlay.rs, submit: such a label never asks a live source.
        return "ram-toast"
    if viewer.POPUP in chain:
        # viewer/device/bands.rs, Underlay::popup, passes its own local source.
        # scene/overlay.rs, submit, has no fallback for a provided source.
        return "viewer-private-source"
    if HOME_RESTORE in chain and target != "xp_home_replay":
        # home/bands.rs (current) checks owner, replay and embedded address.
        return "home-receipt"
    if "xp_native_restore_navigation" in chain and target != "xp_splash_replay":
        # popup.rs, PopupPresentation.cpp and GfxRenderer.h:266-298.
        # Only OwnedPresentation::visit or the exact renderer splash.
        return "navigation-origin"
    # epub/children/owned.rs:129-141, files/device/paint.rs:514-521,
    # library_list/session/paint.rs:535-547 and epub/option_popup.rs:430-462,
    # 476-483 require the exact menu/list slot. Selection passes its own
    # dictionary source (epub/children/selection_render.rs:106-114,
    # epub/children/publication.rs: current).
    if len(asked) > 1 and asked[-1] == OPTION and asked[-2] in (
        EPUB + "present_list_popup",
        FILE_OPTIONS,
        "xp_ffi::app::epub::option_popup::selection::present",
    ):
        # epub/option_popup.rs: present_list_popup asks for the displayed reader list.
        # Files and Library ask for their own slot. All three hold this record.
        if target == READER_LIST and asked[-2] in (EPUB + "present_list_popup", FILE_OPTIONS):
            return None
        return "private-option-receipt"
    if SECTION in chain and TEXT_POPUP in chain and target != "xp_recorded_list_replay":
        # settings/section/paint.rs:26-49 accepts only this command arena.
        return "settings-option-receipt"
    if TEXT in chain and TEXT_POPUP in chain and target != "xp_text_settings_replay":
        # epub/children/text/view.rs:225-232 and option_popup/text_settings.rs:12-22.
        return "text-option-receipt"
    # ko_settings/paint.rs:188-192 and catalog/device/paint.rs:189-193
    # ask ReaderSync.cpp:175-181 for this owner. text_settings.rs:12-22
    # requires the identical non-null renderer source before submission.
    for caller, receipt in KO_OPTIONS.items():
        if caller in chain and TEXT_POPUP in chain and target != receipt:
            return "ko-option-receipt"
    if BEFORE_SLEEP in chain or "SleepNetwork::join(bool)" in chain:
        # driver.rs:72-105 and main.cpp:471-486 deliver BEFORE exit.
        # Only the SD error returns before subscription discovery (main.cpp:
        # 963-967,1000, ActivityManager.cpp:171-176). PluginEvents.cpp:48,
        # plugin.rs:508-533 and plugin/drain.rs:69-83 require a subscriber.
        if target == "xp_message_replay":
            return "sd-error-before-subscriptions"
        return None
    if target in KO.values():
        # mod.rs:604-617,781-788 replaces the stack for OPDS and Plugins.
        # catalog/{opds.rs:316,plugins/binding/screen.rs:399-405} create
        # these roots. Only Hub can be pushed over Plugins (screen.rs:828).
        # shell.rs:1065-1086 forgets before the restart popup, via
        # shell/paint.rs:791-793. Keep the suspended parent over Hub.
        for name, exit_fn in SHELL_EXIT.items():
            if name == "Hub" and target == KO["PluginCatalog"]:
                continue
            if (exit_fn, POPUP_DRAW) in zip(chain, chain[1:]):
                return "catalog-forgotten"
        # manual_sync.rs:284-298 passes event 3 from run. abi.rs:67-77
        # then runs sync directly, bypassing the after_join callback in
        # run.rs:243-249. Keep the actual Enter and Connected paths.
        if SYNC_RUN in chain and "xp_ui_koreader_sync" in chain and AFTER_JOIN in chain:
            return "manual-sync-without-join"
    if target == "xp_home_replay":
        # mod.rs:1045-1087,764-788 routes every Home book and menu through
        # replace. xp-ui/app/mod.rs:236-257 exits even suspended parents.
        # mod.rs:1271 and home.rs:245-251 hand off the *unwrapped* root to
        # the kept Home, including null on failure. GfxRenderer.h:290-298
        # replaces even a pinned popup underlay. scene/list/memo.rs (keep)
        # copies no source. Navigation rebuild has no live binding.
        # In particular the optional Home catalog route replaces Home
        # before catalog/shell.rs:488 can push Wi-Fi. The global sheet
        # (frontlight.rs:116-136) only pops. No ordinary join can keep Home.
        # home.rs:192-235 loads the library before complete_entry. The
        # initial model blocks render (xp-ui/home/activity.rs:13-58).
        # mod.rs:744-761,1518-1520 and xp-ui/app/mod.rs:210-213,236-257
        # only replace with a fresh Home, never push a second live one.
        home = "<xp_ffi::app::home::Home>::"
        if home + "enter" in chain and "<xp_ffi::app::home_books::Collection>::fill_library" in chain:
            return "home-before-entry"
        # The only paint_frame call forgets even an overlay root first
        # (home.rs: render, home/bands.rs: forget, GfxRenderer.h:306).
        # Its grid popups at home.rs:462-477 precede preparation and
        # publication. load_covers runs afterwards or on a retry. Keep
        # those popups, restoration, frontlight, screenshots and sleep.
        if home + "paint_frame" in chain and popups.DRAWN in chain:
            return "home-before-publish"
        if any(n in chain for n in SYNC_PROGRESS):
            return "manual-progress"
        for n in chain:
            if n in FOREIGN and FOREIGN[n] not in ("home", "home-library"):
                return FOREIGN[n]
            if n.startswith("<xp_ffi::app::transfer::Transfer as xp_ffi::app::Session>::"):
                return "transfer"
        return None
    if target == READER_LIST:
        # library_list/session.rs: choose(2 or 3), input after a retry and returned
        # rebuild while the last Library list is still displayed. The popup is drawn
        # over it. On enter the previous owner has exited and forgotten its source.
        if LIBRARY_REBUILD in chain and LIBRARY_ENTER not in chain:
            return None
        # Files and Library (files/device.rs, library_list/session.rs) draw no other
        # popup from the loop, and push only the dialog and the keyboard. The
        # picker is a Files screen over the update screen, which draws after the
        # picker was dropped (files/device.rs: exit). A reader
        # or viewer opened from them replaces them first. So the rules below hold
        # for them as for the reader. Sleep, screenshots, the BLE restart popup
        # and unknown callers stay charged for every list.
        #
        # Only reader children and the EPUB and XTC end pages publish the rest.
        # A leaving child is dropped, which forgets it (children/owned.rs:123-128,
        # percent.rs:484-488). end_close hands it to navigation first (end.rs:51,
        # src/activities/reader/RustEpubResources.cpp: end_close). A replacement
        # drops the reader before the next owner enters (xp-ui/src/app/mod.rs:
        # 161-199,218-257), so other activities and a new book load never see it.
        # No child or end page can push Wi-Fi: only account sync does, after the
        # menu has closed (epub/manual_sync/auth.rs:57, base.rs: handle_end_menu).
        if AFTER_JOIN in chain:
            return "ordinary-join"
        if any(n in chain for n in SYNC_PROGRESS):
            return "manual-progress"
        for n in chain:
            if n in FOREIGN and n not in (EPUB + "render", EPUB + "book_popup"):
                return FOREIGN[n]
            # Every Session owner is another activity. Neither a list child nor
            # the end page pushes one: only a bookmark rename pushes, and that
            # is the keyboard, which is not a Session.
            if " as xp_ffi::app::Session>::" in n or n.startswith(SYNC_RUN.removesuffix("run")):
                return "other-activity"
        # A turn back from the end page can build a chapter while its rows are
        # still displayed (base.rs: render_base, loop_owner.rs:159). Keep it.
        return None
    if target == CHAPTERS:
        # xtc.rs pushes the picker over the XTC reader (epub/xtc/chapters.rs:
        # create). Its only transition is a pop (xtc.rs finish), and exit
        # forgets the receipt before the reader resumes. The global sheet
        # only pops back to it (frontlight.rs:120-136). It never starts
        # Wi-Fi, a transfer or a sync, so no network owner can be current
        # above its picture. Pre-sleep and sleep capture precede the exit.
        for n in chain:
            if n in FOREIGN:
                return FOREIGN[n]
            if n.startswith(TRANSFER) or n in SYNC_PROGRESS:
                return "network-owner"
            if n in DETAILS_PARENTS or n in SHELL_EXIT.values() or n == SECTION_RESULT:
                return "other-parent"
        return None
    # A confirmation or an interval is an activity of its own. Dialog::exit
    # calls begin_dialog, which forgets the record, before the parent gets the
    # result (xp-ui/src/utility/owner.rs:385-399, xp-ui/src/app/mod.rs:190-206).
    # So the restart popup of Transfer after a dialog result never sees it. A
    # percent dialog is a reader child: its Drop forgets the record
    # (epub/children/percent.rs:484-488) before the page draws again. A retired
    # delete confirmation hands a native copy to navigation, never this record.
    # The rules below therefore hold for it. A toast, a popup of an unknown
    # caller, a screenshot and sleep stay charged.
    if target in JOINED.values() or target in KO.values():
        # app/mod.rs:586-630,656-718,739-788,1519 uses replacement
        # for reader, home, library, bitmap and transfer. The other
        # create calls are the frontlight, sleep and settings section.
        # Transfer's SelectModes push (transfer.rs:328) can suspend
        # Transfer, but the selector pops before the result and forgets
        # even after a handoff (network_modes.rs:387,472-491).
        #
        # xp-ui/app/mod.rs:161-210,236-257 exits current AND parents
        # before entering a replacement. mod.rs:1269-1305 dispatches:
        # settings.rs:337-347 and network_modes.rs:472-491 forget menus.
        # settings/section.rs:307-309, section/buttons.rs:229-240,
        # section/clock.rs:218-221 + clock/paint.rs:52-61 and
        # ble_settings.rs:106-109 forget the recorded command range.
        # updates/mod.rs:306-308 calls UpdateCanvas.cpp:614-617,143-147.
        # keyboard/replay.rs:80-88 independently requires current identity.
        # Never generalize this to pushes. Settings can push Wi-Fi,
        # KO sync or updates, and updates can push Wi-Fi (section.rs:
        # 119-165, ko_settings.rs:302, updates/mod.rs:187-198).
        # Only progress reaches event/run (manual_sync.rs:308-335,
        # paint.rs:225-230). It replaces at manual_sync.rs:141-153.
        # The pushed account form uses Login or SignUp (auth.rs:6-35).
        # Wi-Fi forgets the hit slot on build and exit (xp-ui/network/
        # wifi_owner/mod.rs:311-314,650-651). app/mod.rs:1285 dispatches
        # exit before the parent resumes. wifi.rs:417-422 can first hand
        # off a kept list, which replaces the source (scene/kept_list.rs:
        # keep). No live Wi-Fi replay survives that pop. A keyboard push
        # can leave the picker current on the panel. Keep both screenshot
        # consumers, popup capture, the poll toast and pre-exit sleep.
        # mod.rs:1275-1305 dispatches to ko_settings.rs:187-189,
        # epub/manual_sync.rs:337-339, catalog/device.rs:357-358 and
        # catalog/shell.rs:1065-1068. All forget via ReaderSync.cpp:
        # 161-165 before replacement. Keep Wi-Fi join and pre-sleep
        # callbacks, and the progress screen's own ManualSync receipt.
        if target != KO["ManualSync"] and any(n in chain for n in SYNC_PROGRESS):
            return "manual-progress"
        if target == "xp_transfer_replay":
            # The effect method dispatches all calls in one match. A paint
            # issues only Publish (zero changes) and Paint, neither of
            # which can request a toast (web.rs:113-116, calibre.rs:97-100,
            # transfer.rs:295-305,428-439,478-484).
            if TRANSFER_PAINT.intersection(chain) and any(n in chain for n in (
                    AFTER_JOIN, TRANSFER_FAILURE, TRANSFER_RUN + "restart")):
                return "transfer-paint-only"
            # Transfer::run passes the event unchanged (transfer.rs:135-146,
            # 165-218). Only a Wi-Fi result or mode result can reach web
            # start. Entry can select only mode zero, which pushes Wi-Fi.
            # Exit and tick never start the server. PluginDrain is issued
            # only by start (network/web.rs:117-257, transfer.rs:363).
            if AFTER_JOIN in chain and any(TRANSFER + event in chain for event in ("enter", "input", "exit")):
                return "transfer-not-joining"
            # Event 1 can show the restart popup, but cannot push a child,
            # allocate a DNS service or copy names (network/web.rs:136-155,
            # network/calibre.rs:131-149, transfer.rs:240-243,340-346,433-474).
            if TRANSFER + "exit" in chain and TRANSFER_FAILURE in chain:
                return "transfer-exit"
            # transfer.rs:182-200 forgets the root on replacement, including
            # under a toast. Repaint forgets it before rewriting any label
            # (transfer/paint.rs:373). A push does not imply either event.
            # In particular, Calibre requests paint before pushing Wi-Fi
            # (network/calibre.rs:120-131). Keep the poll toast even if the
            # child usually paints first. Charge Transfer's own failures,
            # restart and web PluginDrain (network/web.rs:235-253) too.
            return next((FOREIGN[n] for n in chain if n in FOREIGN
                         and n != AFTER_JOIN and FOREIGN[n] != "transfer"), None)
        for n in chain:
            if n in FOREIGN and n != AFTER_JOIN:
                return FOREIGN[n]
            if n.startswith("<xp_ffi::app::transfer::Transfer as xp_ffi::app::Session>::"):
                return "transfer"
        # catalog/details.rs:62-85 can pop or open the description.
        # page.rs:252-283, definition.rs:37-71,98-115,135-157 allow
        # Definition and its clip. The global panel only pops (frontlight.rs:
        # 120-122,207 onward). None pushes Wi-Fi. Leaving the child forgets
        # its receipt before the catalog resumes (page.rs:219-227 and
        # xp-ui/app/mod.rs:161-210). Keep pre-sleep and unknown callers.
        if target == "xp_details_replay":
            if AFTER_JOIN in chain and "xp_ffi::app::wifi::poll" in chain:
                return "ordinary-join"
            # xp-ui/app/mod.rs:161-179,197-206,247-251 exits the child
            # before popping its parent or delivering a section result.
            # DetailsSurface.cpp:127-132 forgets the unwrapped source.
            # No descendant above Details is a catalog or Editor.
            # Catalog teardown can show a restart popup (shell.rs:
            # 1064-1089), but the Details receipt is already gone.
            if any(n in DETAILS_PARENTS for n in chain):
                return "catalog-parent-exit"
            if SECTION_RESULT in chain:
                return "section-result"
        if target == "xp_keyboard_replay" and AFTER_JOIN in chain and "xp_ffi::app::wifi::poll" in chain:
            # wifi::poll is a different current target (mod.rs:1019-1028).
            # Manual sync and transfer also run only on their own target.
            return "ordinary-join"
    if target in TERMINAL:
        return next((FOREIGN[n] for n in chain if n in FOREIGN), None)
    return None


ALL_ROWS = ("reader", "files", "library")


def reader_rows(chain, target):
    """Which displayed lists a caller can still find on the panel.

    "reader" is every reader child, end page and percent popup. A record has one
    kind, so labels, leaves and rebuilds of different kinds never mix.
    """
    if target != READER_LIST:
        return None
    asked = popups.asker(chain)
    if len(asked) > 2 and tuple(asked[-2:]) == (FILE_OPTIONS, OPTION) and asked[-3] in SHELF_RENDER:
        return (SHELF_RENDER[asked[-3]],)
    if LIBRARY_REBUILD in chain:
        return ("library",)
    # The percent popup is a child (children/activity.rs: render). No page level
    # call runs while it is current, and it never owns an option popup.
    if EPUB + "present_list_popup" in chain:
        return ("list",)
    # Only the end page is not a child, so only it survives into the page's own
    # calls. Its rows have no header or help (xp-ui/src/reader_chrome/list.rs:
    # 295-330,539-542), so the resident leaves are text, icons and the footer.
    return ("end",) if any(n.startswith(EPUB) for n in chain) else ALL_ROWS


def check_message_callers(direct):
    # Additional linked launchers could publish Message with a working SD.
    # All four dialog descriptors default to kind zero (confirmation):
    # updates/mod.rs:236-241, library_list/session.rs:259-269,
    # viewer/mod.rs:30-40, files/mod.rs:63-68. Message is kind 2
    # (dialog.rs:493-512). The separate native launch is setup's SD error.
    viewer = "<xp_ffi::app::viewer::device::Screen as xp_ffi::app::Session>::input"
    confirm = "xp_ffi::app::viewer::confirm::<" + viewer + "::{closure#1}>"
    dialogs = {n for n, calls in direct.items() if "xp_app_dialog_push" in calls}
    require(dialogs == {
        "<xp_ffi::app::updates::Screen>::confirm",
        "<xp_ffi::app::library_list::session::Screen>::confirm",
        confirm,
        "<xp_ffi::app::files::Session<u32>>::choose::<&xp_ffi::app::files::device::card::Card>::{closure#0}",
    }, f"Review dialog launchers: {dialogs}")
    callers = {n for n, calls in direct.items() if confirm in calls}
    require(callers == {viewer}, f"Review viewer confirmation callers: {callers}")
    messages = {n for n, calls in direct.items()
                if any(c.startswith("ActivityManager::goToFullScreenMessage(") for c in calls)}
    require(messages == {"setup()"}, f"Review full-screen message launchers: {messages}")


def check_option_callers(direct):
    # The private receipt holds for these screens only. The white tables
    # stay private while the fallback alone hands its frame to deliver.
    for target, expected in {
        FILE_OPTIONS: {"<xp_ffi::app::files::device::Screen as xp_ffi::app::Session>::render",
                       "<xp_ffi::app::library_list::session::Screen as xp_ffi::app::Session>::render"},
        "xp_ffi::app::epub::option_popup::rows::deliver": {"xp_ffi::app::epub::option_popup::white::replay"},
    }.items():
        callers = {n for n, calls in direct.items() if target in calls}
        require(callers == expected, f"Review callers of {target}: {callers}")


def reader_writers(functions, blocks):
    """The screens that can store the reader list record."""
    ref = f'# {functions[READER_LIST]["address"]} <{READER_LIST}>'
    stored = {n for n, body in blocks.items() if ref in body}
    require(stored == {READER_RECORD}, f"Review who fills the reader list record: {stored}")

    def callers(name):
        mark = f'\t{functions[name]["address"]} <{name}>'
        return {n for n, body in blocks.items() if mark in body}

    found = callers(READER_RECORD)
    if READER_BETWEEN in found:
        found = found - {READER_BETWEEN} | callers(READER_BETWEEN)
    missing = [one for one in READER_WRITERS if not any(n.startswith(one) for n in found)]
    require(not missing and all(n.startswith(READER_WRITERS) for n in found),
            f"Review reader list receipt writers: {sorted(found)}")
    return sorted(found)


def check_joined_slots(slots):
    expected = {f"{owner}.PresentationSource.replay": name for owner, name in (JOINED | KO).items()}
    expected.update({
        "Popup.PresentationSource.use": popups.POPUP_VISIT,
        "PopupLoan.PresentationSource.use": popups.LOAN_VISIT,
        "Options.PresentationRows.paint": "xp_option_paint",
        "Details.DetachedRows.band": "xp_details_band",
        "Details.DetachedRows.prepare": "xp_details_prepare",
        "Details.DetachedRows.release": "xp_details_release",
        "Details.DetachedRows.releasePixels": "xp_details_release_pixels",
    })
    actual = {slot: name for group in slots.values() for slot, name in group.items()}
    for slot, name in expected.items():
        require(actual.get(slot) == name, f"Review joined replay binding {slot} -> {name}")


def check_joined_sources(root=ROOT):
    manifest = Path(__file__).with_name("joined-replay.sha256")
    entries = [line.split() for line in manifest.read_text().splitlines()]
    require(len({path for _, path in entries}) == len(entries) == 114, "Incomplete joined replay proof")
    for digest, path in entries:
        require(sha256((root / path).read_bytes()).hexdigest() == digest,
                f"Review joined replay before narrowing: {path}")


def pixels_ready(chain, target):
    # Popup capture prepares synchronously (scene/overlay.rs: capture),
    # serial does not release.
    # A teardown visit precedes unpublish in sleep.rs:175-181 (xp-ui).
    # release_pixels_into is later, in prepare_artwork:243. A background
    # rebuild after that release MUST keep the complete prepare suffix.
    if target == "xp_sleep_replay":
        return True
    # Details copies use captureSleepList with deferPixels=false
    # (DetailsSurface.cpp:302-312, SleepListSource.cpp:236,254-258).
    # The outer prepare still calls SleepList::prepare on the ready path.
    if target != "xp_details_prepare":
        return False
    if chain[-1].startswith("SerialScreenshotState writeSerialScreenshot"):
        return True
    return tuple(chain[-2:]) == (popups.CAPTURE, popups.PREPARE)


def check_joined_sites(sites):
    # Missing line tables or an unrecognised inline frame must not silently
    # lose an operation just because some other caller uses the same kind.
    for start, mode, kinds in (
        (popups.PREPARE, "detached", {"prepare"}),
        (popups.PAINT, "detached", {"band"}),
        (popups.RESET, "detached", {"release"}),
        (popups.OPERATIONS["releasePixels"], "detached", {"releasePixels"}),
        ("PresentationSource::deliver(", "detached", {"band"}),
        ("SerialScreenshotState writeSerialScreenshot", "detached", {"prepare", "release", "band"}),
        ("<xp_ui::boot::sleep::rows::Rows<", "sleep", {"prepare", "release", "band"}),
        ("xp_ui::boot::sleep::prepare_artwork", "sleep", {"releasePixels"}),
        ("xp_option_paint", "option", {"band"}),
    ):
        seen = {s["kind"] for caller, group in sites.items() if caller.startswith(start)
                for s in group if s["mode"] == mode}
        require(kinds <= seen, f"Missing joined dispatch {start}: {kinds - seen}")
    # The compiler inlines prepare_existing in both arms of sleep_rows.rs:
    # 79-99. One surviving site cannot attest the other.
    prepares = {s["pc"] for group in sites.values() for s in group
                if s["mode"] == "sleep" and s["kind"] == "prepare"}
    require(len(prepares) >= 2, "Missing sleep prepare or rebuild dispatch")
