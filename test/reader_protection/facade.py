"""Compile the virtual adapter with scripted services, without the physical HAL."""
import pathlib
import subprocess
import sys

here = pathlib.Path(__file__).resolve().parent
root = here.parents[1]
out = pathlib.Path(sys.argv[1])
out.mkdir(parents=True, exist_ok=True)
source = (root / "lib/Epub/ProtectionHal.cpp").read_text()
start = source.index("namespace {\nvoid reclaimContentCaches()")
end = source.index("}  // namespace freeink::content", start)
(out / "Facade.inc").write_text(source[start:end])
subprocess.run([
    "c++", "-std=c++20", "-UNDEBUG", "-I", str(out),
    "-I", str(root / "freeink-sdk/libs/book/ContentProtection/include"),
    str(here / "FacadeTest.cpp"), "-o", str(out / "facade"),
], check=True)
subprocess.run([str(out / "facade")], check=True)
