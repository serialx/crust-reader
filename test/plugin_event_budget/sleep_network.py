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

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('--parent', type=Path)
args = parser.parse_args()
main = (root / 'src/main.cpp').read_text()
order = ['deliverSleepPluginEvents(network)', 'activityManager.goToSleep(fromTimeout)', 'endReaderSleepPage()',
         'syncBookOnSleep(network)', 'WiFi.mode(WIFI_OFF)']
entry = main[main.index('void enterDeepSleep('):]
assert [entry.index(op) for op in order] == sorted(entry.index(op) for op in order)
assert 'SLEEP_DRAIN_LIMITS{4, 15000}' in main
assert 'bleturner::beforeSleep(2000)' in main
assert 'pluginevents::drain(&renderer, 4, SLEEP_DRAIN_LIMITS)' in main
assert 'LOG_' not in '\n'.join(line for line in (root / 'src/WifiCredentialStore.cpp').read_text().splitlines()
                              if 'ssid' in line.lower())
flags = rust_link_flags()


def trace(path, source, quiet):
    start = 'struct SleepNetworks' if 'struct SleepNetworks' in source else 'class SleepNetwork'
    join = source[source.index(start):source.index('// Charge strip')]
    (path / 'join.inc').write_text(join[:join.rindex('#if FREEINK_DEVICE_PICCO')])
    subprocess.run([os.environ.get('CXX', 'c++'), '-std=c++20', '-I', str(path), '-I', str(root / 'src'),
                    str(Path(__file__).with_name('SleepNetwork.cpp')), *flags, *quiet,
                    '-o', str(path / 'network')], check=True)
    return subprocess.check_output([str(path / 'network')])


with tempfile.TemporaryDirectory() as tmp:
    for options in ([], ['-DQUIET']):
        actual = trace(Path(tmp), main, options)
        if args.parent:
            expected = trace(Path(tmp), args.parent.read_text(), options)
            assert expected == actual, 'sleep network call sequence changed'
            print(f'{options}: {len(actual.splitlines())} matching trace records')
