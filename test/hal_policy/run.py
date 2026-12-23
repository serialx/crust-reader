"""Compare HAL leaf, failure, lock, byte and diagnostic traces with the C++ oracle."""
import argparse
import gzip
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[2]
HERE = Path(__file__).resolve().parent
SOURCES = ['DeviceSecret/DeviceSecret.cpp', 'TrustedTime/TrustedTime.cpp',
           'hal/HalSystem.cpp', 'hal/HalStorage.cpp', 'hal/HalDisplay.cpp', 'hal/HalGPIO.cpp', 'hal/HalClock.cpp', 'hal/HalFrontlight.cpp', 'hal/HalTiltSensor.cpp']
CASES = {'secret': 7, 'time': 5, 'light': 3, 'tilt': 5, 'clock': 6, 'power': 4, 'gpio': 8, 'display': 4, 'storage': 10, 'system': 6, 'haptics': 2}
FROZEN_COMMIT = '0b70268b612c1d9c60f3ff49db17966f1c9c43bc'


def original_results():
    paths = subprocess.check_output([
        'git', 'ls-tree', '-r', '--name-only', FROZEN_COMMIT, '--',
        'lib/hal', 'lib/DeviceSecret', 'lib/TrustedTime'], cwd=ROOT, text=True).splitlines()
    digest = hashlib.sha256()
    with tempfile.TemporaryDirectory(prefix='hal-original-') as directory:
        root = Path(directory)
        for name in paths:
            data = subprocess.check_output(['git', 'show', f'{FROZEN_COMMIT}:{name}'], cwd=ROOT)
            target = root / name
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes(data)
            assert target.read_bytes() == data
            digest.update(name.encode() + b'\0' + hashlib.sha256(data).digest())
        print(f'HAL original {FROZEN_COMMIT}: source SHA-256 {digest.hexdigest()}', flush=True)
        return run(root, None)


def behavioral_trace(value):
    lines = value.splitlines(keepends=True)
    if not lines or not re.fullmatch(r'allocations \d+ bytes \d+ releases \d+\n', lines[-1]):
        raise ValueError('HAL trace is missing its allocation summary')
    return ''.join(lines[:-1])

def expected_current_trace(key, original):
    if key.startswith('system/'):
        # The new crash heading also changes the write length and short-write diagnostic.
        trace = original.replace('CrossPoint version: oracle', 'Crust Reader version: oracle', 1)
        extra = len(trace) - len(original)
        return re.sub(r'(file write |3 of )(\d+)', lambda m: m[1] + str(int(m[2]) + extra), trace)
    if key.startswith('clock/'):
        # The session clock records the tick of a successful RTC sample and of the NTP write.
        readable = key != 'clock/2'
        last = None
        result = []
        for line in original.splitlines(keepends=True):
            result.append(line)
            if line.startswith('millis ') and line != last:
                if last is not None:
                    readable = not readable
                last = line
            if line == 'rtc now\n' and readable:
                result.append(last)
            if line == 'time 1793279737\n':
                result.append('millis 240\n')
        return ''.join(result)
    if key in ('light/0', 'light/2'):
        # Upstream #4234 writes the initial brightness before the color mix.
        brightness = 100 if key == 'light/0' else 0
        before = f'light present\nwarmth 100\nbrightness {brightness}\n'
        after = f'light present\nbrightness {brightness}\nwarmth 100\n'
        assert original.count(before) == 1
        return original.replace(before, after, 1)
    return original

def check_atomic(exe):
    for variant in range(5):
        trace = subprocess.check_output([exe, 'atomic', str(variant)], text=True)
        lines = behavioral_trace(trace).splitlines()
        expected = ['recursive take', 'recover /a']
        if variant != 1:
            expected.extend(['openFileForWrite SD /a.tmp', 'file create', 'file assign', 'file write 2'])
            if variant != 2:
                expected.append('file sync')
            expected.append('file close')
            expected.append('Could not finish write, keeping previous /a' if variant else 'publish /a.tmp /a')
        expected.extend(['recursive give', 'saved 0' if variant else 'saved 1'])
        if lines[lines.index('recursive take'):] != expected:
            raise ValueError(f'unexpected atomic save trace {variant}: {lines}')


def check_font_open(exe):
    for variant in range(2):
        trace = subprocess.check_output([exe, 'font', str(variant)], text=True)
        lines = behavioral_trace(trace).splitlines()
        # The line for a failed open comes after the open and inside the storage lock.
        pattern = 'recursive|sd open|open failure|openFile|font|jpeg|png'
        found = [line for line in lines[lines.index('recursive take'):] if re.match(pattern, line)]
        expected = [line for tag, path, name in (('SDCF', '/font', 'font'), ('JPG', '/page.jpg', 'jpeg'),
                                                   ('PNG', '/page.png', 'png'))
                    for line in ('recursive take', f'sd open {path} 0', *[f'open failure {tag} {path}'][:variant],
                                 'recursive give', f'{name} {1 - variant}')]
        # The files close at the end of the scope, each in its own lock.
        expected += ['recursive take', 'recursive give'] * 3
        if found != expected:
            raise ValueError(f'unexpected font open trace {variant}: {lines}')


