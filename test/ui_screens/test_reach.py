"""Keep the selector's host-only exclusions independent of the build and capture inputs."""
from configparser import ConfigParser
import json
import posixpath
from pathlib import Path
import re
import unittest
from unittest.mock import patch

import select_cases as plan

ROOT = plan.HERE.parents[1]
COVERAGE = json.loads((plan.HERE / 'coverage.json').read_text())
STEP = json.loads(plan.core_set.CORE.read_text())['step']


class ReachTests(unittest.TestCase):
    def test_host_lane_document_has_the_empty_plan(self):
        changed = {'test/host-test-lanes.md'}
        mapped = [plan.mapped_groups(COVERAGE)]
        self.assertEqual(plan.select(changed, mapped, STEP), plan.select(set(), mapped, STEP))

    def test_excluded_inputs_still_get_the_fixed_plan(self):
        paths = {'AGENTS.md', '.agents/rules/testing-debugging.md', 'docs/crust-differences.md',
                 'rust/test/xp-ffi/tests/model_cell.rs',
                 'test/stack_routes/linked.py', 'test/replay_ownership/h10/probe.rs',
                 'test/ui_network/usb_effects.rs', 'scripts/rust_ports/policy.txt',
                 'scripts/rust_ports/ports.lock', 'scripts/rust_size.py', 'scripts/gate.py',
                 'scripts/board_sizes.py', 'scripts/board_sizes.tsv', 'scripts/check_board_features.py',
                 'test/files1/probe.rs', 'test/files_border/check.py', 'test/settings_border/kernels.tsv',
                 'test/family_border.py', 'scripts/idiom_ratchet.py', 'scripts/idiom.lock',
                 'test/test_board_features.py', 'test/test_firmware_size.py',
                 'scripts/pio_check.py', 'scripts/check_cached_build.py', 'test/no_crash_report.py',
                 'test/test_build_cost_tools.py', 'test/ui_screens/network_heap.py',
                 'test/ui_screens/test_network_heap.py', 'test/ui_screens/core_set.py',
                 'test/ui_screens/core_set.json', 'test/ui_screens/test_core_set.py',
                 'test/ui_screens/batch_proof.py', 'test/ui_screens/test_batch_proof.py',
                 'test/ui_screens/test_settled.py'}
        self.assertTrue(all(map(plan.host_only, paths)))
        result = plan.select(paths, [plan.mapped_groups(COVERAGE)], STEP)
        self.assertEqual(result, plan.select(set(), [{}, {}], STEP))
        # A real map always takes precedence over the exclusion list.
        _, reason, _, _ = plan.select(paths, [{'AGENTS.md': ['obsolete']}], STEP)
        self.assertIn('unavailable group', reason)

    def test_rust_test_module_and_child(self):
        paths = {'rust/crates/xp-ffi/src/app/files/tests.rs',
                 'rust/crates/xp-ffi/src/app/files/tests/presenter.rs'}
        maps = [plan.mapped_groups(COVERAGE)]
        self.assertEqual(plan.select(paths, maps, STEP), plan.select(set(), maps, STEP))
        # The translation scan sees this module even though Cargo does not.
        self.assertFalse(plan.rust_test('rust/crates/xp-ui/src/utility/tests.rs', (None,)))

    def test_rust_exclusion_checks_both_revisions(self):
        path = 'rust/crates/example/src/tests.rs'
        owner = '#[cfg(test)]\nmod tests;'
        for old, new in [('STR_KEY', ''), ('', 'STR_KEY')]:
            with patch.object(plan, 'rust_source', side_effect=[old, owner, new]):
                self.assertFalse(plan.rust_test(path, ('before', 'after')))
        with patch.object(plan, 'rust_source', side_effect=['', 'mod tests;']):
            self.assertFalse(plan.rust_test(path, ('after',)))

    def test_shared_and_unknown_inputs(self):
        mapped = plan.mapped_groups(COVERAGE)
        for path in ['test/ui_screens/README.md', 'test/ui_screens/firmware/UiOracleEntry.cpp',
                     'test/ui_updates/UiUpdateOracle.cpp', 'test/ui_updates/oracle_flags.py',
                     'test/panel_reference/reference.py', 'test/image_golden/corpus.tar.gz',
                     'test/xtc_diff/generate.py', 'scripts/generate_device_control_fixtures.py',
                     'scripts/gate_store.py', 'scripts/gate_evidence.py', 'test/ui_screens/capture.py',
                     'test/ui_screens/contracts.py', 'test/ui_screens/themes.py', 'test/ui_screens/screens.json',
                     'test/ui_screens/compare.py', 'test/ui_screens/guard_pair.py', 'test/ui_screens/coverage.c',
                     'src/activities/ActivityManager.cpp', 'lib/GfxRenderer/GfxRenderer.h',
                     'rust/crates/xp-ffi/src/app/scene/list.rs', 'scripts/rust_display_features.py',
                     'rust/crates/xp-ui/src/keyboard/owner/tests.rs',
                     'rust/crates/xp-ui/src/network/modes_owner/tests.rs',
                     'rust/crates/xp-ffi/src/app/oracle.rs']:
            with self.subTest(path=path):
                self.assertFalse(plan.host_only(path))
                mode, reason, _, _ = plan.select({path}, [mapped], STEP)
                self.assertEqual(mode, 'core')
                self.assertIn('shared inputs', reason)
        # The compiler cache runs in each firmware build. It stays with the other build scripts.
        for path in ['test/new_suite/main.rs', 'scripts/new.py', 'scripts/compiler_cache.py', 'rust/Cargo.lock', 'src/new.cpp']:
            mode, reason, _, _ = plan.select({path}, [mapped], STEP)
            self.assertEqual(mode, 'core')
            self.assertIn('unknown reach', reason)

    def test_modules_are_independent_and_resolve(self):
        seen = set()
        for module in COVERAGE['modules']:
            with self.subTest(module=module['module']):
                self.assertTrue(module['paths'])
                self.assertRegex(module['reason'], r':\d+')
                self.assertNotEqual(bool(module.get('full')), bool(module.get('groups')))
                for path in module['paths']:
                    self.assertNotIn(path, seen)
                    self.assertFalse(plan.host_only(path))
                    seen.add(path)
                mode, reason, _, _ = plan.select(set(module['paths']), [plan.mapped_groups(COVERAGE)], STEP)
                if module.get('full'):
                    self.assertIn('shared inputs', reason)
                else:
                    self.assertEqual(mode, 'core')
                    self.assertNotIn('unknown reach', reason)

    def test_local_module_supplements_old_maps(self):
        path = 'rust/crates/xp-ffi/src/app/updates/manifest.rs'
        maps = [{'other': ['bookmarks']}, {}, plan.mapped_groups(COVERAGE)]
        _, reason, parts, _ = plan.select({path, 'other'}, maps, STEP)
        self.assertEqual(reason, 'step')
        self.assertFalse(parts['cover'])


