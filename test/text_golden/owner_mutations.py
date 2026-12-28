"""Run safe omissions in generated host copies in a disposable, configured CMake build."""
import argparse
from pathlib import Path
import subprocess

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("build", type=Path)
    build = parser.parse_args().build.resolve()
    output = build / "text_golden"
    tests = [
        ("always decline capture", "simple_owners.inc", "if (!display.usesBandPath()) return nullptr;",
         "return nullptr;", "AppScreenOwners", "App comparison count", ["0"]),
        ("omit captured header from full and every strip", "presentation_methods.inc", "header->paint(renderer);",
         "(void)renderer;", "AppScreenOwners", "displayed frame bytes", ["0"]),
        ("lose buffered fallback", "simple_owners.inc", "finishPaintedScene(scene, publish);",
         "return false;", "SettingsTarget", "publication/refresh", []),
        ("skip comparison of final row", "simple_owners.inc", "if (memcmp(comparisonBand.get(),",
         "if (comparisonRows != 1 && memcmp(comparisonBand.get(),", "AppScreenOwners", "App comparison count", ["0"]),
    ]
    def compile_target(target):
        subprocess.run(["cmake", "--build", str(build), "--target", target, "-j3"], check=True,
                       stdout=subprocess.DEVNULL)
    for name, file, before, after, target, failure, args in tests:
        compile_target(target)
        path = output / file
        source = path.read_text()
        if source.count(before) != 1:
            raise SystemExit(f"{name}: generated method changed")
        try:
            path.write_text(source.replace(before, after))
            compile_target(target)
            executable = (output if target == "AppScreenOwners" else build / "ui_settings") / target
            result = subprocess.run([executable, *args], capture_output=True, text=True)
            if result.returncode != 1 or f"owner differential failed: {failure}" not in result.stderr:
                raise SystemExit(f"{name}: unexpected exit {result.returncode}: {result.stderr}")
            print(f"{name}: {result.stderr.strip()}", flush=True)
        finally:
            path.write_text(source)
            compile_target(target)

if __name__ == "__main__":
    main()
