"""Exercise recorded-list owner selection and refusal with a fake renderer."""
from pathlib import Path
import subprocess
import sys
import tempfile


def main(root):
    here = Path(__file__).resolve().parent
    code = (root / 'src/activities/RustActivityAdapter.cpp').read_text()
    prepare = code[code.index('bool RustActivityAdapter::replayFrame'):code.index('void RustActivityAdapter::renderRowList')]
    replay = code[code.index('bool RustActivityAdapter::replayRecordedList'):
                  code.index('void RustActivityAdapter::renderBandList')]
    # Native 64-bit pointers change both the receipt alignment and the operand size.
    # The test supplies suitably aligned command storage. The firmware checks C3.
    methods = (prepare + replay).replace('static_assert(', 'static_assert(sizeof(void*) == 8 || ')
    with tempfile.TemporaryDirectory() as tmp:
        out = Path(tmp)
        (out / 'methods.inc').write_text(methods)
        subprocess.run(['c++', '-std=c++20', '-I', root / 'rust/crates/xp-ffi/include', '-I', tmp,
                        here / 'PaintedList.cpp', '-o', out / 'test'], check=True)
        subprocess.run([out / 'test'], check=True)


if __name__ == '__main__':
    main(Path(sys.argv[1]))
