"""Compare real Rust chapter admission/build methods with frozen platform traces."""
from pathlib import Path
import gzip
import hashlib
import json
import re
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(ROOT / 'test'))
from rust_host import generated_i18n_directory, rust_archive, rust_link_flags

if '--freeze-original' in sys.argv:
    raise SystemExit('Build-policy goldens are frozen; regeneration is not supported.')
release = '--release-log' in sys.argv
with tempfile.TemporaryDirectory(prefix='reader-build-policy-') as directory:
    path = Path(directory)
    # Translation IDs must match the linked archive.
    i18n = generated_i18n_directory(rust_archive())
    flags = rust_link_flags()
    for strip in (0, 1):
        binary = path / 'build'
        subprocess.run(['c++', '-std=c++17', '-UNDEBUG', '-fsanitize=address,undefined',
                        f'-DXP_STRIP_RENDER={strip}', *(['-DBUILD_RELEASE_LOG'] if release else []),
                        '-I', str(HERE), '-I', str(i18n),
                        str(HERE / 'build_policy_oracle.cpp'), *flags, '-o', str(binary)], check=True)
        actual = subprocess.check_output([binary])
        golden = HERE / f'build-policy-{strip}{"-release" if release else ""}.golden.gz'
        # a71161f3 logs the first heap pause without altering the admission result.
        original, messages = re.subn(rb'^ERS Background build paused: heap free=\d+ largestBlock=\d+\n', b'', actual, flags=re.M)
        assert bool(messages) != release
        assert original == gzip.decompress(golden.read_bytes()), (strip, release)
        for name in ('free-heap', 'raw-contact', 'framebuffer'):
            wrong = subprocess.check_output([binary, name])
            assert wrong != actual, (name, strip, release)
            print(json.dumps({'mutant': name, 'strip': strip, 'release': release,
                              'trace_sha256': hashlib.sha256(wrong).hexdigest()}), flush=True)
        print(f'build policy strip={strip} release={release}: {len(actual.splitlines())} frozen lines; '
              '4390 cases, three physical mutants rejected')
