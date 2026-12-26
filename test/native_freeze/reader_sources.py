"""Select J5D seams by declaration. Never use map addresses or line offsets."""
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parents[2]
ACT = ROOT / 'src/activities'
sys.path.insert(0, str(ROOT / 'test/reader_lifecycle'))
from test_popup_resource import definition, native_leaf, replace_once


def span(text, start, end=None):
    i = text.index(start)
    return text[i:text.index(end, i) if end else None]


def function(name, expr):
    return f'const auto {name} = {expr};'


def reader():
    reader = ACT / 'reader'
    epub = (reader / 'RustEpubResources.cpp').read_text()
    files = (ACT / 'home/FilesPhysical.cpp').read_text()
    select = (reader / 'SelectionIo.cpp').read_text()
    xtc = (reader / 'XtcPhysical.cpp').read_text()
    widget = (ROOT / 'src/components/OptionPopup.h').read_text()
    anchor = 'extern "C" const ReaderOptionAccess XP_EPUB_OPTIONS'
    table = span(epub, 'struct ReaderOptionAccess {', anchor) + definition(epub, anchor) + ';'
    # Host pointers are wider. Leave the table and all resident branches intact.
    table = '\n'.join(line for line in table.splitlines()
                      if not line.strip().startswith(('static_assert(', '#pragma GCC')))
    widget = definition(widget, 'class OptionPopup {').replace('\n private:', '\n public:') + ';'
    parts = [
        widget,
        span(epub, 'XpAppText text(const std::string&', 'std::string owned('),
        table,
        span(select, 'extern "C" bool xp_selection_buttons('),
        span(files, 'struct FileArea {', 'const XpFilesPhysical XP_FILES_PHYSICAL'),
        span((ACT / 'boot_sleep/StartupResources.cpp').read_text(), 'struct ReaderView {',
             'extern "C" const char* xp_boot_panic'),
        definition((ROOT / 'src/components/UIThemeTokens.cpp').read_text(),
                   'extern "C" XpThemeTokens xp_native_theme_tokens('),
        definition((reader / 'KOReaderUiActivity.cpp').read_text(), 'extern "C" XpUiRect xp_reader_rect('),
        definition(select, 'struct ReaderInsets {') + ';',
        definition(select, 'extern "C" ReaderInsets xp_reader_insets('),
        # J5D's recorder has different enum ordinals. Adapt the input by
        # name to the firmware's stored ordinals without changing its output.
        replace_once(span(xtc, 'struct XtcPanel {', 'namespace {'), 'uint8_t(SETTINGS.uiTheme)',
                     'uint8_t(SETTINGS.uiTheme == CrossPointSettings::ROUNDEDRAFF ? 3 : '
                     'SETTINGS.uiTheme == CrossPointSettings::LYRA ? 1 : '
                     'SETTINGS.uiTheme == CrossPointSettings::LYRA_3_COVERS ? 2 : SETTINGS.uiTheme)'),
    ]
    for name in ['popup_open', 'popup_close', 'popup_active', 'popup_show',
                 'popup_dismiss']:
        parts.append(function(name, native_leaf(epub, name)))
    # INPUT2 samples edges only when contact left an active popup unconsumed.
    # Use the same two-call adapter as the popup resource oracle.
    parts.append(function('contactLeaf', native_leaf(epub, 'popup_input')))
    parts.append((ROOT / 'test/native_freeze/reader/Edges.inc').read_text())
    parts.append(function('popup_input', 'inputLeaf'))
    for name, signature in [('createFilePopup', 'OptionPopup* widget) { new'),
                            ('destroyFilePopup', 'OptionPopup* widget) { std::destroy_at'),
                            ('showFilePopup', 'OptionPopup* widget, const char* subject'),
                            ('fileLabels', 'const char** labels)')]:
        parts.append(function(name, definition(files, '[](' + signature)))
    library = (ACT / 'library/LibraryPhysical.cpp').read_text()
    settings = ACT / 'settings'
    storage = (settings / 'TextSettingsStorage.cpp').read_text()
    # Only these two operations own the widget. Leave preview layout and painting out.
    parts.extend([
        (ROOT / 'test/native_freeze/reader/Layout.inc').read_text(),
        function('showLibraryPopup', definition(library, '[](OptionPopup* popup, const char* title,')),
        definition((settings / 'SettingsActivity.cpp').read_text(), 'const char* xp_settings_option('),
        'namespace textsettings {',
        definition((settings / 'TextSettingsPreview.h').read_text(), 'struct PreviewLayout {') + ';',
        definition(storage, 'enum class Operation :') + ';',
        definition(storage, 'struct TextStorage {') + ';',
        span(storage, 'void storage(GfxRenderer&', '    case Operation::Layout:'),
        '    default: std::abort();\n  }\n}\n}',
    ])
    return {'reader.inc': '\n'.join(parts) + '\n'}


