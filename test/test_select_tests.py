"""Exercise the CLI against a real diff and an unbuilt CTest tree."""
import os
from pathlib import Path
import shlex
import subprocess
import sys
import tempfile
import unittest

SCRIPT = Path(__file__).with_name("select_tests.py").resolve()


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
foreach(name golden one two source old new right wrong folder lock ignored)
  add_test(NAME ${name} COMMAND python ${CMAKE_CURRENT_SOURCE_DIR}/${name}.py)
endforeach()
set_tests_properties(ignored PROPERTIES LABELS mutation)
add_custom_command(OUTPUT bin/probe lib.a data.bin COMMAND ${CMAKE_COMMAND} -E true)
add_custom_target(outputs DEPENDS bin/probe lib.a data.bin)
add_test(NAME binary.test COMMAND ${CMAKE_BINARY_DIR}/bin/probe --archive=${CMAKE_BINARY_DIR}/lib.a
  --scratch ${CMAKE_BINARY_DIR}/scratch)
set_tests_properties(binary.test PROPERTIES ENVIRONMENT "DATA=${CMAKE_BINARY_DIR}/data.bin")
add_test(NAME suite COMMAND python -m unittest discover -s ${CMAKE_CURRENT_SOURCE_DIR}/unit)
add_test(NAME literal COMMAND python ${CMAKE_CURRENT_SOURCE_DIR}/direct.py)
""")
        write("test/golden.py", "read('image.golden')\n")
        write("test/one.py", "import helper\n")
        write("test/two.py", "from indirect import run\n")
        write("test/indirect.py", "from helper import run\n")
        write("test/source.py", "open('src/layout.cpp')\n")
        write("test/ignored.py", "open('src/layout.cpp')\n")
        write("test/old.py", "read('old.dat')\n")
        write("test/new.py", "read('new.dat')\n")
        write("test/right.py", "read('rust/right/mod.rs')\n")
        write("test/wrong.py", "read('rust/wrong/mod.rs')\n")
        write("test/folder.py", "read_tree('assets/images')\n")
        write("test/lock.py", "import idiom_ratchet\n")
        write("old.dat", "rename me")
        write("rust/wrong/mod.rs", "unchanged")
        write("deleted.dat", "deleted")
        edits = ["test/image.golden", "test/helper.py", "src/layout.cpp", "rust/right/mod.rs",
                 "assets/images/frame.bin", "scripts/idiom.lock", "unread.txt"]
        for path in edits:
            write(path, "before")
        commit()
        (cls.root / "old.dat").rename(cls.root / "new.dat")
        (cls.root / "deleted.dat").unlink()
        for path in edits + ["test/direct.py", "test/unit/test_added.py"]:
            write(path, "after")
        commit()
        run("cmake", "-S", "test", "-B", "build", "-G", "Ninja")

    def select(self, *args, status=0, revisions=("HEAD~", "HEAD"), build=True, paths=None):
        if paths is not None:
            (self.root / "paths").write_text("\n".join(paths))
            args += ("--paths-from", "paths")
        command = [sys.executable, SCRIPT, *revisions]
        if build:
            command.extend(["--build", "build"])
        result = subprocess.run([*command, *args], cwd=self.root, capture_output=True, text=True)
        self.assertEqual(result.returncode, status, result.stderr)
        if not build:
            self.assertIn("CMake text", result.stderr)
        return result.stdout

    def test_import_chain(self):
        result = self.select(paths=["test/helper.py"])
        self.assertEqual(result.splitlines(), ["one: test/helper.py at test/one.py:1",
                                               "two: test/helper.py at test/indirect.py:1"])

    def test_readers(self):
        for path, name in [("test/image.golden", "golden"), ("src/layout.cpp", "source"),
                           ("rust/right/mod.rs", "right"), ("assets/images/frame.bin", "folder"),
                           ("scripts/idiom.lock", "lock"), ("test/direct.py", "literal"),
                           ("test/unit/test_added.py", "suite")]:
            with self.subTest(path=path):
                self.assertRegex(self.select(paths=[path]), rf"^{name}: {path} at test/[^:]+:\d+\n\Z")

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

    def test_targets_and_ctest(self):
        args = ["--also", "binary.test"]
        result = self.select("--targets", *args, paths=[])
        self.assertEqual(result.splitlines(), ["bin/probe", "data.bin", "lib.a"])
        command = shlex.split(self.select("--ctest", *args, paths=[]))
        self.assertEqual(command[-2:], ["-R", r"^(binary\.test)$"])
        self.assertEqual(shlex.split(self.select("--ctest", paths=[]))[-1], "^$")

    def test_fallback(self):
        self.assertIn("literal: test/direct.py", self.select(build=False, paths=["test/direct.py"]))

    def test_bad_input(self):
        self.select("--bogus", status=2)
        self.select(revisions=("nowhere", "HEAD"), status=2)
        self.select(revisions=("HEAD", "HEAD~"), status=2)
        self.select("--also", "ignored", status=2)


if __name__ == "__main__":
    unittest.main()
