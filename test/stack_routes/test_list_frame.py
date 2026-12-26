"""Guard the audit of the Rust list frame: no screen without a line, and no feed of another owner."""

from pathlib import Path
import tempfile
import unittest
from collections import defaultdict
from unittest import mock

from linked import ConfigError
import list_frame as frame
import popup_layer as popups

FRAMES = {n: 16 for n in (frame.REPLAY, frame.PAINT, frame.POPUP, frame.FEED, *frame.OPERATIONS.values())}
SCREEN = {"Menu": ("xp_ffi::app::menu::leaf", "xp_ffi::app::menu::known")}


def graph(**more):
    return defaultdict(set, {"xp_menu_replay": {"xp_ffi::app::menu::again"}, "xp_ffi::app::menu::again": {frame.REPLAY},
                             "xp_ffi::app::menu::show": {frame.PREPARE}, "xp_home_replay": {"native"}, **more})


def register(direct, frames=FRAMES, **roots):
    slots = defaultdict(dict)
    slots["PresentationSource.replay"] = {"Menu.PresentationSource.replay": "xp_menu_replay",
                                          "Home.PresentationSource.replay": "xp_home_replay",
                                          **{f"{k}.PresentationSource.replay": v for k, v in roots.items()}}
    copies = {frame.KIT: KIT}  # Not linked here, so it has no slot.
    with (mock.patch.object(frame, "check_sources"), mock.patch.object(frame, "check_copies"),
          mock.patch.dict(frame.COPIES, copies, clear=True)):
        return frame.register(slots, frames, direct), slots


KIT = frame.COPIES[frame.KIT]
OWN = ("xp_menu_copy_record", "xp_menu_copy_destroy", "xp_menu_leaf", "xp_menu_valid")
LINES = {frame.KIT: KIT, "MenuCopy": OWN}
CAPTURE = frame.CAPTURE + "Rows>"


def image(record=OWN[0], replay=(CAPTURE,)):
    """A linked image whose menu captures one copy with its own pair of functions."""
    names = [*frame.COPY.values(), *KIT, *OWN, "xp_menu_replay", frame.REPLAY, frame.ADOPT, CAPTURE, "xp_other"]
    functions = {n: dict(address=hex(0x1000 + 16 * i)[2:], frame=16) for i, n in enumerate(names)}
    at = lambda n: int(functions[n]["address"], 16)
    row = {kind: at(name) for kind, name in frame.COPY.items()}
    words = {0x10: [at(record), at(OWN[1])], 0x20: [at(KIT[0]), at(KIT[1])],
             0x40: [row[k] for k in ("band", "release", "prepare", "releasePixels", "redrawScratch", "planBytes")] + [0]}
    blocks = defaultdict(str, {"xp_menu_replay": "# 10 <COPY>\n", "xp_other": "# 20 <DESCRIBED>\n",
                               frame.ADOPT: f"# 40 <{frame.SLEEP}REPEAT>\n"})
    direct = defaultdict(set, {"xp_menu_replay": set(replay), CAPTURE: {frame.ADOPT}, "xp_other": set(), frame.ADOPT: set()})
    return functions, direct, blocks, words


def copies(lines=LINES, **more):
    functions, direct, blocks, words = image(**more)
    read = lambda elf, address, count: words.get(address, [0] * count)[:count]
    with mock.patch.dict(frame.COPIES, lines, clear=True), mock.patch.object(frame, "_elf_words", read):
        found = frame.Copies(functions, direct, blocks, b"", {})
        return found, found.check({"Menu.PresentationSource.replay": "xp_menu_replay"})


