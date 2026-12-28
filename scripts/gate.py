#!/usr/bin/env python3
"""Run the Crust firmware checks from the checkout under test. See gate.md."""
import argparse
import contextlib
import fcntl
import json
import os
from pathlib import Path
import shutil
import signal
import subprocess
import sys
import time

import cost
import gate_evidence as evidence
import gate_store
import idiom_ratchet

STAGES = ("format", "rust", "idiom", "host", "default", "ports", "analysis", "stack",
          "release_stack", "boards", "ui_oracle", "capture", "compare", "heap")
BOARDS = ("sticky", "x4pro", "x4c", "papermono", "metalio_eink4", "eego_a4",
          "picco", "onepage", "ws397")
UI = Path("test/ui_screens")
BUILD = Path(".pio/build")


def default_slots():
    # The machine's shared pool: two thirds of its cores (testing-debugging.md).
    count = max(1, (os.cpu_count() or 1) * 2 // 3)
    return [Path(f"/tmp/crust/emulator.slot{number}") for number in range(1, count + 1)]


def revision(ref):
    return subprocess.check_output(
        ["git", "rev-parse", "--verify", "--end-of-options", ref + "^{commit}"],
        text=True).strip()


@contextlib.contextmanager
def exclusive(path):
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        yield


@contextlib.contextmanager
def slot(paths, owner=None):
    del owner  # Kept for callers of the old directory-lock API.
    for path in paths:
        path.parent.mkdir(parents=True, exist_ok=True)
    while True:
        for path in paths:
            with path.open("a") as lock:
                try:
                    fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
                except BlockingIOError:
                    continue
                try:
                    yield
                finally:
                    fcntl.flock(lock, fcntl.LOCK_UN)
                return
        time.sleep(60)


class Gate:
    def __init__(self, args):
        self.args = args
        self.out = args.out
        self.base = None
        self.source = args.source
        self.env = dict.fromkeys(("CARGO_BUILD_JOBS", "CMAKE_BUILD_PARALLEL_LEVEL",
                                  "CTEST_PARALLEL_LEVEL", "RUST_TEST_THREADS"), str(args.jobs))
        self.env["RUSTC_BOOTSTRAP"] = "1"
        self.summary = dict(cwd=str(Path.cwd()), stages={}, environment=self.env, groups=args.groups,
                            machines=args.machines)

    def save(self):
        tmp = self.out / "summary.tmp"
        tmp.write_text(json.dumps(self.summary, indent=2) + "\n")
        tmp.replace(self.out / "summary.json")

    def command(self, *argv, cwd=".", log=None, output=None, env=None, emulator=False):
        log = log or f"{self.name}-{len(self.stage['commands']) + 1}.log"
        entry = dict(argv=list(map(str, argv)), cwd=cwd, log=log, environment=env or {},
                     exit_status=None)
        self.stage["commands"].append(entry)
        if output:
            entry["stdout"] = output
        self.save()
        start = time.monotonic()
        try:
            with contextlib.ExitStack() as files:
                stream = files.enter_context((self.out / log).open("wb"))
                stdout = files.enter_context((self.out / output).open("wb")) if output else stream
                code = cost.execute(entry["argv"], entry=entry, capture=emulator, cwd=cwd,
                                    stdout=stdout, stderr=stream,
                                    env={**os.environ, **self.env, **entry["environment"]})
                if code:
                    raise RuntimeError(f"exit {code}, see {log}")
        finally:
            entry["seconds"] = round(time.monotonic() - start, 3)

    def run(self, names):
        stages = self.summary["stages"]
        for name in names:
            stages[name] = dict(result="not_run", commands=[], exit_status=None, seconds=0)
        self.summary["result"] = "running"
        self.summary["argv"] = sys.argv
        try:
            self.head = revision("HEAD")
            self.parent = revision(self.args.parent)
            self.summary.update(revision=self.head, parent=self.parent)
        except (OSError, subprocess.CalledProcessError) as exc:
            self.summary.update(result="failed", reason=str(exc))
            self.save()
            print(f"Cannot resolve revisions: {exc}", file=sys.stderr)
            return 1
        self.save()
        for name in names:
            self.name, self.stage = name, stages[name]
            start = time.monotonic()
            print(f"{name} ...", flush=True)
            try:
                self.stage["result"] = "running"
                self.save()
                getattr(self, name)()
                self.stage.update(result="passed", exit_status=0)
            except (Exception, KeyboardInterrupt) as exc:
                missing = isinstance(exc, FileNotFoundError)
                commands = self.stage["commands"]
                code = commands[-1]["exit_status"] if commands else None
                self.stage.update(result="not_run" if missing else "failed",
                                  reason=str(exc) or type(exc).__name__,
                                  exit_status=None if missing else code or 1)
                self.summary["result"] = "failed"
                for later in names[names.index(name) + 1:]:
                    stages[later]["reason"] = f"stopped at {name}"
                print(f"{name} {self.stage['result']}: {self.stage['reason']}", file=sys.stderr)
                return 1
            finally:
                self.stage["seconds"] = round(time.monotonic() - start, 3)
                (self.out / f"{name}.json").write_text(json.dumps(self.stage, indent=2) + "\n")
                self.save()
        self.summary["result"] = "passed"
        self.save()
        return 0

    def format(self):
        self.command("git", "diff", "--quiet", "HEAD")
        self.command(shutil.which("clang-format-21") or "clang-format", "--version")
        self.command("./bin/clang-format-fix")
        self.command("git", "diff", "--exit-code")
        self.command("cargo", "fmt", "--check", cwd="rust")

    def rust(self):
        self.command("cargo", "test", "--locked", "-p", "xp-core", "-p", "xp-layout",
                     "-p", "xp-gif", "-p", "xp-ui", "-p", "xp-display", cwd="rust")

    def idiom(self):
        self.command(*idiom_ratchet.CLIPPY, cwd="rust", output="clippy.jsonl")
        self.command("python3", "scripts/idiom_ratchet.py", "check", "--clippy",
                     self.out / "clippy.jsonl", "--json", output="idiom-counts.json")

    def host(self):
        self.command("python3", "-m", "unittest", "discover", "-s", "test", "-p", "test_firmware_stats.py")
        self.command("python3", "-m", "unittest", "discover", "-s", "test", "-p", "test_gate.py", log="gate-tests.log")
        self.command("node", "--test", "test/firmware_comment.test.js")
        # The capture tools and their case lists. CTest runs only test_theme_repeats.py.
        self.command("python3", "-m", "unittest", "discover", "-s", UI, "-p", "test_*.py", log="ui-screens.log")
        options = []
        if sys.platform == "darwin":
            self.command("rustc", "--print", "target-libdir", cwd="rust", log="libdir.log")
            nm = Path((self.out / "libdir.log").read_text().strip()).parent / "bin/llvm-nm"
            if not nm.is_file():
                raise FileNotFoundError(f"Rust llvm-tools missing: {nm}")
            options.append(f"-DXP_TEST_NM={nm}")
        # CMake honors a logical PWD (e.g. /tmp on macOS). Reader fixtures
        # compare their own paths with the resolved checkout root.
        self.command("cmake", "-S", "test", "-B", "build/test", "-G", "Ninja",
                     "-DCMAKE_BUILD_TYPE=Release", *options, env={"PWD": str(Path.cwd())})
        self.command("test/run_host_tests.sh", "default", "build/test", log="host.log")

    def pio(self, profile, log, *command):
        program = ["pio"]
        # The pinned platform installs tools under core_dir/tools, outside packages_dir.
        if profile in BOARDS:
            kind = profile if profile in ("sticky", "onepage") else "prebuilt"
            core = self.args.cores.resolve() / kind
            directory = self.args.board_dir / profile
            # A fresh penv otherwise installs the latest Core for nested
            # builds, which can replace SCons while the outer build uses it.
            env = {"UV_CONSTRAINT": str(Path(__file__).resolve().with_name("gate-pio.txt")),
                   "PLATFORMIO_PACKAGES_DIR": str(core / "packages"),
                   "PLATFORMIO_PLATFORMS_DIR": str(core / "platforms"),
                   "PLATFORMIO_CACHE_DIR": str(core / ".cache")}
        else:
            core = Path(os.getenv("PLATFORMIO_CORE_DIR", Path.home() / ".platformio")).resolve()
            # Isolate check's automatic cleanup and keep the cached framework's
            # sdkconfig.h from hiding C3 code during analysis.
            checking = command[0] == "check"
            directory = (BUILD.parent / "check" if checking else BUILD).resolve()
            packages = core / ("cppcheck-packages" if checking else "packages")
            env = {"PLATFORMIO_PACKAGES_DIR": os.getenv("PLATFORMIO_PACKAGES_DIR", str(packages))}
            if checking:
                program = ["python3", Path(__file__).with_name("pio_check.py"), "--jobs", self.args.jobs]
                command = command[1:]
        env.update(PLATFORMIO_CORE_DIR=str(core), PLATFORMIO_BUILD_DIR=str(directory))
        with exclusive(core / ".crust-gate.lock"):
            self.command(*program, *command, log=log, env=env)

    def build(self, profile, log):
        self.pio(profile, log, "run", "--disable-auto-clean", "-e", profile, "-j", self.args.jobs)

    def boards(self):
        for profile in self.args.boards:
            self.build(profile, profile + ".log")

    def default(self):
        self.build("default", "pio.log")
        self.command("python3", ".github/scripts/firmware-stats.py", self.out / "pio.log",
                     "default", self.head, BUILD / "default/firmware.bin", self.parent,
                     output="firmware-stats.json")
        self.stage["after"] = evidence.stats(self.out)
        self.stage["image_sha256"] = evidence.digest(BUILD / "default/firmware.bin")
        self.stage["check_build"] = os.getenv("CRUST_CHECK_BUILD") == "1"
        self.freeze("default", "default-build")
        if self.base:
            self.stage["before"] = evidence.stats(self.base / "image")

    def analysis(self):
        self.pio("default", "check.log", "check", "--fail-on-defect", "low",
                 "--fail-on-defect", "medium", "--fail-on-defect", "high")

    def ports(self):
        # The shared default includes X4. Match check_rust_ports_build.py's
        # feature selection from rust_display_features.py.
        self.command("python3", "scripts/check_rust_ports.py", "--ssd1677-resident")
        self.command("python3", "scripts/check_service_logs.py")

    def stack(self):
        self.command("python3", "test/stack_routes/audit.py", "--elf", BUILD / "default/firmware.elf",
                     "--out", self.out / "stack-audit", log="stack.log")
        if self.base:
            before, after = map(evidence.stack_totals, (self.base / "image", self.out))
            self.stage["changed_routes"] = evidence.differences(before, after)
            self.stage["routes"] = len(after)

    def release_stack(self):
        elf = self.args.release_elf
        if elf is None:
            self.build("gh_release", "gh_release.log")
            elf = BUILD / "gh_release/firmware.elf"
        self.command("python3", "test/stack_routes/audit.py", "--gh-release", "--elf", elf,
                     "--out", self.out / "stack-gh-release", log="release-stack.log")

    def ui_oracle(self):
        self.build("ui_oracle", "ui.log")
        self.stage["check_build"] = os.getenv("CRUST_CHECK_BUILD") == "1"
        self.freeze("ui_oracle", "capture-build")

    def freeze(self, profile, name):
        snapshot = self.out / name
        snapshot.mkdir()
        for artifact in evidence.ARTIFACTS:
            shutil.copyfile(BUILD / profile / artifact, snapshot / artifact)
            (snapshot / artifact).chmod(0o444)
        snapshot.chmod(0o555)
        self.stage["artifacts"] = gate_store.artifacts(snapshot)

    def baseline(self):
        # One commit can have different image bytes on different machines. Take
        # the image of the parent by commit, then its captures by image hash.
        store = gate_store.Store(self.args.store)
        self.base = self.out / "parent"
        self.base.mkdir()
        wanted = [("default", "image", {"default", "stack"}), ("ui_oracle", "capture-build", {"capture", "compare", "heap"})]
        images = {}
        for profile, name, stages in wanted:
            if not stages.intersection(self.args.stages):
                continue
            _, value = gate_store.get_image(store, self.parent, profile, True, self.base / name)
            if value is None:
                raise ValueError(f"No stored {profile} image for parent {self.parent} with this platformio.local.ini")
            if value["artifacts"] != gate_store.artifacts(self.base / name):
                raise ValueError(f"Stored {profile} image has other hashes than its record")
            images[profile] = value["artifacts"]
        if "default" in images:
            if os.getenv("CRUST_CHECK_BUILD") != "1":
                raise ValueError("Set CRUST_CHECK_BUILD=1: the stored parent is a check build")
            # A parent without its reports cannot be compared.
            evidence.stats(self.base / "image")
            evidence.stack_totals(self.base / "image")
        self.summary["baseline"] = images

    def publish(self):
        """Store the images and reports of a passed run of HEAD."""
        source = self.args.publish.resolve()
        summary = evidence.read(source / "summary.json")
        if summary["result"] != "passed" or summary["revision"] != self.head:
            raise ValueError("Publication requires successful results for HEAD")
        gate_store.clean_commit(self.head)
        store = gate_store.Store(self.args.store)
        passed = {name for name, stage in summary["stages"].items() if stage["result"] == "passed"}
        published = {}
        # The next unit needs the size and the stack routes of its parent.
        for profile, name, stages in (("default", "default-build", {"default", "stack"}),
                                      ("ui_oracle", "capture-build", {"ui_oracle"})):
            if not stages <= passed:
                continue
            stage = summary["stages"][profile]
            if gate_store.artifacts(source / name) != stage["artifacts"]:
                raise ValueError(f"Snapshot changed after build: {name}")
            reports = {}
            if profile == "default":
                evidence.stats(source)
                evidence.stack_totals(source)
                files = [source / f for f in ("summary.json", "pio.log", "firmware-stats.json", "stack.log",
                                              "ports-1.log", "check.log")]
                files += sorted((source / "stack-audit").rglob("*.json"))
                reports = {str(f.relative_to(source)): f for f in files if f.is_file()}
            key = gate_store.image_key(self.head, profile, stage.get("check_build", False))
            new = gate_store.put_image(store, key, source / name, reports)
            published[profile] = "stored" if new else "already stored, kept the first image"
        if not published:
            raise ValueError("Nothing to publish: the run needs the stages default and stack, or ui_oracle")
        self.summary["published"] = published

    def input_stage(self, name):
        if name in self.args.stages:
            return self.out, self.summary["stages"][name]
        if not self.args.source:
            raise FileNotFoundError(f"Select {name} or provide its previous run with --source")
        summary = evidence.read(self.source / "summary.json")
        if summary["revision"] != self.head:
            raise ValueError("Source run is from a different candidate revision")
        stage = summary["stages"].get(name, {})
        if stage.get("result") != "passed":
            raise ValueError(f"Missing successful {name} stage in source run")
        return self.source, stage

    def capture(self):
        root, ui = self.input_stage("ui_oracle")
        build = root / "capture-build"
        if not self.args.identity or not self.args.identity.is_file():
            raise FileNotFoundError("Supply --identity pointing to emulator-identity.json")
        for name in evidence.ARTIFACTS:
            if not (build / name).is_file() or (build / name).stat().st_mode & 0o222:
                raise ValueError(f"Missing or writable snapshot file: {build / name}")
            if evidence.digest(build / name) != ui["artifacts"][name]:
                raise ValueError(f"Snapshot changed after build: {name}")
        with slot(self.args.slots):
            self.screens(build, self.out / "before", "capture.log")
            if self.base:
                self.screens(self.base / "capture-build", self.base / "before", "capture-parent.log")
        self.stage["manifest_sha256"] = evidence.digest(self.out / "before/manifest.json")

    def selection(self):
        """Options for capture and comparison. Without --machines the tools take X3."""
        return [*(["--machines", *self.args.machines] if self.args.machines else []),
                *(["--groups", *self.args.groups] if self.args.groups else [])]

    def screens(self, build, out, log):
        """Capture one side. With a store, run only the cases that it lacks."""
        selection = self.selection()
        jobs = min(4, self.args.jobs)
        if self.args.store:
            argv = [Path(gate_store.__file__), "capture", "--store", self.args.store, "--jobs", jobs,
                    "--recheck", self.args.recheck, *selection]
        elif self.args.groups:
            argv = [UI / "capture.py", *selection]
        else:
            argv = [UI / "matrix.py", "--jobs", jobs, *selection]
        if self.args.gdb:
            argv += ["--gdb", self.args.gdb]
        self.command(sys.executable, *argv, "--build", build, "--emulator-identity", self.args.identity,
                     "--out", out, log=log, emulator=True)
        manifest = evidence.read(out / "manifest.json")
        if "store" in manifest:
            self.stage.setdefault("store", {})[log] = manifest["store"]

    def candidate(self):
        root, capture = self.input_stage("capture")
        path = root / "before"
        if evidence.digest(path / "manifest.json") != capture["manifest_sha256"]:
            raise ValueError("Candidate manifest changed after capture")
        return path

    def compare(self):
        if not (self.base / "before").exists():
            # The candidate came from an earlier run through --source.
            if not self.args.identity or not self.args.identity.is_file():
                raise FileNotFoundError("Supply --identity pointing to emulator-identity.json")
            with slot(self.args.slots):
                self.screens(self.base / "capture-build", self.base / "before", "capture-parent.log")
        selection = self.selection()
        result = self.out / "comparison.json"
        self.command(sys.executable, UI / "compare.py", self.base / "before", self.candidate(),
                     "--json", result, *selection)
        self.stage["comparison"] = {k: v for k, v in evidence.read(result).items() if k != "results"}

    def heap(self):
        if "compare" not in self.args.stages:
            self.compare()
        log = "heap-evidence.log"
        try:
            self.command(sys.executable, evidence.__file__, self.base / "before", self.candidate(),
                         *(self.args.groups or []), log=log, output="heap-pairs.json")
        except RuntimeError as exc:
            raise ValueError(f"{exc}: {(self.out / log).read_text().strip()}") from exc
        pairs = evidence.read(self.out / "heap-pairs.json")
        if not pairs:
            raise ValueError("No selected heap cases")
        empty = [key for key, row in pairs.items() if row.get("no_heap_marks") is True]
        self.stage["no_heap_marks"] = empty
        self.stage["screens"] = len(pairs) - len(empty)
        self.stage["paired"] = sum(bool(row.get("delta")) for row in pairs.values())
        if self.stage["paired"] != self.stage["screens"]:
            raise ValueError("Incomplete heap comparisons in heap-pairs.json")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--parent", default="HEAD^")
    parser.add_argument("--stages", choices=STAGES, nargs="+", default=STAGES)
    parser.add_argument("--boards", choices=BOARDS, nargs="+", default=BOARDS)
    parser.add_argument("--jobs", "-j", type=int, default=3)
    parser.add_argument("--cores", type=Path, default=Path.home() / ".platformio/crust-gate")
    parser.add_argument("--board-dir", type=Path)
    parser.add_argument("--release-elf", type=Path,
                        help="reuse the join's gh_release ELF and adjacent map in release_stack")
    parser.add_argument("--groups", nargs="+")
    parser.add_argument("--machines", choices=("x3", "x4"), nargs="+", help="emulated boards (default: x3)")
    parser.add_argument("--store", type=Path, help="shared store of parent images and captures")
    parser.add_argument("--recheck", type=float, default=2, help="percent of stored captures to repeat")
    parser.add_argument("--gdb", type=Path, help="GDB with Python support for the captures")
    parser.add_argument("--publish", type=Path, help="store the images of a passed HEAD run instead of running checks")
    parser.add_argument("--source", type=Path, help="earlier run supplying a snapshot or capture")
    parser.add_argument("--identity", type=Path, help="emulator-identity.json")
    parser.add_argument("--slots", type=Path, nargs="+", help="alternative slot lock files")
    args = parser.parse_args()
    names = [name for name in STAGES if name in args.stages]
    if args.publish:
        if args.stages is not STAGES or args.groups or args.machines or args.source:
            parser.error("publication takes no stage selection")
        names = ["publish"]
    elif args.store:
        names.insert(0, "baseline")
    if not args.store and {"publish", "compare", "heap"}.intersection(names):
        parser.error("supply --store for publication or comparison")
    if not args.slots:
        args.slots = default_slots()
    if args.jobs < 1:
        parser.error("jobs must be positive")
    if args.store:
        args.store = args.store.resolve()
        if args.store.is_relative_to(Path.cwd()):
            parser.error("use a store outside the repository")
    args.out = args.out.resolve()
    if args.out.is_relative_to(Path.cwd()):
        parser.error("use a fresh output directory outside the repository")
    args.board_dir = (args.board_dir or args.out / "boards").resolve()
    if args.out.exists():
        parser.error(f"output already exists: {args.out}")
    args.out.mkdir(parents=True)
    gate = Gate(args)
    with exclusive(Path(".pio/gate.lock")):
        try:
            return gate.run(names)
        finally:
            cost.finish(gate.summary)
            gate.save()


if __name__ == "__main__":
    signal.signal(signal.SIGTERM, signal.default_int_handler)
    signal.signal(signal.SIGHUP, signal.default_int_handler)
    raise SystemExit(main())
