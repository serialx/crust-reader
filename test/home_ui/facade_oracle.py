"""Compile production facade routes with deterministic platform/resource leaves."""
from pathlib import Path
import os
import subprocess
import sys
import tempfile
import unittest

from input_oracle import method

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
SOURCE = Path(os.environ.get('XP_REJECTION_SOURCE_ROOT', ROOT))


def extracted(path, signatures):
    source = (SOURCE / path).read_text()
    return '\n'.join(method(source, signature) for signature in signatures)


def run_cpp(source, reject=False, extra=()):
    archive = Path(os.environ.get('XP_FFI_HOST_ARCHIVE', ROOT / 'rust/target/release/libxp_ffi.a'))
    # Compile inside the private folder so ccache sees the same relative source path.
    with tempfile.TemporaryDirectory(dir=Path.cwd()) as directory:
        out = Path(directory)
        (out / 'probe.cpp').write_text(source)
        subprocess.run([sys.executable, ROOT / 'test/host_cxx.py', 'c++', '-std=c++20', '-DXP_SD_FONT_CATALOG', '-pthread', '-UNDEBUG', '-fsanitize=address,undefined',
                        '-I' + str(ROOT / 'rust/crates/xp-ffi/include'), 'probe.cpp', *extra,
                        str(ROOT / 'test/cmake/xp_ffi_host.cpp'), str(archive.absolute()), '-o', str(out / 'probe')], cwd=out, check=True)
        result = subprocess.run([str(out / 'probe')], capture_output=True, timeout=15)
        if reject:
            assert result.returncode != 0, 'deliberate regression passed'
        elif result.returncode:
            raise AssertionError(result.stderr.decode())