# These are host-only references inside otherwise shared source files.
# A second reference or a change to its guard needs a fresh review.
CONDITIONAL = {
    'rust/crates/xp-ffi/src/settings/browser.rs': ('#[cfg(feature = "app-test")]', 'test/settings_store/browser.rs'),
    'rust/crates/xp-ffi/src/settings/recent.rs': ('#[cfg(feature = "app-test")]', 'test/settings_store/recent.rs'),
    'rust/crates/xp-ffi/src/settings/wifi.rs': ('#[cfg(feature = "app-test")]', 'test/settings_store/wifi.rs'),
    'rust/crates/xp-ffi/src/app/epub/book_owner.rs': (
        '#[cfg(feature = "app-test")]', 'test/reader_protection/facade.rs'),
    'rust/crates/xp-ffi/src/app/usb.rs': ('#[cfg(feature = "app-test")]', 'test/ui_network/usb_effects.rs'),
    'rust/crates/xp-ffi/src/app/mod.rs': ('#[cfg(feature = "web-session-test")]', 'test/web_wire/resources.rs'),
    'rust/crates/xp-ffi/include/xp_app.h': (
        '#ifdef XP_APP_TEST\n'
        '  void (*rounded_mask)(XpUiRect rect, uint8_t radius, uint8_t paint);\n'
        '  void (*polygon_draw)(const XpAppPoint* points, uint8_t count, uint8_t paint);',
        'test/ui_runtime/scene_paint_oracle.inc'),
}
TEST_MODULES = {
    'tests.rs': ('lib.rs', 'tests'), 'utility/tests.rs': ('utility/mod.rs', 'tests'),
    'text_settings/tests.rs': ('text_settings/mod.rs', 'tests'), 'boot/tests.rs': ('boot/mod.rs', 'tests'),
    'updates/abi.rs': ('updates/mod.rs', 'abi'), 'updates/tests.rs': ('updates/mod.rs', 'tests'),
}


def check_test_input(path, target):
    if target.startswith('test/') and not plan.needs_reach(target):
        raise ValueError(f'{path} reads unlisted test input {target}')


