"""Build one SdFat tree for the host with scripts/patch_sdfat.py: make_variant.py SOURCE REPO OUT [--without PATCH...]

OUT becomes a small project, because the script patches only a copy below .pio/libdeps.
"""
import argparse
from pathlib import Path
import shutil
import sys

parser = argparse.ArgumentParser()
parser.add_argument("source", type=Path)
parser.add_argument("repo", type=Path)
parser.add_argument("out", type=Path)
parser.add_argument("--without", nargs="*", default=[])
args = parser.parse_args()

sys.dont_write_bytecode = True
sys.path.insert(0, str(args.repo / "scripts"))
import patch_sdfat  # noqa: E402

names = [patch[0] for patch in patch_sdfat.PATCHES]
unknown = set(args.without) - set(names)
if unknown:
    sys.exit("No such SdFat patch: " + ", ".join(sorted(unknown)))
patch_sdfat.PATCHES = tuple(patch for patch in patch_sdfat.PATCHES if patch[0] not in args.without)

shutil.rmtree(args.out, ignore_errors=True)
dependency = args.out / ".pio/libdeps/host/SdFat"
shutil.copytree(args.source / "src", dependency / "src")
shutil.copy(args.source / "library.properties", dependency)
shutil.copytree(args.repo / "scripts/sdfat_patches", args.out / "scripts/sdfat_patches")
patch_sdfat.apply_patches(args.out, dependency.resolve())
patched = {path: patch_sdfat.digest(path) for path in dependency.rglob("*") if path.is_file()}
# A second build must accept the patched copy and leave it alone.
patch_sdfat.apply_patches(args.out, dependency.resolve())
if patched != {path: patch_sdfat.digest(path) for path in patched}:
    sys.exit("A second run changed the patched SdFat")
