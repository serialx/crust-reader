"""Exercise the sweep previews on temporary Rust fixtures."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

SCRIPTS = Path(__file__).resolve().parents[1] / "scripts"
sys.path.insert(0, str(SCRIPTS))
import idiom_sweep as sweep


class SweepTests(unittest.TestCase):
    def test_tree_and_idempotence(self):
        files = {
            "lib.rs": 'mod a;\n#[path = "custom.rs"]\npub mod low;',
            "a.rs": "mod b;",
            "a/b.rs": "// unsafe { }",
            "custom.rs": "unsafe fn raw() {}",
        }
        result = dict(sweep.guards(files))
        self.assertTrue(result["lib.rs"].startswith("#![deny(unsafe_code)]"))
        self.assertTrue(result["custom.rs"].startswith("#![allow(unsafe_code)]"))
        for path in ("a.rs", "a/b.rs"):
            self.assertTrue(result[path].startswith("#![forbid(unsafe_code)]"))
        self.assertEqual(dict(sweep.guards(result)), {})
        result["a/b.rs"] += "\nunsafe fn regression() {}"
        with self.assertRaisesRegex(ValueError, "weaken forbid"):
            dict(sweep.guards(result))

    def test_guards_after_docs_and_safety_reasons(self):
        guard = "#![forbid(unsafe_code)]\n"
        text = "//! docs\n" + guard + "fn f() {}"
        self.assertEqual(dict(sweep.guards({"lib.rs": text})), {})
        self.assertEqual(dict(sweep.guards({"lib.rs": guard + text})), {"lib.rs": text})
        self.assertIn("reason", sweep.scan(
            "#![allow(unsafe_code)]\n// SAFETY(unsafe_code): The device owns the native allocation.")[0])

    def test_only_reviewed_scalar_declarations(self):
        text = '''extern "C" {
    fn xp_rt_model_unlock();
    fn esp_timer_get_time() -> i64;
    fn xp_web_ticks() -> u32;
    fn xp_web_api() -> i32;
    fn do_it(code: u8);
    fn read(p: *const u8);
    fn other() -> *mut u8;
}
'''
        after = sweep.declarations(text)
        self.assertEqual(after.count("safe fn "), 1)
        self.assertIn("safe fn xp_web_api()", after)
        self.assertIn("// SAFETY:", after)
        self.assertTrue(after.startswith('unsafe extern "C"'))
        self.assertEqual(sweep.declarations(after), after)
        for wrong in ("fn xp_web_api() -> *mut u8;", "fn xp_web_api(p: *const u8) -> i32;"):
            with self.assertRaisesRegex(ValueError, "unreviewed"):
                sweep.declarations(text.replace("fn xp_web_api() -> i32;", wrong))
        self.assertEqual(sweep.remove_wrappers("unsafe { xp_web_api() }"), "xp_web_api()")
        for keep in ("unsafe { xp_rt_model_unlock() }", "unsafe { heap_caps_get_free_size(*p) }",
                     '// unsafe { abort() }', 'let text = "unsafe { abort() }";'):
            self.assertEqual(sweep.remove_wrappers(keep), keep)

    def test_complete_mechanical_suggestions_only(self):
        span = dict(file_name="crates/a.rs", byte_start=3, byte_end=5, suggested_replacement="x",
                    suggestion_applicability="MachineApplicable")
        message = dict(code=dict(code="clippy::needless_borrow"), level="warning",
                       children=[dict(spans=[span])])
        files = {"rust/crates/a.rs": "é &x"}
        def edits():
            return dict(sweep.repairs(files, [
                json.dumps(dict(reason="compiler-message", message=message)),
                '{"reason":"build-finished","success":true}']))
        self.assertEqual(edits(), {"rust/crates/a.rs": "é x"})
        span["suggestion_applicability"] = "MaybeIncorrect"
        self.assertFalse(edits())
        span.update(suggestion_applicability="MachineApplicable", file_name="../outside.rs")
        self.assertFalse(edits())
        with self.assertRaisesRegex(ValueError, "incomplete"):
            dict(sweep.repairs(files, []))

    def test_dry_run_and_planted_faults(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "rust/crates/xp-ffi/src/lib.rs"
            path.parent.mkdir(parents=True)
            def run(*args):
                return subprocess.run([sys.executable, SCRIPTS / "idiom_sweep.py", *args],
                                      cwd=tmp, text=True, capture_output=True)
            path.write_text("fn f() {}")
            before = path.read_bytes()
            dry = run("forbid")
            self.assertEqual(dry.returncode, 0)
            self.assertIn("#![forbid", dry.stdout)
            self.assertEqual(path.read_bytes(), before)
            self.assertEqual(run("forbid", "--apply").stdout, dry.stdout)
            self.assertIn("#![forbid", path.read_text())
            for command, text in (("forbid", "#![forbid(unsafe_code)]\nunsafe fn f() {}"),
                                  ("safe", 'extern "C" {\n    fn xp_web_api() -> *mut u8;\n}'),
                                  ("clippy", "fn f() {}")):
                path.write_text(text)
                result = run(command, "--apply")
                self.assertNotEqual(result.returncode, 0, command)
                self.assertEqual(path.read_text(), text)
