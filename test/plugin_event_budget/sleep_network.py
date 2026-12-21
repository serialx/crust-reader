"""Exercise both shipping join sites and optionally compare a parent main.cpp trace."""
import argparse
import os
from pathlib import Path
import subprocess
import sys
import tempfile

root = Path(__file__).resolve().parents[2]
sys.dont_write_bytecode = True
sys.path.insert(0, str(root / 'test'))
from rust_host import rust_link_flags
from theme_oracle import popup_parent
sys.path.insert(0, str(root / 'test/reader_lifecycle'))
from test_popup_resource import definition

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('--parent', type=Path)
args = parser.parse_args()
main = (root / 'src/main.cpp').read_text()
order = ['network.join(true)', 'SleepPhase::BeforeSave', 'activityManager.goToSleep(fromTimeout)', 'endReaderSleepPage()',
         'joinForSleepSync(entry.network)', 'syncEngine::syncOnSleep(', 'syncEngine::releaseSleepUpload(', 'WiFi.mode(WIFI_OFF)']
entry = main[main.index('bool enterDeepSleep('):]
assert [entry.index(op) for op in order] == sorted(entry.index(op) for op in order)
assert 'bleturner::beforeSleep(2000)' in main
assert 'LOG_' not in '\n'.join(line for line in (root / 'src/WifiCredentialStore.cpp').read_text().splitlines()
                              if 'ssid' in line.lower())
flags = rust_link_flags()


def trace(path, source, quiet):
    start = 'struct SleepNetworks' if 'struct SleepNetworks' in source else 'class SleepNetwork'
    join = source[source.index(start):source.index('// Charge strip')]
    (path / 'join.inc').write_text(join[:join.rindex('#if FREEINK_DEVICE_PICCO')])
    extra = []
    if "SleepPhase::Upload" in source:
        extra.append("-DUPLOAD_PHASE")
    if "joinForSleepSync" in join:
        extra.append("-DSPLIT_SYNC")
    if 'enum class SleepPhase' in source:
        driver = (root / 'rust/crates/xp-ffi/src/app/driver.rs').read_text()
        (path / 'sleep.rs').write_text(driver[driver.index('#[repr(u8)]\nenum SleepPhase'):driver.index('fn toggle_light(')])
        subprocess.run(['rustc', '--edition=2021', '--emit=obj', '--crate-type=lib', '-O',
                        str(Path(__file__).with_name('SleepDriver.rs')), '-o', str(path / 'sleep.o')],
                       env=dict(os.environ, SLEEP_DRIVER=str(path / 'sleep.rs')), check=True)
        extra += ['-DRUST_SLEEP', str(path / 'sleep.o')]
    subprocess.run([os.environ.get('CXX', 'c++'), '-std=c++20', '-I', str(path), '-I', str(root / 'src'),
                    str(Path(__file__).with_name('SleepNetwork.cpp')), *flags, *quiet, *extra,
                    '-o', str(path / 'network')], check=True)
    return subprocess.check_output([str(path / 'network')])


with tempfile.TemporaryDirectory() as tmp:
    for options in ([], ['-DQUIET']):
        actual = trace(Path(tmp), main, options)
        anchor = 'const auto popup = +[]'
        frozen = main.replace(definition(main, anchor), definition(popup_parent(), anchor))
        assert actual == trace(Path(tmp), frozen, options), 'sleep popup events changed'
        if args.parent:
            expected = trace(Path(tmp), args.parent.read_text(), options)
            assert expected == actual, 'sleep network call sequence changed'
            print(f'{options}: {len(actual.splitlines())} matching trace records')
