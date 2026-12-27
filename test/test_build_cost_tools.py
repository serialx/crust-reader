"""Host tests for the tools that make builds and checks cheaper. No PlatformIO."""
import fcntl
import json
import os
from pathlib import Path
import re
import resource
import runpy
import signal
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import Mock, patch

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
import compiler_cache
import pio_check
import release_slot
from release_slot import git


def program(path, text):
    path.write_text(text)
    path.chmod(0o755)
    return path


class Directory(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name).resolve()


class ReleaseSlot(Directory):
    def setUp(self):
        super().setUp()
        self.owner, self.slot = self.root / "owner", self.root / "slot"
        sdk = self.root / "sdk"
        for repo in (self.owner, sdk):
            repo.mkdir()
            git(repo, "init", "-q")
            git(repo, "config", "user.name", "Test")
            git(repo, "config", "user.email", "test@example.invalid")
            (repo / ".gitignore").write_text(".pio\n*.generated.h\nplatformio.local.ini\n")
            git(repo, "add", ".gitignore")
            git(repo, "commit", "-qm", "base")
        self.sdk = git(sdk, "rev-parse", "HEAD")
        git(self.owner, "-c", "protocol.file.allow=always", "submodule", "add", "-q", str(sdk), "freeink-sdk")
        git(self.owner, "commit", "-qm", "sdk")
        self.commit = git(self.owner, "rev-parse", "HEAD")
        self.record = self.prepare()

    def prepare(self, package="installed"):
        return release_slot.prepare(self.owner, self.slot, self.commit, self.sdk, package)

    def test_reject_dirty_caller_unknown_commit_and_existing_destination(self):
        with patch.object(release_slot, "ROOT", self.owner), patch.object(release_slot, "heavy_lock") as lock:
            with self.assertRaises(subprocess.CalledProcessError):
                release_slot.run("missing", self.root / "out")
            with self.assertRaisesRegex(ValueError, "new output"):
                release_slot.run(self.commit, self.root)
            (self.owner / "extra").touch()
            with self.assertRaisesRegex(ValueError, "dirty"):
                release_slot.run(self.commit, self.root / "out")
            lock.assert_not_called()

    def test_refuse_dirty_slot_local_config_package_and_wrong_sdk(self):
        with self.assertRaisesRegex(ValueError, "package"):
            self.prepare("changed")
        with self.assertRaisesRegex(ValueError, "wrong freeink-sdk"):
            release_slot.prepare(self.owner, self.slot, self.commit, "0" * 40, "installed")
        for name, reason in (("platformio.local.ini", "local.ini"), ("survive", "dirty"),
                             ("freeink-sdk/edit", "dirty"), ("forgotten.generated.h", "ignored input")):
            path = self.slot / name
            path.touch()
            with self.assertRaisesRegex(ValueError, reason):
                self.prepare()
            path.unlink()

    def test_clean_only_owned_outputs_and_detect_stale_input(self):
        output = self.slot / release_slot.PROFILE
        output.mkdir(parents=True)
        (output / "old.o").touch()
        (self.slot / "src").mkdir()
        header = self.slot / "src/one.generated.h"
        header.write_text("generated")
        with self.assertRaisesRegex(ValueError, "stale"):
            self.prepare()
        self.assertTrue((output / "old.o").is_file())
        state = json.loads(self.record.read_bytes())
        state["generated"] = release_slot.generated(self.slot)
        self.record.write_text(json.dumps(state))
        header.write_text("changed")
        with self.assertRaisesRegex(ValueError, "stale"):
            self.prepare()
        header.write_text("generated")
        (self.owner / "second").touch()
        git(self.owner, "add", "second")
        git(self.owner, "commit", "-qm", "next")
        self.commit = git(self.owner, "rev-parse", "HEAD")
        self.prepare()
        self.assertTrue((self.slot / "second").is_file())
        self.assertFalse(output.exists())
        self.assertFalse(header.exists())

    def test_symlinks_do_not_redirect_cleanup(self):
        outside = self.root / "build/gh_release"
        outside.mkdir(parents=True)
        (outside / "keep").touch()
        (self.slot / ".pio").symlink_to(self.root)
        with self.assertRaisesRegex(ValueError, "physical"):
            self.prepare()
        self.assertTrue((outside / "keep").is_file())
        alias = self.root / "alias"
        alias.symlink_to(self.slot)
        with self.assertRaisesRegex(ValueError, "physical"):
            release_slot.prepare(self.owner, alias, self.commit, self.sdk, "installed")


