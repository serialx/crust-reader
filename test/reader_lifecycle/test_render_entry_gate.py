"""Exercise the production owner render boundary during and after failed entry."""
from test_part import link_build_inputs, positive_only
from pathlib import Path
import argparse
import hashlib
import json
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(ROOT / 'test'))
from rust_host import rust_link_flags


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--mode', choices=('blocked', 'failed'), required=True)
    args = parser.parse_args()
    scope = Path('crates/xp-ffi/src/app/epub/render_scope.rs')
    lifetime = Path('crates/xp-ffi/src/app/epub/lifetime.rs')
    if args.mode == 'blocked':
        path = scope
        before = ('pub(in crate::app) unsafe fn render(&self) -> bool {\n'
                  '        if !self.model(|state| state.ready) {')
        after = ('pub(in crate::app) unsafe fn render(&self) -> bool {\n'
                 '        if false {')
        mutant = 'render-entry-gate-removed'
        expected_assertion = 'value.ready'
    else:
        path = lifetime
        before = 'let ready = !self.waiting_for_index_memory();'
        after = 'let ready = loaded;'
        mutant = 'failed-entry-remains-unready'
        expected_assertion = 'a.ready == b.ready'
    original = (ROOT / 'rust' / path).read_text()
    assert original.count(before) == 1
    changed = original.replace(before, after, 1)
    with tempfile.TemporaryDirectory(prefix='reader-render-entry-') as directory:
        work = Path(directory)

        def compile_fixture(name, archive=None):
            binary = work / name
            subprocess.run(['c++', '-std=c++17', '-UNDEBUG', '-pthread',
                            '-fsanitize=address,undefined', '-fno-sanitize-recover=all',
                            '-fno-omit-frame-pointer', '-I', str(HERE),
                            str(HERE / 'render_entry_gate.cpp'),
                            *rust_link_flags(archive=archive), '-o', str(binary)], check=True)
            return binary

        baseline = compile_fixture('baseline')
        subprocess.run([str(baseline), args.mode], check=True, timeout=30)
        if positive_only():
            return
        copied_repo = work / 'source'
        copied_rust = copied_repo / 'rust'
        shutil.copytree(ROOT / 'rust', copied_rust,
                        ignore=shutil.ignore_patterns('target', '__pycache__'))
        link_build_inputs(ROOT, copied_repo)
        (copied_rust / path).write_text(changed)
        target = work / 'target'
        subprocess.run(['cargo', 'build', '--manifest-path', str(copied_rust / 'Cargo.toml'),
                        '--target-dir', str(target), '-p', 'xp-ffi', '--release', '--locked',
                        '--features', 'app-test,sd-font-catalog'], cwd=copied_rust, check=True)
        binary = compile_fixture(mutant, str(target / 'release/libxp_ffi.a'))
        failed = subprocess.run([str(binary), args.mode], capture_output=True,
                                text=True, timeout=30)
        assert failed.returncode != 0, (mutant, failed.stdout, failed.stderr)
        assert 'Assertion' in failed.stderr or 'assertion' in failed.stderr, failed.stderr
        assert expected_assertion in failed.stderr, failed.stderr
        print(json.dumps({'mode': args.mode, 'mutant': mutant, 'source': str(path),
                          'replacement_count': 1,
                          'original_sha256': hashlib.sha256(original.encode()).hexdigest(),
                          'mutant_sha256': hashlib.sha256(changed.encode()).hexdigest(),
                          'returncode': failed.returncode, 'stderr': failed.stderr}), flush=True)
        assert (ROOT / 'rust' / path).read_text() == original
    print(f'render entry {args.mode}: real load/render boundary and actual Rust mutant pass')


if __name__ == '__main__':
    main()