def check_includes(path, text):
    # Cargo builds a crate's tests/ directory as separate integration tests.
    if re.fullmatch(r'rust/crates/[^/]+/tests/.+\.rs', path):
        return
    if path in CONDITIONAL:
        guard, target = CONDITIONAL[path]
        if text.count(target) != 1 or not re.search(re.escape(guard) + r'\s+[^\n]*' + re.escape(target), text):
            raise ValueError(f'Review conditional input in {path}')
        text = text.replace(target, '')
    # Also inspect file names passed via concat!(env!("CARGO_MANIFEST_DIR"), ...).
    for match in re.finditer(r'(?:#\s*include|include(?:_str|_bytes)?!|#\[path\s*=)([^;\n]*)', text):
        for literal in re.findall(r'["<]([^">]+)[">]', match[1]):
            target = re.sub(r'^(?:/|\.\.?/)+', '', literal)
            relative = posixpath.normpath(posixpath.join(posixpath.dirname(path), literal))
            local = '"' in match[1] and (ROOT / relative).is_file()
            if plan.host_only(target) or (local and plan.host_only(relative)):
                raise ValueError(f'{path} reads excluded input {target}')
            # Skip the new list check for proven test modules. rust/test/ is outside test/.
            if relative.startswith('rust/test/') or plan.rust_test(path, (None,)):
                continue
            if local or (relative.startswith('test/') and literal.startswith('../')):
                check_test_input(path, relative)
            else:
                check_test_input(path, target)


def check_build_inputs(path, text):
    # Also handle adjacent components in Path joins and os.path.join.
    manifest = Path(path).name == 'Cargo.toml'
    if not manifest:
        text = re.sub(r"""['"]\s*[/,]\s*['"]""", '/', text)
    for target in re.findall(r"""['"]((?:\.\.?/)*test(?:/[\w./-]*)?)['"]""", text):
        if manifest:
            target = posixpath.normpath(posixpath.join(path.parent.relative_to(ROOT).as_posix(), target))
        else:
            target = target.lstrip('./')
        check_test_input(path, target if target != 'test' else 'test/')


def check_reader(path, text):
    # Match both "test/stack_routes/foo" and root / "test" / "stack_routes" / name.
    names = plan.HOST_SUITES | {Path(p).name for p in plan.HOST_FILES}
    for name in names:
        if re.search(rf"""["'/]{re.escape(name)}["'/]""", text):
            raise ValueError(f'{path} references excluded input {name}')
    for script in plan.HOST_FILES:
        if re.search(rf'(?:pre|post):{re.escape(script)}(?:\s|$)', text):
            raise ValueError(f'{path} runs {script}')
        if script.endswith('.py') and re.search(rf'\b(?:import|from) (?:scripts\.)?{Path(script).stem}\b', text):
            raise ValueError(f'{path} imports {script}')
    # Error messages point to the guide. Fixture writers create private copies on the test card.
    for line in text.splitlines():
        if '.md' not in line or '.md5(' in line or '.write_text(' in line:
            continue
        if 'docs/contributing/rust.md' in line and ('fail(' in line or 'raise FileNotFoundError(' in line):
            continue
        raise ValueError(f'Review Markdown dependency in {path}: {line}')


