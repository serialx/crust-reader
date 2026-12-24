"""Exercise the loan of the KOReader and catalog lists against the live command and scene layouts."""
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
    device = '#[cfg(all(feature = "display-uc8253", target_os = "none"))]\n'
    text = source.read_text()
    assert text.count(device) == 7, "Review the device code of the probe"
    host = text.index('#[cfg(not(all(feature = "display-uc8253"')  # Its last item: a build without lists.
    text = text[:host].replace(device, "")
    fakes, tests = ((here / name).read_text() for name in ("fakes.rs", "tests.rs"))
    probe.write_text("\n".join(["mod app {", fakes, "mod replay {", text, tests, "}", "}"]))
    subprocess.run(["rustc", "--edition=2021", "--test", probe, "-L", target / "deps",
                    "--extern", f"xp_ui={target / 'libxp_ui.rlib'}", "-o", work / "probe"], check=True)
    subprocess.run([work / "probe"], check=True)
