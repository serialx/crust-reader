#!/usr/bin/env python3
"""Print due mutation registrations from a CTest tree configured at HEAD."""
import argparse
import json
from pathlib import Path
import re
import subprocess

if __package__:
    from .select_tests import changes
else:
    from select_tests import changes


FFI = Path("rust/crates/xp-ffi/src")
EPUB = FFI / "app/epub"


def registrations(build):
    raw = subprocess.check_output(["ctest", "--test-dir", build, "--show-only=json-v1",
                                   "-L", "^mutation$"])
    tests = json.loads(raw)["tests"]
    if not tests:
        raise ValueError("no mutation registrations; configure the host tests first")
    return tests


def reader_sources(driver, command):
    """Reader drivers name Rust files from the repository, workspace or EPUB root."""
    text = driver.read_text()
    if driver.name == "test_shared_input_nav.py" and "input" in command:
        driver = driver.with_name("test_input_session.py")
        if not driver.is_file():
            return set()
        text = driver.read_text()
    owners = set()
    for token in re.findall(r"\b[\w./-]+\.rs\b", text):
        path = Path(token)
        if token.startswith("crates/"):
            path = Path("rust") / token
        elif token.startswith("app/epub/"):
            path = FFI / token
        elif "/" not in token:
            path = EPUB / token
        if path.is_relative_to("rust/crates") and "test_support" not in path.parts:
            owners.add(path)
    # The parent drivers build their paths from a tuple of module names.
    if driver.name in {"test_menu_parent.py", "test_child_parent.py"}:
        modules = re.search(r"name \+ '\.rs'\)\s+for name in \(([^)]+)\)", text)
        if not modules:
            return set()
        owners.update(EPUB / (name + ".rs") for name in re.findall(r"'(\w+)'", modules[1]))
    owners.update(map(Path, re.findall(r"\b(?:src/activities/reader/RustEpubResources\.cpp|"
                                      r"test/ui_runtime/native_oracle/[\w.]+\.txt)", text)))
    if driver.name == "test_link_text_helpers.py":
        owners.discard(EPUB / ("text.rs" if "link-hit" in command else "links.rs"))
    return owners


def inputs(command):
    """Return paths relative to the checkout. An empty set means always due."""
    drivers = [Path(arg).resolve().relative_to(Path.cwd()) for arg in command
               if arg.endswith(".py") and Path(arg).resolve().is_relative_to(Path.cwd() / "test")]
    if len(drivers) != 1 or not drivers[0].is_file():
        return set()
    driver = drivers[0]
    folder = driver.parent
    harness = {driver}
    if folder == Path("test/reader_lifecycle"):
        owners = reader_sources(driver, command)
        text = driver.read_text()
        # Include local helpers, dynamic imports and native fixture sources.
        for name in re.findall(r"\b(?:from|import) (\w+)", text):
            helper = folder / (name + ".py")
            if helper.is_file():
                harness.add(helper)
        for name in re.findall(r"\b[\w.-]+\.(?:py|inc|cpp|h)\b", text):
            if (folder / name).is_file():
                harness.add(folder / name)
        for source in re.findall(r"native_text\(['\"]([^'\"]+)", text):
            frozen = Path("test/reader_children/native_oracle") / (source + ".txt")
            if frozen.is_file():
                harness.add(frozen)
        harness.update(map(Path, re.findall(r"rust/crates/[\w/-]+/test_support/[\w/]+\.rs", text)))
    elif driver == Path("test/display_trace/mutation_check.py"):
        source = "papermono.rs" if "cancellation" in command else "uc8253.rs"
        owners = {Path("rust/crates/xp-display/src") / source}
    elif driver == Path("test/text_golden/owner_mutations.py"):
        # clock_methods.py generates both mutated .inc files from this pair.
        harness.add(folder / "clock_methods.py")
        owners = {Path("src/components/SimpleScreenPresentation" + ext) for ext in (".cpp", ".h")}
    elif driver == Path("test/font_pack/run.py"):
        harness.update({folder / "descriptors.cpp", Path("lib/EpdFont/scripts/share_builtin_tables.py")})
        harness.update(Path("lib/EpdFont/builtinFonts").glob("*.h"))
        harness.update(folder.glob("*.py"))
        harness.update(folder.glob("*.rs"))
        owners = {Path("rust/crates/xp-core/src") / name for name in
                  ("font/mod.rs", "font/raw.rs", "font/cache.rs", "font/stream.rs", "glyph/source.rs")}
        owners.update(FFI / name for name in ("ui_plan.rs", "ui_plan/files.rs", "ui_plan/signature.rs",
                                              "page_render/gray.rs", "app/status_glyphs.rs"))
    elif driver == Path("test/settings_section_wire/test_archive.py"):
        owners = {folder / name for name in ("layout.py", "pin_image.py", "verify_profiles.py", "verify_runs.py")}
    else:
        return set()
    if not owners or not all(path.is_file() for path in owners | harness):
        return set()
    return {str(path) for path in owners | harness}


def report(tests, paths):
    due = 0
    for test in tests:
        sources = inputs(test.get("command", []))
        if not sources:
            reason = "always due (unknown owners)"
        elif changed := sources & paths:
            reason = ", ".join(sorted(changed))
        else:
            continue
        print(f"{test['name']}: {reason}")
        due += 1
    print(f"{due} due of {len(tests)}, {len(tests) - due} not due")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("base", metavar="BASE")
    parser.add_argument("head", metavar="HEAD")
    parser.add_argument("--build", type=Path, default=Path("build/test"))
    args = parser.parse_args()
    try:
        paths, _ = changes(args.base, args.head, None)
        report(registrations(args.build), paths)
    except (OSError, subprocess.CalledProcessError, ValueError) as exc:
        parser.error(str(exc))


if __name__ == "__main__":
    main()