class BuildInputTests(unittest.TestCase):
    def test_oracle_hooks_are_isolated(self):
        config = ConfigParser(interpolation=None)
        config.read(ROOT / 'platformio.ini')
        self.assertEqual(config['platformio']['default_envs'], 'default')
        self.assertEqual(config['env:ui_oracle']['extends'], 'env:default')
        for section in config:
            flags = ' '.join(config[section].values())
            for hook in ('CROSSPOINT_UI_ORACLE', 'CROSSPOINT_UPDATE_UI_ORACLE', 'SSD1677_PROBE_DEBUG',
                         'UiOracleEntry.cpp', 'UiUpdateOracle.cpp', 'UiOracleOverride.h', 'oracle_flags.py'):
                self.assertEqual(hook in flags, section == 'env:ui_oracle', (section, hook))
            self.assertNotIn('env:ui_oracle', flags, section)

    def test_rust_test_modules_are_unreachable_in_firmware(self):
        # Check the naming convention itself, even if someone has removed
        # cfg(test). The ratchet walks mod, path overrides and include! from
        # the actual Cargo roots with the union of firmware features.
        from scripts import idiom_ratchet
        production = idiom_ratchet.snapshot()['production']['files']
        self.assertEqual([path for path in production if plan.RUST_TEST.fullmatch(path)], [])
        for path in production:
            check_test_input('Rust production walk', path)

    def test_native_and_rust_includes(self):
        guarded = set()
        for path, (owner, module) in TEST_MODULES.items():
            src = ROOT / 'rust/crates/xp-ui/src'
            self.assertIn('#[cfg(test)]\nmod ' + module + ';', (src / owner).read_text())
            guarded.add(src / path)
        for directory in ['src', 'lib', 'rust/crates', 'test/ui_screens/firmware', 'test/ui_updates/UiUpdateOracle.cpp',
                          *plan.TEST_INPUTS]:
            base = ROOT / directory
            for path in [base] if base.is_file() else base.rglob('*'):
                if path in guarded or path.suffix.lower() not in {'.cpp', '.c', '.cc', '.h', '.hpp', '.inc', '.rs', '.html', '.s'}:
                    continue
                text = path.read_text(errors='replace')
                check_includes(path.relative_to(ROOT).as_posix(), text)

    def test_only_crate_integration_tests_can_read_host_goldens(self):
        line = 'include_str!("../../../../test/ui_settings/theme-facts.golden")'
        check_includes('rust/crates/xp-ui/tests/theme.rs', line)
        with self.assertRaisesRegex(ValueError, 'reads excluded input'):
            check_includes('rust/crates/xp-ui/src/theme.rs', line)

    def test_store_fixtures_require_app_test(self):
        for name in ("browser", "recent", "wifi"):
            path = f'rust/crates/xp-ffi/src/settings/{name}.rs'
            line = f'include!("../../../../../test/settings_store/{name}.rs");'
            check_includes(path, '#[cfg(feature = "app-test")]\n' + line)
            for source in (line, '#[cfg(feature = "app-test")]\n' + line + '\n' + line):
                with self.assertRaisesRegex(ValueError, 'Review conditional input'):
                    check_includes(path, source)

    def test_new_dependency_is_rejected(self):
        for path, line in [
                ('src/util/x.cpp', '#include "../../test/new_folder/x.h"'),
                ('rust/crates/xp-ffi/src/x.rs', '#[path = "../../../../test/new_folder/x.rs"]'),
                ('rust/crates/xp-ffi/src/x.rs', 'include!("../../../../test/new_folder/x.rs")'),
                ('test/sdfont_legacy/x.h', '#include "../new_folder/y.h"')]:
            with self.assertRaisesRegex(ValueError, path + ' reads unlisted test input test/new_folder/'):
                check_includes(path, line)
        with self.assertRaisesRegex(ValueError, 'test/new_folder'):
            check_build_inputs('build', 'open("test/new_folder")')
        for line in ['#include "../test/stack_routes/new.h"', 'include_bytes!("../../docs/new.md")',
                     'include_str!("../../scripts/gate.py")',
                     '#[path = "../../../test/ui_network/new.rs"]', '<!--#include file="../test/boot_ui/page" -->']:
            with self.assertRaises(ValueError):
                check_includes('source', line)
        with self.assertRaises(ValueError):
            check_includes('test/ui_updates/UiUpdateOracle.cpp', '#include "scripted.inc"')
        for line in ['open("test/files1/probe.rs")', 'open("test/stack_routes/linked.py")', 'root.join("docs/new.md")',
                     '(root / "scripts" / "rust_ports" / "policy.txt").read_text()', 'import rust_size',
                     'pre:scripts/gate.py', 'from scripts.gate import slot']:
            with self.assertRaises(ValueError):
                check_reader('build', line)
        with self.assertRaises(ValueError):
            check_includes('rust/crates/xp-ffi/src/app/usb.rs', '#[path = "../../../../../test/ui_network/usb_effects.rs"]')

    def test_cargo_targets(self):
        for manifest in [ROOT / 'rust/Cargo.toml', *(ROOT / 'rust/crates').rglob('Cargo.toml')]:
            section = ''
            for line in manifest.read_text().splitlines():
                if line.startswith('['):
                    section = line
                if not line.startswith('#') and section not in ('[[test]]', '[[example]]'):
                    check_reader(manifest, line)
                    check_build_inputs(manifest, line)

    def test_build_and_fixture_readers(self):
        ini = (ROOT / 'platformio.ini').read_text()
        self.assertEqual(set(re.findall(r'test/[\w./-]+', ini)),
                         plan.ORACLE_INPUTS | {'test/ui_screens/firmware/UiOracleEntry.cpp',
                                               'test/ui_screens/firmware/UiOracleOverride.h'})
        for target in re.findall(r'test/[\w./-]+', ini):
            check_test_input('platformio.ini', target)
        config = ini
        for target in plan.ORACLE_INPUTS:
            config = config.replace(target, '')
        check_reader('PlatformIO', re.sub(r'(?m)^\s*[;#].*$', '', config))
        scripts = set(re.findall(r'(?:pre|post):([\w./-]+\.py)', ini))
        scripts.update(['scripts/branding.py', 'scripts/rust_display_features.py', 'scripts/rust_sysroot.py',
                        'scripts/generate_device_control_fixtures.py', 'test/xtc_diff/generate.py',
                        'lib/EpdFont/scripts/fontconvert_sdcard.py', 'scripts/vendor/rjsmin.py',
                        'scripts/vendor/rcssmin.py', 'scripts/screenshot_chunks.py'])
        readers = [ROOT / path for path in scripts]
        readers.extend(m.with_name('build.rs') for m in (ROOT / 'rust/crates').rglob('Cargo.toml')
                       if m.with_name('build.rs').exists())
        for path in readers:
            text = path.read_text()
            if path.name == 'register_unit_tests_target.py':
                # Only the custom host target points CMake at test/ and build/test.
                for line in ('BUILD_DIR = os.path.join(PROJECT_DIR, "build", "test")',
                             'TEST_SRC_DIR = os.path.join(PROJECT_DIR, "test")'):
                    self.assertEqual(text.count(line), 1)
                    text = text.replace(line, '')
            check_build_inputs(path, text)
        for folder in (plan.HERE, ROOT / 'test/panel_reference'):
            readers.extend(p for p in folder.glob('*.py') if not p.name.startswith('test_')
                           and p.name not in ('select_cases.py', 'core_set.py', 'network_heap.py', 'batch_proof.py'))
        for path in readers:
            self.assertFalse(plan.host_only(path.relative_to(ROOT).as_posix()))
            text = path.read_text()
            if path.name == 'check_rust_ports_build.py':
                self.assertIn('env.Alias("firmware_map"),', text)
                self.assertIn('env.Requires(env.Alias("checkprogsize"), check)', text)
                self.assertIn('env.Depends(\n        check,', text)
                # These six arguments belong to the checker exclusively.
                for name in sorted(plan.HOST_FILES, key=len, reverse=True):
                    if name.startswith('scripts/rust_ports/'):
                        self.assertEqual(text.count(Path(name).name), 1)
                        text = text.replace(Path(name).name, '')
            if path.name == 'receipts.py':
                # The focused runner hashes both helpers, captures declared cases and judges the result.
                for module, calls in [('core_set', ['suite', 'capture_cases', 'suite']),
                                      ('network_heap', ['read', 'is_network', 'Reading', 'judge'])]:
                    self.assertEqual(re.findall(rf'{module}\.(\w+)\(', text), calls)
                    text = text.replace(f'import {module}\n', '', 1)
                    text = text.replace(f"'{module}.py'", '', 1)
            if path == plan.HERE / 'list_replay.py':
                # This runner hooks coverage and judges heap only for its own probes outside the selector.
                for module, calls in [('core_set', ['hook']),
                                      ('network_heap', ['read', 'read', 'judge', 'is_network'])]:
                    self.assertEqual(re.findall(rf'{module}\.(\w+)\(', text), calls)
                    text = text.replace(f'import {module}\n', '', 1)
            if path.name == 'guard_pair.py':
                # It judges heap marks that it already read, and may ask for more runs. No case depends on it.
                self.assertEqual(sorted(re.findall(r'network_heap\.(\w+)', text)), ['is_network', 'judge', 'read', 'report'])
                text = text.replace('import network_heap\n', '')
            if path.name == 'sync_lane.py':
                # Only verify the optional heap recording after the run.
                self.assertEqual(re.findall(r'network_heap\.(\w+)\(', text), ['read'])
                text = text.replace('import network_heap\n', '')
            if path.name == 'settings_pair.py':
                # It asks only whether to judge or record the heap marks of a case. No case depends on it.
                self.assertEqual(re.findall(r'network_heap\.(\w+)', text), ['is_network'])
                text = text.replace('import network_heap\n', '')
            shared_fixtures = {
                'fixtures.py': ('text_golden/fonts/NotoSans_14.cpfont.gz', 'page_image_pin/fixtures/tiny.gif'),
                'font_progress.py': ('text_golden/fonts/NotoSansHebrew_14.cpfont.gz',),
            }
            for name in shared_fixtures.get(path.name, ()):
                self.assertEqual(text.count(name), 1)
                self.assertTrue(plan.shared_harness('test/' + name))
                text = text.replace(name, '')
            if path.name == 'fixtures.py':
                self.assertTrue(plan.shared_harness('test/epubs/test_tables.epub'))
            check_reader(path, text)
        self.assertNotRegex((ROOT / 'scripts/build_rust.py').read_text() + ini,
                            r'app-test|web-session-test|XP_APP_TEST')