class ReleaseBuild(Directory):
    def test_empty_core_stops_before_build(self):
        core = self.root / "empty"
        core.mkdir()
        with patch.dict(os.environ, CRUST_RELEASE_CORE=str(core)):
            result = subprocess.run([sys.executable, ROOT / "scripts/release_slot.py", "HEAD",
                                     "--out", self.root / "out"], text=True, capture_output=True)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("CRUST_RELEASE_CORE lacks the installed C3 toolchain", result.stderr)
        self.assertFalse((self.root / "out").exists())

    def test_git_agent_survives_but_build_overrides_do_not(self):
        def execute(argv, *, entry, env, **kwargs):
            self.assertEqual(env["SSH_AUTH_SOCK"], "test-agent")
            self.assertNotIn("SOURCE_DATE_EPOCH", env)
            self.assertNotIn("PLATFORMIO_BUILD_DIR", env)
            self.assertNotIn("CCACHE_DISABLE", env)
            self.assertEqual(env["CRUST_CHECK_BUILD"], "1")
            entry.update(ccache_hits=1, ccache_misses=0)
            return 0

        with patch.dict(os.environ, SSH_AUTH_SOCK="test-agent", SOURCE_DATE_EPOCH="0",
                        PLATFORMIO_BUILD_DIR="other", CCACHE_DISABLE="1"), \
                patch("shutil.which", return_value="ccache"), patch("cost.execute", execute):
            release_slot.build(self.root, release_slot.build_environment(self.root))
        self.assertTrue((self.root / "cost.jsonl").is_file())


class ReleaseLock(Directory):
    def test_custom_core_selects_its_packages_and_holds_its_slot(self):
        core = self.root / "slot-3"
        prefix = str(core / "packages/toolchain-riscv32-esp/bin/riscv32-esp-elf-")
        for tool in (Path(prefix + "gcc"), Path(prefix + "g++"), core / "penv/bin/pio"):
            tool.parent.mkdir(parents=True, exist_ok=True)
            program(tool, "")
        with patch.multiple(release_slot, CORE=core, PREFIX=prefix), patch("shutil.which", return_value="ccache"):
            with (self.root / "slot-3.lock").open("a") as other:
                with release_slot.core_lock():
                    with self.assertRaises(BlockingIOError):
                        self.try_lock(other)
                    env = release_slot.build_environment(self.root)
                    self.assertEqual(env["PLATFORMIO_CORE_DIR"], str(core))
                self.try_lock(other)

    def test_second_caller_waits_and_high_swap_releases_lock(self):
        path = self.root / "lock"
        with patch.object(release_slot, "LOCK", path), patch("subprocess.check_output",
                side_effect=["used = 1501M", "used = 1500M"]), patch("time.sleep") as sleep:
            with path.open("a") as other:
                sleep.side_effect = lambda _: self.try_lock(other)
                with release_slot.heavy_lock():
                    with self.assertRaises(BlockingIOError):
                        self.try_lock(other)
                sleep.assert_called_once()
                self.try_lock(other)

    def try_lock(self, stream):
        fcntl.flock(stream, fcntl.LOCK_EX | fcntl.LOCK_NB)
        fcntl.flock(stream, fcntl.LOCK_UN)


