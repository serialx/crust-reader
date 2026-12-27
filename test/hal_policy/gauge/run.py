"""Compile the SDK battery driver with the two shipping X3 status readers."""
from pathlib import Path
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
HARDWARE = ROOT / 'freeink-sdk/libs/hardware'
BATTERY = HARDWARE / 'BatteryMonitor'


def body(path, signature):
    source = (ROOT / path).read_text()
    start = source.index(signature)
    return source[start:source.index('\n}', start) + 2] + '\n'


def main(compiler):
    with tempfile.TemporaryDirectory() as directory:
        out = Path(directory)
        (out / 'readers.inc').write_text(
            body('lib/hal/HalGPIO.cpp', 'bool HalGPIO::isUsbConnected() const {') +
            body('src/components/ListLeaves.cpp', 'extern "C" void xp_native_list_status('))
        subprocess.run([compiler, '-std=c++20', '-Wall', '-Wextra', '-Werror',
                        '-DESP_PLATFORM', '-DFREEINK_DEVICE_X3=1', '-DFREEINK_DEVICE_X4=1',
                        '-I', HERE, '-I', out, '-I', BATTERY / 'test/host/stubs',
                        '-I', BATTERY / 'include', '-I', HARDWARE / 'BoardConfig/include',
                        '-I', HARDWARE / 'XteinkDetect/test/host/stubs',
                        HERE / 'Gauge.cpp', BATTERY / 'src/BatteryMonitor.cpp',
                        '-o', out / 'gauge'], check=True)
        subprocess.run([out / 'gauge'], check=True)


if __name__ == '__main__':
    main(sys.argv[1])
