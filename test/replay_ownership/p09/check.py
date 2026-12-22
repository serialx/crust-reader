"""Exercise the RV32 receipt policy against the live command and scene layouts."""
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

here = Path(__file__).resolve().parent
source = here.parents[2] / "rust/crates/xp-ffi/src/app/koreader_view/replay.rs"
target = Path(sys.argv[1])
with TemporaryDirectory() as temp:
    work = Path(temp)
    probe = work / "probe.rs"
    probe.write_text("mod app {\n" + source.read_text() + (here / "tests.rs").read_text() + "\n}")
    subprocess.run(["rustc", "--edition=2021", "--test", probe, "-L", target / "deps",
                    "--extern", f"xp_ui={target / 'libxp_ui.rlib'}", "-o", work / "probe"], check=True)
    subprocess.run([work / "probe"], check=True)
