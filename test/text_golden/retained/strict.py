"""Require the clipped glyphs at each binding, including after the original loans end."""
import subprocess
import sys

exe, owner = sys.argv[1:]
image = owner in ("Image", "ImageTall")
for mode in ("cold", "warm"):
    run = subprocess.run([exe, owner, mode], stdout=subprocess.PIPE, text=True)
    print(mode, run.stdout, sep="\n", flush=True)
    if run.returncode != 0:
        raise SystemExit(f"{owner} {mode}: binding failed with exit {run.returncode}")

    # The SD body includes the ligature added by the pool. Reader cases use compressed flash glyphs.
    # Only the tall face places the second hint line beyond the viewport.
    short = " fiאב한" if mode == "cold" else " אב한ﬁ"
    overlay = {"1322569422/0": short}
    if image:
        overlay["1322569422/0"] += "<>elnorvy…" if owner == "Image" else "<>"
    if owner in ("Definition", "DefinitionReader"):
        # Classic header metrics, as in HeaderFamily.inc. The SDK defaults
        # used a different title inset and clipped the warm d in "and".
        overlay["1831230762/1"] = " acdefgilnortuvxyאב…한" if mode == "cold" else " acdefgilnortuvxyאב…한ﬁ"

    expected = set()
    for phase in ([owner] if image else [owner, "detach", "repeat"]):
        for face, chars in overlay.items():
            expected.update(f"{phase} {face} U+{ord(ch):04X} ok" for ch in chars)
        if not image and not owner.endswith("Reader"):
            expected.update(f"{phase} -1769521860/0 U+{ord(ch):04X} ok" for ch in "ﬁre")
    actual = set()
    for line in run.stdout.splitlines():
        if " U+" in line:
            key, counts = line.rsplit(" ", 1)
            missed, requests = map(int, counts.split("/"))
            if not requests or missed:
                raise SystemExit(f"{owner} {mode}: inconsistent glyph counts {line}")
            actual.add(key)
    if actual != expected:
        raise SystemExit(f"{owner} {mode}: changed glyphs {sorted(actual ^ expected)}")
