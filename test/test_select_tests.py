"""Exercise the CLI against a real diff and an unbuilt CTest tree."""
from contextlib import chdir, redirect_stderr, redirect_stdout
import csv
from io import StringIO
import os
from pathlib import Path
import shlex
import subprocess
import sys
import tempfile
import unittest

if __package__:
    from . import select_mutations, select_tests
else:
    import select_mutations
    import select_tests

SCRIPT = Path(__file__).with_name("select_tests.py").resolve()


class ApplicationReaders(unittest.TestCase):
    def check_paths(self, name, paths):
        readers = select_tests.Readers(set(paths))
        readers.register(select_tests.Test(name, [], [], "test/CMakeLists.txt:1"))
        missing = [path for path in paths if name not in dict(readers.find(path))]
        self.assertEqual(missing, [])

    def test_app_modules(self):
        self.check_paths("home_app_owners", [
            "rust/crates/xp-ffi/src/app/home_tests.rs",
            "rust/crates/xp-ffi/src/app/home_test_allocator.rs",
            "rust/crates/xp-ffi/src/app/files/device/paint.rs",
        ])

    def test_border_inputs(self):
        with chdir(SCRIPT.parents[1]):
            for name in ("files_border", "settings_border"):
                for table in ("scope.tsv", "kernels.tsv"):
                    with self.subTest(name=name, table=table), (Path("test") / name / table).open() as stream:
                        paths = [row["path"] for row in csv.DictReader(stream, delimiter="\t")]
                        self.assertTrue(paths)
                        self.check_paths(name, paths)


class MutationSelection(unittest.TestCase):
    def test_configured_lane(self):
        build = Path.cwd() if Path("CTestTestfile.cmake").exists() else SCRIPT.parents[1] / "build/test"
        if not (build / "CTestTestfile.cmake").exists():
            self.skipTest("configure the host tests to check the mutation inventory")
        with chdir(SCRIPT.parents[1]):
            tests = select_mutations.registrations(build)
            # Changing every driver must account for the entire lane, even
            # registrations that lack a command or a recognizable source.
            drivers = {os.path.relpath(arg) for test in tests
                       for arg in test.get("command", []) if arg.endswith(".py")}
            output = StringIO()
            with redirect_stdout(output):
                select_mutations.report(tests, drivers)
            lines = output.getvalue().splitlines()
            self.assertEqual({line.split(":")[0] for line in lines[:-1]}, {t["name"] for t in tests})
            self.assertEqual(lines[-1], f"{len(tests)} due of {len(tests)}, 0 not due")
            for test in tests:
                with self.subTest(name=test["name"]):
                    sources = select_mutations.inputs(test.get("command", []))
                    if not sources:
                        self.assertIn(test["name"] + ": always due (unknown owners)", lines)
                    else:
                        self.assertTrue(sources - drivers)

    def test_owner_harness_and_unknown(self):
        folder = "test/reader_lifecycle/"
        tests = [
            {"name": "menu", "command": [folder + "test_menu_parent.py"]},
            {"name": "child", "command": [folder + "test_child_handle_composition.py"]},
            {"name": "other", "command": [folder + "test_navigation.py"]},
            {"name": "missing"},
        ]
        owner = "rust/crates/xp-ffi/src/app/epub/overlay_actions.rs"
        helper = folder + "child_handle_mutants.py"
        output = StringIO()
        with chdir(SCRIPT.parents[1]), redirect_stdout(output):
            select_mutations.report(tests, {owner, helper})
        self.assertEqual(output.getvalue().splitlines(), [
            "menu: " + owner, "child: " + helper, "missing: always due (unknown owners)",
            "3 due of 4, 1 not due",
        ])


