"""Check replay writers and invocations against the H1 parent.

Run with no arguments in the host lane. Pass the arguments of check_rust_ports.py
to also check method identities in the matching objects (including --fbf-compare).
The source snapshot records binding expressions. Runtime reach and lifetime
need separate tests. Review the diff for each migration before updating a fixture.
"""

import difflib
import hashlib
import re
import sys
from tempfile import TemporaryDirectory
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(ROOT / "scripts"))
import check_rust_ports as ports

FFI = Path("rust/crates/xp-ffi/src")


def fingerprint(rows):
    return hashlib.sha256("".join(" ".join(r) + "\n" for r in sorted(rows)).encode()).hexdigest()


def locks(root):
    directory = root / "scripts/rust_ports"
    policy = ports.policy(directory / "policy.txt", features={"ssd1677-resident"})

    def ownership(label):
        rows = [(*pair, *owner) for pair, owner in policy["owned"].items()]
        return f"{label} owners {len(rows)} {fingerprint(rows)}"

    yield ownership("release")
    callbacks = set(policy["callback"])
    rustslots = dict(policy["rustslot"])
    # The sources have no list of exports, so the two empty sets skip the "present in comparison"
    # checks here. The port gate makes them on the objects, also below in compiled() with --fbf-compare.
    excluded = ports.comparison_policy(directory / "fbf-compare.policy", policy, set(), set())
    yield ownership("comparison")

    def read(name):
        rows = [tuple(line.split()) for line in (directory / name).read_text().splitlines()]
        if len(rows) != len(set(rows)):
            raise ValueError(f"duplicate binding in {name}")
        return set(rows)

    pairs, slots = read("ports.lock"), read("dynamic.lock")
    comparison = ports.comparison_lock(pairs, read("fbf-compare.lock"), excluded)
    extra = read("fbf-compare.dynamic.lock")
    if extra & slots:
        raise ValueError("duplicate comparison slot")
    left_out = set(policy["release-slot"]) | set(policy["release-rustslot"])
    shared = ports.comparison_dynamic_lock(slots, set(), left_out)
    for label, rows in (("release", pairs), ("comparison", comparison),
                        ("slots", slots), ("comparison slots", shared | extra)):
        yield f"{label} {len(rows)} {fingerprint(rows)}"
    # The release image keeps every slot, also one that the comparison build leaves out.
    for key, (symbol,) in sorted(rustslots.items()):
        if (key, symbol) not in slots:
            raise ValueError(f"{key}: expected {symbol} in the dynamic lock")
        yield f"{key} {symbol}"
    for key in sorted(rustslots.keys() - policy["rustslot"].keys()):
        yield f"release only {key}"
    for key in sorted(callbacks | set(policy["callback"])):
        if re.search(r"splash_|restore_navigation|sleep_capture|replay_publish|screenshot|display_source|band|viewer_labels|keyboard_rows|"
                     r"popup_show|toolbar", key):
            yield f"callback {key}"
    for key, targets in sorted(policy["dispatch"].items()):
        if ".detached." in key:
            yield " ".join((key, *targets))


# Capture whole initializers and calls, including inline lambdas, in source
# order. Keep duplicates so removing one writer cannot hide behind another.
NATIVE = (
    r"static constexpr (?:Operations LAYER\{|Kind KIND = )[^;]+;",
    r"DetachedRows::Operations [\w:]+\s*\{|auto prepared = \[\] \{",
    r"leaf\.(?:custom|prepared) = (?:\[\][^{]+\{|\{|\w+;)|leaf\.(?:custom|prepared\.(?:acquire|release))\(",
    r"(?:rows|page|parentRows|underlay|pixels)\.(?:prepare|redrawScratch|planBytes|canReleasePixels)\(",
    r"PresentationRows \w+\s*\{|rows\.popup = \[\].*?\{",
    r"PresentationSource(?: \w+)?\{|(?:\w+\.|\w+->)*source = \{|directSource = \{",
    r"\{(?=\{(?:owner, replay|&list, replay|this, replay))",
    r"^.*(?:\.replay|->replay|source\.owner|source->owner)\s*=(?!=).*",
    r"\b(?:publishPresentation|handoffPresentation|paintPage|(?:\w+\.)?use)\(",
    r"(?:root\(\)|[\w.]+)(?:->|\.)(?:withPresentationRows|captureDetachedRows|adopt|popup|band|releasePixels)\(",
    r"\b(?:request\.refresh|renderer\.forgetDirectPresentation|display\.pendingResidentBaseline)\(",
    r"(?:ListBandPresentation|Frame)::deliver\(",
    r"display\.(?:setResidentTextSource|setFrameSource|deferResidentBaseline)\(",
    r"^.*(?:->replay [!=]=|\.paint_plane =|replay = replayRecordedList|->paintRows\(|\.display_source =)[^{\n]*",
)
RUST = (
    r"(?<!for )Display(?:Plane)?Source \{|(?:static \w+: Operations = |struct )Operations \{",
    r"^.*\.(?:paint_plane|replay|source\.paint|source\.owner)\s*=(?!=).*",
    r"\bover_bands\(|xp_native_(?:home_band_replay|toolbar_prepare|pending_baseline)\(|\bxp_native_source_(?:publish|forget)\(|\bwithdraw(?:::<[^(]+>)?\(",
    r"(?:leaves|physical)\.source\(|\(self\.display_source\)\(",
    r"\(XP_READER_SYNC\.(?:bands|source|forget)\)\(|\bpublication::publish\(",
    r"Bands::(?:new|record|save_error|matches)\(|binding\.borrow\(|fn xp_(?:ko_settings|manual_sync|catalog|opds|plugin_catalog|hub)_replay\(",
    r"const REPLAY: crate::app::koreader_view::replay::Replay = \w+;",
    r"\(access\.white\.commit\)\(|\brows::(?:submit|deliver)\(",
    r'#\[export_name = "xp_sleep_[^"]+"\]\s*unsafe extern "C" fn \w+',
)
# A Rust screen that stays shown while the next one opens (app/scene/kept.rs).
KEPT_SCREEN = (r"current_source\(\) != slot|kept_list::(?:copy|rows)\(|kept::(?:keep|destroy)(?:::<\w+>)?\(|"
               r"fn xp_\w+_kept_\w+\(")
