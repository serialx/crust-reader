"""Compare Settings leftovers to the frozen fd624d61d sources with recording HALs."""
from pathlib import Path
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
OLD = HERE / 'legacy'
sys.path.insert(0, str(ROOT / 'test'))
from rust_host import cxx_command, rustc_cxx_link_args


def compare(name, expected, actual):
    if expected != actual:
        at = next((i for i, pair in enumerate(zip(expected, actual)) if pair[0] != pair[1]),
                  min(len(expected), len(actual)))
        raise AssertionError(f'{name} byte {at}: {expected[at:at+48]!r} != {actual[at:at+48]!r}')


def check(name, expected, actual, fault):
    compare(name, expected, actual)
    try:
        compare(name, expected, fault)
    except AssertionError:
        print(f'{name}: {len(expected)} bytes equal, mutation rejected')
        return
    raise AssertionError(f'{name}: missed mutation')


def run(out, name, *args, data=b''):
    exe = out / name
    subprocess.run([*args, '-o', exe], check=True)
    return subprocess.check_output([exe], input=data)


def main(out):
    cxx = [*cxx_command(), '-std=c++20', '-O1', '-I', out, '-I', OLD,
           '-I', ROOT / 'rust/crates/xp-ffi/include']
    rust = ['rustc', '--edition=2021', '-C', 'opt-level=1']
    for name in ('HalClock.h', 'CrossPointSettings.h'):
        (out / name).touch()
    for name in ('Timezones.h', 'xp_section.h'):
        (out / name).write_bytes((OLD / (name + '.txt')).read_bytes())
    old = run(out, 'clock-old', *cxx, HERE / 'clock.cpp')
    new = run(out, 'clock-new', *rust, HERE / 'clock.rs')
    check('clock', old, new, new.replace(b'UTC-0:00', b'UTC+0:00'))
    for stub in ('BoardConfig.h', 'GfxRenderer.h', 'HalDisplay.h', 'HalFrontlight.h', 'HalStorage.h',
                 'HalSystem.h', 'HalTiltSensor.h', 'esp_mac.h'):
        (out / stub).touch()
    board = (ROOT / 'freeink-sdk/libs/hardware/BoardConfig/include/BoardConfig.h').read_text()
    (out / 'controllers.inc').write_text(board[board.index('enum class DisplayController'):
                                               board.index('};', board.index('enum class TouchController')) + 2])
    for profile in ('X3', 'PICCO', 'EEGO_A4'):
        flags = [*cxx, '-I', ROOT / 'lib/Branding', '-DFREEINK_DEVICE_' + profile + '=1']
        old = run(out, 'about-old', *flags, '-DLEGACY', HERE / 'about.cpp')
        obj = out / 'about.o'
        subprocess.run([*flags[:3], '-I', ROOT / 'rust/crates/xp-ffi/include', *flags[3:],
                        '-c', HERE / 'about.cpp', '-o', obj], check=True)
        new = run(out, 'about-new', *rust, *rustc_cxx_link_args(obj), HERE / 'about.rs')
        check(profile, old, new, new.replace(b'FT5x06', b'FT5X06'))


if __name__ == '__main__':
    with tempfile.TemporaryDirectory() as temp:
        main(Path(temp))
