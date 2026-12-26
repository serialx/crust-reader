"""Freeze the J5D diagnostic stream without retaining any input or log line."""
import argparse
import hashlib
from pathlib import Path
import subprocess
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
FLAGS = ['-std=c++20', '-I', HERE / 'stubs', '-I', ROOT / 'lib/Logging',
         '-I', ROOT / 'rust/crates/xp-ffi/include']


EXPECTED = {
    -1: '878d16759ea23c4a9afb78659b973a5c5dae016f3c48500206b4dd60a9cd7cc4',
    0: 'b56db1309e173a122db4d226a04d54cfd7db34b59527ca44b4b81dd199e8bb4a',
    1: '983f4be7c3f2516075b5bf4044e7d7f3b1ce8106014cbb587ddf5a197da72b52',
    2: 'e96fe912dfed0d25daab2b93b07c5c4694405da6c26d381dc1d46734f83bd852',
}


def transcript(work, level, fault):
    binary = work / 'probe'
    flags = [] if level < 0 else ['-DENABLE_SERIAL_LOG', f'-DLOG_LEVEL={level}']
    source = HERE / 'probe.cpp'
    if fault:
        (work / 'legacy').mkdir(exist_ok=True)
        text = (HERE / 'legacy/web.inc').read_text()
        (work / 'legacy/web.inc').write_text(text.replace('LOG_ERR("WEB", "Out of memory")',
                                                        'LOG_DBG("WEB", "Out of memory")'))
        source = work / 'probe.cpp'
        source.write_text((HERE / source.name).read_text())
    subprocess.run(['c++', *FLAGS, *flags, '-I', HERE, source, '-o', binary], check=True)
    # Darwin and glibc print a null pointer differently.
    return subprocess.check_output([binary]).replace(b'server=(nil)', b'server=0x0')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--fault', action='store_true')
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as path:
        work = Path(path)
        for level in (-1, 0, 1, 2):
            output = transcript(work, level, args.fault)
            if hashlib.sha256(output).hexdigest() != EXPECTED[level]:
                raise SystemExit(f'diagnostic stream differs at level {level}')
            print(f'level {level} matches J5D')


if __name__ == '__main__':
    main()
