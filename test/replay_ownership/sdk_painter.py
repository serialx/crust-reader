"""Compare a firmware painter with the SDK component that it repeats."""
import os
from pathlib import Path
import subprocess

HERE = Path(__file__).resolve().parent
SDK = HERE.parents[1] / "freeink-sdk/libs/ui/FreeInkUI"


def check(build, test, header, faults):
    """Run TEST against HEADER, then prove that it sees each fault (old, new)."""
    text = header.read_text()
    running = []
    for name, (old, new) in {"": ("", ""), **faults}.items():
        if name and text.count(old) != 1:
            raise SystemExit(f"{header.name} fault anchor changed: {name}")
        work = build / f"{header.stem}-{name}"
        work.mkdir()
        (work / header.name).write_text(text.replace(old, new) if name else text)
        compiler = subprocess.Popen([os.environ.get("CXX", "c++"), "-std=c++20", "-O1", "-UNDEBUG", "-I", work, "-I", HERE,
                                     "-I", SDK / "include", test, SDK / "src/FreeInkUI.cpp", "-o", work / "compare"])
        running.append((name, work, compiler))
    if any([compiler.wait() for _, _, compiler in running]):
        raise SystemExit(f"{test.name} does not compile")
    for name, work, _ in running:
        result = subprocess.run([work / "compare"], stdout=subprocess.PIPE, text=True, timeout=60)
        if bool(name) != (result.returncode != 0):
            raise SystemExit(f"{test.name}, fault {name or 'none'}: exit {result.returncode}\n{result.stdout[:4000]}")
        if not name:
            print(result.stdout, end="")
