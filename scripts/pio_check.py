#!/usr/bin/env python3
"""`pio check` with one cppcheck per source running in parallel, and a cache.

usage: pio_check.py [--jobs N] [--cache DIR | --no-cache] [pio check options]

PlatformIO still selects the files, builds each command line, reads the output
and decides the result. This file only changes how its loop starts cppcheck.

The cache (default ~/.cache/crust/cppcheck, shared by all checkouts) holds
only results without a finding, so a source with a finding is analysed again on
every run. An entry belongs to one cppcheck binary, command line, source file,
set of include paths and set of cppcheck-suppress comments. Within it cppcheck
compares the tokens of the source and all its headers (--cppcheck-build-dir).
"""
import argparse
from concurrent.futures import ThreadPoolExecutor
import copy
import hashlib
import os
from pathlib import Path
import re
import shutil
import sys
import tempfile
import threading

DEFAULT_CACHE = Path.home() / ".cache/crust/cppcheck"
SOURCE_SUFFIXES = {".c", ".cc", ".cpp", ".cxx", ".h", ".hh", ".hpp", ".hxx"}


def suppressions(project):
    """Hash the inline suppressions, which are comments and so not tokens."""
    digest = hashlib.sha256()
    for name in ("src", "lib", "include"):
        for path in sorted((project / name).rglob("*")):
            if path.suffix in SOURCE_SUFFIXES and path.is_file():
                data = path.read_bytes()
                if b"cppcheck-suppress" in data:
                    digest.update(str(path.relative_to(project)).encode() + b"\0" + data)
    return digest.hexdigest()


def entry_key(command, project, source, fixed):
    """Name a cache entry by everything the token comparison does not see."""
    digest = hashlib.sha256(fixed.encode())
    for argument in command:
        if argument.startswith("--includes-file="):
            argument = "--includes-file=" + Path(argument.split("=", 1)[1]).read_text()
        digest.update(argument.replace(str(project), "<project>").encode() + b"\0")
    digest.update(os.path.relpath(source, project).encode())
    return digest.hexdigest()


def results(directory):
    """Read the result files, NAME.a1 and so on; the others hold no findings."""
    return {path.name: path.read_bytes() for path in directory.iterdir() if re.fullmatch(r"\.a\d+", path.suffix)}


def is_clean(found):
    """Accept only complete result files that hold no finding."""
    return bool(found) and all(b"</analyzerinfo>" in data and b"<error" not in data for data in found.values())


def analyse(tool, command, cache, key):
    if cache is None:
        tool.execute_check_cmd(command)
        return
    entry = cache / key[:2] / key
    cache.mkdir(parents=True, exist_ok=True)
    # Work on a private copy: another checkout may use the entry at this time.
    with tempfile.TemporaryDirectory(dir=cache, prefix="run-") as directory:
        work = Path(directory) / "build"
        try:
            shutil.copytree(entry, work)
        except FileNotFoundError:
            shutil.rmtree(work, ignore_errors=True)
            work.mkdir()
        before = results(work)
        tool.execute_check_cmd([command[0], f"--cppcheck-build-dir={work}", *command[1:]])
        after = results(work)
        if tool._bad_input or tool._defects or not is_clean(after):
            return
        if before == after:
            os.utime(entry)
            return
        entry.parent.mkdir(exist_ok=True)
        old = Path(directory) / "old"
        try:
            entry.rename(old)
        except FileNotFoundError:
            pass
        try:
            work.rename(entry)
        except OSError:
            pass  # Another run stored the entry first.


def parallel_check(jobs, cache):
    def check(self, on_defect_callback=None):
        files = self.get_project_target_files(self.project_dir, self.options["src_filters"])
        work = [(language, source) for language in ("c", "c++") for source in files[language]]
        if not work:
            print("Error: Nothing to check.")
            return True
        project = Path(self.project_dir).resolve()
        lock = threading.Lock()
        fixed = None

        def one(item):
            nonlocal fixed
            language, source = item
            tool = copy.copy(self)
            tool._buffer, tool._defects, tool._bad_input = "", [], False
            tool._on_defect_callback = None
            command = tool.configure_command(language, source)
            if cache is None:
                key = None
            else:
                with lock:
                    if fixed is None:
                        binary = hashlib.sha256(Path(command[0]).read_bytes()).hexdigest()
                        fixed = binary + suppressions(project)
                key = entry_key(command, project, source, fixed)
            analyse(tool, command, cache, key)
            return tool

        with ThreadPoolExecutor(jobs) as pool:
            tools = list(pool.map(one, work))
        # Report in the order of the serial loop.
        for tool in tools:
            self._bad_input = self._bad_input or tool._bad_input
            for defect in tool._defects:
                self._defects.append(defect)
                if on_defect_callback:
                    on_defect_callback(defect)
        print(f"Analysed {len(work)} sources, {jobs} at a time")
        self.clean_up()
        return self._bad_input

    return check


def pio_python():
    """Return the interpreter of the `pio` command on PATH."""
    pio = shutil.which("pio")
    if pio is None:
        raise FileNotFoundError("pio is not on PATH")
    with open(pio, "rb") as script:
        line = script.readline().decode(errors="replace").strip()
    if not line.startswith("#!"):
        raise FileNotFoundError(f"cannot find the Python of {pio}")
    return line[2:]


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--jobs", type=int, default=os.cpu_count() or 1)
    parser.add_argument("--cache", type=Path, default=DEFAULT_CACHE)
    parser.add_argument("--no-cache", action="store_const", dest="cache", const=None)
    args, options = parser.parse_known_args()
    if args.jobs < 1:
        parser.error("jobs must be positive")
    try:
        from platformio.__main__ import main as platformio
        from platformio.check.tools.cppcheck import CppcheckCheckTool
    except ImportError:
        if os.environ.get("CRUST_PIO_CHECK_RESTARTED"):
            raise
        try:
            python = pio_python()
        except OSError as error:
            sys.exit(f"pio_check: {error}")
        os.execve(python, [python, *sys.argv], {**os.environ, "CRUST_PIO_CHECK_RESTARTED": "1"})
    CppcheckCheckTool.check = parallel_check(args.jobs, args.cache and args.cache.resolve())
    sys.argv = ["pio", "check", *options]
    return platformio()


if __name__ == "__main__":
    sys.exit(main())
