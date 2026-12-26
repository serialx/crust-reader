"""Rust source and Cargo diagnostic budgets, without compiling firmware."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

SCRIPTS = Path(__file__).resolve().parents[1] / "scripts"
sys.path.insert(0, str(SCRIPTS))
import idiom_ratchet as ratchet


def tree(source):
    return {"files": {"example.rs": ratchet.scan(source)[0]}, "crates": {}}


class SourceTests(unittest.TestCase):
    def test_each_increase_is_named(self):
        for key, source in {
            "unsafe": "unsafe fn f() {}",
            "unsafe_functions": 'unsafe extern "C" fn f() {}',
            "unsafe_fn_types": "type F = unsafe fn(u8);",
            "unsafe_impls": "unsafe impl Send for A {}",
            "unsafe_traits": "unsafe trait A {}",
            "unsafe_extern_blocks": 'unsafe extern "C" { fn f(); }',
            "unsafe_other": "#[unsafe(no_mangle)] fn f() {}",
            "unsafe_blocks": "unsafe { f() }",
            "unsafe_lines": "unsafe { f() }",
            "unsafe_statements": "unsafe { f(); }",
            "largest_block": "unsafe { f() }",
            "exports": '#[cfg_attr(test, unsafe(export_name = "sample"))] fn f() {}',
            "extern_c_fns": 'pub extern "C" fn f() {}',
            "fn_fields": 'struct S<T> { call: Option<unsafe extern "C" fn(*mut T, u8)> }',
            "raw_fields": "struct Handles<T>(pub *const T, Option<*mut T>);",
            "test_lines": '#[cfg(any(feature = "app-test", test))]\nfn probe() {}',
        }.items():
            with self.subTest(key=key):
                errors = list(ratchet.violations(tree(""), tree(source)))
                self.assertTrue(any(f": {key} 0 ->" in e for e in errors), errors)

    def test_larger_block_with_fewer_keywords(self):
        before = tree("unsafe { a(); }\nunsafe { b(); }")
        after = tree("unsafe {\n a();\n b();\n c();\n}")
        errors = list(ratchet.violations(before, after))
        for name in ("unsafe_lines", "unsafe_statements", "largest_block"):
            self.assertTrue(any(name in e for e in errors))
        self.assertIn("largest_block", " ".join(ratchet.violations(before, tree("unsafe { a(); b(); }"))))

    def test_literals_and_types(self):
        code = r'''
            /* unsafe { /* unsafe trait */ } */ // unsafe fn "
            let r#unsafe = br##" unsafe } "##;
            let s = "unsafe impl \"";
            let c = b'}';
            #[cfg(not(any(test, feature = "app-test")))]
            struct S<'a, T: Trait<A, B>> {
                callback: Option<unsafe extern "C" fn(*const T, *mut T) -> *mut A>,
                other: fn(u8), borrowed: &'a T,
                first: *mut T, second: *const T,
            }
            fn f(arg: fn(*mut u8)) {}
        '''
        self.assertEqual(ratchet.scan(code)[0], {"unsafe": 1, "unsafe_fn_types": 1,
                                                "fn_fields": 2, "raw_fields": 2})

    def test_test_feature_body_and_nested_condition(self):
        code = '#[cfg(feature = "section-test")]\nfn f() {\n    if ok { run(); }\n}\nfn normal() {}'
        self.assertEqual(ratchet.scan(code)[0]["test_lines"], 4)
        self.assertIn("test_lines", " ".join(ratchet.violations(tree(code), tree(code.replace(
            "run();", "run();\nnext();")))))

    def test_new_file_and_loss_of_guard(self):
        empty = {"files": {}, "crates": {}}
        clean = tree("#![forbid(unsafe_code)]")
        reason = tree("// SAFETY(unsafe_code): parent has a native module\n#![deny(unsafe_code)]")
        self.assertFalse(list(ratchet.violations(empty, clean)))
        self.assertFalse(list(ratchet.violations(empty, reason)))
        self.assertEqual(ratchet.totals(reason)["reasons"], 1)
        for before in (empty, clean, reason):
            self.assertTrue(list(ratchet.violations(before, tree('mod m { #![forbid(unsafe_code)] }'))))
        for source in ("#[no_mangle] fn f() {}", "struct F(fn());"):
            self.assertTrue(list(ratchet.violations(empty, tree("#![forbid(unsafe_code)]\n" + source))))

    def test_split_cannot_add_debt_or_move_callbacks(self):
        source = "unsafe fn f() {}"
        reason = "// SAFETY(unsafe_code): imports a native resource\n"
        old = tree(source)
        new = {"files": {"split.rs": ratchet.scan(reason + source)[0]}, "crates": {}}
        self.assertFalse(list(ratchet.violations(old, new)))
        new["files"]["example.rs"] = old["files"]["example.rs"]
        self.assertTrue(list(ratchet.violations(old, new)))
        for decl in ("struct S(fn());", "#[no_mangle] fn f() {}", 'extern "C" fn f() {}'):
            moved = {"files": {"split.rs": ratchet.scan(reason + decl)[0]}, "crates": {}}
            self.assertTrue(list(ratchet.violations(tree(decl), moved)))

    def test_aliased_optional_target_edge(self):
        manifests = {"rust/Cargo.toml": {"workspace": {}},
                     "rust/crates/a/Cargo.toml": {"package": {"name": "a"}},
                     "rust/crates/b/Cargo.toml": {"package": {"name": "b"}}}
        before = dict(tree(""), crates=ratchet.dependencies(manifests))
        manifests["rust/crates/a/Cargo.toml"]["target"] = {
            "cfg(unix)": {"dependencies": {"alias": {"package": "b", "optional": True}}}}
        after = dict(tree(""), crates=ratchet.dependencies(manifests))
        self.assertEqual(list(ratchet.violations(before, after)), ["a: new dependency on b"])


class CommandTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.source = self.root / "rust/crates/x/src/lib.rs"
        self.source.parent.mkdir(parents=True)
        (self.root / "scripts").mkdir()
        (self.root / "rust/Cargo.toml").write_text("[workspace]\n")
        (self.source.parents[1] / "Cargo.toml").write_text('[package]\nname="x"\n')
        self.source.write_text('unsafe fn f() {}')
        self.git("init", "-q")
        self.commit()
        self.report = self.root / "clippy.jsonl"
        self.lock = self.root / ratchet.LOCK
        self.diagnostics("old")
        self.run_tool("update", "--clippy", self.report)

    def git(self, *args):
        subprocess.run(["git", *args], cwd=self.root, check=True)

    def commit(self):
        self.git("add", "rust")
        self.git("-c", "user.name=Test", "-c", "user.email=test@example.invalid",
                 "-c", "commit.gpgsign=false", "commit", "-qm", "fixture")

    def diagnostics(self, lint):
        self.report.write_text(json.dumps({"reason": "compiler-message", "message": {
            "level": "warning", "code": {"code": "clippy::" + lint}}}) +
            '\n{"reason":"build-finished","success":true}\n')

    def run_tool(self, *args, status=0):
        result = subprocess.run([sys.executable, SCRIPTS / "idiom_ratchet.py", *args],
                                cwd=self.root, text=True, capture_output=True)
        self.assertEqual(result.returncode, status, result.stderr)
        return result

    def test_lock_cannot_be_raised(self):
        original = self.lock.read_bytes()
        self.run_tool("check")
        self.source.write_text("unsafe fn f() {} unsafe fn g() {}")
        for action in ("check", "update"):
            self.run_tool(action, "--clippy", self.report, status=1)
            self.assertEqual(self.lock.read_bytes(), original)
        self.source.write_text("")
        self.run_tool("check", status=1)
        self.run_tool("update", "--clippy", self.report)
        self.run_tool("check")
        (self.source.parent / "new.rs").write_text("")
        self.run_tool("check", status=1)

    def test_per_lint_and_incomplete_report(self):
        self.diagnostics("different")
        result = self.run_tool("check", "--clippy", self.report, status=1)
        self.assertIn("clippy::different", result.stderr)
        self.report.write_text("")
        self.run_tool("update", "--clippy", self.report, status=1)

    def test_compare_paired_clippy(self):
        base = self.root / "base.jsonl"
        base.write_bytes(self.report.read_bytes())
        self.diagnostics("new")
        result = self.run_tool("compare", "HEAD", "HEAD", "--base-clippy", base,
                               "--clippy", self.report, status=1)
        self.assertIn("clippy::new: 0 -> 1", result.stderr)
        self.run_tool("compare", "HEAD", "HEAD", "--clippy", self.report, status=2)

    def test_compare_reads_only_commits_and_propagates_cfg(self):
        self.lock.unlink()
        self.source.write_text('#[cfg(feature="app-test")]\nmod probe;')
        (self.source.parent / "probe.rs").write_text("#![forbid(unsafe_code)]\nfn f() {}")
        self.commit()
        self.source.write_text("unsafe trait Outside {}")
        self.run_tool("compare", "HEAD", "HEAD")
        result = self.run_tool("compare", "HEAD^", "HEAD", "--json", status=1)
        data = json.loads(result.stdout)
        self.assertEqual(data["before"]["total"]["unsafe"], 1)
        self.assertEqual(data["after"]["total"]["test_lines"], 4)
        self.assertNotIn("unsafe", data["after"]["total"])
        self.assertFalse(self.lock.exists())
