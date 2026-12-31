"""Home input and pop delivery through production Rust and frozen native callbacks."""
from pathlib import Path
import hashlib
import json
import signal
import subprocess
import sys
import tempfile
from input_oracle import method

ROOT = Path(__file__).resolve().parents[2]
manager = (ROOT / 'test/ui_runtime/native_oracle/ActivityManager.cpp.txt').read_text()
source = (Path(__file__).with_suffix('.cpp')).read_text()
for marker, signature in [('WITH_RESULT', '[](void* activity, XpAppResultSink sink'),
                          ('DELIVERY', '[](void* parent, const void* result)')]:
    source = source.replace('// ' + marker, method(manager, signature))
ownership = (ROOT / 'test/ui_runtime/native_oracle/OwnedLegacyActivity.h.txt').read_text()
source = source.replace('// LEGACY_OWNER', ownership[ownership.index('struct OwnedLegacyActivity {'):])
# app-test keeps the legacy factory as a path-copy observer. The shipping
# owner is exercised by the Files session and device comparison.
source = source.replace('// FACTORY', """[](const XpAppLaunch* launch) -> void* {
  auto& renderer = activityManager.renderer;
  auto& input = activityManager.mappedInput;
  const auto create = [&]() -> std::unique_ptr<Activity> {
    switch (launch->kind) {
      case XP_APP_OPDS: {
        const auto& servers = OPDS_STORE.getServers();
        if (launch->value.opds_server >= servers.size()) return nullptr;
        if (launch->from_opds)
          return std::make_unique<OpdsBookBrowserActivity>(renderer, input, servers[launch->value.opds_server]);
        return makeUniqueNoThrow<OpdsBookBrowserActivity>(renderer, input, servers[launch->value.opds_server]);
      }
      case XP_APP_FILE_TRANSFER:
        return makeUniqueNoThrow<CrossPointWebServerActivity>(renderer, input, launch->value.transfer_join_network != 0);
      case XP_APP_FILES:
        return makeUniqueNoThrow<FileBrowserActivity>(renderer, input, owned(launch->value.file_path));
      case XP_APP_BITMAP:
        return makeUniqueNoThrow<BmpViewerActivity>(renderer, input, owned(launch->value.bitmap_path));
      case XP_APP_LIBRARY:
        return makeUniqueNoThrow<LibraryListActivity>(renderer, input);
      case XP_APP_OPDS_PICKER:
        return makeUniqueNoThrow<OpdsServerListActivity>(renderer, input, true);
      case XP_APP_PLUGINS:
        return makeUniqueNoThrow<PluginCatalogActivity>(renderer, input, true);
      default: return nullptr;
    }
  };
  return ownLegacy(create()).release();
}""")
source = source.replace('// FILE_CONSTRUCTOR', method((ROOT/'test/home_ui/native_files.inc').read_text(), 'FileBrowserActivity::FileBrowserActivity('))
keyboard = (ROOT/'test/ui_runtime/native_oracle/KeyboardEntryActivity.cpp.txt').read_text()
projection = method(keyboard, 'void xp_keyboard_deliver(')
check = r"""
static void keyboardProjectionWitness(bool fail) {
  static std::string expected(512, 'k');
  static bool received = false;
  XpAppLegacy legacy{};
  legacy.deliver_result = [](void*, const void* value) {
    const auto& result = *static_cast<const ActivityResult*>(value);
    if (result.isCancelled) {
      assert(std::holds_alternative<std::monostate>(result.data));
    } else {
      const auto& text = std::get<KeyboardResult>(result.data).text;
      assert(text == expected);
      if (!text.empty()) assert(text.data() != expected.data());
    }
    received = true;
  };
  keyboardAllocations = 0;
  denyNative = fail;
  xp_keyboard_deliver(&legacy, nullptr, {reinterpret_cast<const uint8_t*>(expected.data()), expected.size()}, 0);
  assert(keyboardAllocations == 1);
  assert(received);
  expected.clear(); received = false; keyboardAllocations = 0;
  xp_keyboard_deliver(&legacy, nullptr, {nullptr, 0}, 0); assert(received);
  received = false;
  xp_keyboard_deliver(&legacy, nullptr, {nullptr, 0}, 1); assert(received);
  assert(keyboardAllocations == 0);
}
"""
source = source.replace('void* operator new(size_t bytes) {',
    'size_t keyboardAllocations = 0;\nvoid* operator new(size_t bytes) {\n  ++keyboardAllocations;')
