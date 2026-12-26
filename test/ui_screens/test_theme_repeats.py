"""Fail when a dropped theme case would no longer repeat the case that stands for it."""
import copy
import json
import re
import unittest

import select_cases
import themes
from capture import HERE
from contracts import declared_cases, expected_contract

ROOT = HERE.parents[1]
SOURCES = ('src', 'lib', 'rust/crates')
RAW = re.compile(r'\b(?:uiTheme|ui_theme|COVER_GRID|hasCoverGridHome|supportsCoverGrid|installed_theme::styles|coverGrid)\b')
# Every line that reads or maps the stored theme. On a C3 each of them must treat an
# injected 4 like 1, or belong to the settings table and the picker (table.rs).
READERS = {
    'src/CrossPointSettings.h': [
        'enum UI_THEME { CLASSIC = 0, LYRA = 1, LYRA_3_COVERS = 2, ROUNDEDRAFF = 3, COVER_GRID = 4 };',
        'uint8_t uiTheme = LYRA;'],
    'src/SettingsBoard.cpp': [
        'UITheme::supportsCoverGrid(),'],
    'rust/crates/xp-ffi/include/xp_settings_table.h': [
        'X(uiTheme, 115, 1)                       \\'],
    'rust/crates/xp-ffi/src/app/settings/section/rows.rs': [
        'at::uiTheme => Field::Theme,'],
    'rust/crates/xp-ui/src/settings/table.rs': [
        'pub const COVER_GRID: Fact = 4;',
        'Kind::Theme(labels) => labels.len() as u8 - u8::from(!board.has(COVER_GRID)),',
        'row(c"uiTheme", STR_UI_THEME, DISPLAY, uiTheme, Kind::Theme(&['],
    'rust/crates/xp-ui/src/settings/table/record.rs': [
        'uiTheme 115 1'],
    'rust/crates/xp-ui/tests/settings_table.rs': [
        '("COVER_GRID", fact::COVER_GRID),'],
    'src/activities/RustAppResources.cpp': [
        'static_cast<uint8_t>(UITheme::getInstance().hasCoverGridHome())};'],
    'src/activities/reader/XtcPhysical.cpp': [
        'layout.hint_font = SETTINGS.uiTheme == CrossPointSettings::CLASSIC ? UI_10_FONT_ID : SMALL_FONT_ID;',
        'switch (static_cast<CrossPointSettings::UI_THEME>(SETTINGS.uiTheme)) {',
        'case CrossPointSettings::COVER_GRID:'],
    'src/activities/settings/RustSettingsDrawing.cpp': [
        'UITheme::getInstance().changeTheme(static_cast<CrossPointSettings::UI_THEME>(SETTINGS.uiTheme));'],
    'src/activities/util/KeyboardEntryActivity.cpp': [
        'extern "C" bool xp_keyboard_rounded() { return SETTINGS.uiTheme == CrossPointSettings::ROUNDEDRAFF; }'],
    'src/components/UITheme.cpp': [
        'auto themeType = static_cast<CrossPointSettings::UI_THEME>(SETTINGS.uiTheme);',
        'auto themeType = static_cast<CrossPointSettings::UI_THEME>(SETTINGS.uiTheme);',
        'bool UITheme::supportsCoverGrid() { return HalMemory::getPsramHeap().totalBytes > 0; }',
        'bool UITheme::hasCoverGridHome() { return SETTINGS.uiTheme == installed_theme::coverGrid && supportsCoverGrid(); }',
        'if (type == installed_theme::coverGrid) supportsCoverGrid();',
        'if (stored >= std::size(installed_theme::styles)) {',
        'switch (installed_theme::styles[stored]) {'],
    'src/components/themes/Installed.h': [
        'inline constexpr uint8_t coverGrid = 4;'],
    'src/components/UITheme.h': [
        'static bool supportsCoverGrid();',
        'static bool hasCoverGridHome();'],
}


def sources():
    for top in SOURCES:
        for path in sorted((ROOT / top).rglob('*')):
            if path.suffix in ('.cpp', '.h', '.hpp', '.c', '.cc', '.inc', '.rs') and path.is_file():
                yield path.relative_to(ROOT).as_posix(), path.read_text(errors='replace')


def readers(files):
    result = {}
    for name, text in files:
        if RAW.search(text):
            lines = [line.strip() for line in text.splitlines()
                     if RAW.search(line) and not line.lstrip().startswith('//')]
            if lines:
                result[name] = lines
    return result


def shared_arm(text):
    """The switch labels that run the same code as COVER_GRID."""
    arms = re.findall(r'((?:\s*case [\w:]+:)+)', text)
    arm, = [a for a in arms if 'COVER_GRID' in a]
    return set(re.findall(r'(\w+):(?=\s|$)', arm))


def grid_style(header):
    # Also checked against the Rust writer in ui_settings_theme_selection.
    row, = re.findall(r'uint8_t styles\[\] = \{([0-9, ]+)\};', header)
    values = list(map(int, row.split(',')))
    return values[4] == values[1] == 1


