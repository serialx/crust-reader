"""Exercise both shipping join sites and optionally compare a parent main.cpp trace."""
import argparse
import hashlib
import re
import os
from pathlib import Path
import subprocess
import sys
import tempfile

root = Path(__file__).resolve().parents[2]
sys.dont_write_bytecode = True
sys.path.insert(0, str(root / 'test'))
from rust_host import generated_i18n_directory, rust_archive, rust_link_flags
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
archive = rust_archive()
flags = [*rust_link_flags(archive), '-I', str(generated_i18n_directory(archive)), '-I', str(root / 'test/ui_runtime')]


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


# The J5D fixture used a local enum. Both the old and new stubs assert the
# Loading ID before recording. Keep every other byte, including tick wrap.
def digest(events):
    stable = re.sub(rb' (translate|popup) [0-9]+\n', rb' \1 LOADING\n', events)
    return hashlib.sha256(stable).hexdigest()


with tempfile.TemporaryDirectory() as tmp:
    for options in ([], ['-DQUIET']):
        actual = trace(Path(tmp), main, options)
        (Path(tmp) / 'frozen.inc').write_text(definition(popup_parent(), 'const auto popup = +[]') + ';')
        frozen = trace(Path(tmp), main, [*options, '-DFROZEN_POPUP'])
        assert actual == frozen, 'sleep popup events changed'
        expected = ('7889aa50be9711c346d15e38d1ee2b134fe1b1cf5f64ddbb5f3e10ee0e754ef1' if options else
                    '14e487116d9deb0afd9bd7fc56dcd492f69db5dd4adfdec15333044a8a964bad')
        assert digest(actual) == expected, 'J5D sleep call order changed'
        assert digest(actual.replace(b' popup ', b' dropped ', 1)) != expected
        events = [line.split()[1] for line in actual.decode().splitlines() if line[:1].isdigit()]
        assert events.count("translate") == events.count("popup") > 0
        for i, event in enumerate(events):
            if event == 'translate':
                assert events[i - 1:i + 3] == ['file', 'translate', 'popup', 'mode']
        print(f'{options}: {len(events)} events with {events.count("popup")} loading popups')
        if args.parent:
            expected = trace(Path(tmp), args.parent.read_text(), options)
            assert expected == actual, 'sleep network call sequence changed'
            print(f'{options}: {len(actual.splitlines())} matching trace records')