# A screen whose list lies in a Rust frame: its installation, its replay and its copy.
LIST_FRAME = (r"Memo::finish\(|xp_native_simple_current\((?!\w+: )|layered::(?:prepare|reproduce|replay)\("
              r"|sleep_copy::described\(|\b(?:copy|lend)\((?=app|owner)")

EXTRA = {
    "PresentationSource.h": (
        r"void\* owner;|Replay replay;|bool \(\*(?:paint|popup)\)[^;]+;",
        r"struct Operations \{|operations->\w+\(|(?:replay|paint)\((?=owner)",
        r"^.*(?:owner = frame|operations = &ops|std::exchange|std::swap).*",
    ),
    "GfxRenderer.h": (r"(?:lastSource|navigationOrigin_|directSource\.owner) = [^;]+;|std::exchange\(navigationOrigin_",),
    "PopupPresentation.cpp": (r"renderer\.isDirectPresentation\(",),
    "BaseTheme.cpp": (r"xp_popup_submit\(",),
    "app/scene/overlay.rs": (
        r"static \w+: (?:kept::Operations|Detach) = [^{]+\{|fn xp_\w+\(|let mut rows = Rows \{",
        r"xp_native_(?:splash_adopt|screen_replace_pending)\(|\.replay\)\(|\(request\.refresh\)\(",
        r"\(ops\.\w+\)\(|popup\(\(\*rows\)|layer\.replace_root\(",
    ),
    "BaseTheme.h": (r"virtual [^{;\n]+?\(",),
    "SleepRows.cpp": (r"rows\.take\(|renderer\.endSleepUnderlay\(",),
    "ResidentImageFrame.cpp": (r"(?:paint\((?=context)|self\.paint\()",),
    # The screens on the shown-list adapter: their replay, and the functions of the adapter that they call.
    "app/scene/shown_list.rs": (
        r"(?:sleep_copy|layered)::(?:prepare|replay|reproduce|capture|described|destroy|value)(?:::<\w+>)?\(|\brecord\((?=app|copy)",
        r"replay: screen\.replay,|xp_native_(?:simple_current|source_publish|menu_forget)\(|shown\.write\(|\bend\(",
        r"(?:record|destroy): xp_\w+,|fn xp_slot_\w+\(|kept_list::deliver\(|starts_with_source!\(|Record for [^{]+",
    ),
    "app/koreader_view/replay.rs": (
        r"source: Source \{|bands\.slot = [^;]+;|shown_list::\w+\(",
    ),
    "RustEpubResources.cpp": (
        r"XP_EPUB_OPTIONS\{|DeferredBaseline\{|image\.transfer\(",
        r"frame\((?=renderer, image\.paint)|frame->prepareRaster\((?=raster\.paint)",
        r"xp_epub_page_actions\((?=owner, )|root\((?=owner)|!page\(|replayWhite\(",
        r"registry->sleep\.\w+\(|sleep\.page = [^;]+;",
    ),
    "app/epub/render.rs": (r"^.*xp_epub_(?:page|reader)_replay.*", r"pages::(?:publish|ensure)\(|actions::replay\("),
    "app/epub/base.rs": (r"pages::close\(",),
    "app/epub/render/actions.rs": (
        r"static \w+: Operations = Operations \{|fn xp_reader_action_\w+\(|let mut view = Rows \{|\.visit\)\(",
        r"\(source\.page\)\(|xp_native_splash_adopt\(|publish\(|paint: Some\(\w+\)|let operations = [^;]+;",
        r"\(operations\.release\)\(|\(operations\.band\)\(|leaves\.source\(",
    ),
    "app/epub/toolbar_bands.rs": (
        r"pages::borrow\(|xp_native_recorded_source\(|^.*(?:xp_toolbar_replay as|replay: xp_toolbar_replay).*",
        r"\bprepare\((?=\s*Prepare::)",
    ),
    "app/epub/toolbar_bands/pending.rs": (
        r"fn xp_toolbar_\w+\(|paint: Some\(\w+\)|release: xp_toolbar_\w+|let mut rows = Rows \{|visit\((?=context)",
        r"xp_native_recorded_source\(|leaves(?:\(\))?\.source\(|publish_source\(|\bprepare\((?=\s*Prepare::)",
        r"Update::release\(|references [+-]= 1|^.*as usize == ours as usize.*",
    ),
    "app/epub/toolbar_bands/direct.rs": (
        r"static \w+: Operations = Operations \{|fn xp_toolbar_\w+\(|let mut view = Rows \{|visit\((?=context)",
        r"xp_epub_page_actions\(|\brows\((?=owner)|xp_native_splash_adopt\(|let operations = [^;]+;",
    ),
    "app/epub/render_resources/bands.rs": (r"pages::borrow\(",),
    "app/epub/render/pages.rs": (
        r"static \w+: Operations = Operations \{|fn xp_epub_\w+\(|let mut rows = Rows \{|visit\(",
        r"xp_native_(?:splash_adopt|reader_white)\((?!\s*visit: Use)|operations = &\w+;",
        r"(?:registry|self)\.(?:first|sleep)\.set\(|pending::page\(|slot\.write\(|actions::publish\(",
    ),
    "display.rs": (r"^.*(?:self\.paint\.ok_or|callback\(self.ctx, self.scratch|\.paint_plane$|uc8179::execute_source).*",),
    "display/uc8179.rs": (r"^.*(?:source\.(?:paint|ctx)|render\(ctx|paint\(ctx).*",),
    "app/epub/children/text/view/replay.rs": (
        r"replay: xp_text_settings_replay,|fn xp_text_settings_replay\(",
        LIST_FRAME,
    ),
    "app/epub/children/displayed.rs": (
        r"^.*replay: xp_reader_list_replay,|fn xp_reader_list_replay\(|list_rows\((?=request|&mut)|current_source\(\) != |status: self\.status,",
        r"layered::(?:prepare|replay|reproduce)\(|xp_native_source_publish\(|sleep_copy::described\(|leaves::header\(",
        r"replay_percent\(|(?:files|library)::replay_label\(|reader_label\((?=labels)|valid: Some\(\w+\)|resource: Some\(\w+\)",
    ),
    "app/epub/children/menu_underlay.rs": (r"\bshown\.retain\(|displayed::prepare\(|delivery\.(?:deliver|record)\(",),
    "app/epub/children/list.rs": (r"menu_underlay::retain\(|displayed::prepare\(",),
    "app/epub/children/end.rs": (r"menu_underlay::retain\(|displayed::prepare\(",),
    "app/files/device/paint.rs": (r"\bself\.pending\.as_ref\(\)\?\.retain\(|displayed::prepare_shelf\(|delivery\.record\(",),
    "app/library_list/session/paint.rs": (r"Rows::Library\(|\bshown\.retain\(|displayed::prepare_shelf\(|delivery\.record\(",),
    "app/wifi/replay.rs": (
        r"replay: xp_wifi_replay,|fn xp_wifi_replay\(",
        LIST_FRAME,
    ),
    "app/scene/kept_list.rs": (
        r"fn xp_kept_list_paint\(|let mut lent = Rows \{|paint: xp_kept_list_paint,",
        r"\brebuild\((?=ptr::from_mut)|visit\((?=context)|list::target\(|\(app\.epub\.render_orientation\)\([^)]+\)",
        r"\(operations\.release\)\(|\(\(\*rows\.operations\)\.band\)\(|xp_native_splash_adopt\(|rows\.operations = [^;]+;",
    ),
    "app/wifi/kept.rs": (
        r"(?:rows|destroy): xp_\w+,|fn xp_wifi_kept_\w+\(|memo::(?:keep|lend)\(|kept::destroy::",
        r"xp_native_simple_current\(shown.cast\(\)\)|replay::freeze\(",
    ),
    "app/network_modes/kept.rs": (
        r"(?:rows|destroy): xp_\w+,|fn xp_modes_kept_\w+\(|memo::(?:keep|lend)\(|kept::destroy::",
        r"xp_native_simple_current\(slot\)|menu::freeze_network\(",
    ),
    "app/startup/replay/dialog/kept.rs": (
        r"(?:rows|destroy): xp_\w+,|fn xp_delete_kept_\w+\(|memo::(?:keep|lend)\(|shown_list::repeat\(|kept::destroy::",
    ),
    "app/catalog/details/page/cover.rs": (
        r"xp_native_details_\w+\(|fn detach\(|card.remove\(",
    ),
    "app/catalog/details/page/replay.rs": (
        r"Loan::take\(|cover\.set_path\(|Pixels::decode\(|icons::placeholder_on\(",
        r"replay: xp_details_replay,|fn xp_details_\w+\(|xp_native_details_\w+\(",
        r"(?:record|destroy): xp_details_\w+,|(?:shown_list|sleep_copy)::(?:<\w+>|\w+)(?:::<\w+>)?\(",
    ),
    "app/updates/replay.rs": (
        r"^.*replay: xp_update_replay,|fn xp_update_replay\(",
        r"shown_list::\w+\(|xp_update_loan\(",
    ),
    "app/catalog/shell/paint.rs": (r"shown_list::\w+\(|\(PHYSICAL.progress\)\(",),
    "app/epub/children/qr.rs": (
        r"^.*replay: xp_qr_replay,|fn xp_qr_replay\(|shown_list::(?:show|replay|copy_above)\(|xp_native_simple_current\(",
    ),
    "app/settings/painted.rs": (r"recorded::prepare\(",),
    "app/scene/list/publication.rs": (
        r"replay: Some\(xp_recorded_list_replay\),|fn xp_recorded_list_replay\(|fn capture\(|ptr::fn_addr_eq\(",
        r"xp_native_recorded_source\(|\bloan(?:<'\w+>)?\((?=source|xp_native)",
        LIST_FRAME,
    ),
    "app/dialog.rs": (r"super::settings::painted::recorded::parent\(|dialog::(?:begin::<|show\()",),
    "app/epub/children/percent.rs": (r"dialog::(?:Operands \{|show\()|\broot\((?=reader,)",),
    "app/startup/replay/dialog.rs": (
        r"^.*replay: xp_dialog_replay,|fn xp_dialog_replay\(|shown_list::(?:show|below|copy_above)\(|\bcapture_parent\((?=&facts)",
        r"S::(?:current|keep|retire|label)\(|xp_native_(?:simple_current|dialog_begin)\((?=slot)|recorded::capture\((?=facts)",
    ),
    "app/startup/replay/menu.rs": (
        r"replay: xp_menu_replay,|fn xp_menu_replay\(",
        LIST_FRAME,
    ),
    "app/transfer/paint/bands.rs": (
        r"^.*replay: xp_transfer_replay,|fn xp_transfer_replay\(|shown_list::\w+\(",
    ),
    "app/home/bands.rs": (r"^.*replay: xp_home_replay,|fn xp_home_replay\(|xp_screen_redraw\(|layered::(?:prepare|replay)\(|sleep_copy::described\(",),
    "app/home/bands/navigation.rs": (KEPT_SCREEN, r"memo::(?:keep|lend::<Navigation>)\("),
    "app/epub/children/list_navigation.rs": (KEPT_SCREEN, r"again\.give\(|layered::keep\(|kept_list::lend_recorded\(|LOADING\.store\("),
    "app/epub/children/end_navigation.rs": (
        r"current_source\(\) != slot|\binstall\(|\bread_labels\(|name\.text\(|\bdeliver_navigation\(",
    ),
    "app/keyboard.rs": (r"\breplay::show\(",),
    "app/keyboard/replay.rs": (
        r"fn xp_keyboard_\w+\(|replay: xp_keyboard_replay,|shown_list::(?:open|deliver)\(",
        r"(?:record|destroy): xp_\w+,|sleep_copy::(?:capture|destroy)\b|layered::reproduce\(",
    ),
    "app/startup/replay.rs": (
        r"^.*replay: xp_(?:crash|message)_replay,|fn xp_(?:crash|message)_replay\(",
        r"shown_list::(?:show|replay|copy_above)\(|xp_native_simple_current\((?=slot\))",
    ),
    "app/startup/splash.rs": (r"xp_native_splash_publish\(|list::deliver\(|fn xp_splash_replay\(",),
    "app/scene/list.rs": (
        r"xp_native_splash_adopt\(|let mut rows = Rows \{|visit\(|fn xp_(?:list_\w+|detached_paint)\(",
    ),
    "app/scene/shown.rs": (
        r"fn xp_screen_\w+\(|\(lent\.paint\)\(|\(\(\*shown\)\.replay\)\(|xp_native_screen_replace_pending\(",
        r"epub\.source\(",
    ),
    "app/popup.rs": (r"xp_native_restore_navigation\(|overlay::(?:clear_canvas|xp_popup_submit)\(|xp_screen_redraw\(",),
    "app/scene/shown/saved.rs": (
        r"let mut rows = Rows \{|fn xp_screen_\w+\(|xp_native_screen_seed\(|epub\.source\(",
    ),
    "app/sleep_device.rs": (r"rows::(?:capture|publish|unpublish|displayed|identity)\(",),
    "app/epub/option_popup.rs": (r"\((?:XP_EPUB_OPTIONS\.)?rows\.source\)\(",),
    "app/epub/option_popup/rows.rs": (
        r"fn xp_option_\w+\(|overlay::above\(|let mut rows = list::Rows \{|visit\(context",
        r"list::xp_native_splash_adopt\(|\((?:loan\.)?operations\.(?:band|release)\)\(",
    ),
    "app/epub/option_popup/page.rs": (
        r"static \w+: Operations = Operations \{|fn xp_option_\w+\(|saved::(?:xp_option_copy|release)\(|white::oriented\(",
        r"page\.(?:prepare|release_pixels|plan_bytes|copy)\(|frame\.over\(|Loan::new\(|let operations = [^;]+;",
    ),
    "app/epub/option_popup/selection.rs": (r"lookup_bands::submit\(",),
    "app/epub/children/clip.rs": (r"lookup_bands::forget_options\(",),
    "app/epub/children/publication_physical.rs": (
        r"xp_native_(?:recorded_source|sleep_displayed|replay_publish)\((?=\)|owner, replay\))|page::wrap\(|actions::replay\(",
    ),
    "app/epub/children/publication.rs": (
        r"static \w+: Operations = Operations \{|fn xp_dictionary_\w+\(|let mut view = Rows \{|visit\(context",
        r"\(page\.capture\)\(|xp_native_splash_adopt\(|\(\w+\.operations\.(?:band|release)\)\(|Loan::new\(|let replay = [^;]+;",
        r"physical::(?:source|publish|prepare|wrap|actions|forget)\(|paint: Some\(\w+\)",
    ),
    "app/viewer/device/bands.rs": (
        r"\bSource \{|LabelledSource \{|\breplay_labels\(|xp_native_replay_publish\(|\brows::\w+\((?=page)|\.lend\(",
    ),
    "app/viewer/device/composed.rs": (
        r"let mut rows = Rows \{|layered::detach_viewer\(|call\(loan.context,|panel::(?:install|detach)\(",
    ),
    "app/viewer/device/pages.rs": (r"paint_plane\(|fn hint_strip\(",),
    "app/viewer/device/rows.rs": (
        r"static \w+: Operations = Operations \{|fn (?:white|image)\w*\(|let mut rows = Rows \{|visit\((?=context)",
        r"xp_native_splash_adopt\(",
    ),
    "app/viewer/device/passes.rs": (r"unsafe extern \"C\" fn feed\w*\(|panel::(?:install|detach|abandon)\(",),
    "app/epub/xtc/chapters/replay.rs": (
        r"^.*replay: xp_xtc_chapters_replay,|fn xp_xtc_chapters_replay\(|\bdeliver\((?=slot, )",
        r"xp_native_simple_current\((?:slot|shown.cast\(\))\)|layered::(?:prepare|replay)\(|sleep_copy::described\(",
        r"xp_native_source_publish\(",
    ),
    "app/epub/xtc/resident.rs": (r"rows::(?:upload|publish|lend|error|adopt)\(",),
    "app/epub/xtc/rows.rs": (
        r"physical::(?:install|detach|publish|actions|list_deliver|list_present)\(|xp_native_splash_adopt\(",
        r"let source = physical::Source \{|let mut rows = Rows \{|visit\(|fn (?:feed|plane|replay|paint|detached_\w+)\(",
    ),
    "app/epub/xtc/physical.rs": (r"xp_native_replay_publish\(|epub\.source\(|list::(?:replay|show)\(",),
    "app/sleep_device/bands.rs": (r"Frame::new\(|^.*(?:source\.source\.ctx =|epub\.display_source\))[^{\n]*",),
    "app/presentation_source.rs": (r"struct (?:Rows|Source) \{|type (?:Use|Replay) = [^;]+;|fn xp_native_\w+\(",),
    "app/sleep_device/rows.rs": (
        r"\.ops\s*\.scratch\s*\.map_or\(",
        r"let mut source = Shown \{|visit\(|xp_native_(?:replay_publish|sleep_(?:capture|displayed|unpublish))\(",
        r"^.*(?:ops\.(?:release\b|release_pixels\.unwrap|prepare|band)|replay: .* as \*const).*",
    ),
}