class WolfSettings(Directory):
    def test_first_patch_is_stable_and_changed_setting_is_repaired(self):
        settings = self.root / ".pio/libdeps/default/Arduino-wolfSSL/src/user_settings.h"
        settings.parent.mkdir(parents=True)
        settings.write_text("/* original */\n")
        env = Mock()
        env.subst.return_value = str(self.root)
        module = runpy.run_path(str(ROOT / "scripts/patch_wolfssl.py"),
                                init_globals={"env": env, "Import": lambda _: None})
        first = settings.read_text()
        self.assertEqual(first, "/* original */\n" + module["OVERRIDES"] + "\n")
        os.utime(settings, (1, 1))
        module["patch_user_settings"](settings)
        self.assertEqual(settings.stat().st_mtime, 1)
        settings.write_text(first.replace("FP_MAX_BITS 8192", "FP_MAX_BITS 32768"))
        module["patch_user_settings"](settings)
        self.assertEqual(settings.read_text(), first)


class WebHeaders(Directory):
    def generate(self):
        subprocess.run([sys.executable, "scripts/build_html.py"], cwd=self.root, check=True,
                       stdout=subprocess.DEVNULL)

    def test_only_a_changed_page_gets_a_new_header(self):
        (self.root / "scripts").symlink_to(ROOT / "scripts")
        (self.root / "src").mkdir()
        for name in ("a.js", "b.js"):
            (self.root / "src" / name).write_text("let x = 1;\n")
        self.generate()
        headers = [self.root / f"src/{name}Js.generated.h" for name in "ab"]
        for header in headers:
            os.utime(header, (1, 1))
        kept = headers[0].read_bytes()
        (self.root / "src/b.js").write_text("let x = 2;\n")
        self.generate()
        self.assertEqual(headers[0].stat().st_mtime, 1)
        self.assertEqual(headers[0].read_bytes(), kept)
        self.assertNotEqual(headers[1].stat().st_mtime, 1)
        self.assertNotEqual(headers[1].read_bytes(), kept.replace(b"aJs", b"bJs"))
        headers[0].write_text("damaged")
        self.generate()
        self.assertEqual(headers[0].read_bytes(), kept)


class TranslationKeys(unittest.TestCase):
    def test_build_scripts_scan_the_same_directories(self):
        # A directory missing from the hash would leave Cargo with old tables.
        rust = (ROOT / "rust/crates/xp-core/build.rs").read_text()
        given = re.findall(r'\.arg\(root\.join\("([^"]+)"\)\)', rust)
        watched = re.search(r"for sources in \[([^]]+)\]", rust).group(1)
        hashed = re.search(r"for name in \(([^)]+)\)\]\)", (ROOT / "scripts/build_rust.py").read_text()).group(1)
        self.assertEqual(given, ["src", "lib", "rust/crates"])
        self.assertEqual(re.findall(r'"([^"]+)"', watched), given)
        self.assertEqual(re.findall(r'"([^"]+)"', hashed), given)