def catalogue():
    base = ACT / 'settings'
    canvas = (base / 'UpdateCanvas.cpp').read_text()
    storage = (base / 'UpdateStorage.cpp').read_text()
    parts = [
        definition((base / 'FontManifestReader.h').read_text(), 'class FontManifestReader {') + ';',
        span((base / 'UpdateCanvas.h').read_text(), 'struct UpdateCanvas {'),
        span(canvas, 'UpdateCanvas::UpdateCanvas(', '// Plain measurements'),
        span(canvas, 'void UpdateCanvas::clearManifest(', '// Standard CRC'),
        span(canvas, 'void UpdateCanvas::rebuildRowItems(', 'void UpdateCanvas::prepareText('),
        definition(canvas, 'void UpdateCanvas::setFamilyStatus('),
        definition(storage, 'void xp_update_counts('),
        span(storage, 'struct CatalogLoan {', 'extern "C" {'),
        span(storage, 'bool xp_update_open_manifest(', 'bool xp_update_active('),
    ]
    return {'catalogue.inc': '\n'.join(parts)}


def observe(files):
    # Mark logical releases too. Empty clears and small strings do not call
    # operator delete. Keep each mark inside the original conditional.
    for key, code in files.items():
        for name in ('headline', 'message', 'destination', 'output', 'popup->interactions',
                     'filteredIndices_', 'rowLabels_', 'rowItems_'):
            op = f'{name}.clear()'
            code = code.replace(op + ';', f'(puts("clear {name}"), {op});')
        for op, event in [('popup->interactions.publish()', 'publish hits'),
                          ('requestUpdate()', 'redraw'),
                          ('onSelectCallback = nullptr', 'clear callback'),
                          ('onSelectCallback = std::move(onSelect)', 'take callback'),
                          ('std::destroy_at(slot)', 'destroy settings'),
                          ('std::destroy_at(widget)', 'destroy files'),
                          ('std::destroy_at(static_cast<FontManifestReader*>(reader))', 'destroy reader')]:
            code = code.replace(op + ';', f'(puts("{event}"), {op});')
        files[key] = code
    return files


