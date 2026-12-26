"""Exercise the shipping settings leaves and Rust consumers with one live settings record."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile

from test_popup_resource import definition, native_leaf

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(ROOT / 'test'))
from settings_table import run as board

FFI = ROOT / 'rust/crates/xp-ffi'
APP = FFI / 'src/app'
READER = APP / 'epub'


def native_bindings():
    native = (ROOT / 'src/activities/reader/RustEpubResources.cpp').read_text()
    fields = ('snapshot', 'render_spec', 'orientation', 'font_size', 'line_spacing',
              'alignment', 'focus_reading', 'inversion', 'ble_enabled')
    frozen = (HERE / 'reader_settings_native.inc').read_text()
    for field in fields:
        name = 'settings_' + field
        assert native_leaf(native, name).split() == native_leaf(frozen, name).split(), name
    return (definition(native, 'XpAppText text(const char* value)') +
            '\n' + frozen)


def rust_bindings():
    abi = (READER / 'abi.rs').read_text()
    control = (FFI.parent / 'xp-core/src/sdfont/control.rs').read_text()
    settings = (READER / 'settings.rs').read_text()
    app = (APP / 'definition.rs').read_text()
    definition_input = definition(app, 'pub(super) fn definition_input(')
    # Stop at the child call. Keep both early returns and the input mapping.
    input_body = board.between(definition_input, '{', 'let child = unsafe')
    return '\n'.join([
        'mod abi { use super::Text as XpAppText;',
        definition((APP / 'abi.rs').read_text(), 'pub struct LegacyFacts {'),
        '#[repr(C)]', definition(abi, 'pub struct XpEpubSettings {'),
        '#[repr(C)]', definition(abi, 'pub struct XpEpubRenderSpec {'),
        'pub struct XpEpubLeaves {',
        board.between(abi, '    pub settings_snapshot:', '    pub settings_orientation:'),
        'pub settings_orientation: unsafe extern "C" fn(u8),',
        'pub settings_ble_enabled: unsafe extern "C" fn(u8),',
        'pub fonts_ensure_loaded: unsafe extern "C" fn(),',
        'pub render_orientation: unsafe extern "C" fn(u8), } }',
        '#[repr(C)] #[derive(Clone, Copy)]', definition((APP / 'abi.rs').read_text(), 'pub struct Text {'),
        'impl Text {', definition((APP / 'result.rs').read_text(), 'pub unsafe fn bytes<'), '}',
        'mod xp_core { pub mod sdfont { pub mod control {',
        definition(control, 'pub fn snap('), definition(control, 'pub fn reader_font('), '} } }',
        'pub mod settings { pub mod save { extern "C" { pub fn save(); } }',
        definition((FFI / 'src/settings.rs').read_text(), 'pub extern "C" fn xp_setting_line_compression('), '}',
        'mod xp_ui { pub mod reader { pub mod input { #[derive(Default)]',
        definition((FFI.parent / 'xp-ui/src/reader/input.rs').read_text(), 'pub struct Config {'), '} } }',
        definition(app, 'pub(super) fn facts()'),
        'impl App { fn input(&self, home_gesture: bool, light_panel_gesture: bool)',
        input_body, 'unsafe { touch_input(touch.touch_controls, touch.next_gesture, touch.prev_gesture) } } }',
        'impl XpEpubLeaves {',
        definition((READER / 'fonts.rs').read_text(), 'pub(super) unsafe fn settings('),
        definition((READER / 'ports.rs').read_text(), 'pub(super) unsafe fn settings_render_spec('), '}',
        'impl Reader {',
        definition((READER / 'overlay.rs').read_text(), 'pub(super) fn apply_initial_orientation('),
        definition((READER / 'book.rs').read_text(), 'pub(super) fn settings('),
        definition(settings, 'pub(super) unsafe fn save_settings('),
        definition(settings, 'pub(super) fn apply_orientation('),
        definition(settings, 'pub(super) fn apply_text_settings('),
        definition((READER / 'menu_more.rs').read_text(), 'fn toggle_menu_bluetooth('), '}',
    ])


def main():
    with tempfile.TemporaryDirectory() as directory:
        build = Path(directory)
        include = board.prepare(build)
        live = board.live_board(include)
        (build / 'reader_leaves.inc').write_text(native_bindings())
        (build / 'methods.rs').write_text(rust_bindings())
        archive = build / 'reader.a'
        for catalog, families in [(True, ['default', 'x4pro']), (False, ['default'])]:
            features = ['--cfg', 'feature="sd-font-catalog"'] if catalog else []
            subprocess.run(['rustc', '--edition=2021', '--crate-type=staticlib', *features,
                            HERE / 'reader_records.rs', '-o', archive], check=True,
                           env=dict(os.environ, OUT_DIR=str(build)))
            for family in families:
                flags = board.flags(include, family)
                if not catalog:
                    flags.remove('-DXP_SD_FONT_CATALOG')
                subprocess.run([*board.cxx_command(), f'-I{live}', f'-I{build}', f'-I{FFI / "include"}',
                                *flags, '-UNDEBUG', '-fsanitize=address,undefined', '-fno-sanitize-recover=all',
                                HERE / 'reader_records.cpp', archive, '-o', build / 'records'], check=True)
                subprocess.run([build / 'records'], check=True)


if __name__ == '__main__':
    main()
