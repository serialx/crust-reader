"""Physical successors for the resident X3 inventory. Every inserted hop is checked by linked.routes."""

import json
import list_frame
import popup_layer as popups
import re
import settings_section
import split_frames
import updates_rebind
from files_rebind import DELIVER, PAINT, SCREEN, additional_routes, rebind_files, rebind_leaf
from functools import cache
from library_rebind import rebind_library
from opds_browser_rebind import rebind_opds_browser
from opds_browser_routes import add_opds_browser_routes
from opds_rebind import rebind_opds
from plugin_catalog_rebind import rebind_plugin_catalog

from linked import OUTLINED_LINK, _elf_words, aliases, require

TEXT_VIEW = "xp_ffi::app::epub::children::text::view::"
TEXT_PAINT = "xp_ffi::app::text_paint::"
LEAVES = "xp_ffi::app::scene::list::leaves::"
MENU = ["xp_ffi::app::startup::replay::menu::" + n for n in ("present", "show")]


def sd_free_helper(label, blocks):
    """Check the Services.free load in the cache or its resident caller."""
    method, = [fn for tag, fn in (
        ("-ligatures-", "Resident>::free_ligatures"),
        ("-pool-0-", "Cache>::clear_overflow"),
        ("-pool-1-", "Cache>::clear_advances"),
        ("-pool-2-", "Resident>::free_mini"),
    ) if tag in label]
    helper = "<xp_core::sdfont::pool::" + method
    clear = blocks["xp_ffi::font_sd::clear"]
    assert f"<{helper}>" in clear
    # Services starts at sp+40. LLVM may outline its initializer.
    init = [clear] + [blocks[n] for n in OUTLINED_LINK.findall(clear)]
    assert re.search(r"addi\s+\w+,sp,40\b", clear)
    assert any(re.search(r"addi\s+(\w+),\1,-?\d+ # \w+ <xp_native_sd_free>\n"
                         r"(?:[^\n]*\n){0,6}[^\n]*sw\s+\1,60\(sp\)", body) for body in init)
    if method.startswith("Resident"):
        assert re.search(r"lw\s+a1,60\(sp\)\n(?:[^\n]*\n){0,3}[^\n]*<" + re.escape(helper) + ">", clear)
        load = r"mv\s+(\w+),a1\n"
    else:
        load = r"lw\s+(\w+),20\(\w+\)\n"
    assert re.search(load + r"[\s\S]*?\bjalr\s+\1\b", blocks[helper])
    return helper


def bind_reader_record(chain, i, functions):
    caller, record, decode = chain[i-1:i+2]
    calls = functions[caller]["calls"]
    if any(edge["name"] == record for edge in calls):
        return
    require(decode in functions and any(
        edge["name"] == decode and edge["target"]
        and int(edge["target"], 16) == int(functions[decode]["address"], 16)
        for edge in calls), f"Missing direct call from {caller} to {decode}")
    chain.pop(i)


POP_RESULT = "<xp_ui::app::Application<xp_ffi::app::Owner>>::pop::<xp_ffi::app::App>::{closure#0}"
CHILD_RESULT = "<xp_ffi::app::App>::deliver_child_result"


def result_path(functions):
    """Keep pop's closure on both paths. Check where it dispatches results."""
    path = [POP_RESULT, DELIVER] if DELIVER in functions else [POP_RESULT]
    # app/mod.rs: Services::deliver_result dispatches child results directly.
    # If inlined, that call must be in the same closure as the Session dispatch.
    for caller, target in zip(path, path[1:] + [CHILD_RESULT]):
        require(caller in functions and target in functions and any(
            edge["name"] == target and edge["target"]
            and int(edge["target"], 16) == int(functions[target]["address"], 16)
            for edge in functions[caller]["calls"]), f"Missing result dispatch from {caller} to {target}")
    return path


def typed_results(routes, functions, proof):
    """Rebind frozen native pops after other ports have identified their Rust consumers."""
    assert not any("::with_result::receive::" in n or "lambda(XpAppLaunch const*)" in n
                   or n in ("xp_keyboard_deliver", "xp_dialog_deliver") for n in functions)
    menu = routes["owned-menu-result-percent-allocation"]["segments"]
    result = menu.index(POP_RESULT)
    assert menu[result - 1].startswith("xp_ffi::app::receive_child_result::")
    assert menu[result + 1] == CHILD_RESULT and menu[result + 2].endswith("::menu_result")
    pop = POP_RESULT.removesuffix("::{closure#0}")
    changes = {}
    for label, row in routes.items():
        chain = row["segments"]
        if label.startswith("r2-native-result-"):
            # Keyboard text is moved to the Rust recipient. Follow the actual
            # projection and delivery, and the Files rename's checked path copy.
            assert "xp_keyboard_deliver" in chain
            if label == "r2-native-result-string-copy":
                copy = routes["r2-native-parent-handler-0-tlsf_malloc"]["segments"]
                replacement = copy[:copy.index("heap_caps_malloc") + 1]
            else:
                bookmark = routes["o5a-complete-keyboard-result-1871"]["segments"]
                last = {"r2-native-result-projection": "::deliver_bookmarks",
                        "r2-native-result-delivery": "::keyboard_returned"}[label]
                replacement = bookmark[:next(i for i, n in enumerate(bookmark) if n.endswith(last)) + 1]
            changes[label] = chain[:]
            chain[:] = replacement
            continue
        if not any("::with_result::receive::" in n for n in chain):
            continue
        i = chain.index(POP_RESULT)
        assert "XpAppResultView" in chain[i - 2] and "::with_result::receive::" in chain[i - 1]
        changes[label] = chain[:]
        if label.startswith("s1-section-"):
            # A Session returns SectionComplete directly from pop.
            chain[i - 2:i] = [pop]
        elif label.startswith("d1-transfer-"):
            # The clip selection uses receive_child_result and the same guarded
            # exit and drop as the other reader children. No native tail remains.
            if label in ("d1-transfer-child-exit", "d1-transfer-child-drop"):
                assert chain[-1].startswith("ActivityManager::begin(")
                chain.pop()
            else:
                assert label == "d1-transfer-nonselection-noop" and chain[-1] == POP_RESULT
            chain[i - 2:i] = [menu[result - 1]]
        else:
            assert chain[i + 1].endswith("::child_result") and chain[i + 2] == menu[result + 2]
            chain[i - 2:i + 2] = menu[result - 1:result + 2]
    assert len(changes) == 124, changes.keys()
    proof["retired native result paths"] = changes