def popup_probes(directory):
    """Link the device-only copy and drop to the same loans as the native reference."""
    import subprocess
    saved = (ROOT / 'rust/crates/xp-ffi/src/app/epub/option_popup/saved.rs').read_text()
    code = (span(saved, 'const ROWS:', 'const ELLIPSIS:') +
            span(saved, '#[repr(C)]', '#[cfg(target_pointer_width') +
            span(saved, 'const CAPTION:', '/// Draw at most'))
    code = code.replace('pub(super) ', '').replace('xp_option_copy(', 'trace_copy(')
    code = code.replace('let services = crate::app::app().unwrap().resources;', '')
    for old, new in [
        ('(XP_EPUB_OPTIONS.rows.label)', 'trace_label'),
        ('(XP_EPUB_OPTIONS.rows.white.window)', 'trace_window'),
        ('(services.buffer_allocate)(MEMORY_DEFAULT, bytes)', 'trace_allocate(bytes)'),
        ('(services.buffer_release)(MEMORY_DEFAULT, (*copy).storage.cast())', 'trace_release((*copy).storage.cast())'),
        ('(services.buffer_release)(MEMORY_DEFAULT, copy.cast())', 'trace_release(copy.cast())'),
    ]:
        code = replace_once(code, old, new)
    (directory / 'copy.inc').write_text(code)

    buttons = (ROOT / 'rust/crates/xp-ffi/src/app/buttons.rs').read_text()
    code = (span(buttons, 'struct Layout {', '// SAFETY: The loop') +
            span(buttons, 'pub(crate) const BACK:', 'pub(crate) fn held(') +
            span(buttons, 'pub(crate) fn popup(', 'pub(crate) fn reader('))
    mark = 'let click = xp_native_button_latches()'
    (directory / 'edges.inc').write_text(replace_once(code, mark, 'trace_edge(key, kind, home);\n    ' + mark))
    flags = ['-DLIVE_DIALOG']
    for name in ('saved_copy', 'buttons'):
        probe = directory / (name + '.rs')
        target = probe.with_suffix('.o')
        probe.write_bytes((ROOT / 'test/native_freeze/reader' / probe.name).read_bytes())
        subprocess.run(['rustc', '--edition=2021', '--crate-type=lib', '--emit=obj',
                        '-Cpanic=abort', '-Copt-level=1', probe, '-o', target], check=True)
        flags.append(target)
    return flags


def candidate():
    files = reader()
    # A real callback-order regression. The callback sees the old active flag
    # and the close can clobber the new dialog it just opened.
    code = files['reader.inc']
    action = definition(code, 'void confirmSelection()')
    close = 'active = false;'
    call = 'if (callback) callback(selectedIndex.load());'
    mutant = replace_once(action, close, 'if (!planted("early")) ' + close)
    mutant = replace_once(mutant, call, call + '\n    if (planted("early")) ' + close)
    publish = 'popup->interactions.publish();'
    code = replace_once(code, publish, publish + '\n    if (planted("double-publish")) ' + publish)
    files['reader.inc'] = replace_once(code, action, mutant)
    return files


def catalogue_candidate():
    files = catalogue()
    code = files['catalogue.inc']
    # Both buffers are still owned. Change only the order of their release.
    first = 'files_.reset();'
    second = 'stringArena_.reset();'
    order = 'if (planted("release-order")) '
    code = replace_once(code, first, 'RESET_FIRST_OWNER;')
    code = replace_once(code, second, order + first + ' else ' + second)
    files['catalogue.inc'] = replace_once(code, 'RESET_FIRST_OWNER;', order + second + ' else ' + first)
    return files


def layout_probe(directory, deps):
    # The synthetic device has variable scale IDs and intentionally distinct
    # list metrics. Use its values in the same layout and list code.
    import subprocess
    ui = ROOT / 'rust/crates/xp-ui/src'
    app = ROOT / 'rust/crates/xp-ffi/src/app'
    samples = (app / 'reader_layout.rs').read_text()
    samples = replace_once(samples, span(samples, 'use xp_ui::{network::style_list', 'use xp_ui::{boot::view'),
                           'use crate::fixture::*;\n')
    (directory / 'reader_layout.rs').write_text(samples)
    (directory / 'theme_tokens.rs').write_text((app / 'theme_tokens.rs').read_text())
    style = definition((ui / 'network/mod.rs').read_text(), 'pub fn style_list(')
    (directory / 'style.rs').write_text(style.replace('crate::list::', 'list::'))
    (directory / 'probe.rs').write_text((ROOT / 'test/native_freeze/reader/layout.rs').read_text())
    target = directory / 'layout.o'
    archive = max(deps.glob('libxp_ui-*.rlib'), key=lambda p: p.stat().st_mtime)
    subprocess.run(['rustc', '--edition=2021', '--crate-type=lib', '--emit=obj', '-Ccodegen-units=1',
                    '-Cpanic=abort', '-Copt-level=1', '-L', f'dependency={deps}', '--extern', f'xp_ui={archive}',
                    directory / 'probe.rs', '-o', target], check=True)
    return target
