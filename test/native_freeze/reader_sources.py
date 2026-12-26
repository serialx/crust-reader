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
        definition(select, 'XpUiSelectionLayout selectionLayoutFacts('),
        span((reader / 'KOReaderUiActivity.cpp').read_text(), 'void sampleKoLayout('),
        function('koLayout', native_leaf((reader / 'ReaderSync.cpp').read_text(), 'layout')),
        span((ACT / 'boot_sleep/StartupResources.cpp').read_text(), 'struct BootMetrics {',
             'extern "C" const char* xp_boot_panic'),
        definition(xtc, 'struct StatusLayout {') + ';',
        definition(xtc, 'void status(StatusLayout*'), definition(xtc, 'void chapters('),
    ]
    for name in ['selection_layout', 'popup_open', 'popup_close', 'popup_active', 'popup_show',
                 'popup_dismiss']:
        parts.append(function(name, native_leaf(epub, name)))
    # INPUT2 samples edges only when contact left an active popup unconsumed.
    # Use the same two-call adapter as the popup resource oracle.
    popup = (ROOT / 'test/reader_lifecycle/popup_resource_oracle.cpp').read_text()
    parts.append(function('contactLeaf', native_leaf(epub, 'popup_input')))
    parts.append(definition(popup, 'static void inputLeaf('))
    parts.append(function('popup_input', 'inputLeaf'))
    for name, signature in [('createFilePopup', 'OptionPopup* widget) { new'),
                            ('destroyFilePopup', 'OptionPopup* widget) { std::destroy_at'),
                            ('showFilePopup', 'OptionPopup* widget, const char* subject'),
                            ('filesLayout', 'XpUiFileLayout*'), ('fileLabels', 'const char** labels)')]:
        parts.append(function(name, definition(files, '[](' + signature)))
    library = (ACT / 'library/LibraryPhysical.cpp').read_text()
    settings = ACT / 'settings'
    storage = (settings / 'TextSettingsStorage.cpp').read_text()
    # Only these two operations own the widget. Leave preview layout and painting out.
    parts.extend([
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
        for op, event in [('onSelectCallback = nullptr', 'clear callback'),
                          ('onSelectCallback = std::move(onSelect)', 'take callback'),
                          ('std::destroy_at(slot)', 'destroy settings'),
                          ('std::destroy_at(widget)', 'destroy files'),
                          ('std::destroy_at(static_cast<FontManifestReader*>(reader))', 'destroy reader')]:
            code = code.replace(op + ';', f'(puts("{event}"), {op});')
        files[key] = code
    return files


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