class CompilerCache(Directory):
    def test_selection(self):
        ccache = program(self.root / "ccache", "#!/bin/sh\n")
        path = str(self.root)
        self.assertEqual(compiler_cache.find_ccache({"PATH": path}), str(ccache))
        self.assertIsNone(compiler_cache.find_ccache({"PATH": "/nonexistent"}))
        self.assertIsNone(compiler_cache.find_ccache({"PATH": path, "CRUST_CCACHE": "0"}))
        with self.assertRaises(RuntimeError):
            compiler_cache.find_ccache({"PATH": path, "CRUST_CCACHE": "/nonexistent/ccache"})

    def test_launcher_runs_the_compiler_and_follows_its_contents(self):
        ccache = program(self.root / "ccache", '#!/bin/sh\necho "$CCACHE_BASEDIR"\nexec "$@"\n')
        compiler = program(self.root / "g++", '#!/bin/sh\necho "one $1"\nexit 3\n')
        launchers = self.root / "launchers"

        def write():
            compiler_cache.write_launchers(launchers, ccache, [compiler], self.root)
            return (launchers / "g++").read_text()

        first = write()
        result = subprocess.run([launchers / "g++", "a b"], stdout=subprocess.PIPE, text=True)
        self.assertEqual((result.returncode, result.stdout), (3, f"{self.root}\none a b\n"))
        os.utime(launchers / "g++", (1, 1))
        self.assertEqual(write(), first)
        self.assertEqual((launchers / "g++").stat().st_mtime, 1)
        program(compiler, '#!/bin/sh\necho "two $1"\n')
        self.assertNotEqual(write(), first)

    def test_shared_check_refuses_a_cache_override_before_writing_launchers(self):
        # An override can rewrite the compiler's package map after the launcher sets it.
        wrapper = program(self.root / "shared", '#!/bin/bash\nexec ccache "${@//slot-3/slot-4}"\n')
        local = self.root / "slot-3/packages/toolchain-riscv32-esp"
        peer = self.root / "slot-4/packages"
        env = Mock()
        env.IsIntegrationDump.return_value = False
        env.BoardConfig.return_value = {"build.mcu": "esp32c3"}
        env.PioPlatform.return_value.get_package_dir.return_value = str(local)
        env.subst.return_value = str(self.root)
        with (
            patch.dict(os.environ, CRUST_CCACHE=str(wrapper)),
            patch.object(compiler_cache, "shared_c3_inputs", return_value=peer),
            patch.object(compiler_cache, "write_launchers") as write,
        ):
            with self.assertRaisesRegex(RuntimeError, "CRUST_CCACHE.*shared C3"):
                compiler_cache.enable(env)
            write.assert_not_called()

    def test_shared_inputs_keep_the_compilers_package_map_when_switching_slots(self):
        ccache = program(self.root / "ccache", '#!/bin/sh\nexec "$@"\n')
        launchers = self.root / "launchers"
        shared = self.root / "slot-4/packages"
        project_map = f"-ffile-prefix-map={self.root}=."
        for slot in ("slot-2", "slot-3"):
            local = self.root / slot / "packages"
            binary = local / "toolchain-riscv32-esp/bin/g++"
            binary.parent.mkdir(parents=True)
            compiler = program(binary, '#!/bin/sh\nprintf "%s\\n" "$0" "$@"\n')
            compiler_cache.write_launchers(launchers, ccache, [compiler], self.root, shared)
            launcher = launchers / compiler.name
            package_map = f"-ffile-prefix-map={local}=/packages"
            include = f"-I{local}/framework-arduinoespressif32/cores/esp32"
            args = [package_map, project_map, include, "source file.cpp"]
            invoked, *flags = subprocess.check_output([launcher, "-c", *args], text=True).splitlines()
            self.assertEqual(invoked, str(compiler))
            self.assertCountEqual(
                flags,
                [
                    "-c",
                    package_map,
                    project_map,
                    f"-ffile-prefix-map={shared}=/packages",
                    f"-I{shared}/framework-arduinoespressif32/cores/esp32",
                    "source file.cpp",
                ],
            )
            self.assertEqual(subprocess.check_output([launcher, *args], text=True).splitlines(), [invoked, *args])

    @patch.object(sys, "platform", "darwin")
    @patch.dict(os.environ, CRUST_CHECK_BUILD="1", CCACHE_NAMESPACE="caller")
    def test_shared_slot_uses_the_same_maps_and_a_new_cache_namespace(self):
        peer = self.root / "pio-slots/slot-4/packages"
        binary = peer / "toolchain-riscv32-esp/bin/gcc"
        binary.parent.mkdir(parents=True)
        compiler = program(binary, "#!/bin/sh\n")
        env = Mock(__getitem__=Mock(return_value="default"))
        env.BoardConfig.return_value = {"build.mcu": "esp32c3"}
        with patch.object(Path, "home", return_value=self.root):
            shared = compiler_cache.shared_c3_inputs(env, peer)
        self.assertEqual(shared, peer)
        ccache = program(self.root / "ccache", '#!/bin/sh\nprintf "%s\\n" "$CCACHE_NAMESPACE" "$@"\n')
        launchers = self.root / "launchers"
        compiler_cache.write_launchers(launchers, ccache, [compiler], self.root, shared)
        package_map = f"-ffile-prefix-map={peer}=/packages"
        output = subprocess.check_output([launchers / "gcc", package_map, "-c"], text=True)
        expected = ["caller:crust-package-maps-v2", str(compiler), package_map, "-c", package_map]
        self.assertEqual(output.splitlines(), expected)

    def test_prefix_drops_only_the_option_that_ccache_adds(self):
        compiler_cache.write_launchers(self.root / "launchers", "ccache", [], self.root)
        output = subprocess.check_output(
            [self.root / "launchers/ccache-prefix", "printf", "[%s]", "-g", "-fdiagnostics-urls=always", "a b", "", "$x"],
            text=True)
        self.assertEqual(output, "[-g][a b][][$x]")