def records(path, code):
    rust = path.suffix == ".rs"
    key = path.relative_to(FFI).as_posix() if rust else path.name
    patterns = EXTRA.get(key, ()) + (RUST if rust else NATIVE)
    code = re.sub(r"//[^\n]*", "", code)
    end = 0
    for match in re.finditer("|".join(patterns), code, re.MULTILINE):
        if match.start() < end:  # already captured inside an initializer
            continue
        end = match.end()
        opening = code[end - 1]
        if opening in "{(":
            closing = "}" if opening == "{" else ")"
            depth = 1
            while depth and end < len(code):
                depth += (code[end] == opening) - (code[end] == closing)
                end += 1
            if depth:
                raise ValueError(f"{path}: unclosed {match[0]}")
        yield " ".join(code[match.start():end].split())


def sources(root):
    for directory in ("src", "lib/GfxRenderer", FFI):
        for file in sorted((root / directory).rglob("*")):
            if file.suffix not in (".rs", ".cpp", ".h") or ".generated." in file.name:
                continue
            path = file.relative_to(root)
            code = file.read_text()
            if not re.search(r"Presentation|DetachedRows|->paintRows\(|Display(?:Plane)?Source|XP_READER_SYNC|"
                             r"over_bands|shown_list::(?:withdraw|starts_with_source)|xp_native_(?:details_slot|source_|pending_baseline|home_band_(?:replay|handoff|screen_)|toolbar|restore_navigation|splash_)|"
                             r"xp_(?:ko_settings|manual_sync|catalog|opds|plugin_catalog|hub|sleep|crash|message|dialog|qr|text_settings|recorded_list|menu|update|keyboard|wifi|transfer|details|xtc_chapters|reader_list)_replay|list_navigation::(?:Record|\{)|displayed::(?:Live|prepare)|kept_list|kept::|list_navigation::\{|dialog::present|shown_list|recorded::(?:parent|prepare)|ReplayFn|XP_EPUB_OPTIONS|rows::publish|"
                             r"render::pages|kept_list::|publication::publish|xp_dictionary_replay|xp_option_page_band|lookup_bands::(?:submit|forget_options)|super::actions::|self\.display_source|class BaseTheme|Bands::record", code):
                continue
            rows = list(records(path, code))
            if rows:
                yield f"[{path.as_posix()}]"
                yield from rows


