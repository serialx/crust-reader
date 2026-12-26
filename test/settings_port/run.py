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


def leaves(out, cxx, rust):
    import json
    src = ROOT / 'src/activities'
    app = ROOT / 'rust/crates/xp-ffi/src/app'
    new = (src / 'util/FrontlightPanelActivity.cpp').read_text()
    settings = (src / 'settings/SettingsActivity.cpp').read_text()
    old = (OLD / 'FrontlightPanelActivity.cpp.txt').read_text()
    section = (OLD / 'SettingsActivity.cpp.txt').read_text()
    fmt = section[section.index('[](char* out'):section.index('    [] { return sdFontSystem')]
    radio = section[section.index('    [] {\n      if (WiFi'):section.index('    prepareSilentRestart')]
    (out / 'original.inc').write_text(old[old.index('namespace {'):] +
        'auto number = ' + fmt.rstrip(',\n') + ';\nauto disconnect = ' + radio.rstrip(',\n') + ';\n')
    (out / 'current.inc').write_text(new[new.index('extern "C" {'):] + '\nextern "C" {\n' +
        settings[settings.index('bool xp_settings_wifi_active'):settings.index('bool xp_settings_prepare_restart')] + '}\n')
    panel = (app / 'frontlight.rs').read_text()
    physical = (app / 'settings/section/physical.rs').read_text()
    numbers = (ROOT / 'rust/crates/xp-ui/src/utility/owner/labels.rs').read_text()
    (out / 'leaves.inc').write_text(panel[panel.index('unsafe extern "C" {'):panel.index('fn sample(')] +
        physical[physical.index('pub(super) fn disconnect'):].split('\n}', 1)[0].replace('pub(super) ', '') + '\n}\n' +
        numbers[numbers.index('pub fn format_number'):numbers.index('fn default_text')])
    (out / 'leaves.rs').write_bytes((HERE / 'leaves.rs').read_bytes())
    formats = ['%u', 'x' * 30 + '%u']
    for path in sorted((ROOT / 'lib/I18n/translations').glob('*.yaml')):
        for line in path.read_text().splitlines():
            if line.startswith('STR_SLEEP_TIMER_VALUE_FORMAT:'):
                formats.append(json.loads(line.split(':', 1)[1]))
    data = ('\n'.join(formats) + '\n').encode()
    before = run(out, 'leaves-old', *cxx, '-DLEGACY', HERE / 'leaves.cpp', data=data)
    obj = out / 'leaves.o'
    subprocess.run([*cxx, '-c', HERE / 'leaves.cpp', '-o', obj], check=True)
    after = run(out, 'leaves-new', *rust, *rustc_cxx_link_args(obj), out / 'leaves.rs', data=data)
    check('panel and section', before, after, after.replace(b'010 ', b'001 '))


def manifest(out, cxx, rust):
    import random
    rng = random.Random(37)
    fixture = (ROOT / 'test/ui_updates/manifest_owner.rs').read_text().split('br#"')[1].split('"#')[0]
    data = fixture.encode() + bytes(rng.randrange(256) for _ in range(1977))
    steps = [str(len(data)), *map(str, data)]
    for mode in (-1, -2):
        steps.append(f'0 0 {mode}')
        for start in (0, 1, 512, 1024, len(data) - 1, len(data), len(data) + 1):
            for n in (0, 1, 128, 511, 512, 513):
                steps.append(f'{start} {n} 0')
        for _ in range(5000):
            steps.append(f'{rng.randrange(len(data)+2)} {rng.randrange(600)} {rng.choice([0, 0, 1, 2])}')
    stream = '\n'.join(steps).encode()
    (out / 'Memory.h').touch()
    old = run(out, 'manifest-old', *cxx, HERE / 'manifest.cpp', data=stream)
    new = run(out, 'manifest-new', *rust, HERE / 'manifest.rs', data=stream)
    check('manifest', old, new, new.replace(b'R512 ', b'R511 '))


def main(out):
    cxx = [*cxx_command(), '-std=c++20', '-O1', '-I', out, '-I', OLD,
           '-I', ROOT / 'rust/crates/xp-ffi/include']
    rust = ['rustc', '--edition=2021', '-C', 'opt-level=1']
    leaves(out, cxx, rust)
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
    manifest(out, cxx, rust)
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