def qualify(spec, functions, blocks, att, work, proof):
    delivery = result_path(functions)
    proof["result dispatch"] = delivery

    @cache
    def one(prefix, contains=""):
        name, = [n for n in functions if n.startswith(prefix) and contains in n and
                 ("::{lambda" in prefix or "::{lambda" in contains or "::{lambda" not in n)]
        return name

    @cache
    def bind(a, b, source, *, via=None, logical_target=None):
        if a.startswith("void freeink::ui::button<0u>(") and a not in blocks:
            att["edges"].append(dict(caller=a, callee=b, source=source, kind="typed callback"))
            return
        sites = re.findall(r"^.*\b(?:jalr|jr)\s+(?!ra\b)\w+$", blocks[a], re.M)
        assert sites, (a, b)
        edge = dict(caller=a, callee=b, source=source, kind="typed callback", mechanism=sites)
        if via and via != a:
            edge["via"] = via
        if logical_target and logical_target != b:
            edge["logical_target"] = logical_target
        att["edges"].append(edge)

    image = (work / "firmware.elf").read_bytes()
    symbols = (work / "symbols.txt").read_text().splitlines()

    @cache
    def mode_slot(caller, target, table, index, line):
        entry, = [s for s in symbols if s.endswith(" " + table)]
        slot = int(entry.split()[0], 16) + 4 * index
        assert _elf_words(image, slot, 1) == [int(functions[target]["address"], 16)]
        bind(caller, target, f"rust/crates/xp-ffi/src/app/network_modes.rs:{line}")
        proof.setdefault("network mode slots", {})[target] = hex(slot)

    def visited(caller, visitor):
        # The visitor is an argument of the replay call, not a table field.
        ref = f'# {functions[visitor]["address"]} <{visitor}>'
        require(ref in blocks[caller], f"Missing option visitor in {caller}")

    # Network mode entry and exit log directly through App.epub.log.
    # The frozen routes still name Activity's virtual lifecycle callbacks.
    for label, route in spec["routes"].items():
        if not label.startswith(("mode-enter-log-", "mode-exit-log-")):
            continue
        action = label.split("-")[1]
        caller = "xp_ffi::app::network_modes::" + action
        chain = route["segments"]
        i = chain.index(caller) + 1
        assert chain[i].startswith("ActivityManager::begin(")
        assert chain[i + 1] == "Activity::on" + action.title() + "()"
        log = one("rustEpubResources(", "::{lambda(unsigned char, XpAppText, XpAppText)#1}::_FUN")
        mode_slot(caller, log, "rustEpubResources(GfxRenderer&, MappedInputManager&)::leaves",
                  296 // 4, 209 if action == "enter" else 217)
        chain[i:i + 2] = [log]

    def vtable(owner, offset, target):
        line, = [s for s in symbols if s.endswith(" vtable for " + owner)]
        slot = int(line.split()[0], 16) + 8 + offset
        assert _elf_words(image, slot, 1) == [int(functions[target]["address"], 16)]

    # Each section allocates its stable session and its OptionPopup independently.
    # Keep the six historical route labels and both allocator continuations.
    section = "xp_ffi::app::settings::section::create"
    section_factory = "xp_ffi::app::settings::create_section"
    if section in functions:
        assert section_factory not in functions
        assert not any(n.startswith("SettingsActivity::SettingsActivity(") for n in functions)
        table = json.loads((work / "linked-epub-leaves.json").read_text())
        popup, = [slot for slot in table["leaves"] if slot["field"] == "popup_open"]
        offset = popup["index"] * 4
        # objdump may annotate the load with an unrelated symbol comment.
        site = re.search(rf"lw\s+(\w+),{offset}\(\w+\)[^\n]*\n[^\n]*jalr\s+\1\b", blocks[section])
        assert site, popup
        bind(section, popup["function"], "rust/crates/xp-ffi/src/app/settings/section.rs: popup_open")
        att["edges"] = [edge for edge in att["edges"] if edge["caller"] != section_factory]
        make = one("std::unique_ptr<OptionPopup,", "makeUniqueNoThrow<OptionPopup>()")
        assert "<" + make + ">" in blocks[popup["function"]]
        assert "<heap_caps_malloc>" in blocks[section]
        # Check the Session drop slot exported by create and the popup_close
        # call through the same typed resource table as popup_open.
        owner = "core::ptr::drop_glue::<xp_ffi::app::Owner>"
        drop = "core::ptr::drop_glue::<xp_ffi::app::settings::section::Editor>"
        close_popup, = [slot for slot in table["leaves"] if slot["field"] == "popup_close"]
        slots = [int(addr, 16) for addr in re.findall(r"addi\s+\w+,\w+,-?\d+ # (3c\w+) ", blocks[section])
                 if _elf_words(image, int(addr, 16), 1) == [int(functions[drop]["address"], 16)]]
        assert len(slots) == 1
        # LLVM may outline the Session vtable dispatch from Owner::drop.
        stable = "<xp_ffi::app::stable_owner::StableOwner<dyn xp_ffi::app::Session> as core::ops::drop::Drop>::drop"
        via = [stable] if f"<{stable}>" in blocks[owner] else []
        dispatch = stable if via else owner
        assert re.search(r"lw\s+(\w+),0\(\w+\)\n(?:[^\n]*\n){0,4}[^\n]*jalr\s+\1\b", blocks[dispatch])
        offset = close_popup["index"] * 4
        assert re.search(rf"lw\s+(\w+),{offset}\(\w+\)\n[^\n]*jalr\s+\1\b", blocks[drop])
        bind(dispatch, drop, "rust/crates/xp-ffi/src/app/settings/section.rs: Owner::session", via=owner)
        bind(drop, close_popup["function"], "rust/crates/xp-ffi/src/app/settings/section.rs: Editor::drop")
        att["edges"] = [e for e in att["edges"] if e["callee"] != "SettingsActivity::~SettingsActivity()"]
        proof["section teardown"] = dict(slot=close_popup, vtable=hex(slots[0]))
        rebound = {}
        for label, row in spec["routes"].items():
            path = row["segments"]
            if label.startswith("s1-section-destroy"):
                i = path.index(owner) + 1
                end = path.index("SettingsActivity::~SettingsActivity()") + 1
                path[i:end] = via + [drop, close_popup["function"]]
                rebound[label] = path[i:]
                continue
            if section_factory not in path:
                continue
            i = path.index(section_factory)
            assert path[i - 1] == "<xp_ffi::app::App>::create"
            assert "<" + section + ">" in blocks[path[i - 1]]
            if label.startswith("s1-section-wrapper"):
                # StableOwner uses the internal heap directly.
                end = path.index("heap_caps_malloc") if "allocation" in label else len(path)
                path[i:end] = [section]
            else:
                assert label.startswith("s1-section-constructor")
                end = path.index("operator new(unsigned int)") + 1 if "allocation" in label else len(path)
                path[i:end] = [section, popup["function"], make]
                if "allocation" in label:
                    path.insert(i + 3, "operator new(unsigned int, std::nothrow_t const&)")
            rebound[label] = path[i:]
        assert len(rebound) == 8
        proof["section allocations"] = dict(slot=popup, call=site[0], routes=rebound)

    # Reader and sync pass the same document writer to Archive::stream.
    document = "xp_ffi::app::epub::book_owner::package::document"
    old_write = f"<{document}::Context>::call::write"
    writer = one(f"{document}::write")
    for label, row in spec["routes"].items():
        chain = row["segments"]
        if old_write in chain:
            chain[chain.index(old_write)] = writer
            proof.setdefault("document writer", {})[label] = writer
    for edge in att["edges"]:
        for field in ("caller", "callee"):
            if edge[field] == old_write:
                edge[field] = writer
                edge["source"] = "rust/crates/xp-ffi/src/app/epub/book_owner/package/document.rs:404"

    # Reader and Home share the metadata loader. The version read still uses file_read.
    warm = spec["routes"]["warm-cache-physical-read"]["segments"]
    index = warm.index("<xp_ffi::app::epub::book_owner::BookCache>::load")
    warm[index] = "<xp_ffi::app::epub::book_owner::BookCache>::load_for"
    bind(warm[index], warm[index + 1], "rust/crates/xp-ffi/src/app/epub/book_owner/cache.rs:221")

    # Utility entry and painting now read the same App.theme_snapshot slot.
    sample = "<xp_ffi::app::abi::Resources>::sample_utility"
    snapshot = one("rustAppResources(", "::{lambda(XpAppTheme*, XpUiUtilityFacts*)")
    facts = one("sampleUtilityFacts(")
    table, = [line for line in symbols if line.endswith(" rustAppResources(GfxRenderer&, MappedInputManager&)::resources")]
    slot = int(table.split()[0], 16) + 68
    assert _elf_words(image, slot, 1) == [int(functions[snapshot]["address"], 16)]
    bind(sample, snapshot, "rust/crates/xp-ffi/src/app/resources.rs:306 and src/activities/RustAppResources.cpp:257")
    proof["utility snapshot"] = dict(slot=hex(slot), target=snapshot)
    child = "<xp_ffi::app::epub::children::owned::ChildTarget>"
    host = "<xp_ffi::app::dialog::NativeHost as xp_ui::utility::owner::Host>::layout"
    for label in ("owned-percent-layout", "owned-qr-layout", "owned-percent-entry-layout", "r3-layout"):
        steps = spec["routes"][label]["segments"]
        i = next(i for i, step in enumerate(steps) if step == "xp_dialog_layout" or "lambda(XpUiUtilityLayout*)" in step)
        assert steps[i] not in functions
        prefix = []
        if label == "owned-percent-entry-layout":
            prefix.append(child + "::enter")
        if label == "r3-layout" and host in functions:
            prefix.append(host)
        steps[i:] = [*prefix, sample, snapshot, facts, "UITheme::getMetrics() const"]

    # ActivityManager.cpp:304-314. The virtual task entry is an actual frame.
    trampoline = "ActivityManager::renderTaskTrampoline(void*)"
    loop = "ActivityManager::renderTaskLoop()"
    vtable("ActivityManager", 0, loop)
    bind("vPortTaskWrapper", trampoline, "src/activities/ActivityManager.cpp:304")
    bind(trampoline, loop, "src/activities/ActivityManager.cpp:314, vtable +0")

    callback = one("ListBandPresentation::recordList(", "::{lambda(void*, XpUiPlan*")
    record = callback.split("::{lambda")[0]
    owner = record if record in blocks else one("ListBandPresentation::freezeResources(")
    stamp = one("ListBandPresentation::stamp(")
    assert f"<{callback}>" in blocks[owner]
    bind("xp_ui_plan_scene", callback, "rust/crates/xp-ffi/src/ui_plan.rs:1557 and src/components/ListBandPresentation.cpp, recordList")
    # A screen puts its own preparation in place of the second entry and its freeze callback before the last.
    capture = ["xp_native_simple_band_prepare", None, one("ListBandPresentation::prepare("),
               one("ListBandPresentation::freezeResources("), *([record] if record in blocks else []), "xp_ui_plan_scene", callback, None, stamp]
    keys = keyboard_record(one, bind)
    session = "<xp_ffi::app::epub::EpubSession>::"
    engine = "<xp_ui::reader::render::Engine>::"
    direct = split_frames.GLYPHS
    glyph = "xp_ffi::font_registry::glyph"
    old_font = "xp_ffi::font::lookup"
    bind("xp_font_lookup", "xp_ffi::font_sd::miss", "rust/crates/xp-ffi/src/font.rs:179, font_sd.rs:469")
    folded = aliases(work, functions.values())
    decryptor = "freeink::content::(anonymous namespace)::ProtectedBookDecryptor::"
    close = "freeink::content::readerProtectionClose(void*)"
    # The list reopens its inline file through the first Library storage slot.
    library_open = one("XP_LIBRARY_STORAGE::{lambda(void*)", "_FUN(void*)")
    table, = [line for line in symbols if line.endswith(" XP_LIBRARY_STORAGE")]
    slot = int(table.split()[0], 16)
    assert _elf_words(image, slot, 1) == [int(functions[library_open]["address"], 16)]
    assert re.search(r"lw\s+(\w+),.* <XP_LIBRARY_STORAGE>\n(?:[^\n]*\n){0,4}[^\n]*jalr\s+\1\b",
                     blocks["xp_ffi::app::library_list::xp_library_list_open"])
    bind("xp_ffi::app::library_list::xp_library_list_open", library_open, "src/activities/library/LibraryPhysical.cpp: XP_LIBRARY_STORAGE.open")
    proof["library open"] = dict(slot=hex(slot), target=library_open)
    delete_clippings = one("<xp_ffi::app::clippings::Store<", ">::delete_for_path")
    for label, route in spec["routes"].items():
        chain = route["segments"]
        if label == "r3-input-pop-request" and chain[-2] not in functions:
            # LLVM merges the reset-and-pop body with the editor's identical
            # method. linked.routes charges the largest dialog completion hop.
            assert chain[-2] == "<xp_ffi::app::dialog::NativeHost as xp_ui::utility::owner::Host>::finish"
            chain[-2] = one("<xp_ffi::app::ko_settings::Editor>::back")
        if label.startswith("r2-native-parent-handler-4"):
            # G5 now delivers the keyboard bytes to the Rust editor. Follow the
            # same singleton initialization and the remaining file error log.
            i = chain.index("xp_ffi::app::keyboard::deliver") + 1
            assert chain[i].endswith("::deliver_native") and "KOReaderSettingsActivity::" in chain[i+3]
            editor = "<xp_ffi::app::ko_settings::Editor>::returned"
            chain[i:i+4] = [editor]
            if label.endswith("-tlsf_malloc"):
                caller, target, index = editor, one("KOReaderStorage::assign("), 1
                chain.insert(i+1, target)
            elif "__ssprint_r" in label:
                assert chain[i+1].startswith("KOReaderCredentialStore::setCustomHeader(")
                caller = "xp_ffi::settings::sync::editor::save"
                target, index = one("XP_KO_STORAGE::{lambda(void*, bool)", "::_FUN("), 3
                chain[i+1:i+2] = [caller, target]
            else:
                caller = None
            if caller:
                table, = [line for line in symbols if line.endswith(" XP_KO_STORAGE")]
                slot = int(table.split()[0], 16) + 4 * index
                assert _elf_words(image, slot, 1) == [int(functions[target]["address"], 16)]
                bind(caller, target, "lib/KOReaderSync/KOReaderStorage.cpp, XP_KO_STORAGE")
                proof.setdefault("sync editor slots", {})[caller] = (hex(slot), target)
        if label.startswith(("sync-enter-", "sync-wifi-return-")):
            # The picker now passes cancellation straight to its Rust parent.
            sync = "<xp_ffi::app::epub::manual_sync::ManualSync>::"
            start = chain.index("KOReaderSyncActivity::performSync()")
            end = chain.index(sync + "extensions")
            assert chain[start + 1] == "xp_ui_koreader_sync"
            if label.startswith("sync-wifi-return-"):
                i = next(j for j, n in enumerate(chain) if n.startswith("xp_ffi::app::receive_child_result::"))
                pop = chain[i+1].removesuffix("::{closure#0}")
                assert pop != chain[i+1]
                assert chain[i+1] == delivery[0]
                first = i
                prefix = [pop, *delivery]
            else:
                first = chain.index("KOReaderSyncActivity::onEnter()") - 1
                assert chain[first-1].endswith("::enter")
                prefix = [sync + "enter"]
            service = "xp_ffi::app::epub::manual_sync::service"
            assert f"<{service}>" in blocks[sync + "run"]
            bind("xp_ui_koreader_sync", service, "rust/crates/xp-ffi/src/app/epub/manual_sync.rs, ManualSync::services")
            chain[first:end] = [*prefix, sync + "event", sync + "run", "xp_ui_koreader_sync", service]
        white = "xp_ffi::app::epub::option_popup::white::present"
        oriented = "xp_ffi::app::epub::option_popup::white::oriented"
        over = "<xp_ffi::app::epub::EpubSession>::present_list_popup"
        clip = "ClipSelectionActivity::render(RenderLock&&)"
        if clip in chain:
            i = chain.index(clip)
            assert chain[i-2] == "xp_app_render" and "XpAppRenderToken" in chain[i-1]
            render = "xp_ffi::app::epub::children::selection_render::render"
            chain[i-1:i+1] = [render]
            popup = "xp_ffi::app::epub::option_popup::selection::present"
            if chain[i] == popup:
                # The publication captures the page and records the dialog over it. The
                # native copy keeps the label suffix that white.rs replaces below.
                chain[i+1:i+1] = ["xp_ffi::app::epub::children::lookup_bands::publication::rows",
                                  "<xp_ffi::app::epub::option_popup::page::Dialog>::prepare", oriented]
            elif chain[i] == "xp_ui_selection_view":
                chain[i] = "xp_ui::dictionary::ffi::selection_view"
            elif chain[i] == "ClipSelectionActivity::sampleLayout() const":
                assert chain[i+1].startswith("GfxRenderer::getTextWidth(")
                end = chain.index("xp_native_width", i)+1 if "xp_native_width" in chain[i:] else len(chain)
                # LLVM may inline the label iterator into render. Keep the closure frame
                # when present and require a direct width call when it disappears.
                closure = "<xp_ffi::app::epub::children::selection_render::Frame>::build::{closure#0}"
                width = "<xp_ffi::app::abi::Resources>::text_width"
                if closure not in functions:
                    require(any(edge["name"] == width and edge["target"]
                                and int(edge["target"], 16) == int(functions[width]["address"], 16)
                                for edge in functions[render]["calls"]), "Missing selection label width call")
                chain[i:end] = [*([closure] if closure in functions else []), width, "xp_native_width"]
            elif chain[-1] == "xp_ui_selection_paint":
                # Rust rejects inline after forgetting the failed resident presentation.
                forget = one("XP_CLIP_SELECTION::{lambda(void const*)")
                table, = [line for line in symbols if line.endswith(" XP_CLIP_SELECTION")]
                slot = int(table.split()[0], 16)
                assert _elf_words(image, slot, 1) == [int(functions[forget]["address"], 16)]
                bind(render, forget, "selection_render.rs, XP_CLIP_SELECTION.forget(frame.storage())")
                chain[i:] = [forget]
        if painter := next((n for n in (oriented, white, over) if n in chain), None):
            i = chain.index(painter)
            if painter != over:
                compose = "xp_ffi::app::epub::option_popup::compose"
                path = ["<xp_ffi::app::epub::option_popup::white::Frame>::new", compose]
                if "xp_native_draw_pixels" in chain:
                    plan = "xp_ffi::textm::xp_ui_plan_text::{closure#0}"
                    walk = one("xp_core::textm::draw::walk_glyphs::", plan)
                    bind(walk, "xp_font_glyph_miss", "rust/crates/xp-ffi/src/text_run.rs:210, plan miss")
                    path += ["xp_ffi::app::text_paint::paint", "xp_ffi::app::text_paint::draw",
                             "<xp_ffi::text_run::Run>::paint_styled", "xp_ui_plan_text",
                             one("xp_core::textm::native::with_shaping::", plan),
                             one("xp_core::textm::draw::walk::", plan), walk]
                    chain[i+1:chain.index("xp_font_glyph_miss")] = path
                elif painter == oriented:
                    require(chain[-1].startswith("GfxRenderer::drawText("), "Changed selection dialog label")
                    chain[i+1:] = [*path, "xp_ffi::app::text_paint::paint", "xp_ffi::app::text_paint::draw",
                                   "<xp_ffi::text_run::Run>::paint_styled", "xp_ui_plan_text"]
                else:
                    start = one("ReaderOptionAccess::start(")
                    begin = popups.DIALOG_SOURCE + "begin"
                    bind(begin, start, "src/activities/reader/RustEpubResources.cpp, XP_EPUB_OPTIONS.begin")
                    chain[i+1:i+2] = [*path, begin, start, popups.theme(start, blocks)]
            else:
                # The reader's lists store the Rust record. The list is recorded again and draws
                # the popup while its rows are live (scene/list/layered.rs: Visitor::popup).
                replay = "xp_reader_list_replay"
                listed = "xp_ffi::app::epub::children::displayed::"
                question = [popups.ABOVE, popups.ASK, replay, listed + "list_rows", f"<{listed}Delivery>::deliver",
                            f"<{listed}Delivery>::visit", list_frame.REPLAY, list_frame.LEND, popups.POPUP_VISIT,
                            list_frame.POPUP]
                visited(popups.ASK, popups.POPUP_VISIT)
                bind(popups.ASK, replay, "rust/crates/xp-ffi/src/app/epub/children/displayed.rs, Live::retain")
                bind(list_frame.LEND, popups.POPUP_VISIT, "rust/crates/xp-ffi/src/app/scene/overlay.rs, ask")
                bind(popups.POPUP_VISIT, list_frame.POPUP, "rust/crates/xp-ffi/src/app/scene/list/layered.rs, Visitor")
                bind(popups.RECORD_POPUP, list_frame.ITEM, "rust/crates/xp-ffi/src/app/scene/list/layered.rs, Device::record")
                proof["popup question"] = question
                chain[i+1:chain.index(popups.DIALOG)] = [
                    "xp_ffi::app::epub::option_popup::rows::submit", *question,
                    list_frame.UPDATE + "raise", list_frame.UPDATE + "capture", list_frame.RECORD,
                    popups.RECORD_POPUP, list_frame.ITEM]
                label = "xp_ffi::app::text_paint::paint"
                if label in chain:
                    # The labels go into the plan of the popup, like those of a reader page.
                    plan = "xp_ffi::textm::xp_ui_plan_text::{closure#0}"
                    walk = one("xp_core::textm::draw::walk_glyphs::", plan)
                    bind(walk, "xp_font_glyph_miss", "rust/crates/xp-ffi/src/text_run.rs:210, plan miss")
                    chain[chain.index(label):chain.index("xp_font_glyph_miss")] = [
                        label, "xp_ffi::app::text_paint::draw", "<xp_ffi::text_run::Run>::paint_styled", "xp_ui_plan_text",
                        one("xp_core::textm::native::with_shaping::", plan), one("xp_core::textm::draw::walk::", plan), walk]
                bind(popups.DIALOG_SOURCE + "begin", one("ReaderOptionAccess::start("),
                     "src/activities/reader/RustEpubResources.cpp, XP_EPUB_OPTIONS.begin")
        # Charge the OPF parser unless load calls run directly after inlining.
        load = "xp_ffi::app::epub::book_owner::load::operation"
        document = "xp_ffi::app::epub::book_owner::package::document"
        if load in chain:
            i = chain.index(load) + 1
            if chain[i:i+1] == [f"<{document}::Context>::run"]:
                run = chain[i]
                if not any(edge["name"] == run and edge["target"] and
                           int(edge["target"], 16) == int(functions[run]["address"], 16)
                           for edge in functions[load]["calls"]):
                    chain.insert(i, document + "::parse")
        # The mode table lost its paint and result slots. Follow the remaining callbacks
        # and charge the shared header, footer, mask and App text paths.
        for i, name in enumerate(chain):
            if not name.startswith("XP_NETWORK_MODES_PHYSICAL::"):
                continue
            if "XpUiCommand" not in name:
                ordinal = int(re.search(r"#(\d+)", name)[1])
                if ordinal > 3:
                    chain[i] = name.replace(f"#{ordinal}", f"#{ordinal - 1}")
                    mode_slot(chain[i-1], chain[i], "XP_NETWORK_MODES_PHYSICAL", ordinal - 2,
                              {4: 382, 5: 385}[ordinal])
            else:
                assert name not in functions and chain[i+1].startswith("NetworkModeSelectionActivity::paint(")
                target = chain[i+2]
                if "::drawHeader(" in target:
                    # The Rust list records the title with Back before its replay. Charge
                    # the same theme token suffix through the linked prepared header.
                    mode = chain.index("<xp_ffi::app::network_modes::NativeHost as xp_ui::network::modes_owner::Host>::paint")
                    chain[mode+1:chain.index("refreshSharedUiThemeTokens(freeink::ui::GfxRendererTarget const&)")] = [
                        *MENU, *rust_leaf("Menu", "header", one, bind)]
                elif "::drawButtonHints(" in target:
                    # rebind_hints follows the direct Rust call, including text and glyph tails.
                    chain[i:i+2] = ["<xp_ffi::app::abi::Resources>::draw_footer"]
                elif "::bitmap(" in target:
                    tail = ["xp_ffi::app::icons::current", "xp_ffi::app::icons::mask"]
                    if label == "mode-bitmap-1":
                        tail.append("<xp_core::glyph::Surface>::pixel")
                    else:
                        assert label == "mode-bitmap-0"
                        tail += ["xp_ui_plan_image", "<xp_ffi::ui_plan::Plan>::image",
                                 "<xp_ffi::ui_plan::Plan>::header", "<xp_ffi::ui_plan::Plan>::clip_index"]
                    chain[i:] = tail
                else:
                    assert target.startswith("GfxRenderer::drawUiText(")
            break
        if "xp_clippings_p17_p18_delete_for_path" in chain:
            chain.insert(chain.index("xp_clippings_p17_p18_delete_for_path")+1, delete_clippings)
        icon, rows = "listIconFor(UIIcon, int)", "NetworkModeSelectionActivity::visibleRows() const"
        if chain[-2:] == [rows, icon] and f"<{icon}>" not in blocks[rows]:
            chain.pop()  # The compiler inlined it into its last caller.
        # The App painter uses the same glyph walk and width engine as the native origin.
        for i, name in enumerate(chain):
            if name.startswith("GfxRenderer::uiPaint()") and "xp_ffi::app::scene::paint" in chain[:i]:
                assert chain[i+1].startswith("GfxRenderer::drawUiText(")
                chain[i] = "xp_ffi::app::scene::text"
                bind(chain[i-1], chain[i], "rust/crates/xp-ffi/src/app/scene.rs:render, XpUiPaint.text")
                i += 1
            elif ("lambda(XpUiCommand const*, XpUiRect, XpAppText)" in name
                  or name.startswith("XP_NETWORK_MODES_PHYSICAL::{lambda(void*, XpUiCommand")):
                assert name not in functions
            else:
                continue
            paint = "xp_ffi::app::text_paint::paint"
            draw_label = "xp_ffi::app::text_paint::draw"
            if i + 1 == len(chain):
                chain[i] = paint
            elif "xp_native_draw_pixels" in chain[i:]:
                chain[i:chain.index("xp_native_draw_pixels", i)+1] = [paint, draw_label, "<xp_ffi::text_run::Run>::paint_styled"]
            elif "GfxRenderer::getLineHeight(int) const" in chain[i:]:
                log = next(j for j in range(i, len(chain)) if chain[j].startswith("logPrintf("))
                chain[i:log] = [paint, draw_label, "xp_ffi::app::text_paint::metrics", "<xp_ffi::text_run::Run>::height",
                                "xp_ffi::font_registry::report", "xp_native_font_diagnostic"]
            else:
                fit = "<xp_ffi::app::text_fit::Fit>::"
                chain[i:chain.index("xp_native_width", i)+1] = [paint, draw_label, fit + "wrap", fit + "truncate",
                        fit + "measure", "<xp_ffi::text_run::Run>::width_styled"]
            break
        styled = "<xp_ffi::text_run::Run>::draw_styled"
        if styled in chain:
            chain.insert(chain.index(styled)+1, "<xp_ffi::text_run::Run>::paint_styled")
        # Both App and network mode rows now reach width through Rust wrapping.
        for i, name in enumerate(chain):
            prefix = []
            if name.startswith("NetworkModeSelectionActivity::resources()"):
                assert chain[i-1].endswith("settings_ffi::Services as xp_ui::settings::view::Resources>::height")
                i -= 1
                end = i + 6
                height = "<xp_ffi::app::network_modes::Labels as xp_ui::settings::view::Resources>::height"
                bind(chain[i-1], height, "rust/crates/xp-ffi/src/app/network_modes.rs:98")
                prefix.append(height)
            elif "XpAppTextLayout" in name:
                end = i + 4
                if chain[i-1].endswith("reader_chrome::list::Resources>::height"):
                    prefix.append("xp_ffi::app::epub::children::list::height")
            else:
                continue
            assert name not in functions and chain[end] == "xp_native_width"
            fit = "<xp_ffi::app::text_fit::Fit>::"
            chain[i:end] = [*prefix, "<xp_ffi::app::abi::Resources>::wrapped_height",
                            fit + "next_line", fit + "fits", fit + "measure",
                            "<xp_ffi::app::abi::Resources>::text_width"]
            break
        if chain[:2] == ["vPortTaskWrapper", loop]:
            chain.insert(1, trampoline)
        if label.startswith("rust-keyboard-sdk-key-") and "xp_ffi::app::scene::paint" in chain:
            i = chain.index("xp_ffi::app::scene::paint")
            chain[i:i+5] = keys
            # The row callback now paints each key directly. The same App painter
            # handles the fast width probe, single-line truncation and glyph miss.
            assert "xp_keyboard_draw_key" not in functions
            i = chain.index("xp_keyboard_draw_key")
            key = "xp_ffi::app::keyboard::paint::key"
            paint = [key, "xp_ffi::app::text_paint::paint", "xp_ffi::app::text_paint::draw"]
            if "xp_native_draw_pixels" in chain:
                chain[i:chain.index("xp_native_draw_pixels")+1] = [*paint, "<xp_ffi::text_run::Run>::paint_styled"]
            elif "-truncate-" in label:
                fit = "<xp_ffi::app::text_fit::Fit>::"
                chain[i:chain.index("xp_native_width")+1] = [*paint, fit + "wrap", fit + "truncate",
                    fit + "truncate::{closure#1}", fit + "measure", "<xp_ffi::text_run::Run>::width_styled"]
            else:
                chain[i:chain.index("xp_native_width")+1] = [*paint, "<xp_ffi::text_run::Run>::width_styled"]
            if old_font in chain:
                i = chain.index(old_font)
                chain[i:i+3] = [glyph + "_slot", "xp_ffi::font_sd::metrics::glyph"]
        if "xp_keyboard_chrome" in chain:
            # The fallback painter and the recorder share one body for the keys and the footer.
            i = chain.index("xp_keyboard_chrome")
            require(chain[i-1].startswith("<" + KEYBOARD + "NativeHost as ") and "::paint::paint::<" in chain[i-1],
                    f"Changed keyboard footer: {chain[i-1]}")
            chain.insert(i, keys[-1])
        # textm.rs:661-668,735. The miss callback is inside walk_glyphs.
        draw = "xp_ffi::textm::draw_pixels::{closure#0}"
        if draw in chain:
            i = chain.index(draw)
            walk = one("xp_core::textm::draw::walk_glyphs::", draw)
            bind(walk, chain[i+1], "rust/crates/xp-ffi/src/textm.rs:661-668,735")
            chain[i] = walk
        for i in reversed(range(len(chain))):
            n = chain[i]
            # The virtual destructor still exists for native callers. The reader
            # closes its concrete handle directly and shares the stream body.
            if close in functions and n.startswith(decryptor):
                if n == decryptor + "~ProtectedBookDecryptor()":
                    assert label == "session-protection-close-physical"
                    chain[i] = close
                else:
                    assert n.startswith(decryptor + "readPrepared(")
                    chain[i] = n.replace("ProtectedBookDecryptor", "ProtectedContent")
                continue
            if n in functions:
                continue
            if n == "Activity::onEnter()" and n in folded:
                # Activity.cpp:10 and platformio.ini:343-344. LOG_DBG is
                # compiled out. The folded entry must be just a return.
                target = folded[n]
                assert re.search(r"\bret$", blocks[target].strip()) and not functions[target]["calls"]
                assert any(line.startswith(functions[target]["address"] + " 00000002 ") and line.endswith(n)
                           for line in symbols)
                if target == "Activity::onExit()":
                    n = target
                bind(chain[i-1], n, "src/activities/Activity.cpp:10, release empty entry")
                proof.setdefault("release empty entry", {})[label] = blocks[target]
                chain[i:] = [n]
            elif n.startswith("logImageDiagnostic("):
                assert chain[i-1] == "xp_native_page_image_codec_log" and chain[i+1].startswith("logPrintf(")
                chain.pop(i)
            elif n == old_font:
                chain[i] = "xp_font_lookup"
            elif n.startswith(("freeink::SecureHttpClient::sendRequestOnce(", "freeink::SecureHttpClient::writeRequest(",
                               "SettingsActivity::SettingsActivity(")):
                chain[i] = one(n.split("(")[0] + "(")
            elif n.endswith("::connectionMatches() const") or n in ("SDCardManager::ready() const",
                    "xp_ffi::app::bookmarks::persistence::path", engine + "allocate",
                    "std::function<void (int)>::operator()(int) const", "xp_core::font::cache::decompress"):
                chain.pop(i)
            elif n.endswith("ReaderSection>::create") and chain[i+1].endswith("ReaderSection>::start"):
                chain.pop(i)
            elif n.endswith(("ReaderSection>::open", "ReaderSection>::create", "ReaderSection>::load_cache")):
                opened = session + "book_open_section"
                if opened in functions and not n.endswith("ReaderSection>::create"):
                    chain[i:i+1] = [session + "book_initial_section", opened]
                else:
                    chain[i] = session + "book_initial_section"
            elif n.endswith("SdFontCacheCompat>::clear"):
                chain[i] = "xp_ffi::font_sd::clear"
            elif n.endswith(">>::move_book"):
                chain[i] += "_with_state"
            elif n.endswith(">>::move_book::{closure#0}"):
                chain.pop(i)
            elif n.endswith("Engine>::advance::{closure#0}"):
                chain[i:i+1] = ["xp_core::textm::native::with_shaping::<i32, " + n + ">",
                                "<xp_core::textm::native::Engine>::visual_advance",
                                one("xp_core::textm::advance_pair::<xp_core::textm::native::Face, xp_core::textm::native::Codepoints")]
            elif n.endswith("::Canvas>::text::{closure#0}::{closure#0}"):
                chain[i-1:i+1] = [direct, direct + "::{closure#3}"]
            elif n == "xp_ui_scene_gate_reject":
                chain[i] += "_until_input"
            elif n == engine + "fits":
                band = one("<xp_ffi::app::epub::render_resources::renderer::bands::BandTurn<", ">::query")
                bind(chain[i-1], band, "rust/crates/xp-ui/src/reader/render.rs:278-279")
                chain[i] = band
        # gh_release removes LOG_DBG (platformio.ini:344). Require its empty
        # Activity::onEnter and prove that these exact log sites are gone.
        if "Activity::onEnter()" in folded:
            for i, n in enumerate(chain[:-1]):
                if n == "xp_native_page_image_codec_log" and chain[i+1].startswith("GifCommon::Source::diagnostic("):
                    # ImageBlock.cpp:170-198 handles probe errors itself.
                    assert chain[i+2].startswith("logPrintf(")
                    chain.pop(i+1)
                    break
                if chain[i+1].startswith("logPrintf(") and n.startswith((
                    "UpdateUiActivity::rustResources()",  # UpdateUiActivity.cpp:512
                    "Activity::onExit()",  # Activity.cpp:12
                    "XP_NETWORK_MODES_PHYSICAL::{lambda(long, unsigned short)",  # NetworkModeSelectionActivity.cpp:94
                )):
                    assert f"<{chain[i+1]}>" not in blocks[n if n in blocks else chain[i-1]]
                    proof.setdefault("release LOG_DBG removed", {})[label] = chain[i:]
                    del chain[i+1:]
                    break
        # section_owner/book.rs:54-65 calls chapter_toc (queries.rs:99),
        # which accesses BookCache directly when the wrapper is inlined.
        toc = "xp_ffi::app::epub::section_owner::book::toc"
        if toc in chain and "xp_ffi::app::epub::book_owner::queries::toc" in chain:
            i = chain.index(toc) + 1
            if chain[i] == "xp_ffi::app::epub::book_owner::queries::toc":
                chain[i] = "<xp_ffi::app::epub::book_owner::BookCache>::toc"
        for i, n in enumerate(chain[:-1]):
            if n.startswith("rustEpubResources(") and ">::assign(char const*, unsigned int)" in chain[i+1]:
                # The native string assignment now calls _M_replace directly.
                chain[i+1], = {c["name"] for c in functions[n]["calls"] if ">::_M_replace(" in c["name"] or ">::assign(char const*, unsigned int)" in c["name"]}
            if "_M_construct<char const*>" in n and chain[i+1].startswith("std::char_traits<char>::copy("):
                chain[i+1] = one("std::__cxx11::basic_string<char,", ">::_S_copy(char*, char const*, unsigned int)")
            if n == "xp_ffi::app::clippings::append" and chain[i+1].startswith("rustEpubResources("):
                # clippings/mod.rs:52 builds a path in memory. Only persist
                # writes records here (transaction.rs:152-180, codec.rs:41).
                if chain[i-1].endswith("16>>::persist"):
                    writer = one("xp_ffi::app::clippings::codec::write_string::")
                    write = "xp_ffi::app::clippings::codec::write::<xp_ffi::app::clippings_native::Handle>"
                    steps = [writer]
                    if write in functions:
                        steps += [write, one("<xp_ffi::app::clippings_native::Handle as ", "File>::write")]
                    att["edges"].append(dict(caller=steps[-1], callee=chain[i+1], kind="typed callback",
                                             source="rust/crates/xp-ffi/src/app/clippings/native.rs:51"))
                    chain[i:i+1] = steps
                else:
                    # sync.rs:122-164 and paths.rs:77-89,424. Keep the old
                    # file-write bound as independent padding after path assembly.
                    proof.setdefault("extra write allowance", {})[label] = chain[i+1:]
                    route["allowance"] = chain[i+1:]
                    del chain[i+1:]
                break
        # SdFat read-only lookup uses cmpName. createLFN is for writes.
        create = "FatFile::createLFN(unsigned short, FatLfn_t*, unsigned char)"
        if create in chain and "xp_native_sd_file_open" in chain:
            chain[chain.index(create)] = create.replace("createLFN", "cmpName")
        # The SDK reads in blocks (SDCardManager.cpp:406), and HalStorage.cpp:184
        # now uses printf for errors. No single-byte concat/read wrappers remain.
        if "SDCardManager::readFile(char const*)" in chain:
            i = chain.index("SDCardManager::readFile(char const*)") + 1
            if chain[i] in ("String::concat(char)", "FsBaseFile::read()"):
                chain.pop(i)
            elif chain[i] == "FsBaseFile::available() const":
                chain[i] = "FsBaseFile::read(void*, unsigned int)"
            elif chain[i].startswith("SDCardManager::openFileForRead("):
                chain[i] = one("SDCardManager::openFileForReadWithBackup(")
        if "HalStorage::rename(char const*, char const*)" in chain:
            i = chain.index("HalStorage::rename(char const*, char const*)") + 1
            if chain[i].startswith("FsVolume::rename("):
                chain.pop(i)
        for i, n in enumerate(chain[:-1]):
            if n.startswith("HalStorage::writeFileAtomic(") and chain[i+1] == "Print::println(char const*)":
                chain[i+1:] = [one("Print::printf(")]
            if n == "InputManager::getState()" and chain[i+1] == "__analogReadMilliVolts":
                # FreeInk InputManager.cpp:216 now samples an uncalibrated ADC.
                chain[i+1:] = ["__analogRead"]
            if n == "GfxRenderer::storeBwBuffer()" and chain[i+1].startswith("logPrintf("):
                # GfxRenderer.cpp:2402. Resident store is a constant success.
                assert not functions[n]["calls"]
                del chain[i+1:]
            if n.startswith("OptionPopup::handleInput(") and chain[i+1].startswith("std::_Function_handler<void (int)"):
                confirm = "OptionPopup::confirmSelection()"
                bind(confirm, chain[i+1], "src/components/OptionPopup.h:376, selected option callback")
                chain.insert(i+1, confirm)
            if n.endswith(">>::move_book_with_state") and chain[i+1].startswith("CLIPPING_PHYSICAL::"):
                bind(n, chain[i+1], "rust/crates/xp-ffi/src/app/clippings_native.rs, CLIPPING_PHYSICAL")
        if label.startswith("rust-keyboard-sdk-key-") and "xp_native_sd_diagnostic" in chain:
            # File metrics return None silently. The diagnostic belongs to the
            # general cache miss, before the file-metrics-only substitution.
            i = chain.index(glyph)
            j = chain.index("xp_native_sd_diagnostic")
            chain[i+1:j] = ["xp_font_lookup", "xp_ffi::font_sd::miss", "xp_ffi::font_sd::diagnostic"]
        if label.startswith("r4-cold-"):
            extract = "<xp_ffi::page_render::images::Physical as xp_core::assets::image::Services>::extract"
            decode = extract.removesuffix("extract") + "decode"
            if extract in chain or decode in chain:
                target = extract if extract in chain else decode
                if label.startswith("r4-cold-reader-"):
                    i = chain.index(session + "render") + 1
                    placement = "<xp_ffi::page_render::images::resident::Placement>::decode"
                    via = ["xp_ffi::app::epub::render_resources::renderer::bands::render_image::<xp_ffi::app::epub::abi::XpEpubLeaves, xp_ffi::app::epub::render::RenderContext>",
                           placement + "_missing", placement]
                    if session + "book_contents" in chain:
                        via.insert(0, session + "book_contents")
                    chain[i:chain.index(target)] = via
                elif "<xp_ffi::app::App>::definition_render" in chain:
                    i = chain.index("<xp_ffi::app::App>::definition_render") + 1
                    present = "xp_ffi::app::epub::children::lookup_bands::definition_bands::present"
                    via = ["<xp_ffi::app::epub::children::definition_owned::DefinitionSession>::render_bands",
                           present, present + "_page", "<xp_ffi::app::epub::children::lookup_bands::Frame>::prepare_page"]
                    if target == decode:
                        target = "xp_ffi::page_render::images::decode::render_into"
                        via.extend(["<xp_ffi::page_render::images::resident::ResidentImage>::load_for_page",
                                    "xp_ffi::page_render::images::resident::recovery::decode"])
                    else:
                        via.extend(["<xp_ffi::page_render::gray::OwnedGlyphs>::prepare",
                                    "xp_ffi::page_render::gray::prepare", "xp_ffi::page_render::direct::record",
                                    "xp_ffi::page_render::render::<xp_ffi::page_render::direct::Direct>"])
                    chain[i:chain.index(target)] = via
        # Physical leaves and inlined successors in the resident builds.
        for i in reversed(range(1, len(chain))):
            n, a = chain[i], chain[i-1]
            if n.endswith("::footnote::Number>::draw"):
                # footnote.rs:261-297 now builds a highlight with empty resources.
                j = next(j for j,t in enumerate(chain) if t.endswith("Footnote>::highlight::<true>"))
                proof.setdefault("retired footnote number", {})[label] = chain[j+1:]
                chain[j+1:] = ["xp_ui::reader_chrome::footnote_view"]
                break
            elif n.endswith("::Loaded>>::truncate") and n not in functions:
                chain.pop(i)
            elif a.endswith((">::book_initial_section", ">::book_open_section")) and n.startswith("rustEpubResources("):
                bind(a, n, "rust/crates/xp-ffi/src/app/epub/section_owner/owner.rs, inlined load_cache file_read")
            elif "Uc8279X3>::finish_bw" in a and n.startswith("freeink::(anonymous namespace)::busTable"):
                bind(a, n, "rust/crates/xp-display/src/ultrachip/x3.rs:289, wait for busy")
            elif n in ("OUTLINED_FUNCTION_1", "OUTLINED_FUNCTION_9") and a.endswith(("ListState>::update", "hits::Layout>::hit")) and label not in ("o5a-rebased-liststate-epilogue", "o5a-complete-child-input-1574-prologue"):
                # Companion to the independently verified prologue or epilogue.
                other = "o5a-rebased-liststate-epilogue" if a.endswith("ListState>::update") else "o5a-complete-child-input-1574-prologue"
                known = spec["routes"][other]["segments"][-1]
                chain[i], = {c["name"] for c in functions[a]["calls"] if c["name"].startswith("OUTLINED_FUNCTION_") and c["name"] != known}
            elif n == "xp_ffi::page_render::direct::miss" and f"<{chain[i+1]}>" in blocks[a]:
                chain.pop(i)
            elif n.endswith("::measure_split") and not any(c["name"] == n for c in functions[a]["calls"]):
                assert f"<{n}>" in blocks[a]
                choose = "xp_layout::para::layout_split::choose::{closure#0}"
                bind(choose, n, "rust/crates/xp-layout/src/para/paragraph_layout.rs:split, measurement callback")
                chain.insert(i, choose)
            elif (a.endswith("SdFontCacheCompat>::clear")
                  and n in ("xp_native_sd_free", "<xp_core::sdfont::pool::Resident>::free_mini")
                  and "clear_overflow>" in blocks["xp_ffi::font_sd::clear"]):
                clear = "xp_ffi::font_sd::clear"
                helper = sd_free_helper(label, blocks)
                bind(helper, "xp_native_sd_free", "rust/crates/xp-ffi/src/font_sd.rs:327, scoped Services.free")
                chain[i:i + int(n == helper)] = [clear, helper]
            elif a.endswith("SdFontCacheCompat>::clear") and n.endswith(">::free_mini"):
                chain[i] = "xp_ffi::font_sd::clear"
            elif a == "xp_ffi::font_sd::metrics::glyph" and n.endswith(">>::read") and f"<{chain[i+1]}>" in blocks[a]:
                chain.pop(i)
            elif (a == "<xp_core::page::Reader>::string" and n == "<xp_core::page::Reader>::record"
                  and i + 1 < len(chain) and chain[i+1] == "xp_core::section::decode_detailed"):
                bind_reader_record(chain, i, functions)
            elif n not in functions:
                if n == "<xp_ffi::app::epub::section_owner::input::Input as core::ops::drop::Drop>::drop":
                    glue = "core::ptr::drop_glue::<xp_ffi::app::epub::section_owner::input::Input>"
                    chain[i:i+1] = [] if a == glue else [glue]
                elif n.startswith("xp_core::textm::native::with_shaping::") or n.endswith((">::open_dictionary_word_select", "Reader>::record", "Kind>::widths", ">>::preview", "RawVecInner>::deallocate")):
                    chain.pop(i)
                elif n.endswith(("Cache>::build_records::{closure#1}", ">::show_clipping_options")):
                    bind(a, chain[i+1], "rust/crates/xp-core/src/epub/cache.rs:build_records" if "build_records" in n else "rust/crates/xp-ffi/src/app/epub/children:show_clipping_options")
                    chain.pop(i)
                elif n.startswith("miniz_oxide::inflate::core::init_tree::"):
                    chain[i:i+1] = [n.replace("init_tree", "decompress"), one("<miniz_oxide::inflate::core::tables::FastTables as ", ">::build")]
                elif n.endswith("FontCacheOwner>::begin"):
                    chain[i] = "xp_ffi::font_runtime::begin"
        flush = "<xp_ffi::dictionary::html::Writer>::flush"
        if flush in functions:
            for i, n in enumerate(chain[1:],1):
                if "writeNormalizedXhtml" in n and (chain[i-1] == "xp_dictionary_html" or chain[i-1].endswith("html::Writer>::append")):
                    bind(flush, n, "src/util/DictHtmlPages.cpp:writeNormalizedXhtml, 128-byte writer flush")
                    chain.insert(i, flush)
                    break
        if label.startswith("native-textsettings-"):
            rebind_text(chain, label, spec["routes"], one, bind)
        if any("LibraryListActivity" in n for n in chain):
            continue
        if any("FileBrowserActivity" in n for n in chain) and rebind_files(chain, label, one, bind, proof, delivery):
            continue
        if updates_rebind.screen(chain, label, spec["routes"], one, bind, blocks):
            continue
        rebind_screen(chain, label, one, bind, blocks, callback, capture, stamp, proof)
        rebind_hints(chain, blocks)
    additional_routes(spec["routes"], one, bind, delivery[-1])
    rebind_library(spec["routes"], one, bind, proof, library_open, blocks)

    def opds_slot(caller, target, table, index, source):
        entry, = [s for s in symbols if s.endswith(" " + table)]
        slot = int(entry.split()[0], 16) + 4 * index
        assert _elf_words(image, slot, 1) == [int(functions[target]["address"], 16)]
        bind(caller, target, source)
        proof.setdefault("OPDS storage slots", {})[target] = hex(slot)

    opds_input = rebind_opds(spec["routes"], one, bind, proof, opds_slot)
    rebind_opds_browser(spec["routes"], one, bind, proof, opds_slot, functions, blocks, image)
    add_opds_browser_routes(spec["routes"], one, bind, proof, functions, image)
    rebind_plugin_catalog(spec["routes"], one, bind, proof, functions, work)

    updates_rebind.http(spec["routes"], bind, proof)

    # More is a Session input now. Page::description is inlined into
    # Child::input, which calls the same Definition payload entry directly.
    details = ("<xp_ffi::app::catalog::details::Child<xp_ffi::app::catalog::details::page::Page>"
               " as xp_ffi::app::Session>::input")
    if details in functions:
        loop = "<xp_ffi::app::App>::activity_loop"
        bind(loop, details, "rust/crates/xp-ffi/src/app/catalog/details.rs Child::input")
        for suffix in ("owner-alloc", "payload", "queue"):
            label = "d1-entry-details-" + suffix
            chain = spec["routes"][label]["segments"]
            i, j = chain.index(loop) + 1, chain.index("xp_app_definition_open_native")
            assert chain[j - 1] == "DetailsActivity::applyUtilityEffect(XpUiUtilityEffect const&)"
            proof.setdefault("Details session input", {})[label] = chain[i:j]
            chain[i:j] = [details]

    # LLVM can inline pop's result closure into the keyboard wrapper. The
    # wrapper then calls deliver_result itself (app/keyboard.rs with_result).
    keyboard = "xp_ffi::app::keyboard::with_result::<<xp_ui::app::Application<xp_ffi::app::Owner>>::pop<xp_ffi::app::App>::{closure#0}>"
    calls = {edge["name"] for edge in functions[keyboard]["calls"]}
    if POP_RESULT not in calls:
        require(DELIVER in calls, f"Missing result dispatch from {keyboard} to {DELIVER}")
        for label, route in spec["routes"].items():
            chain = route["segments"]
            for i in range(len(chain) - 2, 0, -1):
                if chain[i-1:i+1] == [keyboard, POP_RESULT]:
                    # pop's closure reached the keyboard owner through deliver_result.
                    chain[i:i+1] = [] if chain[i+1] == DELIVER else [DELIVER]
                    proof.setdefault("inlined keyboard result closure", []).append(label)
    return opds_input


def rebind_hints(chain, blocks):
    # Keep native dialog/list-band routes. Only the three retired App/EPUB slots
    # and selection_redraw's Rows now enter the Rust painter.
    rows = "<xp_ffi::app::epub::children::lookup_bands::redraw::Rows>::prepare"
    for i, n in enumerate(chain):
        if n == "<xp_ffi::app::abi::Resources>::draw_footer" and "network_modes::NativeHost" in chain[i-1]:
            break
        if n.startswith(("rustAppResources(", "rustEpubResources(")) and "XpAppText const*)#1}" in n:
            assert n not in blocks
            break
        if i and chain[i-1] == rows and n.startswith(("GfxRenderer::drawText(", "GfxRenderer::getTextWidth(")):
            break
    else:
        return

    path = []
    if chain[i-1].endswith("Footnote>::activity_render"):
        path.append(chain[i-1].replace("activity_render", "hints"))
    elif not chain[i-1].endswith("qr::Drawing>::paint"):
        if chain[i-1].endswith("definition_view::Drawing>::draw"):
            path.append("xp_ffi::app::epub::children::definition_view::footer")
        path.append("<xp_ffi::app::abi::Resources>::draw_footer")
    path += ["xp_ffi::app::hints::paint", "xp_ffi::app::hints::compose"]
    canvas = "<xp_ffi::app::hints::Canvas>::"
    grouped = [canvas + "groups", canvas + "label"]
    if "xp_native_draw_pixels" in chain[i:]:
        path += grouped + ["xp_ffi::app::text_paint::draw", "<xp_ffi::text_run::Run>::paint_styled"]
        chain[i:chain.index("xp_native_draw_pixels", i)+1] = path
    elif any(n.startswith("GfxRenderer::getTextWidth(") for n in chain[i:]):
        # Charge the longer wrapped-label path, including the last-line ellipsis.
        fit = "<xp_ffi::app::text_fit::Fit>::"
        path += [canvas + "label", "xp_ffi::app::text_paint::draw", fit + "wrap", fit + "truncate", fit + "measure",
                 "<xp_ffi::text_run::Run>::width_styled"]
        end = chain.index("xp_native_width", i) + 1 if "xp_native_width" in chain[i:] else len(chain)
        chain[i:end] = path
    else:
        if any(n.startswith("GfxRenderer::drawText(") for n in chain[i:]):
            path += grouped
        elif any("::drawButtonHints(" in n for n in chain[i:]):
            path.append(canvas + "label")
        chain[i:] = path


def rust_leaf(group, kind, one, bind):
    """From the installation of a list on the Rust frame to one leaf of its first picture."""
    resource, _ = list_frame.SCREENS[group]
    bind(list_frame.SCENE, resource, "rust/crates/xp-ffi/src/ui_plan.rs, Recorder.resource")
    path = [*list_frame.RECORDING, resource, LEAVES + "draw", LEAVES + kind]
    if kind == "header":
        return path + [list_frame.HEADER[-1], one("PreparedHeader::capture("), one("BaseTheme::prepareHeader(")]
    if kind == "footer":
        canvas = "<xp_ffi::app::hints::Canvas>::"
        return path + ["xp_ffi::app::hints::paint_ordered", "xp_ffi::app::hints::compose", canvas + "groups",
                       canvas + "label", TEXT_PAINT + "draw"]
    return path + [TEXT_PAINT + "paint", TEXT_PAINT + "draw"]


def rebind_rust_list(chain, i, path, group, one, bind):
    """Join the font or theme suffix of a former native list to the leaves of the Rust list."""
    run = "<xp_ffi::text_run::Run>::"
    tail = chain[i:]
    if "xp_native_draw_pixels" in tail:
        end, more = "xp_native_draw_pixels", [run + "paint_styled"]
    elif "xp_native_width" in tail:
        fit = "<xp_ffi::app::text_fit::Fit>::"
        end, more = "xp_native_width", [fit + "wrap", fit + "truncate", fit + "measure", run + "width_styled"]
    else:
        tokens, = [n for n in tail if n.startswith("refreshSharedUiThemeTokens(")]
        chain[i:chain.index(tokens, i)] = path + rust_leaf(group, "header", one, bind)
        return
    kind = "footer" if any("::drawButtonHints(" in n for n in tail) else "text"
    chain[i:chain.index(end, i)+1] = path + rust_leaf(group, kind, one, bind) + more


def rebind_text(chain, label, routes, one, bind):
    # Both launches dispatch directly from App to the same Rust owner.
    text = "<xp_ffi::app::epub::children::text::Owner>::"
    loop = "TextSettingsActivity::loop()" in chain
    method = "input" if loop else "render"
    call = "TextSettingsActivity::loop()" if loop else "TextSettingsActivity::render(RenderLock&&)"
    i = chain.index(call) - 1
    prefix = [text + method]
    if loop:
        chain[i:] = prefix
        if label.endswith("admission"):
            chain.append("<xp_ui::runtime::SceneGate>::input")
        elif label.endswith("retry-request"):
            chain.append("xp_ffi::app::request_update")
        else:
            assert label.endswith("failed-back")  # Back returns true directly.
        return
    build = prefix + [text + "build"]
    if "xp_ui_text_view" in chain:
        chain[i:chain.index("xp_ui_text_view")] = build
        if "xp_native_width" in chain:
            j = next(j for j,n in enumerate(chain) if n.startswith("TextSettingsActivity::rows("))
            source = routes["owned-menu-measure-sd-open"]["segments"]
            height = "<xp_ffi::app::abi::Resources>::wrapped_height"
            bind(chain[j-1], text + "rows::height", "rust/crates/xp-ffi/src/app/epub/children/text/view.rs:rows")
            chain[j:chain.index("xp_native_width")] = [text + "rows::height"] + source[source.index(height):source.index("xp_native_width")]
    elif "-theme-" in label:
        theme = routes[label.replace("native-textsettings", "owned-menu")]["segments"]
        chain[i:] = build + theme[theme.index("<xp_ffi::app::epub::children::physical::Physical>::sample_theme"):]
    elif "ReaderChromeCommands::grow()" in chain:
        commands = "<xp_ffi::app::epub::children::commands::Commands>::"
        chain[i:] = build + [commands + "grow"]
        if label.endswith("-capacity"):
            chain.append("xp_ui::runtime::next_capacity")
        else:
            entry = routes["owned-child-entry-commands"]["segments"]
            chain.extend(entry[entry.index(commands + "reserve"):])
    elif label.endswith("-reject"):
        chain[i:] = prefix  # SceneGate::reject_until_input is inlined.
    elif "RustActivityAdapter::publishRustScene(XpUiScene const&)" in chain:
        # publish_hits() is inlined in the owner's render.
        chain[i:] = prefix + (["xp_ffi::app::request_update"] if label.endswith("stale-repaint")
                              else ["<xp_ui::text_settings::State>::publish"])
    else:
        # Keep the frozen paint suffix for the shared band rebinding below.
        j = chain.index("RustActivityAdapter::render(RenderLock&&)")
        chain[i:j] = prefix


KEYBOARD = "xp_ffi::app::keyboard::"


def keyboard_record(one, bind):
    """From the function that shows the keyboard to the painter of one key (app/keyboard/replay.rs)."""
    leaf = KEYBOARD + "replay::xp_keyboard_leaf"
    keys = one("<xp_ui::keyboard::owner::PaintResources<" + KEYBOARD + "NativeHost> as ", ">::paint")
    bind(list_frame.SCENE, leaf, "rust/crates/xp-ffi/src/ui_plan.rs, Recorder.resource")
    bind(leaf, keys, "rust/crates/xp-ffi/src/app/keyboard/replay.rs, Leaves.keys")
    return [KEYBOARD + "replay::show", *list_frame.RECORDING, leaf, keys]


def rebind_screen(chain, label, one, bind, blocks, callback, capture, stamp, proof):
    clip = "xp_ffi::app::epub::children::selection_render::render"
    adapter = "RustActivityAdapter::render(RenderLock&&)"
    original = "RustActivityAdapter::paintRustScene(XpUiScene const&, bool)"
    update = "UpdateUiActivity::render(RenderLock&&)"
    hints = one("RoundedRaffTheme::drawButtonHints(")
    reset = "std::_Optional_payload_base<FontCacheManager::PrewarmScope>::_M_reset()"
    if clip in chain:
        # selection_render.rs builds under RenderLock, then selection_redraw.rs
        # prepares the resident dictionary rows before publishing the gate.
        i = chain.index(clip) + 1
        rows = "<xp_ffi::app::epub::children::lookup_bands::redraw::Rows>::prepare"
        prefix = ["xp_ffi::app::epub::children::lookup_bands::redraw::selection_redraw::present", rows]
        record = prefix + ["<xp_ffi::page_render::gray::OwnedGlyphs>::prepare",
                           "xp_ffi::page_render::gray::prepare", "xp_ffi::page_render::direct::record"]
        prepare = record + ["xp_ffi::page_render::render::<xp_ffi::page_render::direct::Direct>"]
        if any(n.startswith("logPrintf(") for n in chain[i:]) and (
                chain[i] == original and "xp_page_paint" not in chain or chain[i].startswith("logPrintf(")):
            j = next(j for j,n in enumerate(chain) if n.startswith("logPrintf("))
            log = one("rustEpubResources(", "::{lambda(unsigned char, XpAppText, XpAppText)#1}::_FUN")
            bind(clip, log, "selection_render.rs, XpEpubLeaves.log")
            chain[i:j] = [log]
            return
        if chain[i] not in (original, reset):
            return
        if chain[i] == reset:
            # C3 has no buffered scope to end. Charge the resident font
            # preparation in place of the frozen cache cleanup suffix.
            assert chain[i+1] == "xp_font_frame_end" and f"<{reset}>" not in blocks[clip]
            proof.setdefault("replaced selection frame end", {})[label] = chain[i:]
            chain[i:] = prepare
        elif "xp_page_paint" in chain:
            chain[i:chain.index("xp_page_paint")+1] = record
        elif any(n.startswith(("GfxRenderer::drawText(", "GfxRenderer::getTextWidth(")) for n in chain):
            j = next(j for j,n in enumerate(chain) if n.startswith(("GfxRenderer::drawText(", "GfxRenderer::getTextWidth(")))
            chain[i:j] = prefix
        else:
            # Selection no longer invokes the buffered frame prewarmer.
            # The page instead prepares the resident glyph plan.
            proof.setdefault("replaced selection prewarm", {})[label] = chain[i:]
            chain[i:] = prepare
        return
    if label == "rust-keyboardentry-header":
        # The Rust list records the header before the keys. Keep the token suffix.
        i = chain.index("xp_ffi::app::scene::paint")
        assert "xp_keyboard_chrome" in chain[i:] and one("BaseTheme::drawHeader(") in chain[i:]
        j = next(j for j, n in enumerate(chain) if n.startswith("refreshSharedUiThemeTokens("))
        chain[i:j] = [*keyboard_record(one, bind)[:-1], list_frame.DRAW, *list_frame.HEADER,
                      one("PreparedHeader::capture("), one("BaseTheme::prepareHeader(")]
        return
    if label.startswith("native-settingsui-") and "SettingsUiActivity::loop()" not in blocks:
        rebound = settings_section.rebind(chain, label, one, bind, blocks)
        if rebound is not None:
            i, path = rebound
            rebind_rust_list(chain, i, path, "RecordedList", one, bind)
        return
    if adapter not in chain and update not in chain:
        return
    if adapter in chain:
        i = chain.index(adapter)
        owner = "TextSettingsActivity" if label.startswith("native-textsettings-") else chain[i-1].split("::")[0]
        if owner == "ActivityManager":
            owner = "SettingsUiActivity"
            chain[i] = owner + "::render(RenderLock&&)"
            bind(chain[i-1], chain[i], "src/activities/ActivityManager.cpp:begin, active settings render")
            i += 1
        else:
            chain.pop(i)
        if owner == "TextSettingsActivity":
            rebind_rust_list(chain, i, [TEXT_VIEW + "replay::prepare"], "TextSettings", one, bind)
            return
    else:
        owner = "UpdateUiActivity"
        i = chain.index(update) + 1
        if not chain[i].startswith("GfxRenderer::drawUiScene("):
            return
    if owner == "FileBrowserActivity":
        i = chain.index("xp_app_render") + 1
        rebind_leaf(chain, i, [SCREEN + "render", "<" + PAINT + "Display>::render_rows"], one, bind, hints)
        return
    elif owner == "UpdateUiActivity":
        i = chain.index("xp_app_render") + 1
        prefix = [updates_rebind.SESSION + "render", updates_rebind.OWNER + "draw",
                  "xp_native_simple_band_prepare", one("prepareUpdateBands("), one("UpdateCanvas::prepareBands(")]
        freeze = one("UpdateCanvas::freeze(")
        prepare = capture[2:3]
    else:
        if owner == "SettingsUiActivity":
            prefix = [one("RustActivityAdapter::renderBandList(")]
            freeze = one(owner+"::render(RenderLock&&)::{lambda(void*, ListBandPresentation&")
        else:
            prefix = [one("RustActivityAdapter::renderRowList(")]
            freeze = one(owner+"::freezeResource(")
        prepare = [one("RustActivityAdapter::tryBandList(", "Receipt*"), capture[2]]
    if chain[i] == "RustActivityAdapter::rejectRustScene()":
        chain[i:i] = prefix
        return
    if chain[i].startswith(owner+"::buildRustScene("):
        if owner == "SettingsUiActivity":
            bind(prefix[-1], chain[i], "src/activities/settings/SettingsUiActivity.cpp:428, virtual builder")
        chain[i:i] = prefix
        return
    if original in chain and chain[chain.index(original)+1].startswith("RustActivityAdapter::publishRustScene("):
        chain[i:chain.index(original)+1] = prefix + prepare[:1] + [one("RustActivityAdapter::finishPaintedScene(")]
        return
    source = "src/components/ListBandPresentation.cpp, recordList, and " + owner + "::render"
    bind(callback, freeze, source)
    path = prefix + prepare + capture[3:-2] + [freeze]
    rebind_chrome(chain, label, one, bind, blocks, stamp, hints, i, path, owner, source)


def rebind_chrome(chain, label, one, bind, blocks, stamp, hints, i, path, owner, source=None):
    if hints in chain:
        if owner != "UpdateUiActivity":
            footer = one("ListBandPresentation::footer(")
            paint = one(footer+"::{lambda(")
            bind(stamp, paint, "src/components/ListBandChrome.cpp:15-26")
            bind(paint, hints, "src/components/ListBandChrome.cpp:22")
            path += [footer, stamp, paint]
            chain[i:chain.index(hints)] = path
        else:
            j = next(j for j,n in enumerate(chain) if n.startswith("UpdateUiActivity::rustResources("))
            chain[j:j+2] = [n.replace("UpdateUiActivity::", "UpdateCanvas::") for n in chain[j:j+2]]
            bind(chain[j+1], hints, "src/activities/settings/UpdateCanvas.cpp: hints")
            bind(stamp, chain[j], source)
            chain[i:j] = path + [stamp]
    elif any(n.startswith("GfxRenderer::drawUiText(") for n in chain):
        j = next(j for j,n in enumerate(chain) if n.startswith("GfxRenderer::drawUiText("))
        chain[i:j] = path + [one("ListBandPresentation::text(")]
    else:
        assert any(n.startswith("refreshSharedUiThemeTokens(") for n in chain), (label,owner,chain[i][:55])
        j = next(j for j,n in enumerate(chain) if n.startswith("refreshSharedUiThemeTokens("))
        chain[i:j] = path + [one("ListBandPresentation::screenHeader("), *([one("PreparedHeader::capture(")] if any(n.startswith("PreparedHeader::capture(") for n in blocks) else []),
                            one("BaseTheme::prepareHeader(")]