class CrashReport(unittest.TestCase):
    def run_child(self, code):
        return subprocess.run([sys.executable, ROOT / "test/no_crash_report.py", sys.executable, "-c", code],
                              stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)

    def test_exit_status_and_signal_are_kept(self):
        self.assertEqual(self.run_child("raise SystemExit(17)").returncode, 17)
        crash = "import os, signal; signal.signal(signal.SIGABRT, signal.SIG_DFL); os.abort()"
        self.assertEqual(self.run_child(crash).returncode, -signal.SIGABRT)

    @unittest.skipUnless(sys.platform == "linux", "Linux core limit")
    def test_linux_children_do_not_start_the_core_helper(self):
        if resource.getrlimit(resource.RLIMIT_CORE)[1] == 0:
            self.skipTest("the hard core limit is 0")
        result = self.run_child("import resource; print(resource.getrlimit(resource.RLIMIT_CORE)[0])")
        self.assertEqual(result.stdout, "1\n")

    @unittest.skipUnless(sys.platform == "darwin", "macOS exception port")
    def test_macos_children_have_no_crash_port(self):
        code = """
import ctypes
libc = ctypes.CDLL(None)
task = ctypes.c_uint32.in_dll(libc, "mach_task_self_")
masks, ports, behaviors, flavors = ((ctypes.c_uint32 * 32)() for _ in range(4))
count = ctypes.c_uint32(32)
assert not libc.task_get_exception_ports(task, 1 << 13, masks, ctypes.byref(count), ports, behaviors, flavors)
print(any(ports[:count.value]))
"""
        self.assertEqual(self.run_child(code).stdout, "False\n")


class Analysis(Directory):
    class Tool:
        def __init__(self, finding=False, bad=False):
            self._bad_input, self._defects, self.finding, self.bad = False, [], finding, bad

        def execute_check_cmd(self, command):
            work = Path(command[1].split("=", 1)[1])
            self.reused = (work / "x.a1").exists()
            finding = '<error id="uninitvar"/>' if self.finding else ""
            (work / "x.a1").write_text(f'<analyzerinfo hash="1">{finding}</analyzerinfo>')
            for name in ("x.s1", "checkers.txt", "files.txt"):  # cppcheck 2.20 writes these too.
                (work / name).write_text(str(work))
            self._bad_input = self.bad
            if self.finding:
                self._defects.append("uninitvar")

    def analyse(self, key="key", **options):
        tool = self.Tool(**options)
        pio_check.analyse(tool, ["cppcheck", "x.cpp"], self.root / "cache", key)
        self.assertEqual([p for p in (self.root / "cache").iterdir() if p.name.startswith("run-")], [])
        return tool.reused

    def test_a_clean_result_is_reused(self):
        self.assertFalse(self.analyse())
        self.assertTrue(self.analyse())
        self.assertFalse(self.analyse(key="other"))

    def test_a_finding_or_failed_run_is_never_stored(self):
        for options in (dict(finding=True), dict(bad=True)):
            self.assertFalse(self.analyse(key=str(options), **options))
            self.assertFalse(self.analyse(key=str(options), **options))

    def test_incomplete_or_empty_results_are_not_clean(self):
        self.assertFalse(pio_check.is_clean({}))
        self.assertFalse(pio_check.is_clean({"x.a1": b"<analyzerinfo>"}))
        self.assertTrue(pio_check.is_clean({"x.a1": b"<analyzerinfo></analyzerinfo>"}))

    def test_key_follows_options_includes_and_not_the_checkout(self):
        def key(checkout, option="-DA", include="src", fixed="binary"):
            project = self.root / checkout
            project.mkdir(exist_ok=True)
            includes = self.root / "includes"
            includes.write_text(f"{project}/{include}")
            return pio_check.entry_key(["cppcheck", option, f"--includes-file={includes}", f'"{project}/src/x.cpp"'],
                                       project, project / "src/x.cpp", fixed)

        self.assertEqual(key("one"), key("two"))
        others = {key("one", option="-DB"), key("one", include="lib"), key("one", fixed="newer")}
        self.assertEqual(len(others | {key("one")}), 4)

    def test_removed_suppression_changes_the_fixed_part(self):
        source = self.root / "src/x.cpp"
        source.parent.mkdir()
        source.write_text("// cppcheck-suppress uninitvar\nint x;\n")
        before = pio_check.suppressions(self.root)
        source.write_text("int x;\n")
        self.assertNotEqual(pio_check.suppressions(self.root), before)


