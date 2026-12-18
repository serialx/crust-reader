#!/usr/bin/env python3
import argparse, os, pathlib, re, subprocess
HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[1]
p = argparse.ArgumentParser()
p.add_argument('--build', type=pathlib.Path, required=True)
p.add_argument('--arduinojson', type=pathlib.Path, required=True)
a = p.parse_args(); a.build.mkdir(parents=True, exist_ok=True)
env = dict(os.environ, CARGO_TARGET_DIR=str(a.build/'rust'))
driver = (ROOT/'rust/crates/xp-ffi/src/app/driver.rs').read_text()
sleep = a.build.resolve()/'sleep.rs'
# Exercise the shipping branch with fixture event and network callbacks.
phase = driver.index('#[repr(u8)]\nenum SleepPhase')
entry = driver[phase:driver.index('}', phase) + 1] + '\n' + driver[driver.index('fn sleep('):driver.index('fn toggle_light(')]
sleep.write_text(entry.replace('super::exchange::sleep', 'exchange::sleep').replace('#[cfg(not(any(test, feature = "app-test")))]', ''))
env['SLEEP_DRIVER'] = str(sleep)
main = (ROOT/'src/main.cpp').read_text()
(a.build/'sleep.inc').write_text(main[main.index('enum class SleepPhase'):main.index('namespace {\nvoid mappedSnapshot')])
subprocess.run(['cargo', 'build', '--features', 'app-test', '--offline', '--manifest-path', str(HERE/'stores/Cargo.toml')], env=env, check=True)
source = (ROOT/'src/activities/reader/RustEpubResources.cpp').read_text()
start = re.search(r'\.store_document\s*=\s*', source).end()
end = source.index(',\n#endif', start)
(a.build/'store_document.inc').write_text('const auto document = ' + source[start:end] + ';\n')
flags = ['-std=c++20', '-O2', '-UNDEBUG', '-DARDUINOJSON_ENABLE_ARDUINO_STRING=0', '-DARDUINOJSON_ENABLE_ARDUINO_STREAM=0', '-DARDUINOJSON_ENABLE_ARDUINO_PRINT=0']
includes = [HERE/'stubs', ROOT/'test/settings_store/stubs', ROOT/'src', ROOT/'lib/Serialization', ROOT/'rust/crates/xp-ffi/include', a.arduinojson, a.build]
sources = [HERE/'Stores.cpp', ROOT/'test/cmake/xp_ffi_host.cpp', ROOT/'src/RecentBooksStore.cpp', ROOT/'src/CrossPointState.cpp', ROOT/'src/SleepImageCycle.cpp', ROOT/'lib/Serialization/PersistableStore.cpp', a.build/'rust/debug/libreader_store_tests.a']
subprocess.run(['c++', *flags, *[f'-I{x}' for x in includes], *map(str, sources), '-o', str(a.build/'stores')], check=True)
subprocess.run([str(a.build/'stores'), str(HERE/'upstream-sleep-state.json')], check=True)