class RepeatTests(unittest.TestCase):
    def setUp(self):
        self.suite = json.loads((HERE / 'screens.json').read_text())

    def test_firmware_reads_an_injected_grid_like_lyra(self):
        files = dict(sources())
        self.assertEqual(readers(files.items()), READERS,
                         'A reader of the stored theme changed. Capture the affected families with --themes 1 4, '
                         'compare each -t4 case with its -t1 case, then update GRID_AS_LYRA and READERS.')
        self.assertIn('LYRA', shared_arm(files['src/activities/reader/XtcPhysical.cpp']))
        view = files['src/components/themes/Installed.h']
        self.assertTrue(grid_style(view))
        self.assertFalse(grid_style(view.replace('2, 3, 1};', '2, 3, 3};')))
        self.assertEqual(themes.DEFAULT, 1)

    def test_new_or_moved_reader_is_a_difference(self):
        files = dict(sources())
        name = 'src/activities/reader/XtcPhysical.cpp'
        added = dict(files, **{'rust/crates/xp-ffi/src/app/new.rs': 'if settings.ui_theme == 4 { grid() }'})
        self.assertNotEqual(readers(added.items()), READERS)
        moved = files[name].replace('    case CrossPointSettings::COVER_GRID:\n', '').replace(
            '    case CrossPointSettings::ROUNDEDRAFF:\n',
            '    case CrossPointSettings::COVER_GRID:\n    case CrossPointSettings::ROUNDEDRAFF:\n')
        self.assertNotIn('LYRA', shared_arm(moved))
        default = files['src/CrossPointSettings.h'].replace('uint8_t uiTheme = LYRA;', 'uint8_t uiTheme = CLASSIC;')
        self.assertNotEqual(readers(dict(files, **{'src/CrossPointSettings.h': default}).items()), READERS)

    def contract(self, group):
        """The staged card and the steps, with the default theme written out and names removed."""
        machine = group.get('machines', ['x3'])[0]
        # Inverted cases never carry the long start watch, which only the stand-in can have.
        value = expected_contract(self.suite, group, machine, 0, 1)
        value.pop('theme', None)
        value['configs']['settings.json'].setdefault('uiTheme', themes.DEFAULT)
        for item in value['staged']:
            if item['source'] == 'config/settings.json':
                item.pop('sha256')
        value['inputs'].pop('config/settings.json')
        return json.loads(json.dumps(value).replace(group['id'], 'GROUP'))

    def check(self, requested, kept):
        runs = {themes.run_key(g): g for g in kept}
        dropped = 0
        for group in requested:
            stand_in = runs[themes.run_key(group)]
            if (stand_in['id'], stand_in.get('theme')) == (group['id'], group.get('theme')):
                continue
            dropped += 1
            with self.subTest(group=group['id'], theme=group['theme']):
                grid = group['theme'] == 4 and stand_in.get('theme') != 4
                # The stand-in carries the theme probes of the case it replaces.
                self.assertEqual(themes.initial(stand_in), themes.DEFAULT if grid else group['theme'])
                expected = self.contract(group)
                if grid:
                    self.assertIn(group['id'], themes.GRID_AS_LYRA)
                    expected['configs']['settings.json']['uiTheme'] = themes.DEFAULT
                self.assertEqual(self.contract(stand_in), expected)
        return dropped

    def test_every_dropped_case_has_a_probed_stand_in_with_the_same_card_and_steps(self):
        sample = list(themes.declared(self.suite))
        self.assertEqual(self.check(sample, themes.variants(self.suite)), 10)
        wide = sample + [g for g in themes.declared(self.suite, range(5)) if g['id'] in themes.EXPANDED]
        kept = themes.distinct(wide)
        self.assertGreater(self.check(wide, kept), 40)
        planned = {name for names in select_cases.inventory().values() for name in names if '/' not in name}
        names = {themes.case_name(g, m, o, d) for g in kept for m in g.get('machines', ['x3', 'x4'])
                 for o in range(4 if g.get('rotates') else 1) for d in (0, 1)}
        self.assertEqual(planned, names | {'x3-o0-d0-transfer-t4'})

    def test_a_case_that_differs_is_kept(self):
        plain = next(g for g in self.suite['groups'] if g['id'] == 'files')
        repeat = dict(plain, theme=1, settings={**plain.get('settings', {}), 'uiTheme': 1})
        self.assertEqual(themes.distinct([repeat, plain]), [plain])
        other = copy.deepcopy(repeat)
        other['screens'][0]['steps'].append('press:down')
        for changed in (other, dict(repeat, fixture='empty'), dict(repeat, input_quiet_ms=0),
                        dict(repeat, settings=dict(repeat['settings'], fontSize=12)),
                        dict(repeat, theme=2, settings=dict(repeat['settings'], uiTheme=2))):
            self.assertEqual(themes.distinct([plain, changed]), [plain, changed])
        # The settings list shows the stored value, so Grid stays a case of its own there.
        display = next(g for g in self.suite['groups'] if g['id'] == 'display')
        grid = dict(display, theme=4, settings={**display.get('settings', {}), 'uiTheme': 4})
        self.assertEqual(themes.distinct([display, grid]), [display, grid])

    def test_explicit_themes_keep_every_requested_case(self):
        cases = declared_cases(self.suite, {'groups': ['reader'], 'themes': [1, 4], 'machines': ['x3']})
        self.assertEqual(len(cases), 16)


if __name__ == '__main__':
    unittest.main()
