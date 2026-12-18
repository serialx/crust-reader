"""Production Rust text owner with instrumented display and allocator leaves."""
import os
from pathlib import Path
import subprocess
import tempfile
import sys

ROOT = Path(__file__).resolve().parents[2]
HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(ROOT / 'test'))
from rust_host import rust_link_flags
import owner


def run():
    with tempfile.TemporaryDirectory() as directory:
        work = Path(directory)
        archive = os.environ.get('XP_TEST_TEXT_ARCHIVE')
        if not archive or len(sys.argv) > 1:
            archive = owner.build(work/'owner', *sys.argv[1:])
        subprocess.run(['c++', '-std=c++20', '-UNDEBUG',
                        '-I'+str(ROOT / 'freeink-sdk/libs/ui/FreeInkUI/include'),
                        str(HERE/'Routing.cpp'),
                        str(ROOT / 'freeink-sdk/libs/ui/FreeInkUI/src/FreeInkUI.cpp'),
                        *rust_link_flags(archive), '-o', str(work / 'routing')], check=True)
        subprocess.run([str(work / 'routing')], check=True)


if __name__ == '__main__':
    run()
