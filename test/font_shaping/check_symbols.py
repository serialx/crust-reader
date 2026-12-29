"""Count the C tables in all link inputs, including unused archive members."""
import subprocess
import sys

nm, *args = sys.argv[1:]
tables = {"CHARACTER_SETS": [], "LANGUAGE_CODES": [], "LANGUAGE_NAMES": []}
defined = "-U" if sys.platform == "darwin" else "--defined-only"
for path in args:
    if not path.endswith((".o", ".a")):
        continue
    result = subprocess.run([nm, "-g", defined, path], text=True, capture_output=True)
    if result.returncode:
        sys.exit(f"{nm} failed on {path}: {result.stderr}")
    for line in result.stdout.splitlines():
        if not line.strip():
            continue
        name = line.split()[-1]
        if sys.platform == "darwin":
            name = name.removeprefix("_")
        if name in tables:
            tables[name].append(path)

errors = [f"{name}: expected one definition, found {len(paths)} in {paths}"
          for name, paths in tables.items() if len(paths) != 1]
if errors:
    sys.exit("\n".join(errors))