FAKE_PIO = """#!{python}
import os, struct
from pathlib import Path
clean = os.environ.get("CRUST_CCACHE") == "0"
assert os.environ["CRUST_CHECK_BUILD"] == "1"
if clean:
    assert not Path(".pio/build").exists() and not os.listdir(os.environ["PLATFORMIO_BUILD_CACHE_DIR"])
if clean and os.environ.get("FAKE") == "fail":
    raise SystemExit(5)
body = b"differs!" if clean and os.environ.get("FAKE") == "differ" else b"the same"
image = bytes([0xE9, 1]) + bytes(22) + struct.pack("<II", 0, 8) + body + bytes(16)
directory = Path(".pio/build/default")
directory.mkdir(parents=True, exist_ok=True)
(directory / "firmware.bin").write_bytes(image)
(directory / "firmware.elf").write_bytes(image)
size = "8" if not clean and os.environ.get("FAKE") == "map" else "4"
(directory / "firmware.map").write_text("Linker script and memory map\\n.flash.text 0x42000020 0x" +
                                       size + "\\n   0x42000020 app_main\\n")
"""


class CachedBuild(Directory):
    def check(self, fake=""):
        program(self.root / "riscv32-esp-elf-objdump",
                "#!/bin/sh\necho ' 0 .flash.text 00000004 42000020'\necho '42000020 g F app_main'\n")
        program(self.root / "pio", FAKE_PIO.format(python=sys.executable))
        environment = {name: value for name, value in os.environ.items()
                       if name not in ("PLATFORMIO_BUILD_DIR", "CRUST_CCACHE")}
        environment.update(PATH=f"{self.root}:{environment['PATH']}", FAKE=fake)
        return subprocess.run([sys.executable, ROOT / "scripts/check_cached_build.py"], cwd=self.root,
                              env=environment, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)

    def test_equal_builds_pass_and_keep_the_cached_directory(self):
        marker = self.root / ".pio/build/ui_oracle/firmware.bin"
        marker.parent.mkdir(parents=True)
        marker.write_bytes(b"other profile")
        result = self.check()
        self.assertEqual(result.returncode, 0, result.stdout)
        self.assertEqual(marker.read_bytes(), b"other profile")
        self.assertEqual([p.name for p in (self.root / ".pio").iterdir()], ["build"])

    def test_wrong_cached_map_fails_even_for_identical_images(self):
        result = self.check("map")
        self.assertEqual(result.returncode, 1, result.stdout)
        self.assertIn("different .flash.text extent", result.stdout)

    def test_a_stale_cached_image_fails_and_both_builds_remain(self):
        result = self.check("differ")
        self.assertEqual(result.returncode, 1, result.stdout)
        for name in ("build", "build-clean"):
            self.assertTrue((self.root / ".pio" / name / "default/firmware.bin").is_file())
        self.assertEqual(self.check().returncode, 2)  # Does not overwrite the evidence.

    def test_failed_clean_build_is_not_a_pass(self):
        result = self.check("fail")
        self.assertEqual(result.returncode, 2, result.stdout)
        self.assertTrue((self.root / ".pio/build/default/firmware.bin").is_file())


if __name__ == "__main__":
    unittest.main()
