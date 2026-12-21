"""Extract parent status drawing and the live facts leaf."""
from pathlib import Path
import sys

root, out = map(Path, sys.argv[1:])
sys.path.insert(0, str(root / "test"))
from theme_oracle import parent, theme as parent_theme
out.mkdir(parents=True, exist_ok=True)
sys.path.insert(0, str(root / 'test/reader_lifecycle'))
from test_popup_resource import definition, native_leaf

settings = (root / 'src/CrossPointSettings.h').read_text()
parts = ['struct CrossPointSettings {']
for name in ('STATUS_BAR_PROGRESS_BAR', 'STATUS_BAR_TITLE',
             'STATUS_BAR_CLOCK_MODE', 'XTC_STATUS_BAR_MODE'):
    parts.append(definition(settings, 'enum ' + name + ' {') + ';')
parts += [
    definition(settings, 'struct StatusBarSpec {') + ';',
    'uint8_t statusBarTitle = HIDE_TITLE; StatusBarSpec value; StatusBarSpec statusBarSpec() const {return value;} }; inline CrossPointSettings SETTINGS;',
]
(out / 'status_spec.inc').write_text('\n'.join(parts))

source = parent_theme("BaseTheme.cpp")
parts = [source[source.index('constexpr int bookmarkStatusIconWidth'):source.index('}  // namespace')]]
for signature in ('void BaseTheme::drawBatteryOutline(',
                  'void BaseTheme::drawBatteryLightningBolt(',
                  'void BaseTheme::fillBatteryIcon(',
                  'void BaseTheme::paintBatteryFill(',
                  'Rect BaseTheme::drawBatteryLabelAndOutline(',
                  'void BaseTheme::drawBatteryLeft(',
                  'void BaseTheme::drawStatusBar('):
    if signature == 'void BaseTheme::drawStatusBar(':
        declarations = parent("components/PreparedStatusPreview.h")
        parts.append(definition(declarations, 'struct PreparedStatusPreview {') + ';')
        parts.append(source[source.index('struct LiveStatus {'):source.index('}  // namespace', source.index('struct LiveStatus {'))])
    parts.append(definition(source, signature))
parts.append(definition(source, 'void PreparedStatusPreview::paint('))
parts.append(definition(parent_theme("lyra/LyraTheme.cpp"),
                        'void LyraTheme::fillBatteryIcon('))
source = parent("components/UITheme.cpp")
parts.extend(definition(source, signature) for signature in
             ('int UITheme::getStatusBarHeight()', 'int UITheme::getProgressBarHeight()', 'int UITheme::getReaderStatusBarHeight()', 'int UITheme::getStatusBarOffsetY('))
parts.append(definition((root / 'src/components/StatusLayout.h').read_text(), 'inline void captureStatusLayout('))
parts.append('static auto readFacts = ' + native_leaf(
    (root / 'src/activities/reader/RustEpubResources.cpp').read_text(), 'status_facts') + ';')
(out / 'status_native.inc').write_text('\n'.join(parts))
