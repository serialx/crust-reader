"""Host references from b25332463. Paths are relative to src/ at that revision.

Whole files are byte copies. For fragments, the manifest lists the signatures
passed to reader_lifecycle.extract.definition, joined with a blank line.
Never substitute the current checkout for a missing or damaged reference.
"""
import hashlib
import json
from pathlib import Path

HERE = Path(__file__).resolve().parent
SOURCES = json.loads((HERE / "manifest.json").read_text())["sources"]


def parent(path):
    data = (HERE / (path + ".txt")).read_bytes()
    if hashlib.sha256(data).hexdigest() != SOURCES[path]["sha256"]:
        raise ValueError(f"Changed parent theme reference: {path}")
    return data.decode()


def theme(name):
    return parent("components/themes/" + name)


def declarations():
    # One self-contained include prevents quoted includes from reaching src/.
    parts = []
    for name in ("BaseTheme.h", "lyra/LyraTheme.h", "lyra/Lyra3CoversTheme.h",
                 "roundedraff/RoundedRaffTheme.h"):
        parts.extend(line for line in theme(name).splitlines()
                     if not line.startswith(('#include "components/themes/', '#pragma once')))
    return "\n".join(parts)


def popup_parent():
    """Popup fragments from 3fd05906c, separate from the original theme snapshot."""
    data = (HERE / "popup.txt").read_bytes()
    if hashlib.sha256(data).hexdigest() != "64a427e81f8a74f1680720ff5b11e5a0330d37c82470b358dc938f3ad9f269e9":
        raise ValueError("Changed popup reference")
    return data.decode()