class ListFrame(unittest.TestCase):
    def test_page_aligned_recorder(self):
        resource = frame.SCREENS["XtcChapters"][0]
        pair = "421a8d40:\t4227b637\tlui\ta2,0x4227b\n421a8d44:\t00060613\tmv\ta2,a2\n"
        self.assertTrue(frame.aligned_recorder(pair, 0x4227b000, resource))
        for address in (0x4227b002, 0x4227c000, 0):
            self.assertFalse(frame.aligned_recorder(pair, address, resource))
        for bad in ("a2,a3", "a3,a3", "a2,a2,4"):
            self.assertFalse(frame.aligned_recorder(pair.replace("a2,a2", bad), 0x4227b000, resource))

    def test_every_screen_has_a_line(self):
        with mock.patch.dict(frame.SCREENS, SCREEN, clear=True):
            installers, slots = register(graph())
            self.assertEqual(installers, {"xp_ffi::app::menu::show"})
            self.assertEqual(slots["band"], {"ListFrame.DetachedRows.band": "xp_layered_band"})
            self.assertEqual(slots["DisplaySource.paint"], {"ListFrame.DisplaySource.paint": "xp_layered_feed"})
            with self.assertRaisesRegex(ConfigError, r"no line \['Home'\]"):
                register(graph(xp_home_replay={frame.REPRODUCE}))
            with self.assertRaisesRegex(ConfigError, r"no screen \['Menu'\]"):
                register(graph(xp_menu_replay={"native"}, **{"xp_ffi::app::menu::again": set(), "xp_other": {frame.REPLAY}}))
            # A caller that no stored replay reaches, for example behind another table.
            with self.assertRaisesRegex(ConfigError, "Another caller of the Rust list frame"):
                register(graph(unknown={frame.REPLAY}))
            with self.assertRaisesRegex(ConfigError, "Unlinked function"):
                register(graph(), {n: 1 for n in FRAMES if n != frame.FEED})
        with mock.patch.dict(frame.SCREENS, {}, clear=True), self.assertRaisesRegex(ConfigError, r"no line \['Menu'\]"):
            register(graph())

    def test_an_image_without_the_frame(self):
        with mock.patch.dict(frame.SCREENS, {}, clear=True):
            installers, slots = register(graph(**{"xp_ffi::app::menu::again": set(), "xp_ffi::app::menu::show": set()}), {})
            self.assertEqual((installers, set(slots)), (set(), {"PresentationSource.replay"}))
        with mock.patch.dict(frame.SCREENS, SCREEN, clear=True), self.assertRaisesRegex(ConfigError, "no screen"):
            register(graph(**{"xp_ffi::app::menu::again": set()}), {})

    def test_every_source_has_a_line(self):
        frame.check_sources()
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            file = root / "rust/crates/xp-ffi/src/app/menu.rs"
            file.parent.mkdir(parents=True)
            for text in ("layered::replay(app)", "layered::reproduce(app)", "use layered::{self, replay};",
                         "use super::layered::{\n    prepare, replay,\n};"):
                file.write_text(text)
                with self.subTest(text=text):
                    with mock.patch.dict(frame.SCREENS, SCREEN, clear=True):
                        frame.check_sources(root)
                    with mock.patch.dict(frame.SCREENS, {"Home": ("xp_ffi::app::home::leaf",) * 2}, clear=True):
                        with self.assertRaisesRegex(ConfigError, "Add the screen to list_frame.SCREENS: .*app/menu.rs"):
                            frame.check_sources(root)

    def test_a_screen_that_lends_only_copied_rows(self):
        copied = {"xp_ffi::app::menu::again": {frame.ADOPT}}
        with mock.patch.dict(frame.SCREENS, SCREEN, clear=True):
            register(graph(**copied))
            # A kept picture records the screen again outside its replay.
            for name in filter(None, (again for _, again in frame.kept_routes.RECORDED.values())):
                register(graph(**copied, **{name: {frame.REPRODUCE}}))
            with self.assertRaisesRegex(ConfigError, "Another caller of the Rust list frame"):
                register(graph(**copied, unknown={frame.REPRODUCE}))

    def test_a_loan_has_the_feed_of_its_installer(self):
        shown = ("task", "show", "refresh")
        for chain, own in ((shown, True), (("task", "refresh"), False), ((*shown, frame.toolbar.FINISH + "bool)"), False)):
            self.assertEqual(frame.foreign_feed("ListFrame.DisplaySource.paint", chain, {"show"}), not own)
            self.assertEqual(frame.foreign_feed("List.DisplaySource.paint", chain, {"show"}), own)

    def test_the_calls_of_a_screen(self):
        native = "ListBandPresentation::popup(void*, PopupRequest const&)"
        self.assertEqual(frame.outgoing(frame.SCENE, {"native record"}, {frame.SCENE: {"leaf"}}, None), {"leaf"})
        self.assertEqual(frame.outgoing(frame.LEND, {"new", frame.GIVE}, {}, "visitor"), {"new", "visitor"})
        self.assertEqual(frame.outgoing(frame.LEND, {"new", frame.GIVE}, {}, None), {"new", frame.GIVE})
        self.assertEqual(frame.outgoing(popups.POPUP_VISIT, {"take", native}, {}, "visitor"), {"take", frame.POPUP})
        self.assertIsNone(frame.outgoing("xp_other", {"a"}, {}, None))
        # A header of a list has its battery and clock already.
        reads = {"HalGPIO::isUsbConnected() const", "HalClock::formatTime(char*)", "HalPowerManager::getBatteryPercentage() const"}
        self.assertEqual(frame.outgoing("BaseTheme::applyHeaderStatus(x)", reads | {"snprintf"}, {}, None), {"snprintf"})
        with self.assertRaisesRegex(ConfigError, "without a sample"):
            frame.outgoing("BaseTheme::drawHeader(x)", set(), {}, None)

    def test_the_functions_that_install(self):
        lent = "<xp_ffi::app::epub::children::owned::ListFrame>::paint"
        graph = {frame.PREPARE: set(), lent: {frame.PREPARE}, "menu": {lent}, "files": {frame.PREPARE}, "other": {"x"}}
        self.assertEqual(frame.installers(graph), {"menu", "files"})

    def test_the_refresh_can_be_in_another_function(self):
        """The function that prepares a list, its caller, or a function that the caller calls next."""
        app = frame.ROOT / "rust/crates/xp-ffi/src/app/scene/list/layered.rs"
        line, = (i for i, text in enumerate(app.read_text().splitlines(), 1) if "(app.resources.refresh)(" in text)
        site = [("1", "", [f"{app}:{line}"])]
        direct = defaultdict(set, {"render": {"prepare", "finish"}, "prepare": {frame.PREPARE}, "loop": {"render"}})
        for caller in ("prepare", "render", "finish"):
            self.assertEqual(frame.refreshers({"prepare"}, direct, {caller: site}), {caller})
        self.assertEqual(frame.refreshers({frame.SHOW}, direct, {}), {frame.SHOW})
        with self.assertRaisesRegex(ConfigError, "No refresh of the list above"):
            frame.refreshers({"prepare"}, direct, {})

    def test_the_search_for_a_refresh_stays_in_its_screen(self):
        """Each case gave the refresh of another screen, or none, without an error."""
        app = frame.ROOT / "rust/crates/xp-ffi/src/app"
        place = lambda path, text: [("1", "", [f"{app / path}:{next(i for i, code in enumerate((app / path).read_text().splitlines(), 1) if text in code)}"])]
        own, other = place("home.rs", "(self.services.refresh)("), place("scene/list/layered.rs", "(app.resources.refresh)(")
        for top in ("xp_app_render", "<xp_ffi::app::App>::navigate"):
            direct = defaultdict(set, {top: {"paint", "other"}, "paint": {frame.PREPARE}, "other": set()})
            self.assertEqual(frame.refreshers({"paint"}, direct, {"paint": own, "other": other}), {"paint"})
            with self.assertRaisesRegex(ConfigError, f"list of paint is not in its screen: {top}"):
                frame.refreshers({"paint"}, direct, {"other": other})
        # Any function that chooses between screens, with one refresh that the search can see.
        direct = defaultdict(set, {"choose": {"A::render", "B::render"}, "A::render": {frame.PREPARE}, "B::render": set()})
        with self.assertRaisesRegex(ConfigError, "list of A::render is not in its screen: choose"):
            frame.refreshers({"A::render"}, direct, {"B::render": other})

        direct = defaultdict(set, {"draw": {"paint", "one", "two"}, "paint": {frame.PREPARE}, "one": set(), "two": set()})
        traces = {"one": other, "two": own}
        with self.assertRaisesRegex(ConfigError, r"Two functions can refresh the list of paint below draw: \['one', 'two'\]"):
            frame.refreshers({"paint"}, direct, traces)
        for name in ("paint", "draw"):
            with mock.patch.dict(frame.RETURNED, {name: ("one", "two")}):
                self.assertEqual(frame.refreshers({"paint"}, direct, traces), {"one", "two"})
        with mock.patch.dict(frame.RETURNED, {"paint": ("two",)}):
            direct["new"] = {"paint"}
            with self.assertRaisesRegex(ConfigError, r"Review who refreshes the list of paint: \['new'\]"):
                frame.refreshers({"paint"}, direct, traces)
        with mock.patch.dict(frame.RETURNED, {"paint": ("gone",)}):
            with self.assertRaisesRegex(ConfigError, "Review who refreshes the list of paint: .*'gone'"):
                frame.refreshers({"paint"}, direct, traces)

    def test_a_returned_loan_is_read_below_the_named_callers(self):
        dialog, qr = frame.RETURNED
        publish, = frame.RETURNED[qr]
        direct = defaultdict(set, {n: {dialog} for n in frame.RETURNED[dialog]})
        # The recorder of the QR screen is below a function that calls the refreshing one next.
        direct.update({dialog: {frame.PREPARE}, qr: {frame.PREPARE}, "recorded": {qr, publish}, publish: set()})
        self.assertEqual(frame.refreshers({dialog, qr}, direct, {}), {publish, *frame.RETURNED[dialog]})
        direct["new"] = {dialog}
        with self.assertRaisesRegex(ConfigError, "Review who refreshes the list of .*new"):
            frame.refreshers({dialog, qr}, direct, {})
    def test_home_asks_for_its_own_refresh(self):
        """Home writes services.refresh. Without it the search would end at another screen of the App."""
        home = frame.ROOT / "rust/crates/xp-ffi/src/app/home.rs"
        line, = (i for i, text in enumerate(home.read_text().splitlines(), 1) if "(self.services.refresh)(" in text)
        paint, other = "Home::paint_frame", "dialog::Target::render"
        site = lambda place: [("1", "", [place])]
        direct = defaultdict(set, {"xp_app_render": {paint, other}, paint: {frame.PREPARE}, other: set()})
        app = frame.ROOT / "rust/crates/xp-ffi/src/app/scene/list/layered.rs"
        show, = (i for i, text in enumerate(app.read_text().splitlines(), 1) if "(app.resources.refresh)(" in text)
        traces = {paint: site(f"{home}:{line}"), other: site(f"{app}:{show}")}
        self.assertEqual(frame.refreshers({paint}, direct, traces), {paint})

    def test_a_visitor_never_takes_a_sleep_copy(self):
        direct = defaultdict(set, {"copy": {CAPTURE}})
        self.assertEqual(frame.once("xp_menu_replay", {"again"}, direct), {"again"})
        text = 'extern "C" fn xp_menu_replay(\n) {\n    if visit.is_some() != out.is_null() {\n        return false;\n    }\n    if %s {\n        return copy(app);\n    }\n}\n'
        with tempfile.TemporaryDirectory() as folder, mock.patch.object(frame, "ROOT", Path(folder)):
            file = Path(folder) / "rust/crates/xp-ffi/src/app/menu.rs"
            file.parent.mkdir(parents=True)
            file.write_text(text % "repeat && !out.is_null()")
            self.assertEqual(frame.once("xp_menu_replay", {"again", "copy"}, direct), {"again"})
            # This one takes its copy for a visitor too.
            file.write_text(text.replace("(\n)", "(\n    raw: Raw,\n    _: bool,\n)") % "!out.is_null()")
            self.assertEqual(frame.once("xp_menu_replay", {"again", "copy"}, direct), {"again", "copy"})
            file.write_text(text % "!out.is_null()")
            with self.assertRaisesRegex(ConfigError, "Review the sleep copy of xp_menu_replay"):
                frame.once("xp_menu_replay", {"again", "copy"}, direct)

    def test_page_aligned_menu_copy_leaf(self):
        functions, direct, blocks, words = image()
        capture = frame.CAPTURE + frame.SLEEP + "described>"
        direct["xp_menu_replay"] = {capture}
        direct[capture] = {frame.ADOPT}
        words[0x3c524000] = [0, 4, 4, 0x100, 0x104]
        functions["menu::call_once"] = dict(address="100", frame=0)
        functions["menu::leaf"] = dict(address="104", frame=0)
        page = "4229fc0a: 3c524537 lui a0,0x3c524\n4229fc0e: 00050513 mv a0,a0\n"
        read = lambda elf, address, count: words.get(address, [0] * count)[:count]
        with mock.patch.dict(frame.COPIES, LINES, clear=True), mock.patch.object(frame, "_elf_words", read):
            found = frame.Copies(functions, direct, blocks, b"", {})
            blocks["xp_menu_replay"] = page
            self.assertEqual(found.leaves("xp_menu_replay"), {"menu::leaf"})
            blocks["xp_menu_replay"] = page.replace("mv a0,a0", "mv a0,a1")
            self.assertFalse(found.leaves("xp_menu_replay"))
            blocks["xp_menu_replay"] = page
            words[0x3c524000][3] = 0
            self.assertFalse(found.leaves("xp_menu_replay"))

    def test_every_sleep_copy_has_a_line(self):
        only = {"MenuCopy": OWN}
        with mock.patch.object(frame, "KIT", "none"):
            found, tables = copies(only)
            self.assertEqual((found.owned("xp_menu_replay"), set(tables["screens"])), (["MenuCopy"], {"MenuCopy"}))
            # A pair of functions that is not the pair of its line.
            with self.assertRaisesRegex(ConfigError, r"Missing table of a sleep copy: \['MenuCopy'\]"):
                copies(only, record="xp_other")
            with self.assertRaisesRegex(ConfigError, "Unlinked sleep copy"):
                copies({"MenuCopy": ("xp_gone", *OWN[1:])})
            with self.assertRaisesRegex(ConfigError, "Capture without a line"):
                copies({"MenuCopy": (*KIT[:2], *OWN[2:])})
            with self.assertRaisesRegex(ConfigError, "Review the sleep copies"):
                copies({})
        # A line that no replay captures.
        with self.assertRaisesRegex(ConfigError, r"No replay captures \['ListCopy'\]"):
            copies()

    def test_every_operation_of_the_copy_has_a_slot(self):
        frames = {**FRAMES, **{n: 16 for n in (*frame.COPY.values(), KIT[0])}}
        self.assertEqual({slot.rpartition(".")[2]: name for slot, name in frame.slots(frames).items()
                          if slot.startswith("ListCopy.")}, frame.COPY)
        del frames["xp_list_copy_drop_pixels"]
        with self.assertRaisesRegex(ConfigError, "Unlinked function"):
            frame.slots(frames)
        with mock.patch.object(frame, "KIT", "none"), mock.patch.dict(frame.COPIES, {"MenuCopy": OWN}, clear=True):
            functions, direct, blocks, words = image()
            words[0x40][3] = 0  # The pixels of the rows below stay.
            with mock.patch.object(frame, "_elf_words", lambda elf, address, count: words.get(address, [0] * count)[:count]):
                with self.assertRaisesRegex(ConfigError, "Changed operations of the sleep copy: REPEAT"):
                    frame.Copies(functions, direct, blocks, b"", {}).check({"Menu": "xp_menu_replay"})

    def test_a_copy_records_below_its_own_line(self):
        direct = graph(**{OWN[0]: {frame.AGAIN}, frame.AGAIN: {frame.REPRODUCE}})
        with mock.patch.dict(frame.SCREENS, SCREEN, clear=True):
            with mock.patch.dict(frame.COPIES, {"MenuCopy": OWN}):
                frame.check_users(direct, {"Menu": "xp_menu_replay"})
            with self.assertRaisesRegex(ConfigError, "Another caller of the Rust list frame"):
                frame.check_users(direct, {"Menu": "xp_menu_replay"})

    def test_every_source_of_a_copy_has_a_line(self):
        frame.check_copies()
        table = "static COPY: sleep_copy::Screen = sleep_copy::Screen {{\n    record: {},\n    destroy: {},\n}};\n"
        capture = "sleep_copy::capture(app, &COPY, &receipt, {}, First::Now, out, value)"
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            file = root / "rust/crates/xp-ffi/src/app/menu.rs"
            file.parent.mkdir(parents=True)
            with mock.patch.dict(frame.COPIES, {"MenuCopy": OWN}, clear=True), mock.patch.dict(frame.SCREENS, clear=True):
                file.write_text(table.format(*OWN) + capture.format("ptr::null_mut()"))
                frame.check_copies(root)
                file.write_text(table.format("xp_other", OWN[1]))
                with self.assertRaisesRegex(ConfigError, "Add the sleep copy to list_frame.COPIES: .*menu.rs"):
                    frame.check_copies(root)
                file.write_text(capture.format("ptr::null_mut()"))
                with self.assertRaisesRegex(ConfigError, "Name the sleep_copy::Screen in the file"):
                    frame.check_copies(root)
                file.write_text("")
                with self.assertRaisesRegex(ConfigError, r"No sleep_copy::Screen for \['MenuCopy'\]"):
                    frame.check_copies(root)
                # Rows of a parent screen below the copy, or below the live list.
                for text in (capture.format("below"), "use super::layered::{self, Below, Style};"):
                    file.write_text(table.format(*OWN) + "fn xp_menu_leaf(" + text)
                    with self.subTest(text=text):
                        with self.assertRaisesRegex(ConfigError, r"list_frame.BELOW: .*menu.rs: \['MenuCopy'\]"):
                            frame.check_copies(root)
                        with mock.patch.object(frame, "BELOW", {"MenuCopy"}):
                            frame.check_copies(root)

    def test_a_new_stored_call_stops_the_audit(self):
        text = (frame.ROOT / frame.SLEEP_SOURCE).read_text().splitlines()
        line = lambda part: next(i for i, code in enumerate(text, 1) if part in code)
        place = lambda n: [("1", [""], [f"/src/{frame.SLEEP_SOURCE}:{n} (discriminator 2)"])]
        for part, role in frame.STORED[frame.SLEEP_SOURCE].items():
            found = frame.stored_calls({"caller": place(line(part))}, {"caller": ""})
            self.assertEqual({role for role, names in found.items() if names}, {role} - {None}, part)
        with self.assertRaisesRegex(ConfigError, "Review the stored call at .*sleep_copy.rs:1 in caller"):
            frame.stored_calls({"caller": place(1)}, {"caller": ""})
        self.assertFalse(any(frame.stored_calls({"o": place("?")}, {"o": "1:\t8282   \tjr\tt0"}).values()))

    def test_the_rows_below_a_copy(self):
        """Each copy ends in its own recorder. A copy above another list continues in that list."""
        with mock.patch.object(frame, "KIT", "none"):
            found, _ = copies({"MenuCopy": OWN})
        found.groups = [frame.KIT, "MenuCopy"]
        found.calls = {role: {"holder"} if role == "prepare" else set() for role in frame.ROWS}
        found.direct["xp_menu_replay"] = {CAPTURE, frame.ADOPT}
        behind = lambda slot, *_: {None: ((slot,), 100 if slot.startswith("MenuCopy") else 0)}
        size = len
        with mock.patch.dict(frame.COPIES, LINES, clear=True), mock.patch.dict(frame.SCREENS, SCREEN, clear=True):
            nested, tails = found.endings(behind, "Popup", "xp_popup", size)
            self.assertEqual(frame.Lazy(nested)["xp_list_copy_band"], {None: (("MenuCopy.DetachedRows.band",), 100)})
            self.assertEqual(tails, {})
            # A copy with First::Later records nothing at once.
            self.assertEqual(found.endings(behind, "Menu", "xp_menu_replay", size)[1], {})
            found.direct["xp_menu_replay"].add(frame.COPY["prepare"])
            _, tails = found.endings(behind, "Menu", "xp_menu_replay", size)
            self.assertEqual(tails, {("xp_menu_replay", "xp_list_copy_prepare"): (("MenuCopy.DetachedRows.prepare",), 100)})
            self.assertEqual(found.endings(behind, "MenuCopy", "xp_list_copy_prepare", size), ({}, {}))
            with mock.patch.object(frame, "BELOW", {"MenuCopy"}):
                _, tails = found.endings(behind, "MenuCopy", "xp_list_copy_prepare", size)
                self.assertEqual(tails, {("holder", "xp_list_copy_prepare"): (("ListCopy.DetachedRows.prepare",), 0)})


