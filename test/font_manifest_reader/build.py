"""Link the Rust manifest queries with the host HalFile fixture."""
from pathlib import Path
import subprocess
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from rust_host import rustc_cxx_link_args

archive, output, *objects = map(Path, sys.argv[1:])
deps = archive.parent / 'deps'
core = max(deps.glob('libxp_core-*.rlib'), key=lambda path: path.stat().st_mtime)
subprocess.run(['rustc', '--edition=2021', '-Cpanic=abort', '-Clto=fat', '-Copt-level=1',
                '-L', f'dependency={deps}', '--extern', f'xp_core={core}',
                *rustc_cxx_link_args(*objects), HERE / 'queries.rs', '-o', output], check=True)
