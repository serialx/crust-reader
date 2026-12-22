"""Exercise recorded-list owner selection and refusal with a fake renderer."""
from pathlib import Path
import os
import subprocess
import sys
import tempfile


def main(root):
    here = Path(__file__).resolve().parent
    code = (root / 'src/activities/RustActivityAdapter.cpp').read_text()
    prepare = code[code.index('bool RustActivityAdapter::replayFrame'):code.index('void RustActivityAdapter::renderRowList')]
    # Native 64-bit pointers change both the receipt alignment and the operand size.
    # The test supplies suitably aligned command storage. The firmware checks C3.
    methods = prepare.replace('static_assert(', 'static_assert(sizeof(void*) == 8 || ')
    with tempfile.TemporaryDirectory() as tmp:
        out = Path(tmp)
        (out / 'methods.inc').write_text(methods)
        rust = root / 'rust/crates'
        app = rust / 'xp-ffi/src/app'
        (out / 'scene.rs').write_text((rust / 'xp-ui/src/scene.rs').read_text())
        shared = (app / 'startup/replay.rs').read_text()
        (out / 'binding.rs').write_text(shared[shared.index('#[repr(C)]\npub(in crate::app) struct Binding'):shared.index('const _: ()')])
        replay = (app / 'settings/painted/recorded.rs').read_text()
        replay = replay.replace('[MaybeUninit<u32>; 13]', '[MaybeUninit<u64>; 4]')
        replay = replay.replace('size_of::<Source>() == 8', 'size_of::<Source>() == 16')
        replay = replay.replace('align_of::<Command>()', '8')
        (out / 'app').mkdir()
        (out / 'app/recorded.rs').write_text(replay)
        (out / 'probe.rs').write_text((here / 'recorded.rs').read_text())
        lib = out / 'probe.a'
        subprocess.run(['rustc', '--edition=2021', '--crate-type=staticlib', '-Cpanic=abort',
                        out / 'probe.rs', '-o', lib], cwd=root / 'rust', check=True)
        simple = (root / 'src/components/SimpleScreenPresentation.cpp').read_text()
        (out / 'binding.inc').write_text(simple[simple.index('struct SimpleDelivery {'):simple.index('  bool prepare(const ListBandPresentation::Receipt&')] +
                                          '};\n' + simple[simple.index('struct SimpleBinding {'):simple.index('static_assert(sizeof(SimpleBinding)')])
        subprocess.run([os.environ.get('CXX', 'c++'), '-std=c++20', '-I', root / 'rust/crates/xp-ffi/include', '-I', tmp,
                        here / 'PaintedList.cpp', lib, '-ldl', '-pthread', '-o', out / 'test'], check=True)
        subprocess.run([out / 'test'], check=True)


if __name__ == '__main__':
    main(Path(sys.argv[1]))