class FacadeRoutes(unittest.TestCase):
    def test_library_entry_requests_one_paint(self):
        app = 'rust/crates/xp-ffi/src/app/'
        source = (HERE / 'library_entry.rs').read_text()
        source += extracted(app + 'mod.rs', ['fn request_update()'])
        source = source.replace('// APP_METHODS', extracted(app + 'mod.rs', [
            'fn request(&self, immediate:', 'fn flush_update(&self)']))
        source = source.replace('// SCREEN_METHODS', extracted(app + 'library_list/session.rs', [
            'fn enter(&self,', 'fn finish(&self,', 'fn suppress(&self,']))
        with tempfile.TemporaryDirectory() as directory:
            probe = Path(directory) / 'entry'
            subprocess.run(['rustc', '--edition=2021', '-', '-o', probe],
                           input=source, text=True, check=True)
            subprocess.run([probe], check=True)

    def test_library_resource_lifetime(self):
        source = (HERE / 'facade_library.cpp').read_text()
        header = (ROOT / 'test/home_ui/native_library.h').read_text()
        start = header.index('  StaticSemaphore_t resourceMutexStorage')
        end = header.index('  int listCount(', start)
        source = source.replace('// RESOURCE_LOCK', header[start:end])
        source += extracted('test/home_ui/native_library.inc', [
            'bool LibraryListActivity::event(', 'void LibraryListActivity::rustPublished()',
            'void LibraryListActivity::applyFilter()',
            'void LibraryListActivity::applyRustEffect(',
            'void LibraryListActivity::openSearch()', 'bool LibraryListActivity::collapseGroups(',
            'void LibraryListActivity::expandGroup(', 'const char* LibraryListActivity::headerTitle()',
            'bool LibraryListActivity::buildRustScene(', 'bool LibraryListActivity::buildRows('])
        source += (HERE / 'facade_library_cases.cpp').read_text()
        run_cpp(source)
        run_cpp(source.replace('ResourceLock lock(*this);', 'RenderLock lock(*this);'), reject=True)
        run_cpp(source.replace('ResourceLock resourcesLock(*this);', ''), reject=True)
        run_cpp(source.replace('resourcesChanged, &frame.hits', 'false, &frame.hits'), reject=True)
        run_cpp(source.replace('  groupCount = 0;',
                               "  groupCount = 0; std::string(2000, 'x').swap(frame.headerSearchTitle);"),
                reject=True)

    def test_files_dispatch(self):
        device = (SOURCE / 'rust/crates/xp-ffi/src/app/files/device.rs').read_text()
        popup = method(method(device, 'fn input(&self,'), 'Err(input_response) =>')
        source = (HERE / 'files_dispatch.rs').read_text().replace(
            '// POPUP', popup.split('=>', 1)[1]).replace(
            '// RETURNED', method(device, 'fn returned(&self,'))
        with tempfile.TemporaryDirectory() as directory:
            probe = Path(directory) / 'dispatch'
            for before, after in [(None, None), ('chosen.replace(-1)', 'chosen.get()'),
                                  ('drop(guard);', 'let _ = &guard;')]:
                code = source if before is None else source.replace(before, after)
                subprocess.run(['rustc', '--edition=2021', '-', '-o', probe],
                               input=code, text=True, check=True)
                result = subprocess.run([probe], capture_output=True, text=True)
                self.assertEqual(result.returncode, 0 if before is None else 101, result.stderr)

    def test_popup_open(self):
        source = (HERE / 'facade_file.cpp').read_text()
        popup = (ROOT / 'src/components/OptionPopup.h').read_text()
        methods = '\n'.join(method(popup, signature) for signature in [
            'void show(const char* titleStr, const char* const* options',
            'void show(const char* titleStr, const char* headlineStr',
            'bool handleButtons(', 'void confirmSelection(', 'void activate('])
        source = source.replace('// POPUP_METHODS', methods)
        browser = 'test/home_ui/native_files.inc'
        limit = next(line for line in (SOURCE / browser).read_text().splitlines()
                     if line.startswith('constexpr size_t NAME_BUFFER_SIZE ='))
        basis = (HERE / 'file_actions.cpp').read_text()
        basis += '\nnamespace FsHelpers {\n' + extracted('lib/FsHelpers/FsHelpers.cpp', [
            'std::string extractFolderPath(', 'bool isSafePathComponent(']) + '}\n'
        basis += extracted('test/home1/frozen/BookCacheUtils.cpp', ['static bool removeFileAndCache(', 'bool removeBookFile('])
        source = source.replace('// FILE_ACTIONS', limit + '\n' + basis)
        source += extracted(browser, [
            'std::string getFileExtension(const std::string& filename) {',
            'bool FileBrowserActivity::removeDirFile(', 'void FileBrowserActivity::deleteSelected(',
            'void FileBrowserActivity::startRename(', 'void FileBrowserActivity::renameSelectedFile(',
            'void FileBrowserActivity::loaded(', 'size_t FileBrowserActivity::findEntry(',
            'void FileBrowserActivity::activateSelected()', 'void FileBrowserActivity::showEntryActions()',
            'XpUiFileFacts FileBrowserActivity::facts(', 'void FileBrowserActivity::loop()',
            'XpUiInterest FileBrowserActivity::rustInterest(', 'XpUiEffect FileBrowserActivity::updateRust('])
        source += (HERE / 'file_action_cases.cpp').read_text()
        source += (HERE / 'facade_file_cases.cpp').read_text()
        extra = ['-DXP_APP_TEST', '-I' + str(ROOT / 'test/sdfont_legacy/abi'), '-I' + str(ROOT / 'src/activities'), '-I' + str(ROOT / 'lib/Utf8'), str(ROOT / 'lib/Utf8/Utf8.cpp')]
        run_cpp(source, extra=extra)
        run_cpp(source.replace('effect = xp_ui_file_activate(&state, &f);',
                               'XpUiInput input{}; input.released = XP_UI_CONFIRM; '
                               'effect = xp_ui_file_update(&state, &input, &f).effect;'), reject=True, extra=extra)
        fresh = source.replace('const auto f = facts(state.list.selected);',
                               'auto f = facts(state.list.selected); f.long_confirm = f.long_touch = 0;')
        run_cpp(fresh.replace('effect = xp_ui_file_activate(&state, &f);',
                              'XpUiInput input{}; input.released = XP_UI_CONFIRM; '
                              'effect = xp_ui_file_update(&state, &input, &f).effect;'), reject=True, extra=extra)


if __name__ == '__main__':
    unittest.main()