def check(name, rows):
    actual = list(rows)
    expected = (HERE / name).read_text().splitlines()
    if expected != actual:
        diff = difflib.unified_diff(expected, actual, name, "current", lineterm="", n=1)
        raise ValueError("\n".join(diff))


def destinations(native, slots, *, comparison=False):
    """A hot key alone cannot distinguish a shifted method or swapped operations."""
    _, _, symbols, tables, _, local = native
    # Include every numeric application-local key plus the shared theme vtables. Fields named by the ABI are checked by the gate.
    wanted = {(table, index) for table, index in slots if index.isdigit()
              and ("@src/" in table or "Theme" in table)}
    if comparison:
        buffered = {"_ZTV17PreparedGfxTarget", "_ZTVN7freeink2ui17GfxRendererTargetE"}
        wanted.update((table, index) for table, index in slots if table in buffered)
    # BaseTheme.h inserts two hint painters before showsFileIcons in the
    # buffered build. Include that selector even when its slot is cold.
    for table in ("_ZTV9BaseTheme", "_ZTV9LyraTheme", "_ZTV16Lyra3CoversTheme", "_ZTV16RoundedRaffTheme"):
        wanted.update((table, str(index)) for index in range(2, 9 if comparison else 7))
    names = {name for name, _ in wanted}
    result = {}
    for key, (node, start, size) in symbols.items():
        obj, name = key
        if key in local:
            name += "@" + obj
        if name not in names:
            continue
        for offset, target, kind in tables[node]:
            index = str((offset - start) // 4)
            if not start <= offset < start + size or (name, index) not in wanted:
                continue
            if kind != "R_RISCV_32" or (offset - start) % 4:
                raise ValueError(f"{name} {index}: invalid relocation")
            if isinstance(target, tuple):
                target = target[1].removeprefix(".text.")
            result.setdefault((name, index), set()).add(target)
    if missing := wanted - result.keys():
        raise ValueError(f"missing relocations: {sorted(missing)}")
    for (name, index), targets in sorted(result.items()):
        if len(targets) != 1:
            raise ValueError(f"conflicting destinations for {name} {index}")
        yield f"{name} {index} {next(iter(targets))}"


def compiled():
    from unittest.mock import patch

    if "--report" in sys.argv:
        raise ValueError("the inventory requires a passing port gate")
    with patch.object(ports, "dynamic_inventory", wraps=ports.dynamic_inventory) as inventory, \
            patch.object(ports, "compare_dynamic", wraps=ports.compare_dynamic) as compare:
        if ports.main() or not compare.called:
            raise ValueError("port gate failed")
    native = inventory.call_args.args[0]
    slots = compare.call_args.args[0]
    comparison = "--fbf-compare" in sys.argv
    actual = list(destinations(native, slots, comparison=comparison))
    check("targets-compare.txt" if comparison else "targets.txt", actual)

    # Swap two theme selector relocations. Both keys and the set of reachable methods
    # survive. The frozen ordinal-to-method map must still reject the copy.
    graph, definitions, symbols, tables, functions, local = native
    altered = tables.copy()
    icon_slot = 8 if comparison else 6
    for (_, name), (node, start, size) in symbols.items():
        if name == "_ZTV9BaseTheme" and size:
            battery, icons = start + 4 * 5, start + 4 * icon_slot
            offsets = {battery: icons, icons: battery}
            altered[node] = [(offsets.get(o, o), target, kind) for o, target, kind in tables[node]]
    copy = (graph, definitions, symbols, altered, functions, local)
    if list(destinations(copy, slots, comparison=comparison)) == actual:
        raise ValueError(f"accepted swapped BaseTheme slots 5 and {icon_slot}")
    print(f"Rejected swapped BaseTheme slots 5 and {icon_slot}")


# Two owners in this file have the same call. The text up to the call names the lookup.
_SELECTION = (ROOT / FFI / "app/epub/children/selection_owned.rs").read_text()
_START = _SELECTION.index("impl LookupData {\n    pub(super) fn forget_source")
_CALL = "xp_native_source_forget("
_OWNER = _SELECTION[_START:_SELECTION.index(_CALL, _START) + len(_CALL)]
LOOKUP = _OWNER, _OWNER.replace(_CALL, "xp_native_source_keep(")


def probes():
    """Exercise the same comparison on isolated copies of the parent inputs."""
    rows = FFI / "app/sleep_device/rows.rs"
    bands = FFI / "app/sleep_device/bands.rs"
    children = FFI / "app/epub/children"
    faults = (
        ("wrong Wi-Fi replay", FFI / "app/wifi/replay.rs", "replay: xp_wifi_replay,", "replay: other,"),
        ("unchecked Wi-Fi replay", FFI / "app/wifi/replay.rs", "!xp_native_simple_current(shown.cast())", "false"),
        ("wrong KO replay", FFI / "app/ko_settings/paint.rs", "                xp_ko_settings_replay,", "                other,"),
        ("wrong catalog replay", FFI / "app/catalog/opds.rs", "= xp_opds_replay;", "= xp_hub_replay;"),
        ("wrong KO receipt", FFI / "app/koreader_view/replay.rs", "source: Source { owner, replay },", "source: Source { owner, replay: other },"),
        ("wrong recorded replay", FFI / "app/scene/list/publication.rs",
         "replay: Some(xp_recorded_list_replay),", "replay: other,"),
        ("wrong XTC chapter replay", FFI / "app/epub/xtc/chapters/replay.rs",
         "replay: xp_xtc_chapters_replay,", "replay: other,"),
        ("unchecked XTC chapter receipt", FFI / "app/epub/xtc/chapters/replay.rs",
         "|| !xp_native_simple_current(slot)", ""),
        ("wrong transfer replay", FFI / "app/transfer/paint/bands.rs", "replay: xp_transfer_replay,", "replay: other,"),
        ("wrong kept Home rows", FFI / "app/home/bands/navigation.rs", "rows: xp_home_kept_rows,", "rows: other,"),
        ("wrong kept list release", children / "list_navigation.rs", "destroy: xp_reader_list_kept_destroy,", "destroy: other,"),
        ("unchecked kept list", children / "list_navigation.rs", "if current_source() != slot {", "if false {"),
        ("wrong Home replay", FFI / "app/home/bands.rs", "replay: xp_home_replay,", "replay: other,"),
        ("wrong menu replay", FFI / "app/startup/replay/menu.rs", "replay: xp_menu_replay,", "replay: other,"),
        ("wrong crash replay", FFI / "app/startup/replay.rs", "replay: xp_crash_replay,", "replay: other,"),
        ("wrong Text Settings replay", FFI / "app/epub/children/text/view/replay.rs",
         "replay: xp_text_settings_replay,", "replay: other,"),
        ("wrong reader list replay", FFI / "app/epub/children/displayed.rs",
         "replay: xp_reader_list_replay,", "replay: other,"),
        ("copy of a covered reader list", FFI / "app/epub/children/displayed.rs",
         "if current_source() != self.record.cast() {", "if false {"),
        ("popups of a kept reader list published", children / "list_navigation.rs",
         "again.give(receipt, false, rows)", "again.give(receipt, true, rows)"),
        ("lost percent record", FFI / "app/epub/children/menu_underlay.rs", "Rows::Percent(owner, parent),",
         "Rows::Percent(ptr::null(), parent),"),
        ("lost Files flag", FFI / "app/files/device/paint.rs", "labels.flag,\n                loan.commands", "false,\n                loan.commands"),
        ("lost Library header loan", FFI / "app/library_list/session/paint.rs",
         "let rows = Rows::Library(frame.commands.as_ptr(), &frame.window, frame.header.get());",
         "let rows = Rows::Library(frame.commands.as_ptr(), &frame.window, ptr::null_mut());"),
        ("wrong Details replay", FFI / "app/catalog/details/page/replay.rs", "replay: xp_details_replay,", "replay: other,"),
        ("wrong Details copy", FFI / "app/catalog/details/page/replay.rs", "record: xp_details_record,", "record: other,"),
        ("unreleased cover file", FFI / "app/catalog/details/page/replay.rs", "cover.set_path(own.cover)", "()"),
        ("shown list without its identity check", FFI / "app/scene/shown_list.rs", "&& xp_native_simple_current(raw)", ""),
        ("wrong update replay", FFI / "app/updates/replay.rs", "replay: xp_update_replay,", "replay: other,"),
        ("wrong keyboard replay", FFI / "app/keyboard/replay.rs", "replay: xp_keyboard_replay,", "replay: other,"),
        ("wrong keyboard record", FFI / "app/keyboard/replay.rs", "record: xp_keyboard_copy_record,", "record: other,"),
        ("wrong dialog replay", FFI / "app/startup/replay/dialog.rs", "replay: xp_dialog_replay,", "replay: other,"),
        ("dialog kept after exit", FFI / "app/startup/replay/dialog.rs", "    S::retire(layout);\n", ""),
        ("missing dialog parent", FFI / "app/startup/replay/dialog.rs",
         "crate::app::settings::painted::recorded::capture(facts.parent, out)", "false"),
        ("unchecked slot copy", FFI / "app/scene/shown_list.rs", "    if !xp_native_simple_current(slot.cast()) {\n        return false;\n    }\n", ""),
        ("wrong slot replay", FFI / "app/scene/shown_list.rs", "replay: screen.replay,", "replay: other,"),
        ("wrong QR replay", FFI / "app/epub/children/qr.rs", "replay: xp_qr_replay,", "replay: other,"),
        ("wrong message replay", FFI / "app/startup/replay.rs", "replay: xp_message_replay,", "replay: other,"),
        ("wrong EPUB page replay", FFI / "app/epub/render.rs", "Some(xp_epub_page_replay)", "Some(other)"),
        ("wrong EPUB page paint", FFI / "app/epub/render/pages.rs", "paint: xp_epub_page_paint,", "paint: other,"),
        ("missing EPUB reopen", FFI / "app/epub/render/pages.rs",
         "prepare: Some(xp_epub_repeat_prepare)", "prepare: None"),
        ("shared page without release", FFI / "app/epub/render/pages.rs", "operations = &SHARED;", "operations = &ONCE;"),
        ("lost white page", FFI / "app/epub/render/pages.rs",
         "lost && xp_native_reader_white(visit, context, out)", "false"),
        ("wrong reader root", FFI / "app/epub/render/pages.rs", "super::replay::xp_epub_reader_replay", "other"),
        ("wrong label paint", FFI / "app/epub/render/actions.rs", "paint: xp_reader_action_paint,", "paint: other,"),
        ("wrong label feed", FFI / "app/epub/render/actions.rs", "paint: Some(xp_reader_action_feed)", "paint: None"),
        ("missing label prepare", FFI / "app/epub/render/actions.rs",
         "prepare: Some(xp_reader_action_prepare)", "prepare: None"),
        ("labels kept for one read", FFI / "app/epub/render/actions.rs",
         "if repeated { &REPEATED } else { &ONCE }", "&ONCE"),
        ("wrong toolbar replay", FFI / "app/epub/toolbar_bands.rs", "replay: xp_toolbar_replay,", "replay: other,"),
        ("foreign toolbar receipt", FFI / "app/epub/toolbar_bands.rs",
         "s.replay as usize == xp_toolbar_replay as Replay as usize", "true"),
        ("wrong toolbar paint", FFI / "app/epub/toolbar_bands/direct.rs", "paint: xp_toolbar_paint,", "paint: other,"),
        ("missing toolbar prepare", FFI / "app/epub/toolbar_bands/direct.rs",
         "prepare: Some(xp_toolbar_prepare)", "prepare: None"),
        ("toolbar kept for one read", FFI / "app/epub/toolbar_bands/direct.rs",
         "item.page.can_release_pixels()", "false"),
        ("wrong toolbar feed", FFI / "app/epub/toolbar_bands/pending.rs", "paint: Some(xp_toolbar_feed)", "paint: None"),
        ("wrong pending paint", FFI / "app/epub/toolbar_bands/pending.rs",
         "paint: xp_toolbar_pending_paint,", "paint: other,"),
        ("foreign baseline", FFI / "app/epub/toolbar_bands/pending.rs",
         "baseline.as_ref().release as usize == ours as usize", "true"),
        ("visitor without a reference", FFI / "app/epub/toolbar_bands/pending.rs", "(*update).references += 1;", ""),
        ("wrong XTC root", FFI / "app/epub/xtc/rows.rs", "physical::publish(page.cast(), replay);",
         "physical::publish(page.cast(), other);"),
        ("wrong XTC page", FFI / "app/epub/xtc/rows.rs", "page: super::replay,", "page: other,"),
        ("wrong XTC paint", FFI / "app/epub/xtc/rows.rs", "        paint,\n        popup: None,",
         "        paint: other,\n        popup: None,"),
        ("missing XTC reopen", FFI / "app/epub/xtc/rows.rs", "prepare: Some(detached_prepare)", "prepare: None"),
        ("wrong XTC feed", FFI / "app/epub/xtc/rows.rs", "paint: Some(feed),", "paint: None,"),
        ("wrong XTC planes", FFI / "app/epub/xtc/rows.rs", "paint_plane: Some(plane),", "paint_plane: None,"),
        ("lost XTC error visit", FFI / "app/epub/xtc/resident.rs", "rows::error(use_rows, context, detached)",
         "rows::error(None, context, detached)"),
        ("missing sleep reference", FFI / "app/epub/render/pages.rs", "self.sleep.set(page.as_ptr());", ""),
        ("wrong screen feed", FFI / "app/scene/shown.rs", "paint: Some(xp_screen_feed)", "paint: None"),
        ("missing screen plane", FFI / "app/scene/shown.rs", "paint_plane: Some(xp_screen_plane)", "paint_plane: None"),
        ("wrong screen visitor", FFI / "app/scene/shown.rs", "Some(xp_screen_redraw_rows)", "None"),
        ("screenshot keeps the pending baseline", FFI / "app/scene/shown.rs",
         "        xp_native_screen_replace_pending(source)\n", "        app.epub.source(source)\n"),
        ("wrong saved rows", FFI / "app/scene/shown/saved.rs", "paint: xp_screen_saved_rows", "paint: other"),
        ("wrong splash feed", FFI / "app/scene/list.rs", "paint: Some(xp_list_feed)", "paint: None"),
        ("wrong splash replay", FFI / "app/startup/splash.rs", "xp_native_splash_publish(xp_splash_replay)",
         "xp_native_splash_publish(other)"),
        ("wrong viewer blank replay", FFI / "app/viewer/device/bands.rs", "replay: rows::white,", "replay: other,"),
        ("wrong viewer root", FFI / "app/viewer/device/bands.rs",
         "list::xp_native_replay_publish(r.cast(), Record::replay);", "list::xp_native_replay_publish(r.cast(), Record::bare);"),
        ("wrong viewer page", FFI / "app/viewer/device/bands.rs", "page: Self::bare,", "page: Self::replay,"),
        ("lost viewer labels", FFI / "app/viewer/device/bands.rs", "remember: Self::remember,", "remember: ignore,"),
        ("viewer kept after exit", FFI / "app/viewer/device/bands.rs",
         "list::xp_native_source_forget(self.record.get().cast());", ""),
        ("reader kept after exit", FFI / "app/epub/render/pages.rs",
         "xp_native_source_forget(ptr::from_ref(reader).cast_mut().cast());", ""),
        ("XTC page kept after exit", FFI / "app/epub/xtc/page.rs",
         "crate::app::scene::list::xp_native_source_forget(self.displayed.get().cast());", ""),
        ("Wi-Fi kept after exit", FFI / "app/wifi.rs", "super::scene::shown_list::withdraw(slot.cast::<replay::Shown>());", ""),
        ("Transfer kept after exit", FFI / "app/transfer/paint.rs", "    scene::shown_list::withdraw(unsafe", "    drop(unsafe"),
        ("lookup kept after exit", FFI / "app/epub/children/selection_owned.rs", *LOOKUP),
        ("definition kept after exit", FFI / "app/epub/children/definition_owned.rs",
         "xp_native_source_forget(", "xp_native_source_keep("),
        ("unpublished toolbar receipt", FFI / "app/epub/toolbar_bands.rs", "xp_native_source_publish(source.cast());", ""),
        ("foreign baseline query", FFI / "app/epub/toolbar_bands/pending.rs", "NonNull::new(xp_native_pending_baseline())", "NonNull::new(ptr::null_mut())"),
        ("viewer blank not prepared", FFI / "app/viewer/device/rows.rs", "prepare: Some(white_prepare)", "prepare: None"),
        ("wrong viewer image rows", FFI / "app/viewer/device/rows.rs", "paint: image_paint,", "paint: other,"),
        ("wrong viewer feed", FFI / "app/viewer/device/passes.rs", "paint: Some(feed)", "paint: None"),
        ("missing viewer plane", FFI / "app/viewer/device/passes.rs", "paint_plane: Some(feed_plane)", "paint_plane: None"),
        ("wrong popup visitor", FFI / "app/scene/overlay.rs", "Some(xp_popup_visit)", "None"),
        ("wrong option paint", FFI / "app/epub/option_popup/rows.rs", "paint: xp_option_paint", "paint: other"),
        ("unreleased white loan", FFI / "app/epub/option_popup/rows.rs", "(operations.release)(owner);", ""),
        ("wrong dictionary replay", children / "publication.rs", "        xp_dictionary_replay\n    };", "        other\n    };"),
        ("wrong lookup replay", children / "publication.rs", "        xp_dictionary_lookup_replay\n    } else", "        other\n    } else"),
        ("wrong dictionary paint", children / "publication.rs", "paint: xp_dictionary_paint,", "paint: other,"),
        ("wrong dictionary feed", children / "publication.rs", "paint: Some(xp_dictionary_feed)", "paint: None"),
        ("missing dictionary prepare", children / "publication.rs", "prepare: Some(xp_dictionary_page_prepare)", "prepare: None"),
        ("unreleased dictionary page", children / "publication.rs", "(self.operations.release)(self.owner)", ""),
        ("lost dictionary sample", children / "dictionary_redraw.rs", "capture, Some(sample), false);", "capture, None, false);"),
        ("lost lookup messages", children / "dictionary_redraw.rs", "Some(&sample),\n        true,", "Some(&sample),\n        false,"),
        ("missing page dialog prepare", FFI / "app/epub/option_popup/page.rs",
         "prepare: Some(xp_option_page_prepare)", "prepare: None"),
        ("uncharged page dialog", FFI / "app/epub/option_popup/page.rs", "bytes: Some(xp_option_page_bytes)", "bytes: None"),
        ("labels kept for one page dialog", FFI / "app/epub/option_popup/page.rs", "if repeat { &REPEAT } else { &ONCE }", "&ONCE"),
        ("wrong export", bands, '"xp_sleep_moon_feed"', '"xp_sleep_scene_feed"'),
        ("wrong store", bands, "wire, scene_feed, None", "wire, moon_feed, None"),
        ("untyped screen source", FFI / "app/presentation_source.rs", "replay: Replay,\n}", "replay: Raw,\n}"),
        ("wrong owner", rows, "xp_native_replay_publish(entry, replay)",
         "xp_native_replay_publish(ptr::null_mut(), replay)"),
        ("stale ordinal", Path("src/components/themes/BaseTheme.h"), "virtual bool showsFileIcons",
         "virtual bool newMethod() const; virtual bool showsFileIcons"),
        ("popup without its rows", FFI / "app/scene/overlay.rs", "rows: xp_popup_layer_rows,", "rows: other,"),
        ("wrong popup feed", FFI / "app/scene/overlay.rs", "paint: Some(xp_popup_layer_feed)", "paint: None"),
        ("viewer rows without a painter", FFI / "app/viewer/device/composed.rs",
         "paint: xp_viewer_paint,", "paint: other,"),
        ("viewer page without its frame", FFI / "app/viewer/device/bands.rs",
         "f.lend(Some(&mut self.popups), loan)", "true"),
        ("kept screen without its rebuild", FFI / "app/wifi/kept.rs", "rows: xp_wifi_kept_rows,", "rows: other,"),
        ("kept menu without its release", FFI / "app/network_modes/kept.rs",
         "destroy: xp_modes_kept_destroy,", "destroy: other,"),
        ("kept question without its painter", FFI / "app/startup/replay/dialog/kept.rs",
         "memo::lend(head, visit, context, out, rebuild)", "other(head, visit, context, out, rebuild)"),
        ("kept list without its picture check", FFI / "app/scene/kept_list.rs",
         "let ready = rebuild(ptr::", "let ready = other(ptr::"),
        ("kept screen without its release", Path("lib/GfxRenderer/GfxRenderer.h"),
         "std::exchange(navigationOrigin_, nullptr)->release();", "navigationOrigin_ = nullptr;"),
        ("missing callback", rows, "visit(context, &mut source);", ""),
        ("missing native call", Path("lib/GfxRenderer/PresentationSource.h"),
         "operations->release(owner);", ""),
    )
    with TemporaryDirectory() as tmp:
        for label, path, old, new in faults:
            code = (ROOT / path).read_text()
            if code.count(old) != 1:
                raise ValueError(f"{label}: rebind fault at {path}")
            copy = Path(tmp) / path.name
            copy.write_text(code.replace(old, new))
            if list(records(path, copy.read_text())) == list(records(path, code)):
                raise ValueError(f"accepted {label} at {path}")
            print(f"Rejected {label} at {path}")


if __name__ == "__main__":
    try:
        check("bindings.txt", locks(ROOT))
        check("sources.txt", sources(ROOT))
        probes()
        if sys.argv[1:]:
            compiled()
        print("Replay ownership inventory matches")
    except ValueError as error:
        sys.exit(str(error))