class HomeLimits(unittest.TestCase):
    """The two reasons why a popup over Home needs no sleep copy and no option painter."""

    FILES = ("rust/crates/xp-ffi/src/app/home/bands.rs", "rust/crates/xp-ffi/src/app/popup.rs",
             "src/components/themes/BaseTheme.cpp", "lib/GfxRenderer/PresentationSource.h", "src/main.cpp",
             "src/activities/boot_sleep/SleepRows.cpp", "rust/crates/xp-ffi/src/app/scene/overlay.rs",
             "rust/crates/xp-ffi/src/app/scene/shown.rs")

    def changed(self, name, old, new):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        for path in self.FILES:
            text = (frame.ROOT / path).read_text()
            if path.endswith(name):
                self.assertIn(old, text)
                text = text.replace(old, new)
            (Path(folder.name) / path).parent.mkdir(parents=True, exist_ok=True)
            (Path(folder.name) / path).write_text(text)
        return Path(folder.name)

    def test_a_popup_or_a_screenshot_makes_no_sleep_copy(self):
        copy = frame.APP + "home::bands::copy"
        direct = defaultdict(set, {copy: {CAPTURE}})
        self.assertEqual(frame.once("xp_home_replay", {copy, "replay"}, direct), {"replay"})
        changed = self.changed("bands.rs", "if repeat && !out.is_null() && copy(", "if !out.is_null() && copy(")
        with mock.patch.object(frame, "ROOT", changed), self.assertRaisesRegex(ConfigError, "Review the sleep copy of xp_home_replay"):
            frame.once("xp_home_replay", {copy, "replay"}, direct)

    def test_no_other_request_is_repeatable(self):
        frame.check_repeat()
        overlay = (frame.ROOT / "rust/crates/xp-ffi/src/app/scene/overlay.rs").read_text()
        frame.check_repeat(self.changed("overlay.rs", overlay, overlay))
        ask = "ptr::from_mut(&mut above).cast(),\n        ptr::null_mut(),\n        "
        again = "ptr::from_mut(&mut redraw).cast(),\n        ptr::null_mut(),\n        "
        for name, old, new, reason in (
            ("main.cpp", "captureDetachedRows(rows)", "captureDetachedRows(rows, true)", "captures of a shown source"),
            ("PresentationSource.h", "bool repeat = false", "bool repeat = true", "requests of PresentationSource"),
            ("PresentationSource.h", "context, nullptr, false)", "context, nullptr, true)", "requests of PresentationSource"),
            ("overlay.rs", ask + "false,", ask + "true,", "requests of the popup layer"),
            ("shown.rs", again + "false,", again + "true,", "request to send a screen again"),
            ("overlay.rs", "capture(&layer, false, false, false, true, true)", "capture(&layer, true, false, false, true, true)",
             "requests of the popup layer"),
        ):
            with self.subTest(old=old), self.assertRaisesRegex(ConfigError, reason):
                frame.check_repeat(self.changed(name, old, new))

    def test_every_submitter_of_options_is_excluded_from_home(self):
        option, submitters, roots = "options", ("files", "text"), {"Home": "home"}
        paths = {frame.popups.ABOVE: [("render", (name, option, "ask")) for name in submitters]}
        direct = {"files": {option}, "text": {option}, option: {frame.popups.ABOVE}}
        excluded = lambda path, mode, target: "own list"
        check = lambda **k: frame.check_plain(*({**dict(paths=paths, direct=direct, roots=roots, option=option,
                                                       submitters=submitters, excluded=excluded, root=frame.ROOT), **k}).values())
        check()
        for change, reason in (
            (dict(excluded=lambda path, mode, target: "own list" if "files" in path else None), "Options can reach Home"),
            (dict(direct={**direct, "later": {option}}), "submitters of options"),
            (dict(direct={**direct, "later": {frame.popups.ABOVE}}), "requests to a shown screen"),
            (dict(direct={**direct, "later": {frame.popups.SUBMIT}}), "callers of the popup entry"),
            (dict(paths={frame.popups.ABOVE: paths[frame.popups.ABOVE][:1]}), "Unmeasured submitter"),
            (dict(root=self.changed("popup.rs", "refresh: fast,", "refresh: other,")), "popups without options"),
            (dict(root=self.changed("popup.rs", "options: ptr::null(),", "options: other,")), "popups without options"),
            (dict(root=self.changed("BaseTheme.cpp", "bounds, 0, refreshPopup};", "bounds, 0, refreshPopup, other};")), "popups without options"),
        ):
            with self.assertRaisesRegex(ConfigError, reason):
                check(**change)


if __name__ == "__main__":
    unittest.main()
