"""Compare the release and OPDS streams with the frozen implementations."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile

here = Path(__file__).resolve().parent
archive, tests = map(Path, sys.argv[1:])
deps = archive.parent / 'deps'
core = max(deps.glob('libxp_core-*.rlib'), key=lambda path: path.stat().st_mtime)
rustc = ['rustc', '--edition=2021', '-Cpanic=abort', '-Clto=fat', '-Copt-level=1',
         '-L', f'dependency={deps}', '--extern', f'xp_core={core}']
with tempfile.TemporaryDirectory() as tmp:
    trace = Path(tmp) / 'release'
    subprocess.run([tests], env=dict(os.environ, RELEASE_TRACE=str(trace)), check=True)
    inputs = subprocess.check_output([sys.executable, here.parent / 'opds2_compat/oracle.py', '--cases'])
    for name, data in [('replay', trace.read_bytes()), ('events', inputs)]:
        probe = Path(tmp) / name
        subprocess.run([*rustc, here / (name + '.rs'), '-o', probe], check=True)
        subprocess.run([probe], input=data, check=True)
