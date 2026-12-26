"""Compare both native frame recorders using the same scene and failure schedule."""
from pathlib import Path
import subprocess
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
legacy = (HERE / 'ConfirmationActivity.cpp').read_text()
live = (ROOT / 'src/activities/util/ConfirmationActivity.cpp').read_text()
old = legacy[legacy.index('std::unique_ptr'):legacy.rindex('#endif')]
new = live[live.index('extern "C" void* xp_confirmation_freeze'):live.rindex('#endif')]
with tempfile.TemporaryDirectory() as tmp:
    path = Path(tmp) / 'record.cpp'
    path.write_text((HERE / 'confirmation.inc').read_text().replace('// LEGACY', old).replace('// NATIVE', new))
    subprocess.run(['c++', '-std=c++20', '-I', ROOT / 'rust/crates/xp-ffi/include', path, '-o', Path(tmp)/'test'], check=True)
    subprocess.run([Path(tmp)/'test'], check=True)