class Selection(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        tmp = tempfile.TemporaryDirectory()
        cls.addClassCleanup(tmp.cleanup)
        cls.root = Path(tmp.name).resolve()

        def run(*args):
            subprocess.run(args, cwd=cls.root, check=True,
                           env=dict(os.environ, GIT_CONFIG_GLOBAL=os.devnull))

        def write(path, text):
            target = cls.root / path
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text(text)

        def commit():
            run("git", "add", ".")
            run("git", "-c", "user.name=fixture", "-c", "user.email=test@example.invalid",
                "commit", "-qm", "fixture")

        run("git", "init", "-q")
        write("test/CMakeLists.txt", """cmake_minimum_required(VERSION 3.16)
project(fixture NONE)
enable_testing()
foreach(name golden one two source old new right wrong folder suffix directdoc comment lock ignored)
  add_test(NAME ${name} COMMAND python ${CMAKE_CURRENT_SOURCE_DIR}/${name}.py)
endforeach()
set_tests_properties(ignored PROPERTIES LABELS mutation)
add_test(NAME optional COMMAND python optional.py)
set_tests_properties(optional PROPERTIES DISABLED TRUE)
add_custom_command(OUTPUT bin/probe lib.a data.bin COMMAND ${CMAKE_COMMAND} -E true)
add_custom_target(outputs DEPENDS bin/probe lib.a data.bin)
add_custom_target(assets)
set_property(TEST one two APPEND PROPERTY LABELS default build:assets build:outputs)
set_property(TEST wrong APPEND PROPERTY LABELS build:unknown)
add_test(NAME binary.test COMMAND ${CMAKE_BINARY_DIR}/bin/probe --archive=${CMAKE_BINARY_DIR}/lib.a
  --scratch ${CMAKE_BINARY_DIR}/scratch)
set_tests_properties(binary.test PROPERTIES ENVIRONMENT "DATA=${CMAKE_BINARY_DIR}/data.bin")
add_test(NAME suite COMMAND python -m unittest discover -s ${CMAKE_CURRENT_SOURCE_DIR}/unit)
add_test(NAME literal COMMAND python ${CMAKE_CURRENT_SOURCE_DIR}/direct.py)
""")
        # Tracked but deliberately absent from the configured tree on both hosts.
        write("test/nested/platform.cmake", """if(APPLE)
  if(OPTIONAL)
    add_test(NAME nested COMMAND nested)
  endif()
  add_test(NAME mac COMMAND mac)
  add_test(NAME omitted COMMAND omitted)
  add_test(NAME manual COMMAND manual)
  add_test(NAME slow COMMAND slow)
  add_test(legacy legacy)
  add_test(NAME ${generated} COMMAND generated)
else()
  add_test(NAME other COMMAND other)
endif()
if(APPLE)
  add_test(NAME historical_name COMMAND live)
  set_tests_properties(historical_name PROPERTIES LABELS default)
elseif(OTHER)
  add_test(NAME alternative COMMAND alternative)
endif()
add_test(NAME outside COMMAND outside)
if(NOT APPLE)
  add_test(NAME nonmac COMMAND nonmac)
endif()
if(APPLE OR OTHER)
  add_test(NAME either COMMAND either)
endif()
set_tests_properties(omitted PROPERTIES LABELS mutation)
set_property(TEST manual APPEND PROPERTY LABELS historical)
xp_test_lanes(EXHAUSTIVE slow)
""")
        write("test/golden.py", "read('image.golden')\n")
        write("test/select_map.tsv", "# fixture\n")
        write("test/unit/support.py", "pass\n")
        write("test/one.py", "import helper\nfrom unit.support import check\n")
        write("test/two.py", "from indirect import run\n")
        write("test/indirect.py", "from helper import run\n")
        write("test/source.py", "open('src/layout.cpp')\n")
        write("test/ignored.py", "open('src/layout.cpp')\n")
        write("test/old.py", "read('old.dat')\n")
        write("test/new.py", "read('new.dat')\n")
        write("test/right.py", "read('rust/right/mod.rs')\n")
        write("test/wrong.py", "read('rust/wrong/mod.rs')\n")
        write("test/folder.py", "read_tree('assets/images')\n")
        write("test/suffix.py", "read_tree('assets/images', '*.md')\n")
        write("test/directdoc.py", "read('assets/images/guide.md')\n")
        write("test/comment.py", "# See assets/images/guide.md and example.dat\n")
        write("test/lock.py", "import idiom_ratchet\n")
        write("old.dat", "rename me")
        write("rust/wrong/mod.rs", "unchanged")
        write("deleted.dat", "deleted")
        edits = ["test/image.golden", "test/helper.py", "src/layout.cpp", "rust/right/mod.rs",
                 "assets/images/frame.bin", "assets/images/guide.md", "example.dat", "scripts/idiom.lock", "unread.txt"]
        for path in edits:
            write(path, "before")
        commit()
        (cls.root / "old.dat").rename(cls.root / "new.dat")
        (cls.root / "deleted.dat").unlink()
        for path in edits + ["test/direct.py", "test/unit/test_added.py"]:
            write(path, "after")
        commit()
        run("cmake", "-S", "test", "-B", "build", "-G", "Ninja")

    def select(self, *args, status=0, revisions=("HEAD~", "HEAD"), build=True, paths=None,
               error=None):
        if paths is not None:
            (self.root / "paths").write_text("\n".join(paths))
            args += ("--paths-from", "paths")
        command = [sys.executable, SCRIPT, *revisions]
        if build:
            command.extend(["--build", "build"])
        result = subprocess.run([*command, *args], cwd=self.root, capture_output=True, text=True)
        self.assertEqual(result.returncode, status, result.stderr)
        if error:
            self.assertIn(error, result.stderr)
        if not build:
            self.assertIn("CMake text", result.stderr)
        return result.stdout

    def test_import_chain(self):
        result = self.select(paths=["test/helper.py"])
        self.assertEqual(result.splitlines(), ["one: test/helper.py at test/one.py:1",
                                               "two: test/helper.py at test/indirect.py:1"])

    def test_readers(self):
        for path, name in [("test/image.golden", "golden"), ("src/layout.cpp", "source"),
                           ("rust/right/mod.rs", "right"),
                           ("scripts/idiom.lock", "lock"), ("test/direct.py", "literal"),
                           ("test/unit/test_added.py", "suite")]:
            with self.subTest(path=path):
                self.assertRegex(self.select(paths=[path]), rf"^{name}: {path} at test/[^:]+:\d+\n\Z")

    def test_folder_readers(self):
        for file, names in [("guide.md", ["directdoc", "suffix"]), ("frame.bin", ["folder", "suffix"])]:
            with self.subTest(file=file):
                result = self.select(paths=["assets/images/" + file])
                self.assertEqual([line.split(": ")[0] for line in result.splitlines()], names)

    def test_comment_readers(self):
        docs = self.select(paths=["assets/images/guide.md"])
        self.assertIn("directdoc:", docs)
        self.assertNotIn("comment:", docs)
        self.assertIn("comment:", self.select(paths=["example.dat"]))

    def test_rename_and_no_reader(self):
        result = self.select()
        self.assertIn("old: old.dat at test/old.py:1", result)
        self.assertIn("new: new.dat at test/new.py:1", result)
        self.assertIn("no reader: unread.txt", result)
        self.assertIn("no reader: deleted.dat", result)
        self.assertNotIn("ignored:", result)

    def test_explicit_and_failed(self):
        (self.root / "failed").write_text("wrong\n")
        result = self.select("--also", "binary.test", "one", "--failed", "failed", paths=[])
        self.assertEqual(result.splitlines(), ["binary.test: task card", "one: task card",
                                               "wrong: failed at failed:1"])

    def test_disabled_notice(self):
        for mode in ([], ["--why"], ["--targets"], ["--ctest"]):
            with self.subTest(mode=mode):
                self.select(*mode, "--also", "optional", paths=[], error="Disabled at configure time: optional")

    def test_targets_and_ctest(self):
        args = ["--also", "binary.test"]
        result = self.select("--targets", *args, paths=[])
        self.assertEqual(result.splitlines(), ["bin/probe", "data.bin", "lib.a"])
        command = shlex.split(self.select("--ctest", *args, paths=[]))
        self.assertEqual(command[-2:], ["-R", r"^(binary\.test)$"])
        self.assertEqual(shlex.split(self.select("--ctest", paths=[]))[-1], "^$")

    def test_declared_products(self):
        def outputs(*tests, **kwargs):
            return self.select("--targets", "--also", *tests, paths=[], **kwargs).splitlines()
        self.assertEqual(outputs("one", "two"), ["assets", "outputs"])
        self.assertEqual(outputs("right"), [])
        outputs("wrong", status=2, error="Unknown declared Ninja target: unknown")

    def test_fallback(self):
        self.assertIn("literal: test/direct.py", self.select(build=False, paths=["test/direct.py"]))

    def set_map(self, rows):
        path = self.root / "test/select_map.tsv"
        self.addCleanup(path.write_text, path.read_text())
        path.write_text("# fixture\n\n" + rows)

    def test_longest_prefix_and_why(self):
        self.set_map("src/\twrong\tbroad tie\n"
                     "src/layout.cpp\tfolder:test/unit\tuses a helper\n"
                     "src/layout.cpp\tbinary.test\tlinks an archive\n")
        paths = ["src/layout.cpp"]
        result = self.select(paths=paths)
        self.assertEqual([line.split(": ")[0] for line in result.splitlines()],
                         ["binary.test", "one", "source", "suite"])
        self.assertIn("one: src/layout.cpp at test/select_map.tsv:4", result)
        self.assertIn("source: src/layout.cpp at test/source.py:1", result)
        why = self.select("--why", paths=paths)
        self.assertIn("source: reader src/layout.cpp at test/source.py:1", why)
        self.assertIn("one: map src/layout.cpp at test/select_map.tsv:4", why)
        self.assertIn("src/layout.cpp -> binary.test, links an archive", why)
        self.assertIn("bin/probe", self.select("--targets", paths=paths))
        self.assertIn("suite", self.select("--ctest", paths=paths))

    def test_map_only_and_overlapping_reader(self):
        self.set_map("unread.txt\tliteral\tjoin fix\nsrc/\tsource\tother tie\n")
        self.assertEqual(self.select(paths=["unread.txt"]),
                         "literal: unread.txt at test/select_map.tsv:3\n")
        result = self.select("--why", paths=["src/layout.cpp"])
        self.assertEqual(len(result.splitlines()), 1)
        self.assertIn("reader src/layout.cpp", result)
        self.assertIn("map src/layout.cpp at test/select_map.tsv:4", result)

    def test_map_errors_even_on_empty_diff(self):
        for row, message in [
            ("src/\tone", "expected prefix"),
            ("src/\tone\t ", "expected prefix"),
            ("src/\tone\ttie\textra", "expected prefix"),
            ("deleted.dat\tone\ttie", "no tracked path"),
            ("zzz/\tone\ttie", "no tracked path"),
            ("src/\tfolder:src\ttie", "expected folder:test/DIR"),
            ("src/\tfolder:test/../src\ttie", "expected folder:test/DIR"),
            ("src/\tfolder:test/missing\ttie", "no default-lane test"),
            ("src/\tignored\ttie", "no default-lane test"),
            ("src/\tunknown\ttie", "no default-lane test"),
        ]:
            with self.subTest(row=row):
                self.set_map(row + "\n")
                self.select(status=2, paths=[], error=f"test/select_map.tsv:3: {message}")

    def test_mac_map_targets(self):
        self.set_map("unread\tliteral\tbroader prefix\n"
                     "unread.txt\tmac\tfirst\nunread.txt\tmac\tsecond\nunread.txt\tnested\tthird\n")
        with chdir(self.root):
            readers = select_tests.Readers(set())
            readers.sources({})
            self.assertEqual(readers.mac_only, {"mac", "nested", "historical_name"})
            known = {test.name for test in select_tests.configured(Path("build"))}
            notice = StringIO()
            with redirect_stderr(notice):
                ties = select_tests.history_map(readers, known, True, mac_host=False)
            self.assertEqual(notice.getvalue(), "Mac-only map targets skipped: 2\n")
            selected, _ = select_tests.select(readers, {"unread.txt"}, ties, False)
            self.assertEqual(selected, {})
            with self.assertRaisesRegex(ValueError, "select_map.tsv:4: no default-lane test for 'mac'"):
                select_tests.history_map(readers, known, True, mac_host=True)
        self.assertIn("mac: unread.txt", self.select(build=False, paths=["unread.txt"]))

    def test_mac_exception_is_narrow(self):
        with chdir(self.root):
            readers = select_tests.Readers(set())
            readers.sources({})
            for name in ("alternative", "other", "outside", "nonmac", "either", "omitted", "manual",
                         "slow", "legacy", "${generated}", "unknown", "folder:test/missing"):
                with self.subTest(name=name):
                    self.set_map(f"unread.txt\t{name}\ttie\n")
                    with self.assertRaises(ValueError) as error:
                        select_tests.history_map(readers, set(), True, mac_host=False)
                    self.assertEqual(str(error.exception), f"test/select_map.tsv:3: no default-lane test for {name!r}")

    def test_map_fallback_reports_unresolved_names(self):
        self.set_map("src/\tone\tgenerated by foreach\n")
        self.select(build=False, paths=[], error="cannot resolve 1 map targets")

    def test_bad_input(self):
        self.select("--bogus", status=2)
        self.select(revisions=("nowhere", "HEAD"), status=2)
        self.select(revisions=("HEAD", "HEAD~"), status=2)
        self.select("--also", "ignored", status=2)


if __name__ == "__main__":
    unittest.main()