def check_handoff(exe):
    for variant in range(4):
        trace = subprocess.check_output([exe, 'handoff', str(variant)], text=True, timeout=10)
        lines = behavioral_trace(trace).splitlines()
        expected = ['recursive take', 'sd shutdown' if variant < 2 else 'usb end']
        if variant == 1:
            expected.append('ERR SD Shutdown failed, continuing to sleep')
        if variant == 3:
            expected.append('ERR USB Drive flush failed, continuing teardown')
        expected.append('recursive give')
        expected.extend(['sleep'] if variant < 2 else ['delay 20', 'restart'])
        if lines[lines.index('recursive take'):] != expected:
            raise ValueError(f'unexpected handoff trace {variant}: {lines}')


def run(root, archive):
    with tempfile.TemporaryDirectory(prefix='hal-policy-') as tmp:
        exe = str(Path(tmp) / 'check')
        # ESP32 unsigned long is 32-bit; macOS uses 64-bit long. Normalize only
        # the firmware source copies so wraparound timer traces model the target.
        for directory in ['hal', 'DeviceSecret', 'TrustedTime']:
            for header in (root / 'lib' / directory).glob('*.h'):
                (Path(tmp) / header.name).write_text(header.read_text().replace('unsigned long', 'uint32_t'))
        command = ['c++', '-std=c++20', '-DXP_SD_FONT_CATALOG', '-DFREEINK_MCU_C3=1', '-D__riscv=1', '-DCROSSPOINT_VERSION="oracle"', '-DFREEINK_CAP_HAPTIC=1', '-DFREEINK_CAP_USB_MSC=1', '-Wall', '-Wextra', '-Werror', '-Wno-unused-private-field', '-Wno-int-to-pointer-cast', '-Wno-sign-compare',
                   '-I' + str(HERE / 'stubs'), '-I' + tmp, '-I' + str(root / 'rust/crates/xp-ffi/include'),
                   '-I' + str(root / 'lib/Memory')]
        command += ['-I' + str(root / 'lib' / d) for d in ['hal', 'Branding', 'DeviceSecret', 'TrustedTime']]
        power = (root / 'lib/hal/HalPowerManager.cpp').read_text()
        start = power.index('void HalPowerManager::startDeepSleep')
        end = power.index('bool HalPowerManager::readBatteryPercentage' if archive else
                          'uint16_t HalPowerManager::getBatteryPercentage')
        power = power[:start] + power[end:]
        power = power.replace('static constexpr gpio_num_t XTEINK_C3_GPIO13 = GPIO_NUM_13;', '')
        power_file = Path(tmp) / 'power.cpp'
        power_file.write_text(power.replace('unsigned long', 'uint32_t'))
        command += [str(power_file)]
        for source in SOURCES:
            source_file = Path(tmp) / Path(source).name
            source_file.write_text((root / 'lib' / source).read_text().replace('unsigned long', 'uint32_t').replace('static_cast<long>', 'static_cast<int32_t>'))
            command.append(str(source_file))
        command += [str(HERE / 'check.cpp')]
        if archive:
            command += [str(ROOT / 'test/cmake/xp_ffi_host.cpp'), archive]
        else:
            command += ['-DXP_HAL_FROZEN_ORACLE']
        subprocess.run(command + ['-o', exe], check=True)
        if archive:
            subprocess.check_output([exe, 'readings', '0'])
            cable = subprocess.check_output([exe, 'cable', '0'], text=True)
            if cable.splitlines().count('pinMode 11 2') != 1:
                raise ValueError('missing USB detect pull-up')
            check_handoff(exe)
            check_atomic(exe)
            check_font_open(exe)
        return {f'{name}/{v}': subprocess.check_output([exe, name, str(v)], text=True)
                for name, count in CASES.items() for v in range(count)}

if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('--root', type=Path, default=ROOT)
    parser.add_argument('--capture', action='store_true')
    parser.add_argument('--archive', default=os.environ.get('XP_TEST_RUST_ARCHIVE'))
    args = parser.parse_args()
    if not args.archive and (not args.capture or args.root == ROOT):
        parser.error('--archive (or XP_TEST_RUST_ARCHIVE) is required; no-archive capture needs --root pointing to the frozen original tree')
    if args.capture and args.archive:
        parser.error('--capture requires the frozen original C++ tree without a Rust archive')
    results = run(args.root, args.archive)
    golden = HERE / 'golden.json.gz'
    if args.capture:
        with gzip.open(golden, 'wt') as f:
            json.dump(results, f, sort_keys=True)
    else:
        with gzip.open(golden, 'rt') as f:
            expected = json.load(f)
        original = original_results()
        for key, value in results.items():
            # Apple and Linux libc++ string ABIs request different capacities.
            # Check behavior against the golden and every allocation against the
            # frozen C++ implementation compiled with this same host toolchain.
            if behavioral_trace(original[key]) != behavioral_trace(expected[key]):
                import difflib
                print(''.join(difflib.unified_diff(behavioral_trace(expected[key]).splitlines(True), behavioral_trace(original[key]).splitlines(True), fromfile=key+' golden', tofile=key+' original')))
                raise SystemExit(1)
            current_trace = expected_current_trace(key, original[key])
            if value != current_trace:
                import difflib
                print(''.join(difflib.unified_diff(current_trace.splitlines(True), value.splitlines(True), fromfile=key+' expected', tofile=key+' current')))
                raise SystemExit(1)
    print(f'{len(results)} HAL policy traces passed')