source = source.replace('int main(int argc, char** argv) {',
    'extern "C" {\n'+projection+'\n}\n'+check+'\nint main(int argc, char** argv) {\n  keyboardProjectionWitness(argc > 1 && std::strcmp(argv[1], "keyboard-result-oom") == 0);')
with tempfile.TemporaryDirectory() as tmp:
    out=Path(tmp); (out/'bridge.cpp').write_text(source)
    def compile_bridge(name, override=None):
        executable = out / name
        subprocess.run(['c++','-std=c++20','-DXP_APP_TEST', '-DXP_SD_FONT_CATALOG', '-I', str(ROOT / 'test/sdfont_legacy/abi'),'-pthread','-UNDEBUG','-DXP_FFI_HOST_FAULT_INJECTION',
                        *(['-I'+str(override)] if override is not None else []),
                        '-I'+str(ROOT/'src/activities'), '-I'+str(ROOT/'test/ui_runtime'),
                        '-I'+str(ROOT/'rust/crates/xp-ffi/include'),str(out/'bridge.cpp'),
                        str(ROOT/'test/cmake/xp_ffi_host.cpp'),sys.argv[1],'-o',str(executable)],check=True)
        return executable

    compile_bridge('bridge')
    if sys.argv[2]=='results':
        import return_draw
        return_draw.check()
        subprocess.run([str(out/'bridge'), 'screenshot'], check=True)
        failed_copy = subprocess.run([str(out/'bridge'), 'keyboard-result-oom'], stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        assert failed_copy.returncode == -signal.SIGABRT, failed_copy.returncode
        print('keyboard projection: one nonempty copy, empty/cancel zero copies, denied copy aborts', flush=True)
        subprocess.run([str(out/'bridge')],check=True)
        header_path = ROOT / 'src/activities/ActivityResultView.h'
        production = header_path.read_bytes()
        mutations = [
            ('clipping-end-offset', b'value.endOffset,', b'value.startOffset,',
             b'view.value.clipping.end_offset == value.endOffset'),
            ('progress-offset-presence', b'value.hasSavedProgress, value.hasVisibleTextOffset',
             b'value.hasSavedProgress, false',
             b'view.value.progress.has_offset == value.hasVisibleTextOffset'),
        ]
        try:
            for name, before, after, assertion in mutations:
                assert production.count(before) == 1, (name, 'mutation site must match once')
                changed = production.replace(before, after, 1)
                override = out / name
                override.mkdir()
                (override / header_path.name).write_bytes(changed)
                executable = compile_bridge(name + '-bridge', override)
                result = subprocess.run([str(executable)], stdout=subprocess.PIPE, stderr=subprocess.PIPE)
                assert result.returncode == -signal.SIGABRT, (name, result.returncode, result.stderr)
                assert assertion in result.stderr, (name, 'failure did not come from the typed payload check', result.stderr)
                print(json.dumps({
                    'test_name': 'app_result_slots', 'mutant': name, 'replacement_count': 1,
                    'source': str(header_path.relative_to(ROOT)),
                    'original_source_sha256': hashlib.sha256(production).hexdigest(),
                    'mutant_source_sha256': hashlib.sha256(changed).hexdigest(),
                    'returncode': result.returncode,
                    'assertion': assertion.decode(),
                    'stderr_sha256': hashlib.sha256(result.stderr).hexdigest(),
                }), flush=True)
        finally:
            assert header_path.read_bytes() == production, 'production result-view header changed'
        print('app_result_slots: all 13 typed variants with cancelled false/true; two production header mutants rejected')
    else:
        subprocess.run([str(out/'bridge'), 'files-launch'], check=True)
        subprocess.run([str(out/'bridge'), 'opds-selection'], check=True)
        denied = subprocess.run([str(out/'bridge'), 'opds-selection', 'fail-picker'], capture_output=True)
        assert denied.returncode == -signal.SIGABRT, denied.returncode
        cases=0
        for grid in [0,1]:
            for books in [0,1]:
                for plugins in [0,1]:
                    for servers in [0,1,2]:
                        for menu in [1,2,3,4,5]:
                            if menu==3 and not(plugins or servers): continue
                            for touch in [0,1]:
                                args=[grid,books,plugins,servers,menu,touch]
                                subprocess.run([str(out/'bridge'),'factory',*map(str,args)],check=True)
                                cases+=1
        print(f'{cases} Home factory paths passed')
